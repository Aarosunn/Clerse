//! One running turn: reads what the CLI says, keeps the assistant node and the clients up to date,
//! and parks or ends the process.

use crate::control::paths;
use crate::control::permissions::{self, Asks, PermUpdate};
use crate::data::store::{cancel_pending, now_ms};
use crate::drivers::event::{
    AgentLine, Ask, AskId, DriverEvent, End, ToolEnd, ToolStart, TurnEnd, Woke,
};
use crate::drivers::{AnySession, Gone, Origin, Prompt, Setup, Stop};
use crate::execution::history::{Retry, Told};
use crate::execution::pool::{self, Live, Parked};
use crate::execution::reply;
use crate::features::agents::{CallOver, TurnAgents};
use crate::features::attachments::check_attachments;
use crate::features::plan::{self, PlanNote};
use crate::features::shells::Running;
use crate::features::spawned::{self, Calls, Spawned};
use crate::features::{accounts, agent_tools, commands, context, folder, usage, views};
use crate::{App, TurnSlot};
use clerse_protocol::{
    AgentStatus, AttachmentId, Driver, EndReason, Event, Node, NodeId, NodeStatus, PermissionMode,
    PermissionOutcome, ProjectId, RpcError, ToolKind, ToolPermission, TurnUsage, ViewId,
};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::time::Instant;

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

/// The reply `n` has said or done something: the CLI has the message before it.
pub(super) fn has_begun(n: &Node) -> bool {
    let c = &n.content;
    !(c.text.is_empty() && c.thinking.is_empty() && c.tools.is_empty())
}

/// A turn the CLI started by itself after the reply `node` was ended: its cost, if any, is that
/// reply's, the last one the session wrote.
pub(crate) fn add_own_turn(app: &App, node: NodeId, cost: Option<f64>) {
    let Some(cost) = cost.filter(|c| *c > 0.0) else {
        return;
    };
    reply::change_late(app, node, |n| {
        let all = n.content.cost_usd.as_mut();
        all.map(|c| *c += cost).is_some()
    });
}

/// The idle session that wrote the reply a turn goes on from.
pub(super) struct Reuse {
    pub(super) tip: NodeId,
    /// That reply was stopped: what is said there (the turn's own text has the history, for a new
    /// session), and what the session has cost so far.
    pub(super) stopped: Option<(String, Option<f64>)>,
}

pub(super) struct Turn {
    /// Cumulative session total the resumed session started from; see `per_turn_cost`.
    pub(super) cost_base: Option<f64>,
    /// The plan note this turn's message carries, and its attachment: given back if the CLI
    /// never starts the turn ([`Turn::return_plan_note`]).
    pub(super) plan_note: Option<(AttachmentId, PlanNote)>,
    /// What the turn runs with; `mode` is the one in its purpose.
    pub(super) setup: Setup,
    pub(super) mode: PermissionMode,
    /// Where to go on if that session is still there.
    pub(super) reuse: Option<Reuse>,
    /// What turns the CLI started by itself in this one cost.
    pub(super) own_cost: f64,
    /// Held from the `result` until the process is parked or killed (see `pool::Pool::take_wait`).
    pub(super) settling: Option<pool::Settling>,
    /// Where the conversation can be forked: the node's resume point, once its turn is completed.
    pub(super) resume_at: Option<String>,
    pub(super) app: Arc<App>,
    pub(super) project_id: ProjectId,
    /// Root node of the chat this turn belongs to (for per-chat slash commands).
    pub(super) chat_root: NodeId,
    /// Head node of the window this turn belongs to (checked before parking in case `chat.clear`
    /// ran while the process was settling for its context answer).
    pub(super) window_head: NodeId,
    /// The assistant node being filled.
    pub(super) node: Node,
    /// Dropped at `result` (not process exit) so a client reacting to `Result` isn't told `busy`.
    pub(super) slot: Option<TurnSlot>,
    /// Notified by `turn.cancel`.
    pub(super) cancel: Arc<Notify>,
    /// This turn's requests, and those of agents that work on from earlier ones.
    pub(super) asks: Asks,
    /// Set while the turn is over and its process is kept open for the context answer: when to
    /// give up on it ([`context::answer_wait`]).
    pub(super) ctx_deadline: Option<Instant>,
    /// Set when the turn goes on from a session: what is sent once to a new session if that one is
    /// gone.
    pub(super) retry: Option<Retry>,
    pub(super) resume_miss: bool,
    /// Requests whose `tool_use` has not arrived yet, by `tool_use_id`: (requested_at, answer).
    /// Attached to the tool when it does (the CLI may ask first; parallel calls are unrecorded).
    pub(super) early: HashMap<String, (i64, Option<PermUpdate>)>,
    /// The agents this turn started or that still work in its session, and their own chats. A
    /// `can_use_tool` for one of their tools goes on that tool there, so it must not stay parked in
    /// `early`.
    pub(super) agents: TurnAgents,
    /// What runs in the background of its session.
    pub(super) running: Running,
    /// What the reply calls of the agent tools, while it runs and its CLI has them.
    pub(super) calls: Option<Arc<Calls>>,
    /// The turn is an agent's that a chat started: its record.
    pub(super) spawned: Option<Spawned>,
}

/// What the turn does after an event.
enum Then {
    /// Reads on.
    Read,
    /// Is over; the process is still going to say something about it.
    Settle,
    /// Is over, and nothing more is expected.
    Leave,
    /// Is over, and the CLI has started one of its own that must end.
    Woken,
    /// Is over, and the CLI has started one of its own that gets its own reply.
    Own(Woke),
}

/// Why the runner stopped reading.
#[derive(PartialEq)]
enum Left {
    /// The turn is over, and its session could take another.
    Free,
    /// The turn is over, and its session must not go on.
    Spent,
    /// The reply cannot be saved: going on would only lose more of it.
    Unsaved,
    /// The CLI could not be asked to stop, or did not in time: the turn ends with its process.
    Stopped,
    /// The session ended in the turn.
    Gone,
}

impl Turn {
    /// An agent's turn waits until the user has answered about the folder's own settings (ADR 0032):
    /// nothing else does. False: it is over instead.
    async fn folder_answered(&mut self) -> bool {
        let (app, cancel) = (self.app.clone(), self.cancel.clone());
        let mut had_answer = false;
        loop {
            let mut answered = std::pin::pin!(app.folder_answered.notified());
            answered.as_mut().enable(); // before the look: an answer in between is not missed
            let project = app.store.get_project(self.project_id).ok().flatten();
            let own = project.map(|p| folder::for_agent(&app, &p, self.setup.cli.driver));
            match own {
                Some(Ok(Some(own))) => {
                    self.setup.own_settings = own;
                    if let Some(agent) = &mut self.spawned {
                        agent.folder_answered(&app);
                    }
                    return true;
                }
                // Not for the files as they are by now: a client took the question away.
                Some(Ok(None)) if had_answer => {
                    if let Some(agent) = &self.spawned {
                        agent.asks_folder_again(&app);
                    }
                }
                Some(Ok(None)) => {}
                Some(Err(e)) => {
                    self.fail(EndReason::Internal, e.message);
                    return false;
                }
                None => {
                    self.fail(EndReason::Internal, "the workspace is gone".into());
                    return false;
                }
            }
            tokio::select! {
                biased;
                _ = cancel.notified() => {
                    self.fail(EndReason::Cancelled, "cancelled".into());
                    return false;
                }
                _ = answered => had_answer = true,
            }
        }
    }

    /// Goes on in the idle session of `reuse_tip` if there is one; otherwise opens one at `origin`.
    pub(super) async fn run(mut self, origin: Origin, mut prompt: Prompt) {
        let waits = self.spawned.as_ref().is_some_and(Spawned::asks_folder);
        if waits && !self.folder_answered().await {
            return;
        }
        let reuse = self.reuse.take();
        let idle = match reuse.as_ref().map(|r| r.tip) {
            // A Stop during the wait (up to 3 s for the previous turn's context answer) ends the
            // turn at once, without touching the process (review-7 #3).
            Some(tip) => {
                let cancel = self.cancel.clone();
                tokio::select! {
                    s = pool::Pool::take_wait(&self.app, tip, self.window_head, &self.setup) => s,
                    _ = cancel.notified() => {
                                        self.fail(EndReason::Cancelled, "cancelled".into());
                        return;
                    }
                }
            }
            None => None,
        };
        if idle.is_some()
            && let Some((text, cost_base)) = reuse.and_then(|r| r.stopped)
        {
            // It has the chat: nothing goes along, unless it turns out to be gone.
            let replayed = self.node.content.replayed.take();
            let text = std::mem::replace(&mut prompt.text, text);
            self.retry = Some(Retry::Text(Told { text, replayed }));
            self.cost_base = cost_base;
            if replayed.is_some() {
                self.save();
                self.emit(Event::NodeUpdated {
                    node: self.node.clone(),
                });
            }
        }
        self.run_once(idle, &origin, &prompt).await;
        // The parent's session is gone from the CLI's cache (our database is the source of truth):
        // ask again once with the history as text, and mark the node.
        if self.resume_miss
            && let Some(retry) = self.retry.take()
        {
            self.resume_miss = false;
            // A stop asked while the first try was ending ("Deny and stop" at a timeout, the
            // user's Stop) was meant for this turn: end it, and start no new process.
            if stop_pending(&self.cancel) {
                self.fail(EndReason::Cancelled, "cancelled".into());
                return;
            }
            let along = match retry {
                Retry::Text(_) => vec![],
                Retry::History { .. } => self.link_again(&mut prompt),
            };
            let Some(told) = retry.told(&self.app, along) else {
                self.fail(
                    EndReason::CliError,
                    "the CLI no longer has this chat's session, and the chat could not be read"
                        .into(),
                );
                return;
            };
            self.cost_base = Some(0.0);
            self.node.content.resume_fallback = true;
            self.node.content.replayed = told.replayed;
            self.save();
            self.emit(Event::NodeUpdated {
                node: self.node.clone(),
            });
            prompt.text = told.text;
            self.run_once(None, &Origin::New, &prompt).await;
        }
    }

