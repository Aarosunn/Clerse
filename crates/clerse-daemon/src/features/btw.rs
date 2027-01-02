//! Side questions ("btw", ADR 0007): a second, short-lived session that forks the chat's last
//! finished one. It lives in the `asides` table and takes no turn slot.

use crate::App;
use crate::data::store::{NewAside, NewAttachment, NewBranch, Step, now_ms, without_words};
use crate::drivers::event::{DriverEvent, End, ToolEnd, ToolStart, TurnEnd};
use crate::drivers::{
    self, AnySession, Folders, Gone, NotOpen, Origin, Prompt, PromptText, Purpose, Setup,
};
use crate::errors::{bad_request, internal, not_found};
use crate::execution::held::Held;
use crate::execution::history::{Replay, Retry};
use crate::execution::start::{check_model, check_prompt, task_list_id};
use crate::execution::turn::per_turn_cost;
use crate::features::agents::refuse_agents_chat;
use crate::features::attachments::{input_of, new_attachment, text_block};
use crate::features::{accounts, agent_tools, figures, folder, mode, session_name, usage};
use crate::in_time::InOrder;
use clerse_protocol::{
    AccountId, Aside, AsideId, AttachmentInput, AttachmentKind, Driver, EndReason, ErrorCode,
    Event, FIRST_ACCOUNT, FormulaAsk, NodeContent, NodeId, NodeStatus, ProjectId, Role, RpcError,
    ToolCall, TurnOptions, TurnUsage, ViewId, ViewKind,
};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

const MAX_RUNNING: usize = 2;
const TIMEOUT: Duration = Duration::from_secs(120);
const NO_TOOLS: &str = "side questions cannot use tools that need permission";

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

const ABOUT_THE_FIGURE: &str = "[The question is about \"The figure\" above: the source, as it is \
now, of one figure that the user has on the canvas. If the user asks for a change to it, answer with \
one `ui` block that holds the whole figure with the change, and at most one sentence beside it. \
Otherwise answer in words.]";

const ABOUT_THE_FORMULA: &str = "[\"The formula\" above is from a reply of yours, as you wrote it. \
Clerse could not draw it: it draws LaTeX as KaTeX does, with the commands of KaTeX only. Answer only \
with the same formula, corrected, in the same marks and on lines of its own: no other words and no \
code block. Keep its meaning. If it was too long, answer with several formulas, one under the other. \
No tool is needed.]";

fn note(name: &str, data: String) -> AttachmentInput {
    AttachmentInput {
        kind: AttachmentKind::Note,
        name: name.into(),
        media_type: None,
        data,
        upload: None,
    }
}

struct About {
    foreign: String,
    how_to_answer: String,
}

fn of_the_formula(formula: &FormulaAsk) -> Result<About, RpcError> {
    check_prompt(&formula.source)?;
    let why = formula.why.as_deref().filter(|why| !why.trim().is_empty());
    if let Some(why) = why {
        check_prompt(why)?;
    }
    let notes = [
        Some(("The formula", formula.source.as_str())),
        why.map(|why| ("Why it cannot be drawn", why)),
    ];
    let blocks = notes.into_iter().flatten();
    let blocks: Vec<String> = blocks
        .map(|(name, data)| text_block(&note(name, data.into())))
        .collect();
    let how_to_answer = clerse_sprig::how_to_answer().unwrap_or(ABOUT_THE_FORMULA);
    Ok(About {
        foreign: blocks.join("\n\n"),
        how_to_answer: text_block(&note("How to answer", how_to_answer.into())),
    })
}

fn of_the_figure(
    app: &App,
    project: ProjectId,
    view_id: ViewId,
) -> Result<[NewAttachment; 2], RpcError> {
    let view = app.store.get_view(view_id).map_err(internal)?;
    let view = view
        .filter(|v| v.project_id == project)
        .ok_or_else(|| not_found(format!("no view {view_id} in project {project}")))?;
    let (ViewKind::Figure, Some(text)) = (view.item.kind, view.item.text) else {
        return Err(bad_request(format!("view {view_id} is not a figure")));
    };
    let notes = [
        note("The figure", text),
        note("How to answer", ABOUT_THE_FIGURE.into()),
    ];
    Ok(notes.map(|input| new_attachment(input, Some(view_id))))
}

