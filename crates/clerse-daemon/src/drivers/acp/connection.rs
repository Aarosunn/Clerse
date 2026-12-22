//! One `agy acp` process and its sessions.
//!
//! `drivers/rpc/link.rs` owns the process and the pipes. The reader brings each line here
//! ([`Shared::receive`]), which hands each session its messages. A [`Connection`] is the handle;
//! dropping it ends the process.
//!
//! No request of the agent is ever approved here. What a chat must decide goes to its
//! [`SessionEvents`] under a number of our own ([`AskNumber`]). What nobody can decide (no chat has
//! the session, no turn is running, we cannot read it or do not serve the method) is answered with
//! an error; what a stopped turn still asks, with the protocol's "cancelled".
//!
//! The reply to a prompt is the end of its turn, so it goes to the session's queue like every other
//! message, after all that the agent said before it.

use super::command::Launch;
use super::wire::{
    ASK_MODE, Access, Agent, AgentRequest, Answer, Incoming, Input, Open, Opened, RequestId,
    RpcError, SessionOptions, Setting, Settings, Update, VERSION, parse_line, prompt,
};
use crate::drivers::rpc::inbox::{Inbox, Slot, inbox};
use crate::drivers::rpc::link::{Link, Peer, Running, start};
use crate::drivers::rpc::message::REFUSED;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::Notify;
use tokio::time::timeout;

pub use crate::drivers::rpc::AskNumber;
pub use crate::drivers::rpc::inbox::End as SessionEnd;
pub use crate::drivers::rpc::link::{Error, Exit, Limits};

/// For the log and for errors.
const NAME: &str = "agy";

/// A message of one session.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    /// A prompt of ours had no reply yet when it came.
    pub in_turn: bool,
    pub message: Message,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Update(Update),
    /// The agent waits for [`Connection::answer`] with this number.
    Ask(AskNumber, AgentRequest),
    /// The ask was answered. One that ends with its turn is not named again.
    AskGone {
        ask: AskNumber,
        denied: bool,
    },
    PromptEnd {
        reply: Result<Value, RpcError>,
        /// We asked for it.
        stopped: bool,
        /// No other prompt of the session is open: the turn is over.
        last: bool,
    },
    /// The agent wanted something although no turn is running, and was refused.
    Woke,
}

/// A request of the agent that a chat was asked about.
struct OpenAsk {
    id: RequestId,
    session: String,
    request: AgentRequest,
}

struct OpenPrompt {
    session: String,
    stopped: bool,
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, Slot<Said>>,
    asks: HashMap<AskNumber, OpenAsk>,
    /// By the id of the request, whether or not a chat has the session open.
    prompts: HashMap<i64, OpenPrompt>,
}

impl State {
    fn take_asks(&mut self, session: &str) -> Vec<OpenAsk> {
        (self.asks)
            .extract_if(|_, ask| ask.session == session)
            .map(|(_, ask)| ask)
            .collect()
    }

    fn prompts_of(&self, session: &str) -> impl Iterator<Item = &OpenPrompt> {
        (self.prompts.values()).filter(move |p| p.session == session)
    }

    fn in_turn(&self, session: &str) -> bool {
        self.prompts_of(session).next().is_some()
    }
}

struct Shared {
    link: Link,
    state: Mutex<State>,
    /// A prompt got its reply, or the process ended.
    prompt_ended: Notify,
}

pub struct Connection {
    shared: Arc<Shared>,
    process: Running,
    agent: Agent,
}

impl Connection {
    /// Starts the process and shakes hands. Signing in is the user's, in a terminal.
    pub async fn open(launch: &Launch, limits: Limits) -> Result<Self, Error> {
        let (shared, process) = start(launch.server(), NAME, true, limits, Shared::new)?;
        // Only what we serve: forms. No file system, no terminal, no pages to open.
        let client = json!({
            "protocolVersion": VERSION,
            "clientInfo": { "name": "clerse", "title": "Clerse", "version": env!("CARGO_PKG_VERSION") },
            "clientCapabilities": { "elicitation": { "form": {} } },
        });
        let method = "initialize";
        let reply = shared.link.request(method, client).await?;
        let agent = Agent::parse(&reply).ok_or(Error::BadReply { method })?;
        Ok(Self {
            shared,
            process,
            agent,
        })
    }

    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    /// Ends the process: closes its stdin, then kills what is left after [`Limits::stop`].
    pub async fn close(self) {
        self.process.close().await;
    }

