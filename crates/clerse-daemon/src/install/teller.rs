#[cfg(test)]
fn write(
    _out: impl std::io::Write,
    _said: &std::sync::mpsc::Receiver<clerse_protocol::InstallLine>,
    _sign_of_life: std::time::Duration,
) {
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{InstallLine, Installing};
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::channel;
    use std::time::Duration;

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
