use super::*;
use crate::app::client::{Conn, Incoming};
use crate::app::machines::tests::NO_NAMES;
use crate::app::unsent::{self, Keeper};
use crate::chat::live::Live;
use crate::state::MachineKey;
use crate::state::no_daemon::FarState;
use crate::state::unsent::{Made, Unsent, What};
use clerse_far::Line as Road;
use clerse_protocol::{Event, Node, NodeId, Outcome, ProjectId, RpcError, ServerMsg, data_dir};
use futures::executor::block_on_stream;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, retry_on_intr};
use rustix::process::{Pid, PidfdFlags, pidfd_open};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use tempfile::TempDir;

const LIMIT: Duration = Duration::from_secs(30);
const INSTALLS: &str = "cd; mkdir -p project .local/lib/clerse/0123456789abcdef && \
                        cd .local/lib/clerse && ln -s 0123456789abcdef current && \
                        ln -s /opt/clerse/clerse-daemon current/";

fn on(far: &clerse_far::Machine, command: &str) -> String {
    let mut ssh = far.ssh(far.at());
    let out = ssh.arg(command).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "{command}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn far(fixture: &str) -> clerse_far::Machine {
    let far = clerse_far::Machine::with_daemon(fixture);
    on(&far, INSTALLS);
    far
}

fn options(far: &clerse_far::Machine, at: SocketAddr) -> Vec<OsString> {
    let ssh = far.ssh(at);
    let mut options: Vec<_> = ssh.get_args().map(ToOwned::to_owned).collect();
    assert_eq!(options.pop().as_deref(), Some("far".as_ref()));
    assert_eq!(options[0], "-F", "no settings of a person");
    options
}

fn ssh_with(options: Vec<OsString>) -> Ssh {
    Arc::new(move || {
        let mut ssh = Command::new("ssh");
        ssh.args(&options).env_remove("SSH_AUTH_SOCK");
        ssh
    })
}

struct Laptop(TempDir);

impl Laptop {
    fn with(names: &[&str]) -> Laptop {
        let dir = tempfile::tempdir().unwrap();
        let all: Vec<_> = (names.iter())
            .map(|name| json!({"name": name, "ssh": "far"}))
            .collect();
        let list = json!({"version": 1, "machines": all}).to_string();
        fs::write(dir.path().join("machines.json"), list).unwrap();
        Laptop(dir)
    }

    fn list(&self) -> PathBuf {
        self.0.path().join("machines.json")
    }

    fn finder(&self, name: &str, ssh: Ssh) -> Finder {
        let machine = Machine::new(name, "far");
        Finder::with(machine, self.list(), ssh, Patience::default())
    }

    fn to(&self, name: &str, far: &clerse_far::Machine) -> Finder {
        self.finder(name, ssh_with(options(far, far.at())))
    }

    fn with_settings(
        &self,
        far: &clerse_far::Machine,
        change: impl FnOnce(String, &Path) -> String,
    ) -> Ssh {
        let mut options = options(far, far.at());
        let settings = fs::read_to_string(&options[1]).unwrap();
        let changed = self.0.path().join("ssh_config");
        fs::write(&changed, change(settings, self.0.path())).unwrap();
        options[1] = changed.into();
        ssh_with(options)
    }
}

fn no(found: Result<Connection, NoDaemon>) -> (FarState, String) {
    match found.map(|_| ()) {
        Err(NoDaemon::Far { is, why }) => (is, why),
        other => panic!("{other:?}"),
    }
}

struct Window {
    conn: Conn,
    heard: Receiver<Incoming>,
}

impl Window {
    fn of(found: Result<Connection, NoDaemon>) -> Window {
        let (conn, said) = found.unwrap_or_else(|no| panic!("no connection: {no:?}"));
        let (tx, heard) = channel();
        std::thread::spawn(move || block_on_stream(said).try_for_each(|said| tx.send(said)));
        Window { conn, heard }
    }

