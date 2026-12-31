use super::inbox::Patience;
use super::message::{Line, NOT_SERVED, REFUSED, RequestId, RpcError, unread};
use crate::drivers::json::is_whole;
use crate::drivers::process::{KillTree, MAX_LINE_BYTES, Read, StderrTail, read_line};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};

const OUTGOING_QUEUE: usize = 256;

#[derive(Debug, Clone)]
pub(crate) struct Limits {
    pub request: Duration,
    pub open: Duration,
    pub stop: Duration,
    pub stall: Duration,
    pub queue: usize,
    pub queue_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(30),
            open: Duration::from_secs(60),
            stop: Duration::from_secs(5),
            stall: Duration::from_secs(1),
            queue: 1024,
            queue_bytes: 2 * MAX_LINE_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Exit {
    pub status: String,
    pub stderr_tail: String,
    pub asked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Error {
    Spawn(String),
    Refused {
        method: &'static str,
        error: RpcError,
    },
    TimedOut {
        method: &'static str,
    },
    Closed(Exit),
    BadReply {
        method: &'static str,
    },
    TooLong {
        method: &'static str,
    },
    AskGone,
    WrongAnswer,
    NotOpen,
    WrongMode(String),
    OtherRights(Vec<String>),
}

impl Error {
    pub(crate) fn not_served(&self) -> bool {
        let Self::Refused { method, error } = self else {
            return false;
        };
        let unknown = || {
            error
                .message
                .contains(&format!("unknown variant `{method}`"))
        };
        error.code == NOT_SERVED || (error.code == REFUSED && unknown())
    }

    pub(crate) fn text(&self, agent: &str) -> String {
        match self {
            Self::Spawn(e) => format!("cannot start {agent}: {e}"),
            Self::Refused { method, error } => format!(
                "{agent} refused {method}: {} ({})",
                error.message, error.code
            ),
            Self::TimedOut { method } => format!("{agent} did not answer {method} in time"),
            Self::Closed(exit) => {
                let end = format!("{agent} ended ({})", exit.status);
                match exit.stderr_tail.trim() {
                    "" => end,
                    tail => format!("{end}: {tail}"),
                }
            }
            Self::BadReply { method } => format!("{agent} answered {method} with nothing usable"),
            Self::TooLong { method } => format!("{agent}'s answer to {method} has no end"),
            Self::AskGone => "this request needs no answer any more".into(),
            Self::WrongAnswer => "this request cannot take that answer".into(),
            Self::NotOpen => "no chat has this conversation open".into(),
            Self::WrongMode(mode) => format!("{agent} runs in the mode {mode:?}, not as asked"),
            Self::OtherRights(differs) => format!(
                "{agent} opened this chat with other rights than asked for ({}); nothing was sent",
                differs.join(", ")
            ),
        }
    }

    pub(crate) fn for_log(&self, agent: &str) -> String {
        match self {
            Self::Refused { method, error } => {
                format!("{agent} refused {method} ({})", error.code)
            }
            Self::Closed(exit) => {
                let by = if exit.asked { " by Clerse" } else { "" };
                format!("{agent} ended{by} ({})", exit.status)
            }
            Self::WrongMode(_) => format!("{agent} runs in another mode than asked"),
            Self::Spawn(_)
            | Self::TimedOut { .. }
            | Self::BadReply { .. }
            | Self::TooLong { .. }
            | Self::AskGone
            | Self::WrongAnswer
            | Self::NotOpen
            | Self::OtherRights(_) => self.text(agent),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text("the agent"))
    }
}

impl std::error::Error for Error {}

pub(crate) trait Peer: Send + Sync + 'static {
    fn link(&self) -> &Link;

    fn receive(self: &Arc<Self>, line: &[u8]) -> impl Future<Output = ()> + Send;

    fn receive_cut(self: &Arc<Self>, start: &[u8], end: &[u8]) -> impl Future<Output = ()> + Send {
        match unread(start, end) {
            Line::UnreadRequest(id) => self.link().refuse_unread(id),
            _ => self.link().skipped(),
        }
        async {}
    }

    fn last_words(&self, said: String) -> String {
        said
    }

    fn ended(&self, exit: &Exit);
}

type OnReply = Box<dyn FnOnce(&Value) + Send>;

struct Pending {
    reply: oneshot::Sender<Option<Result<Value, RpcError>>>,
    on_reply: Option<OnReply>,
}

#[derive(Default)]
struct Calls {
    pending: HashMap<i64, Pending>,
    exit: Option<Exit>,
}

pub(crate) struct Link {
    pub(super) agent: &'static str,
    versioned: bool,
    pub limits: Limits,
    patience: Mutex<Patience>,
    line_bytes: AtomicUsize,
    outgoing: mpsc::Sender<Outgoing>,
    refusals: mpsc::UnboundedSender<String>,
    next: AtomicI64,
    calls: Mutex<Calls>,
    kill: tokio::sync::Notify,
    commands: tokio::sync::Notify,
}

pub(crate) struct Place<'a> {
    link: &'a Link,
    permit: mpsc::Permit<'a, Outgoing>,
}