pub(crate) fn ask(
    app: &Arc<App>,
    node_id: NodeId,
    prompt: String,
    view_id: Option<ViewId>,
    formula: Option<FormulaAsk>,
) -> Result<Aside, RpcError> {
    check_prompt(&prompt)?;
    if view_id.is_some() && formula.is_some() {
        return Err(bad_request(
            "a side question is about one figure or formula",
        ));
    }
    let of_the_formula = formula.as_ref().map(of_the_formula).transpose()?;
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
    // Only the node's own `/clear` epoch (ADR 0015).
    let epoch = node.content.session_epoch;
    let epoch_chain = crate::features::clear::epoch_suffix(&chain, epoch);
    let fork = resolve_fork(app, epoch_chain)?;
    let cli = accounts::cli(app, fork.account)?;
    check_driver(cli.driver)?;
    let folders = Folders::beside(app, &project, node_id, epoch_chain, fork.fork_idx)?;
    let own_settings = folder::for_side_run(app, &folders, cli.driver)?;
    let figure = view_id
        .map(|v| of_the_figure(app, project.id, v))
        .transpose()?;
    let of_the_figure = figure.as_ref().map(|notes| {
        let [foreign, how_to_answer] = notes.each_ref().map(|n| text_block(&n.input));
        About {
            foreign,
            how_to_answer,
        }
    });
    let has_plan =
        cli.driver == Driver::Claude && crate::features::plan::has_plan(app, node_id, fork.account);
    let hint = if has_plan {
        crate::features::plan::BTW_HINT
    } else {
        ""
    };
    let ask_prompt = match of_the_figure.or(of_the_formula) {
        Some(about) => PromptText::own(format!("{}\n\n{prompt}{hint}", about.how_to_answer))
            .behind(format!("{FRAMING}\n\n{}", about.foreign), "\n\n"),
        None => PromptText::own(format!("{FRAMING}\n\n{prompt}{hint}")),
    };
    let (text, fallback) = {
        let history = Replay::load(app, folders.works_in.named(), epoch_chain, fork.account)?;
        compose_prompt(&history, fork.fork_idx, ask_prompt)?
    };

    let forked = fork.resume_node.unwrap_or(node_id);
    let task_list = task_list_id(app, forked, epoch, fork.account)?;
    let agent_tools = agent_tools::offered(app)?;
    let figures = figures::wanted(app)?;
    let name = session_name::of_side_question(&app.store, node_id).map_err(internal)?;

    let cancel = Arc::new(Notify::new());
    let order = app.clear_changes();
    crate::execution::start::not_hidden(app, node_id)?;
    let mut running = app
        .asides
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    app.not_stopping()?;
    if running.len() >= MAX_RUNNING {
        return Err(RpcError::new(
            ErrorCode::Busy,
            format!("{MAX_RUNNING} side questions are already running"),
        ));
    }
    let under = fork_point(epoch_chain).map(|i| epoch_chain[i].id);
    let aside = (app.store)
        .insert_aside_as(
            Some(fork.account),
            project.id,
            Some(node.id),
            under,
            NewAside {
                question: &prompt,
                repos: Some(folders.repos()),
                figure: view_id.zip(figure.as_ref().map(<[_; 2]>::as_slice)),
                formula: formula.map(|f| f.source),
            },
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
    drop(order);

    let setup = Setup {
        cli,
        folders,
        model: fork.model,
        effort: fork.effort,
        purpose: Purpose::Aside,
        chat_key: task_list,
        // Another list of tools than its chat's loses the prompt cache (ADR 0007).
        agent_tools,
        figures,
        own_settings,
    };
    let run = Run {
        app: app.clone(),
        aside: aside.clone(),
        setup,
        name,
        cost_base: fork.cost_base,
        forked: fork.resume_node,
        cancel,
        retry: fallback,
    };
    app.spawn(run.run(Origin::from(fork.resume, fork.resume_at), text));
    Ok(aside)
}

pub(crate) fn running(app: &App) -> Vec<(AsideId, Arc<Notify>)> {
    let running = app
        .asides
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let running = running.iter().map(|(id, cancel)| (*id, cancel.clone()));
    running.collect()
}

pub(crate) fn get(app: &App, id: AsideId) -> Result<Aside, RpcError> {
    let aside = app.store.get_aside(id).map_err(internal)?;
    let is_there = !app.store.aside_deleted(id).map_err(internal)?;
    (aside.filter(|_| is_there)).ok_or_else(|| not_found(format!("no aside {id}")))
}

pub(crate) fn cancel(app: &App, id: AsideId) {
    let n = app
        .asides
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&id)
        .cloned();
    if let Some(n) = n {
        n.notify_one();
    }
}

