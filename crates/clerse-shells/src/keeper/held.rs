use super::{Frees, locked};
use clerse_protocol::keeper::{HeldShell, Open};
use clerse_protocol::{
    ErrorCode, RpcError, ShellEnded, ShellName, TerminalBytes, TerminalPiece, TerminalShown,
};
use clerse_shells::{Exit, Kept, Output, Piece, Shell, Shown, Size, Start};
use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, watch};
use tokio::task::{spawn_blocking, yield_now};
use tokio::time::{Duration, Instant, sleep_until, timeout_at};

const KEPT: usize = 2 * 1024 * 1024;
const TYPED_AND_UNREAD: usize = 1024 * 1024;
const ONE_ANSWER: usize = 256 * 1024;
const QUIET: Duration = Duration::from_millis(200);
const NEVER_QUIET: Duration = Duration::from_secs(1);
const WHILE_BUSY: Duration = Duration::from_secs(2);

pub(super) struct Held {
    as_opened: HeldShell,
    shell: Shell,
    now: Mutex<Now>,
    news: watch::Sender<()>,
    moved: Notify,
    _frees_last: Frees,
}

struct Now {
    kept: Kept,
    shell: HeldShell,
    was_typed_in: bool,
    unread: usize,
}

#[derive(Default)]
struct NextLook(Option<(Instant, Instant)>);

impl NextLook {
    fn something_moved(&mut self) {
        let now = Instant::now();
        let at_the_latest = now + NEVER_QUIET;
        let at_the_latest = (self.0).map_or(at_the_latest, |(_, latest)| latest.min(at_the_latest));
        self.0 = Some((now + QUIET, at_the_latest));
    }

    fn after_one_that_said(busy: bool) -> Self {
        let again = Instant::now() + WHILE_BUSY;
        Self(busy.then_some((again, again)))
    }

    async fn is_due(&self) {
        match self.0 {
            Some((quiet, latest)) => sleep_until(quiet.min(latest)).await,
            None => std::future::pending().await,
        }
    }
}

impl Held {
    pub(super) async fn open(open: Open, frees: Frees) -> Result<(Arc<Self>, Output), RpcError> {
        let as_opened = HeldShell {
            shell: open.shell,
            cols: open.cols,
            rows: open.rows,
            busy: false,
            ended: None,
        };
        let size = size(open.cols, open.rows)?;
        let named = format!("{} can't start in {}", open.program, open.folder);
        let variables = open.env.0.into_iter();
        let start = Start {
            program: open.program.into(),
            folder: open.folder.into(),
            env: variables
                .map(|(name, value)| (OsString::from_vec(name.0), OsString::from_vec(value.0)))
                .collect(),
            size,
        };
        let opened = spawn_blocking(move || clerse_shells::open_with_args(&start, &open.args));
        let opened = opened
            .await
            .unwrap_or_else(|_| Err(io::Error::other("a fault in the keeper")));
        let (shell, output) = opened.map_err(|e| bad_request(format!("{named}: {e}")))?;
        let held = Self {
            shell,
            now: Mutex::new(Now {
                kept: Kept::new(KEPT, size.cols, size.rows),
                shell: as_opened.clone(),
                was_typed_in: false,
                unread: 0,
            }),
            as_opened,
            news: watch::Sender::new(()),
            moved: Notify::new(),
            _frees_last: frees,
        };
        Ok((Arc::new(held), output))
    }

    pub(super) fn name(&self) -> &ShellName {
        &self.as_opened.shell
    }

    pub(super) fn as_opened(&self) -> &HeldShell {
        &self.as_opened
    }

    pub(super) fn as_it_is(&self) -> HeldShell {
        locked(&self.now).shell.clone()
    }

    pub(super) fn has_ended(&self) -> bool {
        locked(&self.now).shell.ended.is_some()
    }

    pub(super) async fn keep_until_the_end(&self, mut output: Output, changed: &watch::Sender<()>) {
        let mut look = NextLook::default();
        look.something_moved();
        let exit = loop {
            tokio::select! {
                shown = output.next() => match shown {
                    Ok(Some(Shown::Bytes(bytes))) => {
                        locked(&self.now).kept.add(&bytes);
                        self.news.send_replace(());
                        look.something_moved();
                    }
                    Ok(Some(Shown::End(exit))) => break Some(exit),
                    Ok(None) | Err(_) => break None,
                },
                () = self.moved.notified() => look.something_moved(),
                () = look.is_due() => {
                    if self.look() {
                        changed.send_replace(());
                    }
                    look = NextLook::after_one_that_said(self.as_it_is().busy);
                }
            }
            yield_now().await;
        };
        let (code, signal) = match exit {
            Some(Exit::Code(code)) => (Some(code), None),
            Some(Exit::Signal(signal)) => (None, Some(signal)),
            None => (None, None),
        };
        {
            let mut now = locked(&self.now);
            now.shell.busy = false;
            now.shell.ended = Some(ShellEnded {
                code,
                signal,
                typed: now.was_typed_in,
            });
        }
        self.news.send_replace(());
        changed.send_replace(());
    }

