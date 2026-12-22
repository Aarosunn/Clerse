//! Transparent Unix-socket proxy that records client/daemon NDJSON traffic to a tape file.

use crate::{Dir, Entry};
use serde_json::Value;
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Write},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};

/// The tape file plus the clock (starts at the first logged message).
struct Log {
    file: File,
    start: Option<Instant>,
}

impl Log {
    fn push(&mut self, dir: Dir, msg: Value) {
        let start = *self.start.get_or_insert_with(Instant::now);
        let t = start.elapsed().as_millis() as u64;
        let line = clerse_protocol::encode(&Entry { t, dir, msg });
        // A failed log write must not break the proxied session.
        let _ = self
            .file
            .write_all(line.as_bytes())
            .and_then(|_| self.file.flush());
    }
}

/// Proxy `listen` to `daemon`, one client at a time, logging every line to `out`. Runs until killed.
pub fn record(daemon: &Path, listen: &Path, out: &Path) -> io::Result<()> {
    let _ = std::fs::remove_file(listen);
    let listener = UnixListener::bind(listen)?;
    let log = Arc::new(Mutex::new(Log {
        file: File::create(out)?,
        start: None,
    }));
    for client in listener.incoming() {
        let server = UnixStream::connect(daemon)?;
        proxy(client?, server, &log)?;
    }
    Ok(())
}

fn proxy(client: UnixStream, server: UnixStream, log: &Arc<Mutex<Log>>) -> io::Result<()> {
    let (client_w, server_w) = (client.try_clone()?, server.try_clone()?);
    let d2c = {
        let log = Arc::clone(log);
        std::thread::spawn(move || pump(server, client_w, Dir::DaemonToClient, &log))
    };
    pump(client, server_w, Dir::ClientToDaemon, log);
    // The c2d pump half-closed the daemon socket on exit; the daemon then closes, ending d2c.
    let _ = d2c.join();
    Ok(())
}

/// Takes out what the files of a folder hold (`found` of a `FolderSettings`): the values of variables
/// stand there, keys among them, and a tape is a file that gets committed.
fn leave_out_values(msg: &mut Value) {
    let found = msg
        .pointer_mut("/result/found")
        .and_then(Value::as_array_mut);
    for text in found
        .into_iter()
        .flatten()
        .filter_map(|item| item.get_mut("text"))
    {
        *text = "(not recorded)".into();
    }
}

/// Copy lines `from` -> `to` unchanged, logging each one that parses as JSON ([`leave_out_values`]).
fn pump(from: UnixStream, mut to: UnixStream, dir: Dir, log: &Mutex<Log>) {
    let mut lines = BufReader::new(from);
    let mut line = String::new();
    loop {
        line.clear();
        if !matches!(lines.read_line(&mut line), Ok(n) if n > 0) {
            break;
        }
        if to
            .write_all(line.as_bytes())
            .and_then(|_| to.flush())
            .is_err()
        {
            break;
        }
        if let Ok(mut msg) = serde_json::from_str(&line) {
            leave_out_values(&mut msg);
            log.lock().unwrap().push(dir, msg);
        }
    }
    let _ = to.shutdown(Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The client gets the line as it is; the tape does not.
    #[test]
    fn a_folders_values_are_not_on_the_tape() {
        let path = std::env::temp_dir().join(format!("clerse-tape-{}.ndjson", std::process::id()));
        let log = Mutex::new(Log {
            file: File::create(&path).unwrap(),
            start: None,
        });
        let item = |kind| json!({"kind": kind, "file": "a", "name": "KEY", "text": "s3cret"});
        let found = [item("env"), item("server"), item("whole")];
        let card = json!({"id": 1, "result": {"files": ["a"], "found": found}});
        let other = json!({"id": 2, "result": {"text": "kept"}});
        let sent = format!("{card}\n{other}\n");

        let (mut daemon, from) = UnixStream::pair().unwrap();
        let (to, client) = UnixStream::pair().unwrap();
        daemon.write_all(sent.as_bytes()).unwrap();
        drop(daemon);
        pump(from, to, Dir::DaemonToClient, &log);
        assert_eq!(io::read_to_string(client).unwrap(), sent);
        let tape = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!tape.contains("s3cret"), "{tape}");
        assert!(tape.contains("KEY") && tape.contains("kept"), "{tape}");
    }
}
