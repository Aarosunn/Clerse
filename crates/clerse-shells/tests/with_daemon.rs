#![cfg(target_os = "linux")]

use clerse_daemon::{Config, GUARD_ARG};
use clerse_protocol::keeper;
use clerse_protocol::{
    ErrorCode, Event, Outcome, Response, RpcError, ServerMsg, ShellName, Terminal, TerminalBytes,
    TerminalOutput, TerminalState, encode, key_path,
};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const KEEPER: &str = env!("CARGO_BIN_EXE_clerse-shells");
const THIS_TEST: &str = "this_program_is_the_daemon_its_guard_and_what_asks";
const RUNS_AS: &str = "CLERSE_TEST_RUNS_AS";
const INSTALLED_AS: &str = "CLERSE_TEST_INSTALLED_AS";
const FOLDER: &str = "CLERSE_TEST_FOLDER";
const ANSWERS: &str = "CLERSE_TEST_ANSWERS";
const DAEMON: &str = "daemon";
const ASKER: &str = "asker";
const HANGS: Duration = Duration::from_secs(60);
const PROMPT: &str = "<prompt>";
const PASSWORD: &str = "a-made-up-password";

fn path_in(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap().into()
}

#[test]
fn this_program_is_the_daemon_its_guard_and_what_asks() {
    let Ok(runs_as) = std::env::var(RUNS_AS) else {
        return;
    };
    match runs_as.as_str() {
        DAEMON => runs_the_daemon(&path_in(FOLDER), path_in(INSTALLED_AS)),
        GUARD_ARG => drop(clerse_daemon::guard()),
        ASKER => asks_both(&path_in(FOLDER), &path_in(ANSWERS)),
        other => panic!("this program is no {other}"),
    }
}

fn runs_the_daemon(folder: &Path, program: PathBuf) {
    clerse_daemon::guard_with(program.clone());
    let config = Config {
        socket: folder.join("run/s"),
        db_path: folder.join("data/canvas.db"),
        clerse_home: folder.join("clerse-home"),
        claude_bin: folder.join("claude"),
        codex_bin: None,
        find_agy: Arc::new(|| None),
        transcripts_dir: folder.join("transcripts"),
        trash: None,
        agent_tools: Some(program),
    };
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = runtime.worker_threads(2).enable_all().build().unwrap();
    runtime.block_on(clerse_daemon::run(config)).unwrap();
}

fn connects_to(socket: &Path) -> std::io::Result<BufReader<UnixStream>> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(HANGS))?;
    stream.set_write_timeout(Some(HANGS))?;
    Ok(BufReader::new(stream))
}

fn key(folder: &Path) -> String {
    std::fs::read_to_string(key_path(&folder.join("run/s"))).unwrap()
}

fn asks_both(folder: &Path, answers: &Path) {
    let mut daemon = connects_to(&folder.join("run/s")).unwrap();
    for call in [
        json!({"id": 1, "method": "daemon.version", "params": {"key": key(folder)}}),
        json!({"id": 2, "method": "terminal.list", "params": {"project_id": 1}}),
    ] {
        writeln!(daemon.get_mut(), "{call}").unwrap();
    }
    let of_the_daemon = loop {
        let mut line = String::new();
        assert!(daemon.read_line(&mut line).unwrap() > 0);
        let line: Value = serde_json::from_str(&line).unwrap();
        if line["id"] == 2 {
            break line;
        }
    };
    let mut keeper = connects_to(&folder.join("data/shells.sock")).unwrap();
    let hello = keeper::Request {
        id: 2,
        call: keeper::Call::Hello {},
    };
    keeper
        .get_mut()
        .write_all(encode(&hello).as_bytes())
        .unwrap();
    let mut of_the_keeper = String::new();
    keeper.read_line(&mut of_the_keeper).unwrap();
    let of_the_keeper: Value = serde_json::from_str(&of_the_keeper).unwrap();
    let unfinished = answers.with_extension("new");
    let both = json!([of_the_daemon, of_the_keeper]).to_string();
    std::fs::write(&unfinished, both).unwrap();
    std::fs::rename(unfinished, answers).unwrap();
}

fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let began = Instant::now();
    while !is_so() {
        assert!(began.elapsed() < HANGS, "{what} does not come");
        std::thread::yield_now();
    }
}

fn parent_of_a_living(pid: i32) -> Option<i32> {
    let text = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let text = String::from_utf8_lossy(&text).into_owned();
    let (_, fields) = text.rsplit_once(')')?;
    let mut fields = fields.split_whitespace();
    let has_ended = fields.next()? == "Z";
    fields.next()?.parse().ok().filter(|_| !has_ended)
}

fn lives(pid: i32) -> bool {
    parent_of_a_living(pid).is_some()
}

fn hangs_below(pid: i32, above: i32) -> bool {
    let mut line = std::iter::successors(Some(pid), |&pid| parent_of_a_living(pid));
    line.any(|pid| pid == above)
}

fn sends(pid: i32, signal: Signal) {
    kill_process(Pid::from_raw(pid).unwrap(), signal).unwrap();
}

struct Stage {
    folder: TempDir,
}

impl Stage {
    fn new() -> Self {
        let mut folder = tempfile::Builder::new();
        let folder = folder.prefix("kd").tempdir_in("/tmp").unwrap();
        let stage = Self { folder };
        for name in ["home", "proj", "data", "bin", "newer"] {
            std::fs::create_dir(stage.file(name)).unwrap();
        }
        let at = |name: &str| stage.file(name).display().to_string();
        let (folder, this) = (at(""), std::env::current_exe().unwrap());
        let daemon = format!(
            "#!/bin/sh\nexport HOME='{home}' {FOLDER}='{folder}' {INSTALLED_AS}=\"$0\"\n\
             export {RUNS_AS}=\"${{1:-{DAEMON}}}\" {ANSWERS}=\"$2\"\n\
             exec '{this}' --exact {THIS_TEST} --nocapture\n",
            home = at("home"),
            this = this.display(),
        );
        for installed in ["bin", "newer"] {
            stage.writes_program(&format!("{installed}/clerse-daemon"), &daemon);
        }
        std::fs::copy(KEEPER, stage.file("bin/clerse-shells")).unwrap();
        let newer_keeper = format!("#!/bin/sh\necho started > '{}'\nexit 1\n", at("started"));
        stage.writes_program("newer/clerse-shells", &newer_keeper);
        let claude = format!(
            "#!/bin/sh\n'{program}' {ASKER} '{answers}'\n\
             echo $$ > '{cli}.new'\nmv '{cli}.new' '{cli}'\n\
             while read -r line; do :; done\n",
            program = at("bin/clerse-daemon"),
            answers = at("agent"),
            cli = at("cli"),
        );
        stage.writes_program("claude", &claude);
        stage
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn writes_program(&self, name: &str, text: &str) {
        let program = self.file(name);
        std::fs::write(&program, text).unwrap();
        std::fs::set_permissions(&program, PermissionsExt::from_mode(0o700)).unwrap();
    }

    fn starts(&self, installed: &str) -> Child {
        let mut log = std::fs::File::options();
        let log = log.create(true).append(true).open(self.file("log"));
        Command::new(self.file(installed).join("clerse-daemon"))
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log.unwrap())
            .spawn()
            .unwrap()
    }

    fn window(&self) -> Window {
        let socket = self.file("run/s");
        wait_until("the daemon", || connects_to(&socket).is_ok());
        let mut window = Window {
            stream: connects_to(&socket).unwrap(),
            last: 0,
            told: VecDeque::new(),
            project: 0,
        };
        window.asks("daemon.version", json!({"key": key(self.folder.path())}));
        let project = window.asks("project.add", json!({"path": self.file("proj")}));
        window.project = project["id"].as_i64().unwrap();
        window.asks("events.subscribe", json!({"project_id": window.project}));
        window
    }