    fn look(&self) -> bool {
        let busy = self.looks_busy();
        let mut now = locked(&self.now);
        let is_news = now.shell.ended.is_none() && now.shell.busy != busy;
        now.shell.busy ^= is_news;
        is_news
    }

    pub(super) fn look_for_a_list(&self) -> bool {
        let is_news = self.look();
        if is_news {
            self.moved.notify_one();
        }
        is_news
    }

    fn looks_busy(&self) -> bool {
        self.shell.is_busy().unwrap_or(true)
    }

    pub(super) async fn until_there_is_more(&self, from: u64, until: Instant) {
        let mut news = self.news.subscribe();
        let is_more = |_: &()| {
            let now = locked(&self.now);
            now.shell.ended.is_some() || now.kept.end() != from
        };
        let more = news.wait_for(is_more);
        let _nothing_came = timeout_at(until, more).await;
    }

    pub(super) fn shown(&self, from: u64) -> TerminalShown {
        let now = locked(&self.now);
        let since = now.kept.part(from, ONE_ANSWER);
        let piece = |piece: Piece| TerminalPiece {
            cols: piece.size.cols,
            rows: piece.size.rows,
            data: TerminalBytes(piece.bytes),
        };
        TerminalShown {
            from: since.first,
            end: since.next,
            start: since.is_cut.then(|| TerminalBytes(now.kept.start())),
            pieces: since.pieces.into_iter().map(piece).collect(),
            skipped: None,
            ended: now.shell.ended.filter(|_| since.next == now.kept.end()),
        }
    }

    pub(super) async fn write(&self, keys: &[u8], is_answer: bool) -> Result<(), RpcError> {
        if keys.len() > TYPED_AND_UNREAD {
            return Err(bad_request("At most 1 MB can be typed at once."));
        }
        {
            let mut now = locked(&self.now);
            if now.unread + keys.len() > TYPED_AND_UNREAD {
                return Err(RpcError::new(
                    ErrorCode::Busy,
                    "The program in this terminal has not read yet what was typed before.",
                ));
            }
            now.unread += keys.len();
        }
        let written = self.shell.write(keys).await;
        {
            let mut now = locked(&self.now);
            now.unread -= keys.len();
            now.was_typed_in |= written.is_ok() && !is_answer;
        }
        self.moved.notify_one();
        written.map_err(|e| match e.kind() {
            io::ErrorKind::BrokenPipe => bad_request("This shell has ended."),
            _ => internal(format!("This terminal takes no keys: {e}")),
        })
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) -> Result<(), RpcError> {
        let size = size(cols, rows)?;
        let mut now = locked(&self.now);
        if now.shell.ended.is_none() {
            let at_the_old_size = self.shell.printed_and_unread();
            now.kept.add(&at_the_old_size);
            self.news.send_replace(());
            self.moved.notify_one();
        }
        (self.shell.resize(size))
            .map_err(|e| internal(format!("This terminal keeps its size: {e}")))?;
        now.kept.resized(cols, rows);
        (now.shell.cols, now.shell.rows) = (cols, rows);
        Ok(())
    }

    pub(super) async fn close(&self, anyway: bool) -> Result<(), RpcError> {
        if !anyway && !self.has_ended() && self.looks_busy() {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "Something still runs in this terminal.",
            ));
        }
        match self.shell.close().await {
            Err(e) if !self.has_ended() => Err(internal(format!("This shell does not end: {e}"))),
            _ => Ok(()),
        }
    }
}

fn size(cols: u16, rows: u16) -> Result<Size, RpcError> {
    match (cols, rows) {
        (0, _) | (_, 0) => Err(bad_request(
            "A terminal has at least one column and one row.",
        )),
        _ => Ok(Size { cols, rows }),
    }
}

pub(super) fn bad_request(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

pub(super) fn internal(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Internal, message)
}
