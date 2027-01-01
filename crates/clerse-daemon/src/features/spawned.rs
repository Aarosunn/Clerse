//! Agents a chat starts with `spawn_agent`, on any account (ADR 0031). One only starts from a call that
//! the running reply was seen to make ([`Calls`]): what arrives on the agents' socket proves nothing.

use crate::App;
use crate::data::store::{About, DbResult, NewMessage, Runs, Silence, now_ms};
use crate::drivers::Setup;
use crate::errors::internal;
use crate::execution::held::Held;
use crate::execution::start::{AgentTask, start_agent_turn};
use crate::features::accounts::Cli;
use crate::features::agent_tools::{
    LIST, MAX_NAME, MAX_WAIT_SECS, READ, RESULT, SPAWN, check_choice,
};
use crate::features::agents::{
    MAX_RECENT_TOOLS, format_tool_label, in_short, last_said, last_said_since,
};
use crate::features::context::setting_scope;
use crate::features::new_chats::Place;
use crate::features::quiet::Watch;
use crate::features::{accounts, folder, inbox, mode, plan, repos};
use clerse_protocol::{
    AccountId, Agent, AgentId, AgentStatus, Driver, EndReason, Event, FolderAsked, Node,
    NodeContent, NodeId, NodeStatus, PlanTask, Role, RpcError, ToolCall, ToolKind,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

const REPLY_WAIT: Duration = Duration::from_secs(2);
const OWN_LINE_WAIT: Duration = Duration::from_secs(2);
const LINE_WAIT: Duration = Duration::from_secs(30);
const NOT_MADE: &str = "no running reply of this chat made this call: nothing was done";
const REPLY_OVER: &str = "no reply of this chat runs that could hear it";
const MAX_ANSWER: usize = 20_000;
pub(crate) const ASKS_FOLDER: &str =
    "Waits for the user's answer about this folder's own settings.";
const SAME_FAILURES: usize = 3;
const ANSWER_FROM: &str = "answer_from";

#[derive(Default)]
pub(crate) struct Calls {
    now: Mutex<Option<Now>>,
    changed: Notify,
    driver_confirms: bool,
}

struct Now {
    reply: NodeId,
    setup: Setup,
    made: VecDeque<(String, &'static str, Value)>,
    over: HashSet<String>,
    cards: HashMap<String, Card>,
}

struct Card {
    shown: Value,
    starts: Option<Starts>,
    opens: Option<Place>,
    allowed: Option<bool>,
    confirmed: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Match {
    Same,
    SameWords,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Starts {
    cli: Cli,
    model: Option<String>,
}

const SAYS: [&str; 10] = [
    "name", "task", "account", "model", "effort", "to", "text", "folder", "chat", "before",
];

pub(crate) struct Made {
    pub(crate) reply: NodeId,
    pub(crate) by: Setup,
    call: String,
    pub(crate) input: Value,
    shown: Option<Option<Starts>>,
    pub(crate) shown_place: Option<Option<Place>>,
}

impl Calls {
    pub(crate) fn of(driver: Driver) -> Self {
        Self {
            driver_confirms: driver == Driver::Antigravity,
            ..Self::default()
        }
    }

    fn now(&self) -> MutexGuard<'_, Option<Now>> {
        self.now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn begin(&self, reply: NodeId, setup: &Setup) {
        *self.now() = Some(Now {
            reply,
            setup: setup.clone(),
            made: VecDeque::new(),
            over: HashSet::new(),
            cards: HashMap::new(),
        });
        self.changed.notify_waiters();
    }

    pub(crate) fn made(&self, id: &str, tool: &'static str, input: &Value) {
        if let Some(now) = &mut *self.now()
            && (now.cards.get(id)).is_none_or(|card| card.allowed != Some(false))
        {
            now.made.push_back((id.to_owned(), tool, input.clone()));
        }
        self.changed.notify_waiters();
    }

    pub(crate) fn made_with(&self, id: &str, tool: &'static str, input: &Value) {
        if let Some(now) = &mut *self.now() {
            if now.over.contains(id) {
                return;
            }
            now.made.retain(|(made, ..)| made != id);
        }
        self.made(id, tool, input);
    }

    pub(crate) fn said(&self, id: &str) -> Option<(&'static str, Value)> {
        let now = self.now();
        let (_, tool, input) = (now.as_ref()?.made.iter()).find(|(made, ..)| made == id)?;
        let parts = SAYS
            .iter()
            .filter_map(|key| Some((*key, input.get(*key)?.clone())));
        Some((*tool, parts.collect()))
    }

    pub(crate) fn asked(&self, id: &str, shown: Value, starts: Option<Starts>) {
        if let Some(now) = &mut *self.now() {
            let card = Card {
                shown,
                starts,
                opens: None,
                allowed: None,
                confirmed: !self.driver_confirms,
            };
            now.cards.insert(id.to_owned(), card);
        }
    }

    pub(crate) fn asked_to_open(&self, id: &str, place: Option<Place>) {
        if let Some(card) = self.now().as_mut().and_then(|now| now.cards.get_mut(id)) {
            card.opens = place;
        }
    }

    pub(crate) fn asked_of_one(&self) {
        if let Some(now) = &mut *self.now() {
            now.made.clear();
        }
    }

    pub(crate) fn answered(&self, id: &str, allowed: bool) {
        if let Some(card) = self.now().as_mut().and_then(|now| now.cards.get_mut(id)) {
            card.allowed = Some(allowed);
        }
        if !allowed && let Some(now) = &mut *self.now() {
            now.made.retain(|(made, ..)| made != id);
        }
        self.changed.notify_waiters();
    }

    pub(crate) fn confirmed(&self, id: &str) {
        if let Some(card) = self.now().as_mut().and_then(|now| now.cards.get_mut(id)) {
            card.confirmed = true;
        }
        self.changed.notify_waiters();
    }

    pub(crate) fn ended(&self, id: &str) {
        if let Some(now) = &mut *self.now() {
            now.made.retain(|(made, ..)| made != id);
            now.over.insert(id.to_owned());
        }
    }

    pub(crate) fn over(&self) {
        *self.now() = None;
        self.changed.notify_waiters();
    }

    pub(crate) async fn take(&self, tool: &str, input: &Value) -> Result<Made, &'static str> {
        let called = Instant::now();
        let reply = self.seen_by(called + REPLY_WAIT, || self.reply()).await;
        let reply = reply.ok_or(NOT_MADE)?;
        let find = |is| move || self.find(reply, tool, input, is);
        let own = self.seen_by(called + OWN_LINE_WAIT, find(Match::Same));
        if let Some(made) = own.await {
            return made;
        }
        let made = self.seen_by(called + LINE_WAIT, find(Match::SameWords));
        made.await.unwrap_or(Err(NOT_MADE))
    }

    async fn seen_by<T>(&self, deadline: Instant, look: impl Fn() -> Option<T>) -> Option<T> {
        let found = async {
            loop {
                let mut changed = std::pin::pin!(self.changed.notified());
                changed.as_mut().enable();
                if let Some(found) = look() {
                    return found;
                }
                changed.await;
            }
        };
        tokio::time::timeout_at(deadline, found).await.ok()
    }

    fn find(
        &self,
        reply: NodeId,
        tool: &str,
        input: &Value,
        is: Match,
    ) -> Option<Result<Made, &'static str>> {
        let mut now = self.now();
        let Some(now) = now.as_mut().filter(|now| now.reply == reply) else {
            return Some(Err(NOT_MADE));
        };
        let free = |(id, made, said): &(String, &str, Value)| {
            let card = now.cards.get(id);
            *made == tool
                && has_same_words(tool, said, input)
                && card.is_none_or(|c| c.allowed == Some(true) && c.confirmed)
        };
        let same = |made: &Value| {
            (input.as_object()).is_none_or(|keys| keys.iter().all(|(k, v)| made.get(k) == Some(v)))
        };
        let same_first = now.made.iter().position(|m| free(m) && same(&m.2));
        let any = || now.made.iter().position(free);
        let at = same_first.or_else(|| any().filter(|_| is == Match::SameWords))?;
        let (call, _, input) = now.made.remove(at)?;
        now.over.insert(call.clone());
        // A hook of the CLI can change a call before the user is asked (ADR 0031).
        let other = |card: &Card| SAYS.iter().any(|key| card.shown[*key] != input[*key]);
        let card = now.cards.get(&call);
        if card.is_some_and(other) {
            return Some(Err(
                "the user was shown something else than this reply asked for: nothing was done",
            ));
        }
        Some(Ok(Made {
            reply: now.reply,
            by: now.setup.clone(),
            shown: card.map(|card| card.starts.clone()),
            shown_place: card.map(|card| card.opens.clone()),
            call,
            input,
        }))
    }

    fn reply(&self) -> Option<NodeId> {
        Some(self.now().as_ref()?.reply)
    }
}

fn has_same_words(tool: &str, made: &Value, input: &Value) -> bool {
    let same = |key: &str| made[key] == input[key];
    let same_text = |key: &str| input[key].is_string() && same(key);
    match tool {
        LIST => true,
        READ => same("chat"),
        SPAWN => same_text("task"),
        _ => same_text("text"),
    }
}

fn text<'a>(input: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match &input[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.trim()).filter(|s| !s.is_empty())),
        other => Err(format!("{key} must be a text, not {other}")),
    }
}