enum Outgoing {
    Line(String),
    Late(Box<dyn FnOnce() -> Option<String> + Send>),
}

impl Place<'_> {
    pub(crate) fn send(self, message: Value) {
        self.send_all([message]);
    }

    pub(crate) fn send_all(self, messages: impl IntoIterator<Item = Value>) {
        let lines = messages.into_iter().map(|m| self.link.line(m)).collect();
        self.permit.send(Outgoing::Line(lines));
    }

    fn send_late(self, make: impl FnOnce() -> Option<Value> + Send + 'static) {
        let versioned = self.link.versioned;
        let line = move || make().map(|message| line(versioned, message));
        self.permit.send(Outgoing::Late(Box::new(line)));
    }
}

struct Waiting<'a>(&'a Link, i64);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.calls().pending.remove(&self.1);
    }
}

pub(in crate::drivers) struct Written {
    pub lines: Lines,
    pub refusals: mpsc::UnboundedReceiver<String>,
}

pub(in crate::drivers) struct Lines(mpsc::Receiver<Outgoing>);

impl Lines {
    pub(crate) async fn recv(&mut self) -> Option<String> {
        loop {
            let line = match self.0.recv().await? {
                Outgoing::Line(line) => Some(line),
                Outgoing::Late(make) => make(),
            };
            if line.is_some() {
                return line;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Link {
    pub(in crate::drivers) fn new(
        agent: &'static str,
        versioned: bool,
        limits: Limits,
        places: usize,
    ) -> (Self, Written) {
        let (outgoing, lines) = mpsc::channel(places);
        let (refusals, refused) = mpsc::unbounded_channel();
        let link = Self {
            agent,
            versioned,
            patience: Mutex::new(Patience::new(limits.stall)),
            line_bytes: AtomicUsize::new(0),
            limits,
            outgoing,
            refusals,
            next: AtomicI64::new(1),
            calls: Mutex::default(),
            kill: tokio::sync::Notify::new(),
            commands: tokio::sync::Notify::new(),
        };
        let written = Written {
            lines: Lines(lines),
            refusals: refused,
        };
        (link, written)
    }

    fn calls(&self) -> MutexGuard<'_, Calls> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn patience(&self) -> MutexGuard<'_, Patience> {
        self.patience
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn reads(&self, bytes: usize) {
        self.line_bytes.store(bytes, Ordering::Relaxed);
    }

    pub(super) fn line_bytes(&self) -> usize {
        self.line_bytes.load(Ordering::Relaxed)
    }

    fn line(&self, message: Value) -> String {
        line(self.versioned, message)
    }

    pub(crate) fn exit(&self) -> Option<Exit> {
        self.calls().exit.clone()
    }

    pub(crate) fn closed(&self) -> Error {
        Error::Closed(self.exit().unwrap_or_else(|| Exit {
            status: "its input closed".into(),
            stderr_tail: String::new(),
            asked: false,
        }))
    }

    pub(crate) fn kill(&self) {
        self.kill.notify_one();
    }

    pub(crate) fn command_changes(&self) {
        self.commands.notify_one();
    }

    pub(crate) fn next_id(&self) -> i64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) async fn place(&self, limit: Duration) -> Result<Place<'_>, Error> {
        match timeout(limit, self.outgoing.reserve()).await {
            Ok(Ok(permit)) => Ok(Place { link: self, permit }),
            Ok(Err(_)) => Err(self.closed()),
            Err(_) => Err(Error::TimedOut {
                method: "a message",
            }),
        }
    }

    pub(crate) async fn send(&self, message: Value) -> Result<(), Error> {
        self.place(self.limits.request).await?.send(message);
        Ok(())
    }

    pub(crate) async fn request(
        &self,
        method: &'static str,
        params: Value,
    ) -> Result<Value, Error> {
        self.call(method, params, None, self.limits.request).await
    }

    pub(crate) async fn call(
        &self,
        method: &'static str,
        params: Value,
        on_reply: Option<OnReply>,
        limit: Duration,
    ) -> Result<Value, Error> {
        let id = self.next_id();
        let (reply, replied) = oneshot::channel();
        {
            let mut calls = self.calls();
            if let Some(exit) = &calls.exit {
                return Err(Error::Closed(exit.clone()));
            }
            calls.pending.insert(id, Pending { reply, on_reply });
        }
        let _waiting = Waiting(self, id);
        let mut message = json!({ "id": id, "method": method });
        if !params.is_null() {
            message["params"] = params;
        }
        let answered = async {
            let line = Outgoing::Line(self.line(message));
            let sent = self.outgoing.send(line).await;
            drop(sent);
            replied.await
        };
        match timeout(limit, answered).await {
            Ok(Ok(Some(Ok(result)))) => Ok(result),
            Ok(Ok(Some(Err(error)))) => Err(Error::Refused { method, error }),
            Ok(Ok(None)) => Err(Error::BadReply { method }),
            Ok(Err(_)) => Err(self.closed()),
            Err(_) => Err(Error::TimedOut { method }),
        }
    }

    pub(crate) fn replied(&self, id: &RequestId, result: Result<Value, RpcError>) -> bool {
        self.answered(id, Some(result))
    }

    pub(crate) fn replied_unread(&self, id: &RequestId) {
        self.answered(id, None);
    }

    fn answered(&self, id: &RequestId, result: Option<Result<Value, RpcError>>) -> bool {
        let RequestId::Number(id) = id else {
            return false;
        };
        let mut calls = self.calls();
        let Some(pending) = calls.pending.remove(id) else {
            return false;
        };
        if let (Some(on_reply), Some(Ok(result))) = (pending.on_reply, &result) {
            on_reply(result);
        }
        drop(calls);
        let _ = pending.reply.send(result);
        true
    }

    pub(crate) fn refuse(&self, id: RequestId, code: i64, why: &str) {
        self.refuse_with(json!({ "id": id, "error": { "code": code, "message": why } }));
    }

    pub(crate) fn refuse_with(&self, answer: Value) {
        let _ = self.refusals.send(self.line(answer));
    }

    pub(crate) async fn allow(
        &self,
        take: impl FnOnce() -> Result<Value, Error> + Send + 'static,
    ) -> Result<(), Error> {
        let (tell, told) = oneshot::channel();
        let place = self.place(self.limits.request).await?;
        place.send_late(move || {
            let (yes, said) = match take() {
                Ok(yes) => (Some(yes), Ok(())),
                Err(e) => (None, Err(e)),
            };
            let _ = tell.send(said);
            yes
        });
        told.await.unwrap_or_else(|_| Err(self.closed()))
    }

    pub(crate) fn why(&self, e: Error) -> Error {
        match e {
            Error::AskGone => self.exit().map_or(e, Error::Closed),
            e => e,
        }
    }

    pub(crate) fn deny(&self, answer: Value) {
        match self.outgoing.try_reserve() {
            Ok(permit) => Place { link: self, permit }.send(answer),
            Err(_) => self.refuse_with(answer),
        }
    }

    pub(crate) fn refuse_unserved(&self, id: RequestId, method: &str) {
        eprintln!(
            "clerse-daemon: warn: {}: refused its request {method}",
            self.agent
        );
        self.refuse(id, NOT_SERVED, "not supported by this client");
    }

    pub(crate) fn refuse_unread(&self, id: RequestId) {
        eprintln!(
            "clerse-daemon: warn: {}: refused a request that cannot be read",
            self.agent
        );
        self.refuse(id, REFUSED, "too long or too deep to read");
    }

    pub(crate) fn skipped(&self) {
        eprintln!("clerse-daemon: warn: {}: skipped a huge line", self.agent);
    }

    fn finish(&self, exit: Exit) {
        *self.calls() = Calls {
            exit: Some(exit),
            ..Calls::default()
        };
    }
}

fn line(versioned: bool, mut message: Value) -> String {
    if versioned {
        message["jsonrpc"] = json!("2.0");
    }
    let mut line = message.to_string();
    line.push('\n');
    line
}

pub(crate) struct Running {
    _stop: oneshot::Sender<()>,
    _supervisor: JoinHandle<()>,
    pid: Option<u32>,
}

impl Running {
    pub(crate) fn pid(&self) -> Option<u32> {
        self.pid
    }

    #[cfg(test)]
    pub(crate) async fn close(self) {
        drop(self._stop);
        let _ = self._supervisor.await;
    }

    #[cfg(test)]
    pub(crate) fn nothing() -> Self {
        Self {
            _stop: oneshot::channel().0,
            _supervisor: tokio::spawn(async {}),
            pid: None,
        }
    }
}

pub(crate) fn start<P: Peer>(
    mut command: Command,
    agent: &'static str,
    versioned: bool,
    limits: Limits,
    peer: impl FnOnce(Link) -> P,
) -> Result<(Arc<P>, Running), Error> {
    let mut child = (command.spawn()).map_err(|e| {
        let bin = command.as_std().get_program().to_string_lossy();
        Error::Spawn(format!("{bin}: {e}"))
    })?;
    let pid = child.id();
    let tree = KillTree::new(&child);
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
        return Err(Error::Spawn("no pipes".into()));
    };
    let (link, written) = Link::new(agent, versioned, limits, OUTGOING_QUEUE);
    let tail = StderrTail::default();
    let peer = Arc::new(peer(link));
    let (stop, stopped) = oneshot::channel();
    let supervisor = tokio::spawn(supervise(
        Process {
            tree,
            child,
            writer: tokio::spawn(write_lines(stdin, written)),
            reader: tokio::spawn(read_lines(stdout, MAX_LINE_BYTES, peer.clone())),
            stderr: tail.keep(stderr),
            tail,
        },
        peer.clone(),
        stopped,
    ));
    let running = Running {
        _stop: stop,
        _supervisor: supervisor,
        pid,
    };
    Ok((peer, running))
}

struct Process {
    tree: KillTree,
    child: Child,
    writer: JoinHandle<()>,
    reader: JoinHandle<()>,
    stderr: JoinHandle<()>,
    tail: StderrTail,
}

async fn supervise<P: Peer>(process: Process, peer: Arc<P>, mut stop: oneshot::Receiver<()>) {
    let Process {
        mut child,
        mut tree,
        writer,
        mut reader,
        stderr,
        tail,
    } = process;
    let link = peer.link();
    let limit = link.limits.stop;
    let mut asked = false;
    let mut read_all = false;
    loop {
        let look = tree.look_at();
        tokio::select! {
            _ = child.wait() => {}
            _ = &mut reader => read_all = true,
            _ = link.kill.notified() => {
                asked = true;
                tree.kill();
            }
            _ = &mut stop => asked = true,
            _ = link.commands.notified() => {
                tree.expect_change();
                continue;
            }
            _ = sleep_until(look.unwrap_or_else(Instant::now)), if look.is_some() => {
                tree.look();
                continue;
            }
        }
        break;
    }
    tree.note();
    writer.abort();
    tokio::select! {
        _ = timeout(limit, child.wait()) => {}
        _ = link.kill.notified() => {}
    }
    tree.kill();
    tree.forget();
    let status = match child.wait().await {
        Ok(status) => status.to_string(),
        Err(e) => e.to_string(),
    };
    if !read_all && timeout(limit, &mut reader).await.is_err() {
        reader.abort();
    }
    let abort = stderr.abort_handle();
    if timeout(limit, stderr).await.is_err() {
        abort.abort();
    }
    let stderr_tail = peer.last_words(tail.text());
    let exit = Exit {
        status,
        stderr_tail,
        asked,
    };
    link.finish(exit.clone());
    peer.ended(&exit);
}

async fn write_lines(mut stdin: ChildStdin, mut written: Written) {
    loop {
        let line = tokio::select! {
            biased;
            line = written.refusals.recv() => line,
            line = written.lines.recv() => line,
        };
        let Some(line) = line else { return };
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return;
        }
    }
}

pub(in crate::drivers) async fn read_lines<P: Peer>(
    stdout: impl AsyncRead + Unpin,
    max: usize,
    peer: Arc<P>,
) {
    let mut stdout = BufReader::with_capacity(64 * 1024, stdout);
    let mut line = Vec::new();
    loop {
        match read_line(&mut stdout, &mut line, max).await {
            Ok(Read::Whole) => peer.receive(&line).await,
            Ok(Read::Last) if !is_whole(&line) => return,
            Ok(Read::Last) => peer.receive(&line).await,
            Ok(Read::TooLong { end }) => peer.receive_cut(&line, &end).await,
            Ok(Read::End) | Err(_) => return,
        }
        if line.capacity() > 1024 * 1024 {
            line = Vec::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::process::LINE_END_BYTES;

    #[test]
    fn the_log_hears_which_error_it_was_and_not_the_words_of_the_agent() {
        let closed = |asked| {
            Error::Closed(Exit {
                status: "signal: 9 (SIGKILL)".into(),
                stderr_tail: "Quittenbaum".into(),
                asked,
            })
        };
        let error = RpcError {
            code: -32001,
            message: "Quittenbaum".into(),
            data: json!("Quittenbaum"),
        };
        let method = "turn/start";
        for (error, line) in [
            (
                Error::Refused { method, error },
                "agy refused turn/start (-32001)",
            ),
            (closed(false), "agy ended (signal: 9 (SIGKILL))"),
            (closed(true), "agy ended by Clerse (signal: 9 (SIGKILL))"),
            (
                Error::TimedOut { method },
                "agy did not answer turn/start in time",
            ),
            (
                Error::WrongMode("Quittenbaum".into()),
                "agy runs in another mode than asked",
            ),
        ] {
            assert_eq!(error.for_log("agy"), line);
        }
    }

    #[tokio::test]
    async fn the_ends_of_a_huge_line_are_kept_to_find_its_id() {
        let long = "0123456789".repeat(60);
        let before = format!(r#"{{"method":"m","id":3,"params":{{"command":"{long}"}}}}"#);
        let after = format!(r#"{{"method":"m","params":{{"command":"{long}"}},"id":3}}"#);
        for text in [before, after] {
            let mut from = BufReader::with_capacity(8, text.as_bytes());
            let mut line = Vec::new();
            let read = read_line(&mut from, &mut line, 40).await.unwrap();
            let Read::TooLong { end } = read else {
                panic!("{read:?}");
            };
            assert_eq!(end.len(), LINE_END_BYTES);
            let id = RequestId::Number(3);
            assert_eq!(unread(&line, &end), Line::UnreadRequest(id), "{text}");
        }
    }
}
