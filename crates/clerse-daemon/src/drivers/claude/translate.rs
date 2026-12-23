//! What `claude` prints, as [`DriverEvent`]s. Pure: no clock, no I/O; the same lines always give the
//! same events (but for the numbers of asks).
//!
//! The CLI says most things twice (as deltas, then whole), names a model in up to four places, and
//! can start a turn of its own; all of that is settled here, so that nothing after it has to know.
//!
//! # Turns the CLI starts by itself
//!
//! When something in the background ends, the CLI starts a turn to tell the model, unasked. Recorded
//! 2026-12-22 (CLI 2.1.355): its `init` comes within 0.1 s of the end, or of our turn's `result`; its
//! own `result` has an `origin`; each ended task has such a turn. Until it came, the task is `owed`.
//!
//! For a shell it is interrupted as it begins ([`Out::interrupt`]) and nothing of it is told but its
//! cost. Its `init` looks like any other: when a message of ours crossed with it, what comes is kept
//! back until its `result` says whose it was.
//!
//! It is told instead, from [`DriverEvent::Woken`] on, and nothing is kept back ([`Translator::tells`]):
//! - when an agent's report is due: the reply that started it promised the answer;
//! - while an agent works in the background: an interrupt of any turn ends every one of them
//!   (`interrupt_agents.ndjson`).
//!
//! An agent that hands its report over (CLI 2.1.356) has two turns, and the second is empty: an `init`
//! and a `result`. So such a turn is told only once anything else of it comes.

use super::command::warn_unlisted;
use super::lines::{self, Line};
use super::parser::{
    AskLine, CliEvent, Origin, classify, is_resume_miss, kept_output, models_answer, usage_answer,
};
use crate::drivers::Question;
use crate::drivers::event::{
    AgentLine, Ask, AskId, BackgroundLine, CommandsLine, ContextNow, DriverEvent, End,
    TaskStartedLine, ToolEnd, ToolStart, TurnEnd, Woke,
};
use clerse_protocol::{Allow, ShellStatus, ToolKind};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

/// Why a yes was not said.
pub(super) const NO_LONGER_ASKED: &str = "Claude no longer asked this";

/// What one line leads to.
#[derive(Default)]
pub(crate) struct Out {
    pub events: VecDeque<DriverEvent>,
    /// To write to the CLI: answers it waits for, and questions of ours.
    pub lines: Vec<Line>,
    /// The CLI has started a turn by itself: interrupt it.
    pub interrupt: bool,
}

struct Task {
    /// An agent started it: its end gives no turn.
    by_agent: bool,
    shell: bool,
    title: String,
}

/// A background task that ended, and that the model was not told of.
struct Owed {
    task: String,
    run: Option<String>,
    /// It ended in the turn that runs.
    in_turn: bool,
    woke: Woke,
    /// An agent, or a kind of task we do not know.
    agent: bool,
    /// The turn with the agent's report was there, or nobody wants it any more.
    reported: bool,
    /// The model was asked something since, or its turn has begun or is late: it is not waited for.
    seen: bool,
}

impl Owed {
    fn report_due(&self) -> bool {
        self.agent && !self.reported
    }
}