    fn processes(&self) -> Vec<i32> {
        let folder = self.folder.path().as_os_str().as_encoded_bytes();
        let names_it = |pid: &i32| {
            ["cmdline", "environ"].iter().any(|what| {
                let text = std::fs::read(format!("/proc/{pid}/{what}")).unwrap_or_default();
                text.windows(folder.len()).any(|at| at == folder)
            })
        };
        let all = std::fs::read_dir("/proc").unwrap();
        let all = all.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok());
        all.filter(|pid| names_it(pid) && lives(*pid)).collect()
    }

    fn keeper(&self) -> i32 {
        let is_keeper = |pid: &i32| {
            let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            line.starts_with(b"clerse-shells\0")
        };
        let mut keepers = self.processes();
        keepers.retain(is_keeper);
        assert_eq!(keepers.len(), 1, "a single keeper");
        keepers[0]
    }

    fn answers(&self, who: &str) -> [Result<Value, ErrorCode>; 2] {
        let file = self.file(who);
        wait_until("what the two said", || file.exists());
        let answers = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        let answers: [Response; 2] = serde_json::from_slice(&answers).unwrap();
        answers.map(|answer| match answer.outcome {
            Outcome::Result(value) => Ok(value),
            Outcome::Error(why) => Err(why.code),
        })
    }

    fn cli(&self) -> i32 {
        let file = self.file("cli");
        wait_until("the CLI", || file.exists());
        let pid = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        pid.trim().parse().unwrap()
    }

    fn has_stored(&self, words: &str) -> bool {
        let files = std::fs::read_dir(self.file("data")).unwrap();
        let files = files.map(|file| file.unwrap().path());
        let files: Vec<_> = files.chain([self.file("log")]).collect();
        let has = |file: &PathBuf| {
            let bytes = std::fs::read(file).unwrap_or_default();
            bytes.windows(words.len()).any(|at| at == words.as_bytes())
        };
        files.iter().any(has)
    }

    fn only_the_keeper_is_left(&self) {
        let keeper = self.keeper();
        wait_until("the end of all others", || self.processes() == [keeper]);
        sends(keeper, Signal::KILL);
        wait_until("the end of the keeper", || self.processes().is_empty());
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let began = Instant::now();
        loop {
            let left = self.processes();
            if left.is_empty() || began.elapsed() > HANGS {
                return;
            }
            for pid in left.into_iter().filter_map(Pid::from_raw) {
                let _it_has_ended = kill_process(pid, Signal::KILL);
            }
        }
    }
}

struct Window {
    stream: BufReader<UnixStream>,
    last: u64,
    told: VecDeque<Event>,
    project: i64,
}

impl Window {
    fn hears(&mut self) -> Option<Response> {
        let mut line = String::new();
        let read = self.stream.read_line(&mut line);
        let read = read.expect("the daemon says something in time");
        assert!(read > 0, "the daemon ended the connection");
        let Ok(said) = serde_json::from_str(&line) else {
            panic!("the daemon says what does not read");
        };
        match said {
            ServerMsg::Response(response) => return Some(response),
            ServerMsg::Event(msg) => self.told.push_back(msg.event),
        }
        None
    }

    fn try_asks(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.last += 1;
        let call = json!({"id": self.last, "method": method, "params": params});
        writeln!(self.stream.get_mut(), "{call}").unwrap();
        let answer = loop {
            if let Some(answer) = self.hears() {
                break answer;
            }
        };
        assert_eq!(answer.id, self.last);
        match answer.outcome {
            Outcome::Result(value) => Ok(value),
            Outcome::Error(why) => Err(why),
        }
    }

    fn asks(&mut self, method: &str, params: Value) -> Value {
        let answer = self.try_asks(method, params);
        answer.unwrap_or_else(|why| panic!("{method}: {why:?}"))
    }

    fn until_told(&mut self, what: &str, is_it: impl Fn(&Event) -> bool) {
        let began = Instant::now();
        loop {
            while let Some(event) = self.told.pop_front() {
                if is_it(&event) {
                    return;
                }
            }
            assert!(began.elapsed() < HANGS, "nobody told of {what}");
            self.hears();
        }
    }

    fn until_told_of(&mut self, what: &str, is_it: impl Fn(&Terminal) -> bool) {
        self.until_told(
            what,
            |event| matches!(event, Event::TerminalUpdated { terminal } if is_it(terminal)),
        );
    }

