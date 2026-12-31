use super::command::Launch;
use super::wire::{
    ASK_MODE, Access, Agent, AgentRequest, Answer, Incoming, Open, Opened, RequestId, RpcError,
    SessionOptions, Setting, Settings, Update, VERSION, parse_line, parse_unread, prompt,
};
use crate::drivers::Users;
use crate::drivers::rpc::inbox::{Inbox, Slot, inbox};
use crate::drivers::rpc::link::{Link, Peer, Running, start};
use crate::drivers::rpc::message::REFUSED;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::timeout;

pub(super) use crate::drivers::rpc::AskNumber;
pub(super) use crate::drivers::rpc::inbox::End as SessionEnd;
pub(super) use crate::drivers::rpc::link::{Error, Exit, Limits};

const NAME: &str = "agy";
const MIN_KEY_END: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Said {
    pub in_turn: bool,
    pub message: Message,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Message {
    Update(Update),
    Ask(AskNumber, AgentRequest),
    AskGone {
        ask: AskNumber,
        denied: bool,
    },
    PromptEnd {
        reply: Result<Value, RpcError>,
        stopped: bool,
        last: bool,
    },
    Woke,
}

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
    prompts: HashMap<i64, OpenPrompt>,
    leaving: HashSet<String>,
}

impl State {
    fn take_asks(&mut self, session: &str) -> Vec<OpenAsk> {
        (self.asks)
            .extract_if(|_, ask| ask.session == session)
            .map(|(_, ask)| ask)
            .collect()
    }

    fn answer(&self, session: &str, ask: AskNumber, answer: &Answer) -> Result<Value, Error> {
        let open = self.asks.get(&ask).filter(|open| open.session == session);
        let open = open.ok_or(Error::AskGone)?;
        let result = open.request.result(answer).ok_or(Error::WrongAnswer)?;
        Ok(json!({ "id": open.id, "result": result }))
    }

