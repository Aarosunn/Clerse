//! The socket to the daemon: NDJSON over a Unix stream (see `clerse_protocol`).
//!
//! A reader thread turns each line into a `ServerMsg` and pushes it into a
//! channel the window drains on its foreground task. Writes go straight to a
//! clone of the stream from the UI thread; they are small and the daemon reads
//! continuously, so they don't block in practice.
//! ponytail: blocking writes on the UI thread; move them to a writer thread if a
//! stalled daemon ever freezes the window.

use crate::state::no_daemon::{Age, NoDaemon, age_of};
use clerse_protocol::{Call, ErrorCode, Outcome, Request, RpcError, ServerMsg, encode};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use std::collections::HashMap;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub enum Incoming {
    /// Boxed: a `Node` inside an event made `ServerMsg` much larger than `Closed`.
    Msg(Box<ServerMsg>),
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
}

impl Conn {
    /// Write `call`; returns its request id (the response carries it back).
    pub fn send(&mut self, call: Call) -> std::io::Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        let line = encode(&Request {
            id,
            call: call.clone(),
        });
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

/// How long a daemon we started may take to answer.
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
    /// Start one if nobody listens: at the app's start, and once an old one is out of the way.
    /// Not when a daemon just went away: that may be the user's doing.
    may_start: bool,
    /// An old daemon was stopped for ours. Done once per app: if the one we start is old too, the
    /// two would take turns forever.
    replaced: bool,
}

impl Default for Finder {
    fn default() -> Finder {
        Finder {
            may_start: true,
            replaced: false,
        }
    }
}

impl Finder {
    /// Connect to a daemon of this version, starting it if need be. An older one is stopped first,
    /// if it is idle or the user said to (`restart`); a newer one never. Blocks up to seconds. A
    /// daemon that refuses to start (data of a newer Clerse, say) gives its own reason.
    pub fn find(&mut self, socket: &Path, restart: bool) -> Result<Connection, NoDaemon> {
        self.find_with(socket, restart, start_daemon)
    }

    fn find_with(
        &mut self,
        socket: &Path,
        restart: bool,
        start: impl Fn(&Path) -> Result<Link, String>,
    ) -> Result<Connection, NoDaemon> {
        use NoDaemon::Down;
        loop {
            let mut link = match Link::open(socket) {
                Ok(link) => link,
                Err(_) if std::mem::take(&mut self.may_start) => start(socket).map_err(Down)?,
                Err(e) => return Err(Down(cant_reach(socket, &e))),
            };
            match link.age().map_err(Down)? {
                Age::Same => {
                    self.may_start = false;
                    return link.run().map_err(|e| Down(cant_reach(socket, &e)));
                }
                Age::Newer => {
                    self.may_start = false;
                    return Err(NoDaemon::Newer);
                }
                Age::BeforeVersions => {
                    self.may_start = true;
                    return Err(NoDaemon::BeforeVersions);
                }
                Age::Older { .. } if self.replaced => {
                    return Err(Down(
                        "the installed clerse-daemon is older than this app: install Clerse again"
                            .into(),
                    ));
                }
                // The daemon says whether it is idle: with a command in the background it is not.
                Age::Older { turns, shells } => {
                    self.may_start = true;
                    if !link.stop(restart).map_err(Down)? {
                        return Err(NoDaemon::Old {
                            turns,
                            shells,
                            restarting: false,
                        });
                    }
                    wait_gone(socket).map_err(Down)?;
                    self.replaced = true;
                }
            }
        }
    }
}

fn cant_reach(socket: &Path, e: &std::io::Error) -> String {
    format!("can't reach clerse-daemon at {}: {e}", socket.display())
}

