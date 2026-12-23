//! Agents a chat starts with `spawn_agent`, on any account (ADR 0031). Each has a turn of its own, run
//! by the same runner as a chat's, beside the turn of the reply that started it; its record
//! ([`Agent`], ADR 0026) follows its reply.
//!
//! An agent only starts from a call that the running reply was seen to make ([`Calls`]): what arrives
//! on the agents' socket proves nothing, since the agent's shell can read the key. It starts with what
//! that call says, the one the user sees, and ends with that reply ([`App::stop_agents`]).

use crate::App;
use crate::data::store::now_ms;
use crate::drivers::Setup;
use crate::execution::start::{AgentTask, start_agent_turn};
use crate::features::accounts::Cli;
use crate::features::agent_tools::{MAX_NAME, MAX_WAIT_SECS, check_choice};
use crate::features::agents::{MAX_RECENT_TOOLS, format_tool_label, in_short, last_said};
use crate::features::{accounts, folder, mode, plan};
use clerse_protocol::{
    AccountId, Agent, AgentId, AgentStatus, EndReason, Event, Node, NodeId, NodeStatus, PlanTask,
    Role, ToolCall, ToolKind,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

/// How long a call waits for the reply's own line about it: the two come on different ways.
const LINE_WAIT: Duration = Duration::from_secs(2);
/// The longest answer the chat gets, in bytes.
const MAX_ANSWER: usize = 20_000;
/// Why an agent waits that has not started ([`Agent::asks_folder`]): for its row, and for the chat.
pub(crate) const ASKS_FOLDER: &str =
    "Waits for the user's answer about this folder's own Claude settings.";
/// So many times the same command with the same error: the agent is stuck.
const SAME_FAILURES: usize = 3;

// ---------- the calls of a chat ----------

/// What the running reply of one CLI session called of the agent tools. Its turn writes here what it
/// sees; the calls that come over the socket are held against it.
#[derive(Default)]
pub(crate) struct Calls {
    now: Mutex<Option<Now>>,
    changed: Notify,
}

struct Now {
    reply: NodeId,
    /// What its turn runs with.
    setup: Setup,
    /// Its calls of `spawn_agent` that have started nothing yet: id and input.
    made: VecDeque<(String, Value)>,
    /// What the user was asked about its calls, by call.
    cards: HashMap<String, Card>,
    /// Its agents that ended and whose end it was told.
    told: HashSet<AgentId>,
}

/// What the user was asked about a call. It starts nothing before a yes, and nothing else than this.
struct Card {
    /// The call as the card showed it. Null: it did not.
    shown: Value,
    /// What the card said of its start beside that. `None`: nothing could start.
    starts: Option<Starts>,
    /// `None`: it waits.
    allowed: Option<bool>,
}

/// What a start comes to beside the words of its call: whose quota it uses, and with which model. Both
/// can change while its card is open.
#[derive(Clone, PartialEq)]
pub(crate) struct Starts {
    cli: Cli,
    model: Option<String>,
}

/// The parts of a call that say what starts ([`asked`]).
const SAYS: [&str; 5] = ["name", "task", "account", "model", "effort"];

/// A call of `spawn_agent`, taken: it starts one agent at most.
struct Made {
    reply: NodeId,
    by: Setup,
    call: String,
    input: Value,
    /// Its card's [`Card::starts`]; `None`: the user was not asked.
    shown: Option<Option<Starts>>,
}

impl Calls {
    fn now(&self) -> MutexGuard<'_, Option<Now>> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The turn of `reply` runs in the session.
    pub(crate) fn begin(&self, reply: NodeId, setup: &Setup) {
        *self.now() = Some(Now {
            reply,
            setup: setup.clone(),
            made: VecDeque::new(),
            cards: HashMap::new(),
            told: HashSet::new(),
        });
    }

    /// The reply made the call `id` of `spawn_agent`. One that was denied before its line came starts
    /// nothing.
    pub(crate) fn made(&self, id: &str, input: &Value) {
        if let Some(now) = &mut *self.now()
            && (now.cards.get(id)).is_none_or(|card| card.allowed != Some(false))
        {
            now.made.push_back((id.to_owned(), input.clone()));
        }
        self.changed.notify_waiters();
    }

    /// What starts with the call `id`, as the reply made it.
    pub(crate) fn said(&self, id: &str) -> Option<Value> {
        let now = self.now();
        let (_, input) = (now.as_ref()?.made.iter()).find(|(made, _)| made == id)?;
        let parts = SAYS
            .iter()
            .filter_map(|key| Some((*key, input.get(*key)?.clone())));
        Some(parts.collect())
    }

    /// The user is asked whether the call `id` may run, and sees `shown` and what `starts` with it.
    /// Can come before the call itself.
    pub(crate) fn asked(&self, id: &str, shown: Value, starts: Option<Starts>) {
        if let Some(now) = &mut *self.now() {
            let card = Card {
                shown,
                starts,
                allowed: None,
            };
            now.cards.insert(id.to_owned(), card);
        }
    }

    /// The user is asked about one of the calls, and the CLI does not say which: none that is there
    /// starts anything.
    pub(crate) fn asked_of_one(&self) {
        if let Some(now) = &mut *self.now() {
            now.made.clear();
        }
    }

    /// The answer to what the user was asked about the call `id`.
    pub(crate) fn answered(&self, id: &str, allowed: bool) {
        if let Some(card) = self.now().as_mut().and_then(|now| now.cards.get_mut(id)) {
            card.allowed = Some(allowed);
        }
        if !allowed {
            self.ended(id);
        }
        self.changed.notify_waiters();
    }

    /// The call `id` is over, or was denied: whatever comes later is not that one. Else a later call
    /// with the same task would start what this one named.
    pub(crate) fn ended(&self, id: &str) {
        if let Some(now) = &mut *self.now() {
            now.made.retain(|(made, _)| made != id);
        }
    }

    /// No reply runs in the session any more.
    pub(crate) fn over(&self) {
        *self.now() = None;
    }

    /// The reply's call that `input` came from, once its line is there and nothing waits for the user:
    /// one with the same task, and of several the one that is the same in all. Err: why nothing starts.
    async fn take(&self, input: &Value) -> Result<Made, &'static str> {
        let found = async {
            loop {
                let mut changed = std::pin::pin!(self.changed.notified());
                changed.as_mut().enable(); // before the look: a line in between is not missed
                if let Some(made) = self.find(input) {
                    return made;
                }
                changed.await;
            }
        };
        let found = tokio::time::timeout(LINE_WAIT, found).await;
        found.unwrap_or(Err(
            "no running reply of this chat made this call: nothing was started",
        ))
    }

    fn find(&self, input: &Value) -> Option<Result<Made, &'static str>> {
        let mut now = self.now();
        let now = now.as_mut()?;
        let task = input["task"].as_str()?;
        let free = |(id, made): &(String, Value)| {
            let card = now.cards.get(id);
            made["task"].as_str() == Some(task) && card.is_none_or(|c| c.allowed == Some(true))
        };
        // Its row has keys of ours beside those of the call.
        let same = |made: &Value| {
            (input.as_object()).is_some_and(|keys| keys.iter().all(|(k, v)| made.get(k) == Some(v)))
        };
        let at = (now.made.iter().position(|m| free(m) && same(&m.1)))
            .or_else(|| now.made.iter().position(free))?;
        let (call, input) = now.made.remove(at)?;
        // A hook of the CLI can change a call before the user is asked, and the reply's line stays.
        let other = |card: &Card| SAYS.iter().any(|key| card.shown[*key] != input[*key]);
        let card = now.cards.get(&call);
        if card.is_some_and(other) {
            return Some(Err(
                "the user was shown something else than this reply asked for: nothing was started",
            ));
        }
        Some(Ok(Made {
            reply: now.reply,
            by: now.setup.clone(),
            shown: card.map(|card| card.starts.clone()),
            call,
            input,
        }))
    }

    fn reply(&self) -> Option<NodeId> {
        Some(self.now().as_ref()?.reply)
    }

    fn was_told(&self, id: AgentId) -> bool {
        (self.now().as_ref()).is_some_and(|now| now.told.contains(&id))
    }

    fn tell(&self, id: AgentId) {
        if let Some(now) = &mut *self.now() {
            now.told.insert(id);
        }
    }
}