#[derive(Default)]
pub(crate) struct Translator {
    /// A message was sent and its turn has not ended.
    in_turn: bool,
    /// The CLI has begun with it.
    opened: bool,
    /// The turn has said or done something.
    spoke: bool,
    /// Text received as deltas and not yet matched by a full `assistant` text block.
    streamed: String,
    /// The last thought of the turn as far as its deltas told it, and whether more can come.
    thought: Option<(String, bool)>,
    /// The model last reported in this turn.
    model: Option<String>,
    /// A top-level `message_start` or `assistant` line reported the model that actually answered
    /// (ADR 0013: preferred over the one in `init` and in `result`).
    model_answered: bool,
    /// The process's tool list was checked.
    tools_checked: bool,
    /// Ask after each completed turn what fills the context window.
    ask_context: bool,
    /// The asks that wait for an answer: this turn's, and those of agents in the background.
    asks: HashMap<AskId, OpenAsk>,
    /// The requests that got a yes, by the CLI's ids: it may have taken one back before it read that.
    yeses: HashMap<String, AskId>,
    /// How many times we asked something about the CLI itself.
    asked: u64,
    /// The commands that run: how much is kept of an output depends on it.
    commands: HashSet<String>,
    /// The calls agents made: when a task one of these started ends, the CLI stays asleep.
    agent_calls: HashSet<String>,
    /// The request at the turn's end that has no answer yet.
    context_request: Option<String>,
    /// The others, by the ids of their requests.
    questions: HashMap<String, Question>,
    /// The tasks that started in the foreground, by the CLI's ids: one can be moved later.
    foreground: HashMap<String, TaskStartedLine>,
    /// What goes on in the background, by the CLI's ids.
    background: HashMap<String, Task>,
    /// The agents among it, as the CLI last listed them.
    agents: HashSet<String>,
    owed: Vec<Owed>,
    /// The `init` of a turn the CLI started by itself, of which nothing else has come: it may be empty.
    begun: Option<CliEvent>,
    /// The user has stopped all that went on here: until the next message no turn of the CLI's own is told.
    quiet: bool,
    /// A turn the CLI started by itself runs, and was interrupted.
    own: bool,
    /// A turn the CLI started by itself runs, and is told.
    woken: bool,
    /// A message waits for the end of that turn: it is told as part of the message's.
    held: bool,
    /// A turn that began while one of the CLI's own was due: kept back until it is known whose it is.
    unsure: Option<Vec<CliEvent>>,
    /// The running turn turned out to be ours.
    sure: bool,
}

/// A `can_use_tool` as the CLI knows it.
pub(crate) struct OpenAsk {
    pub request_id: String,
    /// The tool's input: an allow has to repeat it.
    pub input: Value,
    /// The agent whose tool it is.
    agent: Option<String>,
}

impl Translator {
    pub(crate) fn new(ask_context: bool) -> Self {
        Self {
            ask_context,
            ..Default::default()
        }
    }

    /// A message is being sent: what the CLI says from here on is its turn. An answer about the
    /// turn before is not waited for any more.
    pub(crate) fn begin(&mut self) {
        (self.questions).retain(|_, q| !matches!(q, Question::Context(_)));
        *self = Self {
            in_turn: true,
            tools_checked: self.tools_checked,
            ask_context: self.ask_context,
            asked: self.asked,
            questions: std::mem::take(&mut self.questions),
            foreground: std::mem::take(&mut self.foreground),
            background: std::mem::take(&mut self.background),
            agents: std::mem::take(&mut self.agents),
            owed: std::mem::take(&mut self.owed),
            agent_calls: std::mem::take(&mut self.agent_calls),
            asks: std::mem::take(&mut self.asks),
            yeses: std::mem::take(&mut self.yeses),
            ..Default::default()
        };
        self.owed.iter_mut().for_each(|o| o.in_turn = false);
    }

    /// The line that asks the CLI `question`.
    pub(crate) fn ask(&mut self, question: Question) -> Line {
        self.asked += 1;
        let (id, line) = match question {
            Question::Usage(_) => {
                let id = lines::usage_request_id(self.asked);
                let line = lines::usage_request_line(&id);
                (id, line)
            }
            Question::Context(_) => {
                let id = lines::context_request_id(self.asked);
                let line = lines::context_request_line(&id);
                (id, line)
            }
            Question::Models(_) => {
                let id = lines::models_request_id(self.asked);
                let line = lines::models_request_line(&id);
                (id, line)
            }
        };
        self.questions.insert(id, question);
        line
    }

    /// No turn of ours runs, and none that is told.
    pub(crate) fn idle(&self) -> bool {
        !self.in_turn && !self.woken
    }

    /// The CLI runs a turn by itself.
    pub(crate) fn own_turn(&self) -> bool {
        self.own || self.woken || self.begun.is_some()
    }

    /// One has begun, and it is not known yet whether there is anything in it.
    pub(crate) fn own_turn_begun(&self) -> bool {
        self.begun.is_some()
    }

    /// It does, and that turn is told.
    pub(crate) fn told_own_turn(&self) -> bool {
        self.woken
    }

    /// Whether a message waits for the end of the CLI's own turn.
    pub(crate) fn hold(&mut self, waits: bool) {
        self.held = waits;
    }