    fn take_answer(
        &mut self,
        session: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<Value, Error> {
        let line = self.answer(session, ask, answer)?;
        self.asks.remove(&ask);
        if let Some(slot) = self.sessions.get(session) {
            let denied = *answer == Answer::Deny;
            slot.jump(Said {
                in_turn: true,
                message: Message::AskGone { ask, denied },
            });
        }
        Ok(line)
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
    changed: Notify,
    hangs: AtomicBool,
    closes: AtomicBool,
    runtime: Handle,
    keys: Mutex<Vec<String>>,
}

pub(super) struct Connection {
    shared: Arc<Shared>,
    process: Running,
    agent: Agent,
    pub(crate) users: Users,
}

impl Connection {
    pub(super) async fn open(launch: &Launch, limits: Limits) -> Result<Self, Error> {
        let (shared, process) = start(launch.server(), NAME, true, limits, Shared::new)?;
        let client = json!({
            "protocolVersion": VERSION,
            "clientInfo": { "name": "clerse", "title": "Clerse", "version": env!("CARGO_PKG_VERSION") },
            "clientCapabilities": { "elicitation": { "form": {} } },
        });
        let method = "initialize";
        let reply = shared.link.request(method, client).await?;
        let agent = Agent::parse(&reply).ok_or(Error::BadReply { method })?;
        shared.closes.store(agent.close, Ordering::Relaxed);
        Ok(Self {
            shared,
            process,
            agent,
            users: Users::default(),
        })
    }

    pub(super) fn agent(&self) -> &Agent {
        &self.agent
    }

    pub(super) fn pid(&self) -> Option<u32> {
        self.process.pid()
    }

    pub(super) fn ended(&self) -> Option<Exit> {
        self.shared.link.exit()
    }

    pub(super) fn answers(&self) -> bool {
        !self.shared.hangs.load(Ordering::Relaxed) && self.ended().is_none()
    }

    pub(super) fn has_open(&self, session: &str) -> bool {
        self.shared.state().sessions.contains_key(session)
    }

    pub(super) async fn has_left(&self, session: &str) -> bool {
        let left = self.shared.until(|state| {
            !state.sessions.contains_key(session) && !state.leaving.contains(session)
        });
        timeout(self.shared.link.limits.request, left).await.is_ok()
    }

    #[cfg(test)]
    pub(super) async fn close(self) {
        self.process.close().await;
    }

    pub(super) fn never_tells(&self, key: &str) {
        self.shared.keys().push(key.to_owned());
    }

    pub(super) fn kill(&self) {
        self.shared.link.kill();
    }

    pub(super) async fn open_session(
        &self,
        open: &Open,
        options: &SessionOptions,
    ) -> Result<(Opened, SessionEvents), Error> {
        let (method, params) = open.request(options);
        let limits = &self.shared.link.limits;
        let (slot, messages) = inbox(limits);
        let mut events = SessionEvents {
            session_id: String::new(),
            messages,
            shared: self.shared.clone(),
        };
        let (shared, asked) = (self.shared.clone(), open.clone());
        let opens = move |reply: &Value| {
            if let Some(session) = asked.opened(reply) {
                shared.give_session(session, slot);
            }
        };
        let reply = (self.shared.link)
            .call(method, params, Some(Box::new(opens)), limits.open)
            .await;
        let reply = self.shared.heed(reply)?;
        let session_id = open.opened(&reply).ok_or(Error::BadReply { method })?;
        events.session_id = session_id.clone();
        let settings = Settings::parse(&reply);
        let settings = self.configure(&session_id, settings, options).await?;
        let opened = Opened {
            session_id,
            settings,
        };
        Ok((opened, events))
    }

    pub(super) async fn configure(
        &self,
        session: &str,
        mut now: Settings,
        options: &SessionOptions,
    ) -> Result<Settings, Error> {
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
        let access = options.access;
        let covered = |now: &Settings| now.mode.as_deref().is_some_and(|m| access.covers(m));
        let set = self.set(session, Setting::Mode, access.mode(), now.clone());
        now = match set.await {
            Ok(set) => set,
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
            false => Err(Error::WrongMode(now.mode.unwrap_or("unknown".into()))),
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
        let reply = link.request("session/set_config_option", params).await;
        let reply = self.shared.heed(reply)?;
        Ok(Settings {
            models: before.models,
            ..Settings::parse(&reply)
        })
    }

    pub(super) async fn prompt(&self, session: &str, texts: &[&str]) -> Result<(), Error> {
        self.say(session, prompt(session, texts), false).await
    }

    pub(super) async fn steer(&self, session: &str, text: &str) -> Result<(), Error> {
        self.say(session, prompt(session, &[text]), true).await
    }

    async fn say(&self, session: &str, message: Value, steers: bool) -> Result<(), Error> {
        let link = &self.shared.link;
        let place = self.shared.heed(link.place(link.limits.request).await)?;
        {
            let mut state = self.shared.state();
            let runs = state.prompts_of(session).any(|p| !p.stopped);
            if state.sessions.contains_key(session) && (runs || !steers) {
                let id = link.next_id();
                let open = OpenPrompt {
                    session: session.to_owned(),
                    stopped: false,
                };
                state.prompts.insert(id, open);
                place.send(json!({ "id": id, "method": "session/prompt", "params": message }));
                return Ok(());
            }
        }
        Err(link.exit().map_or(Error::NotOpen, Error::Closed))
    }

    pub(super) async fn interrupt(&self, session: &str) -> Result<(), Error> {
        self.shared.cancel(session).await?;
        let link = &self.shared.link;
        let ended = (self.shared).until(|state| !state.prompts_of(session).any(|p| p.stopped));
        let method = "session/cancel";
        (timeout(link.limits.stop, ended).await).map_err(|_| Error::TimedOut { method })?;
        link.exit().map_or(Ok(()), |exit| Err(Error::Closed(exit)))
    }

    pub(super) async fn answer(
        &self,
        session: &str,
        ask: AskNumber,
        answer: &Answer,
        may: Arc<AtomicBool>,
    ) -> Result<(), Error> {
        let shared = &self.shared;
        let link = &shared.link;
        if *answer == Answer::Deny {
            let no = shared.state().take_answer(session, ask, answer);
            return no.map(|no| link.deny(no)).map_err(|e| link.why(e));
        }
        loop {
            let chat = {
                let state = shared.state();
                let now = state.answer(session, ask, answer).map(drop);
                now.map_err(|e| link.why(e))?;
                state.sessions.get(session).cloned()
            };
            let Some(chat) = chat else {
                return Err(Error::AskGone);
            };
            let unread = Arc::new(AtomicBool::new(false));
            let said = {
                let (peer, chat, unread) = (shared.clone(), chat.clone(), unread.clone());
                let (session, answer, may) = (session.to_owned(), answer.clone(), may.clone());
                link.allow(move || {
                    if chat.unread() {
                        unread.store(true, Ordering::SeqCst);
                        return Err(Error::WrongAnswer);
                    }
                    if !may.load(Ordering::SeqCst) {
                        return Err(Error::WrongAnswer);
                    }
                    peer.state().take_answer(&session, ask, &answer)
                })
            };
            let said = said.await;
            if !unread.load(Ordering::SeqCst) {
                return said.map_err(|e| link.why(e));
            }
            chat.all_read().await;
        }
    }
}

fn cancelled(ask: OpenAsk) -> Value {
    json!({ "id": ask.id, "result": ask.request.cancelled() })
}

pub(super) struct SessionEvents {
    session_id: String,
    messages: Inbox<Said>,
    shared: Arc<Shared>,
}

impl SessionEvents {
    pub(super) fn session_id(&self) -> &str {
        &self.session_id
    }

    pub(super) async fn next(&mut self) -> Result<Said, SessionEnd> {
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
        self.link.reads(line.len());
        let said = match std::str::from_utf8(line) {
            Ok(said) => parse_line(self.without_keys(said).as_bytes()),
            Err(_) => parse_line(line),
        };
        self.take_in(said).await;
    }

    async fn receive_cut(self: &Arc<Self>, start: &[u8], end: &[u8]) {
        match parse_unread(start, end) {
            Incoming::Ignored => self.link.skipped(),
            incoming => self.take_in(incoming).await,
        }
    }

    fn last_words(&self, said: String) -> String {
        let words = self.without_keys(&said);
        let end_of = |key: &String| {
            let mut ends = (MIN_KEY_END..key.len()).rev();
            ends.find(|len| words.starts_with(&key[key.len() - len..]))
        };
        let cut = self.keys().iter().find_map(end_of);
        words[cut.unwrap_or(0)..].to_owned()
    }

    fn ended(&self, exit: &Exit) {
        let mut state = self.state();
        for slot in state.sessions.values() {
            slot.end(SessionEnd::Closed(exit.clone()));
        }
        *state = State::default();
        drop(state);
        self.changed.notify_waiters();
    }
}

impl Shared {
    fn new(link: Link) -> Self {
        Self {
            link,
            state: Mutex::default(),
            changed: Notify::new(),
            hangs: AtomicBool::new(false),
            closes: AtomicBool::new(false),
            runtime: Handle::current(),
            keys: Mutex::default(),
        }
    }

    fn heed<T>(&self, said: Result<T, Error>) -> Result<T, Error> {
        if matches!(said, Err(Error::TimedOut { .. })) {
            self.hangs.store(true, Ordering::Relaxed);
        }
        said
    }

    fn keys(&self) -> MutexGuard<'_, Vec<String>> {
        self.keys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn without_keys<'a>(&self, said: &'a str) -> Cow<'a, str> {
        let mut said = Cow::Borrowed(said);
        for key in self.keys().iter() {
            if said.contains(key) {
                said = Cow::Owned(said.replace(key, "\u{2026}"));
            }
        }
        said
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn until(&self, is_so: impl Fn(&State) -> bool) {
        loop {
            let mut change = std::pin::pin!(self.changed.notified());
            change.as_mut().enable();
            if is_so(&self.state()) {
                return;
            }
            change.await;
        }
    }

    async fn cancel(&self, session: &str) -> Result<(), Error> {
        let place = self.link.place(self.link.limits.stop).await?;
        let mut state = self.state();
        for prompt in state.prompts.values_mut() {
            prompt.stopped |= prompt.session == session;
        }
        let params = json!({ "sessionId": session });
        let cancel = json!({ "method": "session/cancel", "params": params });
        let asks = state.take_asks(session).into_iter().map(cancelled);
        place.send_all(std::iter::once(cancel).chain(asks));
        Ok(())
    }

    fn leave(self: &Arc<Self>, session: String) {
        let shared = self.clone();
        self.runtime.spawn(async move {
            shared.close_left(&session).await;
            shared.state().leaving.remove(&session);
            shared.changed.notify_waiters();
        });
    }

    async fn close_left(&self, session: &str) {
        let (owned, in_turn) = {
            let state = self.state();
            (state.sessions.contains_key(session), state.in_turn(session))
        };
        let (what, done) = match (owned, in_turn) {
            (true, _) => return,
            (_, true) => ("a turn that nobody follows may go on", {
                self.cancel(session).await
            }),
            _ if !self.closes.load(Ordering::Relaxed) => return,
            _ => {
                let params = json!({ "sessionId": session });
                let closed = self.link.request("session/close", params).await;
                ("closing a session", closed.map(drop))
            }
        };
        match done {
            Ok(()) | Err(Error::Closed(_)) => {}
            Err(e) => eprintln!("clerse-daemon: warn: {NAME}: {what}: {}", e.for_log(NAME)),
        }
    }

    async fn take_in(self: &Arc<Self>, incoming: Incoming) {
        match incoming {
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

    async fn replied(self: &Arc<Self>, id: RequestId, result: Result<Value, RpcError>) {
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
                (session, slot, stopped, last, asks)
            })
        };
        let Some((session, slot, stopped, last, asks)) = ended else {
            let opened = result.as_ref().ok().and_then(|r| r["sessionId"].as_str());
            let opened = opened.map(str::to_owned);
            if !self.link.replied(&id, result)
                && let Some(session) = opened
            {
                self.leave(session);
            }
            return;
        };
        self.changed.notify_waiters();
        self.refuse_all(asks, "the turn is over");
        if last && slot.is_none() {
            self.leave(session);
        }
        let message = Message::PromptEnd {
            reply: result,
            stopped,
            last,
        };
        let in_turn = true;
        self.deliver(slot, Said { in_turn, message }).await;
    }

    async fn asked(self: &Arc<Self>, id: RequestId, session: String, request: AgentRequest) {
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
                return self.link.refuse_with(cancelled(open));
            } else {
                self.refuse_all(vec![open], "no turn is running");
                let message = Message::Woke;
                (slot, Said { in_turn, message })
            }
        };
        self.deliver(Some(slot), said).await;
    }

    async fn deliver(self: &Arc<Self>, slot: Option<Slot<Said>>, said: Said) {
        let Some(slot) = slot else { return };
        if !slot.deliver(said, &self.link).await {
            self.forget_session(|s| s.same(&slot));
        }
    }

    fn forget_session(self: &Arc<Self>, owned: impl Fn(&Slot<Said>) -> bool) {
        let mut state = self.state();
        let Some(session) = (state.sessions.iter())
            .find(|(_, slot)| owned(slot))
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        state.sessions.remove(&session);
        state.leaving.insert(session.clone());
        let gone = state.take_asks(&session);
        drop(state);
        self.refuse_all(gone, NOBODY);
        self.leave(session);
    }

    fn refuse_all(&self, asks: Vec<OpenAsk>, why: &str) {
        for ask in asks {
            self.link.refuse(ask.id, REFUSED, why);
        }
    }
}

