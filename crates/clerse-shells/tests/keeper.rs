#![cfg(target_os = "linux")]

use clerse_protocol::keeper::{Call, Env, Event, HeldShell, Hello, Open, PROTOCOL, Request, Said};
use clerse_protocol::{
    ErrorCode, Outcome, RpcError, ShellEnded, ShellName, TerminalBytes, TerminalShown, encode,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_clerse-shells");
const HANGS: Duration = Duration::from_secs(60);
const PROMPT: &str = "<prompt>";
const MB: usize = 1024 * 1024;
const KEPT: usize = 2 * MB;
const ONE_ANSWER: usize = 256 * 1024;
const COLS: u16 = 80;
const ROWS: u16 = 24;
const STARTUP: &str = "PS1='<prompt>'\nset +o emacs +o vi\nstty -echo\n";
const ASKS: &str = "CLERSE_TEST_ASKS_THE_KEEPER";
const HOLDS: &str = "CLERSE_TEST_HOLDS_THE_LOCK";

fn short_folder() -> TempDir {
    let mut folder = tempfile::Builder::new();
    folder.prefix("ks").tempdir_in("/tmp").unwrap()
}

struct Data {
    folder: TempDir,
    home: TempDir,
    lock: Option<File>,
}

struct Stat {
    pid: i32,
    state: String,
    parent: i32,
    session: i32,
    in_front: i32,
}

fn stat(pid: i32) -> Option<Stat> {
    let text = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let text = String::from_utf8_lossy(&text).into_owned();
    let fields: Vec<_> = text[text.rfind(')')? + 1..].split_whitespace().collect();
    Some(Stat {
        pid,
        state: fields[0].into(),
        parent: fields[1].parse().unwrap(),
        session: fields[3].parse().unwrap(),
        in_front: fields[5].parse().unwrap(),
    })
}

fn all_processes() -> Vec<i32> {
    let names = std::fs::read_dir("/proc").unwrap();
    let names = names.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    names.filter_map(|name| name.parse().ok()).collect()
}

fn owner(pid: i32) -> Option<u32> {
    let io = std::fs::metadata(format!("/proc/{pid}/io"));
    Some(io.ok()?.uid())
}

fn lives(pid: i32) -> bool {
    stat(pid).is_some_and(|stat| stat.state != "Z")
}

fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let began = Instant::now();
    while !is_so() {
        assert!(began.elapsed() < HANGS, "{what} does not come");
        std::thread::yield_now();
    }
}

fn send(pid: i32, signal: Signal) {
    kill_process(Pid::from_raw(pid).unwrap(), signal).unwrap();
}

fn kill(pid: i32) {
    if let Some(pid) = Pid::from_raw(pid) {
        let _ = kill_process(pid, Signal::KILL);
    }
}

impl Data {
    fn without_a_holder() -> Self {
        let home = short_folder();
        std::fs::write(home.path().join("startup"), STARTUP).unwrap();
        Self {
            folder: short_folder(),
            home,
            lock: None,
        }
    }

    fn held() -> Self {
        let mut data = Self::without_a_holder();
        data.hold();
        data
    }

    fn open_lock(&self) -> File {
        let lock = self.file("canvas.db.lock");
        let lock = File::options().create(true).append(true).open(lock);
        lock.unwrap()
    }

    fn hold(&mut self) {
        let lock = self.open_lock();
        let lock = self.lock.insert(lock);
        lock.try_lock().unwrap();
        self.name_holder(std::process::id());
    }

    fn lets_go(&mut self) {
        self.lock.take().unwrap().unlock().unwrap();
    }

    fn name_holder(&self, number: u32) {
        let note = format!(r#"{{"pid":{number},"socket":"/nowhere"}}"#);
        std::fs::write(self.file("canvas.db.lock"), note).unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn socket(&self) -> PathBuf {
        self.file("shells.sock")
    }

    fn command(&self) -> Command {
        let mut command = Command::new(PROGRAM);
        command.arg(self.folder.path()).stdin(Stdio::null());
        command
    }

    fn starts(&self) {
        succeeds(&self.command().output().unwrap());
    }

    fn keepers(&self) -> Vec<i32> {
        let folder = self.folder.path().as_os_str().as_bytes();
        let is_keeper = |pid: &i32| {
            let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            let mut args = line.split(|&b| b == 0);
            let program = args.next().unwrap_or_default();
            Path::new(OsStr::from_bytes(program)).ends_with("clerse-shells")
                && args.next() == Some(folder)
                && lives(*pid)
        };
        all_processes().into_iter().filter(is_keeper).collect()
    }

    fn keeper(&self) -> i32 {
        wait_until("a single keeper", || self.keepers().len() == 1);
        self.keepers()[0]
    }

    fn connects(&self) -> Daemon {
        let stream = UnixStream::connect(self.socket()).unwrap();
        stream.set_read_timeout(Some(HANGS)).unwrap();
        stream.set_write_timeout(Some(HANGS)).unwrap();
        Daemon {
            stream: BufReader::new(stream),
            last: 0,
            answers: HashMap::new(),
            events: vec![],
        }
    }

    fn open(&self, number: u32) -> Open {
        let env = [
            ("PATH", std::env::var_os("PATH").unwrap()),
            ("ENV", self.home.path().join("startup").into()),
            ("GIVEN", "a word".into()),
        ];
        let bytes = |given: Vec<u8>| TerminalBytes(given);
        Open {
            shell: name(number),
            program: "/bin/sh".into(),
            args: vec![],
            folder: self.home.path().to_str().unwrap().into(),
            env: Env(env
                .map(|(name, value)| (bytes(name.into()), bytes(value.into_vec())))
                .into()),
            cols: COLS,
            rows: ROWS,
        }
    }

    fn runs_script(&self, number: u32, script: &str) -> Open {
        Open {
            args: vec!["-c".into(), script.into()],
            ..self.open(number)
        }
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let keepers = self.keepers();
        let all: Vec<_> = all_processes().into_iter().filter_map(stat).collect();
        let shells: Vec<_> = (all.iter())
            .filter(|process| keepers.contains(&process.parent))
            .map(|process| process.pid)
            .collect();
        let started = all.iter().filter(|p| shells.contains(&p.session));
        let started: Vec<_> = started.map(|process| process.pid).chain(keepers).collect();
        started.iter().copied().for_each(kill);
        let began = Instant::now();
        while started.iter().any(|&pid| lives(pid)) && began.elapsed() < HANGS {
            std::thread::yield_now();
        }
    }
}

fn succeeds(output: &Output) {
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the keeper did not start: {said}");
    assert_eq!((said.as_ref(), output.stdout.len()), ("", 0));
}

fn refuses(output: &Output, words: &str) {
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains(words), "{said}");
}

fn name(number: u32) -> ShellName {
    ShellName(format!("{number:032x}"))
}

struct Daemon {
    stream: BufReader<UnixStream>,
    last: u64,
    answers: HashMap<u64, Outcome>,
    events: Vec<HeldShell>,
}

fn into_answer(outcome: Outcome) -> Result<Value, RpcError> {
    match outcome {
        Outcome::Result(value) => Ok(value),
        Outcome::Error(error) => Err(error),
    }
}

impl Daemon {
    fn sends_line(&mut self, line: &str) {
        self.stream.get_mut().write_all(line.as_bytes()).unwrap();
    }