    /// An agent works in the background, or may: either of what the CLI said of it is enough.
    pub(crate) fn agents_open(&self) -> bool {
        !self.agents.is_empty()
            || self.background.values().any(|t| !t.shell)
            || self.asks.values().any(|a| a.agent.is_some())
    }

    /// The CLI is about to start a turn by itself.
    pub(crate) fn own_turn_due(&self) -> bool {
        self.owed.iter().any(|o| !o.seen)
    }

    /// A turn of the CLI's own that begins now is a reply.
    fn tells(&self) -> bool {
        !self.quiet && (self.agents_open() || self.owed.iter().any(Owed::report_due))
    }

    /// The agents that have ended and whose report has not been told in a whole turn.
    pub(crate) fn untold(&self) -> Vec<String> {
        let due = self.owed.iter().filter(|o| o.report_due());
        due.map(|o| o.task.clone()).collect()
    }

    /// An agent has ended, and the turn with its report is still to come.
    pub(crate) fn report_comes(&self) -> bool {
        self.begun.is_some() || self.owed.iter().any(|o| o.report_due() && !o.seen)
    }

    /// The same, with nothing else going on.
    pub(crate) fn waits_for_report(&self) -> bool {
        !self.in_turn && !self.own_turn() && self.report_comes()
    }

    /// It did not come in time. If it still does, it is told.
    pub(crate) fn report_is_late(&mut self) {
        self.owed.iter_mut().for_each(|o| o.seen |= o.agent);
    }

    /// The user's Stop: what agents had to report is not wanted any more. `interrupted`: it was written,
    /// and so ends every agent too.
    pub(crate) fn stopped(&mut self, interrupted: bool) {
        self.owed.iter_mut().for_each(|o| o.reported |= o.agent);
        self.quiet |= interrupted;
        if interrupted && self.begun.take().is_some() {
            self.own = true;
        }
    }

    /// That turn did not come: the model was told another way.
    pub(crate) fn forget_due(&mut self) {
        self.owed.clear();
    }

    /// May the running turn be interrupted? Not recorded, so not done: before the CLI has begun. Once
    /// it has, it may, also while nobody knows whose turn began: `Talk` asks again if the CLI's own
    /// took the interrupt. While it waits for an answer it may too: the CLI takes the request back and
    /// does not do what it asked for (`interrupt_ask`, `interrupt_agent_ask`).
    pub(crate) fn can_interrupt(&self) -> bool {
        self.woken || self.in_turn && (self.opened || self.unsure.is_some())
    }

    /// The CLI's request behind `ask`, which is answered now, with a `yes` or not. `None`: not open
    /// (any more).
    pub(crate) fn close_ask(&mut self, ask: AskId, yes: bool) -> Option<OpenAsk> {
        let open = self.asks.remove(&ask)?;
        if yes {
            self.yeses.insert(open.request_id.clone(), ask);
        }
        Some(open)
    }

    /// `ev` if it is about a turn of ours or about none; what belongs to a turn of the CLI's own ends
    /// here.
    fn whose(&mut self, ev: CliEvent, out: &mut Out) -> Option<CliEvent> {
        let of_a_turn = starts_a_turn(&ev) || ev == CliEvent::Requesting;
        if of_a_turn && let Some(mut kept) = self.unsure.take() {
            match &ev {
                CliEvent::Result {
                    origin: Some(_), ..
                } => {} // the CLI's: what was kept is dropped
                // Only empty ones of the CLI's are due, and this one is not.
                CliEvent::Requesting if self.owed.iter().all(|o| o.reported) => {
                    self.sure = true;
                    kept.into_iter().for_each(|e| self.push(e, out));
                }
                // Ours ends, or waits for an answer: it cannot be kept back any longer.
                CliEvent::Result { .. }
                | CliEvent::CanUseTool(_)
                | CliEvent::OtherControl { .. }
                | CliEvent::UnreadControl { .. } => {
                    self.sure = true;
                    kept.into_iter().for_each(|e| self.push(e, out));
                }
                _ => {
                    kept.push(ev);
                    self.unsure = Some(kept);
                    return None;
                }
            }
        }
        if of_a_turn
            && !says_nothing(&ev)
            && let Some(init) = self.begun.take()
        {
            if self.tells() {
                self.wake(out);
                self.push(init, out);
            } else if !matches!(ev, CliEvent::Result { .. }) {
                (self.own, out.interrupt) = (true, true);
                return None;
            }
        }
        match &ev {
            CliEvent::Result { origin, .. } if self.woken && !self.held => {
                self.had_its_turn(origin.as_ref(), false);
                return Some(ev);
            }
            CliEvent::Result { origin, .. } if self.woken || origin.is_some() => {
                self.own_turn_over(&ev, out);
                return None;
            }
            CliEvent::Init { .. }
                if self.in_turn
                    && !self.opened
                    && !self.sure
                    && self.own_turn_due()
                    && !self.tells() =>
            {
                self.unsure = Some(vec![ev]);
                return None;
            }
            _ => {}
        }
        if self.in_turn || self.woken || !starts_a_turn(&ev) {
            return Some(ev);
        }
        match ev {
            CliEvent::Result { .. } => self.own_turn_over(&ev, out),
            _ if self.own => {}
            CliEvent::Init { .. } if self.tells() || self.owed.iter().any(|o| o.agent) => {
                self.begun = Some(ev);
            }
            _ if self.tells() => {
                self.wake(out);
                return Some(ev);
            }
            _ => (self.own, out.interrupt) = (true, true),
        }
        None
    }

