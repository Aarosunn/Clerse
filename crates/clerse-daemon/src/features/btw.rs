//! Side questions ("btw", ADR 0007): a second, short-lived session of the chat's CLI that forks the
//! chat's last finished one, is never given an approval (tools the CLI runs without asking still run,
//! ADR 0007; with Codex those can only read), and whose question and answer live in the `asides`
//! table, not in the DAG. It never takes a turn slot (`App::claim_turn`), so it runs while a turn runs.

use crate::App;
use crate::data::store::{NewBranch, Step, now_ms};
use crate::drivers::event::{DriverEvent, End, ToolEnd, ToolStart, TurnEnd};
use crate::drivers::{self, AnySession, Gone, Origin, Prompt, Purpose, Setup};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::history::{Replay, Retry};
use crate::execution::start::{check_model, check_prompt, task_list_id};
use crate::execution::turn::per_turn_cost;
use crate::features::agents::refuse_agents_chat;
use crate::features::{accounts, agent_tools, folder, mode, usage};
use clerse_protocol::{
    AccountId, Aside, AsideId, Driver, EndReason, ErrorCode, Event, FIRST_ACCOUNT, NodeContent,
    NodeId, NodeStatus, Role, RpcError, ToolCall, TurnOptions, TurnUsage,
};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

/// At most this many side questions run at once.
const MAX_RUNNING: usize = 2;
/// A btw that has not answered by then is killed and ends `error`.
const TIMEOUT: Duration = Duration::from_secs(120);
/// What the CLI is told when it asks for anything.
const NO_TOOLS: &str = "side questions cannot use tools that need permission";

/// Err: this CLI can answer no question beside a chat.
pub(crate) fn check_driver(driver: Driver) -> Result<(), RpcError> {
    match drivers::capabilities(driver).asides {
        true => Ok(()),
        false => Err(bad_request(format!(
            "side questions and descriptions are not available with {driver:?}"
        ))),
    }
}

pub(crate) const FRAMING: &str = "[Side question from the user while the main chat continues. \
Answer briefly. Do not continue or change the main task.]";

/// `aside.ask`: validate, record the aside, start the process in the background.
pub fn ask(app: &Arc<App>, node_id: NodeId, prompt: String) -> Result<Aside, RpcError> {
    check_prompt(&prompt)?;
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    crate::execution::start::not_hidden(app, node_id)?;
    refuse_agents_chat(&node)?;
    let project = app
        .store
        .get_project(node.project_id)
        .map_err(internal)?
        .ok_or_else(|| internal("node's project is missing"))?;
    let chain = app.store.context(node.id).map_err(internal)?;
    // Restrict btw context to the node's own `/clear` epoch (ADR 0015): a btw from a post-clear
    // node resumes the new session and never sees pre-clear history; one from a pre-clear node
    // resumes the old session as before.
    let epoch = node.content.session_epoch;
    let epoch_chain = crate::features::clear::epoch_suffix(&chain, epoch);
    let fork = resolve_fork(app, epoch_chain)?;
    let cli = accounts::cli(app, fork.account)?;
    check_driver(cli.driver)?;
    let own_settings = folder::for_side_run(app, &project, cli.driver)?;
    let mut ask_prompt = format!("{FRAMING}\n\n{prompt}");
    // The hint names Claude's tool for it.
    if cli.driver == Driver::Claude && crate::features::plan::has_plan(app, node_id, fork.account) {
        ask_prompt.push_str(crate::features::plan::BTW_HINT);
    }
    let (text, fallback) = {
        let history = Replay::load(app, Path::new(&project.path), epoch_chain, fork.account)?;
        compose_prompt(&history, fork.fork_idx, &ask_prompt)?
    };

    // The parent chat's task list: a btw's TaskUpdate changes the real plan (ADR 0010). Before
    // the row and the slot: an error here must not leave a `streaming` btw holding a slot.
    // That of the forked session: another agent may have gone on since.
    let forked = fork.resume_node.unwrap_or(node_id);
    let task_list = task_list_id(app, forked, epoch, fork.account)?;
    let agent_tools = agent_tools::offered(app)?;

    // Take a slot (a mutex, not `busy`: a btw never waits for a turn).
    let cancel = Arc::new(Notify::new());
    let mut running = app.asides.lock().unwrap_or_else(|e| e.into_inner());
    app.not_stopping()?;
    if running.len() >= MAX_RUNNING {
        return Err(RpcError::new(
            ErrorCode::Busy,
            format!("{MAX_RUNNING} side questions are already running"),
        ));
    }
    // Its branch hangs under the last finished reply, also when that is another account's.
    let under = fork_point(epoch_chain).map(|i| epoch_chain[i].id);
    let aside = (app.store)
        .insert_aside_as(
            Some(fork.account),
            project.id,
            Some(node.id),
            under,
            &prompt,
        )
        .map_err(internal)?;
    running.insert(aside.id, cancel.clone());
    drop(running);
    app.emit(
        project.id,
        Event::AsideUpdated {
            aside: aside.clone(),
        },
    );

    let setup = Setup {
        cli,
        cwd: project.path.into(),
        model: fork.model,
        effort: fork.effort,
        purpose: Purpose::Aside,
        chat_key: task_list,
        // As its chat: another list of tools loses the prompt cache. Its key opens none of them.
        agent_tools,
        own_settings,
    };
    let run = Run {
        app: app.clone(),
        aside: aside.clone(),
        setup,
        cost_base: fork.cost_base,
        forked: fork.resume_node,
        cancel,
        // A forked session the CLI no longer has: run once more without it, history as text.
        retry: fallback,
    };
    app.spawn(run.run(Origin::from(fork.resume, fork.resume_at), text));
    Ok(aside)
}

