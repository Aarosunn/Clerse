//! What `claude` prints, as [`DriverEvent`]s. Pure: no clock, no I/O; the same lines always give the
//! same events (but for the numbers of asks).
//!
//! The CLI says most things twice (as deltas, then whole), names a model in up to four places, and
//! can start a turn of its own; all of that is settled here, so that nothing after it has to know.

use super::command::warn_unlisted;
use super::lines::{self, Line};
use super::parser::{CliEvent, classify, is_resume_miss};
use crate::drivers::event::{
    AgentLine, Ask, AskId, CommandsLine, ContextNow, DriverEvent, End, ToolEnd, ToolStart, TurnEnd,
};
use clerse_protocol::{Allow, ToolKind};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

/// What one line leads to.
#[derive(Default)]
pub(crate) struct Out {
    pub events: VecDeque<DriverEvent>,
    /// To write to the CLI: answers it waits for, and questions of ours.
    pub lines: Vec<Line>,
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
    /// The asks of this turn that wait for an answer.
    asks: HashMap<AskId, OpenAsk>,
    /// How many times we asked, and the open one's id.
    asked_context: u64,
    /// The calls agents made. An agent can work on after the turn, and the CLI tells of the end of
    /// its commands as of the reply's own.
    agent_calls: HashSet<String>,
    context_request: Option<String>,
}

/// A `can_use_tool` as the CLI knows it.
pub(crate) struct OpenAsk {
    pub request_id: String,
    /// The tool's input: an allow has to repeat it.
    pub input: Value,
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
        *self = Self {
            in_turn: true,
            tools_checked: self.tools_checked,
            ask_context: self.ask_context,
            asked_context: self.asked_context,
            agent_calls: std::mem::take(&mut self.agent_calls),
            ..Default::default()
        };
    }

    /// May the running turn be interrupted? Not recorded, so not done: before the CLI has begun, and
    /// while it waits for an answer ("deny and stop" must not let it act on anything).
    pub(crate) fn can_interrupt(&self) -> bool {
        self.in_turn && self.opened && self.asks.is_empty()
    }

    /// The CLI's request behind `ask`, which is answered now. `None`: not open (any more).
    pub(crate) fn close_ask(&mut self, ask: AskId) -> Option<OpenAsk> {
        self.asks.remove(&ask)
    }

    pub(crate) fn push(&mut self, ev: CliEvent, out: &mut Out) {
        if !self.in_turn && starts_a_turn(&ev) && !self.is_of_an_agent(&ev) {
            out.events.push_back(DriverEvent::SelfTurn);
            return;
        }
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
                files,
            } => out.events.push_back(DriverEvent::ToolEnd(ToolEnd {
                id: tool_use_id,
                output: content,
                is_error,
                files: if is_error { vec![] } else { files },
            })),
            CliEvent::CanUseTool(a) => {
                let id = AskId::next();
                let open = OpenAsk {
                    request_id: a.request_id,
                    input: a.input.clone(),
                };
                self.asks.insert(id, open);
                out.events.push_back(DriverEvent::Ask(Ask {
                    id,
                    tool_id: a.tool_use_id,
                    agent: a.agent_id,
                    // An answer to these is the user's input, not a policy.
                    allow: if a.requires_user_interaction || a.kind == ToolKind::Question {
                        Allow::Once
                    } else {
                        Allow::Always
                    },
                    tool: a.tool_name,
                    kind: a.kind,
                    input: a.input,
                    files: vec![], // the input names the one file, and its change
                    details: vec![],
                    description: a.description,
                    reason: a.decision_reason,
                }));
            }
            CliEvent::OtherControl { request_id } => {
                out.lines.push(lines::unsupported_line(&request_id));
            }
            CliEvent::ControlResponse {
                request_id,
                response,
            } => {
                if self.context_request.as_deref() == Some(request_id.as_str()) {
                    self.context_request = None;
                    out.events
                        .push_back(DriverEvent::Context(response.and_then(context_now)));
                }
            }
            CliEvent::RateLimit(windows) => out.events.push_back(DriverEvent::Limits(windows)),
            CliEvent::SubagentToolUse(l) => {
                self.agent_calls.insert(l.tool_use_id.clone());
                agent(AgentLine::ToolUse(l), out);
            }
            CliEvent::SubagentToolResult(l) => agent(AgentLine::ToolResult(l), out),
            CliEvent::SubagentSaid { call, said } => agent(AgentLine::Said { call, said }, out),
            CliEvent::TaskStarted(l) => agent(AgentLine::Started(l), out),
            CliEvent::TaskProgress(l) => agent(AgentLine::Progress(l), out),
            CliEvent::TaskUpdated {
                task_id, status, ..
            } => agent(AgentLine::Updated { task_id, status }, out),
            CliEvent::TaskNotification(l) => agent(AgentLine::Notification(l), out),
            CliEvent::SubagentResult(l) => agent(AgentLine::Result(l), out),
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
            } => {
                self.in_turn = false;
                self.asks.clear();
                let end = if aborted {
                    End::Interrupted
                } else if !is_error {
                    End::Completed
                } else if !self.spoke && is_resume_miss(&text) {
                    End::SessionGone
                } else {
                    End::Failed {
                        reason: classify(is_error, api_status),
                        api_status,
                        message: if text.is_empty() {
                            "claude reported an error".into()
                        } else {
                            text.clone()
                        },
                    }
                };
                if !self.model_answered && end != End::SessionGone {
                    self.model(model, out);
                }
                let context_follows = self.ask_context && end == End::Completed;
                if context_follows {
                    // The CLI is still open for input here.
                    self.asked_context += 1;
                    let id = lines::context_request_id(self.asked_context);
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
                }));
            }
        }
    }

    /// The end of a command (or an agent) that an agent started: the CLI stays asleep.
    fn is_of_an_agent(&self, ev: &CliEvent) -> bool {
        matches!(ev, CliEvent::TaskNotification(l)
            if (l.tool_use_id.as_ref()).is_some_and(|id| self.agent_calls.contains(id)))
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

/// Something only a turn prints: outside of one, the CLI woke up by itself (a finished background
/// shell does it, recorded: `bg_idle.ndjson`). A late context answer, usage windows and the CLI's
/// bookkeeping of tasks are not.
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
        | CliEvent::CanUseTool(_)
        | CliEvent::OtherControl { .. }
        | CliEvent::TaskNotification(_)
        | CliEvent::Result { .. } => true,
        CliEvent::CommandsChanged(_)
        | CliEvent::ControlResponse { .. }
        | CliEvent::RateLimit(_)
        | CliEvent::SubagentToolUse(_)
        | CliEvent::SubagentToolResult(_)
        | CliEvent::SubagentSaid { .. }
        | CliEvent::TaskStarted(_)
        | CliEvent::TaskProgress(_)
        | CliEvent::TaskUpdated { .. }
        | CliEvent::SubagentResult(_) => false,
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
