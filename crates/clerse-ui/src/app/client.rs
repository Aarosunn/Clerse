//! The socket to the daemon: NDJSON over a Unix stream (see `clerse_protocol`).
//!
//! A reader thread turns each line into a `ServerMsg` and pushes it into a
//! channel the window drains on its foreground task. Another one writes
//! ([`writer`]): the window waits for neither.

mod writer;

use self::writer::{Limits, Writer};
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
    /// The daemon has stopped reading (true), or goes on.
    Stuck(bool),
    /// The reader hit EOF or an error; the connection is gone.
    Closed(String),
}

impl Incoming {
    pub fn msg(m: ServerMsg) -> Incoming {
        Incoming::Msg(Box::new(m))
    }
}

pub struct Conn {
    writer: Writer,
    next_id: u64,
    /// Calls waiting for their response, by request id.
    pending: HashMap<u64, Call>,
    /// Those of them that are `node.list`, for the reader thread.
    lists: Lists,
}

/// A call that has no answer.
pub struct Open {
    pub id: u64,
    pub call: Call,
    /// The daemon was sent all of it.
    pub written: bool,
}

type Lists = Arc<Mutex<HashSet<u64>>>;

impl Conn {
    /// `call` goes out after those before it; returns its request id (the response carries it back).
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
        self.writer.push(id, line)?;
        self.pending.insert(id, call);
        Ok(id)
    }

    /// Requests that never got an answer (the socket closed under them), in the order they were
    /// made.
    pub fn drain(&mut self) -> Vec<Open> {
        let last = self.writer.written();
        let open = |(id, call)| Open {
            id,
            call,
            written: id <= last,
        };
        let mut all: Vec<_> = self.pending.drain().map(open).collect();
        all.sort_by_key(|o| o.id);
        all
    }

    /// The app ends: waits until all is written, for `patience` at most.
    pub fn finish(&self, patience: Duration) {
        self.writer.finish(patience);
    }

    /// Requests without an answer yet, with their ids.
    pub fn unanswered(&self) -> impl Iterator<Item = (u64, &Call)> {
        self.pending.iter().map(|(id, call)| (*id, call))
    }

    /// The call a response answers, so the model knows what the result means.
    pub fn take(&mut self, id: u64) -> Option<Call> {
        self.pending.remove(&id)
    }
}

pub(crate) type Connection = (Conn, UnboundedReceiver<Incoming>);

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
    /// The daemon connected to last ([`DaemonVersion::started_at`]).
    daemon: i64,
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
            daemon: 0,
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

    /// The daemon connected to last ([`DaemonVersion::started_at`]).
    pub fn daemon(&self) -> i64 {
        self.daemon
    }

    /// Waits for `wait`, but no longer than the daemon connected to last runs. Blocks.
    pub fn wait(&mut self, socket: &Path, wait: Duration) {
        let until = Instant::now() + wait;
        let Ok(mut link) = Link::open(socket) else {
            return;
        };
        let answered = link.age().is_ok();
        self.put_aside = link.put_aside.take().or(self.put_aside.take());
        if answered && link.started_at == self.daemon {
            link.ended(until.saturating_duration_since(Instant::now()));
        }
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
                    self.daemon = link.started_at;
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
                    if !link.ended(STOP_WAIT) {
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
    /// [`DaemonVersion::started_at`] of its answer.
    started_at: i64,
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
            started_at: 0,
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
                self.started_at = version.started_at;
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
    /// listens on its socket: the next daemon may do so already. False: not within `patience`.
    fn ended(mut self, patience: Duration) -> bool {
        let until = Instant::now() + patience;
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

    /// Go on with this daemon: from here one thread reads what it sends and one writes.
    fn run(self) -> std::io::Result<Connection> {
        self.run_with(Limits::default())
    }

    fn run_with(self, limits: Limits) -> std::io::Result<Connection> {
        self.writer.set_read_timeout(None)?;
        let (tx, rx) = unbounded();
        let lists = Lists::default();
        let asked = lists.clone();
        let told = tx.clone();
        let stuck = move |on| {
            told.unbounded_send(Incoming::Stuck(on)).ok();
        };
        let (writer, writing) = Writer::start(self.writer, limits, stuck)?;
        std::thread::spawn(move || {
            let deliver = |msg| tx.unbounded_send(msg).is_ok();
            let reason = read_loop(self.reader, &asked, deliver);
            // Before the window hears of the end: by then it is known what was written.
            writing.join();
            let _ = tx.unbounded_send(Incoming::Closed(reason));
        });
        let conn = Conn {
            writer,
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

/// A connection whose other end the test has.
#[cfg(test)]
pub(crate) fn pair() -> (Connection, UnixStream) {
    let (mine, daemon) = UnixStream::pair().unwrap();
    let link = Link {
        reader: BufReader::new(mine.try_clone().unwrap()),
        writer: mine,
        next_id: 0,
        put_aside: None,
        started_at: 0,
    };
    (link.run().unwrap(), daemon)
}

#[cfg(test)]
mod tests;
