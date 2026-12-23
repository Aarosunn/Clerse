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
//! A turn that nobody follows is stopped here: its chat closed, or the turn of its parent is over.
//! Then Codex may unload the thread. A thread that opens with other rights than asked for, or marks
//! a folder as trusted in the user's Codex config, is given up before anything is sent to it. A Codex
//! that does not serve `config/read` cannot be asked for the latter: its threads open without that
//! check, and the log says so once per process.
//!
//! The sandbox holds Codex's commands, not the tools of MCP servers. So a side question gets a thread
//! with every such server turned off, and none at all if Codex still names a tool of one.
//!
//! Codex stops a turn, not its commands. The reader keeps the commands of each running turn, and
//! ends them when it sees that the turn was interrupted: nobody has to read events for that. The
//! chat is told which ones may run on ([`Message::StillRunning`]).
//!
//! What a turn leaves running when it ends by itself goes on while its chat has the thread, and is
//! ended with that: a command never runs on without a chat that shows it.

use super::command::Launch;
use super::translate::LimitWindow;
use super::wire::{
    Answer, Input, Model, RateLimits, ServerRequest, ThreadEvent, TurnStart, same_turn,
};
use crate::drivers::Users;
pub use crate::drivers::rpc::AskNumber;
pub use crate::drivers::rpc::inbox::End as ThreadEnd;
use crate::drivers::rpc::inbox::{Inbox, Slot};
pub use crate::drivers::rpc::link::{Error, Exit, Limits};
use crate::drivers::rpc::link::{Link, Running, start};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use tokio::runtime::Handle;
use tokio::sync::{Notify, oneshot, watch};
use tokio::time::timeout;

mod open;
mod receive;
mod state;
mod stop;
use state::{RunningCommand, State};

/// For the log and for errors.
const NAME: &str = "codex";

/// A model list longer than this many pages is cut.
const MAX_PAGES: usize = 20;

/// What the status of an MCP server says when it is off. No recording has one that is, so these are
/// words that can mean nothing else. Not `notStarted`: Codex can start a server at its first use.
/// Any other refuses the side question and names itself in the error.
const STOPPED: [&str; 2] = ["disabled", "stopped"];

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
    /// The ask needs no answer any more, or goes on under another number ([`State::ask_again`]).
    /// Also follows our own answer.
    AskGone(AskNumber),
    /// The turn was stopped, but these commands of it (item ids) could not be ended.
    StillRunning(Vec<String>),
}

struct Shared {
    link: Link,
    state: Mutex<State>,
    /// Commands that had to end were ended, or could not be.
    commands_ended: Notify,
    windows: watch::Sender<Vec<LimitWindow>>,
    /// Somebody has [`Connection::limits`].
    limits_given: AtomicBool,
    /// Done when the log says that Codex does not tell which folders it trusts.
    unchecked: Once,
    /// A chat can be dropped where there is none.
    runtime: Handle,
}

pub struct Connection {
    shared: Arc<Shared>,
    process: Running,
    pub(crate) users: Users,
}

