//! One `codex app-server` process and its threads.
//!
//! Three tasks own the pipes: the writer (stdin), the reader (stdout: matches replies to requests
//! and hands each thread its messages) and the supervisor (the process itself). A
//! [`Connection`] is the handle; dropping it ends the process.
//!
//! Limits: every request has a time limit. Every queue is bounded. A thread whose owner stops
//! reading holds the reader back for [`Limits::stall`] at most, then loses its place
//! ([`ThreadEnd::TooSlow`]), so one stuck chat cannot freeze the others.
//!
//! No request of Codex is ever approved here. What a chat must decide goes to its
//! [`ThreadEvents`]; what nobody can decide (no chat has the thread, or we do not serve the
//! method) is answered with an error, which Codex takes as a refusal.

use super::command::Launch;
use super::translate::{DEFAULT_LIMIT, LimitWindow, limit_windows};
use super::wire::{
    AgentActivity, Answer, Incoming, Input, Item, Model, Open, Opened, RateLimits, RequestId,
    RpcError, ServerRequest, ThreadEvent, ThreadOptions, TurnStart, parse_line,
};
use crate::drivers::claude::{KillGroup, STDERR_TAIL_BYTES};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;

/// A longer line is skipped, not kept in memory. Command output comes whole at a command's end.
const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
/// Lines waiting for Codex to read them.
const OUTGOING_QUEUE: usize = 256;
/// A model list longer than this many pages is cut.
const MAX_PAGES: usize = 20;
/// JSON-RPC's "method not found" and "invalid request".
const NOT_SERVED: i64 = -32601;
const NOBODY_THERE: i64 = -32600;

#[derive(Debug, Clone)]
pub struct Limits {
    /// For a request, from being queued to its reply.
    pub request: Duration,
    /// For opening a thread, which can load a long conversation and start MCP servers.
    pub open: Duration,
    /// For stopping a turn or the process, before harder means.
    pub stop: Duration,
    /// How long a full thread queue may hold back the others.
    pub stall: Duration,
    /// Messages a thread may have waiting.
    pub queue: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(30),
            open: Duration::from_secs(60),
            stop: Duration::from_secs(5),
            stall: Duration::from_secs(5),
            queue: 1024,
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
    /// Codex refused the request.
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
    /// The ask was answered before, or needs no answer any more.
    AskGone,
    /// This ask cannot take that answer; it is still open.
    WrongAnswer,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(e) => write!(f, "cannot start codex: {e}"),
            Self::Refused { method, error } => {
                write!(
                    f,
                    "codex refused {method}: {} ({})",
                    error.message, error.code
                )
            }
            Self::TimedOut { method } => write!(f, "codex did not answer {method} in time"),
            Self::Closed(exit) => {
                write!(f, "codex ended ({})", exit.status)?;
                match exit.stderr_tail.trim() {
                    "" => Ok(()),
                    tail => write!(f, ": {tail}"),
                }
            }
            Self::BadReply { method } => write!(f, "codex answered {method} with nothing usable"),
            Self::AskGone => write!(f, "this request needs no answer any more"),
            Self::WrongAnswer => write!(f, "this request cannot take that answer"),
        }
    }
}

impl std::error::Error for Error {}

/// A message of one thread, or of a subagent it started (then `thread_id` is the subagent's).
#[derive(Debug, Clone, PartialEq)]
pub struct Routed {
    pub thread_id: String,
    pub message: Message,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Event(ThreadEvent),
    /// Codex waits for [`Connection::answer`] with this id.
    Ask(RequestId, ServerRequest),
}

/// Why no more messages come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadEnd {
    /// The process is gone; a running turn was cut off.
    Closed(Exit),
    /// The queue stayed full. The thread may still be working: interrupt its turn.
    TooSlow,
    /// The same thread was opened again, and the newer owner gets its messages.
    Replaced,
}

struct Pending {
    reply: oneshot::Sender<Result<Value, RpcError>>,
    /// The request opens a thread: its messages follow the reply at once, so the reader itself
    /// must put the thread in place.
    opens: Option<ThreadSlot>,
}

#[derive(Clone)]
struct ThreadSlot {
    /// Tells two owners of the same thread apart.
    owner: u64,
    queue: mpsc::Sender<Routed>,
    end: Arc<OnceLock<ThreadEnd>>,
}

