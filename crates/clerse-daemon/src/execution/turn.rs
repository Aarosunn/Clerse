//! One running turn: reads what the CLI says, keeps the assistant node and the clients up to date,
//! and parks or ends the process.

use crate::control::permissions::{self, Ask, PermUpdate};
use crate::data::store::{cancel_pending, end_thinking, now_ms};
use crate::drivers::claude::{
    CliEvent, classify, is_resume_miss, parse_line, spawn_error, warn_unlisted,
};
use crate::execution::pool::{self, Key, Live};
use crate::features::agents::TurnAgents;
use crate::features::context;
use crate::features::plan::PlanNote;
use crate::{App, TurnSlot};
use clerse_protocol::{
    AgentStatus, Allow, AttachmentId, Driver, EndReason, Event, Node, NodeId, NodeStatus,
    PermissionOutcome, ProjectId, RpcError, Thinking, ToolCall, ToolKind, ToolPermission,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::{Notify, mpsc};

/// What this turn cost. `reported` is the CLI's own figure for it (`turn_cost_usd`). A `result`
/// without one only has `total_cost_usd`, which is cumulative for the session: the turn then cost
/// `total - base`, `base` being the total last seen for the session we resumed (0 for a fresh
/// one). `None` = unknown, never 0: no figure at all, a session whose total we never saw, or a
/// total below its base (the resumed process started its total again: CLI 2.1.353, a btw forked
/// from a live chat).
pub(crate) fn per_turn_cost(
    reported: Option<f64>,
    total: Option<f64>,
    base: Option<f64>,
) -> Option<f64> {
    reported.or_else(|| Some(total? - base?).filter(|c| *c >= 0.0))
}

/// A stop was asked for and not seen yet (`App::cancel_turns` stores a `notify_one` permit when
/// no loop is waiting): take it, without waiting.
fn stop_pending(cancel: &Notify) -> bool {
    let stop = std::pin::pin!(cancel.notified());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    stop.poll(&mut cx).is_ready()
}

/// A stop that arrives after the turn's `result` (the loop is only waiting for the context answer)
/// must not rewrite a finished, saved turn as cancelled; it still kills the process.
fn cancel_cancels(finished: bool) -> bool {
    !finished
}

pub(super) struct Turn {
    /// Cumulative session total the resumed session started from; see `per_turn_cost`.
    pub(super) cost_base: Option<f64>,
    /// The plan note this turn's message carries, and its attachment: given back if the CLI
    /// never starts the turn ([`Turn::return_plan_note`]).
    pub(super) plan_note: Option<(AttachmentId, PlanNote)>,
    /// What the process was started with; a finished turn parks it in the pool under this.
    pub(super) key: Key,
    /// The idle process that produced the parent node, to continue in if it is still there.
    pub(super) reuse_tip: Option<NodeId>,
    /// Held from the `result` until the process is parked or killed (see `pool::Pool::take_wait`).
    pub(super) settling: Option<pool::Settling>,
    /// Uuid of the last top-level assistant line seen: the node's resume point.
    pub(super) last_uuid: Option<String>,
    pub(super) app: Arc<App>,
    pub(super) project_id: ProjectId,
    /// Root node of the chat this turn belongs to (for per-chat slash commands).
    pub(super) chat_root: NodeId,
    /// Head node of the window this turn belongs to (checked before parking in case `chat.clear`
    /// ran while the process was settling for its context answer).
    pub(super) window_head: NodeId,
    /// The assistant node being filled.
    pub(super) node: Node,
    /// Text received as deltas and not yet matched by a full `assistant` text block.
    pub(super) streamed: String,
    /// Dropped at `result` (not process exit) so a client reacting to `Result` isn't told `busy`.
    pub(super) slot: Option<TurnSlot>,
    /// Notified by `turn.cancel`.
    pub(super) cancel: Arc<Notify>,
    /// Permission outcomes from the bridge (`control/permissions.rs`) for this turn's tools. `perm_tx` is
    /// cloned into each request; the turn keeps one so the channel never closes under `select!`.
    pub(super) perm_tx: mpsc::UnboundedSender<PermUpdate>,
    pub(super) perm_rx: mpsc::UnboundedReceiver<PermUpdate>,
    /// After a successful `result`: the id of the `get_context_usage` request we sent and are
    /// waiting on, and when to give up. The process is kept open until it is answered or the
    /// deadline passes (`context::ANSWER_WAIT_SECS`).
    pub(super) ctx_req: Option<String>,
    pub(super) ctx_deadline: Option<tokio::time::Instant>,
    /// Set when the turn resumed a session: the same turn without `--resume` (history replayed as
    /// text), run once if the CLI says that session is gone.
    pub(super) retry: Option<(Command, Value)>,
    pub(super) resume_miss: bool,
    /// True once a top-level `message_start` or `assistant` line reported the model that actually
    /// answered (ADR 0013: preferred over `Init.model` and `Result.modelUsage`).
    pub(super) reply_model_seen: bool,
    /// The init's tool list was checked against [`TOOLS`] (once per process: set for a reused one).
    pub(super) tools_checked: bool,
    /// Requests whose `tool_use` has not arrived yet, by `tool_use_id`: (requested_at, answer).
    /// Attached to the tool when it does (the CLI may ask first; parallel calls are unrecorded).
    pub(super) early: HashMap<String, (i64, Option<PermUpdate>)>,
    /// The agents this turn started. A `can_use_tool` for one of their tools never attaches to a
    /// tool of `self.node`, so it must not stay parked in `early`.
    pub(super) agents: TurnAgents,
}

impl Turn {
    /// Continues in the idle process of `reuse_tip` if there is one; otherwise `cmd` is spawned.
    pub(super) async fn run(mut self, cmd: Command, bin: PathBuf, content: Value) {
        let live = match self.reuse_tip {
            // A Stop during the wait (up to 3 s for the previous turn's context answer) ends the
            // turn at once, without touching the process (review-7 #3).
            Some(tip) => {
                let cancel = self.cancel.clone();
                tokio::select! {
                    l = self.app.live.take_wait(tip, &self.key) => l,
                    _ = cancel.notified() => {
                        permissions::cancel_node(&self.app, self.node.id, "turn cancelled");
                        self.fail(EndReason::Cancelled, "cancelled".into());
                        return;
                    }
                }
            }
            None => None,
        };
        self.run_once(live, cmd, &bin, content).await;
        // The parent's session is gone from the CLI's cache (our database is the source of truth):
        // ask again once with the history as text, and mark the node.
        if self.resume_miss
            && let Some((cmd, content)) = self.retry.take()
        {
            self.resume_miss = false;
            self.reply_model_seen = false;
            // A stop asked while the first try was ending ("Deny and stop" at a timeout, the
            // user's Stop) was meant for this turn: end it, and start no new process.
            if stop_pending(&self.cancel) {
                self.fail(EndReason::Cancelled, "cancelled".into());
                return;
            }
            self.cost_base = Some(0.0);
            self.node.content.resume_fallback = true;
            self.save();
            self.emit(Event::NodeUpdated {
                node: self.node.clone(),
            });
            self.run_once(None, cmd, &bin, content).await;
        }
    }

    async fn run_once(&mut self, live: Option<Live>, mut cmd: Command, bin: &Path, content: Value) {
        let reused = live.is_some();
        self.tools_checked = reused;
        let mut live = match live {
            Some(l) => l,
            None => match Live::spawn(&mut cmd) {
                Ok(l) => l,
                Err(e) => {
                    return self.fail(EndReason::SpawnFailed, spawn_error(bin, &e));
                }
            },
        };
        eprintln!(
            "clerse-daemon: turn for node {} {} (pid {:?})",
            self.node.id,
            if reused {
                "continues a live process"
            } else {
                "started"
            },
            live.pid()
        );
        let first = json!({"type": "user", "message": {"role": "user", "content": content}});
        let _ = live.tx.send(format!("{first}\n"));

        let cancel = self.cancel.clone();
        let (mut finished, mut cancelled, mut killed, mut eof) = (false, false, false, false);
        loop {
            tokio::select! {
                biased;
                _ = cancel.notified() => {
                    cancelled = cancel_cancels(finished);
                    killed = true;
                    live.kill();
                    break;
                }
                // Before stdout, so a user's answer is on the node before the tool_result.
                Some(u) = self.perm_rx.recv() => self.apply_permission(u),
                // The CLI did not answer the context request in time: the turn is saved already.
                _ = tokio::time::sleep_until(
                    self.ctx_deadline.unwrap_or_else(tokio::time::Instant::now)
                ), if self.ctx_req.is_some() => break,
                line = live.lines.recv() => {
                    let Some(line) = line else { eof = true; break };
                    for ev in parse_line(&line) {
                        finished |= self.handle(ev, &live.tx);
                    }
                    // Don't wait for stdout EOF (the process now stays alive), but keep reading
                    // until the context answer arrives (or its deadline, above).
                    if finished && self.ctx_req.is_none() {
                        break;
                    }
                }
            }
        }
        let why = if cancelled {
            "turn cancelled"
        } else {
            "turn ended"
        };
        permissions::cancel_node(&self.app, self.node.id, why);

        if cancelled {
            live.reap().await;
            self.fail(EndReason::Cancelled, "cancelled".into());
        } else if !finished {
            let status = live.reap().await;
            let tail = live.stderr_tail().await;
            self.fail(
                EndReason::Crashed,
                format!("claude exited without a result ({status}). stderr: {tail}"),
            );
        } else if self.node.status == NodeStatus::Done && !killed && !eof {
            // Do not park a process from a superseded `/clear` epoch (a clear may have landed
            // during the brief context-answer settling window after `result` freed the slot).
            let still_current_epoch = self.app.store.window_epoch(self.window_head).ok()
                == Some(self.node.content.session_epoch);
            if still_current_epoch {
                // The process stays up for the next message from this node (idle timer, LRU cap).
                pool::park(&self.app, self.node.id, self.key.clone(), live);
            } else {
                drop(live);
            }
        } else {
            drop(live);
        }
        self.settling = None; // after the park, so a waiting turn finds the process
        // Anything else (an error result, a resume miss, a kill) drops `live`: SIGKILL of its group.
    }

    /// Returns true when the turn's `result` arrived.
    fn handle(&mut self, ev: CliEvent, stdin: &mpsc::UnboundedSender<String>) -> bool {
        let id = self.node.id;
        match ev {
            CliEvent::Init {
                session_id,
                model,
                tools,
                slash_commands,
                skills,
                terminal_slash_commands,
            } => {
                if !self.tools_checked {
                    self.tools_checked = true;
                    warn_unlisted(&tools, &format!("turn for node {id}"));
                }
                self.node.claude_session_id = Some(session_id);
                if !self.reply_model_seen {
                    self.node.content.model = model;
                }
                crate::features::commands::record_init(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &slash_commands,
                    &skills,
                    &terminal_slash_commands,
                );
            }
            CliEvent::CommandsChanged(meta) => {
                crate::features::commands::record_changed(
                    &self.app,
                    self.project_id,
                    self.chat_root,
                    &meta,
                );
            }
            CliEvent::MessageUuid(u) => self.last_uuid = Some(u),
            CliEvent::AssistantModel(m) => {
                self.reply_model_seen = true;
                self.node.content.model = Some(m);
            }
            CliEvent::ThinkingStart => {
                self.end_thinking();
            }
            CliEvent::ThinkingDelta(t) => self.push_thinking(t),
            CliEvent::AssistantThinking(t) => {
                let last = self.node.content.thinking.last();
                if last.is_none_or(|s| s.text != t) {
                    self.push_thinking(t); // it did not come as deltas
                }
                self.end_thinking();
                // Block end: save the block's text.
                self.save();
            }
            CliEvent::TextStart => {
                self.end_thinking();
                // Separate text blocks (e.g. before and after a tool call), in the stream too.
                if !self.node.content.text.is_empty() {
                    self.push_text("\n\n".into());
                }
            }
            CliEvent::TextDelta(t) => {
                self.streamed.push_str(&t);
                self.push_text(t);
            }
            CliEvent::AssistantText(t) => {
                match self.streamed.find(&t) {
                    // Already streamed as deltas: consume it from the buffer.
                    Some(pos) => drop(self.streamed.drain(..pos + t.len())),
                    None => {
                        if !self.node.content.text.is_empty() {
                            self.push_text("\n\n".into());
                        }
                        self.push_text(t);
                    }
                }
                // Block end: save the block's text.
                self.save();
            }
            CliEvent::ToolUse {
                id: tid,
                name,
                kind,
                input,
            } => {
                self.end_thinking();
                let started_at = Some(now_ms());
                // A request that came before this tool_use: record it (and its answer) now.
                let permission =
                    self.early
                        .remove(&tid)
                        .map(|(requested_at, answer)| ToolPermission {
                            outcome: answer
                                .as_ref()
                                .map_or(PermissionOutcome::Pending, |u| u.outcome),
                            requested_at,
                            resolved_at: answer.as_ref().map(|u| u.resolved_at.max(requested_at)),
                            message: answer.and_then(|u| u.message),
                        });
                let text_offset = u32::try_from(self.node.content.text.len()).ok();
                self.node.content.tools.push(ToolCall {
                    id: tid.clone(),
                    name: name.clone(),
                    kind,
                    input: input.clone(),
                    started_at,
                    permission,
                    text_offset,
                    ..Default::default()
                });
                self.save();
                self.emit(Event::ToolUse {
                    node_id: id,
                    id: tid.clone(),
                    name,
                    kind,
                    input: input.clone(),
                    started_at,
                    text_offset,
                });
                if kind == ToolKind::Agent {
                    let agent = self.agents.on_spawn(&tid, &input, now_ms());
                    self.agents.publish(&self.app, agent);
                }
            }
            CliEvent::ToolResult {
                tool_use_id,
                content,
                is_error,
                files,
            } => {
                let files = if is_error { vec![] } else { files };
                let now = now_ms();
                let mut finished_at = Some(now);
                let mut task_tool = None;
                if let Some(t) = self
                    .node
                    .content
                    .tools
                    .iter_mut()
                    .find(|t| t.id == tool_use_id)
                {
                    // now_ms is wall-clock and can step back; never show a negative duration.
                    let done = now.max(t.started_at.unwrap_or(now));
                    finished_at = Some(done);
                    t.result = Some(content.clone());
                    t.is_error = is_error;
                    t.files = files.clone();
                    t.finished_at = finished_at;
                    task_tool = t.name.starts_with("Task").then(|| t.clone());
                }
                self.save();
                self.emit(Event::ToolResult {
                    node_id: id,
                    tool_use_id: tool_use_id.clone(),
                    content,
                    is_error,
                    finished_at,
                    files,
                });
                let agent = (self.agents).on_spawn_tool_result(&tool_use_id, is_error, now_ms());
                self.agents.publish(&self.app, agent);
                if let Some(t) = task_tool {
                    crate::features::plan::on_result(&self.app, self.project_id, id, &t);
                }
            }
            CliEvent::CanUseTool(a) => {
                let ask = Ask {
                    driver: Driver::Claude,
                    agent_id: (self.agents).asking(a.tool_use_id.as_deref(), a.agent_id.as_deref()),
                    request_id: a.request_id,
                    tool_use_id: a.tool_use_id.clone(),
                    tool_name: a.tool_name,
                    kind: a.kind,
                    input: a.input,
                    description: a.description,
                    decision_reason: a.decision_reason,
                    allow: if a.requires_user_interaction || a.kind == ToolKind::Question {
                        Allow::Once
                    } else {
                        Allow::Always
                    },
                    mode: self.key.mode,
                };
                // Mark the tool pending before the bridge can answer, so updates arrive in order.
                if let Some(t) = a
                    .tool_use_id
                    .as_deref()
                    .and_then(|tid| self.node.content.tools.iter_mut().find(|t| t.id == tid))
                {
                    t.permission = Some(ToolPermission {
                        outcome: PermissionOutcome::Pending,
                        requested_at: now_ms(),
                        resolved_at: None,
                        message: None,
                    });
                    self.save();
                } else if let Some(tid) = a.tool_use_id.clone()
                    && !self.agents.made(&tid)
                {
                    self.early.insert(tid, (now_ms(), None));
                }
                let perm_tx = self.perm_tx.clone();
                permissions::on_request(
                    &self.app,
                    self.project_id,
                    id,
                    stdin.clone(),
                    perm_tx,
                    ask,
                );
            }
            CliEvent::ControlResponse {
                request_id,
                response,
            } => {
                if self.ctx_req.as_deref() == Some(request_id.as_str()) {
                    self.ctx_req = None;
                    if let Some(raw) = response {
                        self.store_context(raw);
                    }
                }
            }
            CliEvent::OtherControl { request_id } => {
                let _ = stdin.send(permissions::unsupported_line(&request_id));
            }
            CliEvent::RateLimit(windows) => {
                crate::features::usage::record(&self.app, self.key.cli.account, windows);
            }
            CliEvent::SubagentToolUse(line) => {
                self.early.remove(&line.tool_use_id);
                let root = Some(self.key.cwd.as_path());
                let agent = self.agents.on_subagent_tool_use(&line, root, now_ms());
                self.agents.publish(&self.app, agent);
            }
            CliEvent::SubagentToolResult(line) => {
                let agent = self.agents.on_subagent_tool_result(&line);
                self.agents.publish(&self.app, agent);
            }
            CliEvent::TaskStarted(line) => {
                let agent = self.agents.on_task_started(&line, now_ms());
                self.agents.publish(&self.app, agent);
            }
            CliEvent::TaskProgress(line) => {
                let agent = self.agents.on_task_progress(&line);
                self.agents.publish(&self.app, agent);
            }
            CliEvent::TaskUpdated {
                task_id, status, ..
            } => {
                let agent = (self.agents).on_task_updated(&task_id, status.as_deref(), now_ms());
                self.agents.publish(&self.app, agent);
            }
            CliEvent::TaskNotification(line) => {
                let agent = self.agents.on_task_notification(&line, now_ms());
                self.agents.publish(&self.app, agent);
            }
            CliEvent::SubagentResult(line) => {
                let agent = self.agents.on_subagent_result(&line, now_ms());
                self.agents.publish(&self.app, agent);
            }
            CliEvent::Result {
                text,
                is_error,
                session_id,
                cost_usd,
                turn_cost_usd,
                usage,
                api_status,
                model,
                // A turn's denials are the bridge's own, already on its tool rows.
                denials: _,
            } => {
                // `--resume` of a session the CLI no longer has fails before any output: not the
                // turn's end. `run` runs it again once without `--resume`.
                if is_error
                    && self.retry.is_some()
                    && self.node.content.text.is_empty()
                    && self.node.content.tools.is_empty()
                    && is_resume_miss(&text)
                {
                    self.resume_miss = true;
                    return true;
                }
                let reason = classify(is_error, api_status);
                let c = &mut self.node.content;
                if !self.reply_model_seen
                    && let Some(m) = model
                {
                    c.model = Some(m);
                }
                c.end = Some(reason);
                c.api_status = api_status.filter(|_| is_error);
                if c.text.is_empty() && !is_error {
                    c.text = text.clone();
                }
                c.session_cost_usd = cost_usd;
                let cost_usd = per_turn_cost(turn_cost_usd, cost_usd, self.cost_base);
                let c = &mut self.node.content;
                c.cost_usd = cost_usd;
                c.usage = clerse_protocol::TurnUsage::from_cli_usage(&usage);
                if is_error {
                    c.error = Some(if text.is_empty() {
                        "claude reported an error".into()
                    } else {
                        text.clone()
                    });
                }
                if session_id.is_some() {
                    self.node.claude_session_id = session_id.clone();
                }
                self.node.status = if is_error {
                    NodeStatus::Error
                } else {
                    NodeStatus::Done
                };
                self.stamp_finished();
                self.save();
                let agents = if is_error {
                    AgentStatus::Failed
                } else {
                    AgentStatus::Done
                };
                self.agents.settle(&self.app, agents);
                // Before the slot is free: the next turn from this node reads it.
                if !is_error
                    && let Some(u) = &self.last_uuid
                    && let Err(e) = self.app.store.set_resume_point(id, u)
                {
                    eprintln!("clerse-daemon: could not save resume point for node {id}: {e}");
                }
                if !is_error {
                    crate::features::chat::on_turn_completed(&self.app, self.window_head);
                }
                self.end_with(Event::Result {
                    node_id: id,
                    text,
                    cost_usd,
                    session_id,
                    usage,
                    is_error,
                    reason: Some(reason),
                });
                // Ask the same process what fills its window; the turn is already saved, so a
                // missing answer costs only the snapshot. The CLI is still open for input here.
                if !is_error {
                    self.settling = Some(pool::Pool::settling(&self.app, id));
                    let _ = stdin.send(context::request_line(id));
                    self.ctx_req = Some(context::request_id(id));
                    self.ctx_deadline = Some(
                        tokio::time::Instant::now()
                            + Duration::from_secs(context::ANSWER_WAIT_SECS),
                    );
                }
                return true;
            }
        }
        false
    }

    /// Keep the CLI's `get_context_usage` answer for this node and tell clients.
    fn store_context(&self, raw: Value) {
        let id = self.node.id;
        let stored = context::raw_to_store(raw, now_ms());
        // Only keep what a client can use; anything else is dropped (shape drift).
        let Some(u) = context::normalise(&stored, id) else {
            eprintln!("clerse-daemon: context answer for node {id} had no usable totals");
            return;
        };
        if let Err(e) =
            self.app
                .store
                .set_setting(&context::setting_scope(id), context::SETTING_KEY, &stored)
        {
            eprintln!("clerse-daemon: could not save context usage for node {id}: {e}");
            return;
        }
        self.emit(Event::ContextUsage {
            node_id: id,
            total_tokens: u.total_tokens,
            max_tokens: u.max_tokens,
        });
    }

    fn push_text(&mut self, t: String) {
        self.node.content.text.push_str(&t);
        // Not saved per delta (backend item 11): the store keeps the text in memory for reads and
        // the row is written at block end (`AssistantText`), on tools and when the turn ends.
        self.app
            .store
            .append_live_text(self.node.id, &t, &self.node.content.text);
        self.emit(Event::AssistantDelta {
            node_id: self.node.id,
            text: t,
        });
    }

    /// A turn that ends before the CLI reported a session never told Claude anything: the plan
    /// note goes back to the plan for the next turn, and off the message, so a retry (which
    /// sends the message's own attachments again) carries it once.
    fn return_plan_note(&mut self) {
        if self.node.claude_session_id.is_some() {
            return;
        }
        let (Some((attachment, note)), Some(user)) = (self.plan_note.take(), self.node.parent_id)
        else {
            return;
        };
        crate::features::plan::return_note(&self.app, &note);
        let patched = self.app.store.patch_node(user, |n| {
            n.content.attachments.retain(|a| a.id != attachment);
            Ok::<(), RpcError>(())
        });
        match patched {
            Ok(Some(Ok(node))) => self.emit(Event::NodeUpdated { node }),
            Ok(_) => {}
            Err(e) => eprintln!("clerse-daemon: could not save node {user}: {e}"),
        }
    }

    /// More thinking: onto the open stretch, else a new one where the reply stands now.
    fn push_thinking(&mut self, t: String) {
        let id = self.node.id;
        let c = &mut self.node.content;
        let new = c.thinking.last().is_none_or(|s| s.finished_at.is_some());
        if new {
            c.thinking.push(Thinking {
                text_offset: u32::try_from(c.text.len()).unwrap_or(u32::MAX),
                tools_before: u32::try_from(c.tools.len()).unwrap_or(u32::MAX),
                started_at: now_ms(),
                ..Default::default()
            });
        }
        let index = c.thinking.len() - 1;
        let open = &mut c.thinking[index];
        open.text.push_str(&t);
        let started_at = new.then_some(open.started_at);
        self.app.store.append_live_thinking(id, index, &t, open);
        self.emit(Event::ThinkingDelta {
            node_id: id,
            index: u32::try_from(index).unwrap_or(u32::MAX),
            text: t,
            started_at,
        });
    }

    /// The reply went on, or ended: the open stretch of thinking is over.
    fn end_thinking(&mut self) {
        end_thinking(&mut self.node.content, now_ms());
    }

    fn fail(&mut self, reason: EndReason, msg: String) {
        eprintln!(
            "clerse-daemon: turn for node {} failed: {msg}",
            self.node.id
        );
        self.node.status = NodeStatus::Error;
        self.node.content.error = Some(msg.clone());
        self.node.content.end = Some(reason);
        self.stamp_finished();
        self.save();
        let agents = match reason {
            EndReason::Cancelled => AgentStatus::Stopped,
            _ => AgentStatus::Failed,
        };
        self.agents.settle(&self.app, agents);
        self.return_plan_note();
        self.end_with(Event::Error {
            node_id: Some(self.node.id),
            message: msg,
            reason: Some(reason),
        });
    }

    /// The turn is over: free its slot and say so with `ended` and the final node.
    fn end_with(&mut self, ended: Event) {
        // A `node.delete` or `turn.restore` that waits for the slot goes on after these events:
        // an update sent after `node_deleted` would bring the node back in the clients.
        let app = self.app.clone();
        let _order = app.clear_changes();
        // Before the events: a client reacting to them must not be told `busy`.
        self.slot = None;
        self.emit(ended);
        self.emit(Event::NodeUpdated {
            node: self.node.clone(),
        });
    }

    /// The bridge answered a request for one of this turn's tools. A tool the node does not have
    /// (a subagent's) is ignored: the request itself still worked as before.
    fn apply_permission(&mut self, u: PermUpdate) {
        if let Some(t) = self
            .node
            .content
            .tools
            .iter_mut()
            .find(|t| t.id == u.tool_use_id)
            && let Some(p) = &mut t.permission
        {
            p.outcome = u.outcome;
            p.resolved_at = Some(u.resolved_at.max(p.requested_at));
            p.message = u.message;
            self.save();
        } else if let Some(e) = self.early.get_mut(&u.tool_use_id) {
            e.1 = Some(u);
        }
    }

    /// Turn over: answers already sent but not yet applied land first, then anything still
    /// pending was never answered and becomes `cancelled`.
    fn settle_permissions(&mut self) {
        while let Ok(u) = self.perm_rx.try_recv() {
            self.apply_permission(u);
        }
        self.early.clear();
        cancel_pending(&mut self.node.content);
    }

    /// Daemon clock, clamped so `finished_at >= created_at` even if the wall clock stepped back.
    fn stamp_finished(&mut self) {
        self.end_thinking();
        self.settle_permissions();
        self.node.content.finished_at = Some(now_ms().max(self.node.created_at));
    }

    fn save(&self) {
        if let Err(e) = self.app.store.save_node(&self.node) {
            eprintln!("clerse-daemon: could not save node {}: {e}", self.node.id);
        }
    }

    fn emit(&self, ev: Event) {
        self.app.emit(self.project_id, ev);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::claude;
    use crate::features::accounts::Cli;
    use clerse_protocol::{NodeContent, Role};

    #[test]
    fn a_stop_that_lands_after_the_result_does_not_turn_a_done_turn_into_cancelled() {
        // After `result` the loop keeps waiting for the context answer, so a
        // `turn.cancel` that took the Notify just before its slot dropped is seen by the cancel arm.
        assert!(cancel_cancels(false), "a stop before the result cancels");
        assert!(
            !cancel_cancels(true),
            "a stop after the result is only a kill"
        );
    }

    #[test]
    fn a_stop_asked_while_the_first_try_ended_skips_the_resume_retry() {
        // Hfix: "Deny and stop" (a withheld timeout) or the user's Stop can land after the first
        // try's loop ended on its resume miss, before the retry starts: its permit is waiting.
        let n = Notify::new();
        assert!(!stop_pending(&n), "no stop: the retry runs");
        n.notify_one();
        assert!(
            stop_pending(&n),
            "a stop asked meanwhile ends the turn instead"
        );
        assert!(!stop_pending(&n), "the stop is taken once");
    }

    #[tokio::test]
    async fn subagent_can_use_tool_is_not_parked_in_early_and_settle_clears_early() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/subagent-early", "demo").unwrap();
        let app = App::for_test(store);
        let root = app
            .store
            .insert_node(
                proj.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        let asst = app
            .store
            .insert_node(
                proj.id,
                Some(root.id),
                Role::Assistant,
                NodeStatus::Streaming,
                NodeContent::default(),
            )
            .unwrap();
        let (perm_tx, perm_rx) = mpsc::unbounded_channel();
        let (stdin_tx, _stdin_rx) = mpsc::unbounded_channel();
        let mut turn = Turn {
            cost_base: Some(0.0),
            plan_note: None,
            key: Key {
                cwd: PathBuf::from(&proj.path),
                cli: Cli {
                    account: 1,
                    driver: Default::default(),
                    bin: PathBuf::from("claude"),
                    config_dir: None,
                },
                model: None,
                effort: None,
                mode: Default::default(),
            },
            reuse_tip: None,
            settling: None,
            last_uuid: None,
            perm_tx,
            perm_rx,
            ctx_req: None,
            ctx_deadline: None,
            retry: None,
            resume_miss: false,
            reply_model_seen: false,
            tools_checked: false,
            early: HashMap::new(),
            agents: TurnAgents::new(proj.id, asst.id),
            app: app.clone(),
            project_id: proj.id,
            chat_root: root.id,
            window_head: root.id,
            node: asst,
            streamed: String::new(),
            slot: None,
            cancel: Arc::new(Notify::new()),
        };

        // Case 1: SubagentToolUse arrives before CanUseTool -> must not park in `early`, while
        // the permission bridge still receives the request normally.
        turn.handle(
            CliEvent::SubagentToolUse(Box::new(claude::SubagentToolUseLine {
                parent_tool_use_id: "toolu_agent_1".into(),
                tool_use_id: "toolu_sub_1".into(),
                name: "Bash".into(),
                input: serde_json::json!({"command": "ls"}),
                model: None,
                agent_id: None,
                subagent_type: None,
                task_description: None,
            })),
            &stdin_tx,
        );
        turn.handle(
            CliEvent::CanUseTool(claude::AskLine {
                request_id: "req_sub_1".into(),
                tool_use_id: Some("toolu_sub_1".into()),
                tool_name: "Bash".into(),
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "ls"}),
                description: None,
                decision_reason: None,
                requires_user_interaction: false,
                agent_id: None,
            }),
            &stdin_tx,
        );
        assert!(
            !turn.early.contains_key("toolu_sub_1"),
            "subagent tool must not be parked in early: {:?}",
            turn.early
        );
        assert!(
            app.perms.pending().iter().any(|r| {
                r.tool_use_id.as_deref() == Some("toolu_sub_1") && r.agent_id.is_some()
            }),
            "permission bridge must still receive the subagent request, and which agent asks"
        );

        // Case 2: CanUseTool arrives before SubagentToolUse -> SubagentToolUse evicts it.
        turn.handle(
            CliEvent::CanUseTool(claude::AskLine {
                request_id: "req_sub_2".into(),
                tool_use_id: Some("toolu_sub_2".into()),
                tool_name: "Bash".into(),
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "pwd"}),
                description: None,
                decision_reason: None,
                requires_user_interaction: false,
                agent_id: None,
            }),
            &stdin_tx,
        );
        turn.handle(
            CliEvent::SubagentToolUse(Box::new(claude::SubagentToolUseLine {
                parent_tool_use_id: "toolu_agent_1".into(),
                tool_use_id: "toolu_sub_2".into(),
                name: "Bash".into(),
                input: serde_json::json!({"command": "pwd"}),
                model: None,
                agent_id: None,
                subagent_type: None,
                task_description: None,
            })),
            &stdin_tx,
        );
        assert!(
            !turn.early.contains_key("toolu_sub_2"),
            "subagent tool should be evicted from early: {:?}",
            turn.early
        );
        assert!(
            app.perms
                .pending()
                .iter()
                .any(|r| r.tool_use_id.as_deref() == Some("toolu_sub_2")),
            "permission bridge must still hold the subagent request after eviction from early"
        );

        // Case 3: Any unmatched early entry is dropped at turn end by `settle_permissions`.
        turn.early.insert("toolu_orphan".into(), (100, None));
        turn.settle_permissions();
        assert!(turn.early.is_empty());
    }
}
