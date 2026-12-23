//! One running turn: reads what the CLI says, keeps the assistant node and the clients up to date,
//! and parks or ends the process.

use crate::control::paths;
use crate::control::permissions::{Asks, PermUpdate};
use crate::drivers::event::{DriverEvent, End, Woke};
use crate::drivers::{AnySession, Gone, Origin, Prompt, Setup, Stop};
use crate::execution::history::{Retry, Told};
use crate::execution::pool::{self, Live, Parked};
use crate::execution::reply;
use crate::features::agents::TurnAgents;
use crate::features::attachments::check_attachments;
use crate::features::plan::PlanNote;
use crate::features::shells::Running;
use crate::features::spawned::{Calls, Spawned};
use crate::features::{folder, reports, views};
use crate::{App, TurnSlot};
use clerse_protocol::{
    AgentStatus, AttachmentId, Driver, EndReason, Event, Node, NodeId, NodeStatus, PermissionMode,
    ProjectId, ViewId,
};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::time::Instant;

mod asks;
mod end;
mod events;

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
pub(in crate::execution) fn stop_pending(cancel: &Notify) -> bool {
    let stop = std::pin::pin!(cancel.notified());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    stop.poll(&mut cx).is_ready()
}

/// The reply `n` has said or done something, in a session: the CLI has the message before it.
pub(in crate::execution) fn has_begun(n: &Node) -> bool {
    let c = &n.content;
    n.claude_session_id.is_some()
        && !(c.text.is_empty() && c.thinking.is_empty() && c.tools.is_empty())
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
pub(in crate::execution) struct Reuse {
    pub(in crate::execution) tip: NodeId,
    /// That reply was stopped: what is said there (the turn's own text has the history, for a new
    /// session), and what the session has cost so far.
    pub(in crate::execution) stopped: Option<(String, Option<f64>)>,
}

pub(in crate::execution) struct Turn {
    /// Cumulative session total the resumed session started from; see `per_turn_cost`.
    pub(in crate::execution) cost_base: Option<f64>,
    /// The plan note this turn's message carries, and its attachment: given back if the CLI
    /// never starts the turn ([`Turn::return_plan_note`]).
    pub(in crate::execution) plan_note: Option<(AttachmentId, PlanNote)>,
    /// What the turn runs with; `mode` is the one in its purpose.
    pub(in crate::execution) setup: Setup,
    pub(in crate::execution) mode: PermissionMode,
    /// Where to go on if that session is still there.
    pub(in crate::execution) reuse: Option<Reuse>,
    /// What turns the CLI started by itself in this one cost.
    pub(in crate::execution) own_cost: f64,
    /// Held from the `result` until the process is parked or killed (see `pool::Pool::take_wait`).
    pub(in crate::execution) settling: Option<pool::Settling>,
    /// Where the conversation can be forked: the node's resume point, once its turn is completed.
    pub(in crate::execution) resume_at: Option<String>,
    pub(in crate::execution) app: Arc<App>,
    pub(in crate::execution) project_id: ProjectId,
    /// Root node of the chat this turn belongs to (for per-chat slash commands).
    pub(in crate::execution) chat_root: NodeId,
    /// The assistant node being filled.
    pub(in crate::execution) node: Node,
    /// Dropped at `result` (not process exit) so a client reacting to `Result` isn't told `busy`.
    pub(in crate::execution) slot: Option<TurnSlot>,
    /// Notified by `turn.cancel`.
    pub(in crate::execution) cancel: Arc<Notify>,
    /// This turn's requests, and those of agents that work on from earlier ones.
    pub(in crate::execution) asks: Asks,
    /// Set while the turn is over and its process is kept open for the context answer: when to
    /// give up on it ([`context::answer_wait`]).
    pub(in crate::execution) ctx_deadline: Option<Instant>,
    /// Set when the turn goes on from a session: what is sent once to a new session if that one is
    /// gone.
    pub(in crate::execution) retry: Option<Retry>,
    pub(in crate::execution) resume_miss: bool,
    /// Requests whose `tool_use` has not arrived yet, by `tool_use_id`: (requested_at, answer).
    /// Attached to the tool when it does (the CLI may ask first; parallel calls are unrecorded).
    pub(in crate::execution) early: HashMap<String, (i64, Option<PermUpdate>)>,
    /// The agents this turn started or that still work in its session, and their own chats. A
    /// `can_use_tool` for one of their tools goes on that tool there, so it must not stay parked in
    /// `early`.
    pub(in crate::execution) agents: TurnAgents,
    /// What runs in the background of its session.
    pub(in crate::execution) running: Running,
    /// What the reply calls of the agent tools, while it runs and its CLI has them.
    pub(in crate::execution) calls: Option<Arc<Calls>>,
    /// The turn is an agent's that a chat started: its record.
    pub(in crate::execution) spawned: Option<Spawned>,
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
    /// The reply cannot be saved, and why: going on would only lose more of it.
    Unsaved(String),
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
    pub(in crate::execution) async fn run(mut self, origin: Origin, mut prompt: Prompt) {
        let waits = self.spawned.as_ref().is_some_and(Spawned::asks_folder);
        if waits && !self.folder_answered().await {
            return;
        }
        let reuse = self.reuse.take();
        let idle = match reuse.as_ref().map(|r| r.tip) {
            // A Stop during the wait (up to 3 s for the previous turn's context answer) ends the
            // turn at once, without touching the process.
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
    pub(in crate::execution) async fn go_on(mut self, live: Live) {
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
                reports::owe(&self.app, &over.session, &over.agents);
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
            if !finished && let Some(why) = self.app.store.unsaved(self.node.id) {
                break Left::Unsaved(why);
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
            self.ended(&mut session).await; // the slot is free only once its process is dead
            match session.may_run() {
                // Never "stopped" for a turn that nobody saw stop.
                Some(why) => self.fail(EndReason::CliError, why.into()),
                None => self.fail(EndReason::Cancelled, "cancelled".into()),
            }
        } else if let Left::Unsaved(why) = left {
            session.kill();
            self.ended(&mut session).await;
            // Also if there was room again meanwhile, and another save took the reply along: that wrote
            // it as one that still runs.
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
            // No turn goes on in a session from before a `/clear` (one may have landed during the
            // brief context-answer settling window after `result` freed the slot).
            let epoch = (self.window_head()).and_then(|w| self.app.store.window_epoch(w).ok());
            let still_current_epoch = epoch == Some(self.node.content.session_epoch);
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
            // The branch was deleted after its turn was over and before its session was idle.
            if self.app.store.is_hidden(self.node.id).unwrap_or(false) {
                self.app.live.end_resting(|tip| tip == self.node.id);
            }
        } else {
            // An error with no agent in the background or about to report, a resume miss, or an agent,
            // which gets no second message: nobody goes on in this session. A process of its own dies
            // with all that goes on in it. One that chats share lives on, so what was left running in it
            // is ended by itself.
            for line in session.end_left().await {
                let tools = self.node.content.tools.iter().chain(self.agents.tools());
                self.running.on_line(line, self.node.id, tools, false);
            }
            if session.leaves() {
                // It could not be ended: it stays a shell that runs, and that can be stopped.
                self.park(session, None);
            } else {
                let mut live = self.live(session);
                if !stopped {
                    reports::owe(&self.app, &live.session, &live.agents);
                }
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
        let window = self.slot.as_ref().and_then(TurnSlot::window);
        !agents && window.is_some() && self.app.cancel_turns(window)
    }

    /// The head of its window. Never kept: a `node.restore` can part the reply from the window the turn
    /// began in ([`App::windows_changed`]).
    fn window_head(&self) -> Option<NodeId> {
        match &self.slot {
            Some(slot) => slot.window(),
            None => self.app.store.window_head(self.node.id).ok().flatten(),
        }
    }

    /// Reads until there is no session any more. A yes that it did not hear is still told as such.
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
}

#[cfg(test)]
mod tests;
