use super::coming::Coming;
use super::command::warn_unlisted;
use super::lines::{self, Line};
use super::parser::{
    AskLine, CliEvent, CommandIs, Origin, classify, is_resume_miss, kept_and_whole, models_answer,
    usage_answer,
};
use super::phone::{self, Phone};
use crate::drivers::Question;
use crate::drivers::event::{
    AgentLine, Ask, AskId, BackgroundLine, CommandsLine, Compacting, ContextNow, DriverEvent, End,
    TaskStartedLine, ToolEnd, ToolStart, TurnEnd, Woke,
};
use clerse_protocol::{Allow, ShellStatus, ToolKind};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

pub(super) const NO_LONGER_ASKED: &str = "Claude no longer asked this";

#[derive(Default)]
pub(crate) struct Out {
    pub events: VecDeque<DriverEvent>,
    pub lines: Vec<Line>,
    pub interrupt: bool,
}

struct Task {
    by_agent: bool,
    shell: bool,
    title: String,
}

struct Owed {
    task: String,
    run: Option<String>,
    in_turn: bool,
    woke: Woke,
    agent: bool,
    reported: bool,
    seen: bool,
}

impl Owed {
    fn report_due(&self) -> bool {
        self.agent && !self.reported
    }
}

#[derive(Default)]
enum Turn {
    #[default]
    Idle,
    User {
        opened: bool,
        unsure: Option<Vec<CliEvent>>,
        sure: bool,
        past_boundary: bool,
    },
    Woken,
    Own,
    Begun(Box<CliEvent>),
}

#[derive(Default)]
pub(crate) struct Translator {
    turn: Turn,
    spoke: bool,
    streamed: String,
    thought: Option<(String, bool)>,
    coming: Option<Coming>,
    model: Option<String>,
    model_answered: bool,
    tools_checked: bool,
    ask_context: bool,
    asks: HashMap<AskId, OpenAsk>,
    answered: HashMap<String, Answered>,
    asked: u64,
    commands: HashSet<String>,
    agent_calls: HashSet<String>,
    context_request: Option<String>,
    questions: HashMap<String, Question>,
    foreground: HashMap<String, TaskStartedLine>,
    background: HashMap<String, Task>,
    agents: HashSet<String>,
    owed: Vec<Owed>,
    own_turn_may_be_late: bool,
    quiet: bool,
    held: bool,
    pub phone: Phone,
}

pub(crate) struct OpenAsk {
    pub request_id: String,
    pub input: Value,
    agent: Option<String>,
    stopped: bool,
}

struct Answered {
    ask: AskId,
    yes: bool,
    stopped: bool,
}

impl Translator {
    pub(crate) fn new(ask_context: bool) -> Self {
        Self {
            ask_context,
            ..Default::default()
        }
    }

    pub(crate) fn begin(&mut self) {
        (self.questions).retain(|_, q| !matches!(q, Question::Context(_)));
        *self = Self {
            turn: Turn::User {
                opened: false,
                unsure: None,
                sure: false,
                past_boundary: false,
            },
            tools_checked: self.tools_checked,
            ask_context: self.ask_context,
            asked: self.asked,
            questions: std::mem::take(&mut self.questions),
            foreground: std::mem::take(&mut self.foreground),
            background: std::mem::take(&mut self.background),
            agents: std::mem::take(&mut self.agents),
            owed: std::mem::take(&mut self.owed),
            own_turn_may_be_late: self.own_turn_may_be_late,
            agent_calls: std::mem::take(&mut self.agent_calls),
            asks: std::mem::take(&mut self.asks),
            answered: std::mem::take(&mut self.answered),
            phone: std::mem::take(&mut self.phone),
            ..Default::default()
        };
        (self.phone.runs, self.phone.ahead) = (false, false);
        self.owed.iter_mut().for_each(|o| o.in_turn = false);
    }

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

    fn running(&self) -> bool {
        matches!(self.turn, Turn::User { .. } | Turn::Woken)
    }