#[derive(Default)]
struct State {
    pending: HashMap<i64, Pending>,
    threads: HashMap<String, ThreadSlot>,
    /// Subagent thread → the opened thread that gets its messages.
    children: HashMap<String, String>,
    /// Unanswered asks, with the opened thread they went to.
    asks: HashMap<RequestId, (String, ServerRequest)>,
    limits: BTreeMap<String, RateLimits>,
    exit: Option<Exit>,
}

impl State {
    fn take_asks(&mut self, thread_id: &str) -> Vec<RequestId> {
        (self.asks)
            .extract_if(|_, (to, _)| to == thread_id)
            .map(|(id, _)| id)
            .collect()
    }
}

struct Shared {
    limits: Limits,
    outgoing: mpsc::Sender<String>,
    next: AtomicI64,
    owners: AtomicU64,
    state: Mutex<State>,
    windows: watch::Sender<Vec<LimitWindow>>,
    kill: tokio::sync::Notify,
}

pub struct Connection {
    shared: Arc<Shared>,
    /// Dropped: the supervisor ends the process.
    stop: oneshot::Sender<()>,
    supervisor: JoinHandle<()>,
}

impl Connection {
    /// Starts the process and shakes hands.
    pub async fn open(launch: &Launch, limits: Limits) -> Result<Self, Error> {
        let mut child = (launch.app_server().spawn())
            .map_err(|e| Error::Spawn(format!("{}: {e}", launch.bin.display())))?;
        let group = KillGroup(child.id());
        let (stdin, stdout, stderr) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
            return Err(Error::Spawn("no pipes".into()));
        };
        let (outgoing, lines) = mpsc::channel(OUTGOING_QUEUE);
        let shared = Arc::new(Shared {
            limits,
            outgoing,
            next: AtomicI64::new(1),
            owners: AtomicU64::new(1),
            state: Mutex::default(),
            windows: watch::Sender::new(Vec::new()),
            kill: tokio::sync::Notify::new(),
        });
        let (stop, stopped) = oneshot::channel();
        let supervisor = tokio::spawn(supervise(
            Process {
                child,
                group,
                writer: tokio::spawn(write_lines(stdin, lines)),
                reader: tokio::spawn(read_lines(stdout, shared.clone())),
                stderr: tokio::spawn(read_tail(stderr)),
            },
            shared.clone(),
            stopped,
        ));
        let connection = Self {
            shared,
            stop,
            supervisor,
        };
        // `experimentalApi`: background terminals and `excludeTurns` are only there with it.
        let client = json!({
            "clientInfo": { "name": "clerse", "title": "Clerse", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        });
        connection.request("initialize", client).await?;
        connection
            .shared
            .send(json!({ "method": "initialized" }))
            .await?;
        Ok(connection)
    }

    /// Ends the process: closes its stdin, then kills what is left after [`Limits::stop`].
    pub async fn close(self) {
        drop(self.stop);
        let _ = self.supervisor.await;
    }

    /// Kills the process at once. Every thread of it ends, so only when it ignores a stop.
    pub fn kill(&self) {
        self.shared.kill.notify_one();
    }

