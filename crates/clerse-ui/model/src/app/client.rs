//! The socket to the daemon. Which daemon it goes on with: ADR 0027; one that stands still: ADR
//! 0036.

pub mod again;
pub mod remote;
pub mod updates;
mod writer;

use self::again::Open;
use self::writer::{Limits, Writer};
use crate::state::no_daemon::{Age, NoDaemon, Press, age_of};
use clerse_protocol::{
    Call, DaemonVersion, ErrorCode, Node, Outcome, Place, ProjectId, Request, RpcError, ServerMsg,
    View, ViewId, ViewItem, encode,
};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use rustix::process::{Pid, Signal};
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
    Msg(Box<ServerMsg>),
    Nodes(u64, Vec<Node>),
    Unread,
    Stuck(bool),
    Closed(String),
}

impl Incoming {
    pub fn msg(m: ServerMsg) -> Incoming {
        Incoming::Msg(Box::new(m))
    }

    pub fn answers(&self) -> Option<u64> {
        match self {
            Incoming::Msg(m) => match &**m {
                ServerMsg::Response(r) => Some(r.id),
                ServerMsg::Event(_) => None,
            },
            Incoming::Nodes(id, _) => Some(*id),
            Incoming::Unread | Incoming::Stuck(_) | Incoming::Closed(_) => None,
        }
    }
}

pub struct Conn {
    writer: Writer,
    next_id: u64,
    pending: HashMap<u64, (u64, Open)>,
    sent: u64,
    lists: Lists,
    socket: Option<PathBuf>,
    place: Option<Place>,
    line: Option<remote::Line>,
    pub met: Option<remote::Met>,
    pub told: updates::Told,
}

type Lists = Arc<Mutex<HashSet<u64>>>;

impl Conn {
    pub fn send(&mut self, call: Call) -> std::io::Result<u64> {
        let line = call.clone();
        self.send_as(call, line)
    }

    pub fn send_as(&mut self, call: Call, line: Call) -> std::io::Result<u64> {
        let open = self.open(call, line);
        self.write(&open)?;
        let id = open.id;
        self.pending.insert(id, (self.sent, open));
        Ok(id)
    }

    fn write(&mut self, open: &Open) -> std::io::Result<()> {
        if matches!(open.call, Call::NodeList { .. })
            && let Ok(mut lists) = self.lists.lock()
        {
            lists.insert(open.id);
        }
        self.sent += 1;
        self.writer.push(self.sent, open.line())
    }

    pub fn drain(&mut self) -> Vec<Open> {
        let last = self.writer.written();
        let mut all: Vec<_> = self.pending.drain().map(|(_, sent)| sent).collect();
        all.sort_by_key(|(nth, _)| *nth);
        for (nth, open) in &mut all {
            open.written |= *nth <= last;
        }
        all.into_iter().map(|(_, open)| open).collect()
    }

    pub fn socket(&self) -> Option<&Path> {
        self.socket.as_deref()
    }

    pub fn finish(&self, patience: Duration) {
        self.writer.finish(patience);
        if let Some(line) = &self.line {
            line.end();
        }
    }

    pub fn unanswered(&self) -> impl Iterator<Item = (u64, &Call)> {
        self.pending.iter().map(|(id, (_, open))| (*id, &open.call))
    }

    pub fn take(&mut self, id: u64) -> Option<Call> {
        self.answered(id).map(|open| open.call)
    }

    pub(crate) fn answered(&mut self, id: u64) -> Option<Open> {
        self.pending.remove(&id).map(|(_, open)| open)
    }
}

pub type Connection = (Conn, UnboundedReceiver<Incoming>);

const START_WAIT: Duration = Duration::from_secs(3);
const OTHER_WAIT: Duration = Duration::from_millis(300);
const ANSWER_WAIT: Duration = Duration::from_secs(5);
const STOP_WAIT: Duration = Duration::from_secs(10);

pub struct Finder {
    may_start: bool,
    replaced: bool,
    connected: bool,
    daemon: i64,
    started: Option<Started>,
    failure: Option<String>,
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
    pub fn find(&mut self, socket: &Path, pressed: Option<Press>) -> Result<Connection, NoDaemon> {
        self.find_with(socket, pressed, start_daemon)
    }

