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
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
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

/// Connect, starting the daemon if nobody is listening. Blocks up to ~3 s.
pub fn connect_or_spawn(socket: &Path) -> Result<(Conn, UnboundedReceiver<Incoming>), String> {
    if let Ok(c) = connect(socket) {
        return Ok(c);
    }
    spawn_daemon()?;
    let start = Instant::now();
    // A new daemon answers within tens of milliseconds: ask soon, then ever less often.
    let mut wait = Duration::from_millis(2);
    loop {
        match connect(socket) {
            Ok(c) => return Ok(c),
            Err(e) if start.elapsed() > Duration::from_secs(3) => {
                return Err(format!(
                    "can't reach clerse-daemon at {}: {e}",
                    socket.display()
                ));
            }
            Err(_) => {
                std::thread::sleep(wait);
                wait = (wait * 2).min(Duration::from_millis(100));
            }
        }
    }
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

/// Start `clerse-daemon` from next to our own binary (dev builds and installs
/// put them side by side), else from PATH. Detached into its own process group
/// so it outlives this window and a Ctrl-C in our terminal.
fn spawn_daemon() -> Result<(), String> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("clerse-daemon")))
        .filter(|p| p.exists());
    let program = beside.unwrap_or_else(|| "clerse-daemon".into());
    super::gpu::own_environment(&mut Command::new(&program))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|mut child| {
            // Reap it when it exits so it doesn't linger as a zombie while we run.
            std::thread::spawn(move || child.wait());
        })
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