// ---------- the two tools ----------

/// The text `key` of `input`; empty or null reads as left out.
fn text<'a>(input: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match &input[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.trim()).filter(|s| !s.is_empty())),
        other => Err(format!("{key} must be a text, not {other}")),
    }
}

fn number(input: &Value, key: &str) -> Result<Option<i64>, String> {
    match &input[key] {
        Value::Null => Ok(None),
        n => (n.as_i64())
            .map(Some)
            .ok_or_else(|| format!("{key} must be a whole number, not {n}")),
    }
}

/// `spawn_agent`. Err: one sentence for the model.
pub(crate) async fn start(app: &Arc<App>, calls: &Calls, input: &Value) -> Result<Value, String> {
    let made = calls.take(input).await?;
    let asked = asked(app, &made)?;
    let agent = start_agent_turn(app, asked).map_err(|e| e.message)?;
    Ok(json!({"agent": agent.id, "status": agent.status}))
}

/// What the reply asked for, with what it left out: its own account and model, or another account's
/// default model.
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

/// What would start now with the call `input` of the chat `by`.
pub(crate) fn starts(app: &App, by: &Setup, input: &Value) -> Result<Starts, String> {
    let account = number(input, "account")?.unwrap_or(by.cli.account);
    let model = match text(input, "model")? {
        Some(model) => Some(model.to_owned()),
        None => model_left_out(app, by, account)?,
    };
    let cli = accounts::cli(app, account).map_err(|e| e.message)?;
    Ok(Starts { cli, model })
}