pub(crate) fn delete(app: &App, id: AsideId) -> Result<(), RpcError> {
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

pub(crate) fn restore(app: &App, id: AsideId) -> Result<Aside, RpcError> {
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

pub(crate) fn branch(app: &Arc<App>, id: AsideId) -> Result<Aside, RpcError> {
    static BRANCHING: Mutex<()> = Mutex::new(());
    let _one = BRANCHING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let a = app
        .store
        .get_aside(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no aside {id}")))?;
    if app.store.aside_deleted(id).map_err(internal)? {
        return Err(not_found(format!("aside {id} is deleted")));
    }
    if a.status == NodeStatus::Streaming {
        return Err(bad_request(
            "the btw is still answering: branch once it is done",
        ));
    }
    if let Some(b) = a.branch_node_id
        && !app.store.is_hidden(b).map_err(internal)?
    {
        return Ok(a);
    }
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
    crate::execution::start::not_hidden(app, chain[fork].id)?;
    let fork_epoch = chain[fork].session_epoch;
    let (model, effort) = if a.account_id == chain[fork].account_id {
        picked(app, &chain[fork.saturating_sub(1)..fork], a.account_id)?
    } else {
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
            let figure = asked_with(app, &a)?;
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
                repos: a.content.repos.clone(),
                ..Default::default()
            };
            // Its cost was the btw's. Its session counts from 0 again: the btw's process is killed right after
            // its result (measured: the next turn's total was below the btw's).
            let reply = NodeContent {
                cost_usd: Some(0.0),
                session_cost_usd: Some(0.0),
                session_epoch: fork_epoch,
                attachments: vec![],
                repos: None,
                formula: None,
                ..a.content.clone()
            };
            let _order = app.clear_changes();
            crate::execution::start::not_hidden(app, chain[fork].id)?;
            if app.store.aside_session(id).map_err(internal)?.as_ref() != Some(&sid) {
                return Err(not_found(format!("the chat of aside {id} was erased")));
            }
            let (user, reply) = (app.store)
                .insert_aside_branch(&a, chain[fork].id, (message, &figure), reply, sid, kept)
                .map_err(internal)?;
            app.emit(a.project_id, Event::NodeCreated { node: user.clone() });
            mode::announce(app, &user, kept);
            app.emit(a.project_id, Event::NodeCreated { node: reply });
            user
        }
        None => {
            let branch = NewBranch {
                mode: kept,
                aside: Some(id),
            };
            crate::execution::start::start_branch_turn(
                app,
                chain[fork].id,
                a.question.clone(),
                options,
                figure_now(app, &a)?,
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

fn asked_with(app: &App, a: &Aside) -> Result<Vec<NewAttachment>, RpcError> {
    let ids = a.content.attachments.iter().map(|told| told.id);
    let told = ids.map(|id| app.store.get_attachment(id).map_err(internal));
    let told = told.filter_map(Result::transpose);
    told.map(|told| {
        told.map(|told| {
            let view = told.attachment.view_id;
            new_attachment(input_of(told), view)
        })
    })
    .collect()
}

fn figure_now(app: &App, a: &Aside) -> Result<Vec<NewAttachment>, RpcError> {
    let notes = match a.view_id.map(|v| of_the_figure(app, a.project_id, v)) {
        Some(Err(e)) if matches!(e.code, ErrorCode::NotFound | ErrorCode::BadRequest) => None,
        notes => notes.transpose()?,
    };
    Ok(notes.into_iter().flatten().collect())
}

pub(crate) fn fork_point(chain: &[Step]) -> Option<usize> {
    chain.iter().rposition(can_be_forked)
}

fn own_fork_point(chain: &[Step], account: AccountId) -> Option<usize> {
    (chain.iter()).rposition(|n| can_be_forked(n) && n.account_id == account)
}

fn can_be_forked(n: &Step) -> bool {
    n.role == Role::Assistant && n.status == NodeStatus::Done && n.has_session
}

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

pub(crate) struct ForkContext {
    pub fork_idx: Option<usize>,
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
    let fork_idx = own_fork_point(chain, account);
    let forked = (fork_idx.map(|i| app.store.get_node(chain[i].id)))
        .transpose()
        .map_err(internal)?
        .flatten();
    let (resume, resume_node) = match forked {
        Some(n) => (n.claude_session_id, Some(n.id)),
        None => (None, None),
    };
    // Another model than the forked session's misses its prompt cache (ADR 0007).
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
    // The session may hold later turns too: cut the fork at this node, and subtract the whole
    // session's total (ADR 0009).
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

pub(crate) fn compose_prompt(
    history: &Replay,
    fork_idx: Option<usize>,
    prompt: PromptText,
) -> Result<(PromptText, Option<Retry>), RpcError> {
    Ok(match fork_idx {
        Some(i) => (history.since(i + 1, prompt.clone())?, history.again(prompt)),
        None => (history.before(prompt)?.text, None),
    })
}

pub(crate) struct OneShotResult {
    pub text: String,
    pub content: NodeContent,
}

pub(crate) async fn run_one_shot(
    app: &Arc<App>,
    setup: &Setup,
    origin: Origin,
    text: PromptText,
    retry: Option<Retry>,
    cost_base: Option<f64>,
) -> OneShotResult {
    let mut sink = OneShotSink::default();
    let started = now_ms();
    let first = Attempt {
        app,
        setup,
        origin,
        name: None,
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
            name: None,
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
            log: Some("its session is gone".into()),
        }),
    };
    if let Some(why) = data.log {
        eprintln!("clerse-daemon: a description failed: {why}");
    }
    let content = NodeContent {
        model: sink.model,
        cost_usd: data.cost_usd,
        session_cost_usd: data.session_cost_usd,
        usage: data.usage,
        api_status: data.api_status,
        end: Some(data.end),
        finished_at: Some(now_ms().max(started)),
        error: data.error,
        ..Default::default()
    };
    OneShotResult {
        text: data.text,
        content,
    }
}

trait AsideSink: Send {
    fn on_session(&mut self, _session_id: &str) {}
    fn on_model(&mut self, model: String);
    fn on_text(&mut self, _text: String) {}
    fn on_block_end(&mut self) {}
    fn on_tool_start(&mut self, _tool: ToolStart) {}
    fn on_tool_end(&mut self, _tool: ToolEnd) {}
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
    log: Option<String>,
}

impl AttemptData {
    fn failed(why: Gone) -> Self {
        AttemptData {
            log: (why.reason != EndReason::Cancelled).then(|| why.for_log()),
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

async fn wait_cancel(cancel: Option<&Notify>) {
    match cancel {
        Some(n) => n.notified().await,
        None => std::future::pending().await,
    }
}

struct Attempt<'a> {
    app: &'a Arc<App>,
    setup: &'a Setup,
    origin: Origin,
    name: Option<&'a str>,
    text: PromptText,
    cost_base: Option<f64>,
    cancel: Option<&'a Notify>,
    can_retry: bool,
}

impl Attempt<'_> {
    async fn run(self, sink: &mut impl AsideSink) -> AttemptOutcome {
        let deadline = Instant::now() + TIMEOUT;
        let mut cost_base = self.cost_base;
        let given_up = async {
            let (reason, message) = tokio::select! {
                biased;
                _ = wait_cancel(self.cancel) => (EndReason::Cancelled, "cancelled"),
                _ = tokio::time::sleep_until(deadline) => (EndReason::CliError, "timed out"),
            };
            Gone {
                reason,
                message: message.into(),
                log: Some(message.into()),
            }
        };
        tokio::pin!(given_up);
        let opened = tokio::select! {
            biased;
            why = &mut given_up => Err(NotOpen::Failed(why)),
            s = AnySession::open(self.app, self.setup, &self.origin, self.name) => s,
        };
        let mut session = match opened {
            Ok(s) => s,
            Err(NotOpen::SessionGone(_)) if self.can_retry => return AttemptOutcome::ResumeMiss,
            Err(not) => return AttemptOutcome::Done(AttemptData::failed(not.into_gone())),
        };
        let prompt = Prompt {
            text: self.text,
            attachments: vec![],
        };
        let _ = session.send(&prompt, self.setup);

        let mut said = String::new();
        let mut held = Held::default();
        let ended = loop {
            if let Some(end) = held.left_alone(&session, false, cost_base) {
                break Ok(end);
            }
            let event = tokio::select! {
                biased;
                mut why = &mut given_up => {
                    if held.waits() && why.reason != EndReason::Cancelled {
                        why.message += " while an agent it had left work to was still at work";
                        why.log = Some(why.message.clone());
                    }
                    break Err(why);
                }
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
                DriverEvent::Ask(ask) => session.refuse(ask.id, NO_TOOLS),
                DriverEvent::Limits(windows) => {
                    usage::record(self.app, &self.setup.cli, windows);
                }
                DriverEvent::TurnEnd(end) => {
                    if let Some(end) = held.turn_over(end, &session, &mut cost_base) {
                        break Ok(end);
                    }
                }
                DriverEvent::Woken(_) => held.next_turn(),
                DriverEvent::OwnTurn { cost } => held.add_cost(cost),
                DriverEvent::Thinking(_)
                | DriverEvent::ToolComing(_)
                | DriverEvent::Compaction(_)
                | DriverEvent::Filled(_)
                | DriverEvent::Agent(_)
                | DriverEvent::Commands(_)
                | DriverEvent::Plan(_)
                | DriverEvent::Context(_)
                | DriverEvent::ResumeAt(_)
                | DriverEvent::ToolOutput { .. }
                | DriverEvent::AskGone(_)
                | DriverEvent::PhoneAnswered(_)
                | DriverEvent::YesNotSaid { .. }
                | DriverEvent::Warning(_)
                | DriverEvent::Notice(_)
                | DriverEvent::Background(_)
                | DriverEvent::SelfTurn => {}
            }
        };
        session.kill();
        session.ended().await;
        match ended {
            Ok(TurnEnd {
                end: End::SessionGone,
                ..
            }) if self.can_retry => AttemptOutcome::ResumeMiss,
            Ok(turn) => {
                sink.on_denials(turn.denied);
                let mut data = answered(turn, said, cost_base);
                if data.end == EndReason::Auth {
                    let hint = |said| accounts::not_signed_in(self.app, &self.setup.cli, said);
                    data.error = data.error.map(hint);
                }
                AttemptOutcome::Done(data)
            }
            Err(why) => AttemptOutcome::Done(AttemptData {
                text: said,
                cost_usd: held.take_cost(),
                ..AttemptData::failed(why)
            }),
        }
    }
}

fn answered(turn: TurnEnd, said: String, cost_base: Option<f64>) -> AttemptData {
    let log = turn.end.failure_for_log();
    let (end, api_status, error) = match turn.end {
        End::Completed => (EndReason::Completed, None, None),
        End::Failed {
            reason,
            api_status,
            message,
            ..
        } => (reason, api_status, Some(message)),
        End::Interrupted => (EndReason::Cancelled, None, Some("cancelled".into())),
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
        log,
    }
}

struct Slot(Arc<App>, AsideId);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0
            .asides
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.1);
        self.0.turn_ended.notify_waiters();
    }
}

struct Run {
    app: Arc<App>,
    aside: Aside,
    setup: Setup,
    name: Option<String>,
    cost_base: Option<f64>,
    forked: Option<NodeId>,
    cancel: Arc<Notify>,
    retry: Option<Retry>,
}

impl Drop for Run {
    fn drop(&mut self) {
        if self.aside.status == NodeStatus::Streaming {
            save_running(&self.app, &mut self.aside);
        }
    }
}

struct BtwSink<'a> {
    app: &'a Arc<App>,
    aside: &'a mut Aside,
    forked: Option<NodeId>,
}

impl BtwSink<'_> {
    fn save(&mut self) {
        save_running(self.app, self.aside);
    }
}

