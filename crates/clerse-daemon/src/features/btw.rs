//! Side questions ("btw", ADR 0007): a second, short-lived `claude -p` that forks the chat's last
//! finished session, is never given an approval (tools the CLI runs without asking still run, ADR 0007), and whose question and answer live in the
//! `asides` table, not in the DAG. It never takes a turn slot (`App::claim_turn`), so it runs while a turn runs.

use crate::App;
use crate::control::permissions;
use crate::data::store::now_ms;
use crate::drivers::claude::{
    AbortOnDrop, CliEvent, KillGroup, STDERR_TAIL_BYTES, TASK_LIST_ENV, aside_command, bad_request,
    check_model, check_prompt, classify, internal, not_found, parse_line, per_turn_cost,
    replay_text, setting_str, task_list_id,
};
use clerse_protocol::{
    Aside, AsideId, EndReason, ErrorCode, Event, Node, NodeContent, NodeId, NodeStatus, Role,
    RpcError, ToolCall, TurnOptions,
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
    let mut plan = plan_for(&chain, &prompt);
    if crate::features::plan::has_plan(app, node_id) {
        plan.text.push_str(crate::features::plan::BTW_HINT);
        plan.fallback.push_str(crate::features::plan::BTW_HINT);
    }
    // The model and effort of the turn whose session is forked (the user node above that reply),
    // then the setting: another model than the session's would miss its prompt cache. With
    // nothing to fork, the newest user node that named one.
    let forked_user = plan
        .resume_node
        .and_then(|n| chain.iter().position(|c| c.id == n))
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
    let effort = asked.iter().find_map(|n| n.content.effort);
    // A session a live process kept appending to holds later turns too: cut the fork at the node
    // it resumes (ADR 0009), and subtract the whole session's total (the fork inherits it).
    let resume_at = match plan.resume_node {
        Some(n) => app.store.resume_point(n).map_err(internal)?,
        None => None,
    };
    if let Some(sid) = &plan.resume {
        plan.cost_base = plan
            .cost_base
            .max(app.store.session_cost_base(sid).unwrap_or(0.0));
    }

    // The parent chat's task list: a btw's TaskUpdate changes the real plan (ADR 0010). Before
    // the row and the slot: an error here must not leave a `streaming` btw holding a slot.
    let task_list = task_list_id(app, node_id)?;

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
            plan.resume_node,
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

    let bin = setting_str(app, "claude_bin")
        .map(PathBuf::from)
        .unwrap_or_else(|| app.claude_bin.clone());
    let cmd_for = |resume: Option<&str>, at: Option<&str>| {
        let mut cmd = aside_command(
            &bin,
            Path::new(&project.path),
            model.as_deref(),
            effort,
            resume,
            at,
        );
        cmd.env(TASK_LIST_ENV, &task_list);
        cmd
    };
    let cmd = cmd_for(plan.resume.as_deref(), resume_at.as_deref());
    // A forked session the CLI no longer has: run once more without it, history as text.
    let retry = plan
        .resume
        .is_some()
        .then(|| (cmd_for(None, None), plan.fallback.clone()));
    let run = Run {
        app: app.clone(),
        aside: aside.clone(),
        cost_base: plan.cost_base,
        cancel,
        retry,
    };
    app.spawn(run.run(cmd, bin, plan.text));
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

/// `aside.branch` (V010-SPEC 5, ADR 0007 amendment). The branch's first turn is the btw's question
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
    let fork = fork_point(&chain).ok_or_else(|| {
        bad_request("the btw was asked before the chat's first reply: nothing to branch from")
    })?;
    crate::drivers::claude::not_hidden(app, chain[fork].id)?; // nodes under a deleted branch stay hidden
    let options = fork
        .checked_sub(1)
        .map(|i| &chain[i].content)
        .map(|u| TurnOptions {
            model: u.model.clone(),
            effort: u.effort,
            permission_mode: u.permission_mode,
        })
        .unwrap_or_default();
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
                        permission_mode: options.permission_mode,
                        ..Default::default()
                    },
                )
                .map_err(internal)?;
            app.emit(a.project_id, Event::NodeCreated { node: user.clone() });
            // The btw's answer, tools and session. Its cost was the btw's: not counted twice.
            // No `session_cost_usd` either: the btw's process is killed right after its result,
            // so a resume of its transcript starts from its own total, not the btw's (P2 real
            // smoke: next turn's total 0.00085 < the btw's 0.00716). As a base it would hide
            // the branch's first turn cost (`session_cost_base`, `per_turn_cost` clamps at 0).
            let content = NodeContent {
                cost_usd: None,
                session_cost_usd: None,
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
            app.emit(a.project_id, Event::NodeCreated { node: reply });
            user
        }
        None => {
            crate::drivers::claude::start_turn(
                app,
                chain[fork].id,
                a.question.clone(),
                options,
                vec![],
            )?
            .user_node
        }
    };
    app.store.set_aside_branch(id, user.id).map_err(internal)?;
    let a = Aside {
        branch_node_id: Some(user.id),
        ..a
    };
    app.emit(a.project_id, Event::AsideUpdated { aside: a.clone() });
    Ok(a)
}

/// The last finished assistant turn with a session in `chain`: what a btw forks.
fn fork_point(chain: &[Node]) -> Option<usize> {
    chain.iter().rposition(|n| {
        n.role == Role::Assistant && n.status == NodeStatus::Done && n.claude_session_id.is_some()
    })
}

struct Plan {
    /// Session to fork, when the chain has a finished assistant turn.
    resume: Option<String>,
    /// The node whose turn `resume` is (its resume point is looked up in the store).
    resume_node: Option<NodeId>,
    /// The one stdin line's text.
    text: String,
    /// The forked session's cumulative cost, to subtract (see `per_turn_cost`).
    cost_base: f64,
    /// The whole chain as text, for the rerun when `resume` is gone.
    fallback: String,
}