/// `aside.cancel`: wake the running aside's reader (no-op when it is not running).
pub fn cancel(app: &App, id: AsideId) {
    let n = app
        .asides
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .cloned();
    if let Some(n) = n {
        n.notify_one(); // stores a permit, so it works even before the reader waits
    }
}

/// `aside.delete`: a finished aside only.
pub fn delete(app: &App, id: AsideId) -> Result<(), RpcError> {
    let a = app
        .store
        .get_aside(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no aside {id}")))?;
    if a.status == NodeStatus::Streaming {
        return Err(bad_request("cancel the aside before deleting it"));
    }
    if !app.store.soft_delete_aside(id).map_err(internal)? {
        return Err(not_found(format!("aside {id} is already deleted")));
    }
    app.emit(a.project_id, Event::AsideDeleted { aside_id: id });
    Ok(())
}

/// `aside.restore`: undo `aside.delete`.
pub fn restore(app: &App, id: AsideId) -> Result<Aside, RpcError> {
    let a = app
        .store
        .get_aside(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no aside {id}")))?;
    if app.store.restore_aside(id).map_err(internal)? {
        app.emit(a.project_id, Event::AsideUpdated { aside: a.clone() });
    }
    Ok(a)
}

/// `aside.branch` (ADR 0007 amendment). The branch's first turn is the btw's question
/// and answer, made without a model call, and its reply carries the btw's own session: the
/// branch's next message resumes it (`--fork-session`, like every spawn). A btw with no finished
/// answer or no stored session (cancelled, failed, or from before the amendment) falls back to
/// asking its question again as a plain turn from the reply the btw forked.
pub fn branch(app: &Arc<App>, id: AsideId) -> Result<Aside, RpcError> {
    // ponytail: one global lock so two calls cannot both make a branch. Ceiling: branching
    // from two btws at once waits a few ms on each other.
    static BRANCHING: Mutex<()> = Mutex::new(());
    let _one = BRANCHING.lock().unwrap_or_else(|e| e.into_inner());
    let a = app
        .store
        .get_aside(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no aside {id}")))?;
    if app.store.aside_deleted(id).map_err(internal)? {
        return Err(not_found(format!("aside {id} is deleted")));
    }
    // Its answer and session exist only once it ends; its end event would also clear the link.
    if a.status == NodeStatus::Streaming {
        return Err(bad_request(
            "the btw is still answering: branch once it is done",
        ));
    }
    // A deleted branch is not "existing": the button makes a new one (the old link is replaced).
    if let Some(b) = a.branch_node_id
        && !app.store.is_hidden(b).map_err(internal)?
    {
        return Ok(a);
    }
    // The reply the btw's session forked at ask time, not the newest finished one now: a turn
    // that finished after the btw was asked is not in that session. Older btws: from their node.
    let at = app.store.aside_fork(id).map_err(internal)?.or(a.node_id);
    let node = at
        .map(|n| app.store.get_node(n))
        .transpose()
        .map_err(internal)?
        .flatten()
        .ok_or_else(|| bad_request("the btw's chat node is gone"))?;
    refuse_agents_chat(&node)?;
    let chain = app.store.context(node.id).map_err(internal)?;
    let chain = crate::features::clear::epoch_suffix(&chain, node.content.session_epoch);
    let fork = fork_point(chain).ok_or_else(|| {
        bad_request("the btw was asked before the chat's first reply: nothing to branch from")
    })?;
    crate::execution::start::not_hidden(app, chain[fork].id)?; // nodes under a deleted branch stay hidden
    let fork_epoch = chain[fork].session_epoch;
    let (model, effort) = if a.account_id == chain[fork].account_id {
        picked(app, &chain[fork.saturating_sub(1)..fork], a.account_id)?
    } else {
        // The chat had gone to another account, which had no finished reply yet.
        let asked = (a.node_id.map(|n| app.store.context(n))).transpose();
        picked(
            app,
            &asked.map_err(internal)?.unwrap_or_default(),
            a.account_id,
        )?
    };
    let options = TurnOptions {
        account_id: Some(a.account_id),
        model,
        effort,
    };
    // The mode of the window it was asked in: a branch without a reply of its own yet forks one of
    // the chat it left. For the CLI that answered, which is the branch's, not for the one of the reply
    // it hangs under. That window is gone for good: the default.
    let asked_in = (a.node_id.map(|n| app.store.get_node(n)).transpose())
        .map_err(internal)?
        .flatten();
    let kept = match asked_in {
        Some(n) => mode::for_account(&app.store, n.id, a.account_id)?,
        None => Default::default(),
    };
    let session = match a.status {
        NodeStatus::Done => app.store.aside_session(id).map_err(internal)?,
        _ => None,
    };
    let user = match session {
        Some(sid) => {
            let (title, about) = (
                crate::features::describe::auto_branch_title(&a.question),
                crate::features::describe::auto_branch_description(&a.question),
            );
            let agent = clerse_protocol::Author::Agent;
            let message = NodeContent {
                text: a.question.clone(),
                model: options.model,
                effort: options.effort,
                session_epoch: fork_epoch,
                branch_head: true,
                branch_of: crate::features::chat::next_message(app, chain[fork].id)?,
                title_by: title.is_some().then_some(agent),
                title,
                described_by: about.is_some().then_some(agent),
                description: about,
                ..Default::default()
            };
            // The btw's answer, tools and session. Its cost was the btw's: this copy cost nothing.
            // Its session starts its total again: the btw's process is killed right after its
            // result, so a resume of its transcript counts from 0 (P2 real smoke: next turn's
            // total 0.00085 < the btw's 0.00716).
            let reply = NodeContent {
                cost_usd: Some(0.0),
                session_cost_usd: Some(0.0),
                session_epoch: fork_epoch,
                ..a.content.clone()
            };
            let (user, reply) = (app.store)
                .insert_aside_branch(&a, chain[fork].id, message, reply, sid, kept)
                .map_err(internal)?;
            app.emit(a.project_id, Event::NodeCreated { node: user.clone() });
            mode::announce(app, &user, kept);
            app.emit(a.project_id, Event::NodeCreated { node: reply });
            user
        }
        None => {
            // A plain turn under normal approval: the btw's denials are not in its context.
            let branch = NewBranch {
                mode: kept,
                aside: Some(id),
            };
            crate::execution::start::start_branch_turn(
                app,
                chain[fork].id,
                a.question.clone(),
                options,
                branch,
            )?
            .user_node
        }
    };
    let a = Aside {
        branch_node_id: Some(user.id),
        ..a
    };
    app.emit(a.project_id, Event::AsideUpdated { aside: a.clone() });
    Ok(a)
}

/// The last finished assistant turn with a session in `chain`.
pub(crate) fn fork_point(chain: &[Step]) -> Option<usize> {
    chain.iter().rposition(can_be_forked)
}

fn can_be_forked(n: &Step) -> bool {
    n.role == Role::Assistant && n.status == NodeStatus::Done && n.has_session
}

/// The model and effort that the newest messages of `chain` to `account` name. Another account's
/// say nothing: its CLI has other ones.
fn picked(
    app: &App,
    chain: &[Step],
    account: AccountId,
) -> Result<(Option<String>, Option<String>), RpcError> {
    let (mut model, mut effort) = (None, None);
    let asked = |s: &&Step| s.role == Role::User && s.account_id == account;
    for s in chain.iter().rev().filter(asked) {
        if let Some(n) = app.store.get_node(s.id).map_err(internal)? {
            model = model.or(n.content.model);
            effort = effort.or(n.content.effort);
        }
        if model.is_some() && effort.is_some() {
            break;
        }
    }
    Ok((model, effort))
}

/// Session, model, effort and cost base resolved from a chat chain for a forked aside process
/// (shared by `aside.ask` and `chat.describe`).
pub(crate) struct ForkContext {
    /// The last finished turn of `account`. `None`: it has no session of this chat.
    pub fork_idx: Option<usize>,
    /// The one of the newest message. The one before may be at its limit.
    pub account: AccountId,
    pub resume: Option<String>,
    pub resume_node: Option<NodeId>,
    pub resume_at: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub cost_base: Option<f64>,
}

pub(crate) fn resolve_fork(app: &Arc<App>, chain: &[Step]) -> Result<ForkContext, RpcError> {
    let account = chain.last().map_or(FIRST_ACCOUNT, |n| n.account_id);
    let fork_idx = (chain.iter()).rposition(|n| can_be_forked(n) && n.account_id == account);
    let forked = (fork_idx.map(|i| app.store.get_node(chain[i].id)))
        .transpose()
        .map_err(internal)?
        .flatten();
    let (resume, resume_node) = match forked {
        Some(n) => (n.claude_session_id, Some(n.id)),
        None => (None, None),
    };
    // The model and effort of the turn whose session is forked (the user node above that reply),
    // then the setting: another model than the session's would miss its prompt cache. With
    // nothing to fork, the newest user node that named one.
    let asked = match fork_idx.and_then(|i| i.checked_sub(1)) {
        Some(i) if chain[i].role == Role::User => &chain[i..=i],
        _ => chain,
    };
    let (model, effort) = picked(app, asked, account)?;
    let model = match model {
        Some(m) => Some(m),
        None => accounts::default_model(app, account)?,
    };
    if let Some(m) = &model {
        check_model(m)?;
    }
    // A session a live process kept appending to holds later turns too: cut the fork at the node
    // it resumes (ADR 0009), and subtract the whole session's total (the fork inherits it).
    let resume_at = match resume_node {
        Some(n) => app.store.resume_point(n).map_err(internal)?,
        None => None,
    };
    let cost_base = match &resume {
        Some(sid) => app.store.session_cost_base(sid).map_err(internal)?,
        None => Some(0.0),
    };
    Ok(ForkContext {
        fork_idx,
        account,
        resume,
        resume_node,
        resume_at,
        model,
        effort,
        cost_base,
    })
}

/// What an aside process is asked, and what again when `--resume` misses: it resumes at `fork_idx`
/// with any later messages as text, or gets the whole chain as text when there is nothing to
/// resume. Never changes what main turns send.
pub(crate) fn compose_prompt(
    history: &Replay,
    fork_idx: Option<usize>,
    prompt: &str,
) -> Result<(String, Option<Retry>), RpcError> {
    Ok(match fork_idx {
        Some(i) => (history.since(i + 1, prompt)?, history.again(prompt)),
        None => (history.before(prompt)?.text, None),
    })
}

/// Output of a non-persisted one-shot aside (`chat.describe`, ADR 0014).
pub(crate) struct OneShotResult {
    pub text: String,
    pub content: NodeContent,
    pub end: EndReason,
    pub error: Option<String>,
}

/// Asks once in a session that is not kept, and once more without `origin`'s session, with `retry`
/// as the text, if that is gone. Writes no visible `asides` row and emits no `aside_*` event.
pub(crate) async fn run_one_shot(
    app: &Arc<App>,
    setup: &Setup,
    origin: Origin,
    text: String,
    retry: Option<Retry>,
    cost_base: Option<f64>,
) -> OneShotResult {
    let mut sink = OneShotSink::default();
    let started = now_ms();
    let first = Attempt {
        app,
        setup,
        origin,
        text,
        cost_base,
        cancel: None,
        can_retry: retry.is_some(),
    };
    let mut outcome = first.run(&mut sink).await;
    if matches!(outcome, AttemptOutcome::ResumeMiss)
        && let Some(told) = retry.and_then(|r| r.told(app, vec![]))
    {
        sink = OneShotSink::default();
        let again = Attempt {
            app,
            setup,
            origin: Origin::New,
            text: told.text,
            cost_base: Some(0.0),
            cancel: None,
            can_retry: false,
        };
        outcome = again.run(&mut sink).await;
    }
    let data = match outcome {
        AttemptOutcome::Done(d) => d,
        AttemptOutcome::ResumeMiss => AttemptData::failed(Gone {
            reason: EndReason::CliError,
            message: "session not found".into(),
        }),
    };
    let content = NodeContent {
        model: sink.model,
        cost_usd: data.cost_usd,
        session_cost_usd: data.session_cost_usd,
        usage: data.usage,
        api_status: data.api_status,
        end: Some(data.end),
        finished_at: Some(now_ms().max(started)),
        error: data.error.clone(),
        ..Default::default()
    };
    OneShotResult {
        text: data.text,
        content,
        end: data.end,
        error: data.error,
    }
}

/// Where the answer goes while it is written.
trait AsideSink: Send {
    fn on_session(&mut self, _session_id: &str) {}
    fn on_model(&mut self, model: String);
    fn on_text(&mut self, _text: String) {}
    /// A piece of text is whole.
    fn on_block_end(&mut self) {}
    fn on_tool_start(&mut self, _tool: ToolStart) {}
    fn on_tool_end(&mut self, _tool: ToolEnd) {}
    /// How many tool calls the CLI denied in the finished run.
    fn on_denials(&mut self, _count: usize) {}
}

#[derive(Default)]
struct OneShotSink {
    model: Option<String>,
}

impl AsideSink for OneShotSink {
    fn on_model(&mut self, model: String) {
        self.model = Some(model);
    }
}

struct AttemptData {
    text: String,
    cost_usd: Option<f64>,
    session_cost_usd: Option<f64>,
    usage: Option<TurnUsage>,
    api_status: Option<u16>,
    end: EndReason,
    error: Option<String>,
}

impl AttemptData {
    fn failed(why: Gone) -> Self {
        AttemptData {
            text: String::new(),
            cost_usd: None,
            session_cost_usd: None,
            usage: None,
            api_status: None,
            end: why.reason,
            error: Some(why.message),
        }
    }
}

enum AttemptOutcome {
    ResumeMiss,
    Done(AttemptData),
}

/// Wait for `cancel` if provided, otherwise pend forever.
async fn wait_cancel(cancel: Option<&Notify>) {
    match cancel {
        Some(n) => n.notified().await,
        None => std::future::pending().await,
    }
}

/// One session that is asked one thing: `aside.ask` and `chat.describe`.
struct Attempt<'a> {
    app: &'a Arc<App>,
    setup: &'a Setup,
    origin: Origin,
    text: String,
    cost_base: Option<f64>,
    cancel: Option<&'a Notify>,
    /// Report a missing session as [`AttemptOutcome::ResumeMiss`], for another try.
    can_retry: bool,
}

impl Attempt<'_> {
    /// Until its turn ends, it is cancelled, or [`TIMEOUT`] passes. Every ask is refused.
    async fn run(self, sink: &mut impl AsideSink) -> AttemptOutcome {
        let deadline = Instant::now() + TIMEOUT;
        let given_up = async {
            let (reason, message) = tokio::select! {
                biased;
                _ = wait_cancel(self.cancel) => (EndReason::Cancelled, "cancelled"),
                _ = tokio::time::sleep_until(deadline) => (EndReason::CliError, "timed out"),
            };
            Gone {
                reason,
                message: message.into(),
            }
        };
        tokio::pin!(given_up);
        let opened = tokio::select! {
            biased;
            why = &mut given_up => Err(why),
            s = AnySession::open(self.app, self.setup, &self.origin) => s,
        };
        let mut session = match opened {
            Ok(s) => s,
            Err(why) => return AttemptOutcome::Done(AttemptData::failed(why)),
        };
        let prompt = Prompt {
            text: self.text,
            attachments: vec![],
        };
        let _ = session.send(&prompt, self.setup); // if it has ended already, `next` says so

        let mut said = String::new();
        let ended = loop {
            let event = tokio::select! {
                biased;
                why = &mut given_up => break Err(why),
                event = session.next() => match event {
                    Ok(event) => event,
                    Err(gone) => break Err(gone),
                },
            };
            match event {
                DriverEvent::Opened { session_id } => sink.on_session(&session_id),
                DriverEvent::Model(m) => sink.on_model(m),
                DriverEvent::TextStart => {
                    if !said.is_empty() {
                        said.push_str("\n\n");
                        sink.on_text("\n\n".into());
                    }
                }
                DriverEvent::Text(t) => {
                    said.push_str(&t);
                    sink.on_text(t);
                }
                DriverEvent::BlockEnd => sink.on_block_end(),
                DriverEvent::ToolStart(tool) => sink.on_tool_start(tool),
                DriverEvent::ToolEnd(tool) => sink.on_tool_end(tool),
                // No approval is ever given to an aside: nothing reaches the bridge.
                DriverEvent::Ask(ask) => session.refuse(ask.id, NO_TOOLS),
                DriverEvent::Limits(windows) => {
                    usage::record(self.app, &self.setup.cli, windows);
                }
                DriverEvent::TurnEnd(end) => break Ok(end),
                // A btw shows its answer only.
                DriverEvent::Thinking(_)
                | DriverEvent::Compaction(_)
                | DriverEvent::Filled(_)
                | DriverEvent::Agent(_)
                | DriverEvent::Commands(_)
                | DriverEvent::Plan(_)
                | DriverEvent::Context(_)
                | DriverEvent::ResumeAt(_)
                | DriverEvent::ToolOutput { .. }
                | DriverEvent::AskGone(_)
                | DriverEvent::YesNotSaid { .. }
                | DriverEvent::Warning(_)
                | DriverEvent::Notice(_)
                | DriverEvent::Background(_)
                | DriverEvent::OwnTurn { .. }
                | DriverEvent::Woken(_)
                | DriverEvent::SelfTurn => {}
            }
        };
        session.kill(); // the answer is in (or we gave up): nothing more is needed from it
        session.ended().await;
        match ended {
            // Not the aside's end: the caller asks again.
            Ok(TurnEnd {
                end: End::SessionGone,
                ..
            }) if self.can_retry => AttemptOutcome::ResumeMiss,
            Ok(turn) => {
                sink.on_denials(turn.denied);
                let mut data = answered(turn, said, self.cost_base);
                if data.end == EndReason::Auth {
                    let hint = |said| accounts::not_signed_in(self.app, &self.setup.cli, said);
                    data.error = data.error.map(hint);
                }
                AttemptOutcome::Done(data)
            }
            Err(why) => AttemptOutcome::Done(AttemptData {
                text: said,
                ..AttemptData::failed(why)
            }),
        }
    }
}

/// `said`: the text as it was shown; the CLI's final text is the one that counts.
fn answered(turn: TurnEnd, said: String, cost_base: Option<f64>) -> AttemptData {
    let (end, api_status, error) = match turn.end {
        End::Completed => (EndReason::Completed, None, None),
        End::Failed {
            reason,
            api_status,
            message,
        } => (reason, api_status, Some(message)),
        End::Interrupted => (EndReason::Cancelled, None, Some("cancelled".into())), // not by us
        End::SessionGone => (EndReason::CliError, None, Some(turn.text.clone())),
    };
    AttemptData {
        text: if turn.text.is_empty() {
            said
        } else {
            turn.text
        },
        cost_usd: per_turn_cost(turn.cost_turn, turn.cost_session, cost_base),
        session_cost_usd: turn.cost_session,
        usage: TurnUsage::from_cli_usage(&turn.usage),
        api_status,
        end,
        error,
    }
}

/// Frees the running slot however the task ends.
struct Slot(Arc<App>, AsideId);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0
            .asides
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
    }
}