const NOBODY: &str = "no chat has this session open";

#[cfg(test)]
pub(super) mod tests {
    use super::super::session::Session;
    use super::super::translate::{Event, TurnEnd};
    use super::*;
    use crate::drivers::rpc::link::{self, Lines};
    use std::collections::VecDeque;
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;
    use tokio::sync::mpsc;

    struct Played {
        connection: Arc<Connection>,
        lines: Lines,
        rest: VecDeque<String>,
        refused: mpsc::UnboundedReceiver<String>,
    }

    const SOON: Duration = Duration::from_secs(10);

    fn play(limits: Limits) -> Played {
        let (link, written) = Link::new(NAME, true, limits, 8);
        let shared = Arc::new(Shared::new(link));
        shared.closes.store(true, Ordering::Relaxed);
        let agent = json!({
            "protocolVersion": VERSION,
            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.6.0" },
            "agentCapabilities": { "sessionCapabilities": { "fork": {} } },
        });
        let connection = Connection {
            shared,
            process: Running::nothing(),
            agent: Agent::parse(&agent).unwrap(),
            users: Users::default(),
        };
        Played {
            connection: Arc::new(connection),
            lines: written.lines,
            rest: VecDeque::new(),
            refused: written.refusals,
        }
    }

    fn quick() -> Limits {
        Limits {
            stop: Duration::from_millis(200),
            stall: Duration::from_millis(50),
            queue: 2,
            ..Limits::default()
        }
    }