    /// Opens a thread. Its messages, and those of its subagents, go to the returned
    /// [`ThreadEvents`] from the first one on.
    pub async fn open_thread(
        &self,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<(Opened, ThreadEvents), Error> {
        let (method, params) = open.request(options);
        let (queue, messages) = mpsc::channel(self.shared.limits.queue.max(1));
        let slot = ThreadSlot {
            owner: self.shared.owners.fetch_add(1, Ordering::Relaxed),
            queue,
            end: Arc::default(),
        };
        let mut events = ThreadEvents {
            thread_id: String::new(),
            owner: slot.owner,
            messages,
            end: slot.end.clone(),
            shared: self.shared.clone(),
        };
        let reply = (self.shared)
            .call(method, params, Some(slot), self.shared.limits.open)
            .await?;
        let opened = Opened::parse(&reply).ok_or(Error::BadReply { method })?;
        events.thread_id = opened.thread_id.clone();
        Ok((opened, events))
    }

    /// Lets Codex unload a thread nobody uses; it stays saved.
    pub async fn unload_thread(&self, thread_id: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread_id });
        self.request("thread/unsubscribe", params).await.map(drop)
    }

    /// Sends a user message; returns the turn's id.
    pub async fn start_turn(&self, turn: &TurnStart) -> Result<String, Error> {
        let method = "turn/start";
        let reply = self.request(method, turn.params()).await?;
        let id = reply["turn"]["id"].as_str();
        id.map(str::to_owned).ok_or(Error::BadReply { method })
    }

    /// Adds a message to the running turn. Refused if `turn_id` is not running any more.
    pub async fn steer(&self, thread: &str, turn_id: &str, input: &[Input]) -> Result<(), Error> {
        let params = json!({ "threadId": thread, "expectedTurnId": turn_id, "input": input });
        self.request("turn/steer", params).await.map(drop)
    }

    /// Stops a turn. It ends with its own `TurnCompleted`; commands it was running live on (see
    /// [`Self::stop_terminals`]).
    pub async fn interrupt(&self, thread: &str, turn_id: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread, "turnId": turn_id });
        let limit = self.shared.limits.stop;
        (self
            .shared
            .call("turn/interrupt", params, None, limit)
            .await)
            .map(drop)
    }

    /// Ends background terminals by their `processId`. Only if Codex cannot end single ones, all
    /// of the thread's: a stopped turn must not go on working.
    pub async fn stop_terminals(&self, thread: &str, terminals: &[String]) -> Result<(), Error> {
        for id in terminals {
            let params = json!({ "threadId": thread, "processId": id });
            match (self.request("thread/backgroundTerminals/terminate", params)).await {
                // `terminated: false`: it has ended by itself.
                Ok(_) => {}
                Err(Error::Refused { .. }) => {
                    let params = json!({ "threadId": thread });
                    let method = "thread/backgroundTerminals/clean";
                    return self.request(method, params).await.map(drop);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Compacts the conversation, as a turn of its own.
    pub async fn compact(&self, thread: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread });
        self.request("thread/compact/start", params).await.map(drop)
    }

    /// Answers an ask of a thread.
    pub async fn answer(&self, id: &RequestId, answer: &Answer) -> Result<(), Error> {
        let result = {
            let mut state = self.shared.state();
            if let Some(exit) = &state.exit {
                return Err(Error::Closed(exit.clone()));
            }
            let (_, request) = state.asks.get(id).ok_or(Error::AskGone)?;
            let result = request.result(answer).ok_or(Error::WrongAnswer)?;
            state.asks.remove(id);
            result
        };
        (self.shared)
            .send(json!({ "id": id, "result": result }))
            .await
    }

    /// The models the account can use, without the hidden ones.
    pub async fn models(&self) -> Result<Vec<Model>, Error> {
        let mut models = Vec::new();
        let mut cursor = Value::Null;
        for _ in 0..MAX_PAGES {
            let mut page = self
                .request("model/list", json!({ "cursor": cursor }))
                .await?;
            if let Value::Array(entries) = page["data"].take() {
                let entries = entries
                    .into_iter()
                    .filter_map(|m| Model::deserialize(m).ok());
                models.extend(entries.filter(|m| !m.hidden));
            }
            cursor = page["nextCursor"].take();
            if cursor.is_null() {
                break;
            }
        }
        Ok(models)
    }

    /// Asks for the account's usage; the answer also arrives at [`Self::limits`].
    pub async fn read_limits(&self) -> Result<Vec<LimitWindow>, Error> {
        let mut reply = self.request("account/rateLimits/read", Value::Null).await?;
        let mut all = vec![reply["rateLimits"].take()];
        if let Value::Object(by_id) = reply["rateLimitsByLimitId"].take() {
            all.extend(by_id.into_iter().map(|(_, limits)| limits));
        }
        for limits in all {
            if let Ok(limits) = RateLimits::deserialize(limits) {
                self.shared.merge_limits(limits);
            }
        }
        Ok(self.shared.windows.borrow().clone())
    }

    /// The account's usage windows, kept up to date by Codex during turns. Empty: not known yet.
    pub fn limits(&self) -> watch::Receiver<Vec<LimitWindow>> {
        self.shared.windows.subscribe()
    }

    async fn request(&self, method: &'static str, params: Value) -> Result<Value, Error> {
        let limit = self.shared.limits.request;
        self.shared.call(method, params, None, limit).await
    }
}

/// The messages of one opened thread. Dropping it gives the thread up: asks still open are
/// refused, and later messages are thrown away.
pub struct ThreadEvents {
    thread_id: String,
    owner: u64,
    messages: mpsc::Receiver<Routed>,
    end: Arc<OnceLock<ThreadEnd>>,
    shared: Arc<Shared>,
}

impl ThreadEvents {
    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    /// The next message; after the last one, why there are no more. Cancel safe.
    pub async fn next(&mut self) -> Result<Routed, ThreadEnd> {
        match self.messages.recv().await {
            Some(message) => Ok(message),
            // Set before the queue is let go of, always.
            None => Err(self.end.get().cloned().unwrap_or(ThreadEnd::Replaced)),
        }
    }
}

impl Drop for ThreadEvents {
    fn drop(&mut self) {
        self.shared.forget_thread(self.owner);
    }
}

/// Forgets a request whose caller is gone (time limit, or dropped).
struct Waiting<'a>(&'a Shared, i64);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.state().pending.remove(&self.1);
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn closed(&self) -> Error {
        let exit = self.state().exit.clone();
        Error::Closed(exit.unwrap_or_else(|| Exit {
            status: "its input closed".into(),
            stderr_tail: String::new(),
            asked: false,
        }))
    }

    async fn send(&self, message: Value) -> Result<(), Error> {
        let sent = self.outgoing.send(line(&message));
        match timeout(self.limits.request, sent).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => Err(self.closed()),
            Err(_) => Err(Error::TimedOut {
                method: "a message",
            }),
        }
    }

    async fn call(
        &self,
        method: &'static str,
        params: Value,
        opens: Option<ThreadSlot>,
        limit: Duration,
    ) -> Result<Value, Error> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, replied) = oneshot::channel();
        {
            let mut state = self.state();
            if let Some(exit) = &state.exit {
                return Err(Error::Closed(exit.clone()));
            }
            state.pending.insert(id, Pending { reply, opens });
        }
        let _waiting = Waiting(self, id);
        let mut message = json!({ "id": id, "method": method });
        if !params.is_null() {
            message["params"] = params;
        }
        let answered = async {
            let sent = self.outgoing.send(line(&message)).await;
            // A writer that is gone means the process is going: the exit drops `reply`.
            drop(sent);
            replied.await
        };
        match timeout(limit, answered).await {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(error))) => Err(Error::Refused { method, error }),
            Ok(Err(_)) => Err(self.closed()),
            Err(_) => Err(Error::TimedOut { method }),
        }
    }

    /// Everything the reader does with one line.
    async fn receive(&self, bytes: &[u8]) {
        match parse_line(bytes) {
            Incoming::Reply { id, result } => self.replied(&id, result),
            Incoming::Request { id, request } => match request.thread_id().map(str::to_owned) {
                Some(thread_id) => self.route(thread_id, Message::Ask(id, request)).await,
                None => {
                    if let ServerRequest::Unsupported { method } = &request {
                        eprintln!("clerse-daemon: warn: codex: refused its request {method}");
                    }
                    self.refuse(id, NOT_SERVED, "not supported by this client");
                }
            },
            Incoming::Event { thread_id, event } => {
                self.route(thread_id, Message::Event(event)).await;
            }
            Incoming::RateLimits(limits) => self.merge_limits(limits),
            Incoming::Ignored => {}
        }
    }

    fn replied(&self, id: &RequestId, result: Result<Value, RpcError>) {
        let RequestId::Number(id) = id else { return };
        let mut state = self.state();
        // Unknown: its caller gave up.
        let Some(pending) = state.pending.remove(id) else {
            return;
        };
        let mut gone = Vec::new();
        if let (Some(slot), Ok(result)) = (pending.opens, &result)
            && let Some(thread_id) = result["thread"]["id"].as_str()
            && let Some(old) = state.threads.insert(thread_id.to_owned(), slot)
        {
            let _ = old.end.set(ThreadEnd::Replaced);
            gone = state.take_asks(thread_id);
        }
        drop(state);
        self.refuse_unowned(gone);
        let _ = pending.reply.send(result);
    }

    /// Puts a message in the queue of the thread it belongs to.
    async fn route(&self, thread_id: String, message: Message) {
        let ask = match &message {
            Message::Ask(id, _) => Some(id.clone()),
            Message::Event(_) => None,
        };
        let slot = {
            let mut state = self.state();
            let owner = match state.threads.contains_key(&thread_id) {
                true => Some(thread_id.clone()),
                false => state.children.get(&thread_id).cloned(),
            };
            let slot = owner.and_then(|o| Some((state.threads.get(&o)?.clone(), o)));
            if let Some((_, owner)) = &slot {
                match &message {
                    Message::Ask(id, request) => {
                        let entry = (owner.clone(), request.clone());
                        state.asks.insert(id.clone(), entry);
                    }
                    Message::Event(ThreadEvent::RequestResolved(id)) => {
                        state.asks.remove(id);
                    }
                    // A subagent's own thread is only ever named here (recorded).
                    Message::Event(
                        ThreadEvent::ItemStarted(item) | ThreadEvent::ItemCompleted(item),
                    ) => {
                        if let Item::SubAgentActivity {
                            kind: AgentActivity::Started,
                            agent_thread_id: child,
                            ..
                        } = item
                            && !state.threads.contains_key(child)
                        {
                            state.children.insert(child.clone(), owner.clone());
                        }
                    }
                    Message::Event(_) => {}
                }
            }
            slot
        };
        let Some((slot, _)) = slot else {
            if let Some(id) = ask {
                self.refuse_unowned(vec![id]);
            }
            return;
        };
        let routed = Routed { thread_id, message };
        match slot.queue.send_timeout(routed, self.limits.stall).await {
            Ok(()) => {}
            // Its owner is gone, and gave the thread up (`ThreadEvents::drop`), asks included;
            // unless this ask came in between.
            Err(mpsc::error::SendTimeoutError::Closed(_)) => self.forget_thread(slot.owner),
            Err(mpsc::error::SendTimeoutError::Timeout(_)) => {
                eprintln!("clerse-daemon: warn: codex: a chat stopped reading its thread");
                let _ = slot.end.set(ThreadEnd::TooSlow);
                self.forget_thread(slot.owner);
            }
        }
    }

    /// Takes a thread from its owner and refuses what still waits for them.
    fn forget_thread(&self, owner: u64) {
        let mut state = self.state();
        let Some(thread_id) = (state.threads.iter())
            .find(|(_, slot)| slot.owner == owner)
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        state.threads.remove(&thread_id);
        state.children.retain(|_, parent| *parent != thread_id);
        let gone = state.take_asks(&thread_id);
        drop(state);
        self.refuse_unowned(gone);
    }

    fn refuse_unowned(&self, asks: Vec<RequestId>) {
        for id in asks {
            self.refuse(id, NOBODY_THERE, "no chat has this thread open");
        }
    }

    /// Answers with an error: Codex goes on without what it asked for.
    fn refuse(&self, id: RequestId, code: i64, why: &str) {
        let error = json!({ "id": id, "error": { "code": code, "message": why } });
        // Never waits: the reader calls this. Full means Codex has stopped reading.
        if self.outgoing.try_send(line(&error)).is_err() {
            eprintln!("clerse-daemon: warn: codex: could not refuse a request");
        }
    }

    fn merge_limits(&self, new: RateLimits) {
        let mut state = self.state();
        let id = new.limit_id.clone().unwrap_or(DEFAULT_LIMIT.into());
        let kept = state.limits.entry(id).or_default();
        // An update leaves out what it does not know; that does not mean it is gone.
        *kept = RateLimits {
            limit_id: new.limit_id.or(kept.limit_id.take()),
            limit_name: new.limit_name.or(kept.limit_name.take()),
            primary: new.primary.or(kept.primary.take()),
            secondary: new.secondary.or(kept.secondary.take()),
        };
        let windows: Vec<_> = state.limits.values().flat_map(limit_windows).collect();
        // Comes after every request to the model, mostly unchanged.
        self.windows.send_if_modified(|now| {
            let changed = *now != windows;
            *now = windows;
            changed
        });
    }

    /// Tells everyone who waits that the process is gone.
    fn finish(&self, exit: Exit) {
        let mut state = self.state();
        for slot in state.threads.values() {
            let _ = slot.end.set(ThreadEnd::Closed(exit.clone()));
        }
        let limits = std::mem::take(&mut state.limits);
        // Dropping the rest wakes the waiting: `exit` must be there first, so under one lock.
        *state = State {
            limits,
            exit: Some(exit),
            ..State::default()
        };
    }
}