    /// Kills the process at once. Every session of it ends, so only when it ignores a stop.
    pub fn kill(&self) {
        self.shared.link.kill();
    }

    /// Opens a session and gives it our settings. Its messages go to the returned
    /// [`SessionEvents`] from the first one on.
    ///
    /// Fails with [`Error::WrongMode`] if the agent then runs in a mode that allows more than
    /// asked. A stricter one is reported in [`Opened`].
    pub async fn open_session(
        &self,
        open: &Open,
        options: &SessionOptions,
    ) -> Result<(Opened, SessionEvents), Error> {
        if let Open::Fork {
            message_id: Some(_),
            ..
        } = open
            && !self.agent.forks_at_message()
        {
            return Err(Error::Refused {
                method: "session/fork",
                error: RpcError {
                    message: "this version cannot fork at an older message".into(),
                    code: REFUSED,
                    data: Value::Null,
                },
            });
        }
        let (method, params) = open.request(options);
        let limits = &self.shared.link.limits;
        let (slot, messages) = inbox(limits.queue);
        let mut events = SessionEvents {
            session_id: String::new(),
            messages,
            shared: self.shared.clone(),
        };
        // Its messages follow the reply at once, so the reader itself must put it in place.
        let (shared, asked) = (self.shared.clone(), open.clone());
        let opens = move |reply: &Value| {
            if let Some(session) = asked.opened(reply) {
                shared.give_session(session, slot);
            }
        };
        let reply = (self.shared.link)
            .call(method, params, Some(Box::new(opens)), limits.open)
            .await?;
        let session_id = open.opened(&reply).ok_or(Error::BadReply { method })?;
        events.session_id = session_id.clone();
        let settings = Settings::parse(&reply);
        match self.configure(&session_id, settings, options).await {
            Ok(settings) => {
                let opened = Opened {
                    session_id,
                    settings,
                };
                Ok((opened, events))
            }
            Err(e) => {
                // Nobody will use it. It has had no prompt, so it can also just stay.
                if self.agent.close {
                    let _ = self.close_session(&session_id).await;
                }
                Err(e)
            }
        }
    }

    /// Changes what differs from `options` in a session with the settings `now`; also for one that
    /// is open already, between its turns. Returns what the agent then reports. After an error the
    /// session may be in any mode: do not send it a message.
    pub async fn configure(
        &self,
        session: &str,
        mut now: Settings,
        options: &SessionOptions,
    ) -> Result<Settings, Error> {
        // The model first: a new one brings its own efforts.
        if let Some(model) = &options.model
            && now.model.as_ref() != Some(model)
        {
            now = self.set(session, Setting::Model, model, now).await?;
        }
        if let Some(effort) = &options.effort
            && now.effort.as_ref() != Some(effort)
            && now.efforts.iter().any(|e| e.id == *effort)
        {
            now = self.set(session, Setting::Effort, effort, now).await?;
        }
        // An agent without modes has nothing to set or to compare.
        if now.mode.is_none() {
            return Ok(now);
        }
        let access = options.access;
        let covered = |now: &Settings| now.mode.as_deref().is_some_and(|m| access.covers(m));
        // Always, although it may say so already: the user's own settings for agy are not ours.
        let set = self.set(session, Setting::Mode, access.mode(), now.clone());
        now = match set.await {
            Ok(set) => set,
            // agy does not offer Auto everywhere.
            Err(Error::Refused { .. }) if access != Access::Ask => {
                self.set(session, Setting::Mode, ASK_MODE, now).await?
            }
            Err(e) => return Err(e),
        };
        if !covered(&now) {
            now = self.set(session, Setting::Mode, ASK_MODE, now).await?;
        }
        match covered(&now) {
            true => Ok(now),
            false => Err(Error::WrongMode(now.mode.unwrap_or_default())),
        }
    }

    async fn set(
        &self,
        session: &str,
        setting: Setting,
        value: &str,
        before: Settings,
    ) -> Result<Settings, Error> {
        let params = json!({ "sessionId": session, "configId": setting.name(), "value": value });
        let link = &self.shared.link;
        let reply = link.request("session/set_config_option", params).await?;
        // Only the reply that opened the session tells the efforts of every model.
        Ok(Settings {
            models: before.models,
            ..Settings::parse(&reply)
        })
    }

    /// Ends a session in the agent, with all it still does in the background. It stays saved.
    pub async fn close_session(&self, session: &str) -> Result<(), Error> {
        let params = json!({ "sessionId": session });
        (self.shared.link.request("session/close", params))
            .await
            .map(drop)
    }