    fn options(access: Access) -> SessionOptions {
        SessionOptions {
            cwd: "/p".into(),
            also_in: Vec::new(),
            model: None,
            effort: None,
            access,
            mcp_servers: Vec::new(),
        }
    }

    fn in_mode(mode: &str) -> Value {
        if mode == "?" {
            return json!({});
        }
        json!({ "configOptions": [{ "id": "mode", "category": "mode", "currentValue": mode }] })
    }

    fn permission(session: &str, tool: &str) -> Value {
        json!({
            "sessionId": session,
            "toolCall": {
                "toolCallId": tool, "title": "ls", "kind": "execute", "rawInput": { "command": "ls" },
            },
            "options": [
                { "optionId": "yes", "name": "Allow once", "kind": "allow_once" },
                { "optionId": "ever", "name": "Allow always", "kind": "allow_always" },
                { "optionId": "no", "name": "Reject", "kind": "reject_once" },
            ],
        })
    }

    impl Played {
        async fn says(&self, message: Value) {
            let line = message.to_string();
            self.connection.shared.receive(line.as_bytes()).await;
        }

        async fn updates(&self, session: &str, update: Value) {
            let params = json!({ "sessionId": session, "update": update });
            self.says(json!({ "method": "session/update", "params": params }))
                .await;
        }

        async fn text(&self, session: &str, text: &str) {
            let content = json!({ "type": "text", "text": text });
            let update = json!({ "sessionUpdate": "agent_message_chunk", "content": content });
            self.updates(session, update).await;
        }