impl Connection {
    /// Starts the process and shakes hands.
    pub async fn open(launch: &Launch, limits: Limits) -> Result<Self, Error> {
        let (shared, process) = start(launch.app_server(), NAME, false, limits, Shared::new)?;
        let connection = Self {
            shared,
            process,
            users: Users::default(),
        };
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
    #[allow(dead_code)] // The tests end a process in order with it.
    pub async fn close(self) {
        self.process.close().await;
    }

    /// Kills the process at once. Every thread of it ends, so only when it ignores a stop.
    pub fn kill(&self) {
        self.shared.link.kill();
    }

    /// The id of the process, for a look at what it uses.
    pub fn pid(&self) -> Option<u32> {
        self.process.pid()
    }

    /// How the process ended; `None`: it runs.
    pub fn ended(&self) -> Option<Exit> {
        self.shared.link.exit()
    }

    /// Sends a user message; returns the turn's id.
    pub async fn start_turn(&self, turn: &TurnStart) -> Result<String, Error> {
        let method = "turn/start";
        let reply = self.begin(method, &turn.thread_id, turn.params()).await?;
        let id = reply["turn"]["id"].as_str();
        id.map(str::to_owned).ok_or(Error::BadReply { method })
    }

    /// Sends a request that starts a turn. Without a clear no, the turn can still start later.
    async fn begin(
        &self,
        method: &'static str,
        thread: &str,
        params: Value,
    ) -> Result<Value, Error> {
        self.shared.state().starting.insert(thread.to_owned());
        let reply = self.request(method, params).await;
        if matches!(reply, Err(Error::Refused { .. })) {
            self.shared.state().starting.remove(thread);
            self.shared.leave(thread);
        }
        reply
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
        self.shared.interrupt(thread, turn_id).await
    }

    /// Asks Codex to end one command that `thread` left running, and no other. `Ok`: it was asked,
    /// or knows no such command; that it is over, its own end says, or [`Self::left_running`].
    pub async fn end_command(&self, thread: &str, item: &str) -> Result<(), Error> {
        let known = {
            let state = self.shared.state();
            let mut left = state.left_running.get(thread).into_iter().flatten();
            left.find(|c| c.item_id == item)
                .and_then(|c| c.terminal.clone())
        };
        let terminal = match known {
            Some(terminal) => terminal,
            None => match self.left_running(thread).await?.remove(item) {
                Some(terminal) => terminal,
                None => return Ok(()),
            },
        };
        self.shared.terminate(thread, &terminal).await.map(drop)
    }

    /// The commands that run in `thread` without its turn waiting for them, as Codex lists them: its
    /// name for the terminal, by item.
    pub async fn left_running(&self, thread: &str) -> Result<HashMap<String, String>, Error> {
        self.shared.terminals(thread).await
    }

    /// Are commands of the opened thread `thread` being ended?
    pub fn is_stopping(&self, thread: &str) -> bool {
        self.shared.state().is_stopping(thread)
    }

    /// Waits for that. Its chat was told of those that could not be ended.
    pub async fn commands_ended(&self, thread: &str) {
        loop {
            let ended = self.shared.commands_ended.notified();
            tokio::pin!(ended);
            ended.as_mut().enable(); // before the look: an end in between must wake us
            if !self.is_stopping(thread) {
                return;
            }
            ended.await;
        }
    }

    /// Keeps the process until the commands of `thread`, whose chat was closed just now, are ended:
    /// this can be the last chat that holds it.
    pub fn outlive_commands(self: &Arc<Self>, thread: &str) {
        if self.is_stopping(thread) {
            let (connection, thread) = (self.clone(), thread.to_owned());
            (self.shared.runtime).spawn(async move { connection.commands_ended(&thread).await });
        }
    }

    /// Compacts the conversation, as a turn of its own.
    pub async fn compact(&self, thread: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread });
        let method = "thread/compact/start";
        self.begin(method, thread, params).await.map(drop)
    }

    /// Answers an ask that came to the opened thread `thread`. After an error other than
    /// [`Error::AskGone`] and [`Error::Closed`] the ask is still open.
    ///
    /// A no never waits. A yes waits for its place in the queue, and there for Codex to read what is
    /// before it. Only when it is written is it looked at whether it still counts: not after a Stop,
    /// and not if the ask is another one by then ([`State::ask_again`]). `Ok`: it was.
    ///
    /// It cannot tell whether a card could show all that `Allow` allows: call `Session::answer`.
    pub(in crate::drivers::codex) async fn answer(
        &self,
        thread: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<(), Error> {
        let shared = &self.shared;
        let link = &shared.link;
        let closed = |e| match e {
            Error::AskGone => link.exit().map_or(e, Error::Closed),
            e => e,
        };
        if *answer == Answer::Deny {
            let no = shared.state().take_answer(thread, ask, answer);
            return no.map(|no| link.deny(no)).map_err(closed);
        }
        let place = link.place(link.limits.request).await?;
        let now = shared.state().answer(thread, ask, answer).map(drop);
        now.map_err(closed)?;
        let (tell, told) = oneshot::channel();
        let (shared, thread, answer) = (shared.clone(), thread.to_owned(), answer.clone());
        place.send_late(move || {
            let yes = shared.state().take_answer(&thread, ask, &answer);
            if yes.is_ok() {
                shared.link.command_changes(); // it may be one that is allowed
            }
            let (yes, said) = match yes {
                Ok(yes) => (Some(yes), Ok(())),
                Err(e) => (None, Err(e)),
            };
            let _ = tell.send(said);
            yes
        });
        // Dropped with the queue: the process has ended.
        let said = told.await.unwrap_or(Err(Error::AskGone));
        said.map_err(closed)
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
    /// Only for the first who asks, because all chats of the process have the same. Does not keep the
    /// process: there are no changes any more once that has ended.
    pub fn limits(&self) -> Option<watch::Receiver<Vec<LimitWindow>>> {
        let given = self.shared.limits_given.swap(true, Ordering::Relaxed);
        (!given).then(|| self.shared.windows.subscribe())
    }

    async fn request(&self, method: &'static str, params: Value) -> Result<Value, Error> {
        self.shared.link.request(method, params).await
    }
}

/// The messages of one opened thread. Dropping it gives the thread up: asks still open are
/// refused, its turn and those of its subagents are stopped, what they left running is ended, and
/// later messages are thrown away.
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
            limits_given: AtomicBool::new(false),
    fn drop(&mut self) {
        let mine = |slot: &Slot<Routed>| slot.belongs_to(&self.messages);
        self.shared.forget_thread(mine);
    }
}

impl Shared {
    fn new(link: Link) -> Self {
        Self {
            link,
            state: Mutex::default(),
            commands_ended: Notify::new(),
            windows: watch::Sender::new(Vec::new()),
            unchecked: Once::new(),
            runtime: Handle::current(),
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

    /// Changes the settings of a thread; returns all of them as Codex then reports them.
    async fn change(&self, thread: &str, params: Value) -> Result<Value, Error> {
        let method = "thread/settings/update";
        let (tell, told) = oneshot::channel();
        self.state().settings.insert(thread.to_owned(), tell);
        self.link.request(method, params).await?;
        // The reply is empty; the settings come as a notification.
        match timeout(self.link.limits.request, told).await {
            Ok(Ok(settings)) => Ok(settings),
            Ok(Err(_)) => Err(self.link.closed()),
            Err(_) => Err(Error::TimedOut { method }),
        }
    }
}

/// Takes a field out of a reply of any shape (`null`: it has none).
fn take(reply: &mut Value, field: &str) -> Value {
    reply.get_mut(field).map(Value::take).unwrap_or_default()
}

fn warn(what: &str, error: &Error) {
    eprintln!("clerse-daemon: warn: codex: {what}: {}", error.text(NAME));
}

#[cfg(test)]
pub(super) mod tests;
