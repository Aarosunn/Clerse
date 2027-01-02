use clerse_protocol::{InstallLine, Installing};
use std::io::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

const SIGN_OF_LIFE: Duration = Duration::from_secs(10);

pub(super) struct Teller {
    lines: Sender<InstallLine>,
    writes: JoinHandle<()>,
}

impl Teller {
    pub(super) fn start(out: impl Write + Send + 'static) -> Teller {
        let (lines, said) = channel();
        let writes = std::thread::spawn(move || write(out, &said, SIGN_OF_LIFE));
        let tell = Teller { lines, writes };
        tell.doing("Looking at Clerse there");
        tell
    }

    pub(super) fn doing(&self, what: &str) {
        let line = InstallLine {
            why: Some(what.to_owned()),
            ..InstallLine::new(Installing::Doing)
        };
        let _ = self.lines.send(line);
    }

    pub(super) fn end(self, line: InstallLine) {
        let _ = self.lines.send(line);
        drop(self.lines);
        let _ = self.writes.join();
    }
}

fn write(mut out: impl Write, said: &Receiver<InstallLine>, sign_of_life: Duration) {
    let mut last = None;
    loop {
        match said.recv_timeout(sign_of_life) {
            Ok(line) => last = serde_json::to_string(&line).ok(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some(line) = &last {
            let _ = writeln!(out, "{line}").and_then(|()| out.flush());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_long_step_gives_signs_of_life() {
        let (out, here) = UnixStream::pair().unwrap();
        here.set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let (lines, said) = channel();
        let writes = std::thread::spawn(move || write(out, &said, Duration::from_millis(1)));
        lines.send(InstallLine::new(Installing::Doing)).unwrap();
        let mut shown = BufReader::new(here).lines();
        let doing = r#"{"clerse_install":1,"is":"doing"}"#;
        for _ in 0..3 {
            assert_eq!(shown.next().unwrap().unwrap(), doing);
        }
        drop(lines);
        writes.join().unwrap();
    }
}