    /// The linked Views go with `prompt` again: the session that had them is gone. Without them
    /// rather than no answer when they cannot be read or are too much for one message. All the
    /// Views that `prompt` has then.
    fn link_again(&self, prompt: &mut Prompt) -> Vec<ViewId> {
        let Some(message) = self.node.parent_id else {
            return vec![];
        };
        let (mut along, linked) = match views::linked_again(&self.app, message) {
            Ok(found) => found,
            Err(e) => {
                let e = e.message;
                eprintln!("clerse-daemon: node {message}: linked Views left out: {e}");
                return vec![];
            }
        };
        let all = prompt
            .attachments
            .iter()
            .chain(linked.iter().map(|(_, a)| a));
        match check_attachments(all) {
            Ok(_) => {
                for (view, a) in linked {
                    along.push(view);
                    prompt.attachments.push(a);
                }
            }
            Err(e) => eprintln!(
                "clerse-daemon: node {message}: linked Views left out: {}",
                e.message
            ),
        }
        along
    }

    /// Writes the turn that the CLI of `live` has started by itself.
    pub(super) async fn go_on(mut self, live: Live) {
        let session = self.take_over(live);
        self.attend(session, "is the CLI's own").await;
    }

    /// The turn has what goes on in `live` from now on.
    fn take_over(&mut self, mut live: Live) -> AnySession {
        live.agents.go_on(self.node.id);
        (self.agents, self.running, self.asks) = (live.agents, live.running, live.asks);
        live.session
    }

    async fn run_once(&mut self, idle: Option<Live>, origin: &Origin, prompt: &Prompt) {
        let cancel = self.cancel.clone();
        let mut goes_on = None;
        if let Some(mut live) = idle {
            let sent = live.session.send(prompt, &self.setup).is_ok();
            let mut session = self.take_over(live);
            if sent {
                goes_on = Some(session);
            } else {
                // It ended a moment ago, and with it all that went on in it.
                session.kill();
                self.ended(&mut session).await;
                let mut over = self.live(session);
                drop(over.session);
                over.agents.settle(&self.app, AgentStatus::Stopped);
                if *origin == Origin::New && self.retry.is_some() {
                    // Only that session knew the chat (`Reuse::stopped`): a new one needs the history.
                    self.resume_miss = true;
                    return;
                }
            }
        }
        let reused = goes_on.is_some();
        let opened = match goes_on {
            Some(s) => Ok(s),
            None => tokio::select! {
                biased;
                _ = cancel.notified() => Err(Gone {
                    reason: EndReason::Cancelled,
                    message: "cancelled".into(),
                }),
                s = AnySession::open(&self.app, &self.setup, origin) => s.map(|mut s| {
                    let _ = s.send(prompt, &self.setup); // if it has ended already, `next` says so
                    s
                }),
            },
        };
        match opened {
            Ok(session) if reused => self.attend(session, "continues a live process").await,
            Ok(session) => self.attend(session, "started").await,
            Err(gone) => self.fail(gone.reason, gone.message),
        }
    }

    /// Reads the turn to its end. `how` it came about, for the log.
    async fn attend(&mut self, mut session: AnySession, how: &str) {
        let cancel = self.cancel.clone();
        self.calls = session.agent_calls().cloned();
        if let Some(calls) = &self.calls {
            calls.begin(self.node.id, &self.setup);
        }
        eprintln!(
            "clerse-daemon: turn for node {} {how} (pid {:?})",
            self.node.id,
            session.pid()
        );
        let mut finished = false;
        // It failed while it was being stopped: nobody goes on in its session.
        let mut failed = false;
        let mut woken = None;
        // Set once the CLI was told of a Stop: when it must have ended the turn.
        let mut stop_by: Option<Instant> = None;
        let left = loop {
            if !finished && self.app.store.unsaved(self.node.id).is_some() {
                break Left::Unsaved;
            }
            tokio::select! {
                biased;
                // The first Stop is enough: more of them do not make the CLI faster. Once the reply is
                // over, one that is still stored was meant for it, and not for what runs on.
                _ = cancel.notified(), if stop_by.is_none() && !finished => {
                    match session.interrupt() {
                        Stop::Asked(limit) => {
                            stop_by = Some(Instant::now() + limit);
                            // Before the CLI takes them back: no yes from here on.
                            self.settle_permissions("turn cancelled");
                        }
                        Stop::MustKill => break Left::Stopped,
                    }
                }
                _ = tokio::time::sleep_until(stop_by.unwrap_or_else(Instant::now)),
                    if stop_by.is_some() =>
                {
                    eprintln!("clerse-daemon: node {}: no reaction to Stop; killed", self.node.id);
                    break Left::Stopped;
                }
                // Before the CLI, so a user's answer is on the node before the tool's result.
                Some(decided) = self.asks.decided() => {
                    if let Some(u) = decided.update {
                        self.apply_permission(u);
                    }
                    let stops = decided.stop && self.stops_at_deadline(&session);
                    // The CLI takes a request of the turn back when that is stopped.
                    if let Some(verdict) = decided.verdict.filter(|_| !stops) {
                        session.answer(verdict);
                    }
                }
                Some(task) = self.running.stop_asked() => session.stop_task(&task),
                // The CLI did not say in time what fills its window: the turn is saved already.
                _ = tokio::time::sleep_until(self.ctx_deadline.unwrap_or_else(Instant::now)),
                    if self.ctx_deadline.is_some() =>
                {
                    break if failed { Left::Spent } else { Left::Free };
                }
                said = session.next() => {
                    let stopping = stop_by.is_some();
                    let mut ev = match said {
                        Ok(ev) => ev,
                        Err(_) if finished => break Left::Spent,
                        Err(_) if stopping => break Left::Stopped,
                        Err(_) => break Left::Gone,
                    };
                    if stopping {
                        match &mut ev {
                            // It crossed with the Stop: the CLI takes it back, and nobody is asked.
                            DriverEvent::Ask(_) => continue,
                            // It failed before it heard of the Stop, or because of it.
                            DriverEvent::TurnEnd(t)
                                if !matches!(t.end, End::Completed | End::Interrupted) =>
                            {
                                t.end = End::Interrupted;
                                failed = true;
                            }
                            _ => {}
                        }
                    }
                    if let DriverEvent::Ask(ask) = &mut ev {
                        paths::look(ask, &self.setup.cwd).await;
                    }
                    match self.handle(ev) {
                        Then::Read => {}
                        Then::Settle => (finished, stop_by) = (true, None),
                        Then::Leave if failed => break Left::Spent,
                        Then::Leave => break Left::Free,
                        Then::Own(woke) => {
                            woken = Some(woke);
                            break Left::Free;
                        }
                        Then::Woken => {
                            pool::self_turn(&mut session);
                            break if finished { Left::Spent } else { Left::Gone };
                        }
                    }
                }
            }
        };
        let stopped = left == Left::Stopped || self.node.content.end == Some(EndReason::Cancelled);
        let why = if stopped {
            "turn cancelled"
        } else {
            "turn ended"
        };
        self.settle_permissions(why);

        if left == Left::Stopped {
            session.kill();
            self.ended(&mut session).await; // the slot is free only once its process is dead
            self.fail(EndReason::Cancelled, "cancelled".into());
        } else if left == Left::Unsaved {
            session.kill();
            self.ended(&mut session).await;
            self.fail_unsaved();
        } else if left == Left::Gone {
            let gone = self.ended(&mut session).await;
            self.fail(gone.reason, gone.message);
        } else if left == Left::Free
            && self.spawned.is_none()
            && (self.node.status == NodeStatus::Done
                || (stopped && has_begun(&self.node))
                || (stopped && self.running.busy().is())
                || (self.agents.any_works() && !self.resume_miss))
        {
            // No turn goes on in a session from before a `/clear` (one may have landed during the
            // brief context-answer settling window after `result` freed the slot).
            let still_current_epoch = self.app.store.window_epoch(self.window_head).ok()
                == Some(self.node.content.session_epoch);
            // It stays up for the next message from this node (idle timer, LRU cap), and for what it
            // runs in the background; after an error only for that: nobody stopped its agents.
            let failed = self.node.status == NodeStatus::Error && !stopped;
            // It started with the folder's files as they were before an answer about them. The process,
            // not this reply: that can be a turn of the CLI's own, long after the answer.
            let old_files = self.setup.cli.driver == Driver::Claude
                && folder::answered_since(&self.app, self.project_id, session.opened_at());
            let id = self.park(session, woken);
            if !still_current_epoch || failed || old_files {
                self.app.live.expire(id);
            }
        } else {
            // An error with no agent in the background, a resume miss, or an agent, which gets no
            // second message: nobody goes on in this session. A process of its own dies with all that
            // goes on in it. One that chats share lives on, so what was left running in it is ended by
            // itself.
            for line in session.end_left().await {
                let tools = self.node.content.tools.iter().chain(self.agents.tools());
                self.running.on_line(line, self.node.id, tools, false);
            }
            if session.leaves() {
                // It could not be ended: it stays a shell that runs, and that can be stopped.
                self.park(session, None);
            } else {
                let mut live = self.live(session);
                if self.spawned.is_some() {
                    // A CLI can say that a turn is over before it has ended the turn's commands.
                    self.app.spawn(live.session.close());
                } else {
                    drop(live.session);
                }
                live.agents.settle(&self.app, AgentStatus::Stopped);
            }
        }
        self.settling = None; // after the park, so a waiting turn finds the session
    }

