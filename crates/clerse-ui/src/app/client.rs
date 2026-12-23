//! The socket to the daemon: NDJSON over a Unix stream (see `clerse_protocol`).
//!
//! A reader thread turns each line into a `ServerMsg` and pushes it into a
//! channel the window drains on its foreground task. Writes go straight to a
//! clone of the stream from the UI thread; they are small and the daemon reads
//! continuously, so they don't block in practice.
//! ponytail: blocking writes on the UI thread; move them to a writer thread if a
//! stalled daemon ever freezes the window.

use crate::state::no_daemon::{Age, NoDaemon, Press, age_of};
use clerse_protocol::{
    Call, DaemonVersion, ErrorCode, Node, Outcome, Request, RpcError, ServerMsg, encode,
};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use std::collections::{HashMap, HashSet};
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub enum Incoming {
    /// Boxed: a `Node` inside an event made `ServerMsg` much larger than `Closed`.
    Msg(Box<ServerMsg>),
    /// The answer to `node.list` with this request id. Megabytes for a canvas of many chats, so it is
    /// read straight to what it is: as a [`ServerMsg`] every message is a tree of values first, and
    /// what is kept of it lies scattered between the freed pieces of that.
    Nodes(u64, Vec<Node>),
    /// The reader hit EOF or an error; the connection is gone.
    Closed(String),
}

impl Incoming {
    pub fn msg(m: ServerMsg) -> Incoming {
        Incoming::Msg(Box::new(m))
    }
}

pub struct Conn {
    writer: UnixStream,
    next_id: u64,
    /// Calls waiting for their response, by request id.
    pending: HashMap<u64, Call>,
    /// Those of them that are `node.list`, for the reader thread.
    lists: Lists,
}

type Lists = Arc<Mutex<HashSet<u64>>>;

impl Conn {
    /// Write `call`; returns its request id (the response carries it back).
    pub fn send(&mut self, call: Call) -> std::io::Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        let line = encode(&Request {
            id,
            call: call.clone(),
        });
        if matches!(call, Call::NodeList { .. })
            && let Ok(mut lists) = self.lists.lock()
        {
            lists.insert(id);
        }
        self.writer.write_all(line.as_bytes())?;
        self.pending.insert(id, call);
        Ok(id)
    }

    /// Requests that never got an answer (the socket closed under them), with their ids.
    pub fn drain(&mut self) -> Vec<(u64, Call)> {
        self.pending.drain().collect()
    }

    /// The call a response answers, so the model knows what the result means.
    pub fn take(&mut self, id: u64) -> Option<Call> {
        self.pending.remove(&id)
    }
}

type Connection = (Conn, UnboundedReceiver<Incoming>);

/// How long a daemon we started may take to answer before the app says that it takes long.
const START_WAIT: Duration = Duration::from_secs(3);
/// How long after ours exited another app's daemon may take to answer: two apps opened together
/// both start one, and the second to claim the socket exits.
const OTHER_WAIT: Duration = Duration::from_millis(300);
/// How long a daemon may take to answer the questions asked before the app goes on with it.
const ANSWER_WAIT: Duration = Duration::from_secs(5);
/// How long a daemon told to stop may take to end its CLIs.
const STOP_WAIT: Duration = Duration::from_secs(10);

/// Finds the daemon to work with, across the tries of the connection loop.
pub struct Finder {
    /// Start one if nobody listens: at the app's start, once an old one is out of the way, and when
    /// the user says to. Not when a daemon just went away: that may be the user's doing.
    may_start: bool,
    /// An old daemon was stopped for ours. Done once per app: if the one we start is old too, the
    /// two would take turns forever.
    replaced: bool,
    /// This app has worked with a daemon.
    connected: bool,
    /// Ours, not answering yet.
    started: Option<Started>,
    /// Why ours did not start: it says more than that none runs, which is all a later try finds.
    failure: Option<String>,
    /// What a daemon said it put aside ([`NoDaemon::PutAside`]): it says so once, so it is kept
    /// until the user goes on.
    put_aside: Option<String>,
    start_wait: Duration,
}

impl Default for Finder {
    fn default() -> Finder {
        Finder {
            may_start: true,
            replaced: false,
            connected: false,
            started: None,
            failure: None,
            put_aside: None,
            start_wait: START_WAIT,
        }
    }
}