    fn opens(&mut self) -> Terminal {
        let size = json!({"project_id": self.project, "cols": 80, "rows": 24});
        let opened = self.asks("terminal.open", size);
        let opened: Terminal = serde_json::from_value(opened).unwrap();
        let is_it = |told: &Terminal| told.shell == opened.shell && told.state == opened.state;
        self.until_told_of("the new terminal", is_it);
        opened
    }

    fn renames(&mut self, terminal: &Terminal, name: &str) {
        let to = json!({"terminal_id": terminal.id, "name": name});
        self.asks("terminal.rename", to);
        self.until_told_of("the name", |told| {
            told.name.as_deref() == Some(name) && told.state == TerminalState::Open
        });
    }

    fn closes(&mut self, terminal: &Terminal) {
        let it = json!({"terminal_id": terminal.id, "anyway": true});
        assert_eq!(self.asks("terminal.close", it), Value::Null);
        self.until_told("the close", |event| {
            matches!(event, Event::TerminalClosed { terminal_id, .. } if *terminal_id == terminal.id)
        });
    }

    fn list(&mut self) -> Vec<Terminal> {
        let of = json!({"project_id": self.project});
        serde_json::from_value(self.asks("terminal.list", of)).unwrap()
    }

    fn sends_a_message(&mut self, after: Option<i64>) -> i64 {
        let after = after.unwrap_or_else(|| {
            let new = self.asks("branch.create", json!({"project_id": self.project}));
            new["id"].as_i64().unwrap()
        });
        let started = self.asks("turn.send", json!({"node_id": after, "prompt": "go"}));
        started["assistant_node"]["id"].as_i64().unwrap()
    }

    fn until_no_reply_runs(&mut self) {
        let began = Instant::now();
        while self.asks("daemon.version", json!({}))["turns"] != 0 {
            assert!(began.elapsed() < HANGS, "the reply does not end");
        }
    }

    fn sends(&mut self, id: u64, method: &str, params: Value) {
        let call = json!({"id": id, "method": method, "params": params});
        writeln!(self.stream.get_mut(), "{call}").unwrap();
    }

    fn next_answer(&mut self) -> Response {
        loop {
            if let Some(answer) = self.hears() {
                return answer;
            }
        }
    }

    fn stops(mut self) {
        self.asks("daemon.stop", json!({}));
    }
}

struct Reader {
    shell: ShellName,
    at: u64,
    unread: String,
    all: Vec<u8>,
}

fn bytes(shown: &TerminalOutput) -> Vec<u8> {
    let pieces = shown.shown.pieces.iter();
    pieces.flat_map(|piece| piece.data.0.clone()).collect()
}

impl Reader {
    fn at_a_plain_prompt(window: &mut Window, terminal: &Terminal) -> Self {
        let mut reader = Self {
            shell: terminal.shell.clone(),
            at: 0,
            unread: String::new(),
            all: vec![],
        };
        reader.types(window, "exec env ENV= PS1='<pro''mpt>' /bin/sh\n");
        reader.until(window, PROMPT);
        reader.runs(window, "set +o emacs +o vi; stty -echo");
        reader
    }

    fn types(&self, window: &mut Window, keys: &str) {
        let data = TerminalBytes(keys.into());
        let keys = json!({"shell": self.shell, "data": data});
        window.asks("terminal.write", keys);
    }

    fn until(&mut self, window: &mut Window, mark: &str) -> String {
        loop {
            if let Some((before, after)) = self.unread.split_once(mark) {
                let (before, after) = (before.to_owned(), after.to_owned());
                self.unread = after;
                return before;
            }
            let more = json!({"shell": self.shell, "from": self.at, "wait": true});
            let more = window.asks("terminal.read", more);
            let more: TerminalOutput = serde_json::from_value(more).unwrap();
            let shown = bytes(&more);
            assert!(!shown.is_empty(), "{mark:?} does not come");
            assert_eq!(more.shown.from, self.at, "a gap");
            assert_eq!(more.shown.end, self.at + shown.len() as u64);
            self.at = more.shown.end;
            self.unread += &String::from_utf8(shown.clone()).unwrap();
            self.all.extend(shown);
        }
    }

    fn runs(&mut self, window: &mut Window, line: &str) -> String {
        self.types(window, &format!("{line}\n"));
        self.until(window, PROMPT)
    }

