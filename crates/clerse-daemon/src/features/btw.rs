//! Side questions ("btw", ADR 0007): a second, short-lived `claude -p` that forks the chat's last
//! finished session, is never given an approval (tools the CLI runs without asking still run, ADR 0007), and whose question and answer live in the
//! `asides` table, not in the DAG. It never takes a turn slot (`App::claim_turn`), so it runs while a turn runs.

use crate::App;
use crate::control::permissions;
use crate::data::store::now_ms;
use crate::drivers::claude::{
    AbortOnDrop, CliEvent, KillGroup, STDERR_TAIL_BYTES, TASK_LIST_ENV, aside_command, bad_request,
    check_model, check_prompt, classify, internal, not_found, parse_line, per_turn_cost,
    replay_text, setting_str, spawn_error, task_list_id,
};
use crate::features::accounts::{self, Cli};
use crate::features::mode;
use clerse_protocol::{
    AccountId, Aside, AsideId, EndReason, ErrorCode, Event, FIRST_ACCOUNT, Node, NodeContent,
    NodeId, NodeStatus, Role, RpcError, ToolCall, ToolKind, TurnOptions,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Notify;

/// At most this many side questions run at once.
const MAX_RUNNING: usize = 2;
/// A btw that has not answered by then is killed and ends `error`.
const TIMEOUT: Duration = Duration::from_secs(120);

const FRAMING: &str = "[Side question from the user while the main chat continues. \
Answer briefly. Do not continue or change the main task.]";

/// `aside.ask`: validate, record the aside, start the process in the background.
pub fn ask(app: &Arc<App>, node_id: NodeId, prompt: String) -> Result<Aside, RpcError> {
    check_prompt(&prompt)?;
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    crate::drivers::claude::not_hidden(app, node_id)?;
    let project = app
        .store
        .get_project(node.project_id)
        .map_err(internal)?
        .ok_or_else(|| internal("node's project is missing"))?;
    let mut chain = app.store.ancestors(node.id).map_err(internal)?;
    chain.push(node);
    // Restrict btw context to the node's own `/clear` epoch (ADR 0015): a btw from a post-clear
    // node resumes the new session and never sees pre-clear history; one from a pre-clear node
    // resumes the old session as before.
    let epoch = chain.last().expect("pushed").content.session_epoch;
    let epoch_chain = crate::features::clear::epoch_suffix(&chain, epoch);
    let fork = resolve_fork(app, &epoch_chain)?;
    let mut ask_prompt = format!("{FRAMING}\n\n{prompt}");
    if crate::features::plan::has_plan(app, node_id) {
        ask_prompt.push_str(crate::features::plan::BTW_HINT);
    }
    let (text, fallback) = compose_prompt(&epoch_chain, fork.fork_idx, &ask_prompt);

    let cli = accounts::cli(app, fork.account)?;
    // The parent chat's task list: a btw's TaskUpdate changes the real plan (ADR 0010). Before
    // the row and the slot: an error here must not leave a `streaming` btw holding a slot.
    let task_list = task_list_id(app, node_id, epoch)?;

    // Take a slot (a mutex, not `busy`: a btw never waits for a turn).
    let cancel = Arc::new(Notify::new());
    let mut running = app.asides.lock().unwrap_or_else(|e| e.into_inner());
    if running.len() >= MAX_RUNNING {
        return Err(RpcError::new(
            ErrorCode::Busy,
            format!("{MAX_RUNNING} side questions are already running"),
        ));
    }
    let aside = app
        .store
        .insert_aside(
            project.id,
            Some(chain.last().expect("pushed").id),
            fork.resume_node,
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

    let cmd_for = |resume: Option<&str>, at: Option<&str>| {
        let mut cmd = aside_command(
            &cli,
            Path::new(&project.path),
            fork.model.as_deref(),
            fork.effort.as_deref(),
            resume,
            at,
        );
        cmd.env(TASK_LIST_ENV, &task_list);
        cmd
    };
    let cmd = cmd_for(fork.resume.as_deref(), fork.resume_at.as_deref());
    // A forked session the CLI no longer has: run once more without it, history as text.
    let retry = fork
        .resume
        .is_some()
        .then(|| (cmd_for(None, None), fallback));
    let run = Run {
        app: app.clone(),
        aside: aside.clone(),
        cost_base: fork.cost_base,
        cancel,
        retry,
    };
    app.spawn(run.run(cmd, cli.bin, text));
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
    let mut chain = app.store.ancestors(node.id).map_err(internal)?;
    chain.push(node);
    let epoch = chain.last().expect("pushed").content.session_epoch;
    let chain = crate::features::clear::epoch_suffix(&chain, epoch);
    let fork = fork_point(&chain).ok_or_else(|| {
        bad_request("the btw was asked before the chat's first reply: nothing to branch from")
    })?;
    crate::drivers::claude::not_hidden(app, chain[fork].id)?; // nodes under a deleted branch stay hidden
    let fork_epoch = chain[fork].content.session_epoch;
    let options = fork
        .checked_sub(1)
        .map(|i| &chain[i].content)
        .map(|u| TurnOptions {
            account_id: None, // the reply's
            model: u.model.clone(),
            effort: u.effort.clone(),
        })
        .unwrap_or_default();
    // The mode of the window it was asked in: a branch without a reply of its own yet forks one of
    // the chat it left. That window is gone for good: the default.
    let asked_in = (a.node_id.map(|n| app.store.get_node(n)).transpose())
        .map_err(internal)?
        .flatten();
    let kept = match asked_in {
        Some(n) => mode::of_window(&app.store, n.id)?,
        None => Default::default(),
    };
    let session = match a.status {
        NodeStatus::Done => app.store.aside_session(id).map_err(internal)?,
        _ => None,
    };
    let user = match session {
        Some(sid) => {
            let user = app
                .store
                .insert_node(
                    a.project_id,
                    Some(chain[fork].id),
                    Role::User,
                    NodeStatus::Done,
                    NodeContent {
                        text: a.question.clone(),
                        model: options.model,
                        effort: options.effort,
                        session_epoch: fork_epoch,
                        branch_head: true,
                        branch_of: crate::features::chat::next_message(app, chain[fork].id)?,
                        title: crate::features::chat::auto_branch_title(&a.question),
                        title_by: crate::features::chat::auto_branch_title(&a.question)
                            .map(|_| clerse_protocol::Author::Agent),
                        description: crate::features::chat::auto_branch_description(&a.question),
                        described_by: crate::features::chat::auto_branch_description(&a.question)
                            .map(|_| clerse_protocol::Author::Agent),
                        ..Default::default()
                    },
                )
                .map_err(internal)?;
            mode::mark_window_head(&app.store, user.id, kept)?;
            app.emit(a.project_id, Event::NodeCreated { node: user.clone() });
            mode::announce(app, &user, kept);
            // The btw's answer, tools and session. Its cost was the btw's: this copy cost nothing.
            // Its session starts its total again: the btw's process is killed right after its
            // result, so a resume of its transcript counts from 0 (P2 real smoke: next turn's
            // total 0.00085 < the btw's 0.00716).
            let content = NodeContent {
                cost_usd: Some(0.0),
                session_cost_usd: Some(0.0),
                session_epoch: fork_epoch,
                ..a.content.clone()
            };
            let mut reply = app
                .store
                .insert_node(
                    a.project_id,
                    Some(user.id),
                    Role::Assistant,
                    NodeStatus::Done,
                    content,
                )
                .map_err(internal)?;
            reply.claude_session_id = Some(sid);
            app.store.save_node(&reply).map_err(internal)?;
            app.store.rearm_deny_note(id).map_err(internal)?;
            // Linked before any client hears of the reply: a `turn.send` on it as soon as it
            // appears must find its btw (`take_deny_note` looks the branch up).
            app.store.set_aside_branch(id, user.id).map_err(internal)?;
            app.emit(a.project_id, Event::NodeCreated { node: reply });
            user
        }
        None => {
            // A plain turn under normal approval: the btw's denials are not in its context.
            app.store.set_aside_deny_note(id, false).map_err(internal)?;
            let user = crate::drivers::claude::start_branch_turn(
                app,
                chain[fork].id,
                a.question.clone(),
                options,
                kept,
            )?
            .user_node;
            app.store.set_aside_branch(id, user.id).map_err(internal)?;
            user
        }
    };
    let a = Aside {
        branch_node_id: Some(user.id),
        ..a
    };
    app.emit(a.project_id, Event::AsideUpdated { aside: a.clone() });
    Ok(a)
}

/// The last finished assistant turn with a session in `chain`: what an aside forks.
pub(crate) fn fork_point(chain: &[Node]) -> Option<usize> {
    chain.iter().rposition(|n| {
        n.role == Role::Assistant && n.status == NodeStatus::Done && n.claude_session_id.is_some()
    })
}

/// Session, model, effort and cost base resolved from a chat chain for a forked aside process
/// (shared by `aside.ask` and `chat.describe`).
pub(crate) struct ForkContext {
    pub fork_idx: Option<usize>,
    /// The account of the forked session, else of the newest message.
    pub account: AccountId,
    pub resume: Option<String>,
    pub resume_node: Option<NodeId>,
    pub resume_at: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub cost_base: Option<f64>,
}

pub(crate) fn resolve_fork(app: &Arc<App>, chain: &[Node]) -> Result<ForkContext, RpcError> {
    let fork_idx = fork_point(chain);
    let (resume, resume_node) = match fork_idx {
        Some(i) => (chain[i].claude_session_id.clone(), Some(chain[i].id)),
        None => (None, None),
    };
    // The model and effort of the turn whose session is forked (the user node above that reply),
    // then the setting: another model than the session's would miss its prompt cache. With
    // nothing to fork, the newest user node that named one.
    let forked_user = fork_idx
        .and_then(|i| i.checked_sub(1))
        .map(|i| &chain[i])
        .filter(|u| u.role == Role::User);
    let asked: Vec<&Node> = match forked_user {
        Some(u) => vec![u],
        None => chain
            .iter()
            .rev()
            .filter(|n| n.role == Role::User)
            .collect(),
    };
    let model = asked
        .iter()
        .find_map(|n| n.content.model.clone())
        .or_else(|| setting_str(app, "model"));
    if let Some(m) = &model {
        check_model(m)?;
    }
    let effort = asked.iter().find_map(|n| n.content.effort.clone());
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
    let account = (fork_idx.map(|i| &chain[i]))
        .or(chain.last())
        .map_or(FIRST_ACCOUNT, |n| n.account_id);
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

/// Build `(stdin_text, fallback_replay_text)` for an aside process over `chain`: resumes at
/// `fork_idx` with any later nodes appended as plain text, or replays the chain as text when
/// there is nothing to resume (or when `--resume` misses). Never changes what main turns send.
pub(crate) fn compose_prompt(
    chain: &[Node],
    fork_idx: Option<usize>,
    prompt: &str,
) -> (String, String) {
    match fork_idx {
        Some(i) => {
            let tail: String = chain[i + 1..]
                .iter()
                .filter(|n| !n.content.text.trim().is_empty())
                .map(|n| {
                    let who = if n.role == Role::User {
                        "User"
                    } else {
                        "Assistant"
                    };
                    format!("{who}: {}\n\n", n.content.text)
                })
                .collect();
            let fallback = replay_text(chain, prompt);
            let text = if tail.is_empty() {
                prompt.to_owned()
            } else {
                format!("[The main chat has continued since your last reply]\n\n{tail}{prompt}")
            };
            (text, fallback)
        }
        None => {
            let text = if chain.iter().any(|n| !n.content.text.trim().is_empty()) {
                replay_text(chain, prompt)
            } else {
                prompt.to_owned()
            };
            (text, String::new())
        }
    }
}

/// Output of a non-persisted one-shot aside (`chat.describe`, ADR 0014).
pub(crate) struct OneShotResult {
    pub text: String,
    pub content: NodeContent,
    pub end: EndReason,
    pub error: Option<String>,
}

/// Runs a one-shot aside process (with optional single retry without `--resume` on resume miss)
/// without writing a visible `asides` row or emitting `aside_*` events.
pub(crate) async fn run_one_shot(
    app: &Arc<App>,
    cli: &Cli,
    cmd: tokio::process::Command,
    text: String,
    mut retry: Option<(tokio::process::Command, String)>,
    mut cost_base: Option<f64>,
) -> OneShotResult {
    let mut sink = OneShotSink::default();
    let started = now_ms();
    let mut outcome = run_aside_attempt(
        AsideAttempt {
            app,
            cmd,
            account: cli.account,
            bin: &cli.bin,
            text,
            cost_base,
            cancel: None,
            can_retry: retry.is_some(),
        },
        &mut sink,
    )
    .await;
    if matches!(outcome, AttemptOutcome::ResumeMiss)
        && let Some((retry_cmd, retry_text)) = retry.take()
    {
        sink = OneShotSink::default();
        cost_base = Some(0.0);
        outcome = run_aside_attempt(
            AsideAttempt {
                app,
                cmd: retry_cmd,
                account: cli.account,
                bin: &cli.bin,
                text: retry_text,
                cost_base,
                cancel: None,
                can_retry: false,
            },
            &mut sink,
        )
        .await;
    }
    let data = match outcome {
        AttemptOutcome::Done(d) => d,
        AttemptOutcome::ResumeMiss => AttemptData {
            text: String::new(),
            cost_usd: None,
            session_cost_usd: None,
            usage: None,
            api_status: None,
            end: EndReason::CliError,
            error: Some("session not found".into()),
        },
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

trait AsideSink: Send {
    fn on_init(&mut self, session_id: &str, model: Option<String>, tools: &[String]);
    fn on_model(&mut self, model: String);
    fn on_delta(&mut self, text: String);
    /// A text block ended (the CLI's `assistant` line for it).
    fn on_block_end(&mut self);
    fn on_tool_use(&mut self, id: String, name: String, kind: ToolKind, input: serde_json::Value);
    fn on_tool_result(&mut self, tool_use_id: &str, content: String, is_error: bool);
    fn has_tools(&self) -> bool;
    /// How many tool calls the CLI denied in the finished run.
    fn on_denials(&mut self, count: usize);
}

#[derive(Default)]
struct OneShotSink {
    model: Option<String>,
}

impl AsideSink for OneShotSink {
    fn on_init(&mut self, _session_id: &str, model: Option<String>, _tools: &[String]) {
        self.model = model;
    }
    fn on_model(&mut self, model: String) {
        self.model = Some(model);
    }
    fn on_delta(&mut self, _text: String) {}
    fn on_block_end(&mut self) {}
    fn on_tool_use(&mut self, _id: String, _name: String, _: ToolKind, _input: serde_json::Value) {}
    fn on_tool_result(&mut self, _tool_use_id: &str, _content: String, _is_error: bool) {}
    fn has_tools(&self) -> bool {
        false
    }
    fn on_denials(&mut self, _count: usize) {}
}

struct AttemptData {
    text: String,
    cost_usd: Option<f64>,
    session_cost_usd: Option<f64>,
    usage: Option<clerse_protocol::TurnUsage>,
    api_status: Option<u16>,
    end: EndReason,
    error: Option<String>,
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

struct AsideAttempt<'a> {
    app: &'a Arc<App>,
    cmd: tokio::process::Command,
    account: AccountId,
    bin: &'a Path,
    text: String,
    cost_base: Option<f64>,
    cancel: Option<&'a Notify>,
    can_retry: bool,
}

/// Shared process runner for one-shot aside commands (`aside.ask` and `chat.describe`):
/// spawns the CLI in its own process group, sends one user JSON line, streams stdout until
/// `result`/timeout/cancel/EOF, denies every control request immediately, records rate limits,
/// kills the process group, and returns either `ResumeMiss` (for a single text-replay retry)
/// or the final `AttemptData`.
async fn run_aside_attempt(
    mut attempt: AsideAttempt<'_>,
    sink: &mut impl AsideSink,
) -> AttemptOutcome {
    let app = attempt.app;
    let bin = attempt.bin;
    let text = attempt.text;
    let cost_base = attempt.cost_base;
    let cancel = attempt.cancel;
    let can_retry = attempt.can_retry;
    let mut child = match attempt.cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return AttemptOutcome::Done(AttemptData {
                text: String::new(),
                cost_usd: None,
                session_cost_usd: None,
                usage: None,
                api_status: None,
                end: EndReason::SpawnFailed,
                error: Some(spawn_error(bin, &e)),
            });
        }
    };
    let group = KillGroup(child.id());
    let stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let tail = Arc::new(Mutex::new(Vec::<u8>::new()));
    let tail_w = tail.clone();
    let mut stderr_task = AbortOnDrop(tokio::spawn(async move {
        let mut buf = [0u8; 1024];
        while let Ok(n) = stderr.read(&mut buf).await {
            if n == 0 {
                break;
            }
            let mut t = tail_w.lock().unwrap_or_else(|e| e.into_inner());
            t.extend_from_slice(&buf[..n]);
            let excess = t.len().saturating_sub(STDERR_TAIL_BYTES);
            t.drain(..excess);
        }
    }));
    // Writes go through a task, so a process that does not read stdin cannot stall the loop
    // below: cancel and the 120 s limit still fire (review-5 #6).
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let _writer = AbortOnDrop(tokio::spawn(async move {
        let mut stdin = stdin;
        while let Some(line) = rx.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
    }));
    let first = json!({"type": "user", "message": {"role": "user", "content": text}});
    let _ = tx.send(format!("{first}\n"));

    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let mut lines = BufReader::new(stdout).lines();
    let mut streamed = String::new();
    let mut result_text = String::new();
    let mut result_cost_usd = None;
    let mut result_session_cost_usd = None;
    let mut result_usage = None;
    let mut result_api_status = None;
    // Why the loop ended: None = the process ended without a `result`.
    let mut outcome: Option<(EndReason, Option<String>)> = None;
    let mut resume_miss = false;
    let mut reply_model_seen = false;
    loop {
        tokio::select! {
            biased;
            _ = wait_cancel(cancel) => {
                outcome = Some((EndReason::Cancelled, Some("cancelled".into())));
                break;
            }
            _ = tokio::time::sleep_until(deadline) => {
                outcome = Some((EndReason::CliError, Some("timed out".into())));
                break;
            }
            line = lines.next_line() => {
                let Ok(Some(line)) = line else { break };
                for ev in parse_line(&line) {
                    match ev {
                        CliEvent::Init {
                            session_id,
                            model,
                            tools,
                            ..
                        } => sink.on_init(&session_id, model, &tools),
                        CliEvent::TextStart => {
                            if !streamed.is_empty() {
                                streamed.push_str("\n\n");
                                sink.on_delta("\n\n".into());
                            }
                        }
                        CliEvent::TextDelta(t) => {
                            streamed.push_str(&t);
                            sink.on_delta(t);
                        }
                        CliEvent::ToolUse { id, name, kind, input } => sink.on_tool_use(id, name, kind, input),
                        CliEvent::ToolResult {
                            tool_use_id,
                            content,
                            is_error,
                            files: _, // a btw edits nothing
                        } => sink.on_tool_result(&tool_use_id, content, is_error),
                        // No approval is ever given to an aside: nothing reaches the bridge.
                        CliEvent::CanUseTool(a) => {
                            let line = permissions::deny_line(
                                &a.request_id,
                                "side questions cannot use tools that need permission",
                            );
                            let _ = tx.send(line);
                        }
                        CliEvent::OtherControl { request_id } => {
                            let _ = tx.send(permissions::unsupported_line(&request_id));
                        }
                        CliEvent::RateLimit(windows) => {
                            crate::features::usage::record(app, attempt.account, windows);
                        }
                        CliEvent::AssistantModel(m) => {
                            reply_model_seen = true;
                            sink.on_model(m);
                        }
                        CliEvent::AssistantText(_) => sink.on_block_end(),
                        // A btw shows its answer only.
                        CliEvent::ThinkingStart
                        | CliEvent::ThinkingDelta(_)
                        | CliEvent::AssistantThinking(_)
                        | CliEvent::MessageUuid(_)
                        | CliEvent::CommandsChanged(_)
                        | CliEvent::SubagentToolUse(_)
                        | CliEvent::SubagentToolResult(_)
                        | CliEvent::TaskStarted(_)
                        | CliEvent::TaskProgress(_)
                        | CliEvent::TaskUpdated { .. }
                        | CliEvent::TaskNotification(_)
                        | CliEvent::SubagentResult(_)
                        | CliEvent::ControlResponse { .. } => {}
                        CliEvent::Result {
                            text,
                            is_error,
                            cost_usd,
                            turn_cost_usd,
                            usage,
                            api_status,
                            model,
                            denials,
                            ..
                        } => {
                            if !reply_model_seen
                                && let Some(m) = model
                            {
                                sink.on_model(m);
                            }
                            // `--resume` of a session the CLI no longer has fails before any
                            // output (review-5 #5): not the aside's end; the caller reruns.
                            if is_error
                                && can_retry
                                && streamed.is_empty()
                                && !sink.has_tools()
                                && crate::drivers::claude::is_resume_miss(&text)
                            {
                                resume_miss = true;
                                outcome = Some((EndReason::CliError, None));
                                break;
                            }
                            // The result's text is authoritative; the deltas were only for display.
                            result_text = if text.is_empty() {
                                streamed.clone()
                            } else {
                                text.clone()
                            };
                            sink.on_denials(denials);
                            result_session_cost_usd = cost_usd;
                            result_cost_usd = per_turn_cost(turn_cost_usd, cost_usd, cost_base);
                            result_usage = clerse_protocol::TurnUsage::from_cli_usage(&usage);
                            result_api_status = api_status.filter(|_| is_error);
                            outcome = Some((
                                classify(is_error, api_status),
                                is_error.then(|| {
                                    if text.is_empty() {
                                        "claude reported an error".into()
                                    } else {
                                        text
                                    }
                                }),
                            ));
                        }
                    }
                }
                if outcome.is_some() {
                    break;
                }
            }
        }
    }
    drop(tx);
    group.kill(); // the answer is in (or we gave up): nothing more is needed from the process
    let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
    let (end, error) = match outcome {
        Some(o) => o,
        None => {
            let _ = tokio::time::timeout(Duration::from_secs(1), &mut stderr_task.0).await;
            let t = tail.lock().unwrap_or_else(|e| e.into_inner());
            (
                EndReason::Crashed,
                Some(format!(
                    "claude exited without a result. stderr: {}",
                    String::from_utf8_lossy(&t).trim()
                )),
            )
        }
    };
    if resume_miss {
        return AttemptOutcome::ResumeMiss;
    }
    if result_text.is_empty() {
        result_text = streamed;
    }
    AttemptOutcome::Done(AttemptData {
        text: result_text,
        cost_usd: result_cost_usd,
        session_cost_usd: result_session_cost_usd,
        usage: result_usage,
        api_status: result_api_status,
        end,
        error,
    })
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
    cost_base: Option<f64>,
    cancel: Arc<Notify>,
    /// The command and text for one rerun without `--resume`; taken when the session is gone.
    retry: Option<(tokio::process::Command, String)>,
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
    fn on_init(&mut self, session_id: &str, model: Option<String>, tools: &[String]) {
        crate::drivers::claude::warn_unlisted(tools, &format!("aside {}", self.aside.id));
        if let Err(e) = self.app.store.set_aside_session(self.aside.id, session_id) {
            eprintln!(
                "clerse-daemon: could not save aside {} session: {e}",
                self.aside.id
            );
        }
        self.aside.content.model = model;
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

    /// The text so far goes into the aside (saved at block end, on tool calls and on a clean
    /// shutdown, ADR 0021); the CLI's final answer replaces it when the run ends.
    fn on_delta(&mut self, text: String) {
        self.aside.content.text.push_str(&text);
        self.app.emit(
            self.aside.project_id,
            Event::AsideDelta {
                aside_id: self.aside.id,
                text,
            },
        );
    }

    fn on_block_end(&mut self) {
        self.save();
    }

    fn on_tool_use(&mut self, id: String, name: String, kind: ToolKind, input: serde_json::Value) {
        self.aside.content.tools.push(ToolCall {
            id,
            name,
            kind,
            input,
            started_at: Some(now_ms()),
            // The answer kept is the CLI's final one, written after every call.
            text_offset: Some(0),
            ..Default::default()
        });
        self.save();
    }

    fn on_tool_result(&mut self, tool_use_id: &str, content: String, is_error: bool) {
        if let Some(t) = self
            .aside
            .content
            .tools
            .iter_mut()
            .find(|t| t.id == tool_use_id)
        {
            t.result = Some(content);
            t.is_error = is_error;
            t.finished_at = Some(now_ms());
            if let Some(node) = self.aside.node_id {
                crate::features::plan::on_btw_result(self.app, self.aside.project_id, node, t);
            }
        }
    }

    fn has_tools(&self) -> bool {
        !self.aside.content.tools.is_empty()
    }
}

impl Run {
    async fn run(mut self, cmd: tokio::process::Command, bin: PathBuf, text: String) {
        let _slot = Slot(self.app.clone(), self.aside.id);
        if self.attempt(cmd, &bin, text).await
            && let Some((cmd, text)) = self.retry.take()
        {
            self.aside.content = Default::default();
            self.cost_base = Some(0.0);
            self.attempt(cmd, &bin, text).await;
        }
    }

    /// One process. Returns true when `--resume` found no session and nothing was shown or saved:
    /// the caller reruns; nothing was finished.
    async fn attempt(&mut self, cmd: tokio::process::Command, bin: &Path, text: String) -> bool {
        let can_retry = self.retry.is_some();
        let account = self.aside.account_id;
        let outcome = {
            let mut sink = BtwSink {
                app: &self.app,
                aside: &mut self.aside,
            };
            run_aside_attempt(
                AsideAttempt {
                    app: &self.app,
                    cmd,
                    account,
                    bin,
                    text,
                    cost_base: self.cost_base,
                    cancel: Some(&self.cancel),
                    can_retry,
                },
                &mut sink,
            )
            .await
        };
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
        save_running(&self.app, a);
        self.app
            .emit(a.project_id, Event::AsideUpdated { aside: a.clone() });
    }
}
