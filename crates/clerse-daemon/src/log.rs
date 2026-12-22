//! Where the daemon's messages go: stderr, which the app that starts it points at
//! `<data dir>/daemon.log`, and for its start also that app's own file ([`tell_starter`]).

use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::Path;

/// The log may grow to this; then its older part goes, down to [`KEPT`].
const MAX: u64 = 1 << 20;
const KEPT: u64 = MAX / 2;

/// The path of the file for [`tell_starter`]. The app makes the file.
const NOTE_ENV: &str = "CLERSE_START_NOTE";

/// `eprintln!` of this crate: one message. One that cannot be written is dropped.
pub fn line(message: Arguments) {
    let mut err = io::stderr().lock(); // held while the log is cut, so that no line falls between
    let _ = err.write_fmt(format_args!("{message}\n"));
    if let Ok(log) = err.as_fd().try_clone_to_owned() {
        let _ = keep_newest(&File::from(log), MAX, KEPT);
    }
}

/// Cut `log` down to its newest `kept` bytes (whole lines) once it is over `max`. Only a file open
/// for reading and appending, as the app opens it: a file the user sent stderr to is theirs.
fn keep_newest(mut log: &File, max: u64, kept: u64) -> io::Result<()> {
    let about = log.metadata()?;
    if !about.is_file() || about.len() <= max {
        return Ok(());
    }
    let mut newest = vec![0; kept as usize];
    log.read_exact_at(&mut newest, about.len() - kept)?;
    let cut = newest.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
    log.set_len(0)?;
    log.write_all(&newest[cut..])
}

/// Tell the app that started this daemon what it is doing before it listens, or why it gives up.
/// Each text replaces the last. Without such an app, nothing.
pub fn tell_starter(text: &str) {
    if let Some(note) = std::env::var_os(NOTE_ENV) {
        write_note(note.as_ref(), text);
    }
}

fn write_note(note: &Path, text: &str) {
    // Not created: the app removes it once a daemon answers, and what runs in this daemon's chats
    // inherits the variable.
    if let Ok(mut file) = OpenOptions::new().write(true).truncate(true).open(note) {
        let _ = file.write_all(text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_its_newest_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.log");
        let open = |read| {
            let mut o = OpenOptions::new();
            o.create(true).append(true).read(read).open(&path).unwrap()
        };
        let mut log = open(true);
        for n in 0..100 {
            writeln!(log, "line {n}").unwrap();
            keep_newest(&log, 100, 50).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.len() <= 100, "{text}");
            assert!(text.starts_with("line "), "{text}");
            assert!(text.ends_with(&format!("line {n}\n")), "{text}");
        }
        // One this daemon may not read is somebody else's.
        let before = std::fs::read(&path).unwrap();
        assert!(keep_newest(&open(false), 10, 5).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_note_replaces_the_last_and_makes_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("note");
        write_note(&note, "nobody asked");
        assert!(!note.exists());
        std::fs::write(&note, "").unwrap();
        write_note(&note, "copying for long");
        write_note(&note, "no room");
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "no room");
    }
}
