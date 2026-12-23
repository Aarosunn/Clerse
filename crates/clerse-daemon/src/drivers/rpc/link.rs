//! One agent process and our side of its pipes.
//!
//! Three tasks own the pipes: the writer (stdin), the reader (stdout: gives each line to the
//! driver's [`Peer`]) and the supervisor (the process itself). Dropping [`Running`] ends it.
//!
//! Every request has a time limit. Lines to the agent wait in a bounded queue, except refusals
//! (one short line for each request of the agent): the reader must never wait to refuse, and no
//! refusal may be lost, the user's own neither ([`Link::deny`]).

use super::inbox::Patience;
use super::message::{Line, NOT_SERVED, REFUSED, RequestId, RpcError, unread};
use crate::drivers::json::is_whole;
use crate::drivers::process::{KillTree, MAX_LINE_BYTES, Read, STDERR_TAIL_BYTES, read_line};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until, timeout};

/// Lines waiting for the agent to read them.
const OUTGOING_QUEUE: usize = 256;

#[derive(Debug, Clone)]
pub struct Limits {
    /// For a request, from being queued to its reply.
    pub request: Duration,
    /// For opening a conversation, which can load a long one and start MCP servers.
    pub open: Duration,
    /// For stopping a turn or the process, before harder means.
    pub stop: Duration,
    /// How long a chat's full queue may hold back the others, in all, until its owner has caught
    /// up by half a queue. All chats together: see [`Patience`]. Well below `stop`: a reply to an
    /// interrupt waits behind it.
    pub stall: Duration,
    /// Messages a chat may have waiting.
    pub queue: usize,
    /// Bytes of the lines those came in, all together.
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

/// How the process ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    /// E.g. `exit status: 1`.
    pub status: String,
    pub stderr_tail: String,
    /// We closed the connection.
    pub asked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The process could not be started.
    Spawn(String),
    /// The agent refused the request.
    Refused {
        method: &'static str,
        error: RpcError,
    },
    TimedOut {
        method: &'static str,
    },
    /// The process is gone.
    Closed(Exit),
    /// The reply lacks what we need.
    BadReply {
        method: &'static str,
    },
    /// The list has more pages than we read.
    TooLong {
        method: &'static str,
    },
    /// The ask was answered before, or needs no answer any more.
    AskGone,
    /// This ask cannot take that answer; it is still open.
    WrongAnswer,
    /// No chat has this conversation open.
    NotOpen,
    /// The agent runs in a mode that allows more than was asked for.
    WrongMode(String),
    /// The conversation has other rights than were asked for, in words. It was given up again.
    OtherRights(Vec<String>),
}

impl Error {
    /// Does the agent not know the method? Any other refusal is about this one call. An agent that
    /// reads the whole request into a list of the methods it knows calls a new one an "invalid
    /// request" (serde's words, so an agent in Rust).
    pub fn not_served(&self) -> bool {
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

    /// The error in words, with the agent's name.
    pub fn text(&self, agent: &str) -> String {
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
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text("the agent"))
    }
}

impl std::error::Error for Error {}

/// A driver's side of the reader.
pub trait Peer: Send + Sync + 'static {
    fn link(&self) -> &Link;

    /// Everything the reader does with one line.
    fn receive(self: &Arc<Self>, line: &[u8]) -> impl Future<Output = ()> + Send;

    /// The same with a line that is too long, of which only the `start` and the `end` were kept.
    fn receive_cut(self: &Arc<Self>, start: &[u8], end: &[u8]) -> impl Future<Output = ()> + Send {
        match unread(start, end) {
            Line::UnreadRequest(id) => self.link().refuse_unread(id),
            _ => self.link().skipped(),
        }
        async {}
    }

    /// The process is gone; [`Link::exit`] is set. Tells everyone who waits.
    fn ended(&self, exit: &Exit);
}

/// Runs in the reader before the caller of a request gets its reply.
type OnReply = Box<dyn FnOnce(&Value) + Send>;

