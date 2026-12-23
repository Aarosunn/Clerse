//! One `codex app-server` process and its threads (ADR 0029). No request of Codex is ever approved
//! here: what nobody can decide is answered with an error. A turn that nobody follows is stopped.
//! Codex stops a turn, not its commands: those are ended here, whether or not anybody reads events.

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

const NAME: &str = "codex";

/// A list longer than this many pages is an error: what is on the next one would count as not there.
const MAX_PAGES: usize = 20;

/// No recording has an MCP server that is off. Not `notStarted`: Codex can start a server at its
/// first use.
const STOPPED: [&str; 2] = ["disabled", "stopped"];

/// `thread_id`: the opened thread, or a subagent it started.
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
    /// Codex has our answer to a question. [`Self::AskGone`] follows.
    Answered(AskNumber, Answer),
    AskGone(AskNumber),
    /// Item ids of commands of a stopped turn that could not be ended.
    StillRunning(Vec<String>),
    /// Codex could not end the commands of a stopped turn alone: it ended so many of earlier turns too.
    OthersEnded(usize),
}

struct Shared {
    link: Link,
    state: Mutex<State>,
    /// Commands that had to end were ended, or could not be.
    commands_ended: Notify,
    windows: watch::Sender<Vec<LimitWindow>>,
    limits_given: AtomicBool,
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

    #[allow(dead_code)]
    pub async fn close(self) {
        self.process.close().await;
    }

    /// Every thread of it ends, so only when it ignores a stop.
    pub fn kill(&self) {
        self.shared.link.kill();
    }

    pub fn pid(&self) -> Option<u32> {
        self.process.pid()
    }

    pub fn ended(&self) -> Option<Exit> {
        self.shared.link.exit()
    }

    /// Returns the turn's id.
    pub async fn start_turn(&self, turn: &TurnStart) -> Result<String, Error> {
        let method = "turn/start";
        let reply = self.begin(method, &turn.thread_id, turn.params()).await?;
        let id = reply["turn"]["id"].as_str();
        id.map(str::to_owned).ok_or(Error::BadReply { method })
    }

    /// Without a clear no, the turn can still start later.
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

    /// Refused if `turn_id` is not running any more.
    pub async fn steer(&self, thread: &str, turn_id: &str, input: &[Input]) -> Result<(), Error> {
        let params = json!({ "threadId": thread, "expectedTurnId": turn_id, "input": input });
        self.request("turn/steer", params).await.map(drop)
    }

    /// Goes on asking while the turn runs. Its commands are ended after that, whether or not
    /// anybody reads the thread.
    pub async fn interrupt(&self, thread: &str, turn_id: &str) -> Result<(), Error> {
        if let Some(turn) = self.shared.state().turns.get_mut(thread) {
            turn.stopped |= same_turn(&turn.id, turn_id);
        }
        self.shared.interrupt(thread, turn_id).await
    }

    /// `Ok`: it was asked, or knows no such command; that it is over, its own end says, or
    /// [`Self::left_running`].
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

    /// Those that run without their turn: Codex's name for the terminal, by item.
    pub async fn left_running(&self, thread: &str) -> Result<HashMap<String, String>, Error> {
        self.shared.terminals(thread).await
    }

    pub fn is_stopping(&self, thread: &str) -> bool {
        self.shared.state().is_stopping(thread)
    }

    /// Its chat was told of those that could not be ended.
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

    /// This can be the last chat that holds the process.
    pub fn outlive_commands(self: &Arc<Self>, thread: &str) {
        if self.is_stopping(thread) {
            let (connection, thread) = (self.clone(), thread.to_owned());
            (self.shared.runtime).spawn(async move { connection.commands_ended(&thread).await });
        }
    }

    /// As a turn of its own.
    pub async fn compact(&self, thread: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread });
        let method = "thread/compact/start";
        self.begin(method, thread, params).await.map(drop)
    }

    /// After an error other than [`Error::AskGone`] and [`Error::Closed`] the ask is still open. A
    /// yes is looked at again when it is written: not after a Stop, and not if the ask is another
    /// one by then ([`State::ask_again`]). It cannot tell whether a card could show all that
    /// `Allow` allows: call `Session::answer`.
    pub(in crate::drivers::codex) async fn answer(
        &self,
        thread: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<(), Error> {
        let shared = &self.shared;
        let link = &shared.link;
        if *answer == Answer::Deny {
            let no = shared.state().take_answer(thread, ask, answer);
            return no.map(|no| link.deny(no)).map_err(|e| link.why(e));
        }
        let now = shared.state().answer(thread, ask, answer).map(drop);
        now.map_err(|e| link.why(e))?;
        let (peer, thread, answer) = (shared.clone(), thread.to_owned(), answer.clone());
        let said = link.allow(move || {
            let yes = peer.state().take_answer(&thread, ask, &answer);
            if yes.is_ok() {
                peer.link.command_changes();
            }
            yes
        });
        said.await.map_err(|e| link.why(e))
    }

    pub async fn models(&self) -> Result<Vec<Model>, Error> {
        let entries = self.shared.list("model/list", json!({})).await?;
        let models = entries
            .into_iter()
            .filter_map(|m| Model::deserialize(m).ok());
        Ok(models.filter(|m| !m.hidden).collect())
    }

    /// The answer also arrives at [`Self::limits`].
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

    /// Empty: not known yet. Only for the first who asks, because all chats of the process have the
    /// same. Does not keep the process.
    pub fn limits(&self) -> Option<watch::Receiver<Vec<LimitWindow>>> {
        let given = self.shared.limits_given.swap(true, Ordering::Relaxed);
        (!given).then(|| self.shared.windows.subscribe())
    }

    async fn request(&self, method: &'static str, params: Value) -> Result<Value, Error> {
        self.shared.link.request(method, params).await
    }
}

/// Dropping it gives the thread up: asks still open are refused, its turn and those of its
/// subagents are stopped, and what they left running is ended.
pub struct ThreadEvents {
    thread_id: String,
    messages: Inbox<Routed>,
    shared: Arc<Shared>,
}

impl ThreadEvents {
    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    /// After the last one, why there are no more. Cancel safe.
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

impl Shared {
    fn new(link: Link) -> Self {
        Self {
            link,
            state: Mutex::default(),
            commands_ended: Notify::new(),
            windows: watch::Sender::new(Vec::new()),
            limits_given: AtomicBool::new(false),
            unchecked: Once::new(),
            runtime: Handle::current(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn list(&self, method: &'static str, mut params: Value) -> Result<Vec<Value>, Error> {
        let mut all = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut page = self.link.request(method, params.clone()).await?;
            if let Value::Array(entries) = take(&mut page, "data") {
                all.extend(entries);
            }
            params["cursor"] = take(&mut page, "nextCursor");
            if params["cursor"].is_null() {
                return Ok(all);
            }
        }
        Err(Error::TooLong { method })
    }

    /// Returns all of them as Codex then reports them.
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

/// `null`: it has none.
fn take(reply: &mut Value, field: &str) -> Value {
    reply.get_mut(field).map(Value::take).unwrap_or_default()
}

fn warn(what: &str, error: &Error) {
    eprintln!("clerse-daemon: warn: codex: {what}: {}", error.text(NAME));
}

#[cfg(test)]
pub(super) mod tests;
