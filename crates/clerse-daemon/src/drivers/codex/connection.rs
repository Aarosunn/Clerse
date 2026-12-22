//! One `codex app-server` process and its threads.
//!
//! Three tasks own the pipes: the writer (stdin), the reader (stdout: matches replies to requests
//! and hands each thread its messages) and the supervisor (the process itself). A
//! [`Connection`] is the handle; dropping it ends the process.
//!
//! Limits: every request has a time limit. Every queue is bounded, except the one for refusals
//! (one short line for each request of Codex). A thread whose owner reads too slowly holds the
//! reader back for [`Limits::stall`] in all, then loses its place ([`ThreadEnd::TooSlow`]), so one
//! stuck chat cannot freeze the others.
//!
//! No request of Codex is ever approved here. What a chat must decide goes to its
//! [`ThreadEvents`] under a number of our own ([`AskNumber`]); what nobody can decide (no chat has
//! the thread, the turn is over, we cannot read it or do not serve the method) is answered with an
//! error, which we expect Codex to take as a refusal.
//!
//! Codex stops a turn, not its commands. The reader keeps the commands of each running turn, and
//! ends them when it sees that the turn was interrupted: nobody has to read events for that. The
//! chat is told which ones may run on ([`Message::StillRunning`]).

use super::command::Launch;
use super::translate::{DEFAULT_LIMIT, LimitWindow, limit_windows};
use super::wire::{
    Answer, Incoming, Input, Item, Model, Open, Opened, RateLimits, RequestId, RpcError,
    ServerRequest, Status, ThreadEvent, ThreadOptions, Turn, TurnStart, parse_line, parse_unread,
    same_turn,
};
use crate::drivers::claude::{KillGroup, STDERR_TAIL_BYTES};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin};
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
const REFUSED: i64 = -32600;

#[derive(Debug, Clone)]
pub struct Limits {
    /// For a request, from being queued to its reply.
    pub request: Duration,
    /// For opening a thread, which can load a long conversation and start MCP servers.
    pub open: Duration,
    /// For stopping a turn or the process, before harder means.
    pub stop: Duration,
    /// How long a thread's full queue may hold back the others, in all, until its owner has caught
    /// up by half a queue. All threads together: see [`Patience`]. Well below `stop`: a reply to
    /// an interrupt waits behind it.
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
            stall: Duration::from_secs(1),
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
    /// Codex waits for [`Connection::answer`] with this number.
    Ask(AskNumber, ServerRequest),
    /// The ask needs no answer any more. Also follows our own answer.
    AskGone(AskNumber),
    /// The turn was stopped, but these commands of it (item ids) could not be ended.
    StillRunning(Vec<String>),
}

/// Our own number of an ask, never used twice while the daemon runs. Codex's ids start at 0 in
/// every process, so an old card could otherwise answer another chat's ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AskNumber(u64);

impl AskNumber {
    pub(super) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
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
    /// Microseconds it has held the reader back. Only the reader uses it.
    stalled: Arc<AtomicU64>,
}

/// A request of Codex that a chat was asked about.
struct OpenAsk {
    id: RequestId,
    /// The thread it came from: `root` or a subagent of it.
    from: String,
    /// The opened thread it went to.
    root: String,
    request: ServerRequest,
    /// Kept until Codex confirms, to tell the chat which ask that was.
    answered: bool,
}

#[derive(Default)]
struct RunningTurn {
    /// Empty: a command came before the turn's start.
    id: String,
    commands: Vec<RunningCommand>,
    /// We asked Codex to stop it.
    stopped: bool,
}

struct RunningCommand {
    item_id: String,
    /// Codex's `processId`. A command that needed an ask starts without one, and never gets one
    /// before its end (recorded).
    terminal: Option<String>,
}

#[derive(Default)]
struct State {
    pending: HashMap<i64, Pending>,
    threads: HashMap<String, ThreadSlot>,
    /// Subagent thread → the thread a chat opens to get its messages. Kept when the chat closes:
    /// the subagent works on, and the chat may come back.
    children: HashMap<String, String>,
    asks: HashMap<AskNumber, OpenAsk>,
    /// By thread, whether or not a chat has it open.
    turns: HashMap<String, RunningTurn>,
    /// Commands (thread, item) of stopped turns that did not report their end yet.
    stopping: HashSet<(String, String)>,
    limits: BTreeMap<String, RateLimits>,
    exit: Option<Exit>,
}

impl State {
    /// Forgets asks; returns those that still need an answer.
    fn take_asks(&mut self, which: impl Fn(&OpenAsk) -> bool) -> Vec<RequestId> {
        (self.asks)
            .extract_if(|_, ask| which(ask))
            .filter(|(_, ask)| !ask.answered)
            .map(|(_, ask)| ask.id)
            .collect()
    }

    /// The thread whose owner gets the messages of `thread_id`.
    fn root(&self, thread_id: &str) -> String {
        let parent = match self.threads.contains_key(thread_id) {
            true => None,
            false => self.children.get(thread_id),
        };
        parent.map_or(thread_id, String::as_str).to_owned()
    }

    /// A subagent's own thread is only ever named in its parent's messages (recorded), and after a
    /// restart maybe only when the parent writes to it.
    fn note_child(&mut self, root: &str, event: &ThreadEvent) {
        if let ThreadEvent::ItemStarted(item) | ThreadEvent::ItemCompleted(item) = event
            && let Item::SubAgentActivity {
                agent_thread_id: child,
                ..
            } = item
            && child != root
            && !self.threads.contains_key(child)
        {
            self.children.insert(child.clone(), root.to_owned());
        }
    }