    /// "Deny and stop": stops the turn. Not while an agent works, in `session` or started by this reply,
    /// nor if the turn is one's own: a Stop ends them all, and only the user's click may.
    fn stops_at_deadline(&self, session: &AnySession) -> bool {
        let agents = self.spawned.is_some()
            || self.agents.any_runs()
            || session.agents_open()
            || self.app.runs_agents(self.node.id);
        !agents && self.slot.is_some() && self.app.cancel_turns(Some(self.window_head))
    }

    /// Reads until there is no session any more. A yes that it did not hear is still told as such.
    async fn ended(&mut self, session: &mut AnySession) -> Gone {
        loop {
            match session.next().await {
                Ok(DriverEvent::YesNotSaid { ask, told_no, why }) => {
                    self.yes_not_said(ask, told_no, &why);
                }
                Ok(_) => {}
                Err(gone) => return gone,
            }
        }
    }

    /// Gives `session` to the pool, with what goes on in it; `woken`: a turn of the CLI's own too.
    fn park(&mut self, mut session: AnySession, woken: Option<Woke>) -> u64 {
        let whose = Parked {
            tip: self.node.id,
            project_id: self.project_id,
            chat_root: self.chat_root,
            setup: self.setup.clone(),
        };
        for ask in self.asks.dropped() {
            session.refuse(ask, "the turn it was asked in is over");
        }
        let live = Live {
            woken,
            ..self.live(session)
        };
        pool::park(&self.app, whose, live)
    }

    /// `session` with what goes on in it; the turn keeps nothing of that.
    fn live(&mut self, session: AnySession) -> Live {
        let agents = TurnAgents::new(self.project_id, self.node.id);
        let running = Running::new(&self.app, self.project_id);
        Live {
            session,
            running: std::mem::replace(&mut self.running, running),
            agents: std::mem::replace(&mut self.agents, agents),
            asks: std::mem::replace(&mut self.asks, Asks::new(&self.app)),
            woken: None,
        }
    }

    fn handle(&mut self, ev: DriverEvent) -> Then {
        match ev {
            DriverEvent::Opened { session_id } => self.node.claude_session_id = Some(session_id),
            DriverEvent::Model(m) => {
                self.node.content.model = Some(m);
                self.follow();
            }
            DriverEvent::TextStart => reply::start_text(&self.app, &mut self.node),
            DriverEvent::Text(t) => reply::push_text(&self.app, &mut self.node, t),
            DriverEvent::Thinking(t) => reply::push_thinking(&self.app, &mut self.node, t),
            DriverEvent::BlockEnd => reply::end_block(&self.app, &mut self.node),
            DriverEvent::ToolStart(tool) => self.tool_start(tool),
            // Not saved: the call's result has what is kept of it.
            DriverEvent::ToolOutput { id, text } => self.emit(Event::ToolOutput {
                node_id: self.node.id,
                id,
                text,
            }),
            DriverEvent::ToolEnd(tool) => self.tool_end(tool),
            DriverEvent::Ask(ask) => self.ask(ask),
            DriverEvent::AskGone(ask) => permissions::withdraw(&self.app, ask),
            DriverEvent::YesNotSaid { ask, told_no, why } => self.yes_not_said(ask, told_no, &why),
            DriverEvent::Agent(line) => {
                // A request that came before the agent's call belongs to that one.
                let asked = match &line {
                    AgentLine::ToolUse(l) => self.early_permission(&l.tool_use_id),
                    _ => None,
                };
                (self.agents).on_event(&self.app, line, &self.setup.cwd, asked);
            }
            // Nobody types a command in an agent's chat.
            DriverEvent::Commands(_) if self.spawned.is_some() => {}
            DriverEvent::Commands(line) => {
                let whose = commands::Whose {
                    chat_root: self.chat_root,
                    account: self.setup.cli.account,
                };
                commands::record(&self.app, self.project_id, whose, &line);
            }
            DriverEvent::Plan(steps) => match &mut self.spawned {
                Some(agent) => {
                    agent.set_steps(plan::tasks(steps));
                    self.follow();
                }
                None => plan::replace(&self.app, self.project_id, self.node.id, steps),
            },
            DriverEvent::Limits(windows) => {
                usage::record(&self.app, &self.setup.cli, windows);
            }
            DriverEvent::Context(now) => {
                if let Some(now) = now {
                    context::keep(&self.app, self.project_id, self.node.id, now, None);
                }
                if self.ctx_deadline.take().is_some() {
                    return Then::Leave;
                }
            }
            DriverEvent::ResumeAt(at) => self.resume_at = Some(at),
            DriverEvent::TurnEnd(end) => return self.turn_end(end),
            DriverEvent::SelfTurn => return Then::Woken,
            DriverEvent::Woken(woke) if self.over() => return Then::Own(woke),
            // Before the CLI began with our message: its words are the start of this reply.
            DriverEvent::Woken(_) => {}
            DriverEvent::OwnTurn { cost } if self.over() => {
                add_own_turn(&self.app, self.node.id, cost);
            }
            DriverEvent::OwnTurn { cost } => self.own_cost += cost.unwrap_or(0.0),
            DriverEvent::Background(line) => {
                let turn = !self.over();
                let tools = self.node.content.tools.iter().chain(self.agents.tools());
                self.running.on_line(line, self.node.id, tools, turn);
            }
            DriverEvent::Warning(text) => {
                eprintln!("clerse-daemon: warn: node {}: {text}", self.node.id);
            }
        }
        Then::Read
    }

    fn over(&self) -> bool {
        self.node.status != NodeStatus::Streaming
    }

    fn tool_start(&mut self, tool: ToolStart) {
        let permission = self.early_permission(&tool.id);
        let ours = tool.name == agent_tools::SPAWN_ROW;
        let agent = (tool.kind == ToolKind::Agent).then(|| (tool.id.clone(), tool.input.clone()));
        reply::start_tool(&self.app, &mut self.node, tool, permission);
        match (agent, &self.calls) {
            // The daemon runs that one, once the call itself is there: `features/spawned.rs`.
            (Some((call, input)), Some(calls)) if ours => calls.made(&call, &input),
            (Some((call, input)), _) if !ours => {
                let agent = self.agents.on_spawn(&call, &input, now_ms());
                self.agents.publish(&self.app, agent);
            }
            _ => {}
        }
        self.follow();
    }

    /// An agent's record goes with its reply.
    fn follow(&mut self) {
        if let Some(agent) = &mut self.spawned {
            agent.follow(&self.app, &self.node, &self.setup.cwd);
        }
    }

    /// The reply is over: it starts no more agents, and those it started end with it.
    fn stop_agents(&mut self) {
        if let Some(calls) = self.calls.take() {
            calls.over();
        }
        self.app.stop_agents(self.node.id);
    }

    /// The request (and its answer) that came before the call `tool_id`.
    fn early_permission(&mut self, tool_id: &str) -> Option<ToolPermission> {
        let (requested_at, answer) = self.early.remove(tool_id)?;
        Some(ToolPermission {
            outcome: answer
                .as_ref()
                .map_or(PermissionOutcome::Pending, |u| u.outcome),
            requested_at,
            resolved_at: answer.as_ref().map(|u| u.resolved_at.max(requested_at)),
            message: answer.and_then(|u| u.message),
        })
    }

    fn tool_end(&mut self, tool: ToolEnd) {
        let call = tool.id.clone();
        let over = CallOver::of(tool.is_error, tool.stopped, &tool.output);
        if let Some(calls) = &self.calls {
            calls.ended(&call);
        }
        reply::end_tool(&self.app, &mut self.node, tool);
        self.agents.on_result(&self.app, &call, over);
        let task_tool = (self.node.content.tools.iter())
            .find(|t| t.id == call && t.name.starts_with("Task"))
            .cloned();
        match (task_tool, &mut self.spawned) {
            (Some(t), Some(agent)) => agent.on_task_tool(&t),
            (Some(t), None) => plan::on_result(&self.app, self.project_id, self.node.id, &t),
            (None, _) => {}
        }
        self.follow();
    }