fn line(message: &Value) -> String {
    let mut line = message.to_string();
    line.push('\n');
    line
}

struct Process {
    child: Child,
    group: KillGroup,
    writer: JoinHandle<()>,
    reader: JoinHandle<()>,
    stderr: JoinHandle<String>,
}

/// Waits for the process to end, or makes it; then tells the threads.
async fn supervise(process: Process, shared: Arc<Shared>, mut stop: oneshot::Receiver<()>) {
    let Process {
        mut child,
        mut group,
        writer,
        mut reader,
        stderr,
    } = process;
    let limit = shared.limits.stop;
    let mut asked = false;
    let mut read_all = false;
    tokio::select! {
        _ = child.wait() => {}
        // Its output closed: it is ending, or useless.
        _ = &mut reader => read_all = true,
        _ = shared.kill.notified() => {
            asked = true;
            group.kill();
        }
        _ = &mut stop => asked = true,
    }
    // Closes its stdin, which is how it is asked to end.
    writer.abort();
    tokio::select! {
        _ = timeout(limit, child.wait()) => {}
        _ = shared.kill.notified() => {}
    }
    // Its helpers too, and itself if it is still there. After this the id may be reused.
    group.kill();
    group.0 = None;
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
    shared.finish(Exit {
        status,
        stderr_tail,
        asked,
    });
}