struct Run {
    app: Arc<App>,
    aside: Aside,
    setup: Setup,
    cost_base: Option<f64>,
    /// The reply whose session it forks.
    forked: Option<NodeId>,
    cancel: Arc<Notify>,
    /// For one more try without the session it forks; taken when that is gone.
    retry: Option<Retry>,
}

/// A run stopped before `finish` (the daemon shut down and aborted its task): keep what its
/// clients were shown. The row stays `streaming`; startup recovery marks it ended.
impl Drop for Run {
    fn drop(&mut self) {
        if self.aside.status == NodeStatus::Streaming {
            save_running(&self.app, &self.aside);
        }
    }
}

struct BtwSink<'a> {
    app: &'a Arc<App>,
    aside: &'a mut Aside,
    forked: Option<NodeId>,
}

impl BtwSink<'_> {
    /// Write the running aside's row as it stands.
    fn save(&self) {
        save_running(self.app, self.aside);
    }
}

/// Write the row of `a`, still running, as it stands (its streamed text and tool calls).
fn save_running(app: &App, a: &Aside) {
    if let Err(e) = app.store.save_aside(a) {
        eprintln!("clerse-daemon: could not save aside {}: {e}", a.id);
    }
}

impl AsideSink for BtwSink<'_> {
    fn on_session(&mut self, session_id: &str) {
        if let Err(e) = self.app.store.set_aside_session(self.aside.id, session_id) {
            eprintln!(
                "clerse-daemon: could not save aside {} session: {e}",
                self.aside.id
            );
        }
    }

    fn on_model(&mut self, model: String) {
        self.aside.content.model = Some(model);
    }

    /// A branch made from this btw tells its first turn once (`deny_note`). Set either way, so a
    /// restarted btw's earlier denials do not linger.
    fn on_denials(&mut self, count: usize) {
        if let Err(e) = self.app.store.set_aside_deny_note(self.aside.id, count > 0) {
            eprintln!(
                "clerse-daemon: could not save aside {} denials: {e}",
                self.aside.id
            );
        }
    }

    /// The text so far goes into the aside (saved every few seconds,
    /// ADR 0021; reads have it at once); the CLI's final answer replaces it when the run
    /// ends.
    fn on_text(&mut self, text: String) {
        let whole = &mut self.aside.content.text;
        let offset = u32::try_from(whole.len()).ok();
        whole.push_str(&text);
        (self.app.store).append_live_aside(self.aside.id, &text, whole);
        self.app.emit(
            self.aside.project_id,
            Event::AsideDelta {
                aside_id: self.aside.id,
                text,
                offset,
            },
        );
    }

    fn on_block_end(&mut self) {
        self.save();
    }

    fn on_tool_start(&mut self, tool: ToolStart) {
        self.aside.content.tools.push(ToolCall {
            id: tool.id,
            name: tool.name,
            kind: tool.kind,
            input: tool.input,
            started_at: Some(now_ms()),
            // The answer kept is the CLI's final one, written after every call.
            text_offset: Some(0),
            ..Default::default()
        });
        self.save();
    }

    /// Without the files it changed: a btw edits nothing.
    fn on_tool_end(&mut self, tool: ToolEnd) {
        if let Some(t) = self
            .aside
            .content
            .tools
            .iter_mut()
            .find(|t| t.id == tool.id)
        {
            t.result = Some(tool.output);
            t.is_error = tool.is_error;
            t.stopped = tool.stopped;
            t.finished_at = Some(now_ms());
            if let Some(node) = self.aside.node_id {
                let project = self.aside.project_id;
                crate::features::plan::on_btw_result(self.app, project, node, self.forked, t);
            }
        }
    }
}