    /// The CLI's own turn begins, and is told.
    fn wake(&mut self, out: &mut Out) {
        let held = self.held;
        self.begin();
        (self.in_turn, self.woken, self.held) = (false, true, held);
        let Some(by) = self.owed.iter_mut().find(|o| !o.reported) else {
            out.events.push_back(DriverEvent::Woken(Woke::Unknown));
            return;
        };
        by.seen = true;
        out.events.push_back(DriverEvent::Woken(by.woke.clone()));
        let task = by.task.clone();
        background(BackgroundLine::Told { task }, out);
    }

    /// The turn for the end of a task was there; `empty`: with nothing in it.
    fn had_its_turn(&mut self, origin: Option<&Origin>, empty: bool) {
        match origin {
            Some(Origin { run: Some(run), .. }) => {
                self.owed.retain_mut(|o| {
                    // Its report has not come: it still may.
                    let stays = empty && o.report_due();
                    let of_it = o.run.as_ref() == Some(run);
                    o.seen |= of_it;
                    !of_it || stays
                });
            }
            // An agent has handed its report over: the turn for its end, an empty one, is still to come.
            Some(Origin { from, .. }) => {
                let of = |o: &&mut Owed| from.as_ref().is_none_or(|from| *from == o.task);
                let mut due = self.owed.iter_mut().filter(|o| o.report_due());
                if let Some(o) = due.find(of) {
                    (o.reported, o.seen) = (true, false);
                }
            }
            None => drop(self.owed.drain(..self.owed.len().min(1))),
        }
    }

    fn own_turn_over(&mut self, result: &CliEvent, out: &mut Out) {
        let CliEvent::Result {
            turn_cost_usd,
            origin,
            ..
        } = result
        else {
            return;
        };
        // A message that crossed with it has yet to begin.
        (self.own, self.woken, self.opened) = (false, false, false);
        self.begun = None;
        self.had_its_turn(origin.as_ref(), says_nothing(result));
        let cost = *turn_cost_usd;
        out.events.push_back(DriverEvent::OwnTurn { cost });
    }

