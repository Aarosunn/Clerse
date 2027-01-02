use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};
use std::fs::File;
use std::io::{self, PipeReader, PipeWriter, Read, Write};

const READY: &str = "ready";

pub(super) enum Side {
    Starter(News),
    Keeper(Starter),
}

pub(super) struct News(PipeReader);

pub(super) struct Starter(PipeWriter);

pub(super) fn drop_what_was_inherited() -> io::Result<()> {
    let (first, last) = (libc::STDERR_FILENO + 1, libc::c_uint::MAX);
    // SAFETY: `main` has opened nothing yet, so nobody here owns one of these; no handler is set.
    unsafe {
        if libc::syscall(libc::SYS_close_range, first, last, 0) != 0
            || libc::signal(libc::SIGCHLD, libc::SIG_DFL) == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub(super) fn fork() -> io::Result<Side> {
    let (news, starter) = io::pipe()?;
    // SAFETY: no thread was started yet, so the copy lacks none and no lock stays taken in it.
    match unsafe { libc::fork() } {
        -1 => Err(io::Error::last_os_error()),
        0 => Ok(Side::Keeper(Starter(starter))),
        _ => Ok(Side::Starter(News(news))),
    }
}

pub(super) fn parent() -> io::Result<()> {
    rustix::process::setsid()?;
    std::env::set_current_dir("/")?;
    let nothing = File::options().read(true).write(true).open("/dev/null")?;
    dup2_stdin(&nothing)?;
    dup2_stdout(&nothing)?;
    dup2_stderr(&nothing)?;
    Ok(())
}

impl News {
    pub(super) fn wait(mut self) -> io::Result<()> {
        let mut said = String::new();
        self.0.read_to_string(&mut said)?;
        match said.as_str() {
            READY => Ok(()),
            "" => Err(io::Error::other("It ended before it was ready.")),
            why => Err(io::Error::other(why)),
        }
    }
}

impl Starter {
    pub(super) fn hears_it_is_ready(self) {
        self.hears(READY);
    }

    pub(super) fn hears_why_not(self, e: &io::Error) {
        self.hears(&format!("It cannot run on its own: {e}"));
    }

    fn hears(mut self, what: &str) {
        let _the_starter_was_ended = self.0.write_all(what.as_bytes());
    }
}