struct Pending {
    /// `None`: there is an answer, but it cannot be read.
    reply: oneshot::Sender<Option<Result<Value, RpcError>>>,
    on_reply: Option<OnReply>,
}

#[derive(Default)]
struct Calls {
    pending: HashMap<i64, Pending>,
    exit: Option<Exit>,
}

pub struct Link {
    /// For the log.
    pub(super) agent: &'static str,
    /// Does this agent want `"jsonrpc": "2.0"` in every message?
    versioned: bool,
    pub limits: Limits,
    /// Only the reader uses it.
    patience: Mutex<Patience>,
    /// How long the line is that the reader is at. Only the reader uses it.
    line_bytes: AtomicUsize,
    outgoing: mpsc::Sender<Outgoing>,
    refusals: mpsc::UnboundedSender<String>,
    next: AtomicI64,
    /// Locked before a driver's own state (see [`Link::call`]), so never while holding that.
    calls: Mutex<Calls>,
    kill: tokio::sync::Notify,
    commands: tokio::sync::Notify,
}

/// A place in the queue to the agent: sending cannot fail or wait any more.
pub struct Place<'a> {
    link: &'a Link,
    permit: mpsc::Permit<'a, Outgoing>,
}

enum Outgoing {
    Line(String),
    /// Made when the agent gets it. `None`: it is not to be said any more.
    Late(Box<dyn FnOnce() -> Option<String> + Send>),
}

impl Place<'_> {
    pub fn send(self, message: Value) {
        self.send_all([message]);
    }

    /// Sends several messages with nothing in between.
    pub fn send_all(self, messages: impl IntoIterator<Item = Value>) {
        let lines = messages.into_iter().map(|m| self.link.line(m)).collect();
        self.permit.send(Outgoing::Line(lines));
    }

    /// Sends what `make` says at the moment the agent gets it. `make` runs in the writer.
    fn send_late(self, make: impl FnOnce() -> Option<Value> + Send + 'static) {
        let versioned = self.link.versioned;
        let line = move || make().map(|message| line(versioned, message));
        self.permit.send(Outgoing::Late(Box::new(line)));
    }
}

/// Forgets a request whose caller is gone (time limit, or dropped).
struct Waiting<'a>(&'a Link, i64);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.calls().pending.remove(&self.1);
    }
}

/// The ends of the queues that the writer reads.
pub(in crate::drivers) struct Written {
    pub lines: Lines,
    pub refusals: mpsc::UnboundedReceiver<String>,
}

pub(in crate::drivers) struct Lines(mpsc::Receiver<Outgoing>);