pub(crate) fn number(input: &Value, key: &str) -> Result<Option<i64>, String> {
    match &input[key] {
        Value::Null => Ok(None),
        n => (n.as_i64())
            .map(Some)
            .ok_or_else(|| format!("{key} must be a whole number, not {n}")),
    }
}

pub(crate) fn start(app: &Arc<App>, made: &Made) -> Result<Value, String> {
    let asked = asked(app, made)?;
    let agent = start_agent_turn(app, asked).map_err(|e| e.message)?;
    Ok(json!({"agent": agent.id, "status": agent.status}))
}

fn asked(app: &App, made: &Made) -> Result<AgentTask, String> {
    let input = &made.input;
    let name = text(input, "name")?.ok_or("the agent needs a name")?;
    let task = input["task"].as_str().unwrap_or_default();
    let account = number(input, "account")?.unwrap_or(made.by.cli.account);
    let (model, effort) = (text(input, "model")?, text(input, "effort")?);
    let accounts = accounts::list(app).map_err(|e| e.message)?;
    check_choice(&accounts, account, model, effort)?;
    let starts = starts(app, &made.by, input)?;
    if (made.shown.as_ref()).is_some_and(|shown| shown.as_ref() != Some(&starts)) {
        return Err(
            "the account or its default model was changed after the user was asked: nothing was \
             started. Call again, and the user is asked about it as it is now"
                .into(),
        );
    }
    let Starts { cli, model } = starts;
    Ok(AgentTask {
        reply: made.reply,
        by: made.by.clone(),
        call: made.call.clone(),
        name: name.chars().take(MAX_NAME).collect(),
        task: task.to_owned(),
        cli,
        model,
        effort: effort.map(str::to_owned),
    })
}

pub(crate) fn starts(app: &App, by: &Setup, input: &Value) -> Result<Starts, String> {
    let account = number(input, "account")?.unwrap_or(by.cli.account);
    let model = match text(input, "model")? {
        Some(model) => Some(model.to_owned()),
        None => model_left_out(app, by, account)?,
    };
    let cli = accounts::cli(app, account).map_err(|e| e.message)?;
    Ok(Starts { cli, model })
}

fn model_left_out(app: &App, by: &Setup, account: AccountId) -> Result<Option<String>, String> {
    if account == by.cli.account {
        return Ok(by.model.clone());
    }
    accounts::default_model(app, account).map_err(|e| e.message)
}

pub(crate) fn start_says(app: &App, by: &Setup, input: &Value) -> Vec<String> {
    let id = input["account"].as_i64().unwrap_or(by.cli.account);
    let accounts = accounts::list(app).unwrap_or_default();
    let Some(account) = accounts.iter().find(|a| a.id == id) else {
        return vec![format!("no account {id} is known: no agent will start")];
    };
    let name = &account.name;
    let mut says = vec![format!(
        "the agent runs in Auto mode on the account \u{201c}{name}\u{201d}, and uses its quota"
    )];
    if text(input, "model") == Ok(None) {
        let gets = match model_left_out(app, by, id) {
            Ok(Some(model)) if id == by.cli.account => format!("that of this chat, {model}"),
            Ok(Some(model)) => format!("the default of that account, {model}"),
            Ok(None) | Err(_) => "the default of that account's CLI".into(),
        };
        says.push(format!("no model is named, so the agent gets {gets}"));
    }
    says.extend(folder::start_says(
        app,
        &by.folders.again(app),
        account.driver,
    ));
    says
}