/// Wait until nobody listens on `socket`.
fn wait_gone(socket: &Path) -> Result<(), String> {
    let until = Instant::now() + STOP_WAIT;
    while UnixStream::connect(socket).is_ok() {
        if Instant::now() > until {
            return Err("the old clerse-daemon does not stop".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Start this version's daemon and connect to it.
fn start_daemon(socket: &Path) -> Result<Link, String> {
    let log = clerse_protocol::data_dir().join("daemon.log");
    let mut daemon = spawn_daemon(&log)?;
    let answer = first_answer(&mut daemon, socket, &log);
    // Reap it when it exits so it doesn't linger as a zombie while we run.
    std::thread::spawn(move || daemon.wait());
    answer
}

/// Connect to the daemon just started, or say why it does not answer.
fn first_answer(daemon: &mut Child, socket: &Path, log: &Path) -> Result<Link, String> {
    let mut until = Instant::now() + START_WAIT;
    let mut ended = None;
    // A new daemon answers within tens of milliseconds: ask soon, then ever less often.
    let mut wait = Duration::from_millis(2);
    loop {
        let error = match Link::open(socket) {
            Ok(link) => return Ok(link),
            Err(e) => e,
        };
        if ended.is_none()
            && let Ok(Some(status)) = daemon.try_wait()
        {
            ended = Some(status);
            until = until.min(Instant::now() + OTHER_WAIT);
        }
        if Instant::now() > until {
            return Err(match ended {
                Some(status) => why_it_ended(log, status),
                None => cant_reach(socket, &error),
            });
        }
        std::thread::sleep(wait);
        wait = (wait * 2).min(Duration::from_millis(100));
    }
}

/// The last line a daemon that exited at start wrote, if it is the daemon's own message (not, say,
/// the end of a panic); else where to look.
fn why_it_ended(log: &Path, status: ExitStatus) -> String {
    let text = std::fs::read(log).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .filter(|l| l.starts_with("clerse-daemon: "))
        .map_or_else(
            || {
                format!(
                    "clerse-daemon stopped at start ({status}), see {}",
                    log.display()
                )
            },
            str::to_owned,
        )
}

/// A connection the app has not gone on with yet: questions are asked and answered in turn.
struct Link {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

impl Link {
    fn open(socket: &Path) -> std::io::Result<Link> {
        let writer = UnixStream::connect(socket)?;
        writer.set_read_timeout(Some(ANSWER_WAIT))?;
        Ok(Link {
            reader: BufReader::new(writer.try_clone()?),
            writer,
            next_id: 0,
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
            Ok(v) => Ok(serde_json::from_value(v)
                .map_err(|e| format!("clerse-daemon gives no readable version: {e}"))?),
            Err(e) => Err(e),
        };
        age_of(answer)
    }

    /// Tell the daemon to stop; false: it is busy and `force` is not set.
    fn stop(&mut self, force: bool) -> Result<bool, String> {
        match self.ask(Call::DaemonStop { force })? {
            Ok(_) => Ok(true),
            Err(e) if e.code == ErrorCode::Busy => Ok(false),
            Err(e) => Err(format!(
                "the old clerse-daemon does not stop: {}",
                e.message
            )),
        }
    }

    /// Go on with this daemon: from here a thread reads what it sends.
    fn run(self) -> std::io::Result<Connection> {
        self.writer.set_read_timeout(None)?;
        let (tx, rx) = unbounded();
        std::thread::spawn(move || {
            let deliver = |msg| tx.unbounded_send(Incoming::msg(msg)).is_ok();
            let reason = read_loop(self.reader, deliver);
            let _ = tx.unbounded_send(Incoming::Closed(reason));
        });
        let conn = Conn {
            writer: self.writer,
            next_id: self.next_id,
            pending: HashMap::new(),
        };
        Ok((conn, rx))
    }
}

/// Reads lines until EOF; returns why it stopped. `deliver` returning false
/// (the window is gone) also stops it.
fn read_loop(reader: BufReader<UnixStream>, mut deliver: impl FnMut(ServerMsg) -> bool) -> String {
    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => return e.to_string(),
        };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<ServerMsg>(&line) {
            Ok(msg) => {
                if !deliver(msg) {
                    return "window closed".into();
                }
            }
            // A message from a newer daemon we can't parse: skip it, keep the connection.
            Err(e) => eprintln!("clerse: unparsable daemon line ({e}): {line}"),
        }
    }
    "socket closed".into()
}

/// The daemon's log, private and empty. A file, not a pipe: the daemon outlives this app, and
/// writing to a pipe nobody reads would block or end it. Appending, so a daemon still writing to
/// it carries on at the new end.
fn open_log(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    log.set_len(0)?;
    Ok(log)
}

/// Start `clerse-daemon` from next to our own binary (dev builds and installs
/// put them side by side), else from PATH, its messages going to `log`. Detached into its own
/// process group so it outlives this window and a Ctrl-C in our terminal.
fn spawn_daemon(log: &Path) -> Result<Child, String> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("clerse-daemon")))
        .filter(|p| p.exists());
    let program = beside.unwrap_or_else(|| "clerse-daemon".into());
    let messages = open_log(log).map_err(|e| format!("can't write {}: {e}", log.display()))?;
    super::gpu::own_environment(&mut Command::new(&program))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(messages)
        .process_group(0)
        .spawn()
        .map_err(|e| match e.kind() {
            // `cargo run -p clerse-ui` builds only this binary, not the daemon beside it.
            std::io::ErrorKind::NotFound => {
                "clerse-daemon not found next to clerse or on PATH — run `cargo build` \
                 (builds every binary), then restart"
                    .to_string()
            }
            _ => format!("can't start {}: {e}", program.display()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{DaemonVersion, Event, PROTOCOL, Response};
    use std::io::{BufRead, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    /// `script` run as the daemon, its messages in `<dir>/daemon.log`, asked on a socket nobody
    /// serves.
    fn start_error(dir: &Path, script: &str) -> String {
        let log = dir.join("daemon.log");
        let mut daemon = Command::new("sh")
            .args(["-c", script])
            .stderr(open_log(&log).unwrap())
            .spawn()
            .unwrap();
        first_answer(&mut daemon, &dir.join("s.sock"), &log)
            .err()
            .expect("nobody listens")
    }

    /// A daemon of protocol `protocol` (None: v0.1.0's, which knows neither call) with `turns`
    /// running, served until it is told to stop. Every call it gets goes to `calls`.
    fn fake_daemon(socket: &Path, protocol: Option<u32>, turns: u32, calls: mpsc::Sender<Call>) {
        let listener = UnixListener::bind(socket).unwrap();
        let path = socket.to_owned();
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
                                turns,
                                shells: turns, // as many of both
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
            Link::open(socket).map_err(|e| e.to_string())
        };
        let found = Finder::default()
            .find_with(&socket, restart, start)
            .map(|_| ());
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
            turns: 2,
            shells: 2,
            restarting: false,
        };
        let same = Some(PROTOCOL);
        assert_eq!(found(same, 2, true, PROTOCOL), (Ok(()), vec![VERSION]));
        let newer = found(Some(PROTOCOL + 1), 0, true, PROTOCOL);
        assert_eq!(newer, (Err(NoDaemon::Newer), vec![VERSION]));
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
        let refused = "echo 'clerse-daemon: an older line' >&2; \
                       echo 'clerse-daemon: this data was upgraded' >&2; exit 1";
        assert_eq!(
            start_error(&dir, refused),
            "clerse-daemon: this data was upgraded"
        );
        // Not its own message: where to look. The line of the start before is gone.
        let said = start_error(&dir, "echo 'note: run with RUST_BACKTRACE=1' >&2; exit 101");
        assert!(said.contains("exit status: 101"), "{said}");
        assert!(said.contains("daemon.log"), "{said}");
        assert!(start_error(&dir, "exit 1").contains("daemon.log"));

        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join("daemon.log")), 0o600);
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
}