    /// Keeps the turns and their commands. Returns the asks that a new turn leaves without an
    /// answer. The translator goes by the same rules (`turn_start`).
    fn note(&mut self, thread_id: &str, event: &ThreadEvent) -> Vec<RequestId> {
        match event {
            ThreadEvent::TurnStarted { turn_id } => {
                let turn = self.turns.entry(thread_id.to_owned()).or_default();
                if !same_turn(&turn.id, turn_id) {
                    // The end of the turn before was lost. Its commands are not this one's.
                    *turn = RunningTurn {
                        id: turn_id.clone(),
                        ..RunningTurn::default()
                    };
                    return self.take_asks(|ask| ask.from == thread_id);
                }
                if !turn_id.is_empty() {
                    turn.id = turn_id.clone();
                }
            }
            ThreadEvent::ItemStarted(Item::CommandExecution { id, process_id, .. }) => {
                let turn = self.turns.entry(thread_id.to_owned()).or_default();
                turn.commands.retain(|c| c.item_id != *id);
                turn.commands.push(RunningCommand {
                    item_id: id.clone(),
                    terminal: process_id.clone(),
                });
            }
            ThreadEvent::ItemCompleted(Item::CommandExecution { id, .. }) => {
                self.stopping.remove(&(thread_id.to_owned(), id.clone()));
                if let Some(turn) = self.turns.get_mut(thread_id) {
                    turn.commands.retain(|c| c.item_id != *id);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Is `end` the end of the running turn, unreadable, after we asked for a stop?
    fn was_stopped(&self, thread_id: &str, end: &Turn) -> bool {
        let running = self.turns.get(thread_id);
        end.status == Status::Unknown && running.is_some_and(|now| now.stopped && end.ends(&now.id))
    }

    /// The commands the turn leaves running, and its asks without an answer. `None`: it is not the
    /// end of the running turn.
    fn end_turn(
        &mut self,
        thread_id: &str,
        end: &Turn,
    ) -> Option<(Vec<RunningCommand>, Vec<RequestId>)> {
        if (self.turns.get(thread_id)).is_some_and(|now| !end.ends(&now.id)) {
            return None;
        }
        let turn = self.turns.remove(thread_id);
        let asks = self.take_asks(|ask| ask.from == thread_id);
        Some((turn.map(|t| t.commands).unwrap_or_default(), asks))
    }
}

/// How long full queues may still hold the reader back, over all threads: several stuck chats, one
/// after the other, must not freeze the others either. At most two [`Limits::stall`] at once; a
/// quarter of the time that passes is won back. So of any `t` it takes at most `2 * stall + t / 4`,
/// which leaves room for a reply within [`Limits::stop`].
struct Patience {
    left: Duration,
    at: Instant,
}

impl Patience {
    fn new(stall: Duration) -> Self {
        Self {
            left: stall * 2,
            at: Instant::now(),
        }
    }

    fn left(&mut self, stall: Duration, now: Instant) -> Duration {
        let passed = now.saturating_duration_since(self.at);
        self.left = (self.left + passed / 4).min(stall * 2);
        self.at = now;
        self.left
    }

    /// The reader was held back for `waited`, until `now`.
    fn spend(&mut self, waited: Duration, now: Instant) {
        self.left = self.left.saturating_sub(waited);
        self.at = now;
    }
}

struct Shared {
    limits: Limits,
    /// Only the reader uses it.
    patience: Mutex<Patience>,
    outgoing: mpsc::Sender<String>,
    /// Beside `outgoing`, because the reader must never wait to refuse, and no refusal may be lost.
    refusals: mpsc::UnboundedSender<String>,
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
        let (refusals, refused) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared::new(limits, outgoing, refusals));
        let (stop, stopped) = oneshot::channel();
        let supervisor = tokio::spawn(supervise(
            Process {
                child,
                group,
                writer: tokio::spawn(write_lines(stdin, lines, refused)),
                reader: tokio::spawn(read_lines(stdout, MAX_LINE_BYTES, shared.clone())),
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
            stalled: Arc::default(),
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

    /// Stops a turn. It ends with its own `TurnCompleted`; the commands it started and that still
    /// run are ended after that, whether or not anybody reads the thread.
    pub async fn interrupt(&self, thread: &str, turn_id: &str) -> Result<(), Error> {
        if let Some(turn) = self.shared.state().turns.get_mut(thread) {
            turn.stopped |= same_turn(&turn.id, turn_id);
        }
        let params = json!({ "threadId": thread, "turnId": turn_id });
        let limit = self.shared.limits.stop;
        (self
            .shared
            .call("turn/interrupt", params, None, limit)
            .await)
            .map(drop)
    }

    /// Compacts the conversation, as a turn of its own.
    pub async fn compact(&self, thread: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread });
        self.request("thread/compact/start", params).await.map(drop)
    }

    /// Answers an ask that came to the opened thread `thread`. After an error other than
    /// [`Error::AskGone`] and [`Error::Closed`] the ask is still open. Cancel safe.
    ///
    /// It cannot tell whether the user saw what an edit changes: call `Session::answer`.
    pub(super) async fn answer(
        &self,
        thread: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<(), Error> {
        // The place in the queue first: from here on nothing can fail between taking the ask and
        // sending its answer.
        let place = self.shared.place().await?;
        let mut state = self.shared.state();
        if let Some(exit) = &state.exit {
            return Err(Error::Closed(exit.clone()));
        }
        let open = (state.asks.get_mut(&ask))
            .filter(|open| open.root == thread && !open.answered)
            .ok_or(Error::AskGone)?;
        let result = open.request.result(answer).ok_or(Error::WrongAnswer)?;
        open.answered = true;
        place.send(line(&json!({ "id": open.id, "result": result })));
        Ok(())
    }

    /// The models the account can use, without the hidden ones.
    pub async fn models(&self) -> Result<Vec<Model>, Error> {
        let entries = self.shared.list("model/list", json!({})).await?;
        let models = entries
            .into_iter()
            .filter_map(|m| Model::deserialize(m).ok());
        Ok(models.filter(|m| !m.hidden).collect())
    }

    /// Asks for the account's usage; the answer also arrives at [`Self::limits`].
    pub async fn read_limits(&self) -> Result<Vec<LimitWindow>, Error> {
        let mut reply = self.request("account/rateLimits/read", Value::Null).await?;
        let mut all = vec![take(&mut reply, "rateLimits")];
        if let Value::Object(by_id) = take(&mut reply, "rateLimitsByLimitId") {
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
        self.shared.request(method, params).await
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
    fn new(
        limits: Limits,
        outgoing: mpsc::Sender<String>,
        refusals: mpsc::UnboundedSender<String>,
    ) -> Self {
        Self {
            patience: Mutex::new(Patience::new(limits.stall)),
            limits,
            outgoing,
            refusals,
            next: AtomicI64::new(1),
            owners: AtomicU64::new(1),
            state: Mutex::default(),
            windows: watch::Sender::new(Vec::new()),
            kill: tokio::sync::Notify::new(),
        }
    }

    fn patience(&self) -> MutexGuard<'_, Patience> {
        self.patience.lock().unwrap_or_else(|e| e.into_inner())
    }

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

    /// Waits for a place in the queue to Codex.
    async fn place(&self) -> Result<mpsc::Permit<'_, String>, Error> {
        match timeout(self.limits.request, self.outgoing.reserve()).await {
            Ok(Ok(place)) => Ok(place),
            Ok(Err(_)) => Err(self.closed()),
            Err(_) => Err(Error::TimedOut {
                method: "a message",
            }),
        }
    }

    async fn send(&self, message: Value) -> Result<(), Error> {
        self.place().await?.send(line(&message));
        Ok(())
    }

    async fn request(&self, method: &'static str, params: Value) -> Result<Value, Error> {
        self.call(method, params, None, self.limits.request).await
    }

    /// All entries of a list that comes in pages.
    async fn list(&self, method: &'static str, mut params: Value) -> Result<Vec<Value>, Error> {
        let mut all = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut page = self.request(method, params.clone()).await?;
            if let Value::Array(entries) = take(&mut page, "data") {
                all.extend(entries);
            }
            params["cursor"] = take(&mut page, "nextCursor");
            if params["cursor"].is_null() {
                break;
            }
        }
        Ok(all)
    }

    /// Ends what an interrupted turn left running, and nothing else. Tells the chat what may run
    /// on: it has already heard that the turn is stopped.
    async fn end_commands(&self, thread: String, commands: Vec<RunningCommand>) {
        let ended = self.end_each(&thread, &commands).await;
        let (left, slot) = {
            let mut state = self.state();
            let mut left = Vec::new();
            for RunningCommand { item_id, .. } in commands {
                // Gone from here: it reported its own end meanwhile, or the process is gone.
                let open = state.stopping.remove(&(thread.clone(), item_id.clone()));
                if open && !ended.contains(&item_id) {
                    left.push(item_id);
                }
            }
            (left, state.threads.get(&state.root(&thread)).cloned())
        };
        if left.is_empty() {
            return;
        }
        eprintln!("clerse-daemon: warn: codex: stopped commands may run on: {left:?}");
        if let Some(slot) = slot {
            let routed = Routed {
                thread_id: thread,
                message: Message::StillRunning(left),
            };
            // Not the reader: this may wait, and holds nobody back. A chat that does not read for
            // so long loses its place anyway.
            let _ = slot.queue.send_timeout(routed, self.limits.request).await;
        }
    }

    /// Returns the items of the commands that are over for sure. One failure does not keep the
    /// others alive.
    async fn end_each(&self, thread: &str, commands: &[RunningCommand]) -> Vec<String> {
        let mut named = Vec::new();
        let mut unnamed = Vec::new();
        for RunningCommand { item_id, terminal } in commands {
            match terminal {
                Some(terminal) => named.push((item_id.clone(), terminal.clone())),
                None => unnamed.push(item_id),
            }
        }
        let failed = |e: Error| eprintln!("clerse-daemon: warn: codex: ending a command: {e}");
        if !unnamed.is_empty() {
            let method = "thread/backgroundTerminals/list";
            match self.list(method, json!({ "threadId": thread })).await {
                Ok(listed) => named.extend(listed.iter().filter_map(|t| {
                    let item = unnamed.iter().find(|id| t["itemId"] == ***id)?;
                    Some((item.to_string(), t["processId"].as_str()?.to_owned()))
                })),
                Err(e) if not_served(&e) => return self.end_all_commands(thread, commands).await,
                Err(e) => failed(e),
            }
        }
        let mut ended = Vec::new();
        for (item, terminal) in named {
            let params = json!({ "threadId": thread, "processId": terminal });
            match (self.request("thread/backgroundTerminals/terminate", params)).await {
                // `false`: it was not there. If it has ended by itself, it says so.
                Ok(reply) if reply["terminated"] == true => ended.push(item),
                Ok(_) => {}
                Err(e) if not_served(&e) => return self.end_all_commands(thread, commands).await,
                Err(e) => failed(e),
            }
        }
        ended
    }

    /// Only for a Codex that cannot end single commands: a stopped turn must not go on working,
    /// even if the thread's older commands end with it.
    async fn end_all_commands(&self, thread: &str, commands: &[RunningCommand]) -> Vec<String> {
        let params = json!({ "threadId": thread });
        match self
            .request("thread/backgroundTerminals/clean", params)
            .await
        {
            Ok(_) => commands.iter().map(|c| c.item_id.clone()).collect(),
            Err(e) => {
                eprintln!("clerse-daemon: warn: codex: ending all commands: {e}");
                Vec::new()
            }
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
    async fn receive(self: &Arc<Self>, bytes: &[u8]) {
        self.take_in(parse_line(bytes)).await;
    }

    async fn take_in(self: &Arc<Self>, incoming: Incoming) {
        match incoming {
            Incoming::Reply { id, result } => self.replied(&id, result),
            Incoming::Request { id, request } => match request.thread_id().map(str::to_owned) {
                Some(thread_id) => self.asked(id, thread_id, request).await,
                None => {
                    if let ServerRequest::Unsupported { method } = &request {
                        eprintln!("clerse-daemon: warn: codex: refused its request {method}");
                    }
                    self.refuse(id, NOT_SERVED, "not supported by this client");
                }
            },
            Incoming::Event { thread_id, event } => self.happened(thread_id, event).await,
            Incoming::RateLimits(limits) => self.merge_limits(limits),
            Incoming::Unreadable(id) => self.refuse_unread(id),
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
            gone = state.take_asks(|ask| ask.root == thread_id);
        }
        drop(state);
        self.refuse_unowned(gone);
        let _ = pending.reply.send(result);
    }

    async fn asked(&self, id: RequestId, from: String, request: ServerRequest) {
        let ask = AskNumber::next();
        let slot = {
            let mut state = self.state();
            let root = state.root(&from);
            let slot = state.threads.get(&root).cloned();
            if slot.is_some() {
                let open = OpenAsk {
                    id: id.clone(),
                    from: from.clone(),
                    root,
                    request: request.clone(),
                    answered: false,
                };
                state.asks.insert(ask, open);
            }
            slot
        };
        match slot {
            Some(slot) => self.deliver(slot, from, Message::Ask(ask, request)).await,
            None => self.refuse_unowned(vec![id]),
        }
    }

    async fn happened(self: &Arc<Self>, thread_id: String, mut event: ThreadEvent) {
        let mut asks;
        let (slot, message) = {
            let mut state = self.state();
            let root = state.root(&thread_id);
            state.note_child(&root, &event);
            asks = state.note(&thread_id, &event);
            if let ThreadEvent::TurnCompleted(turn) = &mut event {
                if turn.id.is_empty() {
                    eprintln!("clerse-daemon: warn: codex: the end of a turn cannot be read");
                }
                if state.was_stopped(&thread_id, turn) {
                    turn.status = Status::Interrupted;
                }
            }
            if let ThreadEvent::TurnCompleted(turn) = &event
                && let Some((commands, unanswered)) = state.end_turn(&thread_id, turn)
            {
                asks = unanswered;
                if turn.status == Status::Interrupted && !commands.is_empty() {
                    let items = commands.iter().map(|c| c.item_id.clone());
                    (state.stopping).extend(items.map(|item| (thread_id.clone(), item)));
                    let (shared, thread_id) = (self.clone(), thread_id.clone());
                    // Beside the reader, which must bring the replies.
                    tokio::spawn(async move { shared.end_commands(thread_id, commands).await });
                }
            }
            let message = match event {
                ThreadEvent::RequestResolved(id) => (state.asks)
                    .extract_if(|_, ask| ask.id == id)
                    .map(|(ask, _)| Message::AskGone(ask))
                    .next(),
                event => Some(Message::Event(event)),
            };
            (state.threads.get(&root).cloned(), message)
        };
        for id in asks {
            self.refuse(id, REFUSED, "the turn is over");
        }
        if let (Some(slot), Some(message)) = (slot, message) {
            self.deliver(slot, thread_id, message).await;
        }
    }

    /// Puts a message in the queue of its thread's owner.
    async fn deliver(&self, slot: ThreadSlot, thread_id: String, message: Message) {
        if slot.queue.capacity() * 2 >= slot.queue.max_capacity() {
            slot.stalled.store(0, Ordering::Relaxed); // it has caught up
        }
        let stalled = Duration::from_micros(slot.stalled.load(Ordering::Relaxed));
        let since = Instant::now();
        let in_all = self.patience().left(self.limits.stall, since);
        let left = self.limits.stall.saturating_sub(stalled).min(in_all);
        let routed = Routed { thread_id, message };
        let sent = slot.queue.send_timeout(routed, left).await;
        let waited = since.elapsed();
        self.patience().spend(waited, since + waited);
        match sent {
            Ok(()) => {
                let stalled = (stalled + waited).as_micros();
                let stalled = u64::try_from(stalled).unwrap_or(u64::MAX);
                slot.stalled.store(stalled, Ordering::Relaxed);
            }
            // Its owner is gone, and gave the thread up (`ThreadEvents::drop`), asks included;
            // unless this ask came in between.
            Err(mpsc::error::SendTimeoutError::Closed(_)) => self.forget_thread(slot.owner),
            Err(mpsc::error::SendTimeoutError::Timeout(_)) => {
                eprintln!("clerse-daemon: warn: codex: a chat reads its thread too slowly");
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
        let gone = state.take_asks(|ask| ask.root == thread_id);
        drop(state);
        self.refuse_unowned(gone);
    }

    fn refuse_unowned(&self, asks: Vec<RequestId>) {
        for id in asks {
            self.refuse(id, REFUSED, "no chat has this thread open");
        }
    }

    fn refuse_unread(&self, id: RequestId) {
        eprintln!("clerse-daemon: warn: codex: refused a request that cannot be read");
        self.refuse(id, REFUSED, "too long or too deep to read");
    }

    /// Answers with an error: Codex goes on without what it asked for. Never waits.
    fn refuse(&self, id: RequestId, code: i64, why: &str) {
        let error = json!({ "id": id, "error": { "code": code, "message": why } });
        // Fails only when the process is ending.
        let _ = self.refusals.send(line(&error));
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

/// Does this Codex not know the method? Any other refusal is about this one call. Codex reads the
/// whole request into a list of the methods it knows, so a new one is an "invalid request" to it.
fn not_served(error: &Error) -> bool {
    let Error::Refused { method, error } = error else {
        return false;
    };
    let unknown = || {
        error
            .message
            .contains(&format!("unknown variant `{method}`"))
    };
    error.code == NOT_SERVED || (error.code == REFUSED && unknown())
}

/// Takes a field out of a reply of any shape (`null`: it has none).
fn take(reply: &mut Value, field: &str) -> Value {
    reply.get_mut(field).map(Value::take).unwrap_or_default()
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

async fn write_lines(
    mut stdin: ChildStdin,
    mut lines: mpsc::Receiver<String>,
    mut refusals: mpsc::UnboundedReceiver<String>,
) {
    loop {
        let line = tokio::select! {
            line = lines.recv() => line,
            line = refusals.recv() => line,
        };
        let Some(line) = line else { return };
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return; // it is ending; the supervisor sees that
        }
    }
}

async fn read_lines(stdout: impl AsyncRead + Unpin, max: usize, shared: Arc<Shared>) {
    let mut stdout = BufReader::with_capacity(64 * 1024, stdout);
    let mut line = Vec::new();
    loop {
        match read_line(&mut stdout, &mut line, max).await {
            Ok(Line::Whole) => shared.receive(&line).await,
            Ok(Line::TooLong) => match parse_unread(&line) {
                Incoming::Ignored => eprintln!("clerse-daemon: warn: codex: skipped a huge line"),
                incoming => shared.take_in(incoming).await,
            },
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

/// Reads one line into `line`, without its end. Of a line over `max` bytes only the start is kept.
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
    use super::super::session::Session;
    use super::super::translate::{AskId, Event};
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

    #[tokio::test]
    async fn the_start_of_a_huge_line_is_kept_to_find_its_id() {
        let text = br#"{"method":"m","id":3,"params":{"command":"0123456789"}}"#;
        let mut from = BufReader::with_capacity(8, &text[..]);
        let mut line = Vec::new();
        let read = read_line(&mut from, &mut line, 40).await.unwrap();
        assert_eq!(read, Line::TooLong);
        let id = RequestId::Number(3);
        assert_eq!(parse_unread(&line), Incoming::Unreadable(id));
    }

    /// What Codex waits for, and the end of a turn, count also when their line is too long.
    #[tokio::test]
    async fn a_huge_line_is_not_lost_when_it_matters() {
        let mut codex = play(Limits::default(), 8);
        let mut events = codex.opens("t").await;
        codex.tells("turn/started", "t", turn("x", "")).await;
        let long = "x".repeat(500);
        let ask =
            format!(r#"{{"method":"item/x/requestApproval","id":3,"params":{{"a":"{long}"}}}}"#);
        let text =
            format!(r#"{{"method":"item/completed","params":{{"threadId":"t","a":"{long}"}}}}"#);
        let end = format!(
            r#"{{"method":"turn/completed","params":{{"threadId":"t","turn":{{"id":"x","items":["{long}"]}}}}}}"#
        );
        let lines = [ask, text, end].join("\n");
        // In small parts, as a pipe brings it.
        let (mut stdin, stdout) = tokio::io::duplex(64);
        let read = read_lines(stdout, 200, codex.connection.shared.clone());
        let write = async move { stdin.write_all(lines.as_bytes()).await.unwrap() };
        tokio::join!(read, write);
        assert_eq!(codex.refusals(), [json!(3)]);
        let started = timeout(SOON, events.next()).await.unwrap().unwrap();
        assert!(matches!(
            started.message,
            Message::Event(ThreadEvent::TurnStarted { .. })
        ));
        let ended = timeout(SOON, events.next()).await.unwrap().unwrap();
        let empty = ThreadEvent::TurnCompleted(Turn::default());
        assert_eq!(ended.message, Message::Event(empty));
        assert!(codex.connection.shared.state().turns.is_empty());
    }

    /// A connection whose Codex is played by the test.
    struct Played {
        connection: Connection,
        lines: mpsc::Receiver<String>,
        refused: mpsc::UnboundedReceiver<String>,
    }

    const SOON: Duration = Duration::from_secs(10);

    fn play(limits: Limits, places: usize) -> Played {
        let (outgoing, lines) = mpsc::channel(places);
        let (refusals, refused) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared::new(limits, outgoing, refusals));
        let connection = Connection {
            shared,
            stop: oneshot::channel().0,
            supervisor: tokio::spawn(async {}),
        };
        Played {
            connection,
            lines,
            refused,
        }
    }

    impl Played {
        async fn says(&self, message: Value) {
            let line = message.to_string();
            self.connection.shared.receive(line.as_bytes()).await;
        }

        /// A notification or request of `thread`.
        async fn tells(&self, method: &str, thread: &str, mut params: Value) {
            params["threadId"] = json!(thread);
            self.says(json!({ "method": method, "params": params }))
                .await;
        }

        async fn asks(&self, id: i64, thread: &str) {
            let params = json!({ "threadId": thread, "itemId": "i", "command": "ls" });
            let method = "item/commandExecution/requestApproval";
            self.says(json!({ "id": id, "method": method, "params": params }))
                .await;
        }

        async fn sent(&mut self) -> Value {
            let line = timeout(SOON, self.lines.recv()).await.expect("a line");
            serde_json::from_str(&line.unwrap()).unwrap()
        }

        /// Takes the next request, checks it and answers it.
        async fn serves(&mut self, method: &str, reply: Value) -> Value {
            let sent = self.sent().await;
            assert_eq!(sent["method"], method, "{sent}");
            let mut reply = reply;
            reply["id"] = sent["id"].clone();
            self.says(reply).await;
            sent["params"].clone()
        }

        async fn opens(&mut self, thread: &str) -> ThreadEvents {
            let options = ThreadOptions {
                cwd: "/p".into(),
                model: None,
                effort: None,
                access: super::super::wire::Access::Auto,
                config: Default::default(),
            };
            let reply = json!({ "id": 1, "result": { "thread": { "id": thread } } });
            // The first request of the connection, or a later one.
            let shared = self.connection.shared.clone();
            let lines = &mut self.lines;
            let (opened, ()) = tokio::join!(
                self.connection.open_thread(&Open::New, &options),
                async move {
                    let sent: Value = serde_json::from_str(&lines.recv().await.unwrap()).unwrap();
                    let mut reply = reply;
                    reply["id"] = sent["id"].clone();
                    shared.receive(reply.to_string().as_bytes()).await;
                }
            );
            opened.unwrap().1
        }

        /// The ids refused so far.
        fn refusals(&mut self) -> Vec<Value> {
            std::iter::from_fn(|| self.refused.try_recv().ok())
                .map(|l| serde_json::from_str::<Value>(&l).unwrap())
                .inspect(|m| assert!(m["error"]["code"].is_number(), "{m}"))
                .map(|mut m| m["id"].take())
                .collect()
        }
    }

    async fn ask_of(events: &mut ThreadEvents) -> AskNumber {
        loop {
            let routed = timeout(SOON, events.next()).await.expect("a message");
            if let Message::Ask(ask, _) = routed.unwrap().message {
                return ask;
            }
        }
    }

    /// Reads until a turn's end or a message about commands that run on.
    async fn next_end(events: &mut ThreadEvents) -> Message {
        loop {
            let routed = timeout(SOON, events.next()).await.expect("a message");
            match routed.unwrap().message {
                Message::Event(event) if !matches!(event, ThreadEvent::TurnCompleted(_)) => {}
                message => return message,
            }
        }
    }

    fn command(id: &str, terminal: Option<&str>) -> Value {
        json!({ "item": { "type": "commandExecution", "id": id, "processId": terminal } })
    }

    fn turn(id: &str, status: &str) -> Value {
        json!({ "turn": { "id": id, "status": status } })
    }

    /// One turn that leaves `old` in the background, then one that is stopped while `approved`
    /// (without a `processId`) and `named` run. The chat closes before they start.
    async fn stopped_turn(codex: &mut Played) {
        let events = codex.opens("t").await;
        codex.tells("turn/started", "t", turn("x", "")).await;
        let old = command("old", Some("1"));
        codex.tells("item/started", "t", old).await;
        codex
            .tells("turn/completed", "t", turn("x", "completed"))
            .await;
        codex.tells("turn/started", "t", turn("y", "")).await;
        drop(events);
        for (id, terminal) in [
            ("approved", None),
            ("named", Some("2")),
            ("over", Some("3")),
        ] {
            codex
                .tells("item/started", "t", command(id, terminal))
                .await;
        }
        codex
            .tells("item/completed", "t", command("over", Some("3")))
            .await;
        codex
            .tells("turn/completed", "t", turn("y", "interrupted"))
            .await;
    }

    #[tokio::test]
    async fn a_stop_ends_the_turns_commands_and_no_other() {
        let mut codex = play(Limits::default(), 8);
        stopped_turn(&mut codex).await;
        let list = "thread/backgroundTerminals/list";
        let terminate = "thread/backgroundTerminals/terminate";
        let entry = |item: &str, id: &str| json!({ "itemId": item, "processId": id });
        let page = json!({ "data": [entry("old", "1"), entry("named", "2")], "nextCursor": "c" });
        codex.serves(list, json!({ "result": page })).await;
        let page = json!({ "data": [entry("approved", "9")], "nextCursor": null });
        let asked = codex.serves(list, json!({ "result": page })).await;
        assert_eq!(asked["cursor"], "c");
        // The first is refused, which says nothing about the other.
        let refusal = json!({ "error": { "code": -32600, "message": "no such terminal" } });
        let first = codex.serves(terminate, refusal).await;
        let done = json!({ "result": { "terminated": true } });
        let second = codex.serves(terminate, done).await;
        let mut ended = [first, second].map(|p| p["processId"].as_str().unwrap().to_owned());
        ended.sort();
        assert_eq!(ended, ["2", "9"]);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(codex.lines.try_recv().is_err(), "nothing else is ended");
    }

    #[tokio::test]
    async fn a_codex_that_cannot_end_one_command_ends_all() {
        let list = "thread/backgroundTerminals/list";
        // As the real one words it: "Invalid request: unknown variant `...`, expected one of ...".
        let variant = format!("Invalid request: unknown variant `{list}`, expected one of `x`");
        for (code, message) in [(NOT_SERVED, "?"), (REFUSED, &variant)] {
            let mut codex = play(Limits::default(), 8);
            stopped_turn(&mut codex).await;
            let unknown = json!({ "error": { "code": code, "message": message } });
            codex.serves(list, unknown).await;
            let clean = "thread/backgroundTerminals/clean";
            codex.serves(clean, json!({ "result": {} })).await;
        }
    }

    #[tokio::test]
    async fn the_chat_hears_of_commands_that_a_stop_did_not_end() {
        let list = "thread/backgroundTerminals/list";
        let terminate = "thread/backgroundTerminals/terminate";
        let mut codex = play(Limits::default(), 8);
        let mut events = codex.opens("t").await;
        codex.tells("turn/started", "t", turn("x", "")).await;
        for (id, terminal) in [
            ("unlisted", None),
            ("refused", Some("1")),
            ("absent", Some("2")),
            ("ended", Some("3")),
            ("late", Some("4")),
        ] {
            let started = command(id, terminal);
            codex.tells("item/started", "t", started).await;
        }
        let end = turn("x", "interrupted");
        codex.tells("turn/completed", "t", end).await;
        // A list of another shape.
        codex.serves(list, json!({ "result": [] })).await;
        let refusal = json!({ "error": { "code": REFUSED, "message": "no" } });
        let done = |ended: bool| json!({ "result": { "terminated": ended } });
        codex.serves(terminate, refusal.clone()).await;
        codex.serves(terminate, done(false)).await;
        codex.serves(terminate, done(true)).await;
        // This one reports its own end before Codex refuses.
        let over = command("late", Some("4"));
        codex.tells("item/completed", "t", over).await;
        codex.serves(terminate, refusal).await;
        let ended = next_end(&mut events).await;
        assert!(matches!(ended, Message::Event(_)), "{ended:?}");
        let ids = ["unlisted", "refused", "absent"].map(str::to_owned);
        let told = next_end(&mut events).await;
        assert_eq!(told, Message::StillRunning(ids.to_vec()));
        assert!(codex.connection.shared.state().stopping.is_empty());
    }

    #[tokio::test]
    async fn a_reply_of_another_shape_is_an_empty_list() {
        let mut codex = play(Limits::default(), 8);
        let shared = codex.connection.shared.clone();
        for reply in [json!([]), json!("x"), Value::Null] {
            let result = json!({ "result": reply });
            let (listed, _) = tokio::join!(
                shared.list("model/list", json!({})),
                codex.serves("model/list", result)
            );
            assert_eq!(listed, Ok(vec![]));
        }
    }

    /// The commands that a stop of `x` ends, after `messages`.
    async fn ended_by_a_stop(messages: &[(&str, Value)], end: Value) -> Vec<String> {
        let mut codex = play(Limits::default(), 8);
        let _events = codex.opens("t").await;
        for (method, params) in messages {
            codex.tells(method, "t", params.clone()).await;
        }
        let interrupt = codex.connection.shared.clone();
        if let Some(turn) = interrupt.state().turns.get_mut("t") {
            turn.stopped = true;
        }
        codex.tells("turn/completed", "t", end).await;
        let mut ended = Vec::new();
        while let Ok(line) = timeout(Duration::from_millis(100), codex.lines.recv()).await {
            let sent: Value = serde_json::from_str(&line.unwrap()).unwrap();
            ended.push(sent["params"]["processId"].as_str().unwrap().to_owned());
            let reply = json!({ "id": sent["id"], "result": { "terminated": true } });
            codex.says(reply).await;
        }
        ended
    }

    #[tokio::test]
    async fn a_stop_finds_the_commands_of_its_turn_however_it_was_announced() {
        let start = |id: Value| ("turn/started", json!({ "turn": { "id": id } }));
        let run = || ("item/started", command("c", Some("1")));
        let stopped = || turn("x", "interrupted");
        let ended = ["1"];
        // Before its turn's start; with the start told twice; with an id we cannot read.
        let early = [run(), start(json!("x"))];
        assert_eq!(ended_by_a_stop(&early, stopped()).await, ended);
        let twice = [start(json!("x")), run(), start(json!("x"))];
        assert_eq!(ended_by_a_stop(&twice, stopped()).await, ended);
        let unread = [start(json!("x")), run(), start(json!(1))];
        assert_eq!(ended_by_a_stop(&unread, stopped()).await, ended);
        // An end we cannot read, after we asked for the stop.
        let plain = [start(json!("x")), run()];
        assert_eq!(ended_by_a_stop(&plain, json!({})).await, ended);
        // One of an earlier turn, whose end was lost, is not this turn's.
        let older = [start(json!("w")), run(), start(json!("x"))];
        assert!(ended_by_a_stop(&older, stopped()).await.is_empty());
    }

    #[tokio::test]
    async fn an_end_with_an_id_we_cannot_read_ends_the_running_turn() {
        let mut codex = play(Limits::default(), 8);
        let _events = codex.opens("t").await;
        codex.tells("turn/started", "t", turn("x", "")).await;
        codex.asks(1, "t").await;
        let older = turn("w", "completed");
        codex.tells("turn/completed", "t", older).await;
        assert!(codex.refusals().is_empty(), "another turn's end");
        let unreadable = json!({ "turn": { "id": {}, "status": "completed" } });
        codex.tells("turn/completed", "t", unreadable).await;
        assert_eq!(codex.refusals(), [json!(1)]);
        assert!(codex.connection.shared.state().turns.is_empty());
        // So does the start of the next turn, if the end was lost.
        codex.tells("turn/started", "t", turn("y", "")).await;
        codex.asks(2, "t").await;
        codex.tells("turn/started", "t", turn("z", "")).await;
        assert_eq!(codex.refusals(), [json!(2)]);
    }

    /// "Always allow", or anything else that answers without looking, must not get past this.
    #[tokio::test]
    async fn an_edit_that_was_not_shown_cannot_be_allowed() {
        let edit = |diff: Value| {
            let change = json!({ "path": "/x", "kind": { "type": "update" }, "diff": diff });
            json!({ "item": { "type": "fileChange", "id": "e", "changes": [change] } })
        };
        let good = json!("@@ -1 +1 @@\n-a\n+b\n");
        let other = json!("@@ -1 +1 @@\n-a\n+c\n");
        let updated = json!({ "itemId": "e", "changes": edit(other)["item"]["changes"] });
        for (diff, later, allowed) in [
            (Some(good.clone()), None, true),
            (None, None, false),
            (Some(json!({})), None, false),
            // It changed after the user had seen it.
            (Some(good), Some(updated), false),
        ] {
            let mut codex = play(Limits::default(), 8);
            let mut chat = Session::new(codex.opens("t").await);
            if let Some(diff) = &diff {
                codex.tells("item/started", "t", edit(diff.clone())).await;
            }
            let method = "item/fileChange/requestApproval";
            let params = json!({ "threadId": "t", "itemId": "e" });
            codex
                .says(json!({ "id": 5, "method": method, "params": params }))
                .await;
            let ask = loop {
                let event = timeout(SOON, chat.next()).await.expect("an event");
                if let Event::Ask(ask) = event.unwrap() {
                    break ask;
                }
            };
            if let Some(later) = later {
                assert!(ask.can_allow);
                let method = "item/fileChange/patchUpdated";
                codex.tells(method, "t", later).await;
                let warning = json!({ "message": "m" });
                codex.tells("warning", "t", warning).await;
                timeout(SOON, chat.next()).await.unwrap().unwrap();
            }
            let AskId::Request(ask) = ask.id else {
                panic!("{ask:?}");
            };
            let connection = &codex.connection;
            let answered = chat.answer(connection, ask, &Answer::Allow).await;
            if allowed {
                assert_eq!(answered, Ok(()));
                assert_eq!(codex.sent().await["result"]["decision"], "accept");
                continue;
            }
            assert_eq!(answered, Err(Error::WrongAnswer), "{diff:?}");
            assert!(codex.lines.try_recv().is_err(), "nothing was sent");
            let connection = &codex.connection;
            let denied = chat.answer(connection, ask, &Answer::Deny).await;
            assert_eq!(denied, Ok(()));
            assert_eq!(codex.sent().await["result"]["decision"], "decline");
        }
    }

    #[test]
    fn stuck_chats_together_leave_time_for_a_stop() {
        let limits = Limits::default();
        let begin = Instant::now();
        let mut patience = Patience::new(limits.stall);
        // One chat after the other is stuck; between them the reader works for a moment.
        let (mut now, mut held) = (begin, Duration::ZERO);
        while now - begin < limits.stop {
            let wait = patience.left(limits.stall, now).min(limits.stall);
            now += wait;
            held += wait;
            patience.spend(wait, now);
            now += Duration::from_millis(10);
        }
        assert!(held < limits.stop * 7 / 10, "{held:?}");
        // After a quiet time all of it is back, and not more.
        now += Duration::from_secs(3600);
        assert_eq!(patience.left(limits.stall, now), limits.stall * 2);
    }

    #[tokio::test]
    async fn many_stuck_chats_hold_the_reader_for_a_short_time_in_all() {
        let limits = Limits {
            stall: Duration::from_millis(200),
            queue: 1,
            ..Limits::default()
        };
        let mut codex = play(limits, 8);
        let mut chats = Vec::new();
        for n in 0..20 {
            chats.push(codex.opens(&n.to_string()).await);
        }
        let since = Instant::now();
        for _ in 0..2 {
            for n in 0..20 {
                let text = json!({ "message": "m" });
                codex.tells("warning", &n.to_string(), text).await;
            }
        }
        // One by one it would be 4 s.
        assert!(since.elapsed() < Duration::from_secs(2));
        for mut chat in chats {
            assert!(chat.next().await.is_ok());
            assert_eq!(chat.next().await, Err(ThreadEnd::TooSlow));
        }
    }

    #[tokio::test]
    async fn a_chat_that_catches_up_gets_its_time_back() {
        let limits = Limits {
            stall: Duration::from_secs(1),
            queue: 2,
            ..Limits::default()
        };
        let mut codex = play(limits, 8);
        let mut chat = codex.opens("t").await;
        let text = json!({ "message": "m" });
        // Three times 0.4 s: more than the limit in all, but it catches up each time.
        for _ in 0..3 {
            for _ in 0..2 {
                codex.tells("warning", "t", text.clone()).await;
            }
            let ((), first) = tokio::join!(codex.tells("warning", "t", text.clone()), async {
                tokio::time::sleep(Duration::from_millis(400)).await;
                chat.next().await
            });
            assert!(first.is_ok(), "{first:?}");
            for _ in 0..2 {
                assert!(chat.next().await.is_ok());
            }
        }
    }

    #[tokio::test]
    async fn an_old_card_cannot_answer_another_ask() {
        let mut first = play(Limits::default(), 8);
        let mut events = first.opens("a").await;
        first.asks(0, "a").await;
        let old = ask_of(&mut events).await;
        // Another process: Codex counts from 0 again.
        let mut second = play(Limits::default(), 8);
        let (mut b, _c) = (second.opens("b").await, second.opens("c").await);
        second.asks(0, "b").await;
        let new = ask_of(&mut b).await;
        let gone = Err(Error::AskGone);
        let connection = &second.connection;
        assert_eq!(connection.answer("a", old, &Answer::Allow).await, gone);
        assert_eq!(connection.answer("b", old, &Answer::Allow).await, gone);
        assert_eq!(connection.answer("c", new, &Answer::Allow).await, gone);
        assert!(second.lines.try_recv().is_err(), "nothing was approved");
        let connection = &second.connection;
        assert_eq!(connection.answer("b", new, &Answer::Allow).await, Ok(()));
        assert_eq!(connection.answer("b", new, &Answer::Deny).await, gone);
        let sent = second.sent().await;
        assert_eq!(sent, json!({ "id": 0, "result": { "decision": "accept" } }));
        // Codex confirms with its own id; the chat hears which ask that was.
        let resolved = json!({ "requestId": 0 });
        second.tells("serverRequest/resolved", "b", resolved).await;
        let gone = timeout(SOON, b.next()).await.unwrap().unwrap();
        assert_eq!(gone.message, Message::AskGone(new));
    }

    #[tokio::test]
    async fn a_reopened_chat_gets_the_asks_of_its_old_subagents() {
        let mut codex = play(Limits::default(), 8);
        let activity = |child: &str, kind: &str| json!({ "item": { "type": "subAgentActivity", "agentThreadId": child, "kind": kind } });
        let events = codex.opens("t").await;
        let started = activity("c1", "started");
        codex.tells("item/started", "t", started).await;
        drop(events);
        // Nobody is there to ask.
        codex.asks(1, "c1").await;
        assert_eq!(codex.refusals(), [json!(1)]);
        let mut events = codex.opens("t").await;
        codex.asks(2, "c1").await;
        ask_of(&mut events).await;
        // One from before a restart, which the parent writes to.
        let written_to = activity("c2", "interacted");
        codex.tells("item/completed", "t", written_to).await;
        codex.asks(3, "c2").await;
        ask_of(&mut events).await;
        assert!(codex.refusals().is_empty());
    }

    #[tokio::test]
    async fn an_ask_is_never_lost() {
        let limits = Limits {
            request: Duration::from_millis(50),
            ..Limits::default()
        };
        let mut codex = play(limits, 1);
        let mut events = codex.opens("t").await;
        codex.asks(1, "t").await;
        let ask = ask_of(&mut events).await;
        // Codex does not read: the answer fails, and the ask stays open.
        let shared = codex.connection.shared.clone();
        shared.send(json!({ "id": "full" })).await.unwrap();
        let answered = codex.connection.answer("t", ask, &Answer::Allow).await;
        assert!(
            matches!(answered, Err(Error::TimedOut { .. })),
            "{answered:?}"
        );
        codex.asks(2, "nobody").await;
        assert_eq!(codex.refusals(), [json!(2)], "although the queue is full");
        assert_eq!(codex.sent().await["id"], "full");
        let answered = codex.connection.answer("t", ask, &Answer::Allow).await;
        assert_eq!(answered, Ok(()));
        assert_eq!(codex.sent().await["id"], 1);

        // One we cannot read.
        let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
        let line = format!(r#"{{"method":"x","id":3,"params":{deep}}}"#);
        shared.receive(line.as_bytes()).await;
        assert_eq!(codex.refusals(), [json!(3)]);
        // One that is open when its turn ends, but not the answered one.
        codex.asks(4, "t").await;
        codex
            .tells("turn/completed", "t", turn("x", "completed"))
            .await;
        assert_eq!(codex.refusals(), [json!(4)]);
        // And one that is open when the chat closes.
        codex.asks(5, "t").await;
        drop(events);
        assert_eq!(codex.refusals(), [json!(5)]);
    }

    #[tokio::test]
    async fn a_chat_that_reads_slowly_loses_its_place_too() {
        let limits = Limits {
            stall: Duration::from_millis(200),
            queue: 2,
            ..Limits::default()
        };
        let mut codex = play(limits, 8);
        let mut events = codex.opens("t").await;
        // Each wait is far below the limit; together they are not.
        let reader = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(20)).await;
                if let Err(end) = events.next().await {
                    return end;
                }
            }
        });
        for _ in 0..100 {
            let text = json!({ "message": "m" });
            codex.tells("warning", "t", text).await;
        }
        let end = timeout(SOON, reader).await.expect("it is dropped").unwrap();
        assert_eq!(end, ThreadEnd::TooSlow);
    }
}