    fn sends(&mut self, call: Call) -> u64 {
        self.last += 1;
        let id = self.last;
        self.sends_line(&encode(&Request { id, call }));
        id
    }

    fn hears(&mut self) -> bool {
        let mut line = String::new();
        if self.stream.read_line(&mut line).unwrap() == 0 {
            return false;
        }
        match serde_json::from_str(&line).unwrap() {
            Said::Response(response) => {
                let twice = self.answers.insert(response.id, response.outcome);
                assert!(twice.is_none(), "a call was answered twice");
            }
            Said::Event(Event::ShellChanged(held)) => self.events.push(held),
            Said::Event(Event::Unknown) => panic!("an unknown event"),
        }
        true
    }

    fn answer(&mut self, id: u64) -> Result<Value, RpcError> {
        loop {
            if let Some(outcome) = self.answers.remove(&id) {
                return into_answer(outcome);
            }
            assert!(self.hears(), "the keeper ended the connection");
        }
    }

    fn asks(&mut self, call: Call) -> Result<Value, RpcError> {
        let id = self.sends(call);
        self.answer(id)
    }

    fn says_hello(&mut self) -> Hello {
        serde_json::from_value(self.asks(Call::Hello {}).unwrap()).unwrap()
    }

    fn opens(&mut self, open: Open) -> HeldShell {
        serde_json::from_value(self.asks(Call::Open(open)).unwrap()).unwrap()
    }

    fn list(&mut self) -> Vec<HeldShell> {
        serde_json::from_value(self.asks(Call::List {}).unwrap()).unwrap()
    }

    fn read(shell: &ShellName, from: u64, wait: bool) -> Call {
        Call::Read {
            shell: shell.clone(),
            from,
            wait,
            most: None,
            skip: false,
        }
    }

    fn reads(&mut self, shell: &ShellName, from: u64, wait: bool) -> TerminalShown {
        let shown = self.asks(Self::read(shell, from, wait)).unwrap();
        serde_json::from_value(shown).unwrap()
    }

    fn types_as(&mut self, shell: &ShellName, keys: &[u8], answer: bool) -> Result<(), RpcError> {
        let done = self.asks(Call::Write {
            shell: shell.clone(),
            data: TerminalBytes(keys.into()),
            answer,
        });
        done.map(|nothing| assert_eq!(nothing, Value::Null))
    }

    fn types(&mut self, shell: &ShellName, keys: &str) {
        self.types_as(shell, keys.as_bytes(), false).unwrap();
    }

    fn closes(&mut self, shell: &ShellName, anyway: bool) -> Result<(), RpcError> {
        let done = self.asks(Call::Close {
            shell: shell.clone(),
            anyway,
        });
        done.map(|nothing| assert_eq!(nothing, Value::Null))
    }

    fn until_changed(&mut self, is_it: impl Fn(&HeldShell) -> bool) -> HeldShell {
        loop {
            if let Some(at) = self.events.iter().position(&is_it) {
                let found = self.events[at].clone();
                self.events.drain(..=at);
                return found;
            }
            assert!(self.hears(), "the keeper ended the connection");
        }
    }
}

fn is_error(answer: Result<(), RpcError>, code: ErrorCode) -> String {
    let error = answer.expect_err("no error");
    assert_eq!(error.code, code, "{}", error.message);
    error.message
}

fn bytes(shown: &TerminalShown) -> Vec<u8> {
    let pieces = shown.pieces.iter();
    pieces.flat_map(|piece| piece.data.0.clone()).collect()
}

struct Reader {
    shell: ShellName,
    at: u64,
    unread: Vec<u8>,
    all: Vec<u8>,
}

impl Reader {
    fn of(number: u32) -> Self {
        Self {
            shell: name(number),
            at: 0,
            unread: vec![],
            all: vec![],
        }
    }

    fn goes_on(&mut self, daemon: &mut Daemon) -> TerminalShown {
        let shown = daemon.reads(&self.shell, self.at, true);
        assert_eq!(shown.from, self.at, "a gap");
        let more = bytes(&shown);
        assert!(more.len() <= ONE_ANSWER);
        assert_eq!(shown.end, shown.from + more.len() as u64);
        self.at = shown.end;
        self.unread.extend(&more);
        self.all.extend(more);
        shown
    }

    fn until(&mut self, daemon: &mut Daemon, mark: &str) -> String {
        loop {
            let seen = String::from_utf8_lossy(&self.unread).into_owned();
            if let Some((before, after)) = seen.split_once(mark) {
                self.unread = after.into();
                return before.into();
            }
            let has_ended = self.goes_on(daemon).ended.is_some();
            let is_there = String::from_utf8_lossy(&self.unread).contains(mark);
            assert!(is_there || !has_ended, "the end before {mark:?}: {seen:?}");
        }
    }

    fn runs(&mut self, daemon: &mut Daemon, line: &str) -> String {
        daemon.types(&self.shell, &format!("{line}\n"));
        self.until(daemon, PROMPT)
    }