impl Finder {
    /// Connect to a daemon of this version, starting it if need be. An older one is stopped first,
    /// if it is idle or the user said to ([`Press::RestartNow`]); a newer one never. `pressed`: the
    /// button pressed since the last try began. Blocks up to seconds. A daemon that takes long to
    /// start is looked at again by the next try; one that refuses to (data of a newer Clerse, say)
    /// gives its own reason.
    pub fn find(&mut self, socket: &Path, pressed: Option<Press>) -> Result<Connection, NoDaemon> {
        self.find_with(socket, pressed, start_daemon)
    }

    fn find_with(
        &mut self,
        socket: &Path,
        pressed: Option<Press>,
        start: impl Fn(&Path) -> Result<Started, String>,
    ) -> Result<Connection, NoDaemon> {
        if pressed.is_some() {
            self.may_start = true;
            self.replaced = false;
            self.failure = None;
        }
        if pressed == Some(Press::GoOn) {
            self.put_aside = None;
        }
        self.look(socket, pressed == Some(Press::RestartNow), start)
    }

    fn look(
        &mut self,
        socket: &Path,
        end_work: bool,
        start: impl Fn(&Path) -> Result<Started, String>,
    ) -> Result<Connection, NoDaemon> {
        use NoDaemon::Down;
        loop {
            let mut link = match self.open(socket, &start)? {
                Some(link) => link,
                None => continue,
            };
            let age = match link.age().map_err(Down)? {
                // A window that worked with it goes on: they speak the same protocol.
                Age::Replaced { .. } if self.connected => Age::Same,
                Age::Replaced { work } => Age::Older { work },
                age => age,
            };
            self.put_aside = link.put_aside.take().or(self.put_aside.take());
            match age {
                Age::Same | Age::Replaced { .. } => {
                    if let Some(kept) = &self.put_aside {
                        return Err(NoDaemon::PutAside(kept.clone()));
                    }
                    self.may_start = false;
                    self.connected = true;
                    self.failure = None;
                    return link.run().map_err(|e| Down(cant_reach(socket, &e)));
                }
                // Its end is the user's doing: then ours starts, unless this window is the old part.
                Age::Newer => {
                    self.may_start = !self.connected;
                    return Err(NoDaemon::Newer {
                        replaced: self.connected,
                    });
                }
                Age::BeforeVersions => {
                    self.may_start = true;
                    return Err(NoDaemon::BeforeVersions);
                }
                Age::Older { .. } if self.replaced => {
                    return Err(Down(
                        "The installed clerse-daemon is older than this app: install Clerse again."
                            .into(),
                    ));
                }
                // The daemon says whether it is idle.
                Age::Older { work } => {
                    self.may_start = true;
                    if !link.stop(end_work).map_err(Down)? {
                        return Err(NoDaemon::Old {
                            work,
                            restarting: false,
                        });
                    }
                    if !link.ended() {
                        return Err(Down(
                            "The old version was told to stop and has not ended yet.".into(),
                        ));
                    }
                    self.replaced = true;
                }
            }
        }
    }

    /// Whoever listens on `socket`. `None`: nobody did, and ours was started.
    fn open(
        &mut self,
        socket: &Path,
        start: impl Fn(&Path) -> Result<Started, String>,
    ) -> Result<Option<Link>, NoDaemon> {
        let error = match Link::open(socket) {
            Ok(link) => {
                self.started = None;
                return Ok(Some(link));
            }
            Err(e) => e,
        };
        let failed = if let Some(ours) = &mut self.started {
            match ours.wait(socket, self.start_wait) {
                Answer::Link(link) => {
                    self.started = None;
                    return Ok(Some(link));
                }
                Answer::NotYet => return Err(NoDaemon::Starting(ours.says())),
                Answer::Ended(why) => why,
            }
        } else if std::mem::take(&mut self.may_start) {
            match start(socket) {
                Ok(ours) => {
                    self.started = Some(ours);
                    return Ok(None);
                }
                Err(why) => why,
            }
        } else {
            let why = (self.failure.clone()).unwrap_or_else(|| cant_reach(socket, &error));
            return Err(NoDaemon::Down(why));
        };
        self.started = None;
        self.failure = Some(failed.clone());
        Err(NoDaemon::Down(failed))
    }
}

fn cant_reach(socket: &Path, e: &std::io::Error) -> String {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    match e.kind() {
        NotFound | ConnectionRefused => {
            "The part of Clerse that runs in the background (clerse-daemon) has stopped.".into()
        }
        _ => format!("Can't reach clerse-daemon at {}: {e}", socket.display()),
    }
}