impl Run {
    async fn run(mut self, origin: Origin, text: String) {
        let _slot = Slot(self.app.clone(), self.aside.id);
        if self.attempt(origin, text).await
            && let Some(retry) = self.retry.take()
        {
            let Some(told) = retry.told(&self.app, vec![]) else {
                let why =
                    "the CLI no longer has this chat's session, and the chat could not be read";
                self.finish(EndReason::CliError, Some(why.into()));
                return;
            };
            self.aside.content = Default::default();
            self.cost_base = Some(0.0);
            self.attempt(Origin::New, told.text).await;
        }
    }

    /// One session. Returns true when it was to go on from one that is gone, and nothing was shown
    /// or saved: the caller asks again; nothing was finished.
    async fn attempt(&mut self, origin: Origin, text: String) -> bool {
        let attempt = Attempt {
            app: &self.app,
            setup: &self.setup,
            origin,
            text,
            cost_base: self.cost_base,
            cancel: Some(&self.cancel),
            can_retry: self.retry.is_some(),
        };
        let outcome = attempt
            .run(&mut BtwSink {
                app: &self.app,
                aside: &mut self.aside,
                forked: self.forked,
            })
            .await;
        match outcome {
            AttemptOutcome::ResumeMiss => true,
            AttemptOutcome::Done(data) => {
                let c = &mut self.aside.content;
                c.text = data.text;
                c.session_cost_usd = data.session_cost_usd;
                c.cost_usd = data.cost_usd;
                c.usage = data.usage;
                c.api_status = data.api_status;
                self.finish(data.end, data.error);
                false
            }
        }
    }

