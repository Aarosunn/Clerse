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

use super::command::{Launch, path_text};
use super::translate::{DEFAULT_LIMIT, LimitWindow, limit_windows};
use super::wire::{
    Access, Answer, FileChange, Incoming, Input, Item, Model, Open, Opened, RateLimits, RequestId,
    Rights, ServerRequest, Status, ThreadEvent, ThreadOptions, Turn, TurnStart, parse_line,
    parse_unread, same_turn,
};
use crate::drivers::Users;
use crate::drivers::rpc::inbox::{Inbox, Slot, inbox};
use crate::drivers::rpc::link::{Link, Peer, Running, start};
use crate::drivers::rpc::message::REFUSED;
use crate::features::agent_tools::SERVER;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use tokio::runtime::Handle;
use tokio::sync::{Notify, oneshot, watch};
use tokio::time::timeout;

pub use crate::drivers::rpc::AskNumber;
pub use crate::drivers::rpc::inbox::End as ThreadEnd;
pub use crate::drivers::rpc::link::{Error, Exit, Limits};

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

impl OpenAsk {
    /// The edit it asks about. What that changes is not in the ask itself.
    fn edit(&self) -> Option<&str> {
        match &self.request {
            ServerRequest::FileChange(ask) => Some(&ask.item_id),
            _ => None,
        }
    }
}

/// What the running edit `item` of `thread` would change, as Codex said it last.
fn edit<'a>(
    turns: &'a HashMap<String, RunningTurn>,
    thread: &str,
    item: &str,
) -> Option<&'a Vec<FileChange>> {
    turns.get(thread)?.edits.get(item)
}

#[derive(Default)]
struct RunningTurn {
    /// Empty: a command or an edit came before the turn's start.
    id: String,
    commands: Vec<RunningCommand>,
    /// By item.
    edits: HashMap<String, Vec<FileChange>>,
    /// We asked Codex to stop it.
    stopped: bool,
}