    /// Sends a user message. It starts a turn, or steers the running one. After `Ok` the turn has
    /// exactly one end, or the process is gone.
    pub async fn prompt(&self, session: &str, input: &[Input]) -> Result<(), Error> {
        let link = &self.shared.link;
        let message = prompt(session, input);
        let place = link.place(link.limits.request).await?;
        {
            let mut state = self.shared.state();
            if state.sessions.contains_key(session) {
                let id = link.next_id();
                let open = OpenPrompt {
                    session: session.to_owned(),
                    stopped: false,
                };
                // Before it is sent, and under the lock: its reply must find it.
                state.prompts.insert(id, open);
                place.send(json!({ "id": id, "method": "session/prompt", "params": message }));
                return Ok(());
            }
        }
        Err(link.exit().map_or(Error::NotOpen, Error::Closed))
    }

    /// Stops the turn and waits for its end, whether or not anybody reads the session. The agent
    /// stops the session's background work with it. Its open asks are answered with "cancelled".
    pub async fn interrupt(&self, session: &str) -> Result<(), Error> {
        let link = &self.shared.link;
        let stop = link.limits.stop;
        let place = link.place(stop).await?;
        {
            let mut state = self.shared.state();
            for prompt in state.prompts.values_mut() {
                prompt.stopped |= prompt.session == session;
            }
            let params = json!({ "sessionId": session });
            let cancel = json!({ "method": "session/cancel", "params": params });
            let asks = state.take_asks(session).into_iter().map(cancelled);
            place.send_all(std::iter::once(cancel).chain(asks));
        }
        let ended = async {
            loop {
                let mut change = std::pin::pin!(self.shared.prompt_ended.notified());
                change.as_mut().enable();
                if !(self.shared.state().prompts_of(session)).any(|p| p.stopped) {
                    return;
                }
                change.await;
            }
        };
        let method = "session/cancel";
        (timeout(stop, ended).await).map_err(|_| Error::TimedOut { method })?;
        link.exit().map_or(Ok(()), |exit| Err(Error::Closed(exit)))
    }

    /// Answers an ask that came to the session `session`. After an error other than
    /// [`Error::AskGone`] and [`Error::Closed`] the ask is still open. Cancel safe.
    pub async fn answer(
        &self,
        session: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<(), Error> {
        let link = &self.shared.link;
        // The place in the queue first: from here on nothing can fail between taking the ask and
        // sending its answer.
        let place = link.place(link.limits.request).await?;
        {
            let mut state = self.shared.state();
            if let Some(open) = state.asks.get(&ask).filter(|open| open.session == session) {
                let result = open.request.result(answer).ok_or(Error::WrongAnswer)?;
                place.send(json!({ "id": open.id, "result": result }));
                state.asks.remove(&ask);
                // The agent does not confirm, so the chat hears it from us, and before all that
                // follows from the answer.
                if let Some(slot) = state.sessions.get(session) {
                    let denied = *answer == Answer::Deny;
                    slot.jump(Said {
                        in_turn: true,
                        message: Message::AskGone { ask, denied },
                    });
                }
                return Ok(());
            }
        }
        Err(link.exit().map_or(Error::AskGone, Error::Closed))
    }
}

fn cancelled(ask: OpenAsk) -> Value {
    json!({ "id": ask.id, "result": ask.request.cancelled() })
}

/// The messages of one opened session. Dropping it gives the session up: asks still open are
/// refused, and later messages are thrown away. A running turn goes on: interrupt it.
pub struct SessionEvents {
    session_id: String,
    messages: Inbox<Said>,
    shared: Arc<Shared>,
}

impl SessionEvents {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// The next message; after the last one, why there are no more. Cancel safe.
    pub async fn next(&mut self) -> Result<Said, SessionEnd> {
        self.messages.next().await
    }
}

impl Drop for SessionEvents {
    fn drop(&mut self) {
        let mine = |slot: &Slot<Said>| slot.belongs_to(&self.messages);
        self.shared.forget_session(mine);
    }
}

impl Peer for Shared {
    fn link(&self) -> &Link {
        &self.link
    }

