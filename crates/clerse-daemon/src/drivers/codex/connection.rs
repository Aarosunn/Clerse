//! One `codex app-server` process and its threads.
//!
//! `drivers/rpc/link.rs` owns the process and the pipes. The reader brings each line here
//! ([`Shared::receive`]), which hands each thread its messages. A [`Connection`] is the handle;
//! dropping it ends the process.
//!
//! No request of Codex is ever approved here. What a chat must decide goes to its
//! [`ThreadEvents`] under a number of our own ([`AskNumber`]); what nobody can decide (no chat has
//! the thread, the turn is over, we cannot read it or do not serve the method) is answered with an
//! error, which we expect Codex to take as a refusal.
//!
//! Codex stops a turn, not its commands. The reader keeps the commands of each running turn, and
//! ends them when it sees that the turn was interrupted: nobody has to read events for that.

use super::command::Launch;
use super::translate::{DEFAULT_LIMIT, LimitWindow, limit_windows};
use super::wire::{
    Answer, Incoming, Input, Item, Model, Open, Opened, RateLimits, RequestId, ServerRequest,
    Status, ThreadEvent, ThreadOptions, Turn, TurnStart, parse_line,
};
use crate::drivers::rpc::inbox::{Inbox, Slot, inbox};
use crate::drivers::rpc::link::{Link, Peer, Running, start};
use crate::drivers::rpc::message::REFUSED;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::watch;

pub use crate::drivers::rpc::AskNumber;
pub use crate::drivers::rpc::inbox::End as ThreadEnd;
pub use crate::drivers::rpc::link::{Error, Exit, Limits};

/// For the log and for errors.
const NAME: &str = "codex";
/// A model list longer than this many pages is cut.
const MAX_PAGES: usize = 20;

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

struct RunningTurn {
    id: String,
    commands: Vec<RunningCommand>,
}

struct RunningCommand {
    item_id: String,
    /// Codex's `processId`. A command that needed an ask starts without one, and never gets one
    /// before its end (recorded).
    terminal: Option<String>,
}

#[derive(Default)]
struct State {
    threads: HashMap<String, Slot<Routed>>,
    /// Subagent thread → the thread a chat opens to get its messages. Kept when the chat closes:
    /// the subagent works on, and the chat may come back.
    children: HashMap<String, String>,
    asks: HashMap<AskNumber, OpenAsk>,
    /// By thread, whether or not a chat has it open.
    turns: HashMap<String, RunningTurn>,
    limits: BTreeMap<String, RateLimits>,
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