pub(crate) async fn wait(app: &Arc<App>, calls: &Calls, input: &Value) -> Result<Value, String> {
    let wanted = match &input["agents"] {
        Value::Null => None,
        Value::Array(ids) if ids.is_empty() => None,
        Value::Array(ids) => Some(
            (ids.iter())
                .map(|id| {
                    id.as_i64()
                        .ok_or_else(|| format!("{id} is no agent's number"))
                })
                .collect::<Result<Vec<AgentId>, _>>()?,
        ),
        other => return Err(format!("agents must be a list of numbers, not {other}")),
    };
    let secs = number(input, "wait_secs")?.map_or(MAX_WAIT_SECS, |n| {
        u64::try_from(n).unwrap_or(0).min(MAX_WAIT_SECS)
    });
    let until = Instant::now() + Duration::from_secs(secs);
    let reply = calls.reply().ok_or(REPLY_OVER)?;
    loop {
        let mut ended = std::pin::pin!(app.turn_ended.notified());
        ended.as_mut().enable();
        if calls.reply() != Some(reply) {
            return Err(REPLY_OVER.into());
        }
        let agents = asked_about(app, reply, wanted.as_deref())?;
        let is_over = |a: &&Agent| a.status != AgentStatus::Running;
        let over: Vec<_> = agents.iter().filter(is_over).collect();
        if !over.is_empty() || Instant::now() >= until {
            let said: Result<Vec<_>, _> = agents.iter().map(|a| stands(app, a)).collect();
            let said = said.map_err(|e| e.to_string())?;
            let given = app.while_it_runs(reply, || app.store.give(&over, reply));
            given.ok_or(REPLY_OVER)?.map_err(|e| e.to_string())?;
            app.inbox_changed.notify_waiters();
            return Ok(json!({ "agents": said }));
        }
        let _ = tokio::time::timeout_at(until, ended).await;
    }
}

fn asked_about(app: &App, reply: NodeId, wanted: Option<&[AgentId]>) -> Result<Vec<Agent>, String> {
    let store = &app.store;
    let all = (store.agents_chat(reply).and_then(|chat| store.agents(chat)))
        .map_err(|e| e.to_string())?;
    let head = mode::window_head(store, reply).map_err(|e| e.message)?;
    let line = store.window_line(head).map_err(|e| e.to_string())?;
    let epoch = (line.iter().find(|n| n.id == reply)).map(|n| n.content.session_epoch);
    let stands = |a: &Agent| {
        let by = line.iter().find(|n| n.id == a.parent_node_id);
        by.is_some_and(|n| Some(n.content.session_epoch) == epoch)
    };
    let ours = all.into_iter().filter(|a| a.account_id.is_some());
    let ours: Vec<_> = ours.filter(stands).collect();
    let Some(wanted) = wanted else {
        let mut left = vec![];
        for a in ours {
            if is_owed(app, head, &a).map_err(|e| e.message)? {
                left.push(a);
            }
        }
        if left.is_empty() {
            return Err("there is no agent whose answer you do not have".into());
        }
        return Ok(left);
    };
    (wanted.iter())
        .map(|id| {
            let agent = ours.iter().find(|a| a.id == *id).cloned();
            agent.ok_or_else(|| format!("you started no agent {id} in this chat"))
        })
        .collect()
}

pub(crate) fn is_owed(app: &App, head: NodeId, helper: &Agent) -> Result<bool, RpcError> {
    let store = &app.store;
    let line = store.window_line_ids(head).map_err(internal)?;
    let given_to = store.given_to(helper).map_err(internal)?;
    Ok(inbox::is_current(app, head, helper.parent_node_id)?
        && given_to.is_some_and(|to| !line.iter().any(|n| to.contains(n))))
}

/// Its answer is text of a model that may have read anything: it goes back as a tool's result only.
fn stands(app: &App, a: &Agent) -> rusqlite::Result<Value> {
    let nodes = app.store.agent_nodes(a.id)?;
    let reply = nodes.iter().rfind(|n| n.role == Role::Assistant);
    let ms = a.ended_at.unwrap_or_else(now_ms) - a.started_at;
    let mut said = json!({
        "agent": a.id,
        "name": a.description,
        "status": a.status,
        "tools": a.tool_call_count,
        "seconds": ms.max(0) / 1000,
    });
    if a.status == AgentStatus::Running {
        let doing = a.recent_tools.first().map_or("thinking", String::as_str);
        said["doing"] = doing.into();
        if let Some(why) = &a.stuck {
            said["reason"] = why.as_str().into();
        }
        return Ok(said);
    }
    let content = reply.map(|n| &n.content);
    let from = match reply {
        Some(n) => app.store.get_setting(&setting_scope(n.id), ANSWER_FROM)?,
        None => None,
    };
    let from = from.and_then(|at| at.as_u64()).unwrap_or(0) as usize;
    if let Some(answer) = content.and_then(|c| answer(c, from)) {
        said["answer"] = cut(answer).into();
    }
    if let Some(why) = content.and_then(|c| c.error.as_deref()) {
        said["reason"] = why.into();
    }
    Ok(said)
}

fn answer(reply: &NodeContent, from: usize) -> Option<&str> {
    last_said_since(reply, from).or_else(|| last_said(reply))
}

pub(crate) fn cut(answer: &str) -> String {
    if answer.len() <= MAX_ANSWER {
        return answer.to_owned();
    }
    let kept = &answer[..answer.floor_char_boundary(MAX_ANSWER)];
    let all = answer.len();
    format!("{kept}\n\n[Cut here: the answer has {all} bytes, at most {MAX_ANSWER} are passed on.]")
}

pub(crate) struct Spawned {
    agent: Agent,
    steps: Vec<PlanTask>,
    pub other_cli: bool,
    pub held: Held,
    answer_from: usize,
    watch: Option<Watch>,
}

impl Spawned {
    pub(crate) fn new(agent: Agent, other_cli: bool) -> Self {
        Self {
            agent,
            steps: vec![],
            other_cli,
            held: Held::default(),
            answer_from: 0,
            watch: None,
        }
    }

    pub(crate) fn begins(&mut self, app: &Arc<App>, reply: NodeId) {
        self.watch = Some(Watch::helper(app, self.agent.id, reply));
    }

    pub(crate) fn gave_a_sign(&self) {
        if let Some(watch) = &self.watch {
            watch.gave_a_sign();
        }
    }

    pub(crate) fn answers_later(&mut self, app: &App, reply: &Node) {
        self.answer_from = reply.content.text.len();
        let (scope, from) = (setting_scope(reply.id), json!(self.answer_from));
        if let Err(e) = app.store.set_setting(&scope, ANSWER_FROM, &from) {
            eprintln!("clerse-daemon: agent {}: {e}", self.agent.id);
        }
    }

    pub(crate) fn id(&self) -> AgentId {
        self.agent.id
    }

    pub(crate) fn asks_folder(&self) -> bool {
        self.agent.asks_folder
    }

