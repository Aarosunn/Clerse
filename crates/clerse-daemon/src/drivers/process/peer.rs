use super::{Row, row};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NotSure;

pub(crate) fn descends_from_us(connection: &impl AsRawFd, pid: i32) -> Result<bool, NotSure> {
    let held = hold(connection).map_err(|_| NotSure)?;
    let below = descends_from(pid, std::process::id() as i32, row)?;
    match held {
        Some(peer) if !still_has(&peer, pid) => Err(NotSure),
        _ => Ok(below),
    }
}

fn descends_from(pid: i32, above: i32, look: impl Fn(i32) -> Option<Row>) -> Result<bool, NotSure> {
    let (mut at, mut child_started) = (pid, u64::MAX);
    while at > 1 && at != above {
        let row = look(at).ok_or(NotSure)?;
        let started = row.proc.started.ok_or(NotSure)?;
        let number_was_reused = started > child_started;
        if number_was_reused {
            return Err(NotSure);
        }
        (at, child_started) = (row.parent, started);
    }
    Ok(at == above)
}

fn hold(connection: &impl AsRawFd) -> io::Result<Option<OwnedFd>> {
    let mut fd: libc::c_int = -1;
    let mut size = size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: both pointers are to live values of that size; the kernel opens the descriptor for us.
    let peer = unsafe {
        let (to, size) = ((&raw mut fd).cast(), &raw mut size);
        let (socket, what) = (libc::SOL_SOCKET, libc::SO_PEERPIDFD);
        let got = libc::getsockopt(connection.as_raw_fd(), socket, what, to, size);
        (got == 0).then(|| OwnedFd::from_raw_fd(fd))
    };
    let before_linux_6_5 = |e: &io::Error| e.raw_os_error() == Some(libc::ENOPROTOOPT);
    match peer {
        Some(peer) => Ok(Some(peer)),
        None => Err(io::Error::last_os_error()).or_else(|e| match before_linux_6_5(&e) {
            true => Ok(None),
            false => Err(e),
        }),
    }
}

fn still_has(process: &OwnedFd, pid: i32) -> bool {
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", process.as_raw_fd()));
    let now = |info: String| {
        info.lines()
            .find_map(|l| l.strip_prefix("Pid:")?.trim().parse().ok())
    };
    info.ok().and_then(now) == Some(pid)
}

#[cfg(test)]
mod tests {
    use super::super::Proc;
    use super::*;

    #[test]
    fn a_parent_that_is_gone_or_younger_than_its_child_leaves_it_open() {
        let table = |rows: &[(i32, i32, u64)], pid| {
            let row = |at| {
                let (pid, parent, started) = *rows.iter().find(|r| r.0 == at)?;
                let started = Some(started);
                let (proc, ended) = (Proc { pid, started }, false);
                Some(Row {
                    proc,
                    parent,
                    ended,
                })
            };
            descends_from(pid, 10, row)
        };
        let chain = [(10, 1, 100), (20, 10, 200), (30, 20, 200), (40, 1, 300)];
        assert_eq!(table(&chain, 30), Ok(true));
        assert_eq!(table(&chain, 40), Ok(false));
        assert_eq!(table(&chain, 50), Err(NotSure), "the peer itself is gone");
        let gone = [(30, 20, 200)];
        assert_eq!(
            table(&gone, 30),
            Err(NotSure),
            "its parent ended after the first look"
        );
        let reused = [(20, 1, 900), (30, 20, 200)];
        assert_eq!(
            table(&reused, 30),
            Err(NotSure),
            "20 is another process by now"
        );
    }

    #[test]
    fn a_peer_that_ended_before_it_was_looked_at_is_not_known() {
        use std::os::unix::net::{UnixListener, UnixStream};
        const CONNECT: &str = "CLERSE_TEST_CONNECT";
        if let Some(path) = std::env::var_os(CONNECT) {
            UnixStream::connect(path).unwrap();
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        let listener = UnixListener::bind(&path).unwrap();
        let name =
            "drivers::process::peer::tests::a_peer_that_ended_before_it_was_looked_at_is_not_known";
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(CONNECT, &path)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(child.wait().unwrap().success());
        let connection = listener.accept().unwrap().0;
        let gone = descends_from_us(&connection, child.id() as i32);
        assert_eq!(gone, Err(NotSure));
        if hold(&connection).is_ok_and(|held| held.is_none()) {
            return;
        }
        let us = std::process::id() as i32;
        assert_eq!(
            descends_from_us(&connection, us),
            Err(NotSure),
            "its number is ours now"
        );
    }
}
