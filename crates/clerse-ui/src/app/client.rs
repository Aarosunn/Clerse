//! The socket to the daemon: NDJSON over a Unix stream (see `clerse_protocol`).
//!
//! A reader thread turns each line into a `ServerMsg` and pushes it into a
//! channel the window drains on its foreground task. Writes go straight to a
//! clone of the stream from the UI thread; they are small and the daemon reads
//! continuously, so they don't block in practice.
//! ponytail: blocking writes on the UI thread; move them to a writer thread if a
//! stalled daemon ever freezes the window.

use clerse_protocol::{Call, Request, ServerMsg, encode};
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

/// How long a daemon we started may take to answer.
const START_WAIT: Duration = Duration::from_secs(3);
/// How long after ours exited another app's daemon may take to answer: two apps opened together
/// both start one, and the second to claim the socket exits.
const OTHER_WAIT: Duration = Duration::from_millis(300);

/// Connect, starting the daemon if nobody is listening. Blocks up to ~3 s. A daemon that
/// refuses to start (data of a newer Clerse, say) gives its own reason.
pub fn connect_or_spawn(socket: &Path) -> Result<(Conn, UnboundedReceiver<Incoming>), String> {
    if let Ok(c) = connect(socket) {
        return Ok(c);
    }
    let log = clerse_protocol::data_dir().join("daemon.log");
    let mut daemon = spawn_daemon(&log)?;
    let answer = first_answer(&mut daemon, socket, &log);
    // Reap it when it exits so it doesn't linger as a zombie while we run.
    std::thread::spawn(move || daemon.wait());
    answer
}

/// Connect to the daemon just started, or say why it does not answer.
fn first_answer(
    daemon: &mut Child,
    socket: &Path,
    log: &Path,
) -> Result<(Conn, UnboundedReceiver<Incoming>), String> {
    let mut until = Instant::now() + START_WAIT;
    let mut ended = None;
    // A new daemon answers within tens of milliseconds: ask soon, then ever less often.
    let mut wait = Duration::from_millis(2);
    loop {
        let error = match connect(socket) {
            Ok(c) => return Ok(c),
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
                None => format!("can't reach clerse-daemon at {}: {error}", socket.display()),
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

pub fn connect(socket: &Path) -> std::io::Result<(Conn, UnboundedReceiver<Incoming>)> {
    let stream = UnixStream::connect(socket)?;
    let writer = stream.try_clone()?;
    let (tx, rx) = unbounded();
    std::thread::spawn(move || {
        let reason = read_loop(stream, |msg| tx.unbounded_send(Incoming::msg(msg)).is_ok());
        let _ = tx.unbounded_send(Incoming::Closed(reason));
    });
    let conn = Conn {
        writer,
        next_id: 0,
        pending: HashMap::new(),
    };
    Ok((conn, rx))
}

/// Reads lines until EOF; returns why it stopped. `deliver` returning false
/// (the window is gone) also stops it.
fn read_loop(stream: UnixStream, mut deliver: impl FnMut(ServerMsg) -> bool) -> String {
    for line in BufReader::new(stream).lines() {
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
    use clerse_protocol::{Event, Outcome, Response};
    use std::io::{BufRead, Write};
    use std::os::unix::net::UnixListener;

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

        let (mut conn, mut rx) = connect(&path).unwrap();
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