    pub(crate) fn folder_answered(&mut self, app: &App) {
        (self.agent.asks_folder, self.agent.stuck) = (false, None);
        self.agent.asks_about = None;
        tell(app, &self.agent, Told::Everyone);
    }

    pub(crate) fn asks_about(&mut self, app: &App, folder: FolderAsked, again: bool) {
        let folder = Some(folder);
        if again || self.agent.asks_about != folder {
            self.agent.asks_about = folder;
            tell(app, &self.agent, Told::Everyone);
        }
    }

    pub(crate) fn started_by(&self) -> NodeId {
        self.agent.parent_node_id
    }

    pub(crate) fn on_task_tool(&mut self, tool: &ToolCall) {
        plan::apply(&mut self.steps, tool);
    }

    pub(crate) fn set_steps(&mut self, steps: Vec<PlanTask>) {
        self.steps = steps;
    }

    pub(crate) fn follow(&mut self, app: &App, reply: &Node, folder: &Path) {
        if self.agent.status != AgentStatus::Running {
            return;
        }
        let now = record(&self.agent, &self.steps, reply, self.answer_from, folder);
        if now != self.agent {
            let told = match self.agent.asks_folder {
                true => Told::Everyone,
                false => Told::Workspace,
            };
            match now.status {
                AgentStatus::Running => tell(app, &now, told),
                _ => {
                    drop(self.watch.take());
                    end(app, &now, reply.id, told);
                }
            }
            self.agent = now;
        }
    }
}

fn end(app: &App, helper: &Agent, reply: NodeId, told: Told) {
    let _order = app.clear_changes();
    let head = waits_for_its_end(app, helper, reply).unwrap_or_else(|e| {
        let (id, why) = (helper.id, e.message);
        eprintln!("clerse-daemon: nobody is told that agent {id} ended: {why}");
        None
    });
    let Some(head) = head else {
        return tell(app, helper, told);
    };
    let text = end_in_words(helper);
    let note = NewMessage::note(head, About::HelperDone(helper.id), &text);
    tell_saved(app, helper.id, app.store.end_helper(helper, &note), told);
    inbox::has_note(app, head);
}

fn waits_for_its_end(app: &App, helper: &Agent, reply: NodeId) -> Result<Option<NodeId>, RpcError> {
    if app.is_helper_told_to_end(reply) {
        return Ok(None);
    }
    let head = mode::window_head(&app.store, helper.parent_node_id)?;
    Ok(is_owed(app, head, helper)?.then_some(head))
}

pub(crate) fn in_quotes(name: &str, most: usize) -> String {
    let is_quote = |c: &char| matches!(c, '"' | '\u{201c}'..='\u{201f}');
    let name: String = name.chars().filter(|c| !is_quote(c)).collect();
    let words = name.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    match words.is_empty() {
        true => String::new(),
        false => {
            let name: String = words.join(" ").chars().take(most).collect();
            format!(" (\"{}\")", name.trim_end())
        }
    }
}

pub(crate) fn silence_in_words(
    app: &App,
    id: AgentId,
    silence: Silence,
) -> Result<Option<(NodeId, String)>, RpcError> {
    let helper = app.store.agent(id).map_err(internal)?;
    let in_words = |helper: Agent| {
        let (name, minutes) = (in_quotes(&helper.description, MAX_NAME), silence.minutes());
        let text = format!(
            "Agent {id}{name} still runs and has given no sign for at least {minutes} minutes. \
             Call {RESULT} to see what it does."
        );
        (helper.parent_node_id, text)
    };
    Ok(helper.map(in_words))
}

fn end_in_words(helper: &Agent) -> String {
    let name = in_quotes(&helper.description, MAX_NAME);
    let how = match helper.status {
        AgentStatus::Done => "is done",
        AgentStatus::Failed => "has failed",
        AgentStatus::Stopped | AgentStatus::Running | AgentStatus::Unknown => "was stopped",
    };
    format!(
        "Agent {}{name} {how}. Call {RESULT} for its answer.",
        helper.id
    )
}

enum Told {
    Workspace,
    Everyone,
}

fn tell(app: &App, agent: &Agent, told: Told) {
    tell_saved(app, agent.id, app.store.save_agent(agent, None), told);
}

fn tell_saved(app: &App, id: AgentId, saved: DbResult<Agent>, told: Told) {
    match saved {
        Ok(agent) => app.quiet.tell_with(Runs::Helper(id), |quiet_since| {
            let (project, agent) = (
                agent.project_id,
                Agent {
                    quiet_since,
                    ..agent
                },
            );
            match told {
                Told::Workspace => app.emit(project, Event::AgentUpdated { agent }),
                Told::Everyone => app.emit_to_all(Event::AgentUpdated { agent }),
            }
        }),
        Err(e) => eprintln!("clerse-daemon: could not save agent {id}: {e}"),
    }
}

pub(crate) fn tell_quiet(app: &App, id: AgentId, quiet_since: Option<i64>) {
    match app.store.agent(id) {
        Ok(Some(agent)) => {
            let project = agent.project_id;
            let agent = Agent {
                quiet_since,
                ..agent
            };
            app.emit(project, Event::AgentUpdated { agent });
        }
        Ok(None) => {}
        Err(e) => eprintln!("clerse-daemon: could not read agent {id}: {e}"),
    }
}

pub(crate) fn settle(app: &App, reply: &Node) {
    let Some(id) = reply.content.agent_id else {
        return;
    };
    let read = || {
        let agent = app.store.agent(id).map_err(internal)?;
        let project = app.store.get_project(reply.project_id).map_err(internal)?;
        let folder = project.map(|project| repos::ran_in(app, &project, reply));
        Ok::<_, RpcError>((agent, folder.transpose()?))
    };
    match read() {
        Ok((Some(agent), Some(folder))) => {
            let steps = agent.steps.clone();
            let mut spawned = Spawned::new(agent, false);
            spawned.set_steps(steps);
            spawned.follow(app, reply, folder.as_ref());
        }
        Ok(_) => {}
        Err(e) => eprintln!("clerse-daemon: could not read agent {id}: {}", e.message),
    }
}