    /// The call `ask` was about does not say "allowed" any more.
    fn yes_not_said(&mut self, ask: AskId, told_no: bool, why: &str) {
        match self.asks.yes_not_said(ask, told_no, why) {
            Some((node, update)) if node == self.node.id => self.apply_permission(update),
            Some((node, update)) if !self.agents.answer_tool(&self.app, &update) => {
                reply::answer_late(&self.app, node, &update);
            }
            _ => {}
        }
    }

    fn ask(&mut self, mut a: Ask) {
        let spawned = self.spawned.as_ref();
        if spawned.is_some_and(|agent| agent.other_cli) {
            // Its chat runs on another CLI: what the user allowed this one is not for that chat to use.
            a.without_rules();
        }
        self.ask_of_start(&mut a);
        // Mark the tool pending before the bridge can answer, so updates arrive in order.
        if let Some(tid) = &a.tool_id
            && !reply::ask_tool(&self.app, &mut self.node, tid)
            && !self.agents.ask_tool(&self.app, tid)
        {
            self.early.insert(tid.clone(), (now_ms(), None));
        }
        let agent = (self.agents)
            .asking(a.tool_id.as_deref(), a.agent.as_deref())
            .or_else(|| Some((spawned?.id(), false)));
        let ask = permissions::Ask {
            started_by: spawned.map(Spawned::started_by),
            ..permissions::Ask::new(a, self.setup.cli.driver, self.mode, agent)
        };
        self.asks.ask(self.project_id, self.node.id, ask);
    }

    /// If `a` is about the start of an agent, its card says all that starts, and nothing starts
    /// before the answer.
    fn ask_of_start(&self, a: &mut Ask) {
        let ours = agent_tools::ours(&a.tool) == Some(agent_tools::SPAWN);
        let shown = ours.then(|| a.input.clone());
        let mut start = shown.clone();
        if let Some(calls) = &self.calls {
            match &a.tool_id {
                Some(call) => {
                    // Codex can ask about a call without a word of what that says.
                    let said = calls.said(call).filter(|_| !ours);
                    a.details
                        .extend(said.iter().map(|s| format!("it is about this call: {s}")));
                    calls.asked(call, shown.unwrap_or_default());
                    start = start.or(said);
                }
                None if a.agent.is_none() && a.tool == agent_tools::SERVER => calls.asked_of_one(),
                None => {}
            }
        }
        if let Some(input) = start {
            // A rule goes by the tool's name: it would cover every account.
            a.without_rules();
            (a.details).extend(spawned::start_says(&self.app, &self.setup, &input));
        }
    }