/// The model of an agent on `account` whose call names none: that of the chat `by`, or the default of
/// another account. `None`: the CLI picks.
fn model_left_out(app: &App, by: &Setup, account: AccountId) -> Result<Option<String>, String> {
    if account == by.cli.account {
        return Ok(by.model.clone());
    }
    accounts::default_model(app, account).map_err(|e| e.message)
}

/// What the call `input` of the chat `by` does not say in the user's words, a line each: on whose
/// quota and in which mode the agent runs, with which model if it names none, and what the folder's
/// own settings add ([`folder::start_says`]).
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
    says.extend(folder::start_says(app, &by.cwd, account.driver));
    says
}

/// `agent_result`: waits until one of the agents asked about has ended, or the time is over.
pub(crate) async fn wait(app: &Arc<App>, calls: &Calls, input: &Value) -> Result<Value, String> {
    let wanted = match &input["agents"] {
        Value::Null => None,
        // A model's way to leave it out: nobody waits for the end of no agent.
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
    let reply = calls.reply().ok_or("no reply of this chat runs")?;
    loop {
        // Listening before the look: one that ends in between is not missed.
        let mut ended = std::pin::pin!(app.turn_ended.notified());
        ended.as_mut().enable();
        let agents = asked_about(app, calls, reply, wanted.as_deref())?;
        let over = agents.iter().any(|a| a.status != AgentStatus::Running);
        if over || Instant::now() >= until {
            let said: Result<Vec<_>, _> = agents.iter().map(|a| stands(app, a)).collect();
            let said = said.map_err(|e| e.to_string())?;
            for a in agents.iter().filter(|a| a.status != AgentStatus::Running) {
                calls.tell(a.id);
            }
            return Ok(json!({ "agents": said }));
        }
        let _ = tokio::time::timeout_at(until, ended).await;
    }
}

/// The agents `wanted`, which must be ones that this window's chat as it stands now started: not
/// before a `/clear`, nor in a reply that a retry replaced. `None`: those of this reply whose end it
/// was not told.
fn asked_about(
    app: &App,
    calls: &Calls,
    reply: NodeId,
    wanted: Option<&[AgentId]>,
) -> Result<Vec<Agent>, String> {
    let store = &app.store;
    let all = (store.agents_chat(reply).and_then(|chat| store.agents(chat)))
        .map_err(|e| e.to_string())?;
    let ours = all.into_iter().filter(|a| a.account_id.is_some());
    let Some(wanted) = wanted else {
        let left: Vec<_> = ours
            .filter(|a| a.parent_node_id == reply && !calls.was_told(a.id))
            .collect();
        if left.is_empty() {
            return Err("there is no agent whose answer you do not have".into());
        }
        return Ok(left);
    };
    let head = mode::window_head(store, reply).map_err(|e| e.message)?;
    let line = store.window_line(head).map_err(|e| e.to_string())?;
    let epoch = (line.iter().find(|n| n.id == reply)).map(|n| n.content.session_epoch);
    let stands = |a: &Agent| {
        let by = line.iter().find(|n| n.id == a.parent_node_id);
        by.is_some_and(|n| Some(n.content.session_epoch) == epoch)
    };
    let ours: Vec<_> = ours.filter(stands).collect();
    (wanted.iter())
        .map(|id| {
            let agent = ours.iter().find(|a| a.id == *id).cloned();
            agent.ok_or_else(|| format!("you started no agent {id} in this chat"))
        })
        .collect()
}

/// How `a` stands, for the chat that started it. Its answer is text of a model that may have read
/// anything: it goes back as a tool's result and in no other way.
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
    if let Some(answer) = content.and_then(last_said) {
        said["answer"] = cut(answer).into();
    }
    if let Some(why) = content.and_then(|c| c.error.as_deref()) {
        said["reason"] = why.into();
    }
    Ok(said)
}