/// A daemon this app started that has not answered yet.
struct Started {
    child: Option<Child>,
    since: Instant,
    /// Where it writes what it does, and why it gives up (`clerse_daemon::log::tell_starter`). A
    /// file of this app's own: the log is shared, and on a disk that may be full.
    note: PathBuf,
    log: PathBuf,
}

enum Answer {
    Link(Link),
    NotYet,
    Ended(String),
}

impl Started {
    /// Wait for it to answer, up to `patience` after its start. Later calls only look.
    fn wait(&mut self, socket: &Path, patience: Duration) -> Answer {
        let mut until = self.since + patience;
        let mut ended = None;
        // A new daemon answers within tens of milliseconds: ask soon, then ever less often.
        let mut wait = Duration::from_millis(2);
        loop {
            if let Ok(link) = Link::open(socket) {
                return Answer::Link(link);
            }
            if ended.is_none()
                && let Some(Ok(Some(status))) = self.child.as_mut().map(Child::try_wait)
            {
                ended = Some(status);
                until = Instant::now() + OTHER_WAIT;
            }
            if Instant::now() > until {
                return match ended {
                    Some(status) => Answer::Ended(self.why_it_ended(status)),
                    None => Answer::NotYet,
                };
            }
            std::thread::sleep(wait);
            wait = (wait * 2).min(Duration::from_millis(100));
        }
    }

    /// What it says it does.
    fn says(&self) -> Option<String> {
        let text = std::fs::read(&self.note).ok()?;
        let text = String::from_utf8_lossy(&text).trim().to_owned();
        (!text.is_empty()).then_some(text)
    }

    /// The reason it gave, if it ended by its own decision (not, say, in a panic); else where to look.
    fn why_it_ended(&self, status: ExitStatus) -> String {
        (self.says().filter(|_| status.code() == Some(1))).unwrap_or_else(|| {
            format!(
                "clerse-daemon stopped at its start ({status}). {} may say why.",
                self.log.display()
            )
        })
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.note);
        // Reap it when it exits so it doesn't linger as a zombie while we run.
        if let Some(mut child) = self.child.take() {
            std::thread::spawn(move || child.wait());
        }
    }
}

/// Start this version's daemon.
fn start_daemon(socket: &Path) -> Result<Started, String> {
    let log = clerse_protocol::data_dir().join("daemon.log");
    let mut note = socket.as_os_str().to_owned();
    note.push(format!(".start.{}", std::process::id()));
    let note = PathBuf::from(note);
    new_note(&note).map_err(|e| format!("Clerse can't write {}: {e}", note.display()))?;
    Ok(Started {
        child: Some(spawn_daemon(&log, &note)?),
        since: Instant::now(),
        note,
        log,
    })
}

/// Where a connection's request ids start: at random, so that no other window's are the same (the
/// daemon keeps them with the messages, `NodeContent::send_id`). 52 bits: exact in any JSON.
fn first_id() -> u64 {
    use std::hash::{BuildHasher, Hasher, RandomState};
    RandomState::new().build_hasher().finish() >> 12
}

/// A connection the app has not gone on with yet: questions are asked and answered in turn.
struct Link {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
    /// [`DaemonVersion::put_aside`] of its answer.
    put_aside: Option<String>,
}

impl Link {
    fn open(socket: &Path) -> std::io::Result<Link> {
        let writer = UnixStream::connect(socket)?;
        writer.set_read_timeout(Some(ANSWER_WAIT))?;
        Ok(Link {
            reader: BufReader::new(writer.try_clone()?),
            writer,
            next_id: first_id(),
            put_aside: None,
        })
    }

