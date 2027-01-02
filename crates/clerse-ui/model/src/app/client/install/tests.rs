use super::programs::needed_glibc;
use super::*;
use crate::app::client::remote::Finder;
use crate::app::client::remote::tests::{Laptop, Window, no, on, options, ssh_with};
use crate::app::client::{Connection, Incoming};
use crate::state::no_daemon::{FarState, Press};
use clerse_far::{Bare, Line as Road, Way};
use clerse_protocol::{Event, ServerMsg};
use serde_json::json;
use std::fs;
use std::io::{Seek, SeekFrom};
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

const OURS: &str = env!("CARGO_PKG_VERSION");
const PROFILE: &str = "export CLERSE_CLAUDE_BIN=/opt/cli/claude CLERSE_CODEX_BIN=none \
                       CLERSE_AGY_BIN=none FAKE_CLAUDE_FIXTURE=/opt/cli/fixture.ndjson";

fn bare(fixture: &str, more: impl FnOnce(Bare) -> Bare) -> clerse_far::Machine {
    let far = more(clerse_far::Machine::without_daemon(fixture)).start();
    on(
        &far,
        &format!("echo Welcome; echo '{PROFILE}' > .profile; mkdir project"),
    );
    far
}

fn shipped(change: Option<(&str, &str)>) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let daemon = folder.path().join("clerse-daemon");
    fs::copy(clerse_far::daemon(), &daemon).unwrap();
    if let Some((word, other)) = change {
        assert_eq!(word.len(), other.len());
        let change = format!("s/{}/{other}/g", word.replace('.', "\\."));
        let mut sed = Command::new("sed");
        let sed = sed.env("LC_ALL", "C").args(["-i", &change]).arg(&daemon);
        assert!(sed.status().unwrap().success());
        let same = fs::read(clerse_far::daemon()).unwrap() == fs::read(&daemon).unwrap();
        assert!(!same, "{word} is not in the program");
    }
    fs::write(folder.path().join("clerse-shells"), "#!/bin/sh\n").unwrap();
    folder
}

fn of_release(release: &str) -> TempDir {
    shipped(Some((OURS, release)))
}

fn to(laptop: &Laptop, far: &clerse_far::Machine, programs: &TempDir) -> Finder {
    (laptop.to("Server", far)).that_installs_from(programs.path().into())
}

fn settled(finder: &mut Finder) -> (Vec<String>, Result<Connection, NoDaemon>) {
    let mut said = vec![];
    loop {
        match finder.find() {
            Err(NoDaemon::Far {
                is: FarState::Opening,
                why,
            }) => said.push(why),
            found => return (said, found),
        }
    }
}

fn installed(laptop: &Laptop, far: &clerse_far::Machine, programs: &TempDir) -> Window {
    let mut finder = to(laptop, far, programs);
    assert_eq!(no(finder.find()).0, FarState::MayInstall);
    finder.press(Press::Install);
    Window::of(settled(&mut finder).1)
}

impl Window {
    fn hears(&self, is_it: impl Fn(&Event) -> bool) {
        loop {
            if let Incoming::Msg(said) = self.hear()
                && let ServerMsg::Event(said) = *said
                && is_it(&said.event)
            {
                return;
            }
        }
    }
}

fn answers(window: &mut Window) -> (String, i64) {
    let version = window.ask("daemon.version", json!({}));
    let release = version["version"].as_str().unwrap().to_owned();
    (release, version["pid"].as_i64().unwrap())
}

fn runs_there(laptop: &Laptop, far: &clerse_far::Machine) -> (String, i64) {
    answers(&mut Window::of(laptop.to("Server", far).find()))
}

fn in_root(far: &clerse_far::Machine) -> Vec<String> {
    let all = on(far, "ls -A .local/lib/clerse 2>/dev/null; :");
    all.lines().map(str::to_owned).collect()
}

fn why(updated: Updated) -> String {
    match updated {
        Updated::No(why) => why,
        Updated::Waits(what) => panic!("it waits: {what}"),
        Updated::Done => panic!("it was updated"),
    }
}