    fn pid(&mut self, window: &mut Window) -> i32 {
        self.runs(window, "echo $$").trim().parse().unwrap()
    }
}

fn says(fifo: &Path, word: &str) {
    let fifo = std::fs::File::options().read(true).write(true).open(fifo);
    writeln!(fifo.unwrap(), "{word}").unwrap();
}

#[test]
fn a_shell_goes_on_through_a_stop_a_kill_and_an_update_of_the_daemon() {
    let stage = Stage::new();
    let mut daemon = stage.starts("bin");
    let mut window = stage.window();
    let terminal = window.opens();
    let mut reader = Reader::at_a_plain_prompt(&mut window, &terminal);
    let (shell, keeper) = (reader.pid(&mut window), stage.keeper());
    let words = stage.file("words");
    let fifo = words.display();
    reader.runs(&mut window, &format!("mkfifo {fifo}; exec 3<>{fifo}"));
    reader.runs(&mut window, &format!(": {PASSWORD}"));
    reader.types(
        &mut window,
        "echo ready; while read -r word <&3; do echo \"<$word>\"; done\n",
    );
    reader.until(&mut window, "ready\r\n");

    for (end, next) in [("stop", "bin"), ("kill", "bin"), ("update", "newer")] {
        match end {
            "kill" => daemon.kill().unwrap(),
            _ => window.stops(),
        }
        daemon.wait().unwrap();
        says(&words, end);
        daemon = stage.starts(next);
        window = stage.window();
        window.renames(&terminal, end);
        assert_eq!(reader.until(&mut window, &format!("<{end}>\r\n")), "");
        let listed = window.list();
        let listed: Vec<_> = listed.iter().map(|one| (one.id, &one.shell)).collect();
        assert_eq!(listed, [(terminal.id, &terminal.shell)], "{end}");
        assert_eq!((stage.keeper(), lives(shell)), (keeper, true), "{end}");
    }
    let started = stage.file("started");
    assert!(!started.exists(), "the newer keeper waits for its turn");
    let whole = json!({"shell": terminal.shell});
    let whole = stage.window().asks("terminal.read", whole);
    let whole = bytes(&serde_json::from_value(whole).unwrap());
    assert!(whole == reader.all, "another window sees the same");

    window.closes(&terminal);
    assert!(!lives(shell));
    window.stops();
    assert!(daemon.wait().unwrap().success());
    for words in ["terminal_updated", "terminal_closed", PASSWORD] {
        assert!(!stage.has_stored(words), "{words} is written down");
    }
    stage.only_the_keeper_is_left();
}

#[test]
fn the_end_of_the_keeper_is_told_and_a_start_brings_a_new_shell() {
    let stage = Stage::new();
    let mut daemon = stage.starts("bin");
    let mut window = stage.window();
    let old = window.opens();
    let mut reader = Reader::at_a_plain_prompt(&mut window, &old);
    let shell = reader.pid(&mut window);
    sends(stage.keeper(), Signal::KILL);
    window.until_told_of("the loss", |told| {
        told.shell == old.shell && told.state == TerminalState::Lost
    });
    wait_until("the end of the old shell", || !lives(shell));

    let again = json!({"terminal_id": old.id, "cols": 90, "rows": 30});
    let new = window.asks("terminal.start", again);
    let new: Terminal = serde_json::from_value(new).unwrap();
    assert_eq!((new.id, &new.folder), (old.id, &old.folder));
    assert_ne!(new.shell, old.shell);
    window.until_told_of("the new shell", |told| {
        told.shell == new.shell && told.state == TerminalState::Open
    });
    let mut reader = Reader::at_a_plain_prompt(&mut window, &new);
    assert_eq!(reader.runs(&mut window, "stty size"), "30 90\r\n");
    window.closes(&new);
    window.stops();
    assert!(daemon.wait().unwrap().success());
    stage.only_the_keeper_is_left();
}

fn the_agent_gets_in_nowhere(stage: &Stage) {
    let refused = || Err(ErrorCode::NotAllowed);
    assert_eq!(stage.answers("agent"), [refused(), refused()]);
}