pub(crate) fn cut(answer: &str) -> String {
    if answer.len() <= MAX_ANSWER {
        return answer.to_owned();
    }
    let kept = &answer[..answer.floor_char_boundary(MAX_ANSWER)];
    let all = answer.len();
    format!("{kept}\n\n[Cut here: the answer has {all} bytes, at most {MAX_ANSWER} are passed on.]")
}

// ---------- the record ----------

/// The record of the agent whose turn this is.
pub(crate) struct Spawned {
    /// As it was last told.
    agent: Agent,
    /// Its own plan.
    steps: Vec<PlanTask>,
    /// It runs on another CLI than the chat that started it.
    pub other_cli: bool,
}

impl Spawned {
    pub(crate) fn new(agent: Agent, other_cli: bool) -> Self {
        Self {
            agent,
            steps: vec![],
            other_cli,
        }
    }

    pub(crate) fn id(&self) -> AgentId {
        self.agent.id
    }

    /// Its CLI is not started before the user has answered about the folder.
    pub(crate) fn asks_folder(&self) -> bool {
        self.agent.asks_folder
    }

    /// The user has answered.
    pub(crate) fn folder_answered(&mut self, app: &App) {
        (self.agent.asks_folder, self.agent.stuck) = (false, None);
        tell(app, &self.agent);
    }

    /// The user has answered, and it was not about the files as they are.
    pub(crate) fn asks_folder_again(&self, app: &App) {
        tell(app, &self.agent);
    }

    /// The reply that started it.
    pub(crate) fn started_by(&self) -> NodeId {
        self.agent.parent_node_id
    }

    /// Its CLI's task tool `tool` has ended.
    pub(crate) fn on_task_tool(&mut self, tool: &ToolCall) {
        plan::apply(&mut self.steps, tool);
    }

    pub(crate) fn set_steps(&mut self, steps: Vec<PlanTask>) {
        self.steps = steps;
    }

    /// Brings the record in line with its reply. Once that is over, nothing changes it any more.
    pub(crate) fn follow(&mut self, app: &App, reply: &Node, folder: &Path) {
        if self.agent.status != AgentStatus::Running {
            return;
        }
        let now = record(&self.agent, &self.steps, reply, folder);
        if now != self.agent {
            tell(app, &now);
            self.agent = now;
        }
    }
}

/// Stores `agent` and says so.
fn tell(app: &App, agent: &Agent) {
    match app.store.save_agent(agent, None) {
        Ok(agent) => app.emit(agent.project_id, Event::AgentUpdated { agent }),
        Err(e) => eprintln!("clerse-daemon: could not save agent {}: {e}", agent.id),
    }
}

/// The turn that wrote `reply` died. If an agent's, its record says how the reply ended.
pub(crate) fn settle(app: &App, reply: &Node) {
    let Some(id) = reply.content.agent_id else {
        return;
    };
    let stored = (app.store.agent(id))
        .and_then(|agent| Ok((agent, app.store.get_project(reply.project_id)?)));
    match stored {
        Ok((Some(agent), Some(project))) => {
            let steps = agent.steps.clone();
            let mut spawned = Spawned::new(agent, false);
            spawned.set_steps(steps);
            spawned.follow(app, reply, Path::new(&project.path));
        }
        Ok(_) => {}
        Err(e) => eprintln!("clerse-daemon: could not read agent {id}: {e}"),
    }
}