    fn turn_end(&mut self, turn: TurnEnd) -> Then {
        let id = self.node.id;
        let (reason, api_status, error) = match turn.end {
            // Not this turn's end: `run` asks once more, in a new session.
            End::SessionGone if self.retry.is_some() => {
                self.resume_miss = true;
                return Then::Leave;
            }
            End::SessionGone => (EndReason::CliError, None, Some(turn.text.clone())),
            End::Failed {
                reason: EndReason::Auth,
                api_status,
                message,
            } => {
                let message = accounts::not_signed_in(&self.app, &self.setup.cli, message);
                (EndReason::Auth, api_status, Some(message))
            }
            End::Failed {
                reason,
                api_status,
                message,
            } => (reason, api_status, Some(message)),
            End::Interrupted => (EndReason::Cancelled, None, Some("cancelled".to_owned())),
            End::Completed => (EndReason::Completed, None, None),
        };
        self.stop_agents();
        let is_error = error.is_some();
        let cost_usd = per_turn_cost(turn.cost_turn, turn.cost_session, self.cost_base)
            .map(|c| c + self.own_cost);
        let c = &mut self.node.content;
        c.end = Some(reason);
        c.api_status = api_status;
        if c.text.is_empty() && !is_error {
            c.text = turn.text.clone();
        }
        c.session_cost_usd = turn.cost_session;
        c.cost_usd = cost_usd;
        c.usage = TurnUsage::from_cli_usage(&turn.usage);
        if is_error {
            // A CLI can say the error in a message first. It is no answer, and stands once.
            let said = |e: &String| c.tools.is_empty() && e.trim() == c.text.trim();
            if error.as_ref().is_some_and(said) {
                c.text.clear();
            }
            c.error = error;
        }
        if turn.session_id.is_some() {
            self.node.claude_session_id = turn.session_id.clone();
        }
        self.node.status = if is_error {
            NodeStatus::Error
        } else {
            NodeStatus::Done
        };
        self.stamp_finished();
        self.save();
        if !is_error && self.fail_unsaved() {
            return Then::Leave;
        }
        self.follow();
        match reason {
            EndReason::Completed => self.agents.turn_over(&self.app, AgentStatus::Done),
            EndReason::Cancelled => self.agents.turn_over(&self.app, AgentStatus::Stopped),
            _ => self.agents.turn_over(&self.app, AgentStatus::Failed),
        }
        if !is_error {
            // Before the slot is free: the next turn from this node reads it.
            if let Some(at) = &self.resume_at
                && let Err(e) = self.app.store.set_resume_point(id, at)
            {
                eprintln!("clerse-daemon: could not save resume point for node {id}: {e}");
            }
            if self.spawned.is_none() {
                crate::features::chat::on_turn_completed(&self.app, self.window_head);
            }
        }
        // Nobody asks how full an agent's window is once it has answered.
        let settles = turn.context_follows && self.spawned.is_none();
        if settles {
            // Also before the slot is free: the next turn from this node waits for this process.
            self.settling = Some(pool::Pool::settling(&self.app, id));
            self.ctx_deadline =
                Some(Instant::now() + context::answer_wait(reason == EndReason::Completed));
        }
        if is_error {
            self.return_plan_note();
        }
        self.end_with(if reason == EndReason::Cancelled {
            // As [`Self::fail`] says it: to a client a Stop is a Stop, however it was done.
            Event::Error {
                node_id: Some(id),
                message: "cancelled".into(),
                reason: Some(reason),
            }
        } else {
            Event::Result {
                node_id: id,
                text: turn.text,
                cost_usd,
                session_id: turn.session_id,
                usage: turn.usage,
                is_error,
                reason: Some(reason),
            }
        });
        if settles {
            Then::Settle // The turn is saved: a missing answer costs only the snapshot.
        } else {
            Then::Leave
        }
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

    /// Ends the turn as failed if its last save did not work. The client has what was said; the
    /// store writes it once it can.
    fn fail_unsaved(&mut self) -> bool {
        let why = self.app.store.unsaved(self.node.id);
        let failed = why.is_some();
        if let Some(why) = why {
            self.fail(EndReason::NotSaved, why);
        }
        failed
    }

    fn fail(&mut self, reason: EndReason, msg: String) {
        eprintln!(
            "clerse-daemon: turn for node {} failed: {msg}",
            self.node.id
        );
        self.stop_agents();
        self.node.status = NodeStatus::Error;
        self.node.content.error = Some(msg.clone());
        self.node.content.end = Some(reason);
        self.stamp_finished();
        self.save();
        self.follow();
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

    /// The bridge answered a request for one of this turn's tools, or for one of its agents'.
    fn apply_permission(&mut self, u: PermUpdate) {
        if let Some(calls) = &self.calls {
            calls.answered(&u.tool_use_id, u.outcome == PermissionOutcome::Allowed);
        }
        if !reply::answer_tool(&self.app, &mut self.node, &u)
            && !self.agents.answer_tool(&self.app, &u)
            && let Some(e) = self.early.get_mut(&u.tool_use_id)
        {
            e.1 = Some(u);
        }
    }

    /// Turn over: answers already sent but not yet applied land first, then anything still
    /// pending was never answered and becomes `cancelled`.
    fn settle_permissions(&mut self, why: &str) {
        for update in self.asks.turn_over(why) {
            self.apply_permission(update);
        }
        self.early.clear();
        cancel_pending(&mut self.node.content);
    }

    /// Daemon clock, clamped so `finished_at >= created_at` even if the wall clock stepped back.
    fn stamp_finished(&mut self) {
        reply::thought_over(&mut self.node);
        self.settle_permissions(match self.node.content.end {
            Some(EndReason::Cancelled) => "turn cancelled",
            _ => "turn ended",
        });
        self.node.content.finished_at = Some(now_ms().max(self.node.created_at));
    }

    fn save(&self) {
        reply::save(&self.app, &self.node);
    }

    fn emit(&self, ev: Event) {
        self.app.emit(self.project_id, ev);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::Purpose;
    use crate::drivers::event::{AskId, BackgroundLine, SubagentToolUseLine};
    use crate::drivers::script;
    use crate::execution::start::{own_place, start_own_turn};
    use crate::features::accounts::Cli;
    use clerse_protocol::{Allow, Decision, NodeContent, Role, ShellStatus, ToolStop};
    use std::path::PathBuf;
    use std::time::Duration;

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

    /// A turn that has just been stored, in a chat of its own.
    fn new_turn() -> (tempfile::TempDir, Arc<App>, Turn) {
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
        let turn = Turn {
            cost_base: Some(0.0),
            plan_note: None,
            setup: Setup {
                cli: Cli {
                    account: 1,
                    driver: Default::default(),
                    bin: PathBuf::from("claude"),
                    config_dir: None,
                },
                cwd: PathBuf::from(&proj.path),
                model: None,
                effort: None,
                purpose: Purpose::Chat {
                    mode: Default::default(),
                },
                chat_key: String::new(),
                agent_tools: false,
                own_settings: true,
            },
            mode: Default::default(),
            reuse: None,
            own_cost: 0.0,
            settling: None,
            resume_at: None,
            asks: Asks::new(&app),
            running: Running::new(&app, proj.id),
            ctx_deadline: None,
            retry: None,
            resume_miss: false,
            early: HashMap::new(),
            agents: TurnAgents::new(proj.id, asst.id),
            calls: None,
            spawned: None,
            app: app.clone(),
            project_id: proj.id,
            chat_root: root.id,
            window_head: root.id,
            node: asst,
            slot: None,
            cancel: Arc::new(Notify::new()),
        };
        (dir, app, turn)
    }

    /// The driver could not say a yes that the call already shows as given.
    #[tokio::test]
    async fn a_yes_that_was_not_said_leaves_the_call() {
        let (_dir, app, mut turn) = new_turn();
        turn.handle(DriverEvent::ToolStart(ToolStart {
            id: "e".into(),
            name: "edit".into(),
            kind: ToolKind::Edit,
            input: Default::default(),
        }));
        let ask = |turn: &mut Turn| {
            let id = AskId::next();
            turn.handle(DriverEvent::Ask(Ask {
                id,
                tool_id: Some("e".into()),
                agent: None,
                tool: "edit".into(),
                kind: ToolKind::Edit,
                input: Default::default(),
                files: vec![],
                moves_to: vec![],
                details: vec![],
                description: None,
                reason: None,
                allow: Allow::Always,
            }));
            id
        };
        let not_said = |turn: &mut Turn, ask, told_no| {
            let why = "why".to_owned();
            turn.handle(DriverEvent::YesNotSaid { ask, told_no, why });
            let tool = &turn.node.content.tools[0];
            tool.permission.as_ref().unwrap().outcome
        };
        let first = ask(&mut turn);
        assert_eq!(
            not_said(&mut turn, first, false),
            PermissionOutcome::Cancelled
        );
        // Asked about again: the first answer says nothing of it any more.
        let second = ask(&mut turn);
        assert_eq!(not_said(&mut turn, first, true), PermissionOutcome::Pending);
        assert_eq!(not_said(&mut turn, second, true), PermissionOutcome::Denied);
        assert_eq!(app.perms.pending().len(), 2);

        // A click that crosses with the end of the turn.
        let third = ask(&mut turn);
        let id = format!("{}:{third}", turn.node.id);
        permissions::respond(&app, &id, Decision::Allow, None, None).unwrap();
        turn.settle_permissions("turn ended");
        let tool = &turn.node.content.tools[0];
        let outcome = tool.permission.as_ref().unwrap().outcome;
        assert_eq!(outcome, PermissionOutcome::Cancelled);
        // No yes reached the CLI, so the list of what was decided has none.
        let decided = permissions::inbox(&app, 0).unwrap().decided;
        let yes = |d: &clerse_protocol::DecidedPermission| d.outcome == PermissionOutcome::Allowed;
        assert!(!decided.iter().any(yes), "{decided:?}");
    }

    #[tokio::test]
    async fn subagent_can_use_tool_is_not_parked_in_early_and_settle_clears_early() {
        let (_dir, app, mut turn) = new_turn();

        // Case 1: SubagentToolUse arrives before CanUseTool -> must not park in `early`, while
        // the permission bridge still receives the request normally.
        turn.handle(DriverEvent::Agent(AgentLine::ToolUse(Box::new(
            SubagentToolUseLine {
                parent_tool_use_id: "toolu_agent_1".into(),
                tool_use_id: "toolu_sub_1".into(),
                name: "Bash".into(),
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "ls"}),
                model: None,
                agent_id: None,
                subagent_type: None,
                task_description: None,
            },
        ))));
        turn.handle(DriverEvent::Ask(Ask {
            id: AskId::next(),
            tool_id: Some("toolu_sub_1".into()),
            agent: None,
            tool: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "ls"}),
            files: vec![],
            moves_to: vec![],
            details: vec![],
            description: None,
            reason: None,
            allow: Allow::Always,
        }));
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
        turn.handle(DriverEvent::Ask(Ask {
            id: AskId::next(),
            tool_id: Some("toolu_sub_2".into()),
            agent: None,
            tool: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "pwd"}),
            files: vec![],
            moves_to: vec![],
            details: vec![],
            description: None,
            reason: None,
            allow: Allow::Always,
        }));
        turn.handle(DriverEvent::Agent(AgentLine::ToolUse(Box::new(
            SubagentToolUseLine {
                parent_tool_use_id: "toolu_agent_1".into(),
                tool_use_id: "toolu_sub_2".into(),
                name: "Bash".into(),
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "pwd"}),
                model: None,
                agent_id: None,
                subagent_type: None,
                task_description: None,
            },
        ))));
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

        // Both calls are in the agent's own chat, with their requests and the answers.
        let agent = (app.perms.pending().iter())
            .find_map(|r| r.agent_id)
            .unwrap();
        let asked = |app: &App| -> Vec<_> {
            let run = crate::features::agents::nodes(app, agent)
                .unwrap()
                .remove(1);
            (run.content.tools.iter())
                .map(|t| t.permission.as_ref().map(|p| p.outcome))
                .collect()
        };
        assert_eq!(asked(&app), [Some(PermissionOutcome::Pending); 2]);
        turn.apply_permission(PermUpdate {
            tool_use_id: "toolu_sub_1".into(),
            outcome: PermissionOutcome::Allowed,
            resolved_at: now_ms(),
            message: None,
        });
        assert_eq!(asked(&app)[0], Some(PermissionOutcome::Allowed));

        // Case 3: Any unmatched early entry is dropped at turn end by `settle_permissions`.
        turn.early.insert("toolu_orphan".into(), (100, None));
        turn.settle_permissions("turn ended");
        assert!(turn.early.is_empty());
    }

    fn prompt() -> Prompt {
        Prompt {
            text: "hi".into(),
            attachments: vec![],
        }
    }

    fn completed(context_follows: bool) -> DriverEvent {
        DriverEvent::TurnEnd(TurnEnd {
            end: End::Completed,
            text: "done".into(),
            session_id: None,
            usage: serde_json::Value::Null,
            denied: 0,
            cost_turn: None,
            cost_session: None,
            context_follows,
        })
    }

    fn bash_ask() -> DriverEvent {
        DriverEvent::Ask(Ask {
            id: AskId::next(),
            tool_id: Some("t1".into()),
            agent: None,
            tool: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "ls"}),
            files: vec![],
            moves_to: vec![],
            details: vec![],
            description: None,
            reason: None,
            allow: Allow::Always,
        })
    }

    /// As the pool gives it back.
    fn parked(turn: &Turn, session: script::ScriptSession) -> Live {
        Live {
            session: AnySession::Script(session),
            running: Running::new(&turn.app, turn.project_id),
            agents: TurnAgents::new(1, 1),
            asks: Asks::new(&turn.app),
            woken: None,
        }
    }

    /// A session that calls a tool, asks for it, and then says `last` when told to.
    fn asking() -> (script::ScriptSession, script::Script) {
        asking_with(bash_ask())
    }

    fn asking_with(ask: DriverEvent) -> (script::ScriptSession, script::Script) {
        let (session, script) = script::session(1);
        script.says.send(bash_call()).unwrap();
        script.says.send(ask).unwrap();
        (session, script)
    }

    /// The call that [`bash_ask`] is about.
    fn bash_call() -> DriverEvent {
        DriverEvent::ToolStart(ToolStart {
            id: "t1".into(),
            name: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "ls"}),
        })
    }

    #[tokio::test]
    async fn only_the_bridge_answers_an_ask_and_its_outcome_is_on_the_node_first() {
        for by_rule in [false, true] {
            let (_dir, app, mut turn) = new_turn();
            let (session, mut script) = asking();
            if by_rule {
                (app.store)
                    .add_allow_rule(
                        turn.project_id,
                        Driver::Claude,
                        "Bash",
                        ToolKind::Command,
                        1,
                    )
                    .unwrap();
            }
            let node_id = turn.node.id;
            let user = async {
                if !by_rule {
                    while app.perms.pending().is_empty() {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                    assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
                    assert!(script.stdin.try_recv().is_err(), "nobody has answered yet");
                    let id = app.perms.pending()[0].request_id.clone();
                    permissions::respond(&app, &id, Decision::Allow, None, None).unwrap();
                } else {
                    assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
                }
                let said = script.stdin.recv().await;
                assert_eq!(said.as_deref(), Some("Allow { input: None }"));
                let node = app.store.get_node(node_id).unwrap().unwrap();
                let outcome = node.content.tools[0].permission.as_ref().unwrap().outcome;
                assert_eq!(outcome, PermissionOutcome::Allowed);
                script.says.send(completed(false)).unwrap();
            };
            let (idle, prompt) = (parked(&turn, session), prompt());
            tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
            assert_eq!(turn.node.status, NodeStatus::Done);
        }
    }

    /// The driver finds out after the turn that its yes did not get there: the idle session still
    /// says it, and the stored reply is corrected.
    #[tokio::test]
    async fn a_yes_that_was_not_said_is_corrected_after_the_turn_too() {
        let (_dir, app, mut turn) = new_turn();
        let bash = bash_ask();
        let DriverEvent::Ask(Ask { id: ask, .. }) = bash else {
            unreachable!()
        };
        let (session, script) = asking_with(bash);
        let node_id = turn.node.id;
        let outcome = || {
            let node = app.store.get_node(node_id).unwrap().unwrap();
            (node.content.tools.first()?.permission.as_ref()).map(|p| p.outcome)
        };
        let user = async {
            while app.perms.pending().is_empty() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            let id = app.perms.pending()[0].request_id.clone();
            permissions::respond(&app, &id, Decision::Allow, None, None).unwrap();
            while outcome() != Some(PermissionOutcome::Allowed) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            script.says.send(completed(false)).unwrap();
        };
        let (idle, prompt) = (parked(&turn, session), prompt());
        tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
        assert_eq!(app.live.list().len(), 1);
        let (told_no, why) = (true, "why".into());
        let late = DriverEvent::YesNotSaid { ask, told_no, why };
        script.says.send(late).unwrap();
        while outcome() != Some(PermissionOutcome::Denied) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let decided = permissions::inbox(&app, 0).unwrap().decided;
        assert_eq!(decided.len(), 1);
        assert_eq!(decided[0].outcome, PermissionOutcome::Denied);
    }

    fn deny_and_stop(app: &App) {
        let stop = serde_json::json!("stop");
        (app.store)
            .set_setting("global", permissions::ON_TIMEOUT_KEY, &stop)
            .unwrap();
    }

    /// The id for clients of the one request that is open, once it is.
    async fn open_request(app: &App) -> String {
        while app.perms.pending().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        app.perms.pending()[0].request_id.clone()
    }

    /// The turn that asked is stopped, and its CLI gets no answer to act on. But a Stop ends every agent,
    /// and nobody clicked one: while one works, the request is denied and the turn goes on.
    #[tokio::test]
    async fn deny_and_stop_stops_the_turn_only_while_no_agent_works() {
        for agent in ["none", "in the turn", "known to the driver", "of ours"] {
            let (_dir, app, mut turn) = new_turn();
            deny_and_stop(&app);
            let slot = app.claim_turn(Some(turn.window_head), 1).unwrap();
            slot.starts_agents(turn.node.id);
            let _ours = (agent == "of ours").then(|| app.claim_agent(turn.node.id, 1).unwrap());
            turn.cancel = slot.cancel.clone();
            turn.slot = Some(slot);
            let (mut session, mut script) = script::session(1);
            session.deaf_while_it_asks = false;
            session.agents_open = agent == "known to the driver";
            script.says.send(started("a shell is no agent")).unwrap();
            if agent == "in the turn" {
                let task = ToolStart {
                    id: "toolu_agent".into(),
                    name: "Agent".into(),
                    kind: ToolKind::Agent,
                    input: serde_json::json!({"description": "d", "prompt": "p"}),
                };
                script.says.send(DriverEvent::ToolStart(task)).unwrap();
            }
            script.says.send(bash_call()).unwrap();
            script.says.send(bash_ask()).unwrap();
            let user = async {
                permissions::on_timeout_expired(&app, &open_request(&app).await);
                assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
                let (heard, end) = match agent {
                    "none" => ("interrupt", ended(End::Interrupted)),
                    _ => ("Deny(TimedOut)", completed(false)),
                };
                assert_eq!(script.stdin.recv().await.as_deref(), Some(heard), "{agent}");
                script.says.send(end).unwrap();
            };
            let (idle, prompt) = (parked(&turn, session), prompt());
            tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
            let tool = turn.node.content.tools.iter().find(|t| t.id == "t1");
            let outcome = tool.unwrap().permission.as_ref().unwrap().outcome;
            assert_eq!(outcome, PermissionOutcome::TimedOut);
            let status = match agent {
                "none" => NodeStatus::Error,
                _ => NodeStatus::Done,
            };
            assert_eq!(turn.node.status, status, "{agent}");
            assert_eq!(app.live.list().len(), 1);
            assert!(script.stdin.is_empty(), "nothing more");
        }
    }

    /// The process has the folder's files from before the answer, though the reply began after it (a turn
    /// that the CLI started by itself).
    #[tokio::test]
    async fn a_process_from_before_an_answer_about_the_folder_takes_no_next_turn() {
        for answered in [false, true] {
            let (_dir, app, mut turn) = new_turn();
            if answered {
                let yes = clerse_protocol::FolderChoice::Yes;
                folder::answer(&app, turn.project_id, Driver::Claude, yes, None).unwrap();
                turn.node.created_at = crate::data::store::now_ms() + 1000;
            }
            let (session, script) = script::session(1);
            script.says.send(completed(false)).unwrap();
            let idle = Some(parked(&turn, session));
            turn.run_once(idle, &Origin::New, &prompt()).await;
            assert_eq!(turn.node.status, NodeStatus::Done);
            assert_eq!(app.live.list().is_empty(), answered);
        }
    }

    /// The user deletes the branch between the look for a place and the storing.
    #[tokio::test]
    async fn a_turn_of_the_clis_own_is_not_stored_in_a_branch_that_was_deleted_meanwhile() {
        let (_dir, app, turn) = new_turn();
        let (session, script) = script::session(1);
        let live = parked(&turn, session);
        let insert = |parent, role| {
            let (done, empty) = (NodeStatus::Done, NodeContent::default());
            let node = (app.store).insert_node(turn.project_id, Some(parent), role, done, empty);
            node.unwrap().id
        };
        let message = insert(turn.node.id, Role::User);
        let whose = Parked {
            tip: insert(message, Role::Assistant),
            project_id: turn.project_id,
            chat_root: turn.chat_root,
            setup: turn.setup.clone(),
        };
        let place = own_place(&app, &whose, true).ok().expect("a branch");
        let deleted = crate::features::chat::delete_branch(&app, message).await;
        deleted.expect("it sees no turn there");
        let lost = start_own_turn(&app, whose, place, &Woke::Unknown, live);
        let (_, live) = lost.expect_err("its place is gone");
        assert!(script.open());
        drop(live);
        assert!(!script.open());
        assert_eq!(app.store.subtree(message).unwrap().len(), 2);
    }

    /// Asked by an agent that nobody here knows, so its card goes with the turn. It may work on all the
    /// same, and wait.
    #[tokio::test]
    async fn a_request_that_goes_with_the_turn_is_refused() {
        let (_dir, app, mut turn) = new_turn();
        let DriverEvent::Ask(ask) = bash_ask() else {
            unreachable!()
        };
        let agent = Some("x".into());
        let (session, mut script) = asking_with(DriverEvent::Ask(Ask { agent, ..ask }));
        script.says.send(completed(false)).unwrap();
        let idle = Some(parked(&turn, session));
        turn.run_once(idle, &Origin::New, &prompt()).await;
        assert!(app.perms.pending().is_empty());
        assert_eq!(app.live.list().len(), 1);
        assert_eq!(script.stdin.try_recv().as_deref(), Ok("hi"));
        let no = script.stdin.try_recv().expect("it hears a no");
        assert!(no.starts_with("refused"), "{no}");
    }

    /// The yes is on the call when the driver finds out that the CLI never heard it, and the user
    /// presses Stop just then.
    #[tokio::test]
    async fn a_yes_that_was_not_said_is_corrected_though_the_session_is_killed() {
        let (_dir, app, mut turn) = new_turn();
        let bash = bash_ask();
        let DriverEvent::Ask(Ask { id: ask, .. }) = bash else {
            unreachable!()
        };
        let (session, mut script) = asking_with(bash);
        let cancel = turn.cancel.clone();
        let user = async {
            let id = open_request(&app).await;
            permissions::respond(&app, &id, Decision::Allow, None, None).unwrap();
            assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
            assert!(script.stdin.recv().await.unwrap().starts_with("Allow"));
            // So that a Stop has to kill it.
            script.says.send(bash_ask()).unwrap();
            open_request(&app).await;
            let (told_no, why) = (false, "why".into());
            let late = DriverEvent::YesNotSaid { ask, told_no, why };
            script.says.send(late).unwrap();
            cancel.notify_one();
        };
        let (idle, prompt) = (parked(&turn, session), prompt());
        tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
        assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
        let decided = permissions::inbox(&app, 0).unwrap().decided;
        assert!(decided.is_empty(), "no yes was heard: {decided:?}");
    }

    #[tokio::test]
    async fn a_session_that_ends_in_a_turn_fails_it_in_the_drivers_words() {
        let (_dir, app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        script.says.send(DriverEvent::Text("half".into())).unwrap();
        drop(script.says);
        let idle = Some(parked(&turn, session));
        turn.run_once(idle, &Origin::New, &prompt()).await;
        let node = app.store.get_node(turn.node.id).unwrap().unwrap();
        assert_eq!(node.status, NodeStatus::Error);
        assert_eq!(node.content.end, Some(EndReason::Crashed));
        assert_eq!(node.content.error.as_deref(), Some("the script is over"));
        assert_eq!(node.content.text, "half", "what it said is kept");
    }

    /// A stopped reply has no resume point: only its process knows the chat, and here that ends just
    /// before the next message.
    #[tokio::test]
    async fn a_new_session_hears_the_history_when_the_one_of_a_stopped_reply_is_gone() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, app, mut turn) = new_turn();
        let (bin, heard) = (dir.path().join("claude.sh"), dir.path().join("heard"));
        let result = r#"{"type":"result","subtype":"success","is_error":false,"result":"x","session_id":"s"}"#;
        let cli = format!(
            "#!/bin/sh\nread -r line\nprintf '%s' \"$line\" > '{}'\necho '{result}'\n",
            heard.display()
        );
        std::fs::write(&bin, cli).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        (turn.setup.cli.bin, turn.setup.cwd) = (bin, dir.path().into());
        // Of a folder that is no workspace nobody could have said yes to its settings.
        let folder = dir.path().to_str().unwrap();
        app.store.add_project(folder, "of this test").unwrap();

        let (session, script) = script::session(1);
        drop(script.stdin); // it takes no message any more
        let whose = Parked {
            tip: 7,
            project_id: turn.project_id,
            chat_root: turn.chat_root,
            setup: turn.setup.clone(),
        };
        pool::park(&app, whose, parked(&turn, session));
        turn.reuse = Some(Reuse {
            tip: 7,
            stopped: Some(("go on".into(), Some(0.5))),
        });
        let id = turn.node.id;
        let replayed = Some(clerse_protocol::Replayed { left_out: 2 });
        turn.node.content.replayed = replayed;
        let prompt = Prompt {
            text: "all that was said, and: go on".into(),
            attachments: vec![],
        };
        turn.run(Origin::New, prompt).await;
        let heard = std::fs::read_to_string(heard).unwrap();
        assert!(heard.contains("all that was said, and: go on"), "{heard}");
        let node = app.store.get_node(id).unwrap().unwrap();
        assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
        assert!(node.content.resume_fallback, "and the reply says so");
        assert_eq!(node.content.replayed, replayed);
    }

    /// The disk is full: the reply ends with the reason, in the middle or with its last word, and
    /// is written once there is room.
    #[tokio::test]
    async fn a_reply_that_cannot_be_saved_ends_with_the_reason() {
        for at_the_end in [false, true] {
            let (dir, app, mut turn) = new_turn();
            let mut events = app.events.subscribe();
            let (session, script) = script::session(1);
            let long = "x".repeat(20_000);
            script.says.send(DriverEvent::Text(long.clone())).unwrap();
            let next = if at_the_end {
                completed(true)
            } else {
                DriverEvent::BlockEnd
            };
            script.says.send(next).unwrap();
            app.store.fill_disk(true);
            let (idle, prompt) = (Some(parked(&turn, session)), prompt());
            turn.run_once(idle, &Origin::New, &prompt).await;

            assert!(!script.open(), "its process does not go on");
            let id = turn.node.id;
            let node = app.store.get_node(id).unwrap().unwrap();
            assert_eq!(node.status, NodeStatus::Error);
            assert_eq!(node.content.end, Some(EndReason::NotSaved));
            assert_eq!(node.content.text, long);
            let why = node.content.error.unwrap();
            assert!(why.contains("is full"), "{why}");
            assert!(why.contains(&*dir.path().to_string_lossy()), "{why}");
            assert_eq!(app.store.running_since(turn.project_id).unwrap(), None);
            let told = std::iter::from_fn(|| events.try_recv().ok())
                .any(|(_, e)| matches!(&*e, Event::Error { message, .. } if *message == why));
            assert!(told);

            // Any later save takes it along.
            app.store.fill_disk(false);
            let other = app.store.get_node(turn.chat_root).unwrap().unwrap();
            app.store.save_node(&other).unwrap();
            assert_eq!(app.store.unsaved(id), None);
            let node = app.store.get_node(id).unwrap().unwrap();
            assert_eq!(node.status, NodeStatus::Error);
            assert_eq!(node.content.text, long);
        }
    }

    /// Runs a turn in `session` that is stopped once the CLI has said "half", and then goes on as
    /// `cli` does.
    async fn stopped(
        turn: &mut Turn,
        session: script::ScriptSession,
        mut script: script::Script,
        cli: impl AsyncFnOnce(&mut script::Script),
    ) -> script::Script {
        script.says.send(DriverEvent::Text("half".into())).unwrap();
        let cancel = turn.cancel.clone();
        let user = async {
            assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
            tokio::time::sleep(Duration::from_millis(5)).await; // so that "half" is read
            cancel.notify_one();
            assert_eq!(script.stdin.recv().await.as_deref(), Some("interrupt"));
            cli(&mut script).await;
        };
        let (idle, prompt) = (Some(parked(turn, session)), prompt());
        tokio::join!(turn.run_once(idle, &Origin::New, &prompt), user);
        script
    }

    #[tokio::test]
    async fn a_call_that_a_stop_cuts_off_is_stored_as_stopped() {
        let (_dir, app, mut turn) = new_turn();
        let mut events = app.events.subscribe();
        let (session, script) = script::session(1);
        stopped(&mut turn, session, script, async |cli| {
            let start = ToolStart {
                id: "t".into(),
                name: "Bash".into(),
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "sleep 60"}),
            };
            let end = ToolEnd {
                id: "t".into(),
                output: String::new(),
                is_error: true,
                stopped: Some(ToolStop::DuringRun),
                files: vec![],
            };
            cli.says.send(DriverEvent::ToolStart(start)).unwrap();
            cli.says.send(DriverEvent::ToolEnd(end)).unwrap();
            cli.says.send(ended(End::Interrupted)).unwrap();
        })
        .await;
        let stored = app.store.get_node(turn.node.id).unwrap().unwrap();
        assert_eq!(stored.content.tools[0].stopped, Some(ToolStop::DuringRun));
        let told = std::iter::from_fn(|| events.try_recv().ok()).any(|(_, e)| {
            let during = Some(ToolStop::DuringRun);
            matches!(&*e, Event::ToolResult { stopped, .. } if *stopped == during)
        });
        assert!(told);
    }

    fn ended(end: End) -> DriverEvent {
        let DriverEvent::TurnEnd(t) = completed(false) else {
            unreachable!()
        };
        DriverEvent::TurnEnd(TurnEnd {
            end,
            cost_turn: Some(0.25),
            ..t
        })
    }

    #[tokio::test]
    async fn a_stop_lets_the_cli_end_the_turn_and_keeps_what_it_said_and_cost() {
        let (_dir, app, mut turn) = new_turn();
        let mut events = app.events.subscribe();
        let (session, script) = script::session(1);
        stopped(&mut turn, session, script, async |cli| {
            cli.says
                .send(DriverEvent::Text(" and more".into()))
                .unwrap();
            cli.says.send(ended(End::Interrupted)).unwrap();
        })
        .await;
        let c = &turn.node.content;
        assert_eq!(c.end, Some(EndReason::Cancelled));
        assert_eq!(c.error.as_deref(), Some("cancelled"));
        assert_eq!((c.text.as_str(), c.cost_usd), ("half and more", Some(0.25)));
        assert_eq!(turn.node.status, NodeStatus::Error);
        // To the clients it is the same as a turn that was killed.
        let mut said = vec![];
        while let Ok((_, ev)) = events.try_recv() {
            match &*ev {
                Event::Error { reason, .. } => said.push(*reason),
                Event::Result { .. } => panic!("a stopped turn has no result"),
                _ => {}
            }
        }
        assert_eq!(said, [Some(EndReason::Cancelled)]);
    }

    #[tokio::test]
    async fn a_cli_that_does_not_react_to_a_stop_is_killed() {
        let (_dir, _app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        let script = stopped(&mut turn, session, script, async |_| {}).await;
        assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
        assert_eq!(turn.node.content.text, "half");
        assert!(!script.open());
    }

    #[tokio::test]
    async fn however_a_turn_ends_after_a_stop_it_was_stopped_unless_the_reply_was_complete() {
        let failed = End::Failed {
            reason: EndReason::Overloaded,
            api_status: Some(529),
            message: "overloaded".into(),
        };
        for (end, reason) in [
            (failed, EndReason::Cancelled),
            (End::SessionGone, EndReason::Cancelled),
            (End::Completed, EndReason::Completed),
        ] {
            let (_dir, _app, mut turn) = new_turn();
            turn.retry = Some(Retry::Text(Told {
                text: "again".into(),
                replayed: None,
            }));
            let (session, script) = script::session(1);
            stopped(&mut turn, session, script, async |cli| {
                cli.says.send(ended(end)).unwrap();
            })
            .await;
            assert_eq!(turn.node.content.end, Some(reason));
            assert!(!turn.resume_miss, "a stopped message is not sent again");
        }
    }

    #[tokio::test]
    async fn a_turn_that_is_being_stopped_asks_nobody() {
        let (_dir, app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        let mut script = stopped(&mut turn, session, script, async |cli| {
            cli.says.send(bash_ask()).unwrap();
            cli.says.send(ended(End::Interrupted)).unwrap();
        })
        .await;
        assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
        assert!(app.perms.pending().is_empty());
        assert!(script.open(), "what it runs in the background goes on");
        assert!(script.stdin.try_recv().is_err(), "no answer was written");
    }

    #[tokio::test]
    async fn a_stop_with_an_open_ask_ends_the_session_and_answers_nothing() {
        let (_dir, app, mut turn) = new_turn();
        let (session, mut script) = script::session(1);
        script.says.send(bash_ask()).unwrap();
        let cancel = turn.cancel.clone();
        let stop = async {
            while app.perms.pending().is_empty() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            cancel.notify_one();
        };
        let idle = Some(parked(&turn, session));
        let prompt = prompt();
        tokio::join!(turn.run_once(idle, &Origin::New, &prompt), stop);
        assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
        assert!(app.perms.pending().is_empty());
        assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
        assert_eq!(script.stdin.recv().await, None, "no answer was written");
    }

    #[tokio::test]
    async fn a_finished_session_is_parked_unless_it_starts_a_turn_of_its_own() {
        for woken in [false, true] {
            let (_dir, app, mut turn) = new_turn();
            let (session, script) = script::session(1);
            script.says.send(completed(true)).unwrap();
            let last = if woken {
                DriverEvent::SelfTurn
            } else {
                DriverEvent::Context(None)
            };
            script.says.send(last).unwrap();
            let idle = Some(parked(&turn, session));
            turn.run_once(idle, &Origin::New, &prompt()).await;
            assert_eq!(turn.node.status, NodeStatus::Done, "{woken}");
            assert_eq!(app.live.list().is_empty(), woken);
            assert_eq!(script.open(), !woken);
        }
    }

    /// The user presses Stop twice as the last words come: both reach a reply that is complete.
    #[tokio::test]
    async fn a_stop_that_lands_after_the_result_does_not_turn_a_done_turn_into_cancelled() {
        for context_follows in [false, true] {
            let (_dir, app, mut turn) = new_turn();
            let (session, script) = script::session(1);
            script.says.send(started("b1")).unwrap();
            let cancel = turn.cancel.clone();
            let script = stopped(&mut turn, session, script, async |cli| {
                cancel.notify_one();
                cli.says.send(completed(context_follows)).unwrap();
                cli.says.send(DriverEvent::Context(None)).unwrap();
            })
            .await;
            assert_eq!(turn.node.status, NodeStatus::Done);
            assert_eq!(turn.node.content.end, Some(EndReason::Completed));
            assert_eq!(app.live.list().len(), 1, "it can take the next message");
            assert!(script.open(), "and what it runs goes on");
            assert_eq!(app.shells.count(), 1);
        }
    }

    /// The session of a deleted branch goes on while something runs in it, and can say what a turn of
    /// its own has cost, or that it never heard a yes.
    #[tokio::test]
    async fn what_comes_late_for_a_deleted_reply_is_saved_and_brings_it_back_in_no_client() {
        let (_dir, app, mut turn) = new_turn();
        turn.handle(bash_call());
        turn.handle(bash_ask());
        turn.node.content.cost_usd = Some(1.0);
        turn.save();
        let (id, message) = (turn.node.id, turn.chat_root);
        assert!(app.store.soft_delete_node(message).unwrap());
        let mut events = app.events.subscribe();
        let mut updated = || {
            std::iter::from_fn(|| events.try_recv().ok())
                .any(|(_, e)| matches!(&*e, Event::NodeUpdated { node } if node.id == id))
        };
        let no = PermUpdate {
            tool_use_id: "t1".into(),
            outcome: PermissionOutcome::Denied,
            resolved_at: now_ms(),
            message: None,
        };
        add_own_turn(&app, id, Some(0.5));
        reply::answer_late(&app, id, &no);
        assert!(!updated());
        let c = app.store.get_node(id).unwrap().unwrap().content;
        let outcome = c.tools[0].permission.as_ref().unwrap().outcome;
        assert_eq!(
            (c.cost_usd, outcome),
            (Some(1.5), PermissionOutcome::Denied)
        );

        assert!(app.store.restore_node(message).unwrap());
        add_own_turn(&app, id, Some(0.5));
        assert!(updated());
    }

    #[tokio::test]
    async fn a_stopped_session_is_kept_if_it_had_begun_or_something_runs_in_it() {
        for (begun, shell) in [(true, false), (false, true), (false, false)] {
            let (_dir, app, mut turn) = new_turn();
            let (session, mut script) = script::session(1);
            if begun {
                script.says.send(DriverEvent::Text("half".into())).unwrap();
            }
            if shell {
                script.says.send(started("b1")).unwrap();
            }
            let idle = Some(parked(&turn, session));
            let (cancel, prompt) = (turn.cancel.clone(), prompt());
            let user = async {
                script.stdin.recv().await;
                tokio::time::sleep(Duration::from_millis(5)).await; // so that it is read
                cancel.notify_one();
                script.stdin.recv().await;
                script.says.send(ended(End::Interrupted)).unwrap();
            };
            tokio::join!(turn.run_once(idle, &Origin::New, &prompt), user);
            assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
            assert_eq!(app.live.list().len(), usize::from(begun || shell));
            assert_eq!(script.open(), begun || shell);
            assert_eq!(app.shells.count(), u32::from(shell));
        }
    }

    fn started(task: &str) -> DriverEvent {
        DriverEvent::Background(BackgroundLine::Started {
            task: task.into(),
            shell: Some(("toolu_1".into(), "Wait".into())),
        })
    }

    /// Nobody goes on in its session, and that can be one of many in a process that lives on.
    #[tokio::test]
    async fn what_a_failed_turn_left_running_is_ended_or_stays_a_shell() {
        let task = || "b1".to_owned();
        let ends = BackgroundLine::Ended {
            task: task(),
            status: ShellStatus::Stopped,
            exit_code: None,
            output: None,
        };
        let stays = BackgroundLine::NotEnded {
            task: task(),
            why: "it may still run".into(),
        };
        for (line, status) in [(ends, ShellStatus::Stopped), (stays, ShellStatus::Running)] {
            let runs = status == ShellStatus::Running;
            let (_dir, app, mut turn) = new_turn();
            let (session, script) = script::session(1);
            let idle = Some(parked(&turn, session.leaving(line, !runs)));
            script.says.send(started("b1")).unwrap();
            let failed = End::Failed {
                reason: EndReason::CliError,
                api_status: None,
                message: "no".into(),
            };
            script.says.send(ended(failed)).unwrap();
            turn.run_once(idle, &Origin::New, &prompt()).await;
            assert_eq!(turn.node.status, NodeStatus::Error);
            let shells = app.store.shells(turn.chat_root).unwrap();
            let is: Vec<_> = shells.iter().map(|s| s.status).collect();
            assert_eq!(is, [status]);
            assert_eq!(script.open(), runs);
            assert_eq!(app.live.list().len(), usize::from(runs));
            assert_eq!(app.shells.count(), u32::from(runs), "it can be stopped");
        }
    }

    /// The CLI has only the model's words for it. The command is in the agent's own chat.
    #[tokio::test]
    async fn the_shell_of_a_subagent_shows_its_command() {
        let (_dir, app, mut turn) = new_turn();
        turn.handle(DriverEvent::ToolStart(ToolStart {
            id: "toolu_agent".into(),
            name: "Agent".into(),
            kind: ToolKind::Agent,
            input: serde_json::json!({"description": "d", "prompt": "p"}),
        }));
        turn.handle(DriverEvent::Agent(AgentLine::ToolUse(Box::new(
            SubagentToolUseLine {
                parent_tool_use_id: "toolu_agent".into(),
                tool_use_id: "toolu_1".into(),
                name: "Bash".into(),
                kind: ToolKind::Command,
                input: serde_json::json!({"command": "rm -r build", "description": "Wait"}),
                model: None,
                agent_id: None,
                subagent_type: None,
                task_description: None,
            },
        ))));
        turn.handle(started("b1"));
        let shells = app.store.shells(turn.chat_root).unwrap();
        let is: Vec<_> = (shells.iter())
            .map(|s| (&s.command[..], &s.title[..]))
            .collect();
        assert_eq!(is, [("rm -r build", "Wait")]);
    }

    #[tokio::test]
    async fn a_shell_that_ends_in_its_own_turn_was_waited_for_and_can_be_told_there() {
        let (_dir, app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        script.says.send(started("b1")).unwrap();
        for said in [
            BackgroundLine::Ended {
                task: "b1".into(),
                status: ShellStatus::Failed,
                exit_code: Some(3),
                output: None,
            },
            BackgroundLine::Told { task: "b1".into() },
        ] {
            script.says.send(DriverEvent::Background(said)).unwrap();
        }
        script
            .says
            .send(DriverEvent::OwnTurn { cost: Some(0.5) })
            .unwrap();
        script.says.send(completed(false)).unwrap();
        let idle = Some(parked(&turn, session));
        turn.run_once(idle, &Origin::New, &prompt()).await;
        let shells = app.store.shells(turn.chat_root).unwrap();
        assert_eq!(shells.len(), 1);
        let s = &shells[0];
        assert_eq!((s.status, s.exit_code), (ShellStatus::Failed, Some(3)));
        assert!(s.waited && s.told);
        assert_eq!(s.parent_node_id, turn.node.id);
        assert_eq!(app.shells.count(), 0);
    }
}