    fn until_the_end(&mut self, daemon: &mut Daemon) -> ShellEnded {
        loop {
            if let Some(ended) = self.goes_on(daemon).ended {
                return ended;
            }
        }
    }
}

fn started() -> (Data, Daemon) {
    let data = Data::held();
    data.starts();
    let daemon = data.connects();
    (data, daemon)
}

fn with_a_shell() -> (Data, Daemon, Reader) {
    let (data, mut daemon) = started();
    daemon.opens(data.open(1));
    let mut reader = Reader::of(1);
    reader.until(&mut daemon, PROMPT);
    (data, daemon, reader)
}

#[test]
fn it_answers_when_the_command_returns_and_hangs_below_nobody() {
    let (data, mut daemon) = started();
    let hello = daemon.says_hello();
    assert_eq!(hello.protocol, PROTOCOL);
    assert_eq!(hello.release, env!("CARGO_PKG_VERSION"));
    assert_eq!(daemon.list(), []);
    let keeper = stat(data.keeper()).unwrap();
    assert_eq!(keeper.session, keeper.pid);
    let us = std::process::id() as i32;
    assert_ne!(keeper.parent, us);
    assert_ne!(stat(us).unwrap().session, keeper.session);
    let mode = std::fs::metadata(data.socket()).unwrap().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn it_holds_on_to_nothing_it_was_started_with() {
    let data = Data::held();
    let (ours, its) = UnixStream::pair().unwrap();
    fcntl_setfd(&its, FdFlags::empty()).unwrap();
    data.starts();
    drop(its);
    ours.set_read_timeout(Some(HANGS)).unwrap();
    assert_eq!((&ours).read(&mut [0]).unwrap(), 0);
    data.keeper();
}

#[test]
fn of_two_starts_at_once_one_becomes_the_keeper() {
    for _ in 0..5 {
        let data = Data::held();
        let start = || data.command().stderr(Stdio::piped()).spawn().unwrap();
        let starts: [_; 4] = std::array::from_fn(|_| start());
        for start in starts {
            succeeds(&start.wait_with_output().unwrap());
        }
        data.keeper();
        data.connects().says_hello();
    }
}

#[test]
fn a_start_waits_for_a_lock_that_is_only_looked_at() {
    let data = Data::held();
    let looked_at = File::create(data.file("shells.lock")).unwrap();
    looked_at.try_lock().unwrap();
    let start = data.command().stderr(Stdio::piped()).spawn().unwrap();
    let start_id = start.id() as i32;
    wait_until("the other start", || owner(start_id) == Some(0));
    drop(looked_at);
    succeeds(&start.wait_with_output().unwrap());
    data.keeper();
}

fn connections_to(socket: &Path) -> usize {
    let all = std::fs::read_to_string("/proc/net/unix").unwrap();
    let socket = socket.to_str().unwrap();
    let named = all.lines().filter(|line| line.ends_with(socket)).count();
    named.saturating_sub(1)
}

fn with_a_keeper_that_hangs() -> (Data, i32, Child) {
    let data = Data::held();
    data.starts();
    let keeper = data.keeper();
    send(keeper, Signal::STOP);
    wait_until("its stop", || stat(keeper).unwrap().state == "T");
    let start = data.command().stderr(Stdio::piped()).spawn().unwrap();
    wait_until("its question", || connections_to(&data.socket()) == 1);
    (data, keeper, start)
}

#[test]
fn a_start_that_asks_a_dying_keeper_takes_its_place() {
    let (data, first, start) = with_a_keeper_that_hangs();
    kill(first);
    succeeds(&start.wait_with_output().unwrap());
    assert_ne!(data.keeper(), first);
    data.connects().says_hello();
}

#[test]
fn a_start_gives_up_on_a_keeper_that_hangs_and_leaves_it_alone() {
    let (data, keeper, start) = with_a_keeper_that_hangs();
    refuses(&start.wait_with_output().unwrap(), "does not answer");
    assert_eq!(data.keeper(), keeper);
    send(keeper, Signal::CONT);
    data.connects().says_hello();
}

fn with_descriptors(most: usize) -> Data {
    let data = Data::held();
    let limited = format!("ulimit -n {most}; exec \"$0\" \"$1\"");
    let mut start = Command::new("/bin/sh");
    start
        .args(["-c", &limited, PROGRAM])
        .arg(data.folder.path());
    succeeds(&start.output().unwrap());
    data
}

#[test]
fn one_freed_descriptor_is_enough_for_the_next_connection() {
    const DESCRIPTORS: usize = 24;
    let data = with_descriptors(DESCRIPTORS);
    let mut first = data.connects();
    let greets = |_| {
        let mut daemon = data.connects();
        let hello = daemon.sends(Call::Hello {});
        (daemon, hello)
    };
    let mut others: VecDeque<_> = (0..2 * DESCRIPTORS).map(greets).collect();
    for _ in 0..10 {
        first.says_hello();
    }
    let was_answered = |daemon: &Daemon| {
        let mut ready = [PollFd::new(daemon.stream.get_ref(), PollFlags::IN)];
        poll(&mut ready, Some(&Timespec::default())).unwrap() == 1
    };
    let mut inside = VecDeque::new();
    while was_answered(&others[0].0) {
        inside.extend(others.pop_front());
    }
    assert!(!inside.is_empty() && others.len() > DESCRIPTORS);
    while let Some((mut next, hello)) = others.pop_front() {
        inside.pop_front();
        next.answer(hello).unwrap();
        inside.push_back((next, hello));
    }
}

#[test]
fn a_reader_that_hangs_keeps_no_closed_shell() {
    let data = with_descriptors(40);
    let mut daemon = data.connects();
    daemon.opens(data.runs_script(1, "head -c 1000000 /dev/zero; echo over; read line"));
    let mut reader = Reader::of(1);
    reader.until(&mut daemon, "over");
    let mut hangs = data.connects();
    for _ in 0..4 {
        hangs.sends(Daemon::read(&name(1), 0, false));
    }
    for number in 2..30 {
        daemon.opens(data.runs_script(number, "echo started; read line"));
        Reader::of(number).until(&mut daemon, "started");
        hangs.sends(Daemon::read(&name(number), 0, false));
        daemon.closes(&name(number), true).unwrap();
    }
    let last = hangs.sends(Call::Hello {});
    hangs.answer(last).unwrap();
}

#[test]
fn with_no_descriptor_left_a_connection_waits_until_another_ends() {
    const DESCRIPTORS: usize = 24;
    const AT_ONCE: usize = 8;
    let data = with_descriptors(DESCRIPTORS);
    let mut waiting = VecDeque::new();
    for _ in 0..2 * DESCRIPTORS {
        let mut daemon = data.connects();
        let hello = daemon.sends(Call::Hello {});
        waiting.push_back((daemon, hello));
    }
    let mut inside = VecDeque::new();
    for (mut daemon, hello) in waiting {
        if inside.len() == AT_ONCE {
            inside.pop_front();
        }
        daemon.answer(hello).unwrap();
        inside.push_back(daemon);
    }
}

#[test]
fn only_the_holder_of_the_data_folder_can_start_it() {
    let mut data = Data::without_a_holder();
    let only = "Only the Clerse daemon";
    refuses(&data.command().output().unwrap(), only);
    std::fs::write(data.file("canvas.db.lock"), "").unwrap();
    refuses(&data.command().output().unwrap(), only);
    let other = Other::holds(&data);
    for number in [other.0.id(), std::process::id(), 1, 0] {
        data.name_holder(number);
        refuses(&data.command().output().unwrap(), only);
    }
    other.ends();
    refuses(&data.command().output().unwrap(), only);
    assert!(!data.socket().exists());
    data.hold();
    data.starts();
}

#[test]
fn nobody_gets_around_the_first_process() {
    let data = Data::held();
    let around = || {
        let mut command = data.command();
        command.arg("--second-process");
        command
    };
    let only = "Only this program itself";
    refuses(&around().output().unwrap(), only);
    let lock = || File::create(data.file("shells.lock")).unwrap();
    refuses(&around().stdin(lock()).output().unwrap(), only);
    assert!(!data.socket().exists());
    data.starts();
    refuses(&around().stdin(lock()).output().unwrap(), only);
    data.keeper();
}

fn is_refused(mut connection: Daemon) {
    let refusal = connection.asks(Call::Hello {}).unwrap_err();
    assert_eq!(refusal.code, ErrorCode::NotAllowed);
    assert!(!connection.hears(), "the connection goes on");
}

#[test]
fn nobody_comes_in_while_the_lock_of_the_data_folder_is_free() {
    let (mut data, mut daemon) = started();
    daemon.says_hello();
    data.lets_go();
    is_refused(data.connects());
    daemon.says_hello();
    data.hold();
    data.connects().says_hello();
}

struct Other(Child);

impl Other {
    fn holds(data: &Data) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "nobody_comes_in_while_another_process_holds_the_data_folder",
            ])
            .arg("--nocapture")
            .env(HOLDS, data.file("canvas.db.lock"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(child.stdout.as_mut().unwrap()).lines();
        assert!(said.any(|line| line.unwrap().contains("it holds the lock")));
        Self(child)
    }

    fn ends(mut self) {
        drop(self.0.stdin.take());
        self.0.wait().unwrap();
    }
}

#[test]
fn nobody_comes_in_while_another_process_holds_the_data_folder() {
    if let Some(path) = std::env::var_os(HOLDS) {
        let lock = File::options().append(true).open(path).unwrap();
        lock.lock().unwrap();
        println!("it holds the lock");
        std::io::stdin().read_to_end(&mut vec![]).unwrap();
        return;
    }
    let (mut data, mut daemon) = started();
    daemon.says_hello();
    data.lets_go();
    let other = Other::holds(&data);
    for left_by_a_former_one in [std::process::id(), other.0.id(), 0] {
        data.name_holder(left_by_a_former_one);
        is_refused(data.connects());
    }
    other.ends();
    data.hold();
    data.connects().says_hello();
}

#[test]
fn the_holder_comes_in_whatever_its_lock_file_says() {
    let (data, _daemon) = started();
    for number in [0, 1, std::process::id()] {
        data.name_holder(number);
        data.connects().says_hello();
    }
    std::fs::write(data.file("canvas.db.lock"), "no number").unwrap();
    data.connects().says_hello();
}

#[test]
fn a_process_that_still_waits_for_the_data_folder_is_refused() {
    let (mut data, mut daemon) = started();
    daemon.says_hello();
    data.lets_go();
    let other = Other::holds(&data);
    data.name_holder(std::process::id());
    let lock = data.open_lock();
    let waits = std::thread::spawn(move || {
        lock.lock().unwrap();
        lock
    });
    let us = std::process::id().to_string();
    wait_until("its place in the queue", || {
        let locks = std::fs::read_to_string("/proc/locks").unwrap();
        let mut waiting = locks.lines().filter(|line| line.contains("->"));
        waiting.any(|line| line.split_whitespace().any(|word| word == us))
    });
    is_refused(data.connects());
    other.ends();
    data.lock = Some(waits.join().unwrap());
    data.connects().says_hello();
}

#[test]
fn a_process_below_the_holder_is_refused() {
    if let Some(socket) = std::env::var_os(ASKS) {
        let mut stream = UnixStream::connect(socket).unwrap();
        let hello = Request {
            id: 1,
            call: Call::Hello {},
        };
        stream.write_all(encode(&hello).as_bytes()).unwrap();
        let mut said = String::new();
        stream.read_to_string(&mut said).unwrap();
        print!("<said>{said}<said>");
        return;
    }
    let (data, _daemon) = started();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_process_below_the_holder_is_refused"])
        .arg("--nocapture")
        .env(ASKS, data.socket())
        .output()
        .unwrap();
    let shown = String::from_utf8(output.stdout).unwrap();
    let said = shown.split("<said>").nth(1).unwrap();
    let Said::Response(response) = serde_json::from_str(said).unwrap() else {
        panic!("no answer");
    };
    let refusal = into_answer(response.outcome).unwrap_err();
    assert_eq!((response.id, refusal.code), (1, ErrorCode::NotAllowed));
}

#[test]
fn a_shell_lives_on_between_two_connections_without_a_gap_or_a_double() {
    const LINES: usize = 20_000;
    let (data, mut first, mut reader) = with_a_shell();
    let script =
        format!("echo; i=0; while [ $i -lt {LINES} ]; do i=$((i+1)); echo $i; done; echo over");
    first.types(&reader.shell, &format!("{script}\n"));
    reader.until(&mut first, "\n100\r\n");
    first.sends(Daemon::read(&reader.shell, reader.at, true));
    drop(first);
    let mut second = data.connects();
    reader.until(&mut second, "over\r\n");
    let shown = String::from_utf8(reader.all.clone()).unwrap();
    let numbers = shown.lines().filter_map(|line| line.parse::<usize>().ok());
    assert!(numbers.eq(1..=LINES));
    let again = second.reads(&reader.shell, 0, false);
    assert!(bytes(&again) == reader.all[..bytes(&again).len()]);
}

#[test]
fn what_was_asked_goes_on_when_its_connection_ends() {
    let (data, mut first, mut reader) = with_a_shell();
    first.types(&reader.shell, "read line; echo got ${#line}; cat\n");
    let data_sent = TerminalBytes(format!("{}\nmore\n", "a".repeat(3000)).into());
    first.sends(Call::Write {
        shell: reader.shell.clone(),
        data: data_sent,
        answer: false,
    });
    first.sends(Call::Open(data.open(2)));
    drop(first);
    let mut second = data.connects();
    reader.until(&mut second, "got 3000\r\nmore\r\n");
    Reader::of(2).until(&mut second, PROMPT);
}

#[test]
fn the_33rd_shell_is_refused() {
    let (data, mut daemon) = started();
    for number in 1..=32 {
        daemon.opens(data.open(number));
    }
    let refusal = daemon.asks(Call::Open(data.open(33))).unwrap_err();
    assert_eq!(refusal.code, ErrorCode::Busy);
    let words = "32 terminals are open, the most Clerse can hold. Close one first.";
    assert_eq!(refusal.message, words);
    assert_eq!(daemon.list().len(), 32);
    daemon.closes(&name(7), true).unwrap();
    daemon.opens(data.open(33));
    assert!(!daemon.list().iter().any(|held| held.shell == name(7)));
}

fn engine() -> clerse_term::Terminal {
    let size = clerse_term::Size {
        columns: COLS,
        rows: ROWS,
    };
    clerse_term::Terminal::new(size, MB).unwrap()
}

#[test]
fn a_late_window_gets_the_same_picture_when_much_is_gone() {
    const PARTS: usize = 12;
    let (data, mut daemon, mut reader) = with_a_shell();
    let lines = |part: usize| {
        let line = |n| format!("\x1b[3{}mpart {part} line {n} of many words 漢\n", n % 8);
        (0..6000).map(line).collect::<String>()
    };
    for part in 0..PARTS {
        let file = data.home.path().join(format!("part{part}"));
        std::fs::write(file, lines(part)).unwrap();
    }
    reader.runs(&mut daemon, r"printf '\033[1;44m'");
    for part in 0..PARTS {
        reader.runs(&mut daemon, &format!("cat part{part}"));
    }
    assert!(reader.all.len() > KEPT + ONE_ANSWER);

    let mut window = data.connects();
    let first = window.reads(&reader.shell, 0, false);
    assert!(first.from > 0 && first.from >= reader.at - KEPT as u64);
    let mut late = engine();
    drop(late.write(&first.start.clone().unwrap().0));
    let mut shown = first;
    let mut count = 0;
    loop {
        let piece = bytes(&shown);
        count += piece.len();
        drop(late.write(&piece));
        if shown.end == reader.at {
            break;
        }
        let from = shown.end;
        shown = window.reads(&reader.shell, from, false);
        assert_eq!((shown.from, shown.start.is_none()), (from, true));
    }
    assert!(count <= KEPT && count > KEPT - 64 * 1024);
    let mut whole = engine();
    drop(whole.write(&reader.all));
    let last = b"\r\nlast";
    for terminal in [&mut whole, &mut late] {
        drop(terminal.write(last));
    }
    let (whole, late) = (whole.look().unwrap().0, late.look().unwrap().0);
    assert!(whole.rows == late.rows, "the rows differ");
    assert!(whole.cursor == late.cursor, "the cursors differ");
}

#[test]
fn a_reader_far_behind_may_skip_to_the_last_lines() {
    const LEFT: usize = 64 * 1024;
    const SKIPS_ABOVE: usize = 256 * 1024;
    let (data, mut daemon, mut reader) = with_a_shell();
    let line = |n| format!("\x1b[3{}mline {n} of many words 漢\n", n % 8);
    let long = (0..12_000).map(line).collect::<String>();
    std::fs::write(data.home.path().join("long"), long).unwrap();
    reader.runs(&mut daemon, r"printf '\033[1;44m'");
    reader.runs(&mut daemon, "cat long");
    let all = &reader.all;
    let mut small = clerse_shells::Kept::new(LEFT, COLS, ROWS);
    small.add(all);
    let begins = small.since(0).first;

    let mut asks = |from: u64, most: Option<u32>, skip| {
        let shell = reader.shell.clone();
        let wait = false;
        let read = Call::Read {
            shell,
            from,
            wait,
            most,
            skip,
        };
        let shown: TerminalShown = serde_json::from_value(daemon.asks(read).unwrap()).unwrap();
        let (from, end) = (shown.from as usize, shown.end as usize);
        assert!(bytes(&shown) == all[from..end], "other bytes");
        (
            from,
            end - from,
            shown.skipped,
            shown.start.map(|start| start.0),
        )
    };
    let begins_at = begins as usize;
    let from = 7;
    let skipped = Some(begins - from);
    assert_eq!(
        asks(from, Some(1000), true),
        (begins_at, 1000, skipped, Some(small.start()))
    );
    let rest = all.len() - begins_at;
    assert_eq!(
        asks(from, None, true),
        (begins_at, rest, skipped, Some(small.start()))
    );
    assert_eq!(asks(from, Some(1000), false), (7, 1000, None, None));
    assert_eq!(asks(begins, Some(1), true), (begins_at, 1, None, None));
    let not_far = all.len() - SKIPS_ABOVE;
    let whole = (not_far, SKIPS_ABOVE, None, None);
    assert_eq!(asks(not_far as u64, None, true), whole);
    let too_far = asks(not_far as u64 - 1, None, true);
    assert_eq!(
        (too_far.0, too_far.2),
        (begins_at, Some(begins - not_far as u64 + 1))
    );
}

fn most_memory(pid: i32) -> usize {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
    let kb: usize = (line.unwrap().trim().strip_suffix(" kB").unwrap())
        .parse()
        .unwrap();
    kb * 1024
}

#[test]
fn a_reader_that_hangs_costs_little_and_holds_nobody_up() {
    const MOST_MEMORY: usize = 32 * MB;
    const QUICK: Duration = Duration::from_millis(100);
    let (data, mut daemon, mut quick) = with_a_shell();
    daemon.opens(data.runs_script(2, "exec yes"));
    let yes = name(2);
    let mut hangs = data.connects();
    for _ in 0..100 {
        hangs.sends(Daemon::read(&yes, 0, false));
    }
    let mut took = vec![];
    let mut end = 0;
    while end < 8 * MB as u64 || took.len() < 20 {
        end = daemon.reads(&yes, u64::MAX, true).end;
        let asked = Instant::now();
        assert_eq!(quick.runs(&mut daemon, "echo hello"), "hello\r\n");
        took.push(asked.elapsed());
    }
    took.sort();
    let usual = took[took.len() / 2];
    assert!(usual < QUICK, "another shell took {usual:?}");
    let memory = most_memory(data.keeper());
    assert!(memory < MOST_MEMORY, "{memory} bytes");
    daemon.closes(&yes, true).unwrap();
}

#[test]
fn a_call_is_answered_after_one_piece_of_a_full_shell_at_most() {
    const PRINTED: u64 = 6000;
    const ONE_PIECE: u64 = 4096;
    let (data, mut daemon) = started();
    let go = data.home.path().join("go");
    let printed = data.home.path().join("printed");
    std::fs::write(&printed, "").unwrap();
    let made = Command::new("mkfifo").arg(&go).status().unwrap();
    assert!(made.success());
    let print = format!("head -c {PRINTED} /dev/zero; echo >>printed");
    let script = format!("echo started; while read go <go; do {print}; done");
    let shell = daemon.opens(data.runs_script(1, &script)).shell;
    let mut reader = Reader::of(1);
    reader.until(&mut daemon, "started\r\n");
    let mut other = data.connects();
    other.says_hello();
    let keeper = data.keeper();
    for round in 1..=20 {
        let before = reader.at;
        wait_until("its rest", || stat(keeper).unwrap().state == "S");
        send(keeper, Signal::STOP);
        wait_until("its stop", || stat(keeper).unwrap().state == "T");
        std::fs::write(&go, "\n").unwrap();
        wait_until("all that is printed", || {
            std::fs::metadata(&printed).unwrap().len() == round
        });
        let call = other.sends(Daemon::read(&shell, u64::MAX, false));
        send(keeper, Signal::CONT);
        let answer = other.answer(call).unwrap();
        let shown: TerminalShown = serde_json::from_value(answer).unwrap();
        let taken_in = shown.end - before;
        assert!(
            taken_in <= ONE_PIECE,
            "{taken_in} bytes of the full shell came before the answer"
        );
        while reader.at < before + PRINTED {
            reader.goes_on(&mut daemon);
        }
    }
}

#[test]
fn closing_asks_first_while_something_runs() {
    let (_data, mut daemon, mut reader) = with_a_shell();
    let shell = reader.shell.clone();
    daemon.types(&shell, "sh -c 'echo $$ started; exec sleep 1000'\n");
    let program = reader.until(&mut daemon, " started");
    let program: i32 = program.trim().parse().unwrap();
    is_error(daemon.closes(&shell, false), ErrorCode::Busy);
    assert!(lives(program));
    assert!(daemon.until_changed(|held| held.busy).ended.is_none());
    assert!(daemon.list()[0].busy);
    daemon.closes(&shell, true).unwrap();
    assert!(!lives(program));
    assert_eq!(daemon.list(), []);
    is_error(daemon.closes(&shell, true), ErrorCode::NotFound);
    let gone = daemon.asks(Daemon::read(&shell, 0, false)).unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
}

#[test]
fn after_a_silent_end_list_says_not_busy_and_close_closes() {
    let (data, mut daemon) = started();
    let startup = data.home.path().join("startup");
    std::fs::write(startup, STARTUP.replace(PROMPT, "")).unwrap();
    let pipe = data.home.path().join("go");
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let shell = daemon.opens(data.open(1)).shell;
    daemon.types(&shell, "echo ready\n");
    Reader::of(1).until(&mut daemon, "ready\r\n");
    let keeper = data.keeper();
    let mut children = all_processes().into_iter().filter_map(stat);
    let sh = children.find(|process| process.parent == keeper);
    let sh = sh.unwrap().pid;
    let ends_silently = |daemon: &mut Daemon| {
        daemon.types(&shell, "cat go >/dev/null\n");
        daemon.until_changed(|held| held.busy);
        assert_ne!(stat(sh).unwrap().in_front, sh);
        std::fs::write(&pipe, "").unwrap();
        wait_until("the shell in front", || stat(sh).unwrap().in_front == sh);
    };
    let mut other = data.connects();
    other.says_hello();
    ends_silently(&mut daemon);
    assert!(!daemon.list()[0].busy);
    other.until_changed(|held| !held.busy);
    ends_silently(&mut daemon);
    daemon.closes(&shell, false).unwrap();
    assert_eq!(daemon.list(), []);
}

#[test]
fn what_was_printed_before_a_new_size_keeps_the_old_one() {
    const PRINTED: usize = 8_000;
    let (data, mut daemon) = started();
    let home = data.home.path();
    let pipe = home.join("go");
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let script =
        format!("echo started; read go <go; head -c {PRINTED} /dev/zero; : >done; read go");
    let shell = daemon.opens(data.runs_script(1, &script)).shell;
    let mut reader = Reader::of(1);
    reader.until(&mut daemon, "started\r\n");
    let keeper = data.keeper();
    send(keeper, Signal::STOP);
    wait_until("its stop", || stat(keeper).unwrap().state == "T");
    std::fs::write(&pipe, "\n").unwrap();
    wait_until("all that is printed", || home.join("done").exists());
    let resized = daemon.sends(Call::Resize {
        shell: shell.clone(),
        cols: 100,
        rows: 30,
    });
    send(keeper, Signal::CONT);
    daemon.answer(resized).unwrap();
    let shown = daemon.reads(&shell, reader.at, false);
    let sizes = shown
        .pieces
        .iter()
        .map(|piece| (piece.cols, piece.data.0.len()));
    assert!(sizes.eq([(COLS, PRINTED)]));
}

#[test]
fn a_shell_at_its_prompt_closes_at_once() {
    let (_data, mut daemon, reader) = with_a_shell();
    daemon.closes(&reader.shell, false).unwrap();
    assert_eq!(daemon.list(), []);
}

#[test]
fn a_read_that_waits_ends_with_its_shell() {
    let (data, mut daemon, reader) = with_a_shell();
    let mut other = data.connects();
    let waits = other.sends(Daemon::read(&reader.shell, reader.at, true));
    other.says_hello();
    daemon.closes(&reader.shell, true).unwrap();
    match other.answer(waits) {
        Ok(shown) => {
            let shown: TerminalShown = serde_json::from_value(shown).unwrap();
            assert!(shown.ended.is_some() || shown.end > reader.at);
        }
        Err(gone) => assert_eq!(gone.code, ErrorCode::NotFound),
    }
}

#[test]
fn after_a_kill_the_next_start_replaces_the_socket() {
    let (data, daemon, _reader) = with_a_shell();
    let first = data.keeper();
    kill(first);
    let nobody_listens = || UnixStream::connect(data.socket()).is_err();
    wait_until("the end of the first keeper", nobody_listens);
    drop(daemon);
    assert!(data.socket().exists());
    data.starts();
    assert_ne!(data.keeper(), first);
    assert_eq!(data.connects().list(), []);
}

fn with_times(empty: &str, alone: &str) -> Data {
    let data = Data::held();
    let times = ["--empty-ms", empty, "--alone-ms", alone];
    succeeds(&data.command().args(times).output().unwrap());
    data
}

const LONG: &str = "3600000";

#[test]
fn it_ends_by_itself_after_its_last_shell_was_closed() {
    let data = with_times("1500", LONG);
    let mut daemon = data.connects();
    daemon.opens(data.runs_script(1, "sleep 2; echo lives"));
    let mut reader = Reader::of(1);
    reader.until(&mut daemon, "lives");
    reader.until_the_end(&mut daemon);
    daemon.opens(data.runs_script(2, "sleep 2; echo lives"));
    Reader::of(2).until(&mut daemon, "lives");
    let keeper = data.keeper();
    daemon.closes(&name(1), false).unwrap();
    daemon.closes(&name(2), true).unwrap();
    wait_until("its end", || !lives(keeper));
    assert!(data.socket().exists() && data.file("shells.lock").exists());
    data.starts();
}

#[test]
fn it_ends_by_itself_when_no_shell_lives_and_no_daemon_comes() {
    let data = with_times(LONG, "1500");
    let mut daemon = data.connects();
    daemon.opens(data.runs_script(1, "exit 3"));
    daemon.opens(data.runs_script(2, "sleep 2; echo lives; read line"));
    let mut reader = Reader::of(2);
    reader.until(&mut daemon, "lives");
    drop(daemon);
    let mut daemon = data.connects();
    daemon.opens(data.runs_script(3, "sleep 2; echo lives; exec sleep 1000"));
    daemon.types(&name(2), "\n");
    reader.until_the_end(&mut daemon);
    Reader::of(3).until(&mut daemon, "lives");
    daemon.closes(&name(3), true).unwrap();
    assert_eq!(daemon.list().len(), 2);
    let keeper = data.keeper();
    drop(daemon);
    wait_until("its end", || !lives(keeper));
}

#[test]
fn it_leaves_no_core_dump_and_its_shells_are_normal() {
    let (data, mut daemon, mut reader) = with_a_shell();
    let shell: i32 = (reader.runs(&mut daemon, "echo $$").trim().parse()).unwrap();
    assert_eq!(owner(data.keeper()), Some(0));
    assert_eq!(owner(shell), owner(std::process::id() as i32));
}

#[test]
fn what_runs_in_a_shell_gets_nothing_of_the_keeper() {
    let data = Data::held();
    let mut start = Command::new("env");
    start.arg("--ignore-signal=CHLD,USR1").arg(PROGRAM);
    succeeds(&start.arg(data.folder.path()).output().unwrap());
    let mut daemon = data.connects();
    daemon.opens(data.open(1));
    let script = "ls -1 /proc/self/fd; grep -hE '^Sig(Blk|Ign)' /proc/self/status; exit 3";
    daemon.opens(data.runs_script(2, script));
    let mut reader = Reader::of(2);
    assert_eq!(reader.until_the_end(&mut daemon).code, Some(3));
    let none = "0".repeat(16);
    let expected = format!("0\r\n1\r\n2\r\n3\r\nSigBlk:\t{none}\r\nSigIgn:\t{none}\r\n");
    assert_eq!(String::from_utf8(reader.all).unwrap(), expected);
}

#[test]
fn a_secret_is_in_no_file() {
    const SECRET: &str = "made-up-word-4711";
    let (data, mut daemon, mut reader) = with_a_shell();
    let shown = reader.runs(&mut daemon, &format!("echo {SECRET}"));
    assert!(shown.contains(SECRET));
    daemon.sends_line(&format!("{{\"id\":900,\"method\":\"{SECRET}\"}}\n"));
    let refusal = daemon.answer(900).unwrap_err();
    assert!(!refusal.message.contains(SECRET));
    daemon.closes(&reader.shell, true).unwrap();
    let files = std::fs::read_dir(data.folder.path()).unwrap();
    let files: Vec<_> = files.map(|entry| entry.unwrap().path()).collect();
    assert_eq!(files.len(), 4);
    for file in files.iter().filter(|file| **file != data.socket()) {
        let text = std::fs::read(file).unwrap();
        assert!(!String::from_utf8_lossy(&text).contains(SECRET), "{file:?}");
    }
}

#[test]
fn a_call_it_does_not_know_gets_an_error_and_the_connection_stays() {
    let (_data, mut daemon) = started();
    for (line, id) in [
        ("{\"id\":901,\"method\":\"fly\",\"params\":{}}\n", 901),
        ("{\"id\":902,\"method\":\"read\",\"params\":{}}\n", 902),
        ("nothing\n", 0),
    ] {
        daemon.sends_line(line);
        let refusal = daemon.answer(id).unwrap_err();
        assert_eq!(refusal.code, ErrorCode::BadRequest);
    }
    daemon.says_hello();
}

#[test]
fn opening_twice_gives_the_same_shell() {
    let (data, mut daemon) = started();
    let both = [0, 1].map(|_| daemon.sends(Call::Open(data.open(1))));
    for id in both {
        let held: HeldShell = serde_json::from_value(daemon.answer(id).unwrap()).unwrap();
        let as_opened = HeldShell {
            shell: name(1),
            cols: COLS,
            rows: ROWS,
            busy: false,
            ended: None,
        };
        assert_eq!(held, as_opened);
    }
    assert_eq!(daemon.list().len(), 1);
}

#[test]
fn a_shell_that_cannot_start_leaves_nothing() {
    let (data, mut daemon) = started();
    let no_program = Open {
        program: "/bin/no-such-shell".into(),
        ..data.open(1)
    };
    let no_folder = Open {
        folder: "/no/such/folder".into(),
        ..data.open(1)
    };
    let no_size = Open {
        cols: 0,
        ..data.open(1)
    };
    for open in [no_program, no_folder, no_size] {
        let refusal = daemon.asks(Call::Open(open)).unwrap_err();
        assert_eq!(refusal.code, ErrorCode::BadRequest);
        assert!(!refusal.message.contains("a word"));
    }
    assert_eq!(daemon.list(), []);
    daemon.opens(data.open(1));
}

#[test]
fn closing_a_shell_whose_start_fails_says_that_it_is_not_held() {
    let (data, mut daemon) = started();
    for number in 1..=20 {
        let open = daemon.sends(Call::Open(Open {
            program: "/bin/no-such-shell".into(),
            ..data.open(number)
        }));
        let closed = daemon.closes(&name(number), false);
        is_error(closed, ErrorCode::NotFound);
        let refusal = daemon.answer(open).unwrap_err();
        assert_eq!(refusal.code, ErrorCode::BadRequest);
    }
    assert_eq!(daemon.list(), []);
}

#[test]
fn a_shell_gets_its_arguments_and_its_size() {
    let (data, mut daemon) = started();
    daemon.opens(data.runs_script(1, "echo $GIVEN; stty size; read line; stty size"));
    let mut reader = Reader::of(1);
    let shown = reader.until(&mut daemon, "24 80\r\n");
    assert_eq!(shown, "a word\r\n");
    let mut other = data.connects();
    other.says_hello();
    let size = |cols, rows| Call::Resize {
        shell: name(1),
        cols,
        rows,
    };
    assert_eq!(
        daemon.asks(size(100, 0)).unwrap_err().code,
        ErrorCode::BadRequest
    );
    assert_eq!(daemon.asks(size(100, 30)).unwrap(), Value::Null);
    let changed = other.until_changed(|_| true);
    assert_eq!((changed.cols, changed.rows), (100, 30));
    daemon.types(&name(1), "\n");
    reader.until(&mut daemon, "30 100\r\n");
    let pieces = daemon.reads(&name(1), 0, false).pieces;
    let sizes: Vec<_> = pieces
        .iter()
        .map(|piece| (piece.cols, piece.rows))
        .collect();
    assert_eq!(sizes, [(80, 24), (100, 30)]);
}

#[test]
fn the_end_of_a_shell_is_told_to_all_and_stays_until_it_is_closed() {
    let (data, mut daemon) = started();
    let mut other = data.connects();
    other.says_hello();
    for (number, script, typed, ended) in [
        (1, "exit 7", None, (Some(7), None, false)),
        (2, "read l; exit 1", Some(true), (Some(1), None, false)),
        (3, "read l; kill -9 $$", Some(false), (None, Some(9), true)),
    ] {
        let shell = daemon.opens(data.runs_script(number, script)).shell;
        if let Some(answer) = typed {
            daemon.types_as(&shell, b"\n", answer).unwrap();
        }
        let (code, signal, typed) = ended;
        let expected = ShellEnded {
            code,
            signal,
            typed,
        };
        assert_eq!(Reader::of(number).until_the_end(&mut daemon), expected);
        let told = other.until_changed(|held| held.ended.is_some());
        assert_eq!((&told.shell, told.ended), (&shell, Some(expected)));
        assert_eq!(daemon.list(), [told]);
        let late = daemon.types_as(&shell, b"a", false);
        is_error(late, ErrorCode::BadRequest);
        daemon.closes(&shell, false).unwrap();
        assert_eq!(daemon.list(), []);
    }
}

#[test]
fn typing_that_nobody_reads_has_a_limit_and_nothing_is_dropped() {
    let (data, mut daemon) = started();
    let script = "stty raw -echo; echo started; read go <go; head -c 1048576 | cksum; \
                  echo; head -c 3; echo over";
    let pipe = data.home.path().join("go");
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let shell = daemon.opens(data.runs_script(1, script)).shell;
    let mut reader = Reader::of(1);
    reader.until(&mut daemon, "started");
    let too_long = daemon.types_as(&shell, &vec![b'a'; MB + 1], false);
    is_error(too_long, ErrorCode::BadRequest);
    let paste: Vec<u8> = (0..MB).map(|n| b'a' + (n % 23) as u8).collect();
    let sent = daemon.sends(Call::Write {
        shell: shell.clone(),
        data: TerminalBytes(paste.clone()),
        answer: false,
    });
    is_error(daemon.types_as(&shell, b"b", false), ErrorCode::Busy);
    std::fs::write(&pipe, "\n").unwrap();
    assert_eq!(daemon.answer(sent).unwrap(), Value::Null);
    daemon.types(&shell, "end");
    let shown = reader.until(&mut daemon, "over");
    let file = data.home.path().join("paste");
    std::fs::write(&file, &paste).unwrap();
    let mut sum = Command::new("cksum");
    let sum = sum.stdin(File::open(file).unwrap()).output().unwrap();
    let sum = String::from_utf8(sum.stdout).unwrap();
    assert!(shown.contains(sum.trim()) && shown.contains("end"));
}

#[test]
fn a_folder_with_a_long_path_is_refused() {
    let data = Data::held();
    let long = data.folder.path().join("a".repeat(100));
    std::fs::create_dir(&long).unwrap();
    std::os::unix::fs::symlink(data.file("canvas.db"), long.join("canvas.db")).unwrap();
    std::fs::write(data.file("canvas.db"), "").unwrap();
    let refused = Command::new(PROGRAM).arg(&long).output().unwrap();
    refuses(&refused, "107");
    let missing = Command::new(PROGRAM).output().unwrap();
    assert_eq!(missing.status.code(), Some(2));
}