/// `agent` as its reply says it stands.
fn record(agent: &Agent, steps: &[PlanTask], reply: &Node, folder: &Path) -> Agent {
    let c = &reply.content;
    let status = match (reply.status, c.end) {
        (NodeStatus::Streaming, _) => AgentStatus::Running,
        (NodeStatus::Done, _) => AgentStatus::Done,
        (_, Some(EndReason::Cancelled)) => AgentStatus::Stopped,
        _ => AgentStatus::Failed,
    };
    let runs = status == AgentStatus::Running;
    let label = |t: &ToolCall| format_tool_label(&t.name, &t.input, Some(folder));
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
        answer: in_short(status, Some(c), c.error.as_deref()),
        ended_at: (!runs).then(|| c.finished_at.unwrap_or(0).max(agent.started_at)),
        ..agent.clone()
    }
}

/// Its last commands are the same one, failed each time with the same error; one that runs now is the
/// same again. Any other call shows that it found something else to do.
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
mod tests {
    use super::*;
    use crate::drivers::Purpose;

    fn setup() -> Setup {
        Setup {
            cli: Cli {
                account: 1,
                driver: Default::default(),
                bin: "claude".into(),
                config_dir: None,
            },
            cwd: "/p".into(),
            model: None,
            effort: None,
            purpose: Purpose::Chat {
                mode: Default::default(),
            },
            chat_key: String::new(),
            agent_tools: true,
            own_settings: true,
        }
    }

    /// Its end can be neither stored nor read back: the clients hear of it.
    #[tokio::test]
    async fn an_end_that_cannot_be_saved_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("t.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let content = clerse_protocol::NodeContent::default;
        let done = NodeStatus::Done;
        let parent = store.insert_node(project, None, Role::Assistant, done, content());
        let agent = Agent {
            id: 0,
            project_id: project,
            chat_id: 0,
            parent_node_id: parent.unwrap().id,
            parent_agent_id: None,
            tool_call_id: "a".into(),
            child_node_id: None,
            description: "count".into(),
            agent_type: None,
            model: None,
            account_id: Some(1),
            effort: None,
            status: AgentStatus::Running,
            stuck: None,
            asks_folder: false,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at: 1,
            ended_at: None,
        };
        let (agent, _, mut reply) = store.insert_agent(&agent, content(), content()).unwrap();
        let app = App::for_test(store);
        let mut events = app.events.subscribe();
        app.store.hide_table("agents", true);
        reply.status = done;
        Spawned::new(agent.clone(), false).follow(&app, &reply, Path::new("/p"));
        let (_, event) = events.try_recv().expect("it is told");
        let Event::AgentUpdated { agent: told } = &*event else {
            panic!("{event:?}");
        };
        assert_eq!((told.id, told.status), (agent.id, AgentStatus::Done));
        app.store.hide_table("agents", false);
        let kept = app.store.agent(agent.id).unwrap().unwrap();
        assert_eq!(kept.status, AgentStatus::Done);
    }

    /// A call only counts if the running reply made it, once, and with what the reply said.
    #[tokio::test(start_paused = true)]
    async fn a_call_is_taken_once_and_only_from_the_running_reply() {
        let calls = Arc::new(Calls::default());
        let input = |name: &str| json!({"name": name, "task": "count"});
        let count = json!({"task": "count"});
        assert!(calls.take(&count).await.is_err(), "no reply runs");
        calls.made("early", &input("early"));
        calls.begin(7, &setup());
        assert!(calls.take(&count).await.is_err(), "it was none of its own");

        calls.made("a", &input("first"));
        calls.made("b", &input("second"));
        assert!(calls.take(&json!({"task": "coun"})).await.is_err());
        assert!(calls.take(&json!({})).await.is_err());
        let made = calls.take(&count).await.unwrap();
        assert_eq!((made.reply, &made.call[..]), (7, "a"));
        assert_eq!(made.input, input("first"));
        assert_eq!(calls.take(&count).await.unwrap().call, "b");
        assert!(calls.take(&count).await.is_err(), "each starts one agent");

        // The call comes before the CLI's line about it.
        let (waiting, task) = (calls.clone(), count.clone());
        let taken = tokio::spawn(async move { waiting.take(&task).await });
        tokio::task::yield_now().await;
        calls.made("c", &input("third"));
        assert_eq!(taken.await.unwrap().unwrap().call, "c");

        calls.made("d", &input("fourth"));
        calls.over();
        assert!(calls.take(&count).await.is_err(), "the reply is over");
    }