#[test]
fn clerse_installs_itself_after_one_question_and_answers_the_first_message() {
    let far = bare("allow", |far| far);
    let laptop = Laptop::with(&["Server"]);
    let programs = shipped(None);
    let mut finder = to(&laptop, &far, &programs);
    let asks = finder.find().map(|_| ()).unwrap_err();
    assert_eq!(asks.offers(), Some(Press::Install));
    let question = asks.why();
    for part in [
        "Clerse is not on Server yet.",
        "clerse-daemon and clerse-shells (",
        " MB) into ~/.local/lib/clerse",
        "without root",
        "in the background",
        "To remove it",
    ] {
        assert!(question.contains(part), "{part} is missing: {question}");
    }
    let nothing_new = on(&far, "ls -A");
    assert_eq!(nothing_new, ".profile\nproject\n", "nothing without a yes");

    finder.press(Press::Install);
    let (said, found) = settled(&mut finder);
    assert!(
        said.iter()
            .any(|s| s.starts_with("Copying Clerse to Server ("))
    );
    let mut window = Window::of(found);
    let (_, chat) = window.new_chat();
    assert_eq!(window.reply_to(chat, "hello there"), "clerse-ok");

    let build = on(&far, "readlink .local/lib/clerse/current");
    let sums = "cd .local/lib/clerse/current; sha256sum clerse-daemon clerse-shells | sha256sum";
    assert!(on(&far, sums).starts_with(build.trim()));
    let modes = on(
        &far,
        "stat -c %a .local/lib/clerse/current/clerse-daemon .local/share/clerse",
    );
    assert_eq!(modes, "700\n700\n");
    assert_eq!(in_root(&far).len(), 4, "the build, two links and the lock");
}

#[test]
fn the_daemon_there_outlives_the_connection_and_is_started_again_without_a_question() {
    let far = bare("allow", |far| far);
    let laptop = Laptop::with(&["Server"]);
    let programs = shipped(None);
    let mut window = installed(&laptop, &far, &programs);
    let (_, pid) = answers(&mut window);
    window.conn.finish(Duration::from_secs(1));
    drop(window);
    let (said, found) = settled(&mut to(&laptop, &far, &programs));
    assert_eq!(said, [""; 0], "it runs on");
    let mut window = Window::of(found);
    assert_eq!(answers(&mut window).1, pid);

    on(&far, &format!("kill {pid}"));
    while !matches!(window.hear(), Incoming::Closed(_)) {}
    let (said, found) = settled(&mut laptop.to("Server", &far));
    assert!(
        said.iter().any(|s| s == "Starting Clerse on Server…"),
        "{said:?}"
    );
    assert_ne!(answers(&mut Window::of(found)).1, pid);
}

#[test]
fn an_update_waits_for_a_running_reply_and_then_comes_without_a_question() {
    let far = bare("deny", |far| far);
    let laptop = Laptop::with(&["Server"]);
    let mut window = installed(&laptop, &far, &of_release("0.0.1"));
    let (_, chat) = window.new_chat();
    let sent = window.ask("turn.send", json!({"node_id": chat, "prompt": "write"}));

    let programs = shipped(None);
    let mut finder = to(&laptop, &far, &programs);
    let mut window = Window::of(finder.find());
    let (release, old) = answers(&mut window);
    assert_eq!(release, "0.0.1");
    let updater = finder.updater().expect("the daemon there is older");
    let Updated::Waits(what) = updater.update() else {
        panic!("it does not wait");
    };
    assert_eq!(what, "An update waits: 1 reply runs.");
    assert_eq!(answers(&mut window), ("0.0.1".into(), old));

    let reply = &sent["assistant_node"]["id"];
    window.ask("turn.cancel", json!({"node_id": reply}));
    window.hears(|event| {
        matches!(
            event,
            Event::ProjectActivity {
                running_since: None,
                ..
            }
        )
    });
    assert!(matches!(updater.update(), Updated::Done));
    let mut now = Window::of(settled(&mut finder).1);
    assert_eq!(answers(&mut now).0, OURS);
    assert!(finder.updater().is_none(), "nothing is left to do");
}

struct Updates {
    far: clerse_far::Machine,
    laptop: Laptop,
    pid: i64,
}

impl Updates {
    fn on(more: impl FnOnce(Bare) -> Bare) -> Updates {
        let far = bare("allow", more);
        let laptop = Laptop::with(&["Server"]);
        let mut window = installed(&laptop, &far, &of_release("0.0.1"));
        let (_, pid) = answers(&mut window);
        Updates { far, laptop, pid }
    }

    fn updater(&self, programs: &TempDir) -> Updater {
        let mut finder = to(&self.laptop, &self.far, programs);
        Window::of(finder.find());
        finder.updater().expect("the daemon there is older")
    }

    fn the_old_one_runs_on(&self) {
        let runs = runs_there(&self.laptop, &self.far);
        assert_eq!(runs, ("0.0.1".into(), self.pid));
        assert_eq!(in_root(&self.far).len(), 4, "no part is left");
    }
}