fn record(agent: &Agent, steps: &[PlanTask], reply: &Node, from: usize, folder: &Path) -> Agent {
    let c = &reply.content;
    let status = match (reply.status, c.end) {
        (NodeStatus::Streaming, _) => AgentStatus::Running,
        (NodeStatus::Done, _) => AgentStatus::Done,
        (_, Some(EndReason::Cancelled)) => AgentStatus::Stopped,
        _ => AgentStatus::Failed,
    };
    let runs = status == AgentStatus::Running;
    let label = |t: &ToolCall| format_tool_label(&t.name, t.kind, &t.input, Some(folder));
    Agent {
        status,
        model: c.model.clone().or_else(|| agent.model.clone()),
        tool_call_count: u32::try_from(c.tools.len()).unwrap_or(u32::MAX),
        recent_tools: (c.tools.iter().rev())
            .take(MAX_RECENT_TOOLS)
            .map(label)
            .collect(),
        steps: steps.to_vec(),
        stuck: match agent.asks_folder {
            true => agent.stuck.clone(),
            false => stuck(&c.tools),
        }
        .filter(|_| runs),
        asks_folder: agent.asks_folder && runs,
        asks_about: agent.asks_about.clone().filter(|_| runs),
        answer: in_short(status, answer(c, from), c.error.as_deref()),
        ended_at: (!runs).then(|| c.finished_at.unwrap_or(0).max(agent.started_at)),
        ..agent.clone()
    }
}