    /// Save the final state and tell clients.
    fn finish(&mut self, end: EndReason, error: Option<String>) {
        let a = &mut self.aside;
        a.content.end = Some(end);
        a.content.finished_at = Some(now_ms().max(a.created_at));
        a.status = if end == EndReason::Completed {
            NodeStatus::Done
        } else {
            NodeStatus::Error
        };
        if a.status == NodeStatus::Error {
            a.content.error = Some(error.unwrap_or_else(|| "side question failed".into()));
        }
        if let Err(e) = self.app.store.save_aside(a) {
            eprintln!("clerse-daemon: could not save aside {}: {e}", a.id);
            a.status = NodeStatus::Error;
            a.content.end = Some(EndReason::NotSaved);
            a.content.error = Some(self.app.store.why_unsaved(&e));
            save_running(&self.app, a); // so that it reads as ended until it can be written
        }
        self.app
            .emit(a.project_id, Event::AsideUpdated { aside: a.clone() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both turns failed, so there is no session to fork: the newest message says who is asked.
    #[tokio::test]
    async fn a_side_question_takes_no_model_of_another_account() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = App::for_test(store);
        let codex = accounts::add(&app, Driver::Codex, "Codex".into(), None, None);
        let codex = codex.unwrap().id;
        let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
        let mut last = None;
        for (account, model) in [(1, Some("opus")), (codex, None)] {
            for (role, status) in [
                (Role::User, NodeStatus::Done),
                (Role::Assistant, NodeStatus::Error),
            ] {
                let model = model.filter(|_| role == Role::User).map(str::to_owned);
                let content = NodeContent {
                    effort: model.is_some().then(|| "high".into()),
                    model,
                    ..Default::default()
                };
                let n = (app.store).insert_node_as(Some(account), p, last, role, status, content);
                last = Some(n.unwrap().id);
            }
        }
        let chain = app.store.context(last.unwrap()).unwrap();
        let fork = resolve_fork(&app, &chain).unwrap();
        assert_eq!((fork.account, fork.model, fork.effort), (codex, None, None));
        let fork = resolve_fork(&app, &chain[..2]).unwrap();
        assert_eq!((fork.account, fork.model.as_deref()), (1, Some("opus")));
    }

    /// Else a message without its answer stands in the chat, and the next press makes another one.
    #[tokio::test]
    async fn a_branch_that_cannot_be_stored_whole_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = App::for_test(store);
        let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
        let node = |parent, role| {
            let done = NodeStatus::Done;
            (app.store
                .insert_node(p, parent, role, done, NodeContent::default()))
            .unwrap()
        };
        let root = node(None, Role::User);
        let mut reply = node(Some(root.id), Role::Assistant);
        reply.claude_session_id = Some("s0".into());
        app.store.save_node(&reply).unwrap();
        let mut a = (app
            .store
            .insert_aside(p, Some(reply.id), Some(reply.id), "why?"))
        .unwrap();
        a.status = NodeStatus::Done;
        app.store.save_aside(&a).unwrap();
        app.store.set_aside_session(a.id, "s1").unwrap();
        app.store.refuse_replies();
        let before = app.store.list_visible_nodes(p).unwrap();
        let mut events = app.events.subscribe();
        assert!(branch(&app, a.id).is_err());
        assert_eq!(app.store.list_visible_nodes(p).unwrap(), before);
        let now = app.store.get_aside(a.id).unwrap().unwrap();
        assert_eq!(now.branch_node_id, None);
        assert!(events.try_recv().is_err(), "nothing has happened");
    }

    /// Its turn had started, and was paid for; the next press started another one.
    #[tokio::test]
    async fn a_question_that_cannot_be_linked_to_its_branch_is_not_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("btw.db");
        let app = App::for_test(crate::data::store::Store::open(&path).unwrap());
        let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
        let node = |parent, role| {
            let content = NodeContent::default();
            (app.store
                .insert_node(p, parent, role, NodeStatus::Done, content))
            .unwrap()
        };
        let root = node(None, Role::User);
        let mut reply = node(Some(root.id), Role::Assistant);
        reply.claude_session_id = Some("s0".into());
        app.store.save_node(&reply).unwrap();
        let (at, under) = (Some(reply.id), Some(reply.id));
        let mut a = app.store.insert_aside(p, at, under, "why?").unwrap();
        a.status = NodeStatus::Error;
        app.store.save_aside(&a).unwrap();
        let db = rusqlite::Connection::open(&path).unwrap();
        let refuse = "CREATE TRIGGER no_link BEFORE UPDATE OF branch_node_id ON asides
                      BEGIN SELECT RAISE(ABORT, 'no room'); END";
        db.execute_batch(refuse).unwrap();
        let before = app.store.list_visible_nodes(p).unwrap();
        assert!(branch(&app, a.id).is_err());
        assert_eq!(app.store.list_visible_nodes(p).unwrap(), before);
        assert_eq!(app.work().turns, 0);

        db.execute_batch("DROP TRIGGER no_link").unwrap();
        let made = branch(&app, a.id).unwrap().branch_node_id;
        assert!(made.is_some());
        let stored = app.store.get_aside(a.id).unwrap().unwrap();
        assert_eq!(stored.branch_node_id, made);
    }