    pub(crate) fn idle(&self) -> bool {
        !self.running()
    }

    pub(crate) fn own_turn(&self) -> bool {
        matches!(self.turn, Turn::Own | Turn::Woken | Turn::Begun(_))
    }

    pub(crate) fn own_turn_begun(&self) -> bool {
        matches!(self.turn, Turn::Begun(_))
    }

    pub(crate) fn told_own_turn(&self) -> bool {
        matches!(self.turn, Turn::Woken)
    }

    pub(crate) fn hold(&mut self, waits: bool) {
        self.held = waits;
    }

    pub(crate) fn agents_open(&self) -> bool {
        !self.agents.is_empty()
            || self.background.values().any(|t| !t.shell)
            || self.asks.values().any(|a| a.agent.is_some())
    }

    pub(crate) fn own_turn_due(&self) -> bool {
        self.owed.iter().any(|o| !o.seen)
    }

    fn tells(&self) -> bool {
        !self.quiet && (self.agents_open() || self.owed.iter().any(Owed::report_due))
    }

    pub(crate) fn untold(&self) -> Vec<String> {
        let due = self.owed.iter().filter(|o| o.report_due());
        due.map(|o| o.task.clone()).collect()
    }

    pub(crate) fn report_comes(&self) -> bool {
        self.own_turn_begun() || self.owed.iter().any(|o| o.report_due() && !o.seen)
    }

    pub(crate) fn waits_for_own_turn(&self) -> bool {
        matches!(self.turn, Turn::Idle) && self.own_turn_due()
    }

    pub(crate) fn own_turn_is_late(&mut self) {
        self.owed.iter_mut().for_each(|o| o.seen = true);
    }

    pub(crate) fn stopped(&mut self, interrupted: bool) {
        self.owed.iter_mut().for_each(|o| o.reported |= o.agent);
        self.quiet |= interrupted;
        if interrupted && self.own_turn_begun() {
            self.turn = Turn::Own;
        }
    }

    pub(crate) fn forget_due(&mut self) {
        self.own_turn_may_be_late = self.own_turn_due();
        self.owed.clear();
    }

    fn is_surely_heard(&self) -> bool {
        match self.turn {
            Turn::User { sure, .. } => sure || !(self.own_turn_due() || self.own_turn_may_be_late),
            _ => !self.held,
        }
    }

    /// Not before the CLI has begun: what an interrupt does then is not recorded. While it waits
    /// for an answer it takes the request back (`interrupt_ask`, `interrupt_agent_ask`).
    pub(crate) fn can_interrupt(&self) -> bool {
        match &self.turn {
            Turn::Woken => true,
            Turn::User { opened, unsure, .. } => *opened || unsure.is_some(),
            Turn::Idle | Turn::Own | Turn::Begun(_) => false,
        }
    }

    pub(crate) fn close_ask(&mut self, ask: AskId, yes: bool) -> Option<OpenAsk> {
        let open = self.asks.remove(&ask)?;
        let answered = Answered {
            ask,
            yes,
            stopped: open.stopped,
        };
        self.answered.insert(open.request_id.clone(), answered);
        Some(open)
    }

    pub(crate) fn asks_are_stopped(&mut self) {
        self.asks.values_mut().for_each(|ask| ask.stopped = true);
        (self.answered.values_mut()).for_each(|answered| answered.stopped = true);
    }

    fn ask_gone(&mut self, request_id: &str, out: &mut Out) {
        let open = (self.asks.iter()).find(|(_, open)| open.request_id == request_id);
        let (ask, our_yes, stopped) = if let Some((&ask, open)) = open {
            let stopped = open.stopped;
            self.asks.remove(&ask);
            (ask, None, stopped)
        } else if let Some(answered) = self.answered.remove(request_id) {
            (answered.ask, Some(answered.yes), answered.stopped)
        } else {
            return;
        };
        out.events.extend(match our_yes {
            _ if self.phone.is_reached() && !stopped => Some(DriverEvent::PhoneAnswered(ask)),
            None => Some(DriverEvent::AskGone(ask)),
            Some(true) => Some(DriverEvent::YesNotSaid {
                ask,
                told_no: false,
                why: NO_LONGER_ASKED.into(),
            }),
            Some(false) => None,
        });
    }