#[derive(Clone)]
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
    /// What runs on after its turn, by thread.
    left_running: HashMap<String, Vec<RunningCommand>>,
    /// Commands (thread, item) that we end, of stopped turns and closed chats, and that did not
    /// report their end yet.
    stopping: HashSet<(String, String)>,
    /// Threads whose turn we asked for and that did not start yet.
    starting: HashSet<String>,
    /// Threads whose chat gave them up. What still starts in them is stopped.
    left: HashSet<String>,
    /// Who waits for the new settings of a thread.
    settings: HashMap<String, oneshot::Sender<Value>>,
    /// New threads that do not have their access yet ([`Open::widen`]): what they say of it is of no
    /// use to a chat.
    narrow: HashSet<String>,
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

    /// Keeps the turns, their commands and their edits. Returns the asks that a new turn leaves without an
    /// answer. The translator goes by the same rules (`turn_start`).
    fn note(&mut self, thread_id: &str, event: &ThreadEvent) -> Vec<RequestId> {
        match event {
            ThreadEvent::TurnStarted { turn_id } => {
                let turn = self.turns.entry(thread_id.to_owned()).or_default();
                if !same_turn(&turn.id, turn_id) {
                    // The end of the turn before was lost. Its commands are not this one's.
                    let new = RunningTurn {
                        id: turn_id.clone(),
                        ..RunningTurn::default()
                    };
                    let old = std::mem::replace(turn, new);
                    self.leave_running(thread_id, old.commands);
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
            ThreadEvent::ItemStarted(Item::FileChange { id, changes, .. }) => {
                let turn = self.turns.entry(thread_id.to_owned()).or_default();
                turn.edits.insert(id.clone(), changes.clone());
            }
            ThreadEvent::PatchUpdated { item_id, changes } => {
                let turn = self.turns.get_mut(thread_id);
                if let Some(edit) = turn.and_then(|t| t.edits.get_mut(item_id)) {
                    edit.clone_from(changes);
                }
            }
            ThreadEvent::ItemCompleted(Item::FileChange { id, .. }) => {
                if let Some(turn) = self.turns.get_mut(thread_id) {
                    turn.edits.remove(id);
                }
            }
            ThreadEvent::ItemCompleted(Item::CommandExecution { id, .. }) => {
                self.stopping.remove(&(thread_id.to_owned(), id.clone()));
                if let Some(left) = self.left_running.get_mut(thread_id) {
                    left.retain(|c| c.item_id != *id);
                }
                if let Some(turn) = self.turns.get_mut(thread_id) {
                    turn.commands.retain(|c| c.item_id != *id);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Codex now says that the edit `item` changes something else than before. A yes to what a card
    /// showed must not count for that, also not one that is on its way. So every ask about it that
    /// has no answer yet goes on under a new number, and is asked again. Returns both numbers.
    fn ask_again(
        &mut self,
        thread_id: &str,
        item: &str,
    ) -> Vec<(AskNumber, AskNumber, ServerRequest)> {
        let about =
            |ask: &OpenAsk| !ask.answered && ask.from == thread_id && ask.edit() == Some(item);
        let asks: Vec<_> = self.asks.extract_if(|_, ask| about(ask)).collect();
        let renew = |(old, ask): (AskNumber, OpenAsk)| {
            let (new, request) = (AskNumber::next(), ask.request.clone());
            self.asks.insert(new, ask);
            (old, new, request)
        };
        asks.into_iter().map(renew).collect()
    }

    /// `commands` of `thread` go on without a turn.
    fn leave_running(&mut self, thread: &str, commands: Vec<RunningCommand>) {
        if !commands.is_empty() {
            let left = self.left_running.entry(thread.to_owned()).or_default();
            left.extend(commands);
        }
    }

    /// What was left running in an opened thread and its subagents, by thread, to be ended.
    fn end_left(&mut self, root: &str) -> Vec<(String, Vec<RunningCommand>)> {
        let threads: Vec<_> = (self.left_running.keys())
            .filter(|thread| self.root(thread) == root)
            .cloned()
            .collect();
        let left: Vec<_> = (threads.iter())
            .filter_map(|thread| self.left_running.remove_entry(thread))
            .filter(|(_, commands)| !commands.is_empty())
            .collect();
        for (thread, commands) in &left {
            self.ends(thread, commands);
        }
        left
    }

    /// From now on we end `commands` of `thread`.
    fn ends(&mut self, thread: &str, commands: &[RunningCommand]) {
        let items = commands.iter().map(|c| c.item_id.clone());
        (self.stopping).extend(items.map(|item| (thread.to_owned(), item)));
    }

    /// The turns (thread, turn) that run in an opened thread and its subagents, to be stopped.
    fn stop_all(&mut self, root: &str) -> Vec<(String, String)> {
        let threads: Vec<_> = (self.turns.keys())
            .filter(|thread| self.root(thread) == root)
            .cloned()
            .collect();
        (threads.iter())
            .filter_map(|thread| self.stop(thread))
            .collect()
    }

    /// The turn that runs in `thread`, to be stopped. `None`: there is none, or it was stopped
    /// before, or its start is still to come.
    fn stop(&mut self, thread: &str) -> Option<(String, String)> {
        let turn = self.turns.get_mut(thread)?;
        if turn.stopped || turn.id.is_empty() {
            return None;
        }
        turn.stopped = true;
        Some((thread.to_owned(), turn.id.clone()))
    }

    /// Does nobody follow a turn that starts now in `thread`? Its chat gave it up, or it is a
    /// subagent whose parent has no turn any more.
    fn unfollowed(&self, thread: &str, root: &str) -> bool {
        self.left.contains(root) || (thread != root && !self.turns.contains_key(root))
    }

    /// May Codex unload this thread? While something of it runs we still need its messages: they
    /// end its commands.
    fn done_with(&self, root: &str) -> bool {
        self.left.contains(root)
            && !self.starting.contains(root)
            && !self.turns.keys().any(|thread| self.root(thread) == root)
            && !self.is_stopping(root)
    }

    /// Are commands of this opened thread, or of its subagents, being ended?
    fn is_stopping(&self, root: &str) -> bool {
        (self.stopping.iter()).any(|(thread, _)| self.root(thread) == root)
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

struct Shared {
    link: Link,
    state: Mutex<State>,
    /// Commands that had to end were ended, or could not be.
    commands_ended: Notify,
    windows: watch::Sender<Vec<LimitWindow>>,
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

    /// Opens a thread. Its messages, and those of its subagents, go to the returned
    /// [`ThreadEvents`] from the first one on.
    ///
    /// [`Error::OtherRights`] if Codex does not give exactly the access asked for, or if a new thread
    /// marks a folder as trusted: that would let the folder's own settings change later chats.
    pub async fn open_thread(
        &self,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<(Opened, ThreadEvents), Error> {
        let trusted = match open {
            Open::New { .. } => self.trusted_folders(options).await?,
            Open::Resume { .. } | Open::Fork { .. } => None, // these never mark one (recorded)
        };
        let mut asked = options.clone();
        if options.access == Access::Aside {
            self.turn_tools_off(&mut asked).await?;
        }
        let (method, params) = open.request(&asked);
        let limits = &self.shared.link.limits;
        let (slot, messages) = inbox(limits);
        let mut events = ThreadEvents {
            thread_id: String::new(),
            messages,
            shared: self.shared.clone(),
        };
        // Its messages follow the reply at once, so the reader itself must put it in place.
        let shared = self.shared.clone();
        let narrow = open.widen(options.access, "").is_some();
        let opens = move |result: &Value| {
            if let Some(thread_id) = result["thread"]["id"].as_str() {
                if narrow {
                    shared.state().narrow.insert(thread_id.to_owned());
                }
                shared.give_thread(thread_id, slot);
            }
        };
        let reply = (self.shared.link)
            .call(method, params, Some(Box::new(opens)), limits.open)
            .await?;
        let mut opened = Opened::parse(&reply).ok_or(Error::BadReply { method })?;
        events.thread_id = opened.thread_id.clone();
        // From here on an error drops `events`, which gives the thread up.
        let settings;
        let rights = match open.widen(options.access, &opened.thread_id) {
            Some(params) => {
                settings = self.shared.change(&opened.thread_id, params).await?;
                Rights::settings(&settings)
            }
            None => Rights::opened(&reply),
        };
        let mut differs = options.access.differs(&rights);
        opened.cwd = rights.cwd.clone();
        if let Some(before) = trusted {
            let now = self.trusted_folders(options).await?.unwrap_or_default();
            let marked = now.difference(&before);
            differs.extend(marked.map(|f| format!("it now trusts {f} in your Codex settings")));
        }
        if options.access == Access::Aside {
            differs.extend(self.servers_on(&opened.thread_id).await?);
        }
        if !differs.is_empty() {
            return Err(Error::OtherRights(differs));
        }
        opened.access = Some(options.access);
        Ok((opened, events))
    }

    /// The user's Codex config as it holds in a folder. It can have keys of theirs: take what is
    /// needed, never log or keep it.
    async fn config(&self, options: &ThreadOptions) -> Result<Value, Error> {
        let params = json!({ "cwd": path_text(&options.cwd) });
        let mut reply = self.request("config/read", params).await?;
        Ok(take(&mut reply, "config"))
    }

    /// Asks for a thread without the tools that the sandbox does not hold: those of MCP servers (the
    /// user's own, those of apps and plugins, and ours), the web search and the making of images.
    /// Whether that worked, [`Self::servers_on`] says for the servers; for the other two nothing does.
    async fn turn_tools_off(&self, options: &mut ThreadOptions) -> Result<(), Error> {
        let config = match self.config(options).await {
            Ok(config) => config,
            Err(e) if e.not_served() => Value::Null,
            Err(e) => return Err(e),
        };
        let servers = config["mcp_servers"].as_object().into_iter().flatten();
        let mut off: Map<_, _> = servers
            .map(|(name, _)| (name.clone(), json!({ "enabled": false })))
            .collect();
        // No config names ours, and Codex takes no server without a command. This one does nothing,
        // should it be started all the same.
        off.entry(SERVER)
            .or_insert_with(|| json!({ "command": "true", "enabled": false }));
        let features = json!({
            "apps": false,
            "plugins": false,
            "image_generation": false,
            "standalone_web_search": false,
        });
        options.config.insert("mcp_servers".into(), off.into());
        options.config.insert("features".into(), features);
        options
            .config
            .insert("web_search".into(), "disabled".into());
        Ok(())
    }

    /// What a thread has of MCP servers, in words. Empty: no tool, and none to come.
    async fn servers_on(&self, thread: &str) -> Result<Vec<String>, Error> {
        let params = json!({ "threadId": thread, "detail": "toolsAndAuthOnly" });
        let servers = match self.shared.list("mcpServerStatus/list", params).await {
            Ok(servers) => servers,
            Err(e) if e.not_served() => {
                return Ok(vec!["it does not say which MCP servers it uses".into()]);
            }
            Err(e) => return Err(e),
        };
        // Without tools it may be starting: with an error instead of them, or by its status. One
        // without a status is not said to be off.
        let no_tools = |s: &Value| s["tools"].as_object().is_some_and(Map::is_empty);
        let off = |s: &Value| {
            no_tools(s)
                && s["toolsError"].is_null()
                && (s["runtimeStatus"].as_str()).is_some_and(|now| STOPPED.contains(&now))
        };
        let on = servers.iter().filter(|s| !off(s));
        Ok(on
            .map(|s| match &s["runtimeStatus"] {
                Value::Null if no_tools(s) => {
                    format!("the MCP server {} may be on: Codex does not say", s["name"])
                }
                Value::Null => format!("the MCP server {} is on", s["name"]),
                now => format!("the MCP server {} is not off but {now}", s["name"]),
            })
            .collect())
    }

    /// The folders the user's Codex config trusts. `None`: this Codex cannot say.
    async fn trusted_folders(
        &self,
        options: &ThreadOptions,
    ) -> Result<Option<BTreeSet<String>>, Error> {
        let config = match self.config(options).await {
            Ok(config) => config,
            Err(e) if e.not_served() => {
                let what = "cannot check that a new chat leaves its folder untrusted";
                self.shared.unchecked.call_once(|| warn(what, &e));
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let folders = config["projects"].as_object().into_iter().flatten();
        let trusted = folders.filter(|(_, folder)| folder["trust_level"] == "trusted");
        Ok(Some(trusted.map(|(path, _)| path.clone()).collect()))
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
    /// [`Error::AskGone`] and [`Error::Closed`] the ask is still open. Cancel safe.
    ///
    /// The place in the queue can take long: after a Stop meanwhile only a no goes out.
    ///
    /// It cannot tell whether a card could show all that `Allow` allows: call `Session::answer`.
    /// That it is still the same, `ask` says by itself ([`State::ask_again`]).
    pub(super) async fn answer(
        &self,
        thread: &str,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<(), Error> {
        // The place in the queue first: from here on nothing can fail between taking the ask and
        // sending its answer.
        let link = &self.shared.link;
        let place = link.place(link.limits.request).await?;
        {
            let mut state = self.shared.state();
            let State { asks, turns, .. } = &mut *state;
            let open = (asks.get_mut(&ask)).filter(|o| o.root == thread && !o.answered);
            let stopped = |of: &str| turns.get(of).is_some_and(|turn| turn.stopped);
            let late = |o: &OpenAsk| stopped(&o.from) || stopped(&o.root);
            let open = open.filter(|o| *answer == Answer::Deny || !late(o));
            if let Some(open) = open {
                let over = |item| edit(turns, &open.from, item).is_none();
                if *answer == Answer::Allow && open.edit().is_some_and(over) {
                    return Err(Error::WrongAnswer);
                }
                let result = open.request.result(answer).ok_or(Error::WrongAnswer)?;
                open.answered = true;
                place.send(json!({ "id": open.id, "result": result }));
                if *answer != Answer::Deny {
                    link.command_changes(); // it may be one that is allowed
                }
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
    #[cfg(test)]
    pub fn limits(&self) -> watch::Receiver<Vec<LimitWindow>> {
        self.shared.windows.subscribe()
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
        self.link.reads(line.len());
        self.take_in(parse_line(line)).await;
    }

    async fn receive_cut(self: &Arc<Self>, start: &[u8], end: &[u8]) {
        match parse_unread(start, end) {
            Incoming::Ignored => self.link.skipped(),
            incoming => self.take_in(incoming).await,
        }
    }

    fn ended(&self, exit: &Exit) {
        let mut state = self.state();
        for slot in state.threads.values() {
            slot.end(ThreadEnd::Closed(exit.clone()));
        }
        self.commands_ended.notify_waiters();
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

    async fn interrupt(&self, thread: &str, turn_id: &str) -> Result<(), Error> {
        let params = json!({ "threadId": thread, "turnId": turn_id });
        let limit = self.link.limits.stop;
        (self.link.call("turn/interrupt", params, None, limit))
            .await
            .map(drop)
    }

    /// Stops turns that nobody follows. Never waits. Their ends come as always, and end their
    /// commands.
    fn stop_turns(self: &Arc<Self>, turns: Vec<(String, String)>) {
        for (thread, turn) in turns {
            let shared = self.clone();
            self.runtime.spawn(async move {
                match shared.interrupt(&thread, &turn).await {
                    Ok(()) | Err(Error::Closed(_)) => {}
                    Err(e) => warn("a turn that nobody follows may go on", &e),
                }
            });
        }
    }

    /// Lets Codex unload a thread that its chat gave up, if nothing of it runs; it stays saved.
    fn leave(self: &Arc<Self>, root: &str) {
        if !self.state().done_with(root) {
            return;
        }
        let (shared, root) = (self.clone(), root.to_owned());
        self.runtime.spawn(async move {
            // It may have been opened again meanwhile.
            if !shared.state().done_with(&root) {
                return;
            }
            let params = json!({ "threadId": root });
            match shared.link.request("thread/unsubscribe", params).await {
                Ok(_) | Err(Error::Closed(_)) => {}
                Err(e) => warn("unloading a thread", &e),
            }
        });
    }

    /// Ends `commands` of `thread` ([`State::ends`]) beside the reader, which must bring the replies.
    fn end_soon(self: &Arc<Self>, root: String, thread: String, commands: Vec<RunningCommand>) {
        let shared = self.clone();
        self.runtime.spawn(async move {
            shared.end_commands(thread, commands).await;
            shared.commands_ended.notify_waiters();
            shared.leave(&root);
        });
    }

    /// Ends what an interrupted turn or a closed chat left running, and nothing else. Tells the chat
    /// what may run on: it has already heard that the turn is stopped.
    async fn end_commands(&self, thread: String, commands: Vec<RunningCommand>) {
        let ended = self.end_each(&thread, &commands).await;
        let item = |id: &str| (thread.clone(), id.to_owned());
        let (left, slot) = {
            let mut state = self.state();
            for id in &ended {
                state.stopping.remove(&item(id));
            }
            // Gone from there: it reported its own end meanwhile, or the process is gone.
            let left: Vec<_> = (commands.into_iter())
                .filter(|c| state.stopping.contains(&item(&c.item_id)))
                .collect();
            let slot = state.threads.get(&state.root(&thread)).cloned();
            if slot.is_some() {
                state.leave_running(&thread, left.clone());
            }
            let left: Vec<_> = left.into_iter().map(|c| c.item_id).collect();
            (left, slot)
        };
        if left.is_empty() {
            return;
        }
        eprintln!("clerse-daemon: warn: codex: ended commands may run on: {left:?}");
        let told = slot.is_some();
        if let Some(slot) = slot {
            let routed = Routed {
                thread_id: thread.clone(),
                message: Message::StillRunning(left.clone()),
            };
            // Not the reader: this may wait, and holds nobody back. A chat that does not read for
            // so long loses its place anyway.
            slot.queue(routed, self.link.limits.request).await;
        }
        // Only now: who waits for the end of this finds the word about it in the queue
        // ([`Connection::commands_ended`]). A chat that was closed meanwhile has them ended again.
        let mut state = self.state();
        for id in &left {
            let there = state.left_running.get(&thread);
            if !told || there.is_some_and(|there| there.iter().any(|c| c.item_id == *id)) {
                state.stopping.remove(&item(id));
            }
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
        let failed = |e: Error| warn("ending a command", &e);
        if !unnamed.is_empty() {
            match self.terminals(thread).await {
                Ok(mut listed) => named.extend(
                    (unnamed.into_iter()).filter_map(|item| listed.remove_entry(item.as_str())),
                ),
                Err(e) if e.not_served() => return self.end_all_commands(thread, commands).await,
                Err(e) => failed(e),
            }
        }
        let mut ended = Vec::new();
        for (item, terminal) in named {
            match self.terminate(thread, &terminal).await {
                Ok(true) => ended.push(item),
                // It was not there. If it has ended by itself, it says so.
                Ok(false) => {}
                Err(e) if e.not_served() => return self.end_all_commands(thread, commands).await,
                Err(e) => failed(e),
            }
        }
        ended
    }

    /// What Codex lists as running in the background of `thread`: its name for the terminal, by item.
    async fn terminals(&self, thread: &str) -> Result<HashMap<String, String>, Error> {
        let method = "thread/backgroundTerminals/list";
        let listed = self.list(method, json!({ "threadId": thread })).await?;
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let entries = listed.iter();
        Ok(entries
            .filter_map(|t| Some((text(&t["itemId"])?, text(&t["processId"])?)))
            .collect())
    }

    /// Ends one command. `false`: Codex has none of that name.
    async fn terminate(&self, thread: &str, terminal: &str) -> Result<bool, Error> {
        let params = json!({ "threadId": thread, "processId": terminal });
        let method = "thread/backgroundTerminals/terminate";
        let reply = self.link.request(method, params).await?;
        Ok(reply["terminated"] == true)
    }

    /// Only for a Codex that cannot end single commands: a stopped turn must not go on working,
    /// even if the thread's older commands end with it.
    async fn end_all_commands(&self, thread: &str, commands: &[RunningCommand]) -> Vec<String> {
        let params = json!({ "threadId": thread });
        let method = "thread/backgroundTerminals/clean";
        match self.link.request(method, params).await {
            Ok(_) => commands.iter().map(|c| c.item_id.clone()).collect(),
            Err(e) => {
                warn("ending all commands", &e);
                Vec::new()
            }
        }
    }

    async fn take_in(self: &Arc<Self>, incoming: Incoming) {
        match incoming {
            Incoming::Reply { id, result } => {
                self.link.replied(&id, result);
            }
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
            Incoming::UnreadReply(id) => self.link.replied_unread(&id),
            Incoming::Ignored => {}
        }
    }

    /// Gives a thread to a chat; an earlier owner loses it.
    fn give_thread(&self, thread_id: &str, slot: Slot<Routed>) {
        let mut gone = Vec::new();
        let mut state = self.state();
        state.left.remove(thread_id);
        if let Some(old) = state.threads.insert(thread_id.to_owned(), slot) {
            old.end(ThreadEnd::Replaced);
            gone = state.take_asks(|ask| ask.root == thread_id);
        }
        drop(state);
        self.refuse_unowned(gone);
    }

    async fn asked(self: &Arc<Self>, id: RequestId, from: String, request: ServerRequest) {
        if self.asked_twice(&id).await {
            return;
        }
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
        if let ThreadEvent::Settings(settings) = &event {
            let mut state = self.state();
            if let Some(tell) = state.settings.remove(&thread_id) {
                // From here on every change is for the chat.
                state.narrow.remove(&thread_id);
                let _ = tell.send(settings.clone());
                return;
            }
            if state.narrow.contains(&thread_id) {
                return;
            }
        }
        if let ThreadEvent::ItemStarted(Item::CommandExecution { .. })
        | ThreadEvent::ItemCompleted(Item::CommandExecution { .. }) = &event
        {
            self.link.command_changes();
        }
        let turn_over = matches!(event, ThreadEvent::TurnCompleted(_));
        let mut asks;
        let mut stop = Vec::new();
        let mut end = None;
        let (root, slot, messages) = {
            let mut state = self.state();
            let root = state.root(&thread_id);
            state.note_child(&root, &event);
            let changed = match &event {
                ThreadEvent::ItemStarted(Item::FileChange { id, changes, .. })
                | ThreadEvent::PatchUpdated {
                    item_id: id,
                    changes,
                } => (edit(&state.turns, &thread_id, id) != Some(changes)).then(|| id.clone()),
                _ => None,
            };
            asks = state.note(&thread_id, &event);
            let again = changed.map(|item| state.ask_again(&thread_id, &item));
            if matches!(event, ThreadEvent::TurnStarted { .. }) {
                state.starting.remove(&thread_id);
                if state.unfollowed(&thread_id, &root) {
                    // A subagent may start its turn just when its parent's ends.
                    stop.extend(state.stop(&thread_id));
                }
            }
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
                if thread_id == root {
                    // For the chat its subagents are over with this turn.
                    stop = state.stop_all(&root);
                }
                // A turn can end by itself just when its chat is closed.
                if turn.status == Status::Interrupted || state.left.contains(&root) {
                    state.ends(&thread_id, &commands);
                    end = Some(commands).filter(|commands| !commands.is_empty());
                } else {
                    state.leave_running(&thread_id, commands);
                }
            }
            let mut messages = Vec::new();
            match event {
                ThreadEvent::RequestResolved(id) => messages.extend(
                    (state.asks)
                        .extract_if(|_, ask| ask.id == id)
                        .map(|(ask, _)| Message::AskGone(ask))
                        .next(),
                ),
                event => messages.push(Message::Event(event)),
            }
            // The card goes, the edit changes, and the new card shows that.
            for (old, new, request) in again.into_iter().flatten() {
                messages.insert(0, Message::AskGone(old));
                messages.push(Message::Ask(new, request));
            }
            let slot = state.threads.get(&root).cloned();
            (root, slot, messages)
        };
        for id in asks {
            self.link.refuse(id, REFUSED, "the turn is over");
        }
        self.stop_turns(stop);
        if let Some(commands) = end {
            self.end_soon(root.clone(), thread_id.clone(), commands);
        }
        if turn_over {
            self.leave(&root);
        }
        if let Some(slot) = slot {
            for message in messages {
                (self.deliver(slot.clone(), thread_id.clone(), message)).await;
            }
        }
    }

    /// Codex uses the id of an ask that waits for its answer for another one: a yes to one could be
    /// taken for the other, so both are refused and the first card goes. An answered id is free.
    async fn asked_twice(self: &Arc<Self>, id: &RequestId) -> bool {
        let (first, unanswered) = {
            let mut state = self.state();
            let mut asks = state.asks.iter();
            let Some((&number, open)) = asks.find(|(_, open)| open.id == *id && !open.answered)
            else {
                return false;
            };
            let slot = state.threads.get(&open.root).cloned();
            let first = slot.map(|slot| (slot, open.from.clone(), Message::AskGone(number)));
            (
                first,
                state.take_asks(|open| open.id == *id && !open.answered),
            )
        };
        eprintln!("clerse-daemon: warn: codex: two asks with one id; both refused");
        for id in unanswered.into_iter().chain([id.clone()]) {
            (self.link).refuse(id, REFUSED, "this id is in use for another request");
        }
        if let Some((slot, from, gone)) = first {
            self.deliver(slot, from, gone).await;
        }
        true
    }

    /// Puts a message in the queue of its thread's owner.
    async fn deliver(self: &Arc<Self>, slot: Slot<Routed>, thread_id: String, message: Message) {
        let routed = Routed { thread_id, message };
        if !slot.deliver(routed, &self.link).await {
            // An owner that is gone gave the thread up (`ThreadEvents::drop`), asks included;
            // unless this ask came in between.
            self.forget_thread(|s| s.same(&slot));
        }
    }

    /// Takes a thread from its owner: refuses what still waits for them, stops what still works for
    /// them, what they left running too, and lets Codex unload the thread after that.
    fn forget_thread(self: &Arc<Self>, owned: impl Fn(&Slot<Routed>) -> bool) {
        let mut state = self.state();
        let Some(thread_id) = (state.threads.iter())
            .find(|(_, slot)| owned(slot))
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        state.threads.remove(&thread_id);
        state.left.insert(thread_id.clone());
        state.settings.remove(&thread_id);
        state.narrow.remove(&thread_id);
        let gone = state.take_asks(|ask| ask.root == thread_id);
        let turns = state.stop_all(&thread_id);
        let left = state.end_left(&thread_id);
        drop(state);
        self.refuse_unowned(gone);
        self.stop_turns(turns);
        for (thread, commands) in left {
            self.end_soon(thread_id.clone(), thread, commands);
        }
        self.leave(&thread_id);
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

/// Takes a field out of a reply of any shape (`null`: it has none).
fn take(reply: &mut Value, field: &str) -> Value {
    reply.get_mut(field).map(Value::take).unwrap_or_default()
}

fn warn(what: &str, error: &Error) {
    eprintln!("clerse-daemon: warn: codex: {what}: {}", error.text(NAME));
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::session::Session;
    use super::super::translate::Event;
    use super::super::wire::Granted;
    use super::*;
    use crate::drivers::rpc::inbox::Patience;
    use crate::drivers::rpc::link;
    use crate::drivers::rpc::message::NOT_SERVED;
    use std::time::{Duration, Instant};
    use tokio::io::AsyncWriteExt;
    use tokio::sync::mpsc;
    use tokio::time::timeout;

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
        let read = link::read_lines(stdout, 200, codex.connection.shared.clone());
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
    pub(in super::super) struct Played {
        pub connection: Arc<Connection>,
        lines: mpsc::Receiver<String>,
        refused: mpsc::UnboundedReceiver<String>,
    }

    pub(in super::super) const SOON: Duration = Duration::from_secs(10);

    pub(in super::super) fn play(limits: Limits, places: usize) -> Played {
        let (link, written) = Link::new(NAME, false, limits, places);
        let connection = Connection {
            shared: Arc::new(Shared::new(link)),
            process: Running::nothing(),
            users: Users::default(),
        };
        Played {
            connection: Arc::new(connection),
            lines: written.lines,
            refused: written.refusals,
        }
    }

    impl Played {
        pub async fn says(&self, message: Value) {
            let line = message.to_string();
            self.connection.shared.receive(line.as_bytes()).await;
        }

        /// A notification or request of `thread`.
        pub async fn tells(&self, method: &str, thread: &str, mut params: Value) {
            params["threadId"] = json!(thread);
            self.says(json!({ "method": method, "params": params }))
                .await;
        }

        pub async fn asks(&self, id: i64, thread: &str) {
            let params = json!({ "threadId": thread, "itemId": "i", "command": "ls" });
            let method = "item/commandExecution/requestApproval";
            self.says(json!({ "id": id, "method": method, "params": params }))
                .await;
        }

        pub async fn sent(&mut self) -> Value {
            let line = timeout(SOON, self.lines.recv()).await.expect("a line");
            serde_json::from_str(&line.unwrap()).unwrap()
        }

        /// Takes the next request, checks it and answers it.
        pub async fn serves(&mut self, method: &str, reply: Value) -> Value {
            let sent = self.sent().await;
            assert_eq!(sent["method"], method, "{sent}");
            let mut reply = reply;
            reply["id"] = sent["id"].clone();
            self.says(reply).await;
            sent["params"].clone()
        }

        pub async fn opens(&mut self, thread: &str) -> ThreadEvents {
            let settings = settings(json!({ "type": "workspaceWrite" }));
            self.opens_as(thread, Access::Auto, settings)
                .await
                .0
                .unwrap()
        }

        /// Opens a new thread, and returns what was sent for it, but for the looks at the config
        /// and the MCP servers. `settings`: what Codex reports after a change (`null`: nothing).
        async fn opens_as(
            &mut self,
            thread: &str,
            access: Access,
            settings: Value,
        ) -> (Result<ThreadEvents, Error>, Vec<Value>) {
            let options = ThreadOptions {
                cwd: "/p".into(),
                model: None,
                effort: None,
                access,
                config: Default::default(),
            };
            let shared = &self.connection.shared;
            let new = Open::New { ephemeral: false };
            let open = self.connection.open_thread(&new, &options);
            tokio::pin!(open);
            let mut all = Vec::new();
            loop {
                let line = tokio::select! {
                    biased;
                    opened = &mut open => return (opened.map(|(_, events)| events), all),
                    line = self.lines.recv() => line.unwrap(),
                };
                let sent: Value = serde_json::from_str(&line).unwrap();
                let result = match sent["method"].as_str() {
                    Some("thread/start") => json!({ "thread": { "id": thread } }),
                    _ => json!({}),
                };
                let mut lines = vec![json!({ "id": sent["id"], "result": result })];
                if sent["method"] == "thread/settings/update" && !settings.is_null() {
                    let params = json!({ "threadId": thread, "threadSettings": settings });
                    let method = "thread/settings/updated";
                    lines.push(json!({ "method": method, "params": params }));
                }
                if sent["method"] == "thread/start" && access != Access::Aside {
                    // What it may do before it gets its access must not reach the chat.
                    let settings = settings_of(Access::Aside);
                    let params = json!({ "threadId": thread, "threadSettings": settings });
                    let method = "thread/settings/updated";
                    lines.push(json!({ "method": method, "params": params }));
                }
                for line in lines {
                    shared.receive(line.to_string().as_bytes()).await;
                }
                let looks = ["config/read", "mcpServerStatus/list"];
                if !looks.iter().any(|m| sent["method"] == *m) {
                    all.push(sent);
                }
            }
        }

        /// Nothing is sent for a while.
        pub async fn is_quiet(&mut self) {
            let line = timeout(Duration::from_millis(50), self.lines.recv()).await;
            assert!(line.is_err(), "{line:?}");
        }

        /// The ids refused so far.
        pub fn refusals(&mut self) -> Vec<Value> {
            std::iter::from_fn(|| self.refused.try_recv().ok())
                .map(|l| serde_json::from_str::<Value>(&l).unwrap())
                .inspect(|m| assert!(m["error"]["code"].is_number(), "{m}"))
                .map(|mut m| m["id"].take())
                .collect()
        }
    }

    pub(in super::super) fn done() -> Value {
        json!({ "result": {} })
    }

    /// The settings of a thread in "/p" with these rights.
    pub(in super::super) fn settings_of(access: Access) -> Value {
        let (sandbox, approval) = match access {
            Access::Auto => ("workspaceWrite", "on-request"),
            Access::Bypass => ("dangerFullAccess", "never"),
            Access::Aside => ("readOnly", "never"),
        };
        let mut settings = settings(json!({ "type": sandbox }));
        settings["approvalPolicy"] = json!(approval);
        settings
    }

    /// A thread's settings with the rights of `Access::Auto` and this sandbox.
    fn settings(sandbox: Value) -> Value {
        json!({
            "cwd": "/p",
            "environments": [{ "cwd": "/p", "runtimeWorkspaceRoots": ["/p"] }],
            "approvalPolicy": "on-request",
            "approvalsReviewer": "user",
            "sandboxPolicy": sandbox,
        })
    }

    fn activity(child: &str, kind: &str) -> Value {
        json!({ "item": { "type": "subAgentActivity", "agentThreadId": child, "kind": kind } })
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

    pub(in super::super) fn turn(id: &str, status: &str) -> Value {
        json!({ "turn": { "id": id, "status": status } })
    }

    /// One turn that leaves `old` in the background, then one that is stopped while `approved`
    /// (without a `processId`) and `named` run.
    async fn stopped_turn(codex: &mut Played) -> ThreadEvents {
        let events = codex.opens("t").await;
        codex.tells("turn/started", "t", turn("x", "")).await;
        let old = command("old", Some("1"));
        codex.tells("item/started", "t", old).await;
        codex
            .tells("turn/completed", "t", turn("x", "completed"))
            .await;
        codex.tells("turn/started", "t", turn("y", "")).await;
        let connection = codex.connection.clone();
        let (stopped, asked) = tokio::join!(
            connection.interrupt("t", "y"),
            codex.serves("turn/interrupt", done())
        );
        assert_eq!(stopped, Ok(()));
        assert_eq!(asked, json!({ "threadId": "t", "turnId": "y" }));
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
        events
    }

    /// The terminals of the next `n` commands that are ended.
    async fn terminated(codex: &mut Played, n: usize) -> Vec<String> {
        let mut ended = Vec::new();
        for _ in 0..n {
            let reply = json!({ "result": { "terminated": true } });
            let method = "thread/backgroundTerminals/terminate";
            let asked = codex.serves(method, reply).await;
            ended.push(asked["processId"].as_str().unwrap().to_owned());
        }
        ended.sort();
        ended
    }

    #[tokio::test]
    async fn a_stop_ends_the_turns_commands_and_no_other() {
        let mut codex = play(Limits::default(), 8);
        let events = stopped_turn(&mut codex).await;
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
        let ended_one = json!({ "result": { "terminated": true } });
        let second = codex.serves(terminate, ended_one).await;
        let mut ended = [first, second].map(|p| p["processId"].as_str().unwrap().to_owned());
        ended.sort();
        assert_eq!(ended, ["2", "9"]);
        codex.is_quiet().await; // nothing else is ended
        // With its chat goes what still runs: the older one, and the one that was not ended.
        drop(events);
        assert_eq!(terminated(&mut codex, 2).await, ["1", "2"]);
        // Now Codex may unload it.
        codex.serves("thread/unsubscribe", done()).await;
        codex.is_quiet().await;
    }

    /// Nobody would see it any more. A subagent's too, and one of a turn that ends by itself just
    /// when its chat is closed.
    #[tokio::test]
    async fn a_command_left_running_ends_with_its_chat() {
        let mut codex = play(Limits::default(), 8);
        let events = codex.opens("t").await;
        codex
            .tells("item/started", "t", activity("c", "started"))
            .await;
        for (thread, item, terminal) in [("t", "a", "1"), ("c", "b", "2"), ("t", "over", "3")] {
            let run = command(item, Some(terminal));
            codex.tells("item/started", thread, run).await;
        }
        for thread in ["c", "t"] {
            let end = turn("x", "completed");
            codex.tells("turn/completed", thread, end).await;
        }
        let over = command("over", Some("3"));
        codex.tells("item/completed", "t", over).await;
        codex.tells("turn/started", "t", turn("y", "")).await;
        let run = command("d", Some("4"));
        codex.tells("item/started", "t", run).await;
        codex.is_quiet().await;
        let connection = codex.connection.clone();
        drop(events);
        connection.outlive_commands("t");
        // The Stop of the running turn goes out at the same time.
        let mut ended = Vec::new();
        for _ in 0..3 {
            let sent = codex.sent().await;
            ended.extend(sent["params"]["processId"].as_str().map(str::to_owned));
            let result = json!({ "terminated": true });
            codex
                .says(json!({ "id": sent["id"], "result": result }))
                .await;
        }
        ended.sort();
        assert_eq!(ended, ["1", "2"]);
        let end = turn("y", "completed");
        codex.tells("turn/completed", "t", end).await;
        assert_eq!(terminated(&mut codex, 1).await, ["4"]);
        codex.serves("thread/unsubscribe", done()).await;
        // Nothing keeps the process now.
        let only = async {
            while Arc::strong_count(&connection) > 2 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, only).await.expect("the wait is over");
    }

    #[tokio::test]
    async fn one_command_is_ended_and_no_other() {
        let mut codex = play(Limits::default(), 8);
        let _events = codex.opens("t").await;
        for (item, terminal) in [("a", Some("1")), ("approved", None), ("gone", None)] {
            let run = command(item, terminal);
            codex.tells("item/started", "t", run).await;
        }
        let end = turn("x", "completed");
        codex.tells("turn/completed", "t", end).await;
        let connection = codex.connection.clone();
        let (asked, ended) =
            tokio::join!(connection.end_command("t", "a"), terminated(&mut codex, 1));
        assert_eq!((asked, ended), (Ok(()), vec!["1".to_owned()]));
        let list = "thread/backgroundTerminals/list";
        let page = json!({ "data": [{ "itemId": "approved", "processId": "9" }] });
        let (asked, ended) = tokio::join!(connection.end_command("t", "approved"), async {
            codex.serves(list, json!({ "result": page })).await;
            terminated(&mut codex, 1).await
        });
        assert_eq!((asked, ended), (Ok(()), vec!["9".to_owned()]));
        // One that Codex does not list: there is nothing to end.
        let (asked, _) = tokio::join!(
            connection.end_command("t", "gone"),
            codex.serves(list, json!({ "result": page }))
        );
        assert_eq!(asked, Ok(()));
        codex.is_quiet().await;
    }

    #[tokio::test]
    async fn a_codex_that_cannot_end_one_command_ends_all() {
        let list = "thread/backgroundTerminals/list";
        // As the real one words it: "Invalid request: unknown variant `...`, expected one of ...".
        let variant = format!("Invalid request: unknown variant `{list}`, expected one of `x`");
        for (code, message) in [(NOT_SERVED, "?"), (REFUSED, &variant)] {
            let mut codex = play(Limits::default(), 8);
            let _events = stopped_turn(&mut codex).await;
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
            // It changed after the user had seen it: another ask.
            (Some(good), Some(updated), false),
        ] {
            let mut codex = play(Limits::default(), 8);
            let granted = Granted {
                access: Access::Auto,
                cwd: json!("/p"),
            };
            let mut chat = Session::new(codex.opens("t").await, granted);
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
                let gone = timeout(SOON, chat.next()).await.unwrap().unwrap();
                assert_eq!(gone, Event::AskGone(ask.id));
                let connection = &codex.connection;
                for answer in [Answer::Allow, Answer::Deny] {
                    let old = chat.answer(connection, ask.id, answer).await;
                    assert_eq!(old, Err(Error::AskGone));
                }
                let again = timeout(SOON, chat.next()).await.unwrap().unwrap();
                let Event::Ask(again) = again else {
                    panic!("{again:?}");
                };
                assert!(again.can_allow && again.what != ask.what);
                continue;
            }
            let ask = ask.id;
            let connection = &codex.connection;
            let answered = chat.answer(connection, ask, Answer::Allow).await;
            if allowed {
                assert_eq!(answered, Ok(()));
                assert_eq!(codex.sent().await["result"]["decision"], "accept");
                continue;
            }
            assert_eq!(answered, Err(Error::WrongAnswer), "{diff:?}");
            assert!(codex.lines.try_recv().is_err(), "nothing was sent");
            let connection = &codex.connection;
            let denied = chat.answer(connection, ask, Answer::Deny).await;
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
    async fn a_closed_chats_turn_is_interrupted() {
        let mut codex = play(Limits::default(), 8);
        let events = codex.opens("t").await;
        codex.tells("turn/started", "t", turn("x", "")).await;
        let started = activity("c", "started");
        codex.tells("item/started", "t", started).await;
        codex.tells("turn/started", "c", turn("y", "")).await;
        codex.is_quiet().await;
        drop(events);
        let mut stopped = Vec::new();
        for _ in 0..2 {
            let sent = codex.serves("turn/interrupt", done()).await;
            stopped.push((sent["threadId"].clone(), sent["turnId"].clone()));
        }
        stopped.sort_by_key(|(thread, _)| thread.to_string());
        let expected = [("c", "y"), ("t", "x")].map(|(t, u)| (json!(t), json!(u)));
        assert_eq!(stopped, expected);
        // Its messages must still come until all of it is over: they end its commands.
        let run = command("i", Some("1"));
        codex.tells("item/started", "c", run).await;
        let end = turn("x", "interrupted");
        codex.tells("turn/completed", "t", end).await;
        codex.is_quiet().await;
        let end = turn("y", "interrupted");
        codex.tells("turn/completed", "c", end).await;
        let terminate = "thread/backgroundTerminals/terminate";
        let ended = json!({ "result": { "terminated": true } });
        codex.serves(terminate, ended).await;
        let left = codex.serves("thread/unsubscribe", done()).await;
        assert_eq!(left["threadId"], "t");
        codex.is_quiet().await;
    }

    #[tokio::test]
    async fn a_chat_that_reads_too_slowly_leaves_no_turn_behind() {
        let limits = Limits {
            stall: Duration::from_millis(20),
            queue: 1,
            ..Limits::default()
        };
        let mut codex = play(limits, 8);
        let _events = codex.opens("t").await;
        codex.tells("turn/started", "t", turn("x", "")).await;
        let text = json!({ "message": "m" });
        codex.tells("warning", "t", text).await;
        let stopped = codex.serves("turn/interrupt", done()).await;
        assert_eq!(stopped["turnId"], "x");
    }

    #[tokio::test]
    async fn what_a_chat_leaves_unread_is_limited_in_bytes() {
        let limits = Limits {
            stall: Duration::from_millis(20),
            queue_bytes: 1000,
            ..Limits::default()
        };
        let codex = play(limits.clone(), 8);
        let (slot, mut inbox) = inbox(&limits);
        let link = &codex.connection.shared.link;
        // One longer than all of the room gets in alone.
        for bytes in [400, 600, 5000] {
            link.reads(bytes);
            assert!(slot.deliver(bytes, link).await);
            if bytes != 400 {
                link.reads(1);
                assert!(!slot.deliver(0, link).await, "{bytes} and one more");
                while timeout(Duration::ZERO, inbox.next()).await.is_ok() {}
            }
        }
        drop(inbox);
        assert!(!slot.deliver(0, link).await);
    }

    #[tokio::test]
    async fn a_turn_that_starts_after_its_chat_closed_is_interrupted() {
        let limits = Limits {
            request: Duration::from_millis(50),
            ..Limits::default()
        };
        let mut codex = play(limits, 8);
        let events = codex.opens("t").await;
        let message = TurnStart {
            thread_id: "t".into(),
            input: Vec::new(),
            model: None,
            effort: None,
            access: None,
        };
        // Codex does not answer in time, but it can still do it.
        let started = codex.connection.start_turn(&message).await;
        assert!(
            matches!(started, Err(Error::TimedOut { .. })),
            "{started:?}"
        );
        assert_eq!(codex.sent().await["method"], "turn/start");
        drop(events);
        codex.is_quiet().await;
        codex.tells("turn/started", "t", turn("x", "")).await;
        let stopped = codex.serves("turn/interrupt", done()).await;
        assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
        let end = turn("x", "interrupted");
        codex.tells("turn/completed", "t", end).await;
        codex.serves("thread/unsubscribe", done()).await;
    }

    #[tokio::test]
    async fn children_stop_with_their_parent() {
        for end in ["completed", "interrupted", "failed"] {
            let mut codex = play(Limits::default(), 8);
            let _events = codex.opens("t").await;
            let _other = codex.opens("o").await;
            for thread in ["t", "o"] {
                codex.tells("turn/started", thread, turn("x", "")).await;
            }
            for child in ["over", "works", "late"] {
                let started = activity(child, "started");
                codex.tells("item/started", "t", started).await;
            }
            for child in ["over", "works"] {
                codex.tells("turn/started", child, turn("y", "")).await;
            }
            let over = turn("y", "completed");
            codex.tells("turn/completed", "over", over).await;
            codex.is_quiet().await;
            codex.tells("turn/completed", "t", turn("x", end)).await;
            let stopped = codex.serves("turn/interrupt", done()).await;
            assert_eq!(stopped, json!({ "threadId": "works", "turnId": "y" }));
            // Asked for before the parent's end, and started after it.
            codex.tells("turn/started", "late", turn("z", "")).await;
            let stopped = codex.serves("turn/interrupt", done()).await;
            assert_eq!(stopped, json!({ "threadId": "late", "turnId": "z" }));
            // Nothing else is stopped, and the thread stays loaded for the next message.
            codex.is_quiet().await;
        }
    }

    #[tokio::test]
    async fn a_new_thread_gets_its_access_after_it_is_open() {
        let write = json!({ "type": "workspaceWrite", "networkAccess": false });
        for (access, sandbox) in [
            (Access::Auto, write.clone()),
            (Access::Bypass, json!({ "type": "dangerFullAccess" })),
        ] {
            let mut codex = play(Limits::default(), 8);
            let mut settings = settings(sandbox.clone());
            if access == Access::Bypass {
                settings["approvalPolicy"] = json!("never");
            }
            let (opened, sent) = codex.opens_as("t", access, settings).await;
            assert!(opened.is_ok());
            let methods = [&sent[0]["method"], &sent[1]["method"]];
            assert_eq!(methods, ["thread/start", "thread/settings/update"]);
            assert_eq!(sent.len(), 2);
            assert_eq!(sent[0]["params"]["sandbox"], "read-only");
            assert_eq!(sent[1]["params"]["threadId"], "t");
            let asked = &sent[1]["params"]["sandboxPolicy"];
            assert_eq!(asked["type"], sandbox["type"]);
        }
    }

    #[tokio::test]
    async fn a_thread_with_other_rights_is_given_up_before_anything_is_sent() {
        let limits = Limits {
            request: Duration::from_millis(100),
            ..Limits::default()
        };
        let still_closed = settings(json!({ "type": "readOnly" }));
        let open = settings(json!({ "type": "workspaceWrite", "networkAccess": true }));
        for (settings, says) in [
            (still_closed, "sandbox"),
            (open, "network"),
            (json!({}), "sandbox"),
            // Codex says yes, and never which rights the thread has.
            (Value::Null, "in time"),
        ] {
            let mut codex = play(limits.clone(), 8);
            let (opened, sent) = codex.opens_as("t", Access::Auto, settings).await;
            let error = opened.err().expect("it is given up").to_string();
            assert!(error.contains(says), "{error}");
            assert_eq!(sent.len(), 2);
            codex.serves("thread/unsubscribe", done()).await;
            codex.is_quiet().await;
            let state = codex.connection.shared.state();
            assert!(state.threads.is_empty() && state.settings.is_empty());
        }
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
    async fn a_yes_that_waited_for_its_place_does_not_follow_a_stop() {
        let mut codex = play(Limits::default(), 1);
        let mut events = codex.opens("t").await;
        let started = activity("c", "started");
        codex.tells("item/started", "t", started).await;
        let start = |id: &str| turn(id, "inProgress");
        codex.tells("turn/started", "t", start("x")).await;
        for (id, from) in [(1, "t"), (2, "c")] {
            codex.asks(id, from).await;
            let ask = ask_of(&mut events).await;
            let connection = codex.connection.clone();
            let full = json!({ "id": "full" });
            connection.shared.link.send(full).await.unwrap();
            let mut yes = Box::pin(connection.answer("t", ask, &Answer::Allow));
            let waits = timeout(Duration::from_millis(20), &mut yes).await;
            assert!(waits.is_err(), "no place yet");
            let stop = |state: &mut State| state.turns.get_mut("t").unwrap().stopped = true;
            stop(&mut connection.shared.state());
            assert_eq!(codex.sent().await["id"], "full");
            let late = timeout(SOON, yes).await.unwrap();
            assert_eq!(late, Err(Error::AskGone), "from {from}");
            codex.is_quiet().await;
            // A no does no harm.
            let no = connection.answer("t", ask, &Answer::Deny).await;
            assert_eq!(no, Ok(()));
            assert_eq!(codex.sent().await["id"], id);
        }
    }

    #[tokio::test]
    async fn two_asks_with_one_id_are_both_refused() {
        let mut codex = play(Limits::default(), 8);
        let mut events = codex.opens("t").await;
        codex.asks(5, "t").await;
        let first = ask_of(&mut events).await;
        codex.asks(5, "t").await;
        assert_eq!(codex.refusals(), [json!(5), json!(5)]);
        let gone = timeout(SOON, events.next()).await.unwrap().unwrap();
        assert_eq!(gone.message, Message::AskGone(first));
        let late = codex.connection.answer("t", first, &Answer::Allow).await;
        assert_eq!(late, Err(Error::AskGone));
        // The id is free again, and so is that of an answered one.
        codex.asks(5, "t").await;
        let next = ask_of(&mut events).await;
        let no = codex.connection.answer("t", next, &Answer::Deny).await;
        assert_eq!(no, Ok(()));
        assert_eq!(codex.sent().await["id"], 5);
        codex.asks(5, "t").await;
        ask_of(&mut events).await;
        assert!(codex.refusals().is_empty());
    }

    #[tokio::test]
    async fn a_server_that_may_still_start_is_not_off() {
        let mut codex = play(Limits::default(), 8);
        for (server, off) in [
            (json!({ "tools": {} }), false),
            (json!({ "tools": {}, "runtimeStatus": "disabled" }), true),
            (json!({ "tools": {}, "runtimeStatus": "starting" }), false),
            (json!({ "tools": {}, "runtimeStatus": "notStarted" }), false),
            (json!({ "tools": {}, "runtimeStatus": { "new": 1 } }), false),
            (json!({ "tools": {}, "toolsError": "x" }), false),
            (json!({ "tools": { "a": {} } }), false),
            (json!({}), false),
        ] {
            let connection = codex.connection.clone();
            let on = connection.servers_on("t");
            let reply = json!({ "result": { "data": [server], "nextCursor": null } });
            let (on, _) = tokio::join!(on, codex.serves("mcpServerStatus/list", reply));
            assert_eq!(on.unwrap().is_empty(), off, "{server}");
        }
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

    #[tokio::test]
    async fn a_codex_that_cannot_say_which_folders_it_trusts_is_logged() {
        let mut codex = play(Limits::default(), 8);
        codex.opens("t").await;
        assert!(!codex.connection.shared.unchecked.is_completed());
        while codex.sent().await["method"] != "thread/unsubscribe" {}

        let connection = codex.connection.clone();
        let opening = tokio::spawn(async move {
            let options = ThreadOptions {
                cwd: "/p".into(),
                model: None,
                effort: None,
                access: Access::Auto,
                config: Default::default(),
            };
            let new = Open::New { ephemeral: false };
            connection.open_thread(&new, &options).await.map(drop)
        });
        let unknown = json!({ "error": { "code": -32601, "message": "?" } });
        codex.serves("config/read", unknown).await;
        assert_eq!(codex.sent().await["method"], "thread/start", "it goes on");
        assert!(codex.connection.shared.unchecked.is_completed());
        opening.abort();
    }
}