type NoWipe<'a> = InOrder<MutexGuard<'a, HashSet<AsideId>>>;

fn forget_if_wiped<'a>(app: &'a App, a: &mut Aside) -> NoWipe<'a> {
    let wiped = app.store.wiped_asides();
    if wiped.contains(&a.id) {
        a.question.clear();
        a.content = without_words(&a.content);
    }
    wiped
}

fn save_running(app: &App, a: &mut Aside) {
    let _no_wipe = forget_if_wiped(app, a);
    save(app, a);
}

fn save(app: &App, a: &Aside) {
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

    fn on_denials(&mut self, count: usize) {
        if let Err(e) = self.app.store.set_aside_deny_note(self.aside.id, count > 0) {
            eprintln!(
                "clerse-daemon: could not save aside {} denials: {e}",
                self.aside.id
            );
        }
    }

    fn on_text(&mut self, text: String) {
        let wiped = forget_if_wiped(self.app, self.aside);
        if wiped.contains(&self.aside.id) {
            return;
        }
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
            text_offset: Some(0),
            ..Default::default()
        });
        self.save();
    }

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
    async fn run(mut self, origin: Origin, text: PromptText) {
        let _slot = Slot(self.app.clone(), self.aside.id);
        if self.attempt(origin, text).await
            && let Some(retry) = self.retry.take()
        {
            let Some(told) = retry.told(&self.app, vec![]) else {
                let why =
                    "the CLI no longer has this chat's session, and the chat could not be read";
                let gone = Gone {
                    reason: EndReason::CliError,
                    message: why.into(),
                    log: Some("its session is gone, and the chat could not be read".into()),
                };
                self.log_failure(&gone.for_log());
                self.finish(gone.reason, Some(gone.message));
                return;
            };
            self.aside.content = NodeContent {
                repos: self.aside.content.repos.take(),
                formula: self.aside.content.formula.take(),
                ..Default::default()
            };
            self.cost_base = Some(0.0);
            self.attempt(Origin::New, told.text).await;
        }
    }

    async fn attempt(&mut self, origin: Origin, text: PromptText) -> bool {
        let attempt = Attempt {
            app: &self.app,
            setup: &self.setup,
            origin,
            name: self.name.as_deref(),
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
                if let Some(why) = data.log {
                    self.log_failure(&why);
                }
                self.finish(data.end, data.error);
                false
            }
        }
    }

    fn log_failure(&self, why: &str) {
        eprintln!("clerse-daemon: aside {} failed: {why}", self.aside.id);
    }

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
        let _no_wipe = forget_if_wiped(&self.app, a);
        if let Err(e) = self.app.store.save_aside(a) {
            eprintln!("clerse-daemon: could not save aside {}: {e}", a.id);
            a.status = NodeStatus::Error;
            a.content.end = Some(EndReason::NotSaved);
            a.content.error = Some(self.app.store.why_unsaved(&e));
            save(&self.app, a);
        }
        if let Ok(kept) = self.app.store.get_aside(a.id) {
            (a.view_id, a.content.attachments) =
                kept.map_or_default(|kept| (kept.view_id, kept.content.attachments));
        }
        self.app.store.to_disk().notify_one();
        self.app
            .emit(a.project_id, Event::AsideUpdated { aside: a.clone() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::turn::stop_pending;

    fn run_of(app: &Arc<App>, aside: Aside) -> Run {
        let cli = accounts::Cli {
            account: FIRST_ACCOUNT,
            driver: Driver::Claude,
            bin: "claude".into(),
            config_dir: None,
        };
        let setup = Setup {
            cli,
            folders: Folders::unread("/tmp/btw".as_ref()),
            model: None,
            effort: None,
            purpose: Purpose::Aside,
            chat_key: String::new(),
            agent_tools: None,
            figures: false,
            own_settings: true,
        };
        Run {
            app: app.clone(),
            aside,
            setup,
            name: None,
            cost_base: None,
            forked: None,
            cancel: Arc::default(),
            retry: None,
        }
    }

    #[tokio::test]
    async fn an_answer_to_a_wiped_chat_is_told_to_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = App::for_test(store);
        let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
        let (user, done) = (Role::User, NodeStatus::Done);
        let head = (app.store)
            .insert_node(p, None, user, done, NodeContent::default())
            .unwrap()
            .id;
        let aside = app.store.insert_aside(p, Some(head), None, "why?").unwrap();
        let mut run = run_of(&app, aside);
        app.store.soft_delete_node(head).unwrap();
        let mut events = app.events.subscribe();
        let say = |run: &mut Run, text: &str| {
            BtwSink {
                app: &app,
                aside: &mut run.aside,
                forked: None,
            }
            .on_text(text.into());
        };
        say(&mut run, "the ");
        let (_, told) = events.try_recv().unwrap();
        assert!(matches!(&told.event, Event::AsideDelta { text, .. } if text == "the "));
        assert!(app.store.erase_chat(head).unwrap().is_some());
        say(&mut run, "answer");
        assert!(events.try_recv().is_err());
        let read = || app.store.get_aside(run.aside.id).unwrap().unwrap();
        assert_eq!((&*read().question, &*read().content.text), ("", ""));
        run.aside.content.text = "the answer".into();
        run.aside.content.cost_usd = Some(0.5);
        run.finish(EndReason::CliError, Some("could not say the answer".into()));
        let (_, told) = events.try_recv().unwrap();
        let Event::AsideUpdated { aside } = &told.event else {
            panic!("{told:?}")
        };
        assert_eq!((&*aside.question, &*aside.content.text), ("", ""));
        assert_eq!(
            (aside.status, &aside.content.error),
            (NodeStatus::Error, &None)
        );
        assert_eq!(aside.content.cost_usd, Some(0.5));
        let gone = run.aside.id;
        app.store.purge_deleted(i64::MAX).unwrap();
        let next = app.store.insert_aside(p, None, None, "and now?").unwrap();
        assert_ne!(next.id, gone, "a purged id is not given again");
        let next_id = next.id;
        let mut next = run_of(&app, next);
        say(&mut next, "this");
        next.finish(EndReason::Completed, None);
        say(&mut run, "the answer");
        run.finish(EndReason::Completed, None);
        let kept = app.store.get_aside(next_id).unwrap().unwrap();
        assert_eq!((&*kept.question, &*kept.content.text), ("and now?", "this"));
    }

    fn figure_in(app: &App, project: ProjectId, chat: Option<NodeId>) -> ViewId {
        let item = r#"{"kind": "figure", "title": "f", "text": "a"}"#;
        let item = serde_json::from_str(item).unwrap();
        let open = clerse_protocol::ViewState::Open;
        let card = app.store.insert_view(project, chat, None, open, item);
        card.unwrap().id
    }

    fn asked_about(app: &App, project: ProjectId, chat: Option<NodeId>, card: ViewId) -> Aside {
        let told = of_the_figure(app, project, card).unwrap();
        let about = Some((card, &told[..]));
        let aside = (app.store).insert_aside_as(
            None,
            project,
            chat,
            None,
            NewAside {
                question: "why?",
                figure: about,
                ..Default::default()
            },
        );
        let aside = aside.unwrap();
        assert_eq!(aside.content.attachments.len(), 2);
        aside
    }

    fn end(app: &App, run: &mut Run) -> [Aside; 2] {
        let mut events = app.events.subscribe();
        run.finish(EndReason::Completed, None);
        let (_, told) = events.try_recv().unwrap();
        let Event::AsideUpdated { aside } = &told.event else {
            panic!("{told:?}")
        };
        let kept = app.store.get_aside(run.aside.id).unwrap().unwrap();
        [aside.clone(), kept]
    }

    #[tokio::test]
    async fn the_end_of_a_side_question_names_no_figure_that_was_purged_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = App::for_test(store);
        let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
        let card = figure_in(&app, p, None);
        for purged in [false, true] {
            let asked = asked_about(&app, p, None, card);
            let mut run = run_of(&app, asked.clone());
            if purged {
                app.store.soft_delete_view(card).unwrap();
                app.store.purge_deleted(i64::MAX).unwrap();
            }
            let told = match purged {
                true => vec![],
                false => asked.content.attachments,
            };
            for aside in end(&app, &mut run) {
                assert_eq!(aside.view_id, (!purged).then_some(card));
                assert_eq!(aside.content.attachments, told);
            }
        }
    }

    #[tokio::test]
    async fn a_side_question_that_runs_while_its_figures_chat_is_erased_brings_no_figure_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = App::for_test(store);
        let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
        let chat = || {
            let (user, done) = (Role::User, NodeStatus::Done);
            let head = app
                .store
                .insert_node(p, None, user, done, Default::default());
            head.unwrap().id
        };
        let (a, b) = (chat(), chat());
        let card = figure_in(&app, p, Some(a));
        let mut run = run_of(&app, asked_about(&app, p, Some(b), card));
        app.store.soft_delete_node(a).unwrap();
        assert!(app.store.erase_chat(a).unwrap().is_some());
        let mut sink = BtwSink {
            app: &app,
            aside: &mut run.aside,
            forked: None,
        };
        sink.on_text("because".into());
        sink.on_block_end();
        let running = app.store.get_aside(run.aside.id).unwrap().unwrap();
        for aside in [running].into_iter().chain(end(&app, &mut run)) {
            assert_eq!(aside.content.attachments, []);
            assert_eq!(
                (&*aside.question, &*aside.content.text),
                ("why?", "because")
            );
        }
    }

    #[tokio::test]
    async fn the_end_of_a_side_question_asks_for_the_disk() {
        for end in [EndReason::Completed, EndReason::Cancelled] {
            let dir = tempfile::tempdir().unwrap();
            let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
            let app = App::for_test(store);
            let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
            let aside = app.store.insert_aside(p, None, None, "why?").unwrap();
            let mut run = run_of(&app, aside);
            let asked = || stop_pending(app.store.to_disk());
            assert!(!asked());
            run.finish(end, None);
            assert!(asked(), "{end:?}");
        }
    }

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

    const GONE: &str = r#"echo '{"type":"result","is_error":true,"result":"No conversation found with session ID: Quittenbaum","session_id":"s"}'"#;

    const FAILED: &str =
        r#"echo '{"type":"result","is_error":true,"result":"Quittenbaum","session_id":"s"}'"#;

    fn about_failures() -> Vec<String> {
        let mut said = crate::log::take_said();
        assert!(!said.concat().contains("Quittenbaum"), "{said:?}");
        said.retain(|line| line.contains("failed"));
        said
    }

    fn run_with(dir: &std::path::Path, cli: &str, retries: bool) -> Run {
        use std::os::unix::fs::PermissionsExt;
        let file = dir.join("btw.db");
        let app = App::for_test(crate::data::store::Store::open(&file).unwrap());
        let p = app.store.add_project("/tmp/btw", "demo").unwrap().id;
        let (user, done) = (Role::User, NodeStatus::Done);
        let head = (app.store)
            .insert_node(p, None, user, done, NodeContent::default())
            .unwrap()
            .id;
        let aside = app.store.insert_aside(p, Some(head), None, "why?").unwrap();
        let mut run = run_of(&app, aside);
        let bin = dir.join("claude.sh");
        std::fs::write(&bin, format!("#!/bin/sh\nread -r prompt\n{cli}\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        run.setup.cli.bin = bin;
        run.setup.folders = Folders::unread(dir);
        run.setup.own_settings = false;
        if retries {
            let db = rusqlite::Connection::open(&file).unwrap();
            let broken = "UPDATE nodes SET content_json = '1' WHERE id = ?1";
            db.execute(broken, [head]).unwrap();
            run.retry = Some(Retry::History {
                last: head,
                root: dir.into(),
                account: FIRST_ACCOUNT,
                prompt: PromptText::own("again"),
            });
        }
        run
    }

    async fn is_logged_as_failed(cli: &str, retries: bool, why: &str) {
        let dir = tempfile::tempdir().unwrap();
        let run = run_with(dir.path(), cli, retries);
        let (app, id) = (run.app.clone(), run.aside.id);
        crate::log::take_said();
        run.run(Origin::New, PromptText::own("why?")).await;
        let kept = app.store.get_aside(id).unwrap().unwrap();
        assert_eq!(kept.content.end, Some(EndReason::CliError));
        let line = format!("clerse-daemon: aside {id} failed: {why}");
        assert_eq!(about_failures(), [line]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_side_question_that_timed_out_says_so_in_the_log() {
        is_logged_as_failed("exec sleep 600", false, "CliError: timed out").await;
    }

    #[tokio::test]
    async fn a_side_question_whose_session_is_gone_says_so_in_the_log() {
        is_logged_as_failed(GONE, false, "CliError: its session is gone").await;
    }

    #[tokio::test]
    async fn a_side_question_whose_chat_is_unreadable_too_says_so_in_the_log() {
        let why = "CliError: its session is gone, and the chat could not be read";
        is_logged_as_failed(GONE, true, why).await;
    }

    #[tokio::test]
    async fn a_side_question_that_its_cli_ends_as_failed_is_logged_without_its_words() {
        is_logged_as_failed(FAILED, false, "CliError").await;
    }

    #[tokio::test]
    async fn a_description_that_failed_is_logged_as_a_description() {
        for (cli, why) in [
            (FAILED, "CliError"),
            (GONE, "CliError: its session is gone"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let run = run_with(dir.path(), cli, false);
            crate::log::take_said();
            let text = PromptText::own("what is it?");
            let out = run_one_shot(&run.app, &run.setup, Origin::New, text, None, None).await;
            assert_eq!(out.content.end, Some(EndReason::CliError));
            let line = format!("clerse-daemon: a description failed: {why}");
            assert_eq!(about_failures(), [line]);
        }
    }

    #[tokio::test]
    async fn a_stopped_side_question_is_not_logged_as_failed() {
        let dir = tempfile::tempdir().unwrap();
        let run = run_with(dir.path(), "exec sleep 600", false);
        let (app, id) = (run.app.clone(), run.aside.id);
        run.cancel.notify_one();
        crate::log::take_said();
        run.run(Origin::New, PromptText::own("why?")).await;
        let kept = app.store.get_aside(id).unwrap().unwrap();
        assert_eq!(kept.content.end, Some(EndReason::Cancelled));
        assert_eq!(about_failures(), [""; 0]);
    }

    #[tokio::test]
    async fn the_time_of_a_side_question_holds_while_it_waits_for_an_agent() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = App::for_test(store);
        let (bin, said) = (dir.path().join("claude.sh"), dir.path().join("said"));
        let script = format!(
            r#"#!/bin/sh
read -r prompt
echo '{{"type":"system","subtype":"init","session_id":"s","model":"m"}}'
echo '{{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"t","is_backgrounded":true,"task_type":"local_agent"}}'
echo '{{"type":"assistant","parent_tool_use_id":null,"message":{{"content":[{{"type":"text","text":"Later."}}]}}}}'
echo '{{"type":"result","is_error":false,"result":"Later.","session_id":"s","total_cost_usd":0.5}}'
touch '{}'
read -r more
"#,
            said.display()
        );
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let setup = Setup {
            cli: accounts::Cli {
                account: 1,
                driver: Driver::Claude,
                bin,
                config_dir: None,
            },
            folders: Folders::unread(dir.path()),
            model: None,
            effort: None,
            purpose: Purpose::Aside,
            chat_key: String::new(),
            agent_tools: None,
            figures: false,
            own_settings: false,
        };
        let attempt = Attempt {
            app: &app,
            setup: &setup,
            origin: Origin::New,
            name: None,
            text: PromptText::own("why?"),
            cost_base: Some(0.0),
            cancel: None,
            can_retry: false,
        };
        let mut sink = OneShotSink::default();
        let time_passes = async {
            while !said.exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
            tokio::time::pause();
            tokio::time::advance(TIMEOUT).await;
            tokio::time::resume();
        };
        let (outcome, ()) = tokio::join!(attempt.run(&mut sink), time_passes);
        let AttemptOutcome::Done(data) = outcome else {
            panic!("it had a session")
        };
        let why = data.error.unwrap();
        assert!(why.starts_with("timed out while an agent"), "{why}");
        assert_eq!((&data.text[..], data.cost_usd), ("Later.", Some(0.5)));
    }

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

    fn blank_project(app: &App) -> ProjectId {
        let folder = "/tmp/btw";
        let project = app.store.add_project(folder, "demo").unwrap().id;
        let home = (app.store).update_project(project, None, None, None, Some(folder));
        home.unwrap().unwrap().0.id
    }

    #[tokio::test]
    async fn a_question_that_cannot_be_linked_to_its_branch_is_not_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("btw.db");
        let app = App::for_test(crate::data::store::Store::open(&path).unwrap());
        let p = blank_project(&app);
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

    #[tokio::test]
    async fn a_branch_takes_bypass_only_if_it_was_picked_for_the_cli_that_answered() {
        use clerse_protocol::PermissionMode::{Auto, Bypass};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = App::for_test(store);
        let codex = accounts::add(&app, Driver::Codex, "Codex".into(), None, None);
        let codex = codex.unwrap().id;
        for status in [NodeStatus::Done, NodeStatus::Error] {
            for (picked, kept) in [(codex, Auto), (FIRST_ACCOUNT, Bypass)] {
                let p = blank_project(&app);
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
                let a = (app.store).insert_aside_as(
                    account,
                    p,
                    Some(runs),
                    Some(under.id),
                    NewAside {
                        question: "why?",
                        ..Default::default()
                    },
                );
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

    #[tokio::test]
    async fn a_side_question_cannot_enter_an_erased_chat() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("btw.db")).unwrap();
        let app = Arc::new(App {
            claude_bin: dir.path().join("no-cli"),
            data_dir: dir.path().to_owned(),
            ..App::idle_for_test(store)
        });
        let p = blank_project(&app);
        let (user, done) = (Role::User, NodeStatus::Done);
        let chat = (app.store)
            .insert_node(p, None, user, done, NodeContent::default())
            .unwrap()
            .id;
        let asks = |app: Arc<App>| move || ask(&app, chat, "why?".into(), None, None);
        let is_held = || app.clear_changes.try_lock().is_err();
        let no_other_question = app.asides.lock().unwrap();
        let asked = tokio::task::spawn_blocking(asks(app.clone()));
        let until = std::time::Instant::now() + crate::STOP_WAIT;
        while !is_held() && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        let was_held = is_held();
        drop(no_other_question);
        asked.await.unwrap().unwrap();
        assert!(
            was_held,
            "a wipe could come between the look and the question"
        );

        let quiet = crate::features::wipe::quiet(app.clone(), chat).await;
        crate::features::wipe::wipe_now(&app, chat, true, quiet.unwrap()).unwrap();
        let no = tokio::task::spawn_blocking(asks(app.clone()))
            .await
            .unwrap();
        assert_eq!(no.unwrap_err().code, ErrorCode::NotFound);
    }
}
