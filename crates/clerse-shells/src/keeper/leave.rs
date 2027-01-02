use super::lock::{self, SOCKET};
use clerse_shells::clean_in_its_own_session;
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout, stdin, stdout};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

const ANSWERS: &str = "A keeper answers.";

pub(super) fn hand_over(
    lock: File,
    listener: UnixListener,
    args: impl Iterator<Item = OsString>,
) -> io::Result<()> {
    let mut second = Command::new(std::env::current_exe()?);
    second
        .arg0("clerse-shells")
        .args(args)
        .current_dir("/")
        .stdin(lock)
        .stdout(std::os::fd::OwnedFd::from(listener))
        .stderr(Stdio::piped());
    clean_in_its_own_session(&mut second);
    let mut news = String::new();
    if let Some(mut stderr) = second.spawn()?.stderr.take() {
        stderr.read_to_string(&mut news)?;
    }
    match news.trim() {
        ANSWERS => Ok(()),
        "" => Err(io::Error::other("The keeper ended before it could answer.")),
        why => Err(io::Error::other(why)),
    }
}

pub(super) fn take_over(folder: &Path) -> io::Result<(File, UnixListener)> {
    let lock = File::from(stdin().try_clone_to_owned()?);
    let listener = UnixListener::from(stdout().try_clone_to_owned()?);
    let socket = folder.join(SOCKET);
    let listens_there = listener
        .local_addr()
        .is_ok_and(|address| address.as_pathname() == Some(&socket));
    if !listens_there || !lock::is_taken_with(&lock, folder).is_ok_and(|is_taken| is_taken) {
        return Err(io::Error::other(
            "Only this program itself can start a keeper so.",
        ));
    }
    Ok((lock, listener))
}

pub(super) fn tell_that_one_answers() -> io::Result<()> {
    let nothing = File::options().read(true).write(true).open("/dev/null")?;
    dup2_stdin(&nothing)?;
    dup2_stdout(&nothing)?;
    let _the_first_process_was_ended = io::stderr().write_all(ANSWERS.as_bytes());
    dup2_stderr(&nothing)?;
    Ok(())
}