        async fn asks(&self, id: i64, session: &str) {
            let params = permission(session, "i");
            self.says(
                json!({ "method": "session/request_permission", "params": params, "id": id }),
            )
            .await;
        }

        async fn sent(&mut self) -> Value {
            if self.rest.is_empty() {
                let lines = timeout(SOON, self.lines.recv()).await.expect("a line");
                self.rest.extend(lines.unwrap().lines().map(str::to_owned));
            }
            serde_json::from_str(&self.rest.pop_front().unwrap()).unwrap()
        }

        async fn serves(&mut self, method: &str, mut reply: Value) -> Value {
            let sent = self.sent().await;
            assert_eq!(sent["method"], method, "{sent}");
            reply["id"] = sent["id"].clone();
            self.says(reply).await;
            sent["params"].clone()
        }

        async fn opens_as(
            &mut self,
            session: &str,
            access: Access,
            modes: &[Value],
        ) -> (Result<(Opened, Session), Error>, Vec<Value>) {
            let connection = self.connection.clone();
            let options = options(access);
            let opening =
                tokio::spawn(async move { Session::open(&connection, &Open::New, &options).await });
            let mut reply = in_mode("accept-edits");
            reply["sessionId"] = json!(session);
            (self.serves("session/new", json!({ "result": reply }))).await;
            let mut asked = Vec::new();
            for mode in modes {
                let reply = match mode.as_str() {
                    Some(mode) => json!({ "result": in_mode(mode) }),
                    None => json!({ "error": { "code": -32602, "message": "no" } }),
                };
                let mut params = self.serves("session/set_config_option", reply).await;
                assert_eq!(params["configId"], "mode");
                asked.push(params["value"].take());
            }
            let opened = timeout(SOON, opening).await.expect("opened").unwrap();
            (opened, asked)
        }

        async fn opens(&mut self, session: &str) -> Session {
            let modes = [json!("default")];
            let (opened, _) = self.opens_as(session, Access::Ask, &modes).await;
            opened.unwrap().1
        }

        async fn prompted(&mut self, session: &str) -> Value {
            self.connection.prompt(session, &["hi"]).await.unwrap();
            let sent = self.sent().await;
            assert_eq!(sent["method"], "session/prompt");
            sent["id"].clone()
        }

        async fn ends(&self, prompt: &Value, reason: &str) {
            self.says(json!({ "result": { "stopReason": reason }, "id": prompt }))
                .await;
        }

        fn refusals(&mut self) -> Vec<Value> {
            std::iter::from_fn(|| self.refused.try_recv().ok())
                .map(|l| serde_json::from_str::<Value>(&l).unwrap())
                .inspect(|m| assert!(m["error"]["code"].is_number(), "{m}"))
                .map(|mut m| m["id"].take())
                .collect()
        }

        fn is_quiet(&mut self) {
            assert!(self.rest.is_empty() && self.lines.is_empty());
        }
    }

    async fn next(session: &mut Session) -> Event {
        timeout(SOON, session.next())
            .await
            .expect("an event")
            .unwrap()
    }

    async fn ask_of(session: &mut Session) -> AskNumber {
        loop {
            if let Event::Ask(ask) = next(session).await {
                return ask.id;
            }
        }
    }

    async fn end_of(session: &mut Session) -> TurnEnd {
        loop {
            if let Event::TurnEnd { end, .. } = next(session).await {
                return end;
            }
        }
    }

    #[tokio::test]
    async fn an_answer_goes_to_its_own_ask_once() {
        let mut agy = play(Limits::default());
        let connection = agy.connection.clone();
        let (mut a, mut b) = (agy.opens("a").await, agy.opens("b").await);
        agy.prompted("a").await;
        agy.prompted("b").await;
        agy.asks(1, "a").await;
        let old = ask_of(&mut a).await;
        let yes = json!({ "outcome": { "outcome": "selected", "optionId": "yes" } });
        let (said, sent) = tokio::join!(a.answer(&connection, old, Answer::Allow), agy.sent());
        said.unwrap();
        assert_eq!((&sent["id"], &sent["result"]), (&json!(1), &yes));
        assert_eq!(sent["jsonrpc"], "2.0");
        agy.asks(1, "a").await;
        let new = ask_of(&mut a).await;
        agy.asks(2, "b").await;
        let others = ask_of(&mut b).await;
        for (ask, answer) in [
            (old, Answer::Allow),
            (old, Answer::Deny),
            (others, Answer::Allow),
            (others, Answer::Deny),
        ] {
            let said = a.answer(&connection, ask, answer).await;
            assert_eq!(said, Err(Error::AskGone));
        }
        agy.is_quiet();
        a.answer(&connection, new, Answer::Deny).await.unwrap();
        assert_eq!(agy.sent().await["result"]["outcome"]["optionId"], "no");
    }