/// What the btw process is told. Resume the last finished assistant turn and add what came after
/// it (the running turn's prompt and its text so far) as text; with nothing to resume, replay the
/// chain as text. Never changes what main turns send.
fn plan_for(chain: &[Node], question: &str) -> Plan {
    let last_done = fork_point(chain);
    let ask = format!("{FRAMING}\n\n{question}");
    match last_done {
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
            let fallback = replay_text(chain, &ask);
            let text = if tail.is_empty() {
                ask
            } else {
                format!("[The main chat has continued since your last reply]\n\n{tail}{ask}")
            };
            let base = &chain[i].content;
            Plan {
                resume: chain[i].claude_session_id.clone(),
                resume_node: Some(chain[i].id),
                fallback,
                text,
                cost_base: base.session_cost_usd.or(base.cost_usd).unwrap_or(0.0),
            }
        }
        None => Plan {
            resume: None,
            resume_node: None,
            fallback: String::new(),
            text: if chain.iter().any(|n| !n.content.text.trim().is_empty()) {
                replay_text(chain, &ask)
            } else {
                ask
            },
            cost_base: 0.0,
        },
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
    cost_base: f64,
    cancel: Arc<Notify>,
    /// The command and text for one rerun without `--resume`; taken when the session is gone.
    retry: Option<(tokio::process::Command, String)>,
}

impl Run {
    async fn run(mut self, cmd: tokio::process::Command, bin: PathBuf, text: String) {
        let _slot = Slot(self.app.clone(), self.aside.id);
        if self.attempt(cmd, &bin, text).await
            && let Some((cmd, text)) = self.retry.take()
        {
            self.aside.content = Default::default();
            self.cost_base = 0.0;
            self.attempt(cmd, &bin, text).await;
        }
    }

    /// One process. Returns true when `--resume` found no session and nothing was shown or saved:
    /// the caller reruns; nothing was finished.
    async fn attempt(
        &mut self,
        mut cmd: tokio::process::Command,
        bin: &Path,
        text: String,
    ) -> bool {
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.finish(
                    EndReason::SpawnFailed,
                    Some(format!("failed to start {}: {e}", bin.display())),
                );
                return false;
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
        // Why the loop ended: None = the process ended without a `result`.
        let mut outcome: Option<(EndReason, Option<String>)> = None;
        let mut resume_miss = false;
        loop {
            tokio::select! {
                biased;
                _ = self.cancel.notified() => {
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
                            } => {
                                crate::drivers::claude::warn_unlisted(&tools, &format!("aside {}", self.aside.id));
                                if let Err(e) = self.app.store.set_aside_session(self.aside.id, &session_id) {
                                    eprintln!("clerse-daemon: could not save aside {} session: {e}", self.aside.id);
                                }
                                self.aside.content.model = model;
                            }
                            CliEvent::TextStart => {
                                if !streamed.is_empty() {
                                    self.delta("\n\n".into(), &mut streamed);
                                }
                            }
                            CliEvent::TextDelta(t) => self.delta(t, &mut streamed),
                            CliEvent::ToolUse { id, name, input } => {
                                self.aside.content.tools.push(ToolCall {
                                    id,
                                    name,
                                    input,
                                    started_at: Some(now_ms()),
                                    ..Default::default()
                                });
                            }
                            CliEvent::ToolResult { tool_use_id, content, is_error } => {
                                if let Some(t) = self.aside.content.tools.iter_mut().find(|t| t.id == tool_use_id) {
                                    t.result = Some(content);
                                    t.is_error = is_error;
                                    t.finished_at = Some(now_ms());
                                    if let Some(node) = self.aside.node_id {
                                        crate::features::plan::on_btw_result(&self.app, self.aside.project_id, node, t);
                                    }
                                }
                            }
                            // No approval is ever given to a btw: nothing reaches the bridge.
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
                                crate::features::usage::record(&self.app, windows);
                            }
                            CliEvent::AssistantText(_)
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
                                usage,
                                api_status,
                                ..
                            } => {
                                // `--resume` of a session the CLI no longer has fails before any
                                // output (review-5 #5): not the aside's end; the caller reruns.
                                if is_error
                                    && self.retry.is_some()
                                    && streamed.is_empty()
                                    && self.aside.content.tools.is_empty()
                                    && crate::drivers::claude::is_resume_miss(&text)
                                {
                                    resume_miss = true;
                                    outcome = Some((EndReason::CliError, None));
                                    break;
                                }
                                let c = &mut self.aside.content;
                                // The result's text is authoritative; the deltas were only for display.
                                c.text = if text.is_empty() { streamed.clone() } else { text.clone() };
                                c.session_cost_usd = cost_usd;
                                c.cost_usd = per_turn_cost(cost_usd, self.cost_base);
                                c.usage = clerse_protocol::TurnUsage::from_cli_usage(&usage);
                                c.api_status = api_status.filter(|_| is_error);
                                outcome = Some((
                                    classify(is_error, api_status),
                                    is_error.then(|| if text.is_empty() { "claude reported an error".into() } else { text }),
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
            return true;
        }
        if self.aside.content.text.is_empty() {
            self.aside.content.text = streamed;
        }
        self.finish(end, error);
        false
    }

    fn delta(&self, t: String, streamed: &mut String) {
        streamed.push_str(&t);
        self.app.emit(
            self.aside.project_id,
            Event::AsideDelta {
                aside_id: self.aside.id,
                text: t,
            },
        );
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
        }
        self.app
            .emit(a.project_id, Event::AsideUpdated { aside: a.clone() });
    }
}