    fn hear(&self) -> Incoming {
        self.heard.recv_timeout(LIMIT).expect("the daemon goes on")
    }

    fn try_ask(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        let call = json!({"method": method, "params": params});
        let asked = self.conn.send(serde_json::from_value(call).unwrap());
        let asked = asked.unwrap();
        loop {
            match self.hear() {
                Incoming::Nodes(id, nodes) if id == asked => return Ok(json!(nodes)),
                Incoming::Closed(why) => panic!("{why}"),
                Incoming::Msg(said) => {
                    if let ServerMsg::Response(r) = *said
                        && r.id == asked
                    {
                        return match r.outcome {
                            Outcome::Result(v) => Ok(v),
                            Outcome::Error(e) => Err(e),
                        };
                    }
                }
                _ => {}
            }
        }
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let answer = self.try_ask(method, params);
        answer.unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn new_chat(&mut self) -> (ProjectId, NodeId) {
        let project = self.ask("project.add", json!({"path": "/home/far/project"}));
        let project = project["id"].as_i64().unwrap();
        let of_project = json!({"project_id": project});
        self.ask("events.subscribe", of_project.clone());
        let chat = self.ask("branch.create", of_project);
        (project, chat["id"].as_i64().unwrap())
    }

    fn reply_to(&mut self, chat: NodeId, prompt: &str) -> String {
        let sent = json!({"node_id": chat, "prompt": prompt});
        let sent = self.ask("turn.send", sent);
        loop {
            if let Incoming::Msg(said) = self.hear()
                && let ServerMsg::Event(said) = *said
                && let Event::Result { node_id, text, .. } = said.event
            {
                assert_eq!(json!(node_id), sent["assistant_node"]["id"]);
                return text;
            }
        }
    }

    fn texts(&mut self, project: ProjectId) -> Vec<String> {
        let nodes = self.ask("node.list", json!({"project_id": project}));
        let nodes: Vec<Node> = serde_json::from_value(nodes).unwrap();
        nodes.into_iter().map(|n| n.content.text).collect()
    }

    fn ssh(&self) -> Pid {
        self.conn.line.as_ref().unwrap().process()
    }
}

#[test]
fn over_ssh_a_chat_is_read_and_a_message_gets_its_reply() {
    let far = far("allow");
    let laptop = Laptop::with(&["Server"]);
    let mut w = Window::of(laptop.to("Server", &far).find());
    let met = w.conn.met.clone().expect("it is of a far machine");
    assert!(met.can.contains(&Can::Once) && met.at.is_some(), "{met:?}");
    assert!(met.clock_ahead.abs() < 5_000, "the same clock: {met:?}");
    let (project, chat) = w.new_chat();
    assert_eq!(w.reply_to(chat, "hello there"), "clerse-ok");
    let texts = w.texts(project);
    assert!(texts.iter().any(|t| t == "hello there"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "clerse-ok"), "{texts:?}");

    for of_ssh in ["cmdline", "environ"] {
        let shown = fs::read(format!("/proc/{}/{of_ssh}", w.ssh())).unwrap();
        let shown = String::from_utf8_lossy(&shown);
        assert!(!shown.contains("clerse-key"), "the key is in {of_ssh}");
    }
    let kept = fs::read_to_string(laptop.list()).unwrap();
    assert!(!kept.contains("clerse-key"), "the key is in the list");
}

fn settles(live: &mut Live, heard: &Receiver<Incoming>) {
    while live.unanswered().count() > 0 {
        let said = heard.recv_timeout(LIMIT).expect("the daemon goes on");
        live.on_incoming(said);
    }
}

#[test]
fn a_message_lost_on_the_way_over_ssh_arrives_with_the_next_connection() {
    let far = far("allow");
    let road = Road::to(far.at());
    let laptop = Laptop::with(&["Server"]);
    let look = || Window::of(laptop.to("Server", &far).find());
    let (project, chat) = look().new_chat();
    let mut finder = laptop.finder("Server", ssh_with(options(&far, road.at())));
    let Window { conn, heard } = Window::of(finder.find());
    let mut live = Live::new("/w");
    live.connected(conn);
    settles(&mut live, &heard);

    road.swallow();
    let calls = live.model.submit_to(chat, "over the line");
    live.send_all(calls);
    assert_eq!(live.unanswered().count(), 1);
    road.cut();
    while live.conn.is_some() {
        live.on_incoming(heard.recv_timeout(LIMIT).expect("the end is told"));
    }
    let count = |texts: Vec<String>| texts.iter().filter(|t| *t == "over the line").count();
    assert_eq!(count(look().texts(project)), 0);

    road.carry_on();
    let Window { conn, heard } = Window::of(finder.find());
    live.connected(conn);
    settles(&mut live, &heard);
    assert_eq!(count(look().texts(project)), 1);
}

fn goes_on_with(live: &mut Live, w: Window) -> Vec<Call> {
    live.outbox.clear();
    live.connected(w.conn);
    while live.conn.as_ref().unwrap().unanswered().count() > 0 {
        let said = w.heard.recv_timeout(LIMIT).expect("the daemon answers");
        live.on_incoming(said);
    }
    std::mem::take(&mut live.outbox)
}

#[test]
fn an_app_that_comes_back_over_ssh_asks_only_for_what_it_missed() {
    let far = far("allow");
    let laptop = Laptop::with(&["Server"]);
    let mut finder = laptop.to("Server", &far);
    let mut other = Window::of(laptop.to("Server", &far).find());
    let (project, first) = other.new_chat();
    let mut live = Live::new("/w");
    let lists = Call::NodeList {
        project_id: project,
    };
    assert!(goes_on_with(&mut live, Window::of(finder.find())).contains(&lists));
    assert!(live.model.nodes.iter().any(|n| n.id == first));

    live.on_incoming(Incoming::Closed("cut".into()));
    let mut other = Window::of(laptop.to("Server", &far).find());
    let missed = other.ask("branch.create", json!({"project_id": project}));
    let asked = goes_on_with(&mut live, Window::of(finder.find()));
    assert!(!asked.contains(&lists), "{asked:?}");
    assert!(live.model.nodes.iter().any(|n| json!(n.id) == missed["id"]));
}

const NOT_KNOWN: &str = "This laptop does not know Server yet. Run `ssh far` once in a terminal \
                         and compare the key.";
const LOCKED: &str = "ssh could not log in to Server. Run `ssh far` in a terminal to see why: a \
                      locked key must be unlocked first.";

fn known_hosts(settings: &str, other: &Path) -> String {
    let is_of_hosts = |line: &str| line.trim().starts_with("UserKnownHostsFile");
    let line = settings.lines().find(|line| is_of_hosts(line)).unwrap();
    settings.replace(line, &format!("UserKnownHostsFile \"{}\"", other.display()))
}

fn new_key(at: &Path, passphrase: &str) {
    let mut keygen = Command::new("ssh-keygen");
    keygen.args(["-q", "-t", "ed25519", "-C", "", "-N", passphrase, "-f"]);
    let made = keygen.arg(at).stdin(Stdio::null()).output().unwrap();
    assert!(made.status.success(), "{made:?}");
}

fn asks_everything(settings: &str) -> String {
    (settings.replace("BatchMode yes", "BatchMode no"))
        .replace("StrictHostKeyChecking yes", "StrictHostKeyChecking no")
}

#[test]
fn an_unknown_and_a_changed_host_key_are_refused_whatever_the_settings_say() {
    let far = clerse_far::Machine::start();
    let laptop = Laptop::with(&["Server"]);
    let known = laptop.0.path().join("known");
    fs::write(&known, "").unwrap();
    let settings = |text: String, _: &Path| known_hosts(&asks_everything(&text), &known);
    let ssh = laptop.with_settings(&far, settings);
    let found = no(laptop.finder("Server", ssh.clone()).find());
    assert_eq!(found, (FarState::NeedsYou, NOT_KNOWN.into()));
    assert_eq!(
        fs::read_to_string(&known).unwrap(),
        "",
        "nothing was learnt"
    );

    new_key(&laptop.0.path().join("other"), "");
    let other = fs::read_to_string(laptop.0.path().join("other.pub")).unwrap();
    let other = format!("far {other}");
    fs::write(&known, &other).unwrap();
    let (is, why) = no(laptop.finder("Server", ssh).find());
    assert_eq!(is, FarState::NeedsYou);
    assert!(
        why.starts_with("Server shows another host key than before."),
        "{why}"
    );
    assert_eq!(fs::read_to_string(&known).unwrap(), other);
}

#[test]
fn a_locked_key_is_said_and_never_asked_for() {
    let far = clerse_far::Machine::start();
    let laptop = Laptop::with(&["Server"]);
    new_key(&laptop.0.path().join("locked"), "secret");
    let ssh = laptop.with_settings(&far, |text, dir| {
        let key = format!("IdentityFile \"{}\"", dir.join("locked").display());
        let line = text.lines().find(|l| l.contains("IdentityFile")).unwrap();
        asks_everything(&text.replace(line, &key))
    });
    let found = no(laptop.finder("Server", ssh).find());
    assert_eq!(found, (FarState::NeedsYou, LOCKED.into()));
}

#[test]
fn a_jump_host_asks_nothing_either() {
    let far = far("allow");
    let laptop = Laptop::with(&["Server"]);
    let jump = |known: &str| {
        let port = far.at().port();
        let jump =
            format!("Host jump\nPort {port}\nBatchMode no\nStrictHostKeyChecking ask\n{known}");
        let ssh = laptop.with_settings(&far, |text, _| {
            format!("{jump}\nHost far\nProxyJump jump\nHost *\n{text}")
        });
        laptop.finder("Server", ssh).find()
    };
    let unknown = laptop.0.path().join("unknown");
    let found = no(jump(&format!(
        "UserKnownHostsFile \"{}\"",
        unknown.display()
    )));
    assert_eq!(found, (FarState::NeedsYou, NOT_KNOWN.into()));
    assert!(!unknown.exists(), "nothing was learnt");
    Window::of(jump("")).ask("project.list", json!({}));
}

#[test]
fn a_machine_out_of_reach_without_clerse_and_without_a_daemon_are_told_apart() {
    let bare = clerse_far::Machine::start();
    let laptop = Laptop::with(&["Server"]);
    let found = no(laptop.to("Server", &bare).find());
    let expected = (FarState::NoClerse, "Clerse is not on Server yet.".into());
    assert_eq!(found, expected);

    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let nobody = nobody.local_addr().unwrap();
    let ssh = ssh_with(options(&bare, nobody));
    let found = no(laptop.finder("Server", ssh).find());
    assert_eq!(found, (FarState::Offline, "Can't reach Server.".into()));

    let far = far("allow");
    on(&far, "mkdir empty; ln -s ~/empty .local/lib/clerse/data");
    let found = no(laptop.to("Server", &far).find());
    let expected = (FarState::NeedsYou, "Clerse does not run on Server.".into());
    assert_eq!(found, expected);

    on(
        &far,
        "rm .local/lib/clerse/data; echo > .local/share/clerse/clerse.sock.key",
    );
    on(&far, "chmod 0 .local/share/clerse/clerse.sock.key");
    let (is, why) = no(laptop.to("Server", &far).find());
    assert_eq!(is, FarState::NeedsYou);
    assert!(why.contains("key"), "{why}");
}

#[test]
fn what_a_login_shell_prints_is_skipped_but_not_for_ever() {
    let laptop = Laptop::with(&["Server"]);
    let line = r#"{"clerse_bridge":1,"release":"9","no":"asleep","why":"it sleeps"}"#;
    let no_clerse = "No Clerse answered on Server.";
    let long = "x".repeat(80 * 1024);
    for (prints, why) in [
        (format!("Welcome\n\n{line}\n"), "it sleeps"),
        (format!("Welcome{line}\n"), "it sleeps"),
        (format!("{}{line}\n", "hi\n".repeat(150)), "it sleeps"),
        (format!("{}{line}\n", "hi\n".repeat(250)), no_clerse),
        (format!("{long}\n{line}\n"), no_clerse),
        (line.replace(":1,", ":2,") + "\n", no_clerse),
        (line.replace("it sleeps", &long) + "\n", no_clerse),
    ] {
        fs::write(laptop.0.path().join("prints"), &prints).unwrap();
        let ssh = laptop.fake_ssh("cat \"$DIR/prints\"; cat");
        let found = no(laptop.finder("Server", ssh).find());
        assert_eq!(found, (FarState::NeedsYou, why.into()), "{prints:.80}");
    }
}

impl Laptop {
    fn fake_ssh(&self, does: &str) -> Ssh {
        let path = self.0.path().join("ssh");
        let version = "[ \"$*\" = -V ] && { echo OpenSSH_10.6p2 >&2; exit; }";
        let dir = self.0.path().display();
        let new = self.0.path().join("ssh.new");
        fs::write(&new, format!("#!/bin/sh\nDIR='{dir}'\n{version}\n{does}\n")).unwrap();
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(&new, &path).unwrap();
        Arc::new(move || Command::new(&path))
    }
}

fn watched(process: Pid) -> Option<OwnedFd> {
    match pidfd_open(process, PidfdFlags::empty()) {
        Err(Errno::SRCH) => None,
        opened => Some(opened.unwrap()),
    }
}

fn is_gone(process: Option<OwnedFd>) {
    let Some(process) = process else { return };
    let limit = Timespec::try_from(LIMIT).unwrap();
    let mut end = [PollFd::new(&process, PollFlags::IN)];
    let ended = retry_on_intr(|| poll(&mut end, Some(&limit))).unwrap();
    assert_eq!(ended, 1, "an ssh lives on");
}

#[test]
fn an_ssh_that_waits_for_something_is_told_and_then_ended() {
    let laptop = Laptop::with(&["Server"]);
    let ssh = laptop.fake_ssh("trap '' TERM\nwhile :; do tail -f /dev/null; done");
    let patience = Patience {
        says_it_waits: Duration::from_millis(50),
        gives_up: Duration::from_millis(100),
    };
    let machine = Machine::new("Server", "far");
    let mut finder = Finder::with(machine, laptop.list(), ssh, patience);
    let waits = "ssh waits for something, maybe a touch of your security key.";
    assert_eq!(no(finder.find()), (FarState::Opening, waits.into()));
    let opening = finder.opening.as_ref().expect("it goes on waiting");
    let ssh = watched(opening.line.process());
    assert_eq!(no(finder.find()), (FarState::NeedsYou, waits.into()));
    is_gone(ssh);
}

#[test]
fn a_laptop_without_ssh_is_told_to_install_it() {
    let laptop = Laptop::with(&["Server"]);
    let nowhere = laptop.0.path().join("no-ssh-here");
    let ssh = Arc::new(move || Command::new(&nowhere));
    let found = no(laptop.finder("Server", ssh).find());
    let why = "ssh is missing on this laptop: install OpenSSH.";
    assert_eq!(found, (FarState::NeedsYou, why.into()));
}

#[test]
fn a_name_is_never_an_option_or_a_command() {
    let laptop = Laptop::with(&["Server"]);
    let started = laptop.0.path().join("started");
    for name in NO_NAMES {
        let ssh = laptop.fake_ssh("echo \"$@\" >> \"$DIR/started\"");
        let machine = Machine::new("Server", name);
        let mut finder = Finder::with(machine, laptop.list(), ssh, Patience::default());
        let (is, why) = no(finder.find());
        assert_eq!(is, FarState::NeedsYou);
        assert!(why.contains("is no name that Clerse gives to ssh"), "{why}");
        assert!(!started.exists(), "ssh was started with {name:?}");
    }

    let far = clerse_far::Machine::start();
    let base = ssh_with(options(&far, far.at()));
    for name in NO_NAMES.iter().filter(|name| !name.contains('\0')) {
        let mut ssh = ssh::to_the_bridge(base(), name, None);
        let words: Vec<_> = ssh.get_args().map(ToOwned::to_owned).collect();
        let [.., end_of_options, last, command] = &words[..] else {
            panic!("{words:?}");
        };
        assert_eq!(
            (end_of_options.to_str(), last.to_str()),
            (Some("--"), Some(*name))
        );
        let fixed = r#"exec "$HOME/.local/lib/clerse/current/clerse-daemon" connect"#;
        assert_eq!(command, fixed, "nothing of the name is in the command");
        ssh.current_dir(laptop.0.path()).stdin(Stdio::null());
        let out = ssh.output().unwrap();
        assert!(!out.status.success());
        assert!(!laptop.0.path().join("made").exists(), "{name:?} ran here");
        assert_eq!(on(&far, "ls -A"), "", "{name:?} ran there");
    }
}

#[test]
fn two_machines_with_equal_chat_numbers_do_not_mix() {
    let (a, b) = (far("allow"), far("allow"));
    let laptop = Laptop::with(&["A", "B", "A again"]);
    let mut windows = [("A", &a), ("B", &b)].map(|(name, far)| {
        let mut w = Window::of(laptop.to(name, far).find());
        let (project, chat) = w.new_chat();
        w.reply_to(chat, &format!("only for {name}"));
        (w, project, chat)
    });
    let chats = windows.each_ref().map(|(_, _, chat)| *chat);
    assert_eq!(chats[0], chats[1], "the test needs equal numbers");
    for ((w, project, _), other) in windows.iter_mut().zip(["B", "A"]) {
        let texts = w.texts(*project);
        assert!(texts.iter().any(|t| t.starts_with("only for")), "{texts:?}");
        assert!(!texts.contains(&format!("only for {other}")), "{texts:?}");
    }

    let keys = windows.each_ref().map(|(w, ..)| {
        let met = w.conn.met.as_ref().unwrap();
        MachineKey::Far(met.machine.clone())
    });
    assert_ne!(keys[0], keys[1]);
    let kept = [&keys[0], &keys[1], &MachineKey::Here].map(|key| {
        let dir = unsent::dir(key).unwrap();
        laptop.0.path().join(dir.strip_prefix(data_dir()).unwrap())
    });
    let (keeper, _said) = Keeper::start(kept[0].clone());
    let chat = Made {
        id: chats[0],
        at: 1,
    };
    let typed = Unsent {
        project: None,
        node: Some(chat),
        what: What::Edit {
            reply: false,
            text: "typed for A".into(),
        },
        wiped: None,
    };
    keeper.keep(vec![typed], 0);
    keeper.done().unwrap();
    assert!(fs::read_dir(&kept[0]).unwrap().count() > 0);
    assert!(!kept[1].exists() && !kept[2].exists(), "it is B's or ours");

    let twice = no(laptop.to("A again", &a).find());
    assert_eq!(twice, (FarState::NeedsYou, "That is A already.".into()));

    let now = Arc::new(Mutex::new(options(&a, a.at())));
    let goes_to = now.clone();
    let changing = move || ssh_with(goes_to.lock().unwrap().clone())();
    let mut finder = laptop.finder("A", Arc::new(changing));
    Window::of(finder.find());
    *now.lock().unwrap() = options(&b, b.at());
    let (is, why) = no(finder.find());
    assert_eq!(is, FarState::NeedsYou);
    assert!(
        why.starts_with("This is another Clerse than before."),
        "{why}"
    );
}

const APP: &str = "CLERSE_TEST_APP_OVER_SSH";

fn an_app(how: &str) {
    let given = std::env::var_os("CLERSE_TEST_SSH").unwrap();
    let given: Vec<String> = serde_json::from_slice(given.as_encoded_bytes()).unwrap();
    let laptop = Laptop::with(&["Server"]);
    let ssh = ssh_with(given.into_iter().map(Into::into).collect());
    let w = Window::of(laptop.finder("Server", ssh).find());
    println!("\nup {}", w.ssh());
    std::io::stdin().read_line(&mut String::new()).unwrap();
    match how {
        "closes" => w.conn.finish(Duration::from_secs(1)),
        "returns" => drop(w),
        _ => panic!("as planned"),
    }
}

#[test]
fn no_ssh_is_left_after_the_app_ends() {
    if let Ok(how) = std::env::var(APP) {
        return an_app(&how);
    }
    let far = far("allow");
    let road = Road::to(far.at());
    let laptop = Laptop::with(&["Server"]);
    let daemon = |laptop: &Laptop| {
        let mut finder = laptop.to("Server", &far);
        Window::of(finder.find()).ask("project.list", json!({}));
        finder.daemon()
    };
    let before = daemon(&laptop);
    for (how, is_dead) in [
        ("closes", false),
        ("returns", false),
        ("panics", false),
        ("is killed", false),
        ("closes", true),
    ] {
        let options = options(&far, road.at());
        let options: Vec<_> = options.iter().map(|o| o.to_str().unwrap()).collect();
        let name = "app::client::remote::tests::no_ssh_is_left_after_the_app_ends";
        let mut app = Command::new(std::env::current_exe().unwrap());
        let app = app.args(["--exact", name, "--nocapture"]).env(APP, how);
        let app = app.env("CLERSE_TEST_SSH", json!(options).to_string());
        let app = app.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut app = app.stderr(Stdio::piped()).spawn().unwrap();
        let says = BufReader::new(app.stdout.take().unwrap()).lines();
        let mut says = says.map_while(Result::ok);
        let Some(ssh) = says.find_map(|line| line.strip_prefix("up ")?.parse().ok()) else {
            let out = app.wait_with_output().unwrap();
            panic!("no app: {}", String::from_utf8_lossy(&out.stderr));
        };
        let ssh = watched(Pid::from_raw(ssh).unwrap());
        assert!(ssh.is_some(), "it runs while the app does");
        if is_dead {
            road.swallow();
        }
        match how {
            "is killed" => app.kill().unwrap(),
            _ => app.stdin.take().unwrap().write_all(b"end\n").unwrap(),
        }
        is_gone(ssh);
        app.wait().unwrap();
        road.cut();
        road.carry_on();
    }
    assert_eq!(daemon(&laptop), before, "the daemon there goes on");
}

#[test]
fn each_failure_of_ssh_has_its_words() {
    use FarState::{NeedsYou, NoClerse, Offline};
    let machine = Machine::new("Server", "far");
    let of = |code, said: &str| match words::of_ssh(&machine, code, said) {
        NoDaemon::Far { is, why } => (is, why),
        other => panic!("{other:?}"),
    };
    let closed = "\r\nConnection closed by UNKNOWN port 65535\r\n";
    let cases = [
        (
            255,
            "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.",
            NeedsYou,
            "Server shows another host key than before. That can be a new system, or \
                    somebody in between. Clerse does not connect.",
        ),
        (
            255,
            "No ED25519 host key is known for far\nHost key verification failed.",
            NeedsYou,
            NOT_KNOWN,
        ),
        (
            255,
            "me@far: Permission denied (publickey).",
            NeedsYou,
            LOCKED,
        ),
        (
            255,
            "Received disconnect: Too many authentication failures",
            NeedsYou,
            LOCKED,
        ),
        (
            255,
            "ssh: Could not resolve hostname far: Name or service not known",
            Offline,
            "Can't reach Server.",
        ),
        (
            255,
            "ssh: connect to host far port 22: Connection timed out",
            Offline,
            "Can't reach Server.",
        ),
        (
            255,
            "ssh: connect to host far port 22: No route to host",
            Offline,
            "Can't reach Server.",
        ),
        (
            255,
            "ssh: connect to host far port 22: Connection refused",
            Offline,
            "Can't reach Server.",
        ),
        (
            255,
            "Timeout, server far not responding.",
            Offline,
            "Can't reach Server.",
        ),
        (
            255,
            "/c line 1: Bad configuration option: x\n/c: terminating, 1 bad options",
            NeedsYou,
            "ssh does not take its settings: /c: terminating, 1 bad options",
        ),
        (
            255,
            "Bad owner or permissions on /c",
            NeedsYou,
            "ssh does not take its settings: Bad owner or permissions on /c",
        ),
        (
            255,
            "kex: \u{1b}[31mreset by peer\n\n",
            Offline,
            "Can't reach Server: kex: [31mreset by peer",
        ),
        (255, "", Offline, "Can't reach Server."),
        (0, "", Offline, "Can't reach Server."),
        (1, "bye", Offline, "Can't reach Server: bye"),
        (
            127,
            "sh: 1: exec: not found",
            NoClerse,
            "Clerse is not on Server yet.",
        ),
        (
            126,
            "sh: 1: exec: Permission denied",
            NoClerse,
            "Clerse is not on Server yet.",
        ),
    ];
    for (code, said, is, why) in cases {
        assert_eq!(of(Some(code), said), (is, why.into()), "{said}");
        if code == 255 && said.contains("Host key") {
            assert_eq!(of(Some(code), &format!("{said}{closed}")), (is, why.into()));
        }
    }
    let (_, long) = of(Some(1), &"x".repeat(1000));
    assert_eq!(long, format!("Can't reach Server: {}", "x".repeat(300)));
}

#[test]
fn an_option_is_given_only_to_an_ssh_that_knows_it() {
    use ssh::version_in;
    assert_eq!(version_in("OpenSSH_10.6p2, OpenSSL 4.1.1"), Some((10, 6)));
    assert_eq!(
        version_in("OpenSSH_8.2p1 Ubuntu-4ubuntu0.5, OpenSSL"),
        Some((8, 2))
    );
    assert_eq!(version_in("OpenSSH_9.6.1, LibreSSL"), Some((9, 6)));
    assert_eq!(version_in("Sun_SSH_1.1"), None);
    for (version, is_new, hides_the_screen) in [
        (Some((10, 0)), true, false),
        (Some((8, 7)), true, false),
        (Some((8, 6)), false, false),
        (Some((8, 3)), false, true),
        (None, false, true),
    ] {
        let ssh = ssh::to_the_bridge(Command::new("ssh"), "far", version);
        let given = |option: &str| ssh.get_args().any(|word| word == option);
        assert!(given("BatchMode=yes") && given("StrictHostKeyChecking=yes"));
        for option in [
            "StdinNull=no",
            "SessionType=default",
            "ForkAfterAuthentication=no",
        ] {
            assert_eq!(given(option), is_new, "{version:?} {option}");
        }
        let env = |name: &str| ssh.get_envs().find(|(k, _)| *k == name).map(|(_, v)| v);
        assert_eq!(env("SSH_ASKPASS_REQUIRE"), Some(Some("never".as_ref())));
        for name in ["DISPLAY", "SSH_ASKPASS"] {
            assert_eq!(
                env(name) == Some(None),
                hides_the_screen,
                "{version:?} {name}"
            );
        }
    }
}