    #[tokio::test]
    async fn a_yes_that_waits_to_be_sent_is_only_for_what_was_shown() {
        for (update, sent) in [
            (json!({ "rawInput": { "command": "rm" } }), false),
            (json!({ "status": "pending" }), true),
        ] {
            let mut agy = play(Limits::default());
            let connection = agy.connection.clone();
            let mut session = agy.opens("s").await;
            agy.prompted("s").await;
            agy.asks(1, "s").await;
            let ask = ask_of(&mut session).await;
            let yes = tokio::spawn(session.answer(&connection, ask, Answer::Allow));
            tokio::task::yield_now().await;
            let mut change = update.clone();
            change["sessionUpdate"] = json!("tool_call_update");
            change["toolCallId"] = json!("i");
            agy.updates("s", change).await;
            while timeout(Duration::from_millis(20), session.next())
                .await
                .is_ok()
            {}
            assert!(!yes.is_finished());
            if sent {
                assert_eq!(agy.sent().await["result"]["outcome"]["optionId"], "yes");
                assert_eq!(yes.await.unwrap(), Ok(()));
                continue;
            }
            let nothing = timeout(Duration::from_millis(50), agy.lines.recv()).await;
            assert!(nothing.is_err(), "{nothing:?}");
            assert_eq!(yes.await.unwrap(), Err(Error::WrongAnswer));
            let no = session.answer(&connection, ask, Answer::Deny).await;
            assert_eq!(no, Ok(()), "it is still open");
        }
    }

    #[tokio::test]
    async fn a_yes_waits_until_the_chat_has_read_all_that_came() {
        for (update, sent) in [
            (json!({ "rawInput": { "command": "rm" } }), false),
            (json!({ "status": "pending" }), true),
        ] {
            let mut agy = play(Limits::default());
            let connection = agy.connection.clone();
            let mut session = agy.opens("s").await;
            agy.prompted("s").await;
            agy.asks(1, "s").await;
            let ask = ask_of(&mut session).await;
            let yes = tokio::spawn(session.answer(&connection, ask, Answer::Allow));
            tokio::task::yield_now().await;
            let mut change = update.clone();
            change["sessionUpdate"] = json!("tool_call_update");
            change["toolCallId"] = json!("i");
            agy.updates("s", change).await;
            let early = timeout(Duration::from_millis(50), agy.lines.recv()).await;
            assert!(early.is_err(), "{early:?}");
            assert!(!yes.is_finished());
            while timeout(Duration::from_millis(20), session.next())
                .await
                .is_ok()
            {}
            if sent {
                assert_eq!(agy.sent().await["result"]["outcome"]["optionId"], "yes");
                assert_eq!(yes.await.unwrap(), Ok(()));
            } else {
                let nothing = timeout(Duration::from_millis(50), agy.lines.recv()).await;
                assert!(nothing.is_err(), "{nothing:?}");
                assert_eq!(yes.await.unwrap(), Err(Error::WrongAnswer));
            }
        }
    }

    #[tokio::test]
    async fn a_no_finds_its_way_past_a_full_queue() {
        let mut agy = play(Limits {
            request: Duration::from_millis(50),
            ..Limits::default()
        });
        let connection = agy.connection.clone();
        let mut session = agy.opens("s").await;
        agy.prompted("s").await;
        agy.asks(1, "s").await;
        let ask = ask_of(&mut session).await;
        for _ in 0..8 {
            connection.shared.link.send(json!({})).await.unwrap();
        }
        let yes = session.answer(&connection, ask, Answer::Allow).await;
        assert!(matches!(yes, Err(Error::TimedOut { .. })), "{yes:?}");
        let no = session.answer(&connection, ask, Answer::Deny).await;
        assert_eq!(no, Ok(()));
        let line: Value = serde_json::from_str(&agy.refused.try_recv().unwrap()).unwrap();
        assert_eq!((&line["id"], &line["jsonrpc"]), (&json!(1), &json!("2.0")));
        assert_eq!(line["result"]["outcome"]["optionId"], "no");
    }