#[test]
fn a_copy_that_is_cut_changes_nothing_and_the_next_one_works() {
    let there = Updates::on(|far| far);
    let programs = shipped(None);
    let mut updater = there.updater(&programs);
    let road = Road::to(there.far.at());
    updater.reach.ssh = ssh_with(options(&there.far, road.at()));
    road.cut_after(Way::There, 400_000);
    let why = why(updater.update());
    assert!(why.starts_with("Can't reach Server"), "{why}");
    let runs = runs_there(&there.laptop, &there.far);
    assert_eq!(runs, ("0.0.1".into(), there.pid));
    assert!(matches!(updater.update(), Updated::Done));
}

#[test]
fn a_copy_with_another_checksum_is_thrown_away() {
    let there = Updates::on(|far| far);
    let programs = shipped(None);
    let updater = there.updater(&programs);
    updater.shipped.programs().unwrap().unwrap();
    let mut file = (fs::OpenOptions::new().write(true))
        .open(programs.path().join("clerse-daemon"))
        .unwrap();
    file.seek(SeekFrom::Start(5_000)).unwrap();
    file.write_all(b"other bytes").unwrap();
    let why = why(updater.update());
    assert!(
        why.contains("what arrived there is not what was sent"),
        "{why}"
    );
    there.the_old_one_runs_on();
}

#[test]
fn a_full_disk_stops_the_copy_and_nothing_else() {
    let one = fs::metadata(clerse_far::daemon()).unwrap().len();
    let lies = "#!/bin/sh\necho disk 9999999 1 9999998 1% /\n";
    let small = |far: Bare| far.room(one * 3 / 2).stand_in("/usr/bin/df", lies);
    let there = Updates::on(small);
    let why = why(there.updater(&shipped(None)).update());
    assert!(why.contains("No space left on device"), "{why}");
    there.the_old_one_runs_on();
}

#[test]
fn a_new_version_that_does_not_start_leaves_the_old_one_answering() {
    let there = Updates::on(|far| far);
    let broken = shipped(Some(("INSERT INTO event_runs", "INSERT INTO event_nope")));
    let why = why(there.updater(&broken).update());
    assert!(
        why.contains("does not start") && why.contains("runs again"),
        "{why}"
    );
    assert_eq!(runs_there(&there.laptop, &there.far).0, "0.0.1");
}

#[test]
fn a_machine_that_cannot_run_clerse_is_told_before_anything_is_copied() {
    let programs = shipped(None);
    let (major, minor) = needed_glibc(&File::open(clerse_far::daemon()).unwrap()).unwrap();
    let needs = format!("Clerse needs glibc {major}.{minor}, Server has");
    let uname = "/usr/bin/uname";
    let getconf = "/usr/bin/getconf";
    let arm = "#!/bin/sh\n[ \"$1\" = -s ] && echo Linux || echo aarch64\n";
    let cases = [
        (
            uname,
            arm,
            "Clerse needs Linux x86_64, Server has Linux aarch64.".into(),
        ),
        (
            getconf,
            "#!/bin/sh\necho glibc 2.4\n",
            format!("{needs} 2.4."),
        ),
        (getconf, "#!/bin/sh\nexit 1\n", format!("{needs} none.")),
    ];
    for (program, script, expected) in cases {
        let far = bare("allow", |far| far.stand_in(program, script));
        let laptop = Laptop::with(&["Server"]);
        let (is, why) = no(to(&laptop, &far, &programs).find());
        assert_eq!(is, FarState::NeedsYou);
        assert!(why.starts_with(&expected), "{why}");
        assert_eq!(on(&far, "ls -A"), ".profile\nproject\n");
    }
    let far = bare("allow", |far| far.room(1_000_000));
    let laptop = Laptop::with(&["Server"]);
    let (_, why) = no(to(&laptop, &far, &programs).find());
    assert!(why.contains("1 MB are free. Nothing was copied."), "{why}");
}