    pub(crate) fn push(&mut self, ev: CliEvent, out: &mut Out) {
        let Some(ev) = self.whose(ev, out) else {
            return;
        };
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
                    warn_unlisted(&tools, &format!("session {session_id}"));
                }
                self.opened = true;
                out.events.push_back(DriverEvent::Opened { session_id });
                if !self.model_answered {
                    self.model(model, out);
                }
                out.events
                    .push_back(DriverEvent::Commands(CommandsLine::Names {
                        commands: slash_commands,
                        skills,
                        terminal: terminal_slash_commands,
                    }));
            }
            CliEvent::CommandsChanged(about) => {
                out.events
                    .push_back(DriverEvent::Commands(CommandsLine::About(about)));
            }
            CliEvent::MessageUuid(uuid) => out.events.push_back(DriverEvent::ResumeAt(uuid)),
            CliEvent::AssistantModel(m) => {
                self.model_answered = true;
                self.model(Some(m), out);
            }
            // Outside a turn there is no reply that it belongs to.
            CliEvent::Compacting(now) => {
                if self.in_turn || self.woken {
                    out.events.push_back(DriverEvent::Compaction(now));
                }
            }
            CliEvent::Filled(tokens) => {
                if self.in_turn || self.woken {
                    out.events.push_back(DriverEvent::Filled(tokens));
                }
            }
            CliEvent::ThinkingStart => {
                // Its whole block did not come: the one before ends all the same.
                if matches!(self.thought, Some((_, true))) {
                    self.end_thought();
                    out.events.push_back(DriverEvent::BlockEnd);
                }
            }
            CliEvent::ThinkingDelta(t) => self.think(t, out),
            CliEvent::AssistantThinking(t) => {
                if self.thought.as_ref().is_none_or(|(said, _)| *said != t) {
                    self.think(t, out); // it did not come as deltas
                }
                self.end_thought();
                out.events.push_back(DriverEvent::BlockEnd);
            }
            CliEvent::TextStart => {
                self.end_thought();
                out.events.push_back(DriverEvent::TextStart);
            }
            CliEvent::TextDelta(t) => {
                self.spoke |= !t.is_empty();
                self.streamed.push_str(&t);
                out.events.push_back(DriverEvent::Text(t));
            }
            CliEvent::AssistantText(t) => {
                match self.streamed.find(&t) {
                    // Already streamed as deltas: consume it from the buffer.
                    Some(pos) => drop(self.streamed.drain(..pos + t.len())),
                    None => {
                        self.spoke = true;
                        self.end_thought();
                        out.events.push_back(DriverEvent::TextStart);
                        out.events.push_back(DriverEvent::Text(t));
                    }
                }
                out.events.push_back(DriverEvent::BlockEnd);
            }
            CliEvent::ToolUse {
                id,
                name,
                kind,
                input,
            } => {
                self.spoke = true;
                self.end_thought();
                if kind == ToolKind::Command {
                    self.commands.insert(id.clone());
                }
                out.events.push_back(DriverEvent::ToolStart(ToolStart {
                    id,
                    name,
                    kind,
                    input,
                }));
            }
            CliEvent::ToolResult {
                tool_use_id,
                content,
                is_error,
                stopped,
                files,
            } => out.events.push_back(DriverEvent::ToolEnd(ToolEnd {
                output: kept_output(content, self.commands.remove(&tool_use_id)),
                id: tool_use_id,
                is_error,
                stopped,
                files: if is_error { vec![] } else { files },
            })),
            CliEvent::CanUseTool(a) => {
                let id = AskId::next();
                let details = ask_details(&a);
                let open = OpenAsk {
                    request_id: a.request_id,
                    input: a.input.clone(),
                    agent: a.agent_id.clone(),
                };
                self.asks.insert(id, open);
                out.events.push_back(DriverEvent::Ask(Ask {
                    id,
                    tool_id: a.tool_use_id,
                    agent: a.agent_id,
                    // An answer to the first two is the user's input, not a policy; the others want each
                    // one asked.
                    allow: if a.requires_user_interaction
                        || a.kind == ToolKind::Question
                        || a.ask_rule.is_some()
                        || a.hook_asked
                        || a.safety_check
                        || a.no_always
                    {
                        Allow::Once
                    } else {
                        Allow::Always
                    },
                    details,
                    tool: a.tool_name,
                    kind: a.kind,
                    input: a.input,
                    files: vec![], // the input names the one file, and its change
                    moves_to: vec![],
                    description: a.description,
                    reason: a.decision_reason,
                    ask_rule: a.ask_rule,
                }));
            }
            CliEvent::AskGone { request_id } => {
                let open = (self.asks.iter()).find(|(_, open)| open.request_id == request_id);
                if let Some(ask) = open.map(|(ask, _)| *ask) {
                    self.asks.remove(&ask);
                    out.events.push_back(DriverEvent::AskGone(ask));
                } else if let Some(ask) = self.yeses.remove(&request_id) {
                    // The two crossed.
                    out.events.push_back(DriverEvent::YesNotSaid {
                        ask,
                        told_no: false,
                        why: NO_LONGER_ASKED.into(),
                    });
                }
            }
            CliEvent::OtherControl { request_id } => {
                out.lines.push(lines::unsupported_line(&request_id));
            }
            CliEvent::UnreadControl { request_id } => {
                let why = "Clerse could not read this request";
                out.lines.push(lines::deny_line(&request_id, why));
            }
            CliEvent::ControlResponse {
                request_id,
                response,
            } => {
                if self.context_request.as_deref() == Some(request_id.as_str()) {
                    self.context_request = None;
                    out.events
                        .push_back(DriverEvent::Context(response.and_then(context_now)));
                } else if let Some(question) = self.questions.remove(&request_id) {
                    answer(question, response);
                }
            }
            CliEvent::RateLimit(windows) => out.events.push_back(DriverEvent::Limits(windows)),
            CliEvent::SubagentToolUse(l) => {
                self.agent_calls.insert(l.tool_use_id.clone());
                agent(AgentLine::ToolUse(l), out);
            }
            CliEvent::SubagentToolResult(l) => agent(AgentLine::ToolResult(l), out),
            CliEvent::SubagentSaid { call, said } => agent(AgentLine::Said { call, said }, out),
            CliEvent::TaskStarted(l) => {
                if let Some(task) = l.task_id.clone().filter(|_| !l.background) {
                    self.foreground.insert(task, l.clone());
                }
                agent(AgentLine::Started(l), out);
            }
            CliEvent::TaskProgress(l) => agent(AgentLine::Progress(l), out),
            CliEvent::TaskUpdated {
                task_id,
                status,
                background,
                ..
            } => {
                if background && let Some(started) = self.foreground.remove(&task_id) {
                    let moved = started_in_background(&task_id, &started);
                    let started = TaskStartedLine {
                        background: true,
                        ..started
                    };
                    agent(AgentLine::Started(started), out);
                    self.push(moved, out);
                }
                agent(AgentLine::Updated { task_id, status }, out);
            }
            CliEvent::TaskNotification(l) => agent(AgentLine::Notification(l), out),
            CliEvent::SubagentResult(l) => agent(AgentLine::Result(l), out),
            CliEvent::BackgroundStarted {
                task,
                call,
                title,
                shell,
            } => {
                let was = Task {
                    by_agent: call.as_ref().is_some_and(|c| self.agent_calls.contains(c)),
                    shell,
                    title: title.clone(),
                };
                // Else a line that says it was moved would start it once more.
                self.foreground.remove(&task);
                self.background.insert(task.clone(), was);
                let shell = call.filter(|_| shell).map(|call| (call, title));
                background(BackgroundLine::Started { task, shell }, out);
            }
            CliEvent::BackgroundOutput { task, path } => {
                if self.background.contains_key(&task) {
                    let ours = false;
                    background(BackgroundLine::Output { task, path, ours }, out);
                }
            }
            CliEvent::TaskEnded {
                task,
                run,
                status,
                exit_code,
                output,
            } => {
                let listed = self.agents.remove(&task);
                let in_front = self.foreground.remove(&task).is_some();
                let was = match self.background.remove(&task) {
                    Some(was) => was,
                    // Only the CLI's list had it.
                    None if listed && !in_front => Task {
                        by_agent: false,
                        shell: false,
                        title: String::new(),
                    },
                    None => return, // it ran in the foreground
                };
                // Recorded: a stopped one gives no turn.
                if status != ShellStatus::Stopped && !was.by_agent {
                    if was.shell {
                        // The next turn is for this one: an agent that ended before had its turn, or
                        // was told of in another.
                        let before = self.owed.iter_mut().filter(|o| o.seen);
                        before.for_each(|o| o.reported |= o.agent);
                    }
                    self.owed.push(Owed {
                        task: task.clone(),
                        run,
                        in_turn: self.in_turn || self.woken,
                        agent: !was.shell,
                        reported: !was.shell && self.quiet,
                        seen: false,
                        woke: if was.title.is_empty() && !was.shell {
                            Woke::Unknown
                        } else {
                            Woke::Task {
                                shell: was.shell,
                                title: was.title,
                                failed: status == ShellStatus::Failed,
                            }
                        },
                    });
                }
                let ended = BackgroundLine::Ended {
                    task,
                    status,
                    exit_code,
                    output,
                };
                background(ended, out);
            }
            CliEvent::AgentsOpen(ids) => self.agents = ids.into_iter().collect(),
            CliEvent::Requesting => {
                if self.in_turn || self.woken {
                    let ours = self.in_turn;
                    // What woke the CLI stays until its turn is over: the `result` names it.
                    let told = |o: &Owed| o.in_turn || ours;
                    for o in self.owed.iter_mut().filter(|o| told(o) && !o.seen) {
                        o.seen = true;
                        if o.in_turn {
                            let task = o.task.clone();
                            background(BackgroundLine::Told { task }, out);
                        }
                    }
                    // An agent's report may have a turn of its own all the same: until this one is over.
                    self.owed.retain(|o| o.agent || !told(o));
                }
            }
            CliEvent::Result {
                text,
                is_error,
                aborted,
                session_id,
                cost_usd,
                turn_cost_usd,
                usage,
                api_status,
                model,
                denials,
                origin: _,
            } => {
                (self.in_turn, self.woken) = (false, false);
                // The process may rest for an hour now: what the reply was compared with goes.
                (self.streamed, self.thought) = (String::new(), None);
                // Which agents work on, and so may still get an answer, only the bridge says
                // (`TurnAgents::asking`): the turn refuses what that drops.
                self.asks.retain(|_, o| o.agent.is_some());
                let end = if aborted {
                    End::Interrupted
                } else if !is_error {
                    End::Completed
                } else if !self.spoke && is_resume_miss(&text) {
                    End::SessionGone
                } else {
                    End::Failed {
                        reason: classify(is_error, api_status, &text),
                        api_status,
                        message: if text.is_empty() {
                            "claude reported an error".into()
                        } else {
                            text.clone()
                        },
                    }
                };
                // Of an agent that ended in this turn the model was told in it, and no other turn follows
                // (recorded 2026-12-22, CLI 2.1.356), unless the request that told it has failed.
                let failed = matches!(end, End::Failed { .. });
                self.owed.retain_mut(|o| {
                    let had = o.report_due() && o.in_turn && o.seen;
                    o.seen &= !(had && failed);
                    !had || failed
                });
                if !self.model_answered && end != End::SessionGone {
                    self.model(model, out);
                }
                // Without the session there is nothing to say. Else the CLI is still open for input
                // here, after a Stop or an error too.
                let context_follows = self.ask_context && end != End::SessionGone;
                if context_follows {
                    self.asked += 1;
                    let id = lines::context_request_id(self.asked);
                    out.lines.push(lines::context_request_line(&id));
                    self.context_request = Some(id);
                }
                out.events.push_back(DriverEvent::TurnEnd(TurnEnd {
                    end,
                    text,
                    session_id,
                    usage,
                    denied: denials,
                    cost_turn: turn_cost_usd,
                    cost_session: cost_usd,
                    context_follows,
                    unsent: false,
                }));
            }
        }
    }

    fn model(&mut self, m: Option<String>, out: &mut Out) {
        if m.is_some() && self.model != m {
            self.model.clone_from(&m);
            out.events.extend(m.map(DriverEvent::Model));
        }
    }

    /// More of the open thought, else a new one.
    fn think(&mut self, t: String, out: &mut Out) {
        match &mut self.thought {
            Some((said, true)) => said.push_str(&t),
            other => *other = Some((t.clone(), true)),
        }
        out.events.push_back(DriverEvent::Thinking(t));
    }

    fn end_thought(&mut self) {
        if let Some((_, open)) = &mut self.thought {
            *open = false;
        }
    }
}

