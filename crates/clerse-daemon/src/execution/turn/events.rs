use super::{Then, Turn, add_own_turn};
use crate::control::permissions;
use crate::data::store::now_ms;
use crate::drivers::event::{AgentLine, DriverEvent, FromPhone, ToolEnd, ToolStart, Woke};
use crate::execution::reply;
use crate::features::agents::CallOver;
use crate::features::{agent_tools, commands, context, plan, usage};
use clerse_protocol::{Event, NodeStatus, ToolKind};

impl Turn {
    pub(super) fn handle(&mut self, ev: DriverEvent) -> Then {
        match ev {
            DriverEvent::Opened { session_id } => {
                if self.node.claude_session_id.as_ref() != Some(&session_id) {
                    self.node.claude_session_id = Some(session_id);
                    self.save();
                }
            }
            DriverEvent::Model(m) => {
                if self.node.content.model.as_ref() != Some(&m) {
                    self.node.content.model = Some(m);
                    self.save();
                    self.emit(Event::NodeUpdated {
                        node: self.node.clone(),
                    });
                }
                self.follow();
            }
            DriverEvent::TextStart => reply::start_text(&self.app, &mut self.node),
            DriverEvent::Text(t) => reply::push_text(&self.app, &mut self.node, t),
            DriverEvent::Thinking(t) => reply::push_thinking(&self.app, &mut self.node, t),
            DriverEvent::BlockEnd => reply::end_block(&self.app, &mut self.node),
            DriverEvent::Compaction(now) => reply::compact(&self.app, &mut self.node, now),
            DriverEvent::Filled(tokens) => {
                if self.node.content.context_tokens.replace(tokens) != Some(tokens) {
                    self.app.store.set_live_context(self.node.id, tokens);
                    self.emit(Event::ContextFill {
                        node_id: self.node.id,
                        tokens,
                    });
                }
            }
            DriverEvent::ToolComing(tool) => reply::coming(&self.app, &mut self.node, tool),
            DriverEvent::ToolStart(tool) => self.tool_start(tool),
            DriverEvent::ToolOutput { id, text } => self.emit(Event::ToolOutput {
                node_id: self.node.id,
                id,
                text,
            }),
            DriverEvent::ToolEnd(tool) => self.tool_end(tool),
            DriverEvent::Ask(ask) => self.ask(ask),
            DriverEvent::AskGone(ask) => permissions::withdraw(&self.app, ask),
            DriverEvent::PhoneAnswered(ask) => self.phone_answered(ask),
            DriverEvent::YesNotSaid { ask, told_no, why } => self.yes_not_said(ask, told_no, &why),
            DriverEvent::Agent(line) => {
                let asked = match &line {
                    AgentLine::ToolUse(l) => self.early_permission(&l.tool_use_id),
                    AgentLine::ToolResult(l) => {
                        self.asks.call_over(&l.tool_use_id);
                        None
                    }
                    _ => None,
                };
                (self.agents).on_event(&self.app, line, self.setup.cwd(), asked);
            }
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
                    context::keep(&self.app, &self.node, now, None);
                }
                if self.ctx_deadline.take().is_some() {
                    return Then::Leave;
                }
            }
            DriverEvent::ResumeAt(at) => self.resume_at = Some(at),
            DriverEvent::TurnEnd(end) => return self.turn_end(end),
            DriverEvent::SelfTurn => return Then::Woken,
            DriverEvent::Woken(woke) if self.over() => return Then::Own(woke),
            DriverEvent::Woken(Woke::Phone(message)) => self.quote_phone(&message),
            DriverEvent::Woken(_) => {
                if let Some(agent) = &mut self.spawned {
                    agent.held.next_turn();
                }
            }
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
            DriverEvent::Notice(text) => reply::notice(&self.app, self.project_id, text),
        }
        Then::Read
    }

    pub(super) fn quote_phone(&mut self, message: &FromPhone) {
        reply::end_block(&self.app, &mut self.node);
        reply::start_text(&self.app, &mut self.node);
        reply::push_text(&self.app, &mut self.node, message.quoted());
        reply::end_block(&self.app, &mut self.node);
    }

    fn over(&self) -> bool {
        self.node.status != NodeStatus::Streaming
    }

    fn tool_start(&mut self, tool: ToolStart) {
        let ours = agent_tools::acting_tool_of(&tool.name);
        if reply::tool_again(&self.app, &mut self.node, &tool) {
            if let Some(calls) = &self.calls {
                match ours {
                    Some(ours) => calls.made_with(&tool.id, ours, &tool.input),
                    None => calls.ended(&tool.id),
                }
            }
            return self.follow();
        }
        let permission = self.early_permission(&tool.id);
        let shown = (ours.is_some() || tool.kind == ToolKind::Agent)
            .then(|| (tool.id.clone(), tool.input.clone()));
        reply::start_tool(&self.app, &mut self.node, tool, permission);
        match (shown, ours, &self.calls) {
            (Some((call, input)), Some(tool), Some(calls)) => calls.made(&call, tool, &input),
            (Some((call, input)), None, _) => {
                let agent = self.agents.on_spawn(&call, &input, now_ms());
                self.agents.publish(&self.app, agent);
            }
            _ => {}
        }
        self.follow();
    }

    pub(super) fn follow(&mut self) {
        if let Some(agent) = &mut self.spawned {
            agent.follow(&self.app, &self.node, self.setup.cwd());
        }
    }

    pub(super) fn start_no_more(&mut self) {
        if let Some(calls) = self.calls.take() {
            calls.over();
        }
        self.app.close_starts(self.node.id);
    }

    fn tool_end(&mut self, tool: ToolEnd) {
        let call = tool.id.clone();
        let over = CallOver::of(tool.is_error, tool.stopped, &tool.output);
        self.asks.call_over(&call);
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
}