    /// The answer to `call`. Events before it are dropped: the app reads everything once it goes on.
    fn ask(&mut self, call: Call) -> Result<Result<serde_json::Value, RpcError>, String> {
        let failed = |e: std::io::Error| format!("clerse-daemon does not answer: {e}");
        self.next_id += 1;
        let id = self.next_id;
        let line = encode(&Request { id, call });
        self.writer.write_all(line.as_bytes()).map_err(failed)?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.reader.read_line(&mut line).map_err(failed)? == 0 {
                return Err("clerse-daemon closed the connection".into());
            }
            if let Ok(ServerMsg::Response(r)) = serde_json::from_str(&line)
                && r.id == id
            {
                return Ok(match r.outcome {
                    Outcome::Result(v) => Ok(v),
                    Outcome::Error(e) => Err(e),
                });
            }
        }
    }

    fn age(&mut self) -> Result<Age, String> {
        let answer = match self.ask(Call::DaemonVersion {})? {
            Ok(v) => {
                let mut version: DaemonVersion = serde_json::from_value(v)
                    .map_err(|e| format!("clerse-daemon gives no readable version: {e}"))?;
                self.put_aside = version.put_aside.take();
                Ok(version)
            }
            Err(e) => Err(e),
        };
        age_of(answer)
    }

    /// Tell the daemon to stop; false: it is busy and `force` is not set.
    fn stop(&mut self, force: bool) -> Result<bool, String> {
        match self.ask(Call::DaemonStop { force })? {
            Ok(_) => Ok(true),
            Err(e) if e.code == ErrorCode::Busy => Ok(false),
            Err(e) => Err(format!("The old version does not stop: {}", e.message)),
        }
    }

    /// Wait until the daemon has closed this connection, as one that stops does. Not until nobody
    /// listens on its socket: the next daemon may do so already. False: it takes too long.
    fn ended(mut self) -> bool {
        let until = Instant::now() + STOP_WAIT;
        let mut line = Vec::new();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || self.writer.set_read_timeout(Some(left)).is_err() {
                return false;
            }
            line.clear();
            match self.reader.read_until(b'\n', &mut line) {
                Ok(0) => return true,
                Ok(_) => {} // an event
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return true,
            }
        }
    }

    /// Go on with this daemon: from here a thread reads what it sends.
    fn run(self) -> std::io::Result<Connection> {
        self.writer.set_read_timeout(None)?;
        let (tx, rx) = unbounded();
        let lists = Lists::default();
        let asked = lists.clone();
        std::thread::spawn(move || {
            let deliver = |msg| tx.unbounded_send(msg).is_ok();
            let reason = read_loop(self.reader, &asked, deliver);
            let _ = tx.unbounded_send(Incoming::Closed(reason));
        });
        let conn = Conn {
            writer: self.writer,
            next_id: self.next_id,
            pending: HashMap::new(),
            lists,
        };
        Ok((conn, rx))
    }
}

/// Reads lines until EOF; returns why it stopped. `deliver` returning false
/// (the window is gone) also stops it.
fn read_loop(
    reader: BufReader<UnixStream>,
    lists: &Lists,
    mut deliver: impl FnMut(Incoming) -> bool,
) -> String {
    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => return e.to_string(),
        };
        if line.trim().is_empty() {
            continue;
        }
        match read(&line, lists) {
            Ok(msg) => {
                if !deliver(msg) {
                    return "window closed".into();
                }
            }
            // A message from a newer daemon we can't parse: skip it, keep the connection.
            // Not what it says: that can be a chat, or the value of a folder's variable.
            Err(e) => eprintln!(
                "clerse: a daemon line of {} bytes does not read: {e}",
                line.len()
            ),
        }
    }
    "socket closed".into()
}

fn read(line: &str, lists: &Lists) -> serde_json::Result<Incoming> {
    #[derive(serde::Deserialize)]
    struct Answer {
        id: u64,
        result: Vec<Node>,
    }
    let listed =
        response_id(line).is_some_and(|id| lists.lock().is_ok_and(|mut lists| lists.remove(&id)));
    // One that is refused, or does not read as nodes, is an answer like any other.
    if listed && let Ok(Answer { id, result }) = serde_json::from_str(line) {
        return Ok(Incoming::Nodes(id, result));
    }
    serde_json::from_str(line).map(Incoming::msg)
}