#[test]
fn a_newer_daemon_there_is_left_alone() {
    let far = bare("allow", |far| far);
    let laptop = Laptop::with(&["Server"]);
    let mut window = installed(&laptop, &far, &of_release("9.9.9"));
    let (release, pid) = answers(&mut window);
    assert_eq!(release, "9.9.9");
    let before = in_root(&far);
    let programs = shipped(None);
    let mut finder = to(&laptop, &far, &programs);
    Window::of(finder.find());
    assert!(finder.updater().is_none(), "never back to an older one");

    for force in [false, true] {
        let reach = Reach {
            machine: Machine::new("Server", "far"),
            ssh: ssh_with(options(&far, far.at())),
            version: None,
            patience: Patience::default(),
        };
        let programs = Shipped::in_folder(programs.path().into())
            .programs()
            .unwrap()
            .unwrap();
        let end = reach.install(&What::Put { programs, force }, &|_| {});
        assert!(matches!(end, End::Newer));
        assert_eq!(runs_there(&laptop, &far), ("9.9.9".into(), pid));
    }
    assert_eq!(
        on(&far, "readlink .local/lib/clerse/current").trim(),
        before[0]
    );
}

const LOOKED: &str = "echo 'clerse_system Linux x86_64'; echo 'clerse_glibc glibc 9.9'; \
                      echo 'clerse_sha256sum /bin/x'; echo clerse_looked yes";

const SOON: Duration = Duration::from_secs(1);

#[test]
fn a_far_side_that_answers_nonsense_or_without_end_is_given_up() {
    let laptop = Laptop::with(&["Server"]);
    let programs = shipped(None);
    let programs = Arc::new(Programs::in_folder(programs.path()).unwrap());
    let nonsense = "the far side may say anything";
    let cases = [
        "yes".to_owned(),
        format!("{LOOKED}; yes"),
        format!("{LOOKED}; echo '{nonsense}'; cat >/dev/null"),
        "exec sleep 600".into(),
        "exec yes clerse_system".into(),
        "exec yes '{\"clerse_install\":1,\"is\":\"doing\"}'".into(),
        "echo '{\"clerse_install\":1,\"is\":5}'".into(),
        "exec yes '{\"clerse_install\":2,\"is\":\"done\"}'".into(),
    ];
    for does in cases {
        let reach = Reach {
            machine: Machine::new("Server", "far"),
            ssh: laptop.fake_ssh(&does),
            version: None,
            patience: Patience {
                silent: SOON,
                longest: 2 * SOON,
            },
        };
        let force = false;
        let programs = programs.clone();
        let end = reach.install(&What::Put { programs, force }, &|_| {});
        assert!(matches!(end, End::Failed(_)), "{does}");
        let end = reach.install(&What::Start, &|_| {});
        assert!(matches!(end, End::Failed(_)), "{does}");
    }
}

#[test]
fn what_the_far_side_says_is_never_part_of_a_command() {
    let laptop = Laptop::with(&["Server"]);
    let programs = shipped(None);
    let programs = Arc::new(Programs::in_folder(programs.path()).unwrap());
    let does = "echo \"$@\" >> \"$DIR/commands\"; cat >/dev/null; \
                echo \"clerse_room '; touch /tmp/evil; '\"; ";
    let reach = Reach {
        machine: Machine::new("Server", "far"),
        ssh: laptop.fake_ssh(&format!("{does}{LOOKED}")),
        version: None,
        patience: Patience::default(),
    };
    let force = false;
    reach.install(&What::Put { programs, force }, &|_| {});
    let commands = fs::read_to_string(laptop.list().with_file_name("commands")).unwrap();
    assert!(commands.contains("clerse_looked"), "{commands}");
    assert!(!commands.contains("evil"), "{commands}");
}

#[test]
fn the_glibc_a_program_needs_is_the_one_that_needs_sh_finds() {
    let needs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../dev/packaging/needs.sh");
    for program in [clerse_far::daemon(), Path::new("/usr/bin/bash")] {
        let said = Command::new(&needs).arg(program).output().unwrap();
        let said = String::from_utf8(said.stdout).unwrap();
        let found = said.split_once(": glibc ").unwrap().1;
        let found = number(found.split(' ').next().unwrap()).unwrap();
        let read = needed_glibc(&File::open(program).unwrap()).unwrap();
        assert_eq!(read, found, "{said}");
    }
    let script = tempfile::NamedTempFile::new().unwrap();
    fs::write(script.path(), "#!/bin/sh\n").unwrap();
    assert!(needed_glibc(script.as_file()).is_err());
}

#[test]
fn the_row_of_df_is_read_whatever_the_disk_is_called() {
    let free = |row| free_bytes(row);
    assert_eq!(free("/dev/a 100 40 60 40% /home"), Some(60 * 1024));
    assert_eq!(
        free("//server/my disk 100 40 60 40% /my home"),
        Some(60 * 1024)
    );
    for nonsense in ["", "60%", "a b c d%", "- - 99999999999999999999 1%"] {
        assert_eq!(free(nonsense), None, "{nonsense}");
    }
}
