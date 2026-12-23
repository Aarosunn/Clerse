use crate::control::paths;
use crate::control::permissions::{Asks, PermUpdate};
use crate::drivers::event::{DriverEvent, End, TurnEnd, Woke};
use crate::drivers::{self, AnySession, Gone, NotOpen, Origin, Prompt, Setup, Stop};
use crate::execution::held::SILENT_FOR;
use crate::execution::history::{Retry, Told};
use crate::execution::pool::{self, Live, Parked};
use crate::execution::reply;
use crate::features::agents::TurnAgents;
use crate::features::attachments::check_attachments;
use crate::features::plan::PlanNote;
use crate::features::shells::Running;
use crate::features::spawned::{Calls, Spawned};
use crate::features::{changed, folder, reports, views};
use crate::{App, TurnSlot};
use clerse_protocol::{
    AgentStatus, AttachmentId, AttachmentKind, EndReason, Event, LeftOutView, Node, NodeId,
    NodeStatus, PermissionMode, ProjectId, ViewId,
};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::time::Instant;

mod asks;
mod end;
mod events;

/// `reported`: the CLI's own figure for the turn; else what the session's `total` grew by. `None`
/// is unknown, never 0 (ADR 0009).
pub(crate) fn per_turn_cost(
    reported: Option<f64>,
    total: Option<f64>,
    base: Option<f64>,
) -> Option<f64> {
    reported.or_else(|| Some(total? - base?).filter(|c| *c >= 0.0))
}

/// Takes a Stop that was asked for and not seen yet, without waiting.
pub(crate) fn stop_pending(cancel: &Notify) -> bool {
    let stop = std::pin::pin!(cancel.notified());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    stop.poll(&mut cx).is_ready()
}

/// The CLI has the message before reply `n`.
pub(in crate::execution) fn has_begun(n: &Node) -> bool {
    let c = &n.content;
    n.claude_session_id.is_some()
        && !(c.text.is_empty() && c.thinking.is_empty() && c.tools.is_empty())
}

/// The cost of a turn the CLI started by itself goes to the last reply of its session.
pub(crate) fn add_own_turn(app: &App, node: NodeId, cost: Option<f64>) {
    let Some(cost) = cost.filter(|c| *c > 0.0) else {
        return;
    };
    reply::change_late(app, node, |n| {
        let all = n.content.cost_usd.as_mut();
        all.map(|c| *c += cost).is_some()
    });
}

pub(in crate::execution) struct Reuse {
    pub(in crate::execution) tip: NodeId,
    /// That reply was stopped: the text for that session alone, and what it has cost so far.
    pub(in crate::execution) stopped: Option<(String, Option<f64>)>,
}

pub(in crate::execution) struct Turn {
    pub(in crate::execution) cost_base: Option<f64>,
    /// Given back if the CLI never starts the turn ([`Turn::return_plan_note`]).
    pub(in crate::execution) plan_note: Option<(AttachmentId, PlanNote)>,
    /// `mode` is the one in its purpose.
    pub(in crate::execution) setup: Setup,
    pub(in crate::execution) mode: PermissionMode,
    pub(in crate::execution) reuse: Option<Reuse>,
    pub(in crate::execution) own_cost: f64,
    /// Until the process is parked or killed: `pool::Pool::take_wait` waits for it.
    pub(in crate::execution) settling: Option<pool::Settling>,
    /// The node's resume point, once its turn is completed.
    pub(in crate::execution) resume_at: Option<String>,
    pub(in crate::execution) app: Arc<App>,
    pub(in crate::execution) project_id: ProjectId,
    pub(in crate::execution) chat_root: NodeId,
    pub(in crate::execution) node: Node,
    /// Dropped at the turn's end, not the process's: a client that reacts to `Result` must not be
    /// `busy`.
    pub(in crate::execution) slot: Option<TurnSlot>,
    pub(in crate::execution) cancel: Arc<Notify>,
    pub(in crate::execution) asks: Asks,
    /// Set when the turn is over: how long its process still waits for the context answer.
    pub(in crate::execution) ctx_deadline: Option<Instant>,
    /// What a new session is sent if the one it goes on from is gone.
    pub(in crate::execution) retry: Option<Retry>,
    pub(in crate::execution) resume_miss: bool,
    /// Requests that came before their `tool_use`, by its id: (requested_at, answer).
    pub(in crate::execution) early: HashMap<String, (i64, Option<PermUpdate>)>,
    /// Those still at work in its session too, with their own chats.
    pub(in crate::execution) agents: TurnAgents,
    pub(in crate::execution) running: Running,
    pub(in crate::execution) calls: Option<Arc<Calls>>,
    pub(in crate::execution) spawned: Option<Spawned>,
    pub(in crate::execution) changes: Option<changed::Watch>,
    pub(in crate::execution) found: Option<changed::Found>,
}