/// The id of a response without reading the rest of it: the daemon writes it first.
fn response_id(line: &str) -> Option<u64> {
    let rest = line.strip_prefix(r#"{"id":"#)?;
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    rest[..end].parse().ok()
}

/// The empty file for what the daemon says about its start: it writes there only if it exists.
fn new_note(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let mut new = OpenOptions::new();
    new.write(true).create(true).truncate(true).mode(0o600);
    new.open(path).map(drop)
}

/// The daemon's log, private. A file, not a pipe: the daemon outlives this app, and writing to a
/// pipe nobody reads would block or end it. The daemon keeps it short, so it has to read it too.
fn open_log(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .mode(0o600)
        .open(path)
}

/// Start `clerse-daemon` from next to our own binary (dev builds and installs
/// put them side by side), else from PATH, its messages going to `log`, and those about its start to
/// `note` too. Detached into its own process group so it outlives this window and a Ctrl-C in our
/// terminal.
fn spawn_daemon(log: &Path, note: &Path) -> Result<Child, String> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("clerse-daemon")))
        .filter(|p| p.exists());
    let program = beside.unwrap_or_else(|| "clerse-daemon".into());
    let messages =
        open_log(log).map_err(|e| format!("Clerse can't write {}: {e}", log.display()))?;
    super::gpu::own_environment(&mut Command::new(&program))
        .env("CLERSE_START_NOTE", note)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(messages)
        .process_group(0)
        .spawn()
        .map_err(|e| match e.kind() {
            // `cargo run -p clerse-ui` builds only this binary, not the daemon beside it.
            std::io::ErrorKind::NotFound => {
                "clerse-daemon is missing: it belongs beside clerse or on PATH. Install Clerse again \
                 (from a checkout: `cargo build` builds both)."
                    .to_string()
            }
            _ => format!("Clerse can't start {}: {e}", program.display()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{Event, PROTOCOL, Response, Work};
    use std::io::{BufRead, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    /// `script` run as the daemon; `$NOTE` is where it says what it does.
    fn script(dir: &Path, script: &str) -> Started {
        let note = dir.join("note");
        let log = dir.join("daemon.log");
        Started {
            child: Some(
                Command::new("sh")
                    .args(["-c", script])
                    .env("NOTE", &note)
                    .stderr(open_log(&log).unwrap())
                    .spawn()
                    .unwrap(),
            ),
            since: Instant::now(),
            note,
            log,
        }
    }

    /// `finder`'s tries until `is` says that what it finds is what the test waits for.
    fn until(
        finder: &mut Finder,
        socket: &Path,
        is: impl Fn(&Result<(), NoDaemon>) -> bool,
    ) -> Result<(), NoDaemon> {
        let give_up = Instant::now() + Duration::from_secs(30);
        loop {
            let found = (finder.find_with(socket, None, |_| panic!("started unasked"))).map(|_| ());
            if is(&found) {
                return found;
            }
            assert!(Instant::now() < give_up, "{found:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn work(turns: u32) -> Work {
        Work {
            turns,
            ..Default::default()
        }
    }

    /// A daemon of protocol `protocol` (None: v0.1.0's, which knows neither call) with `turns`
    /// running, served until it is told to stop. Every call it gets goes to `calls`.
    fn fake_daemon(socket: &Path, protocol: Option<u32>, turns: u32, calls: mpsc::Sender<Call>) {
        fake_daemon_then(socket, protocol, turns, calls, || {});
    }

    /// `then`: what happens once it no longer listens, before it is over.
    fn fake_daemon_then(
        socket: &Path,
        protocol: Option<u32>,
        turns: u32,
        calls: mpsc::Sender<Call>,
        then: impl FnOnce() + Send + 'static,
    ) {
        fake_daemon_with(socket, protocol, turns, calls, then, None, false);
    }

    /// `aside`: what it put aside, for its first answer. `replaced`: its program was.
    fn fake_daemon_with(
        socket: &Path,
        protocol: Option<u32>,
        turns: u32,
        calls: mpsc::Sender<Call>,
        then: impl FnOnce() + Send + 'static,
        mut aside: Option<String>,
        replaced: bool,
    ) {
        let listener = UnixListener::bind(socket).unwrap();
        let path = socket.to_owned();
        let mut then = Some(then);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let Ok(line) = line else { break };
                    let req: Request = serde_json::from_str(&line).unwrap();
                    let _ = calls.send(req.call.clone());
                    let error = |code| Outcome::Error(RpcError::new(code, "no"));
                    let stops =
                        matches!(req.call, Call::DaemonStop { force } if force || turns == 0);
                    let outcome = match (protocol, req.call) {
                        (None, _) => error(ErrorCode::BadRequest),
                        (Some(protocol), Call::DaemonVersion {}) => {
                            let v = DaemonVersion {
                                version: env!("CARGO_PKG_VERSION").into(),
                                protocol,
                                work: work(turns),
                                put_aside: aside.take(),
                                replaced,
                            };
                            Outcome::Result(serde_json::to_value(v).unwrap())
                        }
                        _ if stops => Outcome::Result(serde_json::Value::Null),
                        _ => error(ErrorCode::Busy),
                    };
                    let answer = encode(&Response {
                        id: req.id,
                        outcome,
                    });
                    stream.write_all(answer.as_bytes()).unwrap();
                    if stops {
                        std::fs::remove_file(&path).unwrap();
                        (then.take().unwrap())();
                        return;
                    }
                }
            }
        });
    }

    /// Look for a daemon where `fake_daemon(protocol, turns)` runs; `started` is the protocol of
    /// the one the app starts. Returns what was found and every call the daemons got.
    fn found(
        protocol: Option<u32>,
        turns: u32,
        restart: bool,
        started: u32,
    ) -> (Result<(), NoDaemon>, Vec<Call>) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("s.sock");
        let (tx, calls) = mpsc::channel();
        fake_daemon(&socket, protocol, turns, tx.clone());
        let start = |socket: &Path| {
            fake_daemon(socket, Some(started), 0, tx.clone());
            Ok(script(dir.path(), "exit 0"))
        };
        let pressed = restart.then_some(Press::RestartNow);
        let found = Finder::default().find_with(&socket, pressed, start);
        let found = found.map(|_| ());
        (found, calls.try_iter().collect())
    }

    const VERSION: Call = Call::DaemonVersion {};
    const OLD: Option<u32> = Some(PROTOCOL - 1);

    fn stop(force: bool) -> Call {
        Call::DaemonStop { force }
    }

    #[test]
    fn only_an_older_daemon_is_stopped_and_only_when_idle_or_told_to() {
        let busy = NoDaemon::Old {
            work: work(2),
            restarting: false,
        };
        let same = Some(PROTOCOL);
        assert_eq!(found(same, 2, true, PROTOCOL), (Ok(()), vec![VERSION]));
        let newer = found(Some(PROTOCOL + 1), 0, true, PROTOCOL);
        assert_eq!(
            newer,
            (Err(NoDaemon::Newer { replaced: false }), vec![VERSION])
        );
        let first = found(None, 0, true, PROTOCOL);
        assert_eq!(first, (Err(NoDaemon::BeforeVersions), vec![VERSION]));
        assert_eq!(
            found(OLD, 2, false, PROTOCOL),
            (Err(busy), vec![VERSION, stop(false)])
        );
        for (turns, restart) in [(0, false), (2, true)] {
            assert_eq!(
                found(OLD, turns, restart, PROTOCOL),
                (Ok(()), vec![VERSION, stop(restart), VERSION])
            );
        }
    }

    /// The daemon says it once; the app until the user goes on.
    #[test]
    fn data_that_was_put_aside_is_told_until_the_user_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("s.sock");
        let (calls, _got) = mpsc::channel();
        let kept = "/data/canvas.db.old".to_owned();
        fake_daemon_with(
            &socket,
            Some(PROTOCOL),
            0,
            calls,
            || {},
            Some(kept.clone()),
            false,
        );
        let mut finder = Finder::default();
        let mut find =
            |pressed| (finder.find_with(&socket, pressed, |_| panic!("one runs"))).map(|_| ());
        let told = Err(NoDaemon::PutAside(kept));
        assert_eq!((find(None), find(None)), (told.clone(), told.clone()));
        assert_eq!(
            find(Some(Press::TryAgain)),
            told,
            "pressed before it was said"
        );
        assert_eq!(find(Some(Press::GoOn)), Ok(()));
    }

    /// Two builds of one release: the new app does not go on with the old daemon. A window that
    /// worked with it does, or a lost connection would end what runs.
    #[test]
    fn a_daemon_whose_program_was_replaced_is_stopped_by_an_app_that_starts() {
        for connected in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("s.sock");
            let (tx, calls) = mpsc::channel();
            fake_daemon_with(&socket, Some(PROTOCOL), 0, tx.clone(), || {}, None, true);
            let start = |socket: &Path| {
                fake_daemon(socket, Some(PROTOCOL), 0, tx.clone());
                Ok(script(dir.path(), "exit 0"))
            };
            let mut finder = Finder {
                connected,
                ..Finder::default()
            };
            assert!(finder.find_with(&socket, None, start).is_ok());
            let stopped = [VERSION, stop(false), VERSION];
            let asked: Vec<Call> = calls.try_iter().collect();
            assert_eq!(asked, stopped[..if connected { 1 } else { 3 }]);
        }
    }

    /// An installation whose daemon is older than its app: said, not restarted forever.
    #[test]
    fn an_older_daemon_of_our_own_is_not_stopped_again() {
        let (found, calls) = found(OLD, 0, false, PROTOCOL - 1);
        assert!(matches!(&found, Err(NoDaemon::Down(why)) if why.contains("install Clerse again")));
        assert_eq!(calls, [VERSION, stop(false), VERSION]);
    }

    #[test]
    fn a_daemon_that_refuses_to_start_gives_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().join("data"); // made by `open_log`
        let start_error = |run: &str| {
            let find =
                Finder::default().find_with(&dir.join("s.sock"), None, |_| Ok(script(&dir, run)));
            match find.map(|_| ()) {
                Err(NoDaemon::Down(why)) => why,
                other => panic!("{other:?}"),
            }
        };
        let refused = "echo 'this data was upgraded' >$NOTE; exit 1";
        assert_eq!(start_error(refused), "this data was upgraded");
        // Not its own decision: what it was doing is no reason. Where to look.
        let said = start_error("echo 'Copying' >$NOTE; exit 101");
        assert!(said.contains("exit status: 101"), "{said}");
        assert!(said.contains("daemon.log"), "{said}");
        assert!(start_error("exit 1").contains("daemon.log"));
        assert!(!dir.join("note").exists());

        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join("daemon.log")), 0o600);
    }

    /// A start that copies a large database: said while it lasts, then its reason, which stays until
    /// the user has it tried again.
    #[test]
    fn a_slow_start_is_told_then_its_failure_and_the_next_one_only_when_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("s.sock");
        let gate = dir.path().join("gate");
        assert!(
            Command::new("mkfifo")
                .arg(&gate)
                .status()
                .unwrap()
                .success()
        );
        let slow = "echo Copying >$NOTE; read x <gate; echo 'the disk is full' >$NOTE; exit 1";
        let mut finder = Finder {
            start_wait: Duration::ZERO,
            ..Finder::default()
        };
        let first = finder.find_with(&socket, None, |_| {
            let run = format!("cd '{}'; {slow}", dir.path().display());
            Ok(script(dir.path(), &run))
        });
        assert!(matches!(first.map(|_| ()), Err(NoDaemon::Starting(_))));
        let copies = Err(NoDaemon::Starting(Some("Copying".into())));
        until(&mut finder, &socket, |f| *f == copies).unwrap_err();
        std::fs::write(&gate, "go\n").unwrap();
        let full = Err(NoDaemon::Down("the disk is full".into()));
        until(&mut finder, &socket, |f| *f == full).unwrap_err();
        until(&mut finder, &socket, |f| *f == full).unwrap_err();

        let (tx, _calls) = mpsc::channel();
        let again = finder.find_with(&socket, Some(Press::TryAgain), |socket| {
            fake_daemon(socket, Some(PROTOCOL), 0, tx.clone());
            Ok(script(dir.path(), "exit 0"))
        });
        assert_eq!(again.map(|_| ()), Ok(()));
    }

    /// "Try again" was pressed for another reason than an old daemon's work: that goes on.
    #[test]
    fn only_restart_now_ends_what_runs() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("s.sock");
        let (tx, calls) = mpsc::channel();
        fake_daemon(&socket, OLD, 1, tx);
        let mut finder = Finder::default();
        let mut press = |button| {
            let found = finder.find_with(&socket, Some(button), |_| Err("no".into()));
            found.map(|_| ())
        };
        // Also right after a try that found the old one: the press may be older than that.
        for _ in 0..2 {
            assert!(matches!(press(Press::TryAgain), Err(NoDaemon::Old { .. })));
        }
        let down = Err(NoDaemon::Down("no".into()));
        assert_eq!(press(Press::RestartNow), down, "it was ended");
        let calls: Vec<_> = calls.try_iter().collect();
        assert_eq!(
            calls,
            [
                VERSION,
                stop(false),
                VERSION,
                stop(false),
                VERSION,
                stop(true)
            ]
        );
    }

    /// Another updated app was faster: its daemon listens before the old one is over.
    #[test]
    fn the_daemon_that_took_over_is_not_taken_for_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("s.sock");
        let (tx, calls) = mpsc::channel();
        let next = (socket.clone(), tx.clone());
        fake_daemon_then(&socket, OLD, 0, tx, move || {
            fake_daemon(&next.0, Some(PROTOCOL), 0, next.1);
        });
        let found = Finder::default().find_with(&socket, None, |_| panic!("one runs"));
        assert_eq!(found.map(|_| ()), Ok(()));
        let calls: Vec<_> = calls.try_iter().collect();
        assert_eq!(calls, [VERSION, stop(false), VERSION]);
    }

    /// Found by an app that has worked with a daemon, a newer one means that its window is old;
    /// else that an older version was installed.
    #[test]
    fn a_newer_daemon_means_an_old_window_or_an_old_installation() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, _calls) = mpsc::channel();
        let [ours, newer] = ["ours", "newer"].map(|n| dir.path().join(n));
        fake_daemon(&ours, Some(PROTOCOL), 0, tx.clone());
        fake_daemon(&newer, Some(PROTOCOL + 1), 0, tx);
        let mut finder = Finder::default();
        let mut find = |socket: &Path| {
            let found = finder.find_with(socket, None, |_| panic!("one runs"));
            found.map(|_| ())
        };
        assert_eq!(find(&newer), Err(NoDaemon::Newer { replaced: false }));
        assert_eq!(find(&ours), Ok(()));
        assert_eq!(find(&newer), Err(NoDaemon::Newer { replaced: true }));
    }

    #[test]
    fn no_two_connections_have_the_same_request_ids() {
        let ids: HashSet<u64> = (0..100).map(|_| first_id()).collect();
        let far = |a: &u64| ids.iter().all(|b| a == b || a.abs_diff(*b) > 1 << 20);
        assert!(ids.len() == 100 && ids.iter().all(far), "{ids:?}");
    }

    #[test]
    fn round_trip_over_a_real_socket() {
        let dir = std::env::temp_dir().join(format!("clerse-ui-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.sock");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();

        // Fake daemon: answer one request, push one event, hang up.
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(s.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let req: Request = serde_json::from_str(&line).unwrap();
            assert_eq!(req.call, Call::ProjectList {});
            let resp = Response {
                id: req.id,
                outcome: Outcome::Result(serde_json::json!([])),
            };
            s.write_all(encode(&resp).as_bytes()).unwrap();
            s.write_all(b"not json\n").unwrap(); // must be skipped
            let ev = Event::AssistantDelta {
                node_id: 1,
                text: "hi".into(),
                offset: None,
            };
            s.write_all(encode(&ev).as_bytes()).unwrap();
        });

        let (mut conn, mut rx) = Link::open(&path).unwrap().run().unwrap();
        let id = conn.send(Call::ProjectList {}).unwrap();
        let next = |rx: &mut UnboundedReceiver<Incoming>| {
            futures::executor::block_on(futures::StreamExt::next(rx))
        };
        match next(&mut rx) {
            Some(Incoming::Msg(m)) => match *m {
                ServerMsg::Response(r) => {
                    assert_eq!(r.id, id, "send returns the id the response carries");
                    assert_eq!(conn.take(r.id), Some(Call::ProjectList {}));
                }
                _ => panic!("expected a response"),
            },
            _ => panic!("expected a message"),
        }
        assert!(matches!(
            next(&mut rx),
            Some(Incoming::Msg(m)) if matches!(&*m, ServerMsg::Event(e) if matches!(**e, Event::AssistantDelta { .. }))
        ));
        assert!(matches!(next(&mut rx), Some(Incoming::Closed(_))));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The answer to `node.list` is never a tree of values (see [`Incoming::Nodes`]); any other
    /// answer is, also a refusal of that call and a list that is empty of something else.
    #[test]
    fn a_list_of_nodes_is_read_as_nodes() {
        let node = serde_json::json!({
            "id": 7, "project_id": 1, "parent_id": null, "role": "user", "status": "done",
            "content": {"text": "hi"}, "claude_session_id": null, "x": 0.0, "y": 0.0, "created_at": 0
        });
        let answer = |id, outcome| encode(&Response { id, outcome });
        let lists = Lists::default();
        lists.lock().unwrap().extend([4, 5]);
        let ok = |v: serde_json::Value| Outcome::Result(v);

        let line = answer(3, ok(serde_json::json!([])));
        assert!(matches!(read(&line, &lists), Ok(Incoming::Msg(_))));
        let line = answer(4, ok(serde_json::json!([node])));
        assert!(matches!(read(&line, &lists), Ok(Incoming::Nodes(4, n)) if n[0].id == 7));
        let line = answer(5, Outcome::Error(RpcError::new(ErrorCode::NotFound, "no")));
        assert!(matches!(read(&line, &lists), Ok(Incoming::Msg(_))));
        assert!(lists.lock().unwrap().is_empty());
    }
}