fn the_user_gets_in(stage: &Stage, window: &mut Window, reader: &mut Reader) {
    let (program, answers) = (stage.file("bin/clerse-daemon"), stage.file("user"));
    let asks = format!("{} {ASKER} {}", program.display(), answers.display());
    reader.runs(window, &asks);
    let [daemon, keeper] = stage.answers("user");
    let daemon: Vec<Terminal> = serde_json::from_value(daemon.unwrap()).unwrap();
    assert_eq!(daemon.len(), 1);
    assert_eq!(daemon[0].shell, reader.shell);
    assert_eq!(keeper, Err(ErrorCode::NotAllowed));
}

#[test]
fn what_an_agent_runs_gets_in_nowhere_and_ends_no_shell() {
    let stage = Stage::new();
    let mut daemon = stage.starts("bin");
    let mut window = stage.window();
    let terminal = window.opens();
    let mut reader = Reader::at_a_plain_prompt(&mut window, &terminal);
    let shell = reader.pid(&mut window);
    the_user_gets_in(&stage, &mut window, &mut reader);

    let reply = window.sends_a_message(None);
    the_agent_gets_in_nowhere(&stage);
    let cli = stage.cli();
    window.asks("turn.cancel", json!({"node_id": reply}));
    wait_until("the end of the stopped CLI", || !lives(cli));
    window.until_no_reply_runs();
    assert_eq!(reader.pid(&mut window), shell);

    window.sends_a_message(Some(reply));
    the_agent_gets_in_nowhere(&stage);
    let cli = stage.cli();
    daemon.kill().unwrap();
    daemon.wait().unwrap();
    wait_until("the guard has ended the CLI", || !lives(cli));
    daemon = stage.starts("bin");
    window = stage.window();
    assert_eq!(reader.pid(&mut window), shell);
    the_user_gets_in(&stage, &mut window, &mut reader);

    let words = stage.file("words");
    let (fifo, program) = (words.display(), stage.file("bin/clerse-daemon"));
    reader.runs(&mut window, &format!("mkfifo {fifo}; exec 3<>{fifo}"));
    reader.types(
        &mut window,
        &format!(
            "echo ready; read -r word <&3; setsid -w {} </dev/null >/dev/null 2>&1 &\n",
            program.display()
        ),
    );
    reader.until(&mut window, "ready\r\n");
    window.stops();
    assert!(daemon.wait().unwrap().success());
    says(&words, "go");
    window = stage.window();
    reader.until(&mut window, PROMPT);
    let version = window.asks("daemon.version", json!({}));
    let from_the_terminal = version["pid"].as_i64().unwrap() as i32;
    assert!(hangs_below(from_the_terminal, stage.keeper()));
    the_user_gets_in(&stage, &mut window, &mut reader);
    window.sends_a_message(None);
    the_agent_gets_in_nowhere(&stage);
    assert_eq!(reader.pid(&mut window), shell);

    window.closes(&terminal);
    assert_eq!(window.list(), [], "a closed card ends no daemon");
    sends(from_the_terminal, Signal::TERM);
    stage.only_the_keeper_is_left();
}