    async fn receive(self: &Arc<Self>, line: &[u8]) {
        match parse_line(line) {
            Incoming::Reply { id, result } => self.replied(id, result).await,
            Incoming::Request { id, request } => match (request.session_id(), &request) {
                (Some(session), _) => self.asked(id, session.to_owned(), request).await,
                (None, AgentRequest::Unsupported { method }) => {
                    self.link.refuse_unserved(id, method);
                }
                (None, _) => self.link.refuse_unread(id),
            },
            Incoming::Update { session_id, update } => {
                let (slot, in_turn) = {
                    let state = self.state();
                    let slot = state.sessions.get(&session_id).cloned();
                    (slot, state.in_turn(&session_id))
                };
                let message = Message::Update(update);
                self.deliver(slot, Said { in_turn, message }).await;
            }
            Incoming::Unreadable(id) => self.link.refuse_unread(id),
            Incoming::Ignored => {}
        }
    }

    fn ended(&self, exit: &Exit) {
        let mut state = self.state();
        for slot in state.sessions.values() {
            slot.end(SessionEnd::Closed(exit.clone()));
        }
        // Dropping the slots wakes the chats.
        *state = State::default();
        drop(state);
        self.prompt_ended.notify_waiters();
    }
}

impl Shared {
    fn new(link: Link) -> Self {
        Self {
            link,
            state: Mutex::default(),
            prompt_ended: Notify::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Gives a session to a chat; an earlier owner loses it.
    fn give_session(&self, session: String, slot: Slot<Said>) {
        let mut state = self.state();
        let gone = match state.sessions.insert(session.clone(), slot) {
            Some(old) => {
                old.end(SessionEnd::Replaced);
                state.take_asks(&session)
            }
            None => Vec::new(),
        };
        drop(state);
        self.refuse_all(gone, NOBODY);
    }

    async fn replied(&self, id: RequestId, result: Result<Value, RpcError>) {
        let ended = {
            let mut state = self.state();
            let prompt = match &id {
                RequestId::Number(id) => state.prompts.remove(id),
                RequestId::Text(_) => None,
            };
            prompt.map(|OpenPrompt { session, stopped }| {
                let last = !state.in_turn(&session);
                let asks = match last {
                    true => state.take_asks(&session),
                    false => Vec::new(),
                };
                let slot = state.sessions.get(&session).cloned();
                (slot, stopped, last, asks)
            })
        };
        let Some((slot, stopped, last, asks)) = ended else {
            return self.link.replied(&id, result);
        };
        self.prompt_ended.notify_waiters();
        self.refuse_all(asks, "the turn is over");
        let message = Message::PromptEnd {
            reply: result,
            stopped,
            last,
        };
        let in_turn = true;
        self.deliver(slot, Said { in_turn, message }).await;
    }

    async fn asked(&self, id: RequestId, session: String, request: AgentRequest) {
        let ask = AskNumber::next();
        let open = OpenAsk {
            id,
            session,
            request,
        };
        let (slot, said) = {
            let mut state = self.state();
            let Some(slot) = state.sessions.get(&open.session).cloned() else {
                drop(state);
                return self.refuse_all(vec![open], NOBODY);
            };
            let in_turn = state.in_turn(&open.session);
            if state.prompts_of(&open.session).any(|p| !p.stopped) {
                let message = Message::Ask(ask, open.request.clone());
                state.asks.insert(ask, open);
                (slot, Said { in_turn, message })
            } else if in_turn {
                // The user has pressed Stop: no new card for that.
                return self.link.refuse_with(cancelled(open));
            } else {
                self.refuse_all(vec![open], "no turn is running");
                let message = Message::Woke;
                (slot, Said { in_turn, message })
            }
        };
        self.deliver(Some(slot), said).await;
    }

    /// Puts a message in the queue of its session's owner, if there is one.
    async fn deliver(&self, slot: Option<Slot<Said>>, said: Said) {
        let Some(slot) = slot else { return };
        if !slot.deliver(said, self.link.limits.stall, NAME).await {
            // An owner that is gone gave the session up (`SessionEvents::drop`), asks included;
            // unless this ask came in between.
            self.forget_session(|s| s.same(&slot));
        }
    }

    /// Takes a session from its owner and refuses what still waits for them.
    fn forget_session(&self, owned: impl Fn(&Slot<Said>) -> bool) {
        let mut state = self.state();
        let Some(session) = (state.sessions.iter())
            .find(|(_, slot)| owned(slot))
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        state.sessions.remove(&session);
        let gone = state.take_asks(&session);
        drop(state);
        self.refuse_all(gone, NOBODY);
    }

    fn refuse_all(&self, asks: Vec<OpenAsk>, why: &str) {
        for ask in asks {
            self.link.refuse(ask.id, REFUSED, why);
        }
    }
}

/// Why an ask without an owner is refused.
const NOBODY: &str = "no chat has this session open";
