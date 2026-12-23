//! Writes the calls of a connection from a thread of its own, in the order they were made, so that
//! the window does not wait for a daemon that reads late or not at all.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How much may wait, in bytes: four of the longest requests the daemon takes.
const MOST: usize = 128 * 1024 * 1024;
/// A daemon that reads nothing for so long is said not to answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// How often a daemon that has something to read is looked at, in that time.
const LOOKS: u32 = 5;
/// Written in one go: less than the socket holds, so that it shows when the daemon reads.
const PIECE: usize = 64 * 1024;

pub(super) struct Limits {
    pub most: usize,
    pub patience: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            most: MOST,
            patience: PATIENCE,
        }
    }
}

#[derive(Default)]
struct Queue {
    lines: VecDeque<(u64, String)>,
    /// The bytes that are not written: of `lines`, and of the one the thread has.
    waiting: usize,
    /// The last request that was written whole.
    written: u64,
    /// Nothing is written any more.
    ended: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self) {
        let mut queue = self.queue();
        queue.ended = true;
        queue.lines.clear();
        self.changed.notify_all();
    }

    /// The next line, waited for as long as `patience` says.
    fn next(&self, patience: Option<Duration>) -> Next {
        let idle = |q: &mut Queue| q.lines.is_empty() && !q.ended;
        let queue = self.queue();
        let mut queue = match patience {
            None => (self.changed.wait_while(queue, idle)).unwrap_or_else(PoisonError::into_inner),
            Some(t) => {
                let waited = self.changed.wait_timeout_while(queue, t, idle);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
        };
        match queue.lines.pop_front() {
            Some((id, line)) => Next::Line(id, line),
            None if queue.ended => Next::End,
            None => Next::Nothing,
        }
    }
}

enum Next {
    Line(u64, String),
    Nothing,
    End,
}

pub(super) struct Writer {
    shared: Arc<Shared>,
    stream: UnixStream,
    most: usize,
}

/// The thread of a [`Writer`], for the one that reads.
pub(super) struct Thread {
    shared: Arc<Shared>,
    stream: UnixStream,
    thread: JoinHandle<()>,
}

impl Writer {
    /// `stuck` hears when the daemon stops reading, and when it goes on.
    pub fn start(
        stream: UnixStream,
        limits: Limits,
        stuck: impl Fn(bool) + Send + 'static,
    ) -> io::Result<(Writer, Thread)> {
        stream.set_write_timeout(Some(limits.patience / LOOKS))?;
        let shared = Arc::new(Shared::default());
        let writer = Writer {
            shared: shared.clone(),
            stream: stream.try_clone()?,
            most: limits.most,
        };
        let mine = shared.clone();
        let mut to = Watched {
            stream: stream.try_clone()?,
            patience: limits.patience,
            unread: 0,
            since: Instant::now(),
            stands: false,
            stuck,
        };
        let thread = std::thread::spawn(move || {
            loop {
                let look = (to.unread > 0).then_some(limits.patience / LOOKS);
                match mine.next(look) {
                    Next::End => return,
                    Next::Nothing => to.look(0),
                    Next::Line(id, line) => {
                        if to.write(line.as_bytes()).is_err() {
                            return mine.end();
                        }
                        let mut queue = mine.queue();
                        queue.waiting -= line.len();
                        queue.written = id;
                        mine.changed.notify_all();
                    }
                }
            }
        });
        let thread = Thread {
            shared,
            stream,
            thread,
        };
        Ok((writer, thread))
    }

    /// `line`, which is request `id`, goes out after those before it. An error: the connection is
    /// gone, and the reader says so.
    ///
    /// When too much waits, the app hangs up. Only its own side: the daemon still does what it has
    /// got and then closes the other, so what it lists on the next connection is final.
    pub fn push(&self, id: u64, line: String) -> io::Result<()> {
        let mut queue = self.shared.queue();
        if queue.ended {
            return Err(ErrorKind::BrokenPipe.into());
        }
        if queue.waiting > 0 && queue.waiting + line.len() > self.most {
            drop(queue);
            self.shared.end();
            self.stream.shutdown(Shutdown::Write)?;
            return Err(ErrorKind::BrokenPipe.into());
        }
        queue.waiting += line.len();
        queue.lines.push_back((id, line));
        self.shared.changed.notify_all();
        Ok(())
    }

    /// The last request the daemon was sent whole. Final once [`Thread::join`] has returned.
    pub fn written(&self) -> u64 {
        self.shared.queue().written
    }

    /// Waits until everything is written, for `patience` at most. Nothing is written after that.
    pub fn finish(&self, patience: Duration) {
        let busy = |q: &mut Queue| q.waiting > 0 && !q.ended;
        let changed = &self.shared.changed;
        drop(changed.wait_timeout_while(self.shared.queue(), patience, busy));
        self.shared.end();
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.shared.end();
        self.stream.shutdown(Shutdown::Both).ok(); // the daemon closed it before
    }
}

impl Thread {
    /// The connection is gone: ends the thread, which may be in the middle of a line.
    pub fn join(self) {
        self.shared.end();
        self.stream.shutdown(Shutdown::Both).ok(); // the daemon closed it before
        self.thread.join().ok(); // it panicked: what it wrote last stands
    }
}

/// The connection, and whether the daemon reads it.
struct Watched<F> {
    stream: UnixStream,
    patience: Duration,
    /// What the daemon had not read at the last look: at least the bytes, 0 when it had all.
    unread: usize,
    /// When it was last seen to read, or to have nothing to.
    since: Instant,
    /// It has read nothing for `patience`, and `stuck` was told.
    stands: bool,
    stuck: F,
}

impl<F: Fn(bool)> Watched<F> {
    fn write(&mut self, mut rest: &[u8]) -> io::Result<()> {
        while !rest.is_empty() {
            if self.unread == 0 {
                self.since = Instant::now();
            }
            let n = match self.stream.write(&rest[..rest.len().min(PIECE)]) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => n,
                // The daemon reads late: no room for so long.
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => 0,
                Err(e) if e.kind() == ErrorKind::Interrupted => 0,
                Err(e) => return Err(e),
            };
            rest = &rest[n..];
            self.look(n);
        }
        Ok(())
    }

    /// `wrote` bytes went out since the last look.
    fn look(&mut self, wrote: usize) {
        let unread = unread(&self.stream);
        if unread == 0 || unread < self.unread + wrote {
            self.since = Instant::now();
        }
        self.unread = unread;
        let stands = self.since.elapsed() >= self.patience;
        if stands != self.stands {
            self.stands = stands;
            (self.stuck)(stands);
        }
    }
}

/// How much of what was written the other side has not read, with what the kernel adds to it
/// (`SIOCOUTQ`, for Unix sockets `unix_outq_len`).
fn unread(stream: &UnixStream) -> usize {
    let mut left: libc::c_int = 0;
    // SAFETY: the call writes one int, into `left`, and the descriptor is open while `stream` is.
    let told = unsafe { libc::ioctl(stream.as_raw_fd(), libc::TIOCOUTQ, &mut left) };
    if told == 0 {
        left.try_into().unwrap_or(0)
    } else {
        0
    }
}