fn agent(line: AgentLine, out: &mut Out) {
    out.events.push_back(DriverEvent::Agent(line));
}

/// As the CLI tells it of a task that starts there.
fn started_in_background(task: &str, started: &TaskStartedLine) -> CliEvent {
    CliEvent::BackgroundStarted {
        task: task.to_owned(),
        call: started.tool_use_id.clone(),
        title: started.description.clone().unwrap_or_default(),
        shell: started.task_type.as_deref() == Some("local_bash"),
    }
}

fn background(line: BackgroundLine, out: &mut Out) {
    out.events.push_back(DriverEvent::Background(line));
}

/// The end of a turn without words and calls. It can have a cost: what other agents have spent since the
/// last `result`.
fn says_nothing(ev: &CliEvent) -> bool {
    matches!(
        ev,
        CliEvent::Result { text, is_error: false, aborted: false, .. } if text.is_empty()
    )
}

/// Something only a turn prints: outside of one, the CLI woke up by itself. A late context answer,
/// usage windows, the CLI's bookkeeping of tasks and what an agent asks are not.
fn starts_a_turn(ev: &CliEvent) -> bool {
    match ev {
        CliEvent::Init { .. }
        | CliEvent::MessageUuid(_)
        | CliEvent::AssistantModel(_)
        | CliEvent::ThinkingStart
        | CliEvent::ThinkingDelta(_)
        | CliEvent::AssistantThinking(_)
        | CliEvent::TextStart
        | CliEvent::TextDelta(_)
        | CliEvent::AssistantText(_)
        | CliEvent::ToolUse { .. }
        | CliEvent::ToolResult { .. }
        | CliEvent::OtherControl { .. }
        | CliEvent::UnreadControl { .. }
        | CliEvent::Result { .. } => true,
        CliEvent::CanUseTool(ask) => ask.agent_id.is_none(),
        CliEvent::CommandsChanged(_)
        | CliEvent::ControlResponse { .. }
        | CliEvent::AskGone { .. }
        | CliEvent::RateLimit(_)
        | CliEvent::SubagentToolUse(_)
        | CliEvent::SubagentToolResult(_)
        | CliEvent::SubagentSaid { .. }
        | CliEvent::TaskStarted(_)
        | CliEvent::TaskProgress(_)
        | CliEvent::TaskUpdated { .. }
        | CliEvent::TaskNotification(_)
        | CliEvent::BackgroundStarted { .. }
        | CliEvent::AgentsOpen(_)
        | CliEvent::BackgroundOutput { .. }
        | CliEvent::TaskEnded { .. }
        | CliEvent::Requesting
        | CliEvent::Compacting(_)
        | CliEvent::Filled(_)
        | CliEvent::SubagentResult(_) => false,
    }
}