    /// The chat went from Codex to Claude, whose first reply still runs: the question was Claude's,
    /// and its branch hangs under Codex's reply.
    #[tokio::test]
    async fn a_branch_takes_bypass_only_if_it_was_picked_for_the_cli_that_answered() {
        use clerse_protocol::PermissionMode::{Auto, Bypass};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = App::for_test(store);
        let codex = accounts::add(&app, Driver::Codex, "Codex".into(), None, None);
        let codex = codex.unwrap().id;
        // Answered, and not: then the branch asks again.
        for status in [NodeStatus::Done, NodeStatus::Error] {
            for (picked, kept) in [(codex, Auto), (FIRST_ACCOUNT, Bypass)] {
                let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
                let node = |account, parent, role, status| {
                    let content = NodeContent::default();
                    (app.store)
                        .insert_node_as(Some(account), p, parent, role, status, content)
                        .unwrap()
                };
                let root = node(codex, None, Role::User, NodeStatus::Done);
                let mut under = node(codex, Some(root.id), Role::Assistant, NodeStatus::Done);
                under.claude_session_id = Some("s0".into());
                app.store.save_node(&under).unwrap();
                let next = node(FIRST_ACCOUNT, Some(under.id), Role::User, NodeStatus::Done);
                let (reply, runs) = (Role::Assistant, NodeStatus::Streaming);
                let runs = node(FIRST_ACCOUNT, Some(next.id), reply, runs).id;
                let account = Some(FIRST_ACCOUNT);
                let a = (app.store).insert_aside_as(account, p, Some(runs), Some(under.id), "why?");
                let a = Aside {
                    status,
                    ..a.unwrap()
                };
                app.store.save_aside(&a).unwrap();
                app.store.set_aside_session(a.id, "s1").unwrap();
                mode::set_mode(&app, runs, Bypass, Some(picked)).unwrap();

                let made = branch(&app, a.id).unwrap().branch_node_id.unwrap();
                let made = app.store.get_node(made).unwrap().unwrap();
                assert_eq!(made.account_id, FIRST_ACCOUNT);
                let is = mode::for_account(&app.store, made.id, FIRST_ACCOUNT).unwrap();
                assert_eq!(is, kept, "{status:?}, picked for {picked}");
                if status == NodeStatus::Error {
                    assert_eq!(made.content.permission_mode, Some(kept));
                }
            }
        }
    }
}