impl Lines {
    /// The next line, for the agent to get now. Cancel safe.
    pub async fn recv(&mut self) -> Option<String> {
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
    pub fn is_empty(&self) -> bool {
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
        self.calls.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn patience(&self) -> MutexGuard<'_, Patience> {
        self.patience.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The reader is at a line of so many bytes.
    pub fn reads(&self, bytes: usize) {
        self.line_bytes.store(bytes, Ordering::Relaxed);
    }

    pub(super) fn line_bytes(&self) -> usize {
        self.line_bytes.load(Ordering::Relaxed)
    }

    fn line(&self, message: Value) -> String {
        line(self.versioned, message)
    }

    pub fn exit(&self) -> Option<Exit> {
        self.calls().exit.clone()
    }

    pub fn closed(&self) -> Error {
        Error::Closed(self.exit().unwrap_or_else(|| Exit {
            status: "its input closed".into(),
            stderr_tail: String::new(),
            asked: false,
        }))
    }

    /// Kills the process at once.
    pub fn kill(&self) {
        self.kill.notify_one();
    }

    /// The agent may start a command now, or one has ended ([`KillTree::expect_change`]).
    pub fn command_changes(&self) {
        self.commands.notify_one();
    }

    /// The id for a request that is sent through a [`Place`].
    pub fn next_id(&self) -> i64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Waits for a place in the queue to the agent.
    pub async fn place(&self, limit: Duration) -> Result<Place<'_>, Error> {
        match timeout(limit, self.outgoing.reserve()).await {
            Ok(Ok(permit)) => Ok(Place { link: self, permit }),
            Ok(Err(_)) => Err(self.closed()),
            Err(_) => Err(Error::TimedOut {
                method: "a message",
            }),
        }
    }

    pub async fn send(&self, message: Value) -> Result<(), Error> {
        self.place(self.limits.request).await?.send(message);
        Ok(())
    }

    pub async fn request(&self, method: &'static str, params: Value) -> Result<Value, Error> {
        self.call(method, params, None, self.limits.request).await
    }

    /// Sends a request and waits for its reply.
    ///
    /// `on_reply` runs in the reader when the agent agrees, before the next line is read and while
    /// the request still counts as open: once this future is dropped it can no longer run, and
    /// what it did is done.
    pub async fn call(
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
            // A writer that is gone means the process is going: the exit drops `reply`.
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

    /// Hands a reply to whoever waits for it. False: nobody does any more.
    pub fn replied(&self, id: &RequestId, result: Result<Value, RpcError>) -> bool {
        self.answered(id, Some(result))
    }

    /// The reply to this request cannot be read: its caller hears so now, not after its time limit.
    pub fn replied_unread(&self, id: &RequestId) {
        self.answered(id, None);
    }

    fn answered(&self, id: &RequestId, result: Option<Result<Value, RpcError>>) -> bool {
        let RequestId::Number(id) = id else {
            return false;
        };
        let mut calls = self.calls();
        // Unknown: its caller gave up.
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

    /// Answers with an error: the agent goes on without what it asked for. Never waits.
    pub fn refuse(&self, id: RequestId, code: i64, why: &str) {
        self.refuse_with(json!({ "id": id, "error": { "code": code, "message": why } }));
    }

    /// Sends an answer that says no, as the agent's protocol has it. Never waits.
    pub fn refuse_with(&self, answer: Value) {
        // Fails only when the process is ending.
        let _ = self.refusals.send(self.line(answer));
    }

    /// Sends the user's yes to a request of the agent. It waits for its place in the queue, and there
    /// for the agent to read what is before it; what it is a yes to can change meanwhile. So `take`
    /// says only when it is written what to send, or why it does not count any more. `Ok`: it was sent.
    pub async fn allow(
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
        // Dropped with the queue: the process has ended.
        told.await.unwrap_or_else(|_| Err(self.closed()))
    }

    /// `e`, or if an ask is gone because the process is: that.
    pub fn why(&self, e: Error) -> Error {
        match e {
            Error::AskGone => self.exit().map_or(e, Error::Closed),
            e => e,
        }
    }

    /// Sends the user's no to a request of the agent, which waits until it hears one: beside the
    /// queue if that is full. Never waits.
    pub fn deny(&self, answer: Value) {
        match self.outgoing.try_reserve() {
            Ok(permit) => Place { link: self, permit }.send(answer),
            Err(_) => self.refuse_with(answer),
        }
    }

    pub fn refuse_unserved(&self, id: RequestId, method: &str) {
        eprintln!(
            "clerse-daemon: warn: {}: refused its request {method}",
            self.agent
        );
        self.refuse(id, NOT_SERVED, "not supported by this client");
    }

    pub fn refuse_unread(&self, id: RequestId) {
        eprintln!(
            "clerse-daemon: warn: {}: refused a request that cannot be read",
            self.agent
        );
        self.refuse(id, REFUSED, "too long or too deep to read");
    }

    /// Nothing in a line that was too long to read is needed.
    pub fn skipped(&self) {
        eprintln!("clerse-daemon: warn: {}: skipped a huge line", self.agent);
    }

    fn finish(&self, exit: Exit) {
        // Dropping the rest wakes the waiting: `exit` must be there first, so under one lock.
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

/// The process of a connection.
pub struct Running {
    /// Dropped: the supervisor ends the process.
    stop: oneshot::Sender<()>,
    supervisor: JoinHandle<()>,
    pid: Option<u32>,
}

impl Running {
    /// The process's id when it was started. It may have ended since: see [`Link::exit`].
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Closes its stdin, then kills what is left after [`Limits::stop`].
    pub async fn close(self) {
        drop(self.stop);
        let _ = self.supervisor.await;
    }

    /// For a connection whose agent is played by a test.
    #[cfg(test)]
    pub fn nothing() -> Self {
        Self {
            stop: oneshot::channel().0,
            supervisor: tokio::spawn(async {}),
            pid: None,
        }
    }
}

/// Starts `command` (see `command::serve`) and its three tasks.
pub fn start<P: Peer>(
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
    let peer = Arc::new(peer(link));
    let (stop, stopped) = oneshot::channel();
    let supervisor = tokio::spawn(supervise(
        Process {
            tree,
            child,
            writer: tokio::spawn(write_lines(stdin, written)),
            reader: tokio::spawn(read_lines(stdout, MAX_LINE_BYTES, peer.clone())),
            stderr: tokio::spawn(read_tail(stderr)),
        },
        peer.clone(),
        stopped,
    ));
    let running = Running {
        stop,
        supervisor,
        pid,
    };
    Ok((peer, running))
}

struct Process {
    tree: KillTree, // before the child, see there
    child: Child,
    writer: JoinHandle<()>,
    reader: JoinHandle<()>,
    stderr: JoinHandle<String>,
}

/// Waits for the process to end, or makes it; then tells the driver.
async fn supervise<P: Peer>(process: Process, peer: Arc<P>, mut stop: oneshot::Receiver<()>) {
    let Process {
        mut child,
        mut tree,
        writer,
        mut reader,
        stderr,
    } = process;
    let link = peer.link();
    let limit = link.limits.stop;
    let mut asked = false;
    let mut read_all = false;
    loop {
        let look = tree.look_at();
        tokio::select! {
            _ = child.wait() => {}
            // Its output closed: it is ending, or useless.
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
    // It may end before what it started does.
    tree.note();
    // Closes its stdin, which is how it is asked to end.
    writer.abort();
    tokio::select! {
        _ = timeout(limit, child.wait()) => {}
        _ = link.kill.notified() => {}
    }
    // Its helpers too, and itself if it is still there. After this the id may be reused.
    tree.kill();
    tree.forget();
    let status = match child.wait().await {
        Ok(status) => status.to_string(),
        Err(e) => e.to_string(),
    };
    // What it wrote before it ended still counts. A process that left the group could hold the
    // pipes open, hence the limits.
    if !read_all && timeout(limit, &mut reader).await.is_err() {
        reader.abort();
    }
    let abort = stderr.abort_handle();
    let stderr_tail = match timeout(limit, stderr).await {
        Ok(tail) => tail.unwrap_or_default(),
        Err(_) => {
            abort.abort();
            String::new()
        }
    };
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
            // A no that found the queue full goes before the words about it, which wait for a place.
            biased;
            line = written.refusals.recv() => line,
            line = written.lines.recv() => line,
        };
        let Some(line) = line else { return };
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return; // it is ending; the supervisor sees that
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
            // How the process ended says more than half a line does.
            Ok(Read::Last) if !is_whole(&line) => return,
            Ok(Read::Last) => peer.receive(&line).await,
            Ok(Read::TooLong { end }) => peer.receive_cut(&line, &end).await,
            Ok(Read::End) | Err(_) => return,
        }
        // One long line must not keep its memory for good.
        if line.capacity() > 1024 * 1024 {
            line = Vec::new();
        }
    }
}

async fn read_tail(mut stderr: ChildStderr) -> String {
    let mut tail = Vec::new();
    let mut part = [0; 4096];
    while let Ok(n @ 1..) = stderr.read(&mut part).await {
        tail.extend_from_slice(&part[..n]);
        let excess = tail.len().saturating_sub(STDERR_TAIL_BYTES);
        tail.drain(..excess);
    }
    String::from_utf8_lossy(&tail).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::process::LINE_END_BYTES;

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