/// Hands on the CLI's answer to `question`, unless it says nothing we can use.
fn answer(question: Question, response: Option<Value>) {
    let Some(response) = response else {
        return;
    };
    // Err: nobody waits for it any more.
    match question {
        Question::Usage(to) => {
            let windows = usage_answer(&response);
            if !windows.is_empty() {
                let _ = to.send(windows);
            }
        }
        Question::Context(to) => {
            if let Some(now) = context_now(response) {
                let _ = to.send(now);
            }
        }
        Question::Models(to) => {
            if let Some(list) = models_answer(&response) {
                let _ = to.send(list);
            }
        }
    }
}

/// The CLI's `get_context_usage` answer; `None` without a used and a whole size (shape drift).
fn context_now(raw: Value) -> Option<ContextNow> {
    let used = raw["totalTokens"].as_u64();
    let max = raw["maxTokens"].as_u64().filter(|&m| m > 0);
    let (Some(used), Some(max)) = (used, max) else {
        eprintln!("clerse-daemon: a context answer had no usable totals");
        return None;
    };
    Some(ContextNow { used, max, raw })
}

/// What a request says beside its tool and input, a line each. `blocked_path` is the path for which
/// Claude Code asks, as when a command leaves the folders it may work in.
fn ask_details(ask: &AskLine) -> Vec<String> {
    let anyway = [
        (ask.hook_asked, "a hook wants it"),
        (ask.safety_check, "of Claude's own safety check"),
        (ask.no_always, "Claude takes no lasting yes for this"),
    ];
    let anyway = anyway
        .into_iter()
        .filter(|(asks, _)| *asks)
        .map(|(_, why)| {
            let tool = &ask.tool_name;
            format!("Asks because {why}, even if {tool} is always allowed")
        });
    (ask.unknown.iter())
        .map(|(name, v)| match (name.as_str(), v.as_str()) {
            ("blocked_path", Some(path)) => format!("Asks because of this path: {path}"),
            _ => format!("Clerse does not know this part: {name} = {v}"),
        })
        .chain(anyway)
        .collect()
}