#[test]
fn what_was_missed_comes_or_the_gap_is_named() {
    const KEPT: u64 = 2 * 1024 * 1024;
    let stage = Stage::new();
    let mut daemon = stage.starts("bin");
    let mut window = stage.window();
    let terminal = window.opens();
    let mut reader = Reader::at_a_plain_prompt(&mut window, &terminal);
    let (words, done) = (stage.file("words"), stage.file("done"));
    let (fifo, touch) = (words.display(), done.display());
    reader.runs(&mut window, &format!("mkfifo {fifo}; exec 3<>{fifo}"));
    let prints = "read -r n <&3; i=0; while [ $i -lt $n ]; do i=$((i+1)); echo line $i; done";
    let prints_while_away = |reader: &mut Reader, window: Window, count: u32| {
        let mut window = window;
        reader.types(&mut window, &format!("{prints}; touch {touch}\n"));
        drop(window);
        says(&words, &count.to_string());
        wait_until("all that is printed", || done.exists());
        std::fs::remove_file(&done).unwrap();
        stage.window()
    };

    window = prints_while_away(&mut reader, window, 1000);
    let missed: String = (1..=1000).map(|n| format!("line {n}\r\n")).collect();
    assert_eq!(reader.until(&mut window, PROMPT), missed);

    window = prints_while_away(&mut reader, window, 200_000);
    let asks = |from: u64| json!({"shell": terminal.shell, "from": from, "wait": true});
    let shown = window.asks("terminal.read", asks(reader.at));
    let shown: TerminalOutput = serde_json::from_value(shown).unwrap();
    let gap = shown.shown.from - reader.at;
    assert!(gap > 0 && shown.shown.start.is_some(), "a gap of {gap}");
    assert_eq!(shown.shown.skipped, None, "nobody asked to skip");
    let first = String::from_utf8(bytes(&shown)).unwrap();
    assert!(first.starts_with("line "), "it begins with a line");
    reader.at = shown.shown.end;
    reader.unread = first;
    let all = reader.until(&mut window, PROMPT);
    assert!(all.ends_with("line 199999\r\nline 200000\r\n"));
    assert!(all.len() as u64 <= KEPT && all.len() as u64 > KEPT - 8192);

    window.closes(&terminal);
    window.stops();
    assert!(daemon.wait().unwrap().success());
    stage.only_the_keeper_is_left();
}

const ASKS_FOR_A_PERMISSION: &str = r#"#!/bin/sh
while read -r line; do
    case "$line" in
    *'"type":"user"'*)
        echo '{"type":"system","subtype":"init","session_id":"s","model":"m"}'
        echo '{"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}'
        ;;
    *'"type":"control_response"'*)
        echo '{"type":"result","is_error":false,"result":"done","session_id":"s"}'
        ;;
    esac
done
"#;

#[test]
fn an_approval_behind_a_message_goes_ahead_of_what_a_busy_program_prints() {
    const READS: u64 = 32;
    const ANOTHER_CHAT: u64 = 5000;
    const APPROVAL: u64 = 5001;
    let stage = Stage::new();
    stage.writes_program("claude", ASKS_FOR_A_PERMISSION);
    let mut daemon = stage.starts("bin");
    let mut window = stage.window();
    let terminal = window.opens();
    let reader = Reader::at_a_plain_prompt(&mut window, &terminal);
    window.sends_a_message(None);
    let request = loop {
        let asked = window.told.iter().find_map(|event| match event {
            Event::ControlRequest(asked) => Some(asked.request_id.clone()),
            _ => None,
        });
        match asked {
            Some(asked) => break asked,
            None => drop(window.hears()),
        }
    };
    reader.types(&mut window, "exec yes\n");
    let mut other = stage.window();
    let end_of = |window: &mut Window| {
        let end = json!({"shell": terminal.shell, "from": u64::MAX});
        let end: TerminalOutput =
            serde_json::from_value(window.asks("terminal.read", end)).unwrap();
        end.shown.end
    };
    while end_of(&mut other) < 8 * 1024 * 1024 {}
    for id in 0..READS {
        window.sends(1000 + id, "terminal.read", json!({"shell": terminal.shell}));
    }
    let much_more = end_of(&mut other) + 8 * 1024 * 1024;
    while end_of(&mut other) < much_more {}

    let yes = json!({"request_id": request, "decision": "allow"});
    let sent = Instant::now();
    window.sends(
        ANOTHER_CHAT,
        "branch.create",
        json!({"project_id": window.project}),
    );
    window.sends(APPROVAL, "permission.respond", yes);
    let mut with_output = 0;
    let answer = loop {
        let answer = window.next_answer();
        match answer.id {
            APPROVAL => break answer,
            ANOTHER_CHAT => {}
            _ => with_output += 1,
        }
    };
    println!("the approval took {:?}", sent.elapsed());
    assert!(matches!(answer.outcome, Outcome::Result(_)));
    assert!(
        with_output <= 1,
        "{with_output} answers with output came first"
    );
    for _ in with_output..READS {
        window.next_answer();
    }
    window.closes(&terminal);
    window.stops();
    assert!(daemon.wait().unwrap().success());
    stage.only_the_keeper_is_left();
}
