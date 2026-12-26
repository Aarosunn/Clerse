//! Transparent proxy that records what a client and the daemon say.

use crate::{Dir, Entry};
use clerse_protocol::key_path;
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

struct Log {
    file: File,
    start: Option<Instant>,
}

impl Log {
    fn push(&mut self, dir: Dir, msg: Value) -> io::Result<()> {
        let start = *self.start.get_or_insert_with(Instant::now);
        let t = start.elapsed().as_millis() as u64;
        let line = clerse_protocol::encode(&Entry { t, dir, msg });
        self.file.write_all(line.as_bytes())?;
        self.file.flush()
    }
}

pub fn record(daemon: &Path, listen: &Path, out: &Path) -> io::Result<()> {
    let _ = std::fs::remove_file(listen);
    let (theirs, ours) = (key_path(daemon), key_path(listen));
    let _ = std::fs::remove_file(&ours);
    std::os::unix::fs::symlink(std::path::absolute(theirs)?, ours)?;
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
    let c2d = pump(client, server_w, Dir::ClientToDaemon, log);
    let d2c = d2c
        .join()
        .map_err(|_| io::Error::other("the pump from the daemon panicked"))?;
    c2d.and(d2c)
}

fn leave_out_values(msg: &mut Value) {
    if msg["method"] == "daemon.version" {
        msg["params"] = Value::Object(Default::default());
    }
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

fn pump(from: UnixStream, mut to: UnixStream, dir: Dir, log: &Mutex<Log>) -> io::Result<()> {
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
            if let Err(e) = log.lock().unwrap().push(dir, msg) {
                let _ = to.shutdown(Shutdown::Write);
                return Err(io::Error::new(
                    e.kind(),
                    format!("the tape could not be written: {e}"),
                ));
            }
        }
    }
    let _ = to.shutdown(Shutdown::Write);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        let opens = json!({"id": 3, "method": "daemon.version", "params": {"key": "s3cret"}});
        let sent = format!("{card}\n{other}\n{opens}\n");

        let (mut daemon, from) = UnixStream::pair().unwrap();
        let (to, client) = UnixStream::pair().unwrap();
        daemon.write_all(sent.as_bytes()).unwrap();
        drop(daemon);
        pump(from, to, Dir::DaemonToClient, &log).unwrap();
        assert_eq!(io::read_to_string(client).unwrap(), sent);
        let tape = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!tape.contains("s3cret"), "{tape}");
        assert!(tape.contains("KEY") && tape.contains("kept"), "{tape}");
    }

    #[test]
    fn a_tape_that_cannot_be_written_ends_the_recording_with_why() {
        let path =
            std::env::temp_dir().join(format!("clerse-tape-ro-{}.ndjson", std::process::id()));
        File::create(&path).unwrap();
        let log = Mutex::new(Log {
            file: File::open(&path).unwrap(),
            start: None,
        });
        let (mut daemon, from) = UnixStream::pair().unwrap();
        let (to, _client) = UnixStream::pair().unwrap();
        daemon
            .write_all(b"{\"id\": 1, \"result\": null}\n")
            .unwrap();
        drop(daemon);
        let err = pump(from, to, Dir::DaemonToClient, &log).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(
            err.to_string().contains("the tape could not be written"),
            "{err}"
        );
    }
}
