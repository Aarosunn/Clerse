use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::Path;

const MAX: u64 = 1 << 20;
const KEPT: u64 = MAX / 2;

const NOTE_ENV: &str = "CLERSE_START_NOTE";

pub fn line(message: Arguments) {
    #[cfg(test)]
    SAID.with_borrow_mut(|said| said.push(message.to_string()));
    let mut err = io::stderr().lock();
    let _ = err.write_fmt(format_args!("{message}\n"));
    if let Ok(log) = err.as_fd().try_clone_to_owned() {
        let _ = keep_newest(&File::from(log), MAX, KEPT);
    }
}

#[cfg(test)]
thread_local! {
    static SAID: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn take_said() -> Vec<String> {
    SAID.take()
}

pub(crate) fn begin_anew() {
    let log = (io::stderr().as_fd().try_clone_to_owned()).and_then(|log| empty(&File::from(log)));
    match log {
        Ok(true) => {
            eprintln!("clerse-daemon: the log begins anew: older versions quoted chats in it");
        }
        Ok(false) => {}
        Err(e) => eprintln!("clerse-daemon: the log, which quotes chats, was not emptied: {e}"),
    }
}

fn empty(log: &File) -> io::Result<bool> {
    let is_file = log.metadata()?.is_file();
    if is_file {
        log.set_len(0)?;
    }
    Ok(is_file)
}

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

pub fn tell_starter(text: &str) {
    if let Some(note) = std::env::var_os(NOTE_ENV) {
        write_note(note.as_ref(), text);
    }
}

fn write_note(note: &Path, text: &str) {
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
        let before = std::fs::read(&path).unwrap();
        assert!(keep_newest(&open(false), 10, 5).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn only_a_file_is_emptied() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.log");
        std::fs::write(&path, "old\n").unwrap();
        assert!(empty(&File::open(&path).unwrap()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old\n");
        let log = OpenOptions::new().append(true).open(&path).unwrap();
        assert!(empty(&log).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"");
        let (_reads, pipe) = io::pipe().unwrap();
        assert!(!empty(&std::os::fd::OwnedFd::from(pipe).into()).unwrap());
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
