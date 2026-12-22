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
use crate::features::agent_tools::{MAX_NAME, MAX_WAIT_SECS, check_choice};
use crate::features::agents::{MAX_RECENT_TOOLS, format_tool_label, last_said, last_words};
use crate::features::{accounts, mode, plan};
use clerse_protocol::{
    AccountId, Agent, AgentId, AgentStatus, EndReason, Event, Node, NodeId, NodeStatus, PlanTask,
    Role, ToolCall, ToolKind,
};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

/// How long a call waits for the reply's own line about it: the two come on different ways.
const LINE_WAIT: Duration = Duration::from_secs(2);
/// The longest answer the chat gets, in bytes.
const MAX_ANSWER: usize = 20_000;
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
    /// Calls the user has been asked about and has not answered: they start nothing yet.
    asked: HashSet<String>,
    /// Its agents that ended and whose end it was told.
    told: HashSet<AgentId>,
}

/// A call of `spawn_agent`, taken: it starts one agent at most.
struct Made {
    reply: NodeId,
    by: Setup,
    call: String,
    input: Value,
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
            asked: HashSet::new(),
            told: HashSet::new(),
        });
    }

    /// The reply made the call `id` of `spawn_agent`.
    pub(crate) fn made(&self, id: &str, input: &Value) {
        if let Some(now) = &mut *self.now() {
            now.made.push_back((id.to_owned(), input.clone()));
        }
        self.changed.notify_waiters();
    }

    /// The CLI asks whether the call `id` may run. Can come before the call itself.
    pub(crate) fn asked(&self, id: &str) {
        if let Some(now) = &mut *self.now() {
            now.asked.insert(id.to_owned());
        }
    }

    /// The answer to that.
    pub(crate) fn answered(&self, id: &str, allowed: bool) {
        if let Some(now) = &mut *self.now() {
            now.asked.remove(id);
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
    /// one with the same task, and of several the one that is the same in all. `None`: it made none.
    async fn take(&self, input: &Value) -> Option<Made> {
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
        tokio::time::timeout(LINE_WAIT, found).await.ok()
    }

    fn find(&self, input: &Value) -> Option<Made> {
        let mut now = self.now();
        let now = now.as_mut()?;
        let task = input["task"].as_str()?;
        let free = |(id, made): &(String, Value)| {
            made["task"].as_str() == Some(task) && !now.asked.contains(id)
        };
        // Its row has keys of ours beside those of the call.
        let same = |made: &Value| {
            (input.as_object()).is_some_and(|keys| keys.iter().all(|(k, v)| made.get(k) == Some(v)))
        };
        let at = (now.made.iter().position(|m| free(m) && same(&m.1)))
            .or_else(|| now.made.iter().position(free))?;
        let (call, input) = now.made.remove(at)?;
        Some(Made {
            reply: now.reply,
            by: now.setup.clone(),
            call,
            input,
        })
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
    let made = (calls.take(input).await)
        .ok_or("no running reply of this chat made this call: nothing was started")?;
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
    let own = &made.by.cli.account;
    let account = number(input, "account")?.unwrap_or(*own);
    let (model, effort) = (text(input, "model")?, text(input, "effort")?);
    let accounts = accounts::list(app).map_err(|e| e.message)?;
    check_choice(&accounts, account, model, effort)?;
    let model = match model {
        Some(model) => Some(model.to_owned()),
        None if account == *own => made.by.model.clone(),
        None => accounts::default_model(app, account).map_err(|e| e.message)?,
    };
    Ok(AgentTask {
        reply: made.reply,
        by: made.by.clone(),
        call: made.call.clone(),
        name: name.chars().take(MAX_NAME).collect(),
        task: task.to_owned(),
        account,
        model,
        effort: effort.map(str::to_owned),
    })
}

/// What a request to start an agent does not say in the user's words: on whose quota, and in which
/// mode. `own`: the account of the chat that asks.
pub(crate) fn start_says(app: &App, own: AccountId, input: &Value) -> Option<String> {
    let id = input["account"].as_i64().unwrap_or(own);
    let accounts = accounts::list(app).ok()?;
    let name = &accounts.iter().find(|a| a.id == id)?.name;
    Some(format!(
        "the agent runs in Auto mode on the account \u{201c}{name}\u{201d}, and uses its quota"
    ))
}

/// `agent_result`: waits until one of the agents asked about has ended, or the time is over.
pub(crate) async fn wait(app: &Arc<App>, calls: &Calls, input: &Value) -> Result<Value, String> {
    let wanted = match &input["agents"] {
        Value::Null => None,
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

/// The agents `wanted`, which must be ones this window started; `None`: those of this reply whose end
/// it was not told.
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
    let window = |node| mode::window_head(store, node).map_err(|e| e.message);
    let here = window(reply)?;
    let ours: Vec<_> = ours.collect();
    (wanted.iter())
        .map(|id| {
            let agent = (ours.iter().find(|a| a.id == *id))
                .filter(|a| window(a.parent_node_id).as_ref() == Ok(&here));
            (agent.cloned()).ok_or_else(|| format!("you started no agent {id}"))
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

fn cut(answer: &str) -> String {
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
        stuck: stuck(&c.tools).filter(|_| runs),
        answer: last_words(c).filter(|_| !runs),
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
    use crate::features::accounts::Cli;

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

    /// A call only counts if the running reply made it, once, and with what the reply said.
    #[tokio::test(start_paused = true)]
    async fn a_call_is_taken_once_and_only_from_the_running_reply() {
        let calls = Arc::new(Calls::default());
        let input = |name: &str| json!({"name": name, "task": "count"});
        let count = json!({"task": "count"});
        assert!(calls.take(&count).await.is_none(), "no reply runs");
        calls.made("early", &input("early"));
        calls.begin(7, &setup());
        assert!(calls.take(&count).await.is_none(), "it was none of its own");

        calls.made("a", &input("first"));
        calls.made("b", &input("second"));
        assert!(calls.take(&json!({"task": "coun"})).await.is_none());
        assert!(calls.take(&json!({})).await.is_none());
        let made = calls.take(&count).await.unwrap();
        assert_eq!((made.reply, &made.call[..]), (7, "a"));
        assert_eq!(made.input, input("first"));
        assert_eq!(calls.take(&count).await.unwrap().call, "b");
        assert!(calls.take(&count).await.is_none(), "each starts one agent");

        // The call comes before the CLI's line about it.
        let (waiting, task) = (calls.clone(), count.clone());
        let taken = tokio::spawn(async move { waiting.take(&task).await });
        tokio::task::yield_now().await;
        calls.made("c", &input("third"));
        assert_eq!(taken.await.unwrap().unwrap().call, "c");

        calls.made("d", &input("fourth"));
        calls.over();
        assert!(calls.take(&count).await.is_none(), "the reply is over");
    }

    /// One task for two models: each starts as it was allowed, and one that was not starts nothing.
    #[tokio::test(start_paused = true)]
    async fn a_call_starts_only_what_the_user_said_yes_to() {
        let calls = Calls::default();
        let on = |account: i64| json!({"task": "count", "account": account});
        let any = json!({"task": "count"});
        calls.begin(7, &setup());
        calls.asked("a"); // before the call itself
        for (id, account) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
            calls.made(id, &on(account));
        }
        calls.asked("b");
        assert_eq!(
            calls.take(&on(4)).await.unwrap().call,
            "d",
            "not the oldest"
        );
        assert_eq!(calls.take(&on(1)).await.unwrap().call, "c", "a waits");
        assert!(calls.take(&any).await.is_none(), "both wait for the user");
        calls.answered("a", false);
        calls.answered("b", true);
        assert_eq!(calls.take(&any).await.unwrap().call, "b");
        assert!(calls.take(&any).await.is_none(), "a was denied");

        calls.made("e", &on(1));
        calls.ended("e"); // the CLI did not call us
        assert!(calls.take(&any).await.is_none());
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