    fn note_command(&mut self, thread_id: &str, event: &ThreadEvent) {
        match event {
            ThreadEvent::TurnStarted { turn_id } => {
                let turn = RunningTurn {
                    id: turn_id.clone(),
                    commands: Vec::new(),
                };
                self.turns.insert(thread_id.to_owned(), turn);
            }
            ThreadEvent::ItemStarted(Item::CommandExecution { id, process_id, .. }) => {
                if let Some(turn) = self.turns.get_mut(thread_id) {
                    turn.commands.retain(|c| c.item_id != *id);
                    turn.commands.push(RunningCommand {
                        item_id: id.clone(),
                        terminal: process_id.clone(),
                    });
                }
            }
            ThreadEvent::ItemCompleted(Item::CommandExecution { id, .. }) => {
                if let Some(turn) = self.turns.get_mut(thread_id) {
                    turn.commands.retain(|c| c.item_id != *id);
                }
            }
            _ => {}
        }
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

struct Shared {
    link: Link,
    state: Mutex<State>,
    windows: watch::Sender<Vec<LimitWindow>>,
}

pub struct Connection {
    shared: Arc<Shared>,
    process: Running,
}

impl Connection {
    /// Starts the process and shakes hands.
    pub async fn open(launch: &Launch, limits: Limits) -> Result<Self, Error> {
        let (shared, process) = start(launch.app_server(), NAME, false, limits, Shared::new)?;
        let connection = Self { shared, process };
        // `experimentalApi`: background terminals and `excludeTurns` are only there with it.
        let client = json!({
            "clientInfo": { "name": "clerse", "title": "Clerse", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        });
        connection.request("initialize", client).await?;
        let link = &connection.shared.link;
        link.send(json!({ "method": "initialized" })).await?;
        Ok(connection)
    }

    /// Ends the process: closes its stdin, then kills what is left after [`Limits::stop`].
    pub async fn close(self) {
        self.process.close().await;
    }

    /// Kills the process at once. Every thread of it ends, so only when it ignores a stop.
    pub fn kill(&self) {
        self.shared.link.kill();
    }

    /// Opens a thread. Its messages, and those of its subagents, go to the returned
    /// [`ThreadEvents`] from the first one on.
    pub async fn open_thread(
        &self,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<(Opened, ThreadEvents), Error> {
        let (method, params) = open.request(options);
        let limits = &self.shared.link.limits;
        let (slot, messages) = inbox(limits.queue);
        let mut events = ThreadEvents {
            thread_id: String::new(),
            messages,
            shared: self.shared.clone(),
        };
        // Its messages follow the reply at once, so the reader itself must put it in place.
        let shared = self.shared.clone();
        let opens = move |result: &Value| {
            if let Some(thread_id) = result["thread"]["id"].as_str() {
                shared.give_thread(thread_id, slot);
            }
        };
        let reply = (self.shared.link)
            .call(method, params, Some(Box::new(opens)), limits.open)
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
        let params = json!({ "threadId": thread, "turnId": turn_id });
        let link = &self.shared.link;
        (link.call("turn/interrupt", params, None, link.limits.stop))
            .await
            .map(drop)
    }

    /// Compacts the conversation, as a turn of its own.
    pub async fn compact(&self, thread: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread });
        self.request("thread/compact/start", params).await.map(drop)
    }

    /// Answers an ask that came to the opened thread `thread`. After an error other than
    /// [`Error::AskGone`] and [`Error::Closed`] the ask is still open. Cancel safe.
    pub async fn answer(&self, thread: &str, ask: AskNumber, answer: &Answer) -> Result<(), Error> {
        // The place in the queue first: from here on nothing can fail between taking the ask and
        // sending its answer.
        let link = &self.shared.link;
        let place = link.place(link.limits.request).await?;
        {
            let mut state = self.shared.state();
            let open = (state.asks.get_mut(&ask)).filter(|o| o.root == thread && !o.answered);
            if let Some(open) = open {
                let result = open.request.result(answer).ok_or(Error::WrongAnswer)?;
                open.answered = true;
                place.send(json!({ "id": open.id, "result": result }));
                return Ok(());
            }
        }
        Err(link.exit().map_or(Error::AskGone, Error::Closed))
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
        self.shared.link.request(method, params).await
    }
}

/// The messages of one opened thread. Dropping it gives the thread up: asks still open are
/// refused, and later messages are thrown away.
pub struct ThreadEvents {
    thread_id: String,
    messages: Inbox<Routed>,
    shared: Arc<Shared>,
}

impl ThreadEvents {
    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    /// The next message; after the last one, why there are no more. Cancel safe.
    pub async fn next(&mut self) -> Result<Routed, ThreadEnd> {
        self.messages.next().await
    }
}

impl Drop for ThreadEvents {
    fn drop(&mut self) {
        let mine = |slot: &Slot<Routed>| slot.belongs_to(&self.messages);
        self.shared.forget_thread(mine);
    }
}

impl Peer for Shared {
    fn link(&self) -> &Link {
        &self.link
    }

    async fn receive(self: &Arc<Self>, line: &[u8]) {
        match parse_line(line) {
            Incoming::Reply { id, result } => self.link.replied(&id, result),
            Incoming::Request { id, request } => match (request.thread_id(), &request) {
                (Some(thread_id), _) => self.asked(id, thread_id.to_owned(), request).await,
                (None, ServerRequest::Unsupported { method }) => {
                    self.link.refuse_unserved(id, method);
                }
                (None, _) => self.link.refuse_unread(id),
            },
            Incoming::Event { thread_id, event } => self.happened(thread_id, event).await,
            Incoming::RateLimits(limits) => self.merge_limits(limits),
            Incoming::Unreadable(id) => self.link.refuse_unread(id),
            Incoming::Ignored => {}
        }
    }

    fn ended(&self, exit: &Exit) {
        let mut state = self.state();
        for slot in state.threads.values() {
            slot.end(ThreadEnd::Closed(exit.clone()));
        }
        let limits = std::mem::take(&mut state.limits);
        // Dropping the slots wakes the chats.
        *state = State {
            limits,
            ..State::default()
        };
    }
}

impl Shared {
    fn new(link: Link) -> Self {
        Self {
            link,
            state: Mutex::default(),
            windows: watch::Sender::new(Vec::new()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// All entries of a list that comes in pages.
    async fn list(&self, method: &'static str, mut params: Value) -> Result<Vec<Value>, Error> {
        let mut all = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut page = self.link.request(method, params.clone()).await?;
            if let Value::Array(entries) = page["data"].take() {
                all.extend(entries);
            }
            params["cursor"] = page["nextCursor"].take();
            if params["cursor"].is_null() {
                break;
            }
        }
        Ok(all)
    }

    /// Ends what an interrupted turn left running, and nothing else.
    async fn end_commands(&self, thread: &str, commands: Vec<RunningCommand>) -> Result<(), Error> {
        let mut terminals = Vec::new();
        let mut unnamed = Vec::new();
        for command in commands {
            match command.terminal {
                Some(terminal) => terminals.push(terminal),
                None => unnamed.push(command.item_id),
            }
        }
        // One failure must not keep the others alive.
        let mut failed = None;
        if !unnamed.is_empty() {
            let method = "thread/backgroundTerminals/list";
            match self.list(method, json!({ "threadId": thread })).await {
                Ok(listed) => terminals.extend(
                    (listed.iter())
                        .filter(|t| unnamed.iter().any(|id| t["itemId"] == **id))
                        .filter_map(|t| t["processId"].as_str().map(str::to_owned)),
                ),
                Err(e) if e.not_served() => return self.end_all_commands(thread).await,
                Err(e) => failed = Some(e),
            }
        }
        for terminal in terminals {
            let params = json!({ "threadId": thread, "processId": terminal });
            match (self
                .link
                .request("thread/backgroundTerminals/terminate", params))
            .await
            {
                // `terminated: false`: it has ended by itself.
                Ok(_) => {}
                Err(e) if e.not_served() => return self.end_all_commands(thread).await,
                Err(e) => failed = Some(e),
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Only for a Codex that cannot end single commands: a stopped turn must not go on working,
    /// even if the thread's older commands end with it.
    async fn end_all_commands(&self, thread: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread });
        (self
            .link
            .request("thread/backgroundTerminals/clean", params))
        .await
        .map(drop)
    }

    /// Gives a thread to a chat; an earlier owner loses it.
    fn give_thread(&self, thread_id: &str, slot: Slot<Routed>) {
        let mut gone = Vec::new();
        let mut state = self.state();
        if let Some(old) = state.threads.insert(thread_id.to_owned(), slot) {
            old.end(ThreadEnd::Replaced);
            gone = state.take_asks(|ask| ask.root == thread_id);
        }
        drop(state);
        self.refuse_unowned(gone);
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

    async fn happened(self: &Arc<Self>, thread_id: String, event: ThreadEvent) {
        let mut asks = Vec::new();
        let (slot, message) = {
            let mut state = self.state();
            let root = state.root(&thread_id);
            state.note_child(&root, &event);
            state.note_command(&thread_id, &event);
            if let ThreadEvent::TurnCompleted(turn) = &event
                && let Some((commands, unanswered)) = state.end_turn(&thread_id, turn)
            {
                asks = unanswered;
                if turn.status == Status::Interrupted && !commands.is_empty() {
                    let (shared, thread_id) = (self.clone(), thread_id.clone());
                    // Beside the reader, which must bring the replies.
                    tokio::spawn(async move {
                        if let Err(e) = shared.end_commands(&thread_id, commands).await {
                            eprintln!(
                                "clerse-daemon: warn: codex: a stopped command may run on: {}",
                                e.text(NAME)
                            );
                        }
                    });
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
            self.link.refuse(id, REFUSED, "the turn is over");
        }
        if let (Some(slot), Some(message)) = (slot, message) {
            self.deliver(slot, thread_id, message).await;
        }
    }

    /// Puts a message in the queue of its thread's owner.
    async fn deliver(&self, slot: Slot<Routed>, thread_id: String, message: Message) {
        let routed = Routed { thread_id, message };
        if !slot.deliver(routed, self.link.limits.stall, NAME).await {
            // An owner that is gone gave the thread up (`ThreadEvents::drop`), asks included;
            // unless this ask came in between.
            self.forget_thread(|s| s.same(&slot));
        }
    }

    /// Takes a thread from its owner and refuses what still waits for them.
    fn forget_thread(&self, owned: impl Fn(&Slot<Routed>) -> bool) {
        let mut state = self.state();
        let Some(thread_id) = (state.threads.iter())
            .find(|(_, slot)| owned(slot))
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
            (self.link).refuse(id, REFUSED, "no chat has this thread open");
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::rpc::message::NOT_SERVED;
    use std::time::Duration;
    use tokio::sync::mpsc;
    use tokio::time::timeout;

    /// A connection whose Codex is played by the test.
    struct Played {
        connection: Connection,
        lines: mpsc::Receiver<String>,
        refused: mpsc::UnboundedReceiver<String>,
    }

    const SOON: Duration = Duration::from_secs(10);

    fn play(limits: Limits, places: usize) -> Played {
        let (link, written) = Link::new(NAME, false, limits, places);
        let connection = Connection {
            shared: Arc::new(Shared::new(link)),
            process: Running::nothing(),
        };
        Played {
            connection,
            lines: written.lines,
            refused: written.refusals,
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
        let mut codex = play(Limits::default(), 8);
        stopped_turn(&mut codex).await;
        let unknown = json!({ "error": { "code": NOT_SERVED, "message": "?" } });
        let list = "thread/backgroundTerminals/list";
        codex.serves(list, unknown).await;
        let clean = "thread/backgroundTerminals/clean";
        codex.serves(clean, json!({ "result": {} })).await;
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
        shared.link.send(json!({ "id": "full" })).await.unwrap();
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