    fn whose(&mut self, ev: CliEvent, out: &mut Out) -> Option<CliEvent> {
        let of_a_turn = starts_a_turn(&ev) || ev == CliEvent::Requesting;
        if of_a_turn
            && let Turn::User { unsure, .. } = &mut self.turn
            && let Some(mut kept) = unsure.take()
        {
            match &ev {
                CliEvent::Result {
                    origin: Some(_), ..
                } => {}
                CliEvent::Requesting if self.owed.iter().all(|o| o.reported) => {
                    self.make_sure();
                    kept.into_iter().for_each(|e| self.push(e, out));
                }
                CliEvent::Result { .. }
                | CliEvent::CanUseTool(_)
                | CliEvent::OtherControl { .. }
                | CliEvent::UnreadControl { .. } => {
                    self.make_sure();
                    kept.into_iter().for_each(|e| self.push(e, out));
                }
                _ => {
                    kept.push(ev);
                    if let Turn::User { unsure, .. } = &mut self.turn {
                        *unsure = Some(kept);
                    }
                    return None;
                }
            }
        }
        if of_a_turn
            && !says_nothing(&ev)
            && let Some(init) = self.take_begun()
        {
            if self.tells() {
                self.wake(out);
                self.push(init, out);
            } else if !matches!(ev, CliEvent::Result { .. }) {
                (self.turn, out.interrupt) = (Turn::Own, true);
                return None;
            }
        }
        let woken = matches!(self.turn, Turn::Woken);
        let fresh = matches!(
            self.turn,
            Turn::User {
                opened: false,
                sure: false,
                ..
            }
        );
        match &ev {
            CliEvent::Result { origin, .. } if woken && !self.held => {
                self.had_its_turn(origin.as_ref(), false);
                return Some(ev);
            }
            CliEvent::Result { origin, .. } if woken || origin.is_some() => {
                self.own_turn_over(&ev, out);
                return None;
            }
            CliEvent::Init { .. } if fresh && self.own_turn_due() && !self.tells() => {
                if let Turn::User { unsure, .. } = &mut self.turn {
                    *unsure = Some(vec![ev]);
                }
                return None;
            }
            _ => {}
        }
        if self.running() || !starts_a_turn(&ev) {
            return Some(ev);
        }
        match ev {
            CliEvent::Result { .. } => self.own_turn_over(&ev, out),
            _ if matches!(self.turn, Turn::Own) => {}
            CliEvent::Init { .. } if self.tells() || self.owed.iter().any(|o| o.agent) => {
                self.turn = Turn::Begun(Box::new(ev));
            }
            _ if self.tells() => {
                self.wake(out);
                return Some(ev);
            }
            _ => (self.turn, out.interrupt) = (Turn::Own, true),
        }
        None
    }

    fn take_begun(&mut self) -> Option<CliEvent> {
        match std::mem::take(&mut self.turn) {
            Turn::Begun(init) => Some(*init),
            other => {
                self.turn = other;
                None
            }
        }
    }

    fn make_sure(&mut self) {
        if let Turn::User { sure, .. } = &mut self.turn {
            *sure = true;
        }
    }

    fn wake(&mut self, out: &mut Out) {
        let held = self.held;
        self.begin();
        (self.turn, self.held) = (Turn::Woken, held);
        let Some(by) = self.owed.iter_mut().find(|o| !o.reported) else {
            out.events.push_back(DriverEvent::Woken(Woke::Unknown));
            return;
        };
        by.seen = true;
        out.events.push_back(DriverEvent::Woken(by.woke.clone()));
        let task = by.task.clone();
        background(BackgroundLine::Told { task }, out);
    }