fn stuck(tools: &[ToolCall]) -> Option<String> {
    let last = tools.iter().rfind(|t| t.finished_at.is_some())?;
    let command = last.input["command"].as_str()?;
    let same =
        |t: &&ToolCall| t.kind == ToolKind::Command && t.input["command"].as_str() == Some(command);
    let failures = (tools.iter().rev())
        .take_while(same)
        .filter(|t| t.finished_at.is_some())
        .take_while(|t| t.is_error && t.result == last.result)
        .count();
    (failures >= SAME_FAILURES)
        .then(|| format!("The same command failed {SAME_FAILURES} times with the same error."))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::drivers::{Folders, Purpose};
    use crate::features::agent_tools::{Caller, LIST, Offer, READ, SEND, SPAWN, Tools};
    use crate::features::folder::Folder;
    use clerse_protocol::Driver;

    pub(crate) fn setup() -> Setup {
        Setup {
            cli: Cli {
                account: 1,
                driver: Default::default(),
                bin: "claude".into(),
                config_dir: None,
            },
            folders: Folders::unread("/p".as_ref()),
            model: None,
            effort: None,
            purpose: Purpose::Chat {
                mode: Default::default(),
            },
            chat_key: String::new(),
            agent_tools: Some(vec![]),
            figures: false,
            own_settings: true,
        }
    }

    #[tokio::test]
    async fn an_end_that_cannot_be_saved_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("t.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let content = clerse_protocol::NodeContent::default;
        let done = NodeStatus::Done;
        let parent = store.insert_node(project, None, Role::Assistant, done, content());
        let agent = Agent {
            description: "count".into(),
            account_id: Some(1),
            ..Agent::started(project, parent.unwrap().id, "a", 1)
        };
        let (agent, _, mut reply) = store.insert_agent(&agent, content(), content()).unwrap();
        let app = App::for_test(store);
        let mut events = app.events.subscribe();
        app.store.hide_table("agents", true);
        reply.status = done;
        Spawned::new(agent.clone(), false).follow(&app, &reply, Path::new("/p"));
        let (_, event) = events.try_recv().expect("it is told");
        let Event::AgentUpdated { agent: told } = &event.event else {
            panic!("{event:?}");
        };
        assert_eq!((told.id, told.status), (agent.id, AgentStatus::Done));
        app.store.hide_table("agents", false);
        let kept = app.store.agent(agent.id).unwrap().unwrap();
        assert_eq!(kept.status, AgentStatus::Done);
    }

    #[tokio::test]
    async fn only_a_reply_that_goes_on_is_given_a_result() {
        for ends in ["goes on", "is stopped", "is ending", "is gone"] {
            let dir = tempfile::tempdir().unwrap();
            let store = crate::data::store::Store::open(&dir.path().join("t.db")).unwrap();
            let project = store.add_project("/p", "p").unwrap().id;
            let content = clerse_protocol::NodeContent::default;
            let (role, done) = (Role::Assistant, NodeStatus::Done);
            let parent = store.insert_node(project, None, role, done, content());
            let parent = parent.unwrap().id;
            let helper = Agent {
                account_id: Some(1),
                ..Agent::started(project, parent, "a", 1)
            };
            let (helper, _, mut run) = store.insert_agent(&helper, content(), content()).unwrap();
            let app = App::for_test(store);
            run.status = done;
            Spawned::new(helper.clone(), false).follow(&app, &run, Path::new("/p"));
            let calls = Calls::default();
            calls.begin(parent, &setup());
            let slot = app.claim_turn(None, 1).unwrap();
            slot.writes(parent);
            slot.starts_agents();
            match ends {
                "is stopped" => assert!(app.cancel_turn_of(parent)),
                "is ending" => app.close_starts(parent),
                "is gone" => drop(slot),
                _ => {}
            }
            let said = wait(&app, &calls, &json!({})).await;
            let had = app.store.given_to(&helper).unwrap().unwrap();
            match ends {
                "goes on" => assert_eq!((said.is_ok(), had), (true, vec![parent])),
                _ => assert_eq!((said, had), (Err(REPLY_OVER.into()), vec![]), "{ends}"),
            }
        }
    }

    #[tokio::test]
    async fn an_agent_tells_which_folder_it_asks_about_when_that_changes_or_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("t.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let content = clerse_protocol::NodeContent::default;
        let parent = store.insert_node(project, None, Role::Assistant, NodeStatus::Done, content());
        let asked = |path: &str| FolderAsked {
            driver: clerse_protocol::Driver::Antigravity,
            path: path.into(),
        };
        let agent = Agent {
            asks_folder: true,
            asks_about: Some(asked("/a")),
            ..Agent::started(project, parent.unwrap().id, "a", 1)
        };
        let (agent, _, mut reply) = store.insert_agent(&agent, content(), content()).unwrap();
        let app = App::for_test(store);
        let mut events = app.events.subscribe();
        let mut spawned = Spawned::new(agent, false);
        for (path, had_answer, is_told) in [
            ("/a", false, false),
            ("/b", false, true),
            ("/b", false, false),
            ("/b", true, true),
        ] {
            spawned.asks_about(&app, asked(path), had_answer);
            assert_eq!(events.try_recv().is_ok(), is_told, "{path} {had_answer}");
            let kept = app.store.agents_that_wait().unwrap();
            assert_eq!(kept[0].asks_about, Some(asked(path)));
        }
        reply.status = NodeStatus::Done;
        spawned.follow(&app, &reply, Path::new("/p"));
        let kept = app.store.agent(spawned.id()).unwrap().unwrap();
        assert_eq!((kept.asks_folder, kept.asks_about), (false, None));
    }

    #[tokio::test]
    async fn an_agent_that_a_crash_ended_shows_its_files_as_seen_from_its_repo() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("t.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let (content, done) = (NodeContent::default, NodeStatus::Done);
        let sent = NodeContent {
            repos: Some(vec!["/repo".into()]),
            ..content()
        };
        let message = store.insert_node(project, None, Role::User, done, sent);
        let message = Some(message.unwrap().id);
        let parent = store.insert_node(project, message, Role::Assistant, done, content());
        let agent = Agent::started(project, parent.unwrap().id, "a", 1);
        let read = json!({"id": "t", "name": "Read", "kind": "read",
            "input": {"file_path": "/repo/src/a.rs"}});
        let ran = NodeContent {
            tools: vec![serde_json::from_value(read).unwrap()],
            ..content()
        };
        let (agent, _, mut reply) = store.insert_agent(&agent, content(), ran).unwrap();
        let app = App::for_test(store);
        reply.status = NodeStatus::Error;
        settle(&app, &reply);
        let kept = app.store.agent(agent.id).unwrap().unwrap();
        assert_eq!(kept.status, AgentStatus::Failed);
        assert_eq!(kept.recent_tools, ["Read src/a.rs"]);
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_switched_off_while_the_user_is_asked_starts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("t.db")).unwrap();
        let (app, calls) = (App::for_test(store), Arc::<Calls>::default());
        calls.begin(7, &setup());
        let input = json!({"name": "n", "task": "count"});
        let caller = Arc::new(Caller::Chat(Driver::Claude, calls.clone()));
        let offer = Offer {
            app: app.clone(),
            caller,
        };
        let user = async {
            let off = app
                .store
                .set_setting("global", "agents_may_start", &json!(false));
            off.unwrap();
            calls.made("t1", SPAWN, &input);
        };
        let (said, ()) = tokio::join!(offer.call(SPAWN, &input), user);
        assert!(said.unwrap_err().contains("switched this off"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_is_taken_once_and_only_from_the_running_reply() {
        let calls = Arc::new(Calls::default());
        let input = |name: &str| json!({"name": name, "task": "count"});
        let count = json!({"task": "count"});
        assert!(calls.take(SPAWN, &count).await.is_err(), "no reply runs");
        calls.made("early", SPAWN, &input("early"));
        calls.begin(7, &setup());
        assert!(
            calls.take(SPAWN, &count).await.is_err(),
            "it was none of its own"
        );

        calls.made("a", SPAWN, &input("first"));
        calls.made("b", SPAWN, &input("second"));
        assert!(calls.take(SPAWN, &json!({"task": "coun"})).await.is_err());
        assert!(calls.take(SPAWN, &json!({})).await.is_err());
        let made = calls.take(SPAWN, &count).await.unwrap();
        assert_eq!((made.reply, &made.call[..]), (7, "a"));
        assert_eq!(made.input, input("first"));
        assert_eq!(calls.take(SPAWN, &count).await.unwrap().call, "b");
        assert!(
            calls.take(SPAWN, &count).await.is_err(),
            "each starts one agent"
        );

        let (waiting, task) = (calls.clone(), count.clone());
        let taken = tokio::spawn(async move { waiting.take(SPAWN, &task).await });
        tokio::task::yield_now().await;
        calls.made("c", SPAWN, &input("third"));
        assert_eq!(taken.await.unwrap().unwrap().call, "c");

        calls.made("d", SPAWN, &input("fourth"));
        calls.over();
        assert!(
            calls.take(SPAWN, &count).await.is_err(),
            "the reply is over"
        );
    }

    async fn pass(secs: u64) {
        for _ in 0..secs {
            tokio::time::advance(Duration::from_secs(1)).await;
        }
    }

    async fn taken_while(calls: &Calls, then: impl Future<Output = ()>) -> (Option<String>, u64) {
        let count = json!({"task": "count"});
        let since = Instant::now();
        let take = async {
            let made = calls.take(SPAWN, &count).await;
            (made.ok().map(|made| made.call), since.elapsed().as_secs())
        };
        tokio::join!(take, then).0
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_waits_for_a_line_that_comes_late() {
        let calls = Calls::default();
        calls.begin(7, &setup());
        let late = async {
            pass(5).await;
            calls.made("a", SPAWN, &json!({"name": "n", "task": "count"}));
        };
        assert_eq!(taken_while(&calls, late).await, (Some("a".into()), 5));
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_whose_line_never_comes_is_refused_after_30_seconds() {
        for begins_after in [0, 1] {
            let calls = Calls::default();
            let begins = async {
                pass(begins_after).await;
                calls.begin(7, &setup());
            };
            let taken = taken_while(&calls, begins).await;
            assert_eq!(taken, (None, 30), "{begins_after}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_waiting_call_is_refused_when_its_reply_ends() {
        for next_begins in [false, true] {
            let calls = Calls::default();
            calls.begin(7, &setup());
            let ends = async {
                pass(5).await;
                calls.over();
                if next_begins {
                    calls.begin(8, &setup());
                    calls.made("b", SPAWN, &json!({"name": "n", "task": "count"}));
                }
            };
            assert_eq!(taken_while(&calls, ends).await, (None, 5), "{next_begins}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_waits_for_its_own_line_before_it_takes_one_with_the_same_words() {
        let calls = Calls::default();
        calls.begin(7, &setup());
        let to = |chat: i64| json!({"to": chat, "text": "is it done?"});
        calls.made("three", SEND, &to(3));
        let late = async {
            pass(1).await;
            calls.made("two", SEND, &to(2));
        };
        let two = to(2);
        let (made, ()) = tokio::join!(calls.take(SEND, &two), late);
        assert_eq!(made.unwrap().call, "two");
        assert_eq!(calls.take(SEND, &to(3)).await.unwrap().call, "three");
    }

    #[tokio::test(start_paused = true)]
    async fn a_look_at_chats_is_known_by_the_chat_it_names() {
        let calls = Calls::default();
        calls.begin(7, &setup());
        let read = |chat: Value| json!({"chat": chat});
        let on = json!({"chat": 2, "before": 9});
        calls.made("two", READ, &on);
        calls.made("three", READ, &read(json!(3)));
        calls.made("word", READ, &read(json!("3")));
        calls.made("list", LIST, &json!({}));
        let since = Instant::now();
        for (tool, input, call) in [
            (READ, read(json!(3)), "three"),
            (READ, read(json!("3")), "word"),
            (READ, on.clone(), "two"),
            (LIST, Value::Null, "list"),
        ] {
            assert_eq!(calls.take(tool, &input).await.unwrap().call, call);
        }
        assert_eq!(since.elapsed(), Duration::ZERO, "none waits");
        assert!(calls.take(LIST, &json!({})).await.is_err(), "each once");

        for shown in [read(json!(2)), json!({"chat": 4, "before": 9})] {
            calls.made("other", READ, &on);
            calls.asked("other", shown, None);
            calls.answered("other", true);
            let why = calls.take(READ, &on).await.err().unwrap();
            assert!(why.contains("something else"), "{why}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_is_told_again_counts_once_with_its_last_input() {
        let calls = Calls::default();
        calls.begin(7, &setup());
        let whole = json!({"to": 2, "text": "is it done?"});
        calls.made("a", SEND, &json!({"to": 2}));
        calls.made_with("a", SEND, &whole);
        assert_eq!(calls.take(SEND, &whole).await.unwrap().input, whole);
        calls.made_with("a", SEND, &whole);
        assert!(calls.take(SEND, &whole).await.is_err(), "it was taken");
        for (id, denied) in [("b", true), ("c", false)] {
            calls.made(id, SEND, &json!({"to": 2}));
            match denied {
                true => {
                    calls.asked(id, whole.clone(), None);
                    calls.answered(id, false);
                }
                false => calls.ended(id),
            }
            calls.made_with(id, SEND, &whole);
            assert!(calls.take(SEND, &whole).await.is_err(), "it is over");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_starts_only_what_the_user_said_yes_to() {
        let calls = Calls::default();
        let on = |account: i64| json!({"task": "count", "account": account});
        let any = json!({"task": "count"});
        calls.begin(7, &setup());
        calls.asked("a", on(1), None);
        for (id, account) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
            calls.made(id, SPAWN, &on(account));
        }
        calls.asked("b", on(2), None);
        assert_eq!(
            calls.take(SPAWN, &on(4)).await.unwrap().call,
            "d",
            "not the oldest"
        );
        assert_eq!(
            calls.take(SPAWN, &on(1)).await.unwrap().call,
            "c",
            "a waits"
        );
        assert!(
            calls.take(SPAWN, &any).await.is_err(),
            "both wait for the user"
        );
        calls.answered("a", false);
        calls.answered("b", true);
        assert_eq!(calls.take(SPAWN, &any).await.unwrap().call, "b");
        assert!(calls.take(SPAWN, &any).await.is_err(), "a was denied");

        calls.made("e", SPAWN, &on(1));
        calls.ended("e");
        assert!(calls.take(SPAWN, &any).await.is_err());

        calls.asked("f", on(1), None);
        calls.answered("f", false);
        calls.made("f", SPAWN, &on(1));
        assert!(
            calls.take(SPAWN, &any).await.is_err(),
            "denied before its line"
        );

        calls.made("g", SPAWN, &on(1));
        calls.asked_of_one();
        assert!(calls.take(SPAWN, &any).await.is_err(), "it may be that one");
        calls.made("h", SPAWN, &on(1));
        assert_eq!(
            calls.take(SPAWN, &any).await.unwrap().call,
            "h",
            "a later one"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_differs_from_its_card_starts_nothing() {
        let calls = Calls::default();
        let line = json!({"name": "n", "task": "count", "account": 1});
        calls.begin(7, &setup());
        for (id, key, shown) in [
            ("a", "account", json!(2)),
            ("b", "model", json!("opus")),
            ("c", "account", Value::Null),
        ] {
            let mut card = line.clone();
            card[key] = shown;
            calls.made(id, SPAWN, &line);
            calls.asked(id, card, None);
            calls.answered(id, true);
            let why = calls.take(SPAWN, &line).await.err().unwrap();
            assert!(why.contains("something else"), "{key}: {why}");
            let again = calls.take(SPAWN, &line).await.err().unwrap();
            assert!(again.contains("no running reply"), "it is gone: {again}");
        }
        let to = |chat: i64| json!({"to": chat, "text": "count", "task": "count"});
        calls.made("m", SEND, &to(1));
        assert!(calls.take(SPAWN, &line).await.is_err(), "another tool");
        calls.asked("m", to(2), None);
        calls.answered("m", true);
        let why = calls.take(SEND, &to(1)).await.err().unwrap();
        assert!(why.contains("something else"), "{why}");
        let mut row = line.clone();
        row["prompt"] = "count".into();
        calls.made("d", SPAWN, &row);
        assert_eq!(calls.said("d"), Some((SPAWN, line.clone())));
        calls.asked("d", line.clone(), None);
        calls.answered("d", true);
        assert_eq!(calls.take(SPAWN, &line).await.unwrap().call, "d");
    }

    #[tokio::test]
    async fn a_start_that_came_to_mean_something_else_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("c.db")).unwrap();
        let app = App::for_test(store);
        let folder = |name: &str| Some(dir.path().join(name).to_str().unwrap().to_owned());
        let second = accounts::add(&app, Default::default(), "Two".into(), None, folder("two"));
        let id = second.unwrap().id;
        let by = setup();
        let calls = Calls::default();
        calls.begin(7, &by);
        let model = |name: &str| {
            let set = app.store.set_setting("global", "model", &json!(name));
            set.unwrap();
        };
        let line = json!({"name": "n", "task": "count", "account": id});
        let named = json!({"name": "n", "task": "count", "account": id, "model": "opus"});
        let changes: [(&str, &Value, &dyn Fn(), bool); 4] = [
            ("nothing", &line, &|| {}, true),
            ("model", &line, &|| model("haiku"), false),
            (
                "a model that is not used",
                &named,
                &|| model("sonnet"),
                true,
            ),
            (
                "login",
                &named,
                &|| {
                    accounts::update(&app, id, None, None, folder("three")).unwrap();
                },
                false,
            ),
        ];
        for (what, input, change, goes) in changes {
            calls.made("a", SPAWN, input);
            calls.asked("a", input.clone(), starts(&app, &by, input).ok());
            calls.answered("a", true);
            change();
            let made = calls.take(SPAWN, input).await.unwrap();
            match asked(&app, &made) {
                Ok(task) => assert!(goes && task.cli.account == id, "{what}"),
                Err(why) => assert!(!goes && why.contains("Call again"), "{what}: {why}"),
            }
        }
    }

    #[test]
    fn a_start_names_its_account_and_the_model_it_gets() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("c.db")).unwrap();
        let app = App::for_test(store);
        let mut by = setup();
        let says = |by: &Setup, input: Value| start_says(&app, by, &input).join("; ");
        let named = says(&by, json!({"account": 1, "model": "opus"}));
        assert!(
            named.contains("on the account \u{201c}Claude\u{201d}"),
            "{named}"
        );
        assert!(!named.contains("no model"), "{named}");
        let left_out = says(&by, json!({}));
        assert!(
            left_out.contains("the default of that account's CLI"),
            "{left_out}"
        );
        by.model = Some("fable".into());
        let left_out = says(&by, json!({"model": ""}));
        assert!(left_out.contains("that of this chat, fable"), "{left_out}");
        let nobody = says(&by, json!({"account": 9}));
        assert!(nobody.contains("no account 9 is known"), "{nobody}");
        by.cli.account = 5;
        app.store
            .set_setting("global", "model", &json!("haiku"))
            .unwrap();
        let left_out = says(&by, json!({"account": 1}));
        assert!(
            left_out.contains("the default of that account, haiku"),
            "{left_out}"
        );
    }

    #[test]
    fn a_start_on_antigravity_names_its_files_and_not_claudes() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("c.db")).unwrap();
        let path = dir.path().join("p");
        std::fs::create_dir(&path).unwrap();
        store.add_project(path.to_str().unwrap(), "p").unwrap();
        let app = App::for_test(store);
        std::fs::write(path.join("AGENTS.md"), "x").unwrap();
        let agy = clerse_protocol::Driver::Antigravity;
        let account = accounts::add(&app, agy, "agy".into(), None, None)
            .unwrap()
            .id;
        let by = Setup {
            folders: Folders::unread(&path),
            ..setup()
        };
        let says = start_says(&app, &by, &json!({"model": "m", "account": account})).join("; ");
        assert!(
            says.contains("this folder has files that Antigravity reads by itself"),
            "{says}"
        );
        assert!(!says.contains("Claude"), "{says}");
    }

    #[test]
    fn a_start_names_the_settings_files_that_nobody_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("c.db")).unwrap();
        let path = dir.path().join("p");
        std::fs::create_dir(&path).unwrap();
        let project = store.add_project("/elsewhere", "e").unwrap().id;
        let app = App::for_test(store);
        let folder = Folder::of(&app, &path);
        let by = Setup {
            folders: Folders::unread(&path),
            ..setup()
        };
        let says = || start_says(&app, &by, &json!({"model": "opus"}));
        assert_eq!(says().len(), 1, "no such file");
        std::fs::write(path.join(".mcp.json"), "{}").unwrap();
        assert!(says()[1].contains("you are asked about them before"));
        let seen = folder::get(&app, project, &folder, clerse_protocol::Driver::Claude)
            .unwrap()
            .seen;
        let yes = clerse_protocol::FolderChoice::Yes;
        folder::answer(
            &app,
            project,
            &folder,
            clerse_protocol::Driver::Claude,
            yes,
            Some(&seen),
        )
        .unwrap();
        assert_eq!(says().len(), 1);
        std::fs::write(path.join(".mcp.json"), r#"{"mcpServers": {}}"#).unwrap();
        let now = says();
        assert!(
            now[1].starts_with(".mcp.json changed since you allowed"),
            "{now:?}"
        );
    }

    #[test]
    fn it_is_stuck_after_the_same_command_failed_three_times_alike() {
        let failed = |command: &str, error: &str| ToolCall {
            kind: ToolKind::Command,
            input: json!({"command": command}),
            result: Some(error.into()),
            is_error: true,
            finished_at: Some(1),
            ..Default::default()
        };
        let runs = |command: &str| ToolCall {
            result: None,
            is_error: false,
            finished_at: None,
            ..failed(command, "")
        };
        let read = ToolCall {
            kind: ToolKind::Read,
            finished_at: Some(1),
            ..Default::default()
        };
        let make = || failed("make", "no rule");
        let fine = ToolCall {
            is_error: false,
            ..make()
        };
        for (want, tools, why) in [
            (false, vec![], "nothing yet"),
            (false, vec![make(), make()], "twice"),
            (true, vec![make(), make(), make()], "three times"),
            (true, vec![read.clone(), make(), make(), make()], "at last"),
            (true, vec![make(), make(), make(), runs("make")], "again"),
            (false, vec![make(), make(), runs("make")], "not failed yet"),
            (false, vec![make(), make(), make(), runs("ls")], "other"),
            (false, vec![make(), make(), make(), read], "it looks"),
            (false, vec![make(), make(), make(), fine], "it worked"),
            (
                false,
                vec![make(), failed("make", "disk full"), make()],
                "another error",
            ),
            (false, vec![make(), failed("ls", "no rule"), make()], "two"),
        ] {
            assert_eq!(stuck(&tools).is_some(), want, "{why}");
        }
    }

    #[test]
    fn a_row_of_codex_is_worded_by_what_the_tool_does() {
        let row = |name: &str, kind, input: Value| {
            let tool = ToolCall {
                name: name.into(),
                kind,
                input,
                ..Default::default()
            };
            let reply = Node {
                id: 2,
                project_id: 1,
                parent_id: Some(1),
                role: Role::Assistant,
                status: NodeStatus::Streaming,
                content: NodeContent {
                    tools: vec![tool],
                    ..Default::default()
                },
                account_id: 1,
                claude_session_id: None,
                created_at: 0,
            };
            let agent = Agent::started(1, 1, "a", 1);
            record(&agent, &[], &reply, 0, Path::new("/p")).recent_tools
        };
        let lines = "\n  cargo test\necho done";
        for (name, kind, input, want) in [
            (
                "shell",
                ToolKind::Command,
                json!({"command": "cargo test\necho done", "raw": "bash -lc x", "cwd": "/p"}),
                "shell cargo test",
            ),
            (
                "shell",
                ToolKind::Command,
                json!({"command": lines}),
                "shell cargo test",
            ),
            (
                "shell",
                ToolKind::Read,
                json!({"command": "cat src/a.rs", "cwd": "/p", "file_path": "/p/src/a.rs"}),
                "shell src/a.rs",
            ),
            (
                "shell",
                ToolKind::Search,
                json!({"command": "rg pending", "cwd": "/p", "pattern": "pending"}),
                "shell \"pending\"",
            ),
            (
                "edit",
                ToolKind::Edit,
                json!({"file_path": "/p/b.rs", "files": ["/p/b.rs"]}),
                "edit b.rs",
            ),
            (
                "web_search",
                ToolKind::Web,
                json!({"query": "", "url": "https://a.b/c"}),
                "web_search https://a.b/c",
            ),
        ] {
            assert_eq!(row(name, kind, input), [want]);
        }
    }

    #[test]
    fn a_long_answer_is_cut_and_says_so() {
        assert_eq!(cut("short"), "short");
        let long = "ü".repeat(MAX_ANSWER);
        let kept = cut(&long);
        assert!(kept.len() < MAX_ANSWER + 200);
        assert!(
            kept.contains(&format!("has {} bytes", long.len())),
            "{kept:.0}"
        );
    }
}