enum Then {
    /// Reads on.
    Read,
    /// The turn is over; the process still says something about it.
    Settle,
    /// The turn is over, and nothing more is expected.
    Leave,
    /// The turn is over, and the CLI has started one of its own that must end.
    Woken,
    /// The turn is over, and the CLI has started one of its own that gets its own reply.
    Own(Woke),
}

#[derive(PartialEq)]
enum Left {
    /// The turn is over, and its session can take another.
    Free,
    /// The turn is over, and its session must not go on.
    Spent,
    /// The reply cannot be saved, and why.
    Unsaved(String),
    /// The CLI could not be asked to stop, or did not in time.
    Stopped,
    /// The session ended in the turn.
    Gone,
}

impl Turn {
    /// An agent waits here for the user's answer about the folder's settings (ADR 0032). False: the
    /// turn is over instead.
    async fn folder_answered(&mut self) -> bool {
        let (app, cancel) = (self.app.clone(), self.cancel.clone());
        let mut had_answer = false;
        loop {
            let mut answered = std::pin::pin!(app.folder_answered.notified());
            answered.as_mut().enable();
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

    pub(in crate::execution) async fn run(mut self, origin: Origin, prompt: Prompt) {
        self.run_turn(origin, prompt).await;
        self.tell_changes().await;
    }

    async fn tell_changes(mut self) {
        let (app, node, found) = (self.app.clone(), self.node.id, self.found.take());
        drop(self);
        changed::tell(&app, node, found).await;
    }

    async fn run_turn(&mut self, origin: Origin, mut prompt: Prompt) {
        let waits = self.spawned.as_ref().is_some_and(Spawned::asks_folder);
        if waits && !self.folder_answered().await {
            return;
        }
        let reuse = self.reuse.take();
        let idle = match reuse.as_ref().map(|r| r.tip) {
            Some(tip) => {
                let (cancel, window) = (self.cancel.clone(), self.window_head());
                tokio::select! {
                    s = pool::Pool::take_wait(&self.app, tip, window, &self.setup) => s,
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
            let replayed = self.node.content.replayed.take();
            let text = std::mem::replace(&mut prompt.text, text);
            let was_replayed = replayed.is_some();
            self.retry = Some(Retry::Text(Told { text, replayed }));
            self.cost_base = cost_base;
            if was_replayed {
                self.save();
                self.emit(Event::NodeUpdated {
                    node: self.node.clone(),
                });
            }
        }
        self.changes = changed::Watch::begin(&self.app, &self.setup.cwd);
        self.run_once(idle, &origin, &prompt).await;
        // The session is gone from the CLI's cache: once more, with the history as text.
        if self.resume_miss
            && let Some(retry) = self.retry.take()
        {
            self.resume_miss = false;
            if stop_pending(&self.cancel) {
                self.fail(EndReason::Cancelled, "cancelled".into());
                return;
            }
            let linked = match retry {
                Retry::Text(_) => Some(Default::default()),
                Retry::History { .. } => self.link_again(&mut prompt),
            };
            let told = linked.and_then(|(along, left_out)| {
                let mut told = retry.told(&self.app, along)?;
                if !left_out.is_empty() {
                    told.replayed.get_or_insert_default().views_left_out = left_out;
                }
                Some(told)
            });
            let Some(told) = told else {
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

    /// The linked Views go with `prompt` again. All the Views that it has then, and those left out.
    /// `None`: it is not known which are linked.
    fn link_again(&self, prompt: &mut Prompt) -> Option<(Vec<ViewId>, Vec<LeftOutView>)> {
        let Some(message) = self.node.parent_id else {
            return Some(Default::default());
        };
        let again = views::linked_again(&self.app, message)
            .inspect_err(|e| eprintln!("clerse-daemon: node {message}: {}", e.message))
            .ok()?;
        let (mut along, mut left_out) = (again.brought, again.unread);
        let images = drivers::capabilities(self.setup.cli.driver).images;
        for (view_id, a) in again.linked {
            let fits = match a.kind {
                AttachmentKind::Image if !images => Err("the CLI takes no images".into()),
                _ => {
                    check_attachments(prompt.attachments.iter().chain([&a])).map_err(|e| e.message)
                }
            };
            match fits {
                Ok(_) => {
                    along.push(view_id);
                    prompt.attachments.push(a);
                }
                Err(why) => {
                    eprintln!("clerse-daemon: node {message}: View {view_id} left out: {why}");
                    left_out.push(LeftOutView {
                        view_id,
                        name: a.name,
                    });
                }
            }
        }
        Some((along, left_out))
    }

    pub(in crate::execution) async fn go_on(mut self, live: Live) {
        let session = self.take_over(live);
        self.changes = changed::Watch::begin(&self.app, &self.setup.cwd);
        self.attend(session, "is the CLI's own").await;
        self.tell_changes().await;
    }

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
                session.kill();
                self.ended(&mut session).await;
                let mut over = self.live(session);
                reports::owe(&self.app, &over.session, &over.agents);
                drop(over.session);
                over.agents.settle(&self.app, AgentStatus::Stopped);
                if *origin == Origin::New && self.retry.is_some() {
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
                _ = cancel.notified() => Err(NotOpen::Failed(Gone {
                    reason: EndReason::Cancelled,
                    message: "cancelled".into(),
                })),
                s = AnySession::open(&self.app, &self.setup, origin) => s.map(|mut s| {
                    let _ = s.send(prompt, &self.setup);
                    s
                }),
            },
        };
        match opened {
            Ok(session) if reused => self.attend(session, "continues a live process").await,
            Ok(session) => self.attend(session, "started").await,
            Err(NotOpen::SessionGone(_)) if self.retry.is_some() => self.resume_miss = true,
            Err(not) => {
                let gone = not.into_gone();
                self.fail(gone.reason, gone.message);
            }
        }
    }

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
        // It failed while it was being stopped.
        let mut failed = false;
        let mut woken = None;
        // When the CLI, told of a Stop, must have ended the turn.
        let mut stop_by: Option<Instant> = None;
        let mut heard = Instant::now();
        let left = loop {
            if !finished && let Some(why) = self.app.store.unsaved(self.node.id) {
                break Left::Unsaved(why);
            }
            if let Some(end) = self.left_alone(&session, stop_by.is_some()) {
                self.turn_end(end);
                break Left::Free;
            }
            let waits = self.spawned.as_ref().is_some_and(|a| a.held.waits());
            tokio::select! {
                biased;
                _ = cancel.notified(), if stop_by.is_none() && !finished => {
                    match session.interrupt() {
                        Stop::Asked(limit) => {
                            stop_by = Some(Instant::now() + limit);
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
                decided = self.asks.decided() => {
                    heard = Instant::now();
                    if let Some(u) = decided.update {
                        self.apply_permission(u);
                    }
                    let stops = decided.stop == Some(self.node.id) && self.stops_at_deadline(&session);
                    if let Some(verdict) = decided.verdict.filter(|_| !stops) {
                        session.answer(verdict);
                    }
                }
                _ = tokio::time::sleep_until(heard + SILENT_FOR),
                    if waits && stop_by.is_none() && !self.asks.any_open() =>
                {
                    let base = self.cost_base;
                    let end = self.spawned.as_mut().and_then(|a| a.held.silent(base));
                    self.turn_end(end.expect("it waits"));
                    break Left::Free;
                }
                task = self.running.stop_asked() => session.stop_task(&task),
                _ = tokio::time::sleep_until(self.ctx_deadline.unwrap_or_else(Instant::now)),
                    if self.ctx_deadline.is_some() =>
                {
                    break if failed { Left::Spent } else { Left::Free };
                }
                said = session.next() => {
                    heard = Instant::now();
                    let wakes = matches!(said, Ok(DriverEvent::Woken(_)));
                    self.running.report_due(wakes || session.report_due());
                    let stopping = stop_by.is_some();
                    let mut ev = match said {
                        Ok(ev) => ev,
                        Err(_) if finished => break Left::Spent,
                        Err(_) if stopping => break Left::Stopped,
                        Err(_) => break Left::Gone,
                    };
                    if stopping {
                        match &mut ev {
                            DriverEvent::Ask(_) => continue,
                            DriverEvent::TurnEnd(t)
                                if !matches!(t.end, End::Completed | End::Interrupted) =>
                            {
                                t.end = End::Interrupted;
                                failed = true;
                            }
                            _ => {}
                        }
                    }
                    if let DriverEvent::TurnEnd(end) = ev {
                        let Some(end) = self.held_back(end, &session) else {
                            continue;
                        };
                        ev = DriverEvent::TurnEnd(end);
                    }
                    if let DriverEvent::Ask(ask) = &mut ev {
                        paths::look(&self.app.looking, ask, &self.setup.cwd);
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
        // Before `fail` settles the agents. After a Stop nobody wants what they had to report.
        if !stopped && matches!(left, Left::Gone | Left::Unsaved(_)) {
            reports::owe(&self.app, &session, &self.agents);
        }

        if left == Left::Stopped {
            session.kill();
            self.ended(&mut session).await;
            match session.may_run() {
                Some(why) => self.fail(EndReason::CliError, why.into()),
                None => self.fail(EndReason::Cancelled, "cancelled".into()),
            }
        } else if let Left::Unsaved(why) = left {
            session.kill();
            self.ended(&mut session).await;
            // Another save may have written the reply as one that still runs.
            self.fail(EndReason::NotSaved, why);
        } else if left == Left::Gone {
            let gone = self.ended(&mut session).await;
            self.fail(gone.reason, gone.message);
        } else if left == Left::Free
            && self.spawned.is_none()
            && (self.node.status == NodeStatus::Done
                || (stopped && has_begun(&self.node))
                || (stopped && self.running.busy().is())
                || ((self.agents.any_works() || woken.is_some() || session.agents_open())
                    && !self.resume_miss))
        {
            // A `/clear` may have landed since the slot was free.
            let epoch = (self.window_head()).and_then(|w| self.app.store.window_epoch(w).ok());
            let still_current_epoch = epoch == Some(self.node.content.session_epoch);
            let failed = self.node.status == NodeStatus::Error && !stopped;
            // The process has the folder's files from before the user's answer (ADR 0032).
            let old_files = (session.files_since())
                .is_some_and(|at| folder::answered_since(&self.app, self.project_id, at));
            let id = self.park(session, woken);
            if !still_current_epoch || failed || old_files {
                self.app.live.expire(id);
            }
            // The branch was deleted after its turn was over and before its session was idle, or that
            // cannot be read: without its session the next turn resumes from the store.
            if self.app.store.is_hidden(self.node.id).unwrap_or(true) {
                self.app.live.end_resting(|tip| tip == self.node.id);
            }
        } else {
            for line in session.end_left().await {
                let tools = self.node.content.tools.iter().chain(self.agents.tools());
                self.running.on_line(line, self.node.id, tools, false);
            }
            if session.leaves() {
                self.park(session, None);
            } else {
                let mut live = self.live(session);
                if !stopped {
                    reports::owe(&self.app, &live.session, &live.agents);
                }
                if self.spawned.is_some() {
                    self.app.spawn(live.session.close());
                } else {
                    drop(live.session);
                }
                live.agents.settle(&self.app, AgentStatus::Stopped);
            }
        }
        self.settling = None;
    }

    /// `None`: an agent of ours waits for what its own agents have to report.
    fn held_back(&mut self, end: TurnEnd, session: &AnySession) -> Option<TurnEnd> {
        let Some(agent) = &mut self.spawned else {
            return Some(end);
        };
        let end = agent.held.turn_over(end, session, &mut self.cost_base);
        if end.is_none() {
            agent.answers_later(&self.app, &self.node);
        }
        end
    }

    fn left_alone(&mut self, session: &AnySession, stopped: bool) -> Option<TurnEnd> {
        let held = &mut self.spawned.as_mut()?.held;
        held.left_alone(session, stopped, self.cost_base)
    }

    /// "Deny and stop": not while an agent works, for only the user's own Stop may end those.
    fn stops_at_deadline(&self, session: &AnySession) -> bool {
        let agents = self.spawned.is_some()
            || self.agents.any_runs()
            || session.agents_open()
            || self.app.runs_agents(self.node.id);
        !agents && self.slot.is_some() && self.app.cancel_turn_of(self.node.id)
    }

    /// A `node.restore` can part the reply from the window the turn began in.
    fn window_head(&self) -> Option<NodeId> {
        let known = self.slot.as_ref().and_then(TurnSlot::window);
        known.or_else(|| self.app.store.window_head(self.node.id).ok().flatten())
    }

    /// A yes that the CLI did not hear is still told as such.
    async fn ended(&mut self, session: &mut AnySession) -> Gone {
        loop {
            match session.next().await {
                Ok(DriverEvent::YesNotSaid { ask, told_no, why }) => {
                    self.yes_not_said(ask, told_no, &why);
                }
                Ok(DriverEvent::TurnEnd(end)) if end.unsent => self.not_heard(),
                Ok(_) => {}
                Err(gone) => return gone,
            }
        }
    }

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
        // A Stop that came as the reply ended: nobody has taken it.
        let stopped = stop_pending(&self.cancel);
        pool::park_until(&self.app, whose, live, None, stopped)
    }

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
}

#[cfg(test)]
mod tests;
