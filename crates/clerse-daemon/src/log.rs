use std::backtrace::{Backtrace, BacktraceStatus};
use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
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

pub fn panics_without_words() {
    std::panic::set_hook(Box::new(|panic| {
        let place = panic.location().map(ToString::to_string);
        let place = place.as_deref().unwrap_or("an unknown place");
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("without a name");
        eprintln!("clerse-daemon: panicked at {place} in thread {thread}");
        let trace = Backtrace::capture();
        if trace.status() == BacktraceStatus::Captured {
            eprintln!("{trace}");
        }
    }));
}

#[cfg(test)]
thread_local! {
    static SAID: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn take_said() -> Vec<String> {
    SAID.take()
}

pub(crate) fn begin_anew(log: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(log) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Ok(about) if !about.is_file() => {
            let log = log.display();
            eprintln!(
                "clerse-daemon: warn: {log} is no plain file: left as it is, with what older versions \
                 quoted from chats"
            );
            return Ok(());
        }
        about => about?,
    };
    let mut open = OpenOptions::new();
    open.write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    open.open(log)?.set_len(0)?;
    eprintln!("clerse-daemon: the log begins anew: older versions quoted chats in it");
    Ok(())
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
    fn only_a_plain_file_is_emptied() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("daemon.log");
        begin_anew(&log).unwrap();
        assert!(!log.exists());
        assert_eq!(take_said(), [""; 0]);

        std::fs::create_dir(&log).unwrap();
        begin_anew(&log).unwrap();
        std::fs::remove_dir(&log).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, "of another program\n").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &log).unwrap();
        begin_anew(&log).unwrap();
        let text = std::fs::read_to_string(&elsewhere).unwrap();
        assert_eq!(text, "of another program\n");
        let said = take_said();
        assert_eq!(said.len(), 2);
        assert!(said.iter().all(|s| s.contains("left as it is")), "{said:?}");

        std::fs::remove_file(&log).unwrap();
        std::fs::write(&log, "old\n").unwrap();
        begin_anew(&log).unwrap();
        assert_eq!(std::fs::read(&log).unwrap(), b"");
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