    pub fn daemon(&self) -> i64 {
        self.daemon
    }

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
            let Some(mut link) = self.open(socket, &start)? else {
                continue;
            };
            let age = link.age().inspect_err(|e| {
                self.may_start |= matches!(e, NoDaemon::Locked(_));
            });
            let age = match age? {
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

pub(crate) fn locked_out(why: Option<&String>, daemon: u32) -> String {
    let why = why.map_or("the key was not taken", String::as_str);
    format!(
        "clerse-daemon runs, but this window can't get its key ({why}). If it stays so, run \
         `kill {daemon}` (it saves and exits): this window then starts it again."
    )
}

pub(crate) fn cant_reach(socket: &Path, e: &std::io::Error) -> String {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    match e.kind() {
        NotFound | ConnectionRefused => {
            "The part of Clerse that runs in the background (clerse-daemon) has stopped.".into()
        }
        _ => format!("Can't reach clerse-daemon at {}: {e}", socket.display()),
    }
}

struct Started {
    child: Option<Child>,
    since: Instant,
    note: PathBuf,
    log: PathBuf,
}

enum Answer {
    Link(Link),
    NotYet,
    Ended(String),
}

impl Started {
    fn wait(&mut self, socket: &Path, patience: Duration) -> Answer {
        let mut until = self.since + patience;
        let mut ended = None;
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

    fn says(&self) -> Option<String> {
        let text = std::fs::read(&self.note).ok()?;
        let text = String::from_utf8_lossy(&text).trim().to_owned();
        (!text.is_empty()).then_some(text)
    }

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
        if let Some(mut child) = self.child.take() {
            std::thread::spawn(move || child.wait());
        }
    }
}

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

fn first_id() -> u64 {
    use std::hash::{BuildHasher, Hasher, RandomState};
    RandomState::new().build_hasher().finish() >> 12
}

const STORE_TRIES: usize = 3;

pub fn store_text_on_its_own_connection(
    socket: &Path,
    project_id: ProjectId,
    view_id: ViewId,
    text: &str,
) -> Result<(), String> {
    let mut link = Link::open(socket).map_err(|e| cant_reach(socket, &e))?;
    let key = link.key.clone().ok();
    let said = |e: RpcError| e.message;
    link.ask(Call::DaemonVersion {
        key,
        tells_user: false,
        client: None,
        lean: false,
    })?
    .map_err(said)?;
    for _ in 0..STORE_TRIES {
        let views = link.ask(Call::ViewList { project_id })?.map_err(said)?;
        let views: Vec<View> = serde_json::from_value(views).map_err(|e| e.to_string())?;
        let Some(card) = views.into_iter().find(|v| v.id == view_id) else {
            return Ok(());
        };
        let item = ViewItem {
            text: Some(text.into()),
            tool_use_id: None,
            ..card.item
        };
        match link.ask(crate::viewer::item_call(view_id, item))? {
            Ok(_) => return Ok(()),
            Err(e) if e.code == ErrorCode::NotFound => return Ok(()),
            Err(e) if e.code == ErrorCode::Conflict => {}
            Err(e) => return Err(e.message),
        }
    }
    Err("another window keeps changing a docked card".into())
}

struct Link {
    socket: Option<PathBuf>,
    key: Result<String, String>,
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
    put_aside: Option<String>,
    started_at: i64,
    place: Option<Place>,
    line: Option<remote::Line>,
    told: updates::Told,
}

impl Link {
    fn open(socket: &Path) -> std::io::Result<Link> {
        let writer = UnixStream::connect(socket)?;
        writer.set_read_timeout(Some(ANSWER_WAIT))?;
        let path = clerse_protocol::key_path(socket);
        let key = clerse_protocol::read_key(&path).map_err(|e| format!("{}: {e}", path.display()));
        Ok(Link {
            socket: Some(socket.into()),
            key,
            reader: BufReader::new(writer.try_clone()?),
            writer,
            next_id: first_id(),
            put_aside: None,
            started_at: 0,
            place: None,
            line: None,
            told: Default::default(),
        })
    }

    fn ask(&mut self, call: Call) -> Result<Result<serde_json::Value, RpcError>, String> {
        let failed = |e: std::io::Error| format!("clerse-daemon does not answer: {e}");
        self.next_id += 1;
        let id = self.next_id;
        let line = encode(&Request {
            id,
            call,
            once: None,
        });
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

    fn age(&mut self) -> Result<Age, NoDaemon> {
        use NoDaemon::{Down, Locked};
        let key = self.key.as_ref().ok().cloned();
        let mut locked = None;
        let asks = Call::DaemonVersion {
            key,
            tells_user: true,
            client: None,
            lean: false,
        };
        let answer = match self.ask(asks).map_err(Down)? {
            Ok(v) => {
                let mut version: DaemonVersion = serde_json::from_value(v)
                    .map_err(|e| Down(format!("clerse-daemon gives no readable version: {e}")))?;
                locked = version.locked.then_some(version.pid);
                self.put_aside = version.put_aside.take();
                self.started_at = version.started_at;
                self.place = again::place_of(&version);
                self.told = updates::Told::by(&version);
                Ok(version)
            }
            Err(e) if e.code == ErrorCode::NotAllowed => {
                return Err(Locked(e.message));
            }
            Err(e) => Err(e),
        };
        match (age_of(answer).map_err(Down)?, locked) {
            (Age::Newer, _) => Ok(Age::Newer),
            (_, Some(daemon)) => Err(Locked(locked_out(self.key.as_ref().err(), daemon))),
            (age, None) => Ok(age),
        }
    }

    fn stop(&mut self, force: bool) -> Result<bool, String> {
        match self.ask(Call::DaemonStop { force })? {
            Ok(_) => Ok(true),
            Err(e) if e.code == ErrorCode::Busy => Ok(false),
            Err(e) => Err(format!("The old version does not stop: {}", e.message)),
        }
    }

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
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return true,
            }
        }
    }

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
            // ADR 0036, "A daemon that stands still": what was not written by then did not arrive.
            writing.join();
            let _ = tx.unbounded_send(Incoming::Closed(reason));
        });
        let conn = Conn {
            writer,
            next_id: self.next_id,
            pending: HashMap::new(),
            sent: 0,
            lists,
            socket: self.socket,
            place: self.place,
            line: self.line,
            met: None,
            told: self.told,
        };
        Ok((conn, rx))
    }
}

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
            // Its size only: a folder's variables stand in no log (ADR 0032).
            Err(e) => {
                eprintln!(
                    "clerse: a daemon line of {} bytes does not read: {e}",
                    line.len()
                );
                if is_event(&line) && !deliver(Incoming::Unread) {
                    return "window closed".into();
                }
            }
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
    if listed && let Ok(Answer { id, result }) = serde_json::from_str(line) {
        return Ok(Incoming::Nodes(id, result));
    }
    serde_json::from_str(line).map(Incoming::msg)
}