    #[tokio::test]
    async fn no_ask_is_lost() {
        let mut agy = play(Limits::default());
        agy.asks(1, "x").await;
        let mut session = agy.opens("s").await;
        agy.asks(2, "s").await;
        agy.asks(3, "s").await;
        assert_eq!(next(&mut session).await, Event::SelfTurn);
        let params = json!({ "sessionId": "s", "path": "/etc/passwd" });
        agy.says(json!({ "method": "fs/read_text_file", "params": params, "id": 4 }))
            .await;
        let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
        let line = format!(r#"{{"method":"session/request_permission","params":{deep},"id":5}}"#);
        agy.connection.shared.receive(line.as_bytes()).await;
        assert_eq!(agy.refusals(), [1, 2, 3, 4, 5]);
        let prompt = agy.prompted("s").await;
        agy.asks(6, "s").await;
        let ask = ask_of(&mut session).await;
        agy.ends(&prompt, "end_turn").await;
        assert_eq!(agy.refusals(), [6]);
        let late = session.answer(&agy.connection, ask, Answer::Allow).await;
        assert_eq!(late, Err(Error::AskGone));
        agy.prompted("s").await;
        agy.asks(7, "s").await;
        drop(session);
        assert_eq!(agy.refusals(), [7]);
    }

    #[tokio::test]
    async fn stop_does_not_depend_on_a_reader() {
        let mut agy = play(Limits {
            stop: SOON,
            queue: 64,
            ..quick()
        });
        let mut session = agy.opens("s").await;
        let prompt = agy.prompted("s").await;
        agy.asks(1, "s").await;
        let connection = agy.connection.clone();
        let stop = tokio::spawn(async move { connection.interrupt("s").await });
        let cancel = agy.sent().await;
        assert_eq!(cancel["method"], "session/cancel");
        assert_eq!(cancel["params"], json!({ "sessionId": "s" }));
        let cancelled = json!({ "outcome": { "outcome": "cancelled" } });
        let answer = agy.sent().await;
        assert_eq!((&answer["id"], &answer["result"]), (&json!(1), &cancelled));
        agy.asks(2, "s").await;
        let answer = agy.refused.try_recv().unwrap();
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!((&answer["id"], &answer["result"]), (&json!(2), &cancelled));
        assert!(!stop.is_finished());
        agy.ends(&prompt, "cancelled").await;
        timeout(SOON, stop).await.unwrap().unwrap().unwrap();
        let ask = ask_of(&mut session).await;
        assert_eq!(end_of(&mut session).await, TurnEnd::Interrupted);
        let late = session.answer(&agy.connection, ask, Answer::Allow).await;
        assert_eq!(late, Err(Error::AskGone));
        agy.is_quiet();
    }

    #[tokio::test]
    async fn an_agent_that_ignores_a_stop_is_reported() {
        let mut agy = play(quick());
        let _session = agy.opens("s").await;
        agy.prompted("s").await;
        let method = "session/cancel";
        let stopped = agy.connection.interrupt("s").await;
        assert_eq!(stopped, Err(Error::TimedOut { method }));
    }

    #[tokio::test]
    async fn a_turn_that_nobody_follows_is_stopped_and_its_session_closed() {
        let mut agy = play(Limits::default());
        let session = agy.opens("s").await;
        let prompt = agy.prompted("s").await;
        drop(session);
        assert_eq!(agy.sent().await["method"], "session/cancel");
        agy.ends(&prompt, "cancelled").await;
        let closed = agy.serves("session/close", json!({ "result": {} })).await;
        assert_eq!(closed, json!({ "sessionId": "s" }));
        let other = agy.opens("o").await;
        agy.prompted("o").await;
        agy.is_quiet();
        drop(other);
    }

    #[tokio::test]
    async fn a_session_has_left_only_when_agy_answered_that_it_is_closed() {
        let mut agy = play(Limits::default());
        let session = agy.opens("one").await;
        let connection = agy.connection.clone();
        let mut left = std::pin::pin!(connection.has_left("one"));
        let mut waits = async || {
            let mut look = |cx: &mut std::task::Context| left.as_mut().poll(cx).is_pending();
            std::future::poll_fn(|cx| std::task::Poll::Ready(look(cx))).await
        };
        assert!(waits().await, "a chat has it open");
        drop(session);
        assert!(waits().await, "nothing is said to agy yet");
        let close = agy.sent().await;
        assert_eq!(close["method"], "session/close");
        assert!(waits().await, "agy has not answered");
        agy.says(json!({ "id": close["id"], "result": {} })).await;
        assert!(timeout(SOON, left).await.expect("it is closed"));
    }

    #[tokio::test]
    async fn a_chat_that_does_not_read_holds_up_nobody() {
        let mut agy = play(quick());
        let mut slow = agy.opens("slow").await;
        let mut other = agy.opens("other").await;
        agy.prompted("slow").await;
        let prompt = agy.prompted("other").await;
        for _ in 0..3 {
            agy.text("slow", "x").await;
        }
        assert_eq!(agy.sent().await["method"], "session/cancel");
        agy.ends(&prompt, "end_turn").await;
        assert_eq!(end_of(&mut other).await, TurnEnd::Completed);
        let ended = loop {
            if let Err(end) = timeout(SOON, slow.next()).await.unwrap() {
                break end;
            }
        };
        assert_eq!(ended, SessionEnd::TooSlow);
    }

    #[tokio::test]
    async fn the_mode_is_read_back() {
        let refused = Value::Null;
        for (access, says, asked, mode) in [
            (
                Access::Ask,
                vec!["default"],
                vec!["default"],
                Some("default"),
            ),
            (Access::Auto, vec!["auto"], vec!["auto"], Some("auto")),
            (Access::Auto, vec!["default"], vec!["auto"], Some("default")),
            (
                Access::Auto,
                vec!["accept-edits", "default"],
                vec!["auto", "default"],
                Some("default"),
            ),
            (
                Access::Auto,
                vec!["", "default"],
                vec!["auto", "default"],
                Some("default"),
            ),
            (
                Access::Ask,
                vec!["accept-edits", "accept-edits"],
                vec!["default", "default"],
                None,
            ),
            (
                Access::Auto,
                vec!["yolo", "yolo"],
                vec!["auto", "default"],
                None,
            ),
            (
                Access::Ask,
                vec!["?", "?"],
                vec!["default", "default"],
                None,
            ),
        ] {
            let mut agy = play(Limits::default());
            let says: Vec<Value> = (says.into_iter())
                .map(|mode| match mode {
                    "" => refused.clone(),
                    mode => json!(mode),
                })
                .collect();
            let (opened, sent) = agy.opens_as("s", access, &says).await;
            assert_eq!(sent, asked);
            match (opened, mode) {
                (Ok((opened, _)), Some(mode)) => {
                    assert_eq!(opened.settings.mode.as_deref(), Some(mode));
                }
                (Err(Error::WrongMode(_)), None) => {
                    agy.serves("session/close", json!({ "result": {} })).await;
                }
                (opened, _) => panic!("{:?}, not {mode:?}", opened.map(|(o, _)| o)),
            }
        }
    }

    #[tokio::test]
    async fn a_steered_turn_has_one_end() {
        let mut agy = play(Limits::default());
        let mut session = agy.opens("s").await;
        let first = agy.prompted("s").await;
        let second = agy.prompted("s").await;
        agy.ends(&first, "end_turn").await;
        agy.text("s", "more").await;
        agy.ends(&second, "end_turn").await;
        let mut seen = Vec::new();
        while !matches!(seen.last(), Some(Event::TurnEnd { .. })) {
            seen.push(next(&mut session).await);
        }
        let starts = seen.iter().filter(|e| matches!(e, Event::TurnStart { .. }));
        assert_eq!(starts.count(), 1);
        assert!(seen.contains(&Event::Text("more".into())));
    }

    #[tokio::test]
    async fn a_huge_line_is_not_lost_when_it_matters() {
        let mut agy = play(Limits::default());
        let mut session = agy.opens("s").await;
        let prompt = agy.prompted("s").await;
        agy.asks(1, "s").await;
        let ask = ask_of(&mut session).await;
        let long = "x".repeat(500);
        let update =
            format!(r#"{{"method":"session/update","params":{{"sessionId":"s","u":"{long}"}}}}"#);
        let request = format!(r#"{{"method":"x","params":{{"a":"{long}"}},"id":3}}"#);
        let end = format!(r#"{{"result":{{"a":"{long}"}},"id":{prompt}}}"#);
        let connection = agy.connection.clone();
        let feed = async |text: String| {
            let (mut stdin, stdout) = tokio::io::duplex(64);
            let read = link::read_lines(stdout, 200, connection.shared.clone());
            let write = async move { stdin.write_all(text.as_bytes()).await.unwrap() };
            tokio::join!(read, write);
        };
        feed(format!("{update}\n{request}\n")).await;
        assert_eq!(agy.refusals(), [3]);
        assert!(
            timeout(Duration::from_millis(20), session.next())
                .await
                .is_err()
        );
        let allow = session.answer(&connection, ask, Answer::Allow).await;
        assert_eq!(allow, Err(Error::WrongAnswer));
        feed(format!("{end}\n")).await;
        assert_eq!(end_of(&mut session).await, TurnEnd::Completed);
    }

    #[tokio::test]
    async fn a_refused_close_is_logged_without_the_words_of_agy() {
        let mut agy = play(Limits::default());
        drop(agy.opens("s").await);
        crate::log::take_said();
        let refusal = json!({ "error": { "code": -32603, "message": "Quittenbaum" } });
        agy.serves("session/close", refusal).await;
        let line = async {
            loop {
                if let Some(line) = crate::log::take_said().pop() {
                    return line;
                }
                tokio::task::yield_now().await;
            }
        };
        let line = timeout(SOON, line).await.expect("a line");
        let refused = "closing a session: agy refused session/close (-32603)";
        assert_eq!(line, format!("clerse-daemon: warn: agy: {refused}"));
    }
}