    fn had_its_turn(&mut self, origin: Option<&Origin>, empty: bool) {
        match origin {
            Some(Origin { run: Some(run), .. }) => {
                self.owed.retain_mut(|o| {
                    let stays = empty && o.report_due();
                    let of_it = o.run.as_ref() == Some(run);
                    o.seen |= of_it;
                    !of_it || stays
                });
            }
            Some(Origin { from, .. }) => {
                let of = |o: &&mut Owed| from.as_ref().is_none_or(|from| *from == o.task);
                let mut due = self.owed.iter_mut().filter(|o| o.report_due());
                if let Some(o) = due.find(of) {
                    (o.reported, o.seen) = (true, false);
                }
            }
            None if self.phone.runs => {}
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
        self.turn = match std::mem::take(&mut self.turn) {
            Turn::User { unsure, sure, .. } => Turn::User {
                opened: false,
                unsure,
                sure,
                past_boundary: false,
            },
            Turn::Idle | Turn::Woken | Turn::Own | Turn::Begun(_) => Turn::Idle,
        };
        self.own_turn_may_be_late = false;
        self.had_its_turn(origin.as_ref(), says_nothing(result));
        let cost = *turn_cost_usd;
        out.events.push_back(DriverEvent::OwnTurn { cost });
        if self.phone.ahead {
            self.begin();
        }
        self.phone.runs = false;
    }

    fn wake_phone(&mut self, ahead: bool, out: &mut Out) {
        let (held, message) = (self.held || ahead, self.phone.take());
        self.begin();
        (self.turn, self.held) = (Turn::Woken, held);
        (self.phone.runs, self.phone.ahead) = (true, ahead);
        out.events
            .push_back(DriverEvent::Woken(Woke::Phone(message)));
    }

    fn tell_phone(&mut self, out: &mut Out) {
        let message = Woke::Phone(self.phone.take());
        out.events.push_back(DriverEvent::Woken(message));
    }

    fn phone_is_answered(&mut self, next: &CliEvent, out: &mut Out) {
        if !self.phone.has_begun() || !phone::says_more(next) {
            return;
        }
        match self.turn {
            Turn::Own
            | Turn::User {
                unsure: Some(_), ..
            } => {}
            Turn::Idle | Turn::Begun(_) if *next == CliEvent::Requesting => {}
            Turn::Idle | Turn::Begun(_) => {
                let init = self.take_begun();
                self.wake_phone(false, out);
                init.into_iter().for_each(|init| self.push(init, out));
            }
            Turn::User { opened: false, .. } if !self.phone.has_ours() => {
                self.wake_phone(true, out);
            }
            Turn::User { opened: false, .. } => self.tell_phone(out),
            Turn::Woken if self.held => self.tell_phone(out),
            Turn::User { .. } | Turn::Woken => {
                out.events.push_back(goes_on_below());
                self.wake_phone(false, out);
            }
        }
    }

    pub(crate) fn phone_goes_unanswered(&mut self, out: &mut Out) {
        let before_ours = matches!(
            self.turn,
            Turn::User {
                opened: false,
                unsure: None,
                ..
            }
        );
        let idle = matches!(self.turn, Turn::Idle);
        if self.phone.is_unanswered() && (idle || before_ours) {
            self.tell_phone(out);
            if idle && !self.held {
                out.events.push_back(goes_on_below());
            }
        }
    }

    pub(crate) fn is_not_from_phone(&mut self) -> bool {
        let runs = self.told_own_turn() && self.phone.runs;
        if runs {
            self.turn = Turn::Own;
        }
        runs
    }

    fn lifecycle(&mut self, of: (String, CommandIs, Option<String>), out: &mut Out) {
        let mut tell = |event| out.events.push_back(event);
        let rests = matches!(self.turn, Turn::Idle | Turn::Own);
        let ours_begins = self.phone.our_message_begins(of, rests, &mut tell);
        if ours_begins && self.phone.ahead {
            (self.phone.runs, self.phone.ahead, self.held) = (false, false, false);
            self.turn = Turn::User {
                opened: true,
                unsure: None,
                sure: true,
                past_boundary: false,
            };
        }
    }

    pub(crate) fn push(&mut self, ev: CliEvent, out: &mut Out) {
        self.phone_is_answered(&ev, out);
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
                version: _,
            } => {
                if !self.tools_checked {
                    self.tools_checked = true;
                    warn_unlisted(&tools, &format!("session {session_id}"));
                }
                if let Turn::User { opened, .. } = &mut self.turn {
                    *opened = true;
                }
                if self.is_surely_heard() {
                    out.events.push_back(DriverEvent::Opened { session_id });
                }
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
            CliEvent::Compacting(now) => {
                if self.running() {
                    out.events.push_back(DriverEvent::Compaction(now));
                }
            }
            CliEvent::CompactBoundary { before, after } => {
                if let Turn::User { past_boundary, .. } = &mut self.turn {
                    *past_boundary = true;
                }
                let done = Compacting::Done { before, after };
                self.push(CliEvent::Compacting(done), out);
            }
            CliEvent::CompactDone { uuid } => {
                if let Turn::User {
                    past_boundary: true,
                    ..
                } = self.turn
                {
                    out.events.push_back(DriverEvent::ResumeAt(uuid));
                }
            }
            CliEvent::Filled(tokens) => {
                if self.running() {
                    out.events.push_back(DriverEvent::Filled(tokens));
                }
            }
            CliEvent::ThinkingStart => {
                if matches!(self.thought, Some((_, true))) {
                    self.end_thought();
                    out.events.push_back(DriverEvent::BlockEnd);
                }
            }
            CliEvent::ThinkingDelta(t) => self.think(t, out),
            CliEvent::AssistantThinking(t) => {
                if self.thought.as_ref().is_none_or(|(said, _)| *said != t) {
                    self.think(t, out);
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
            CliEvent::MessageStart => {
                if self.coming.take().is_some() {
                    out.events.push_back(DriverEvent::ToolComing(None));
                }
            }
            CliEvent::ToolStart { id, name } => {
                self.end_thought();
                let coming = self.coming.insert(Coming::new(id, name));
                out.events
                    .push_back(DriverEvent::ToolComing(Some(coming.call())));
            }
            CliEvent::ToolInput(piece) => {
                if let Some(coming) = &mut self.coming
                    && coming.reads(&piece)
                {
                    out.events
                        .push_back(DriverEvent::ToolComing(Some(coming.call())));
                }
            }
            CliEvent::ToolUse {
                id,
                name,
                kind,
                input,
            } => {
                self.coming = None;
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
            } => {
                let (output, whole) = kept_and_whole(content, self.commands.remove(&tool_use_id));
                out.events.push_back(DriverEvent::ToolEnd(ToolEnd {
                    id: tool_use_id,
                    output,
                    whole,
                    is_error,
                    stopped,
                    files: if is_error { vec![] } else { files },
                }));
            }
            CliEvent::CanUseTool(a) => {
                let id = AskId::next();
                let details = ask_details(&a);
                let open = OpenAsk {
                    request_id: a.request_id,
                    input: a.input.clone(),
                    agent: a.agent_id.clone(),
                    stopped: false,
                };
                self.asks.insert(id, open);
                out.events.push_back(DriverEvent::Ask(Ask {
                    id,
                    tool_id: a.tool_use_id,
                    agent: a.agent_id,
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
                    files: vec![],
                    moves_to: vec![],
                    description: a.description,
                    reason: a.decision_reason,
                    ask_rule: a.ask_rule,
                }));
            }
            CliEvent::AskGone { request_id } => self.ask_gone(&request_id, out),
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
                        .push_back(DriverEvent::Context(response.ok().and_then(context_now)));
                } else if let Some(question) = self.questions.remove(&request_id) {
                    answer(question, response.ok());
                }
            }
            CliEvent::BridgeState { .. } => {}
            CliEvent::Lifecycle { id, now, session } => self.lifecycle((id, now, session), out),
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
                    None if listed && !in_front => Task {
                        by_agent: false,
                        shell: false,
                        title: String::new(),
                    },
                    None => return,
                };
                // Recorded (`interrupt_agents`): a stopped one gives no turn.
                if status != ShellStatus::Stopped && !was.by_agent {
                    if was.shell {
                        let before = self.owed.iter_mut().filter(|o| o.seen);
                        before.for_each(|o| o.reported |= o.agent);
                    }
                    self.owed.push(Owed {
                        task: task.clone(),
                        run,
                        in_turn: self.running(),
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
                if self.running() {
                    let ours = self.phone.runs || matches!(self.turn, Turn::User { .. });
                    let told = |o: &Owed| o.in_turn || ours;
                    for o in self.owed.iter_mut().filter(|o| told(o) && !o.seen) {
                        o.seen = true;
                        if o.in_turn {
                            let task = o.task.clone();
                            background(BackgroundLine::Told { task }, out);
                        }
                    }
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
                (self.turn, self.phone.runs) = (Turn::Idle, false);
                (self.streamed, self.thought) = (String::new(), None);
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
                            let why = "claude reported an error";
                            eprintln!("clerse-daemon: warn: {why}");
                            why.into()
                        } else {
                            text.clone()
                        },
                        log: None,
                    }
                };
                let failed = matches!(end, End::Failed { .. });
                self.owed.retain_mut(|o| {
                    let had = o.report_due() && o.in_turn && o.seen;
                    o.seen &= !(had && failed);
                    !had || failed
                });
                if !self.model_answered && end != End::SessionGone {
                    self.model(model, out);
                }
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

fn goes_on_below() -> DriverEvent {
    DriverEvent::TurnEnd(TurnEnd::without_words(End::Completed))
}

fn agent(line: AgentLine, out: &mut Out) {
    out.events.push_back(DriverEvent::Agent(line));
}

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

fn says_nothing(ev: &CliEvent) -> bool {
    matches!(
        ev,
        CliEvent::Result { text, is_error: false, aborted: false, .. } if text.is_empty()
    )
}

fn starts_a_turn(ev: &CliEvent) -> bool {
    match ev {
        CliEvent::Init { .. }
        | CliEvent::MessageUuid(_)
        | CliEvent::CompactDone { .. }
        | CliEvent::AssistantModel(_)
        | CliEvent::ThinkingStart
        | CliEvent::ThinkingDelta(_)
        | CliEvent::AssistantThinking(_)
        | CliEvent::TextStart
        | CliEvent::TextDelta(_)
        | CliEvent::AssistantText(_)
        | CliEvent::MessageStart
        | CliEvent::ToolStart { .. }
        | CliEvent::ToolInput(_)
        | CliEvent::ToolUse { .. }
        | CliEvent::ToolResult { .. }
        | CliEvent::OtherControl { .. }
        | CliEvent::UnreadControl { .. }
        | CliEvent::Result { .. } => true,
        CliEvent::CanUseTool(ask) => ask.agent_id.is_none(),
        CliEvent::CommandsChanged(_)
        | CliEvent::ControlResponse { .. }
        | CliEvent::BridgeState { .. }
        | CliEvent::Lifecycle { .. }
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
        | CliEvent::CompactBoundary { .. }
        | CliEvent::Filled(_)
        | CliEvent::SubagentResult(_) => false,
    }
}

fn answer(question: Question, response: Option<Value>) {
    let Some(response) = response else {
        return;
    };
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

fn context_now(raw: Value) -> Option<ContextNow> {
    let used = raw["totalTokens"].as_u64();
    let max = raw["maxTokens"].as_u64().filter(|&m| m > 0);
    let (Some(used), Some(max)) = (used, max) else {
        eprintln!("clerse-daemon: a context answer had no usable totals");
        return None;
    };
    Some(ContextNow { used, max, raw })
}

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