fn is_event(line: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(line).is_ok_and(|v| v.get("event").is_some())
}

fn response_id(line: &str) -> Option<u64> {
    let rest = line.strip_prefix(r#"{"id":"#)?;
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    rest[..end].parse().ok()
}

fn new_note(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let mut new = OpenOptions::new();
    new.write(true).create(true).truncate(true).mode(0o600);
    new.open(path).map(drop)
}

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

fn spawn_daemon(log: &Path, note: &Path) -> Result<Child, String> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("clerse-daemon")))
        .filter(|p| p.exists());
    let program = beside.unwrap_or_else(|| "clerse-daemon".into());
    let messages =
        open_log(log).map_err(|e| format!("Clerse can't write {}: {e}", log.display()))?;
    in_own_session(super::gpu::own_environment(&mut Command::new(&program)))
        .env("CLERSE_START_NOTE", note)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(messages)
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                "clerse-daemon is missing: it belongs beside clerse or on PATH. Install Clerse again \
                 (from a checkout: `cargo build` builds both)."
                    .to_string()
            }
            _ => format!("Clerse can't start {}: {e}", program.display()),
        })
}

fn in_own_session(command: &mut Command) -> &mut Command {
    session_of_its_own(command, None)
}

fn session_of_its_own(command: &mut Command, ends_with: Option<Pid>) -> &mut Command {
    use rustix::process::{getppid, setsid};
    let in_the_child = move || {
        setsid()?;
        let Some(us) = ends_with else { return Ok(()) };
        #[cfg(target_os = "linux")]
        rustix::process::set_parent_process_death_signal(Some(Signal::TERM))?;
        match getppid() == Some(us) {
            true => Ok(()),
            false => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    };
    // SAFETY: after the fork only system calls, which signal-safety(7) allows, and no allocation.
    unsafe { command.pre_exec(in_the_child) }
}

#[cfg(any(test, feature = "test-support"))]
pub fn pair() -> (Connection, UnixStream) {
    pair_from(0, None)
}

#[cfg(any(test, feature = "test-support"))]
pub fn pair_with(version: &DaemonVersion) -> (Connection, UnixStream) {
    let ((mut conn, said), daemon) = pair_from(first_id(), again::place_of(version));
    conn.told = updates::Told::by(version);
    ((conn, said), daemon)
}

#[cfg(any(test, feature = "test-support"))]
fn pair_from(next_id: u64, place: Option<Place>) -> (Connection, UnixStream) {
    let (mine, daemon) = UnixStream::pair().unwrap();
    let link = Link {
        socket: None,
        key: Err(String::new()),
        reader: BufReader::new(mine.try_clone().unwrap()),
        writer: mine,
        next_id,
        put_aside: None,
        started_at: 0,
        place,
        line: None,
        told: Default::default(),
    };
    (link.run().unwrap(), daemon)
}

#[cfg(test)]
mod tests;