async fn write_lines(mut stdin: ChildStdin, mut lines: mpsc::Receiver<String>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return; // it is ending; the supervisor sees that
        }
    }
}

async fn read_lines(stdout: ChildStdout, shared: Arc<Shared>) {
    let mut stdout = BufReader::with_capacity(64 * 1024, stdout);
    let mut line = Vec::new();
    loop {
        match read_line(&mut stdout, &mut line, MAX_LINE_BYTES).await {
            Ok(Line::Whole) => shared.receive(&line).await,
            Ok(Line::TooLong) => eprintln!("clerse-daemon: warn: codex: skipped a huge line"),
            Ok(Line::End) | Err(_) => return,
        }
        // One long line must not keep its memory for good.
        if line.capacity() > 1024 * 1024 {
            line = Vec::new();
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Line {
    Whole,
    TooLong,
    End,
}

/// Reads one line into `line`, without its end. A line over `max` bytes is read to its end and
/// thrown away.
async fn read_line(
    from: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<Line> {
    line.clear();
    let mut too_long = false;
    loop {
        let bytes = from.fill_buf().await?;
        let end = bytes.iter().position(|b| *b == b'\n');
        let part = &bytes[..end.unwrap_or(bytes.len())];
        let (used, last) = (part.len() + usize::from(end.is_some()), bytes.is_empty());
        too_long |= line.len() + part.len() > max;
        if !too_long {
            line.extend_from_slice(part);
        }
        from.consume(used);
        if last && line.is_empty() && !too_long {
            return Ok(Line::End);
        }
        if last || end.is_some() {
            return Ok(if too_long { Line::TooLong } else { Line::Whole });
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

    #[tokio::test]
    async fn lines_are_split_and_a_huge_one_is_skipped() {
        let mut from = BufReader::with_capacity(3, &b"abcd\n\n0123456789\nef"[..]);
        let mut line = Vec::new();
        let mut seen = Vec::new();
        loop {
            let read = read_line(&mut from, &mut line, 5).await.unwrap();
            let text = String::from_utf8(line.clone()).unwrap();
            match read {
                Line::Whole => seen.push(text),
                Line::TooLong => seen.push("skipped".into()),
                Line::End => break,
            }
        }
        assert_eq!(seen, ["abcd", "", "skipped", "ef"]);
    }
}