    /// One task for two models: each starts as it was allowed, and one that was not starts nothing.
    #[tokio::test(start_paused = true)]
    async fn a_call_starts_only_what_the_user_said_yes_to() {
        let calls = Calls::default();
        let on = |account: i64| json!({"task": "count", "account": account});
        let any = json!({"task": "count"});
        calls.begin(7, &setup());
        calls.asked("a", on(1), None); // before the call itself
        for (id, account) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
            calls.made(id, &on(account));
        }
        calls.asked("b", on(2), None);
        assert_eq!(
            calls.take(&on(4)).await.unwrap().call,
            "d",
            "not the oldest"
        );
        assert_eq!(calls.take(&on(1)).await.unwrap().call, "c", "a waits");
        assert!(calls.take(&any).await.is_err(), "both wait for the user");
        calls.answered("a", false);
        calls.answered("b", true);
        assert_eq!(calls.take(&any).await.unwrap().call, "b");
        assert!(calls.take(&any).await.is_err(), "a was denied");

        calls.made("e", &on(1));
        calls.ended("e"); // the CLI did not call us
        assert!(calls.take(&any).await.is_err());

        calls.asked("f", on(1), None);
        calls.answered("f", false);
        calls.made("f", &on(1));
        assert!(calls.take(&any).await.is_err(), "denied before its line");

        calls.made("g", &on(1));
        calls.asked_of_one();
        assert!(calls.take(&any).await.is_err(), "it may be that one");
        calls.made("h", &on(1));
        assert_eq!(calls.take(&any).await.unwrap().call, "h", "a later one");
    }

    /// A hook of the CLI changed the call after the reply's line: the user said yes to something else.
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
            calls.made(id, &line);
            calls.asked(id, card, None);
            calls.answered(id, true);
            let why = calls.take(&line).await.err().unwrap();
            assert!(why.contains("something else"), "{key}: {why}");
            let again = calls.take(&line).await.err().unwrap();
            assert!(again.contains("no running reply"), "it is gone: {again}");
        }
        // Its row has keys of ours beside those of the call.
        let mut row = line.clone();
        row["prompt"] = "count".into();
        calls.made("d", &row);
        assert_eq!(calls.said("d"), Some(line.clone()));
        calls.asked("d", line.clone(), None);
        calls.answered("d", true);
        assert_eq!(calls.take(&line).await.unwrap().call, "d");
    }

    /// Between the card and the start another login or model became what the call comes to: the user
    /// said yes to something else.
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
            calls.made("a", input);
            calls.asked("a", input.clone(), starts(&app, &by, input).ok());
            calls.answered("a", true);
            change();
            let made = calls.take(input).await.unwrap();
            match asked(&app, &made) {
                Ok(task) => assert!(goes && task.cli.account == id, "{what}"),
                Err(why) => assert!(!goes && why.contains("Call again"), "{what}: {why}"),
            }
        }
    }

    /// The card says what the call leaves out.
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
        // Another account's default.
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

    /// And what the folder's own settings would add, file by file, if the agent runs on Claude.
    #[test]
    fn a_start_names_the_settings_files_that_nobody_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("c.db")).unwrap();
        let path = dir.path().join("p");
        std::fs::create_dir(&path).unwrap();
        let project = store.add_project(path.to_str().unwrap(), "p").unwrap().id;
        let app = App::for_test(store);
        let by = Setup {
            cwd: path.clone(),
            ..setup()
        };
        let says = || start_says(&app, &by, &json!({"model": "opus"}));
        assert_eq!(says().len(), 1, "no such file");
        std::fs::write(path.join(".mcp.json"), "{}").unwrap();
        assert!(says()[1].contains("you are asked about them before"));
        let seen = folder::get(&app, project, clerse_protocol::Driver::Claude)
            .unwrap()
            .seen;
        let yes = clerse_protocol::FolderChoice::Yes;
        folder::answer(
            &app,
            project,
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
