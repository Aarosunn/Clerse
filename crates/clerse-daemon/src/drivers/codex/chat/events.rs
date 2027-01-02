use super::super::asks::OurCall;
use super::super::connection::Error;
use super::super::images::Images;
use super::super::translate::{AskKind, Event, Status, usage};
use super::super::wire::{Answer, Input, PlanStep as Step};
use super::super::{asks, translate};
use super::{Asked, CodexSession, Done, GONE, Phase, failure_text};
use crate::drivers::Gone;
use crate::drivers::event::{
    AgentLine, AskId, ContextNow, DriverEvent, End, PlanStep, TaskStartedLine, ToolEnd, ToolStart,
    TurnEnd,
};
use crate::features::agent_tools;
use clerse_protocol::{EndReason, TaskStatus, ToolKind};
use serde_json::{Value, json};
use tokio::time::sleep_until;

impl CodexSession {
    pub(super) async fn read(&mut self) {
        let looks = self.can_look && !self.looking && !self.left.is_empty();
        let Some(thread) = &mut self.thread else {
            return;
        };
        tokio::select! {
            biased;
            Some(done) = self.work.join_next() => {
                if let Ok(done) = done {
                    self.done(done);
                }
            }
            said = thread.next() => match said {
                Ok(event) => self.tell(event, None),
                Err(end) => self.over(end),
            },
            _ = sleep_until(self.look_at), if looks => self.look(),
        }
    }

    fn tell(&mut self, event: Event, child: Option<&str>) {
        let event = match event {
            Event::Child { child_id, event } => return self.tell(*event, Some(&child_id)),
            Event::Ask(ask) => return self.ask(ask, child),
            Event::AskGone(number) => {
                let open = self.asks.iter().find(|(_, open)| open.number == number);
                let Some((&id, _)) = open else {
                    return;
                };
                self.asks.remove(&id);
                DriverEvent::AskGone(id)
            }
            Event::LeftRunning {
                id,
                command,
                output,
            } => return self.left_running(id, command, &output, child),
            Event::LeftOutput { id, text } => return self.left_wrote(&id, &text),
            Event::LeftEnded {
                id,
                outcome,
                exit_code,
                output,
            } => return self.left_ended(&id, outcome, exit_code, &output),
            event if child.is_some() => return self.tell_of(child.unwrap_or_default(), event),
            Event::TurnStart { turn_id } => {
                self.begun = true;
                return self.started(turn_id);
            }
            Event::SelfTurn => DriverEvent::SelfTurn,
            Event::TextStart => {
                self.said.clear();
                DriverEvent::TextStart
            }
            Event::Text(text) => {
                self.said.push_str(&text);
                DriverEvent::Text(text)
            }
            Event::Thinking(text) => DriverEvent::Thinking(text),
            Event::BlockEnd => DriverEvent::BlockEnd,
            Event::ToolStart(tool) => return self.tool_start(tool),
            Event::ToolOutput { id, text } => DriverEvent::ToolOutput { id, text },
            Event::ToolEnd(tool) => {
                self.our_calls.retain(|c| c.id != tool.id);
                let (output, is_error) = tool.result();
                DriverEvent::ToolEnd(ToolEnd {
                    stopped: tool.stopped(),
                    whole: tool.whole_result(),
                    id: tool.id,
                    output,
                    is_error,
                    files: tool.files,
                })
            }
            Event::StillRunning { ids } => DriverEvent::Warning(format!(
                "{} commands of the stopped turn may still run",
                ids.len()
            )),
            Event::Context {
                used,
                max: Some(max),
            } => DriverEvent::Context(Some(ContextNow {
                used,
                max,
                raw: json!({ "totalTokens": used, "maxTokens": max }),
            })),
            Event::Model(model) => DriverEvent::Model(model),
            Event::OtherRights(differs) => return self.other_rights(&differs),
            Event::OthersEnded(n) => DriverEvent::Notice(format!(
                "This version of Codex cannot end single commands: with the stopped turn it also \
                 ended {n} that ran on from earlier turns of the chat. Update Codex to keep those."
            )),
            Event::Warning(_) => DriverEvent::Warning("Codex warned".into()),
            Event::Retrying(kind) => DriverEvent::Warning(format!("Codex tries again: {kind:?}")),
            Event::ResumeAt(turn) => {
                if let Some(rules) = self.thread.as_ref().and_then(|t| t.knows_rules.clone()) {
                    self.app
                        .codex
                        .keep_rules_known(&self.thread_id, &turn, rules);
                }
                DriverEvent::ResumeAt(turn)
            }
            Event::TurnEnd { end, tokens, .. } => {
                return self.turn_end(end, tokens.map_or_default(usage));
            }
            Event::Plan(steps) => DriverEvent::Plan(steps.into_iter().map(step).collect()),
            Event::Context { max: None, .. } | Event::Mode(_) | Event::Commands(_) => return,
        };
        self.ready.push_back(event);
    }

    /// The chat never shows that as a mode of its own: its turn ends here, and the next message
    /// opens another thread (ADR 0029).
    fn other_rights(&mut self, differs: &[String]) {
        let what = "Codex changed this chat's rights";
        let message = format!("{what}: {}", differs.join("; "));
        if matches!(self.phase, Phase::Starting | Phase::Running { .. }) {
            eprintln!("clerse-daemon: warn: {what}");
            self.fail(EndReason::CliError, message.clone());
        }
        self.end(Gone {
            reason: EndReason::CliError,
            message,
            log: Some(what.into()),
        });
        self.leave_turn(Phase::Lost);
    }

    pub(super) fn ask(&mut self, mut ask: translate::Ask, child: Option<&str>) {
        let id = AskId::next();
        let questions = match &ask.what {
            AskKind::Question(questions) => Some(questions.clone()),
            _ => None,
        };
        let asked = Asked {
            number: ask.id,
            questions,
            by_agent: child.is_some(),
        };
        self.asks.insert(id, asked);
        if !matches!(self.phase, Phase::Starting | Phase::Running { .. }) {
            return self.reply(id, Answer::Deny, None, false);
        }
        if self.stopping {
            return;
        }
        let has_tools = self.agent_tools.is_some();
        let own = child.is_none() && has_tools;
        let childs_tool = match has_tools && child.is_some() {
            true => asks::tool_a_subagent_calls(&ask.what),
            false => None,
        };
        let mut beside = vec![];
        let ours = match &ask.what {
            AskKind::Server { server, .. } => own && server == agent_tools::SERVER,
            AskKind::Question(questions) if own => {
                let call = asks::questioned(questions, &self.our_calls);
                beside = call.map_or_default(|c| asks::beside_opening(questions, c));
                ask.tool_id = call.map(|c| c.id.clone()).or(ask.tool_id);
                false
            }
            _ => false,
        };
        let agent = child.map(str::to_owned);
        let mut ask = asks::present(id, ask, agent, &self.folder);
        ask.details.extend(beside);
        if ours {
            ask = asks::about_ours(ask, &mut self.our_calls);
        }
        agent_tools::says_nothing_is_done(&mut ask, childs_tool);
        self.ready.push_back(DriverEvent::Ask(ask));
    }

    fn tool_start(&mut self, tool: translate::ToolStart) {
        let ours = (self.agent_tools.as_ref()).and_then(|_| {
            tool.name
                .strip_prefix(agent_tools::SERVER)?
                .strip_prefix('.')
        });
        if let Some(ours) = ours
            && let Some((name, kind, input)) = agent_tools::row(ours, &tool.input)
        {
            self.our_calls.push(OurCall {
                id: tool.id.clone(),
                tool: ours.to_owned(),
                input: tool.input,
                asked: false,
            });
            return self.ready.push_back(DriverEvent::ToolStart(ToolStart {
                id: tool.id,
                name: name.into(),
                kind,
                input,
            }));
        }
        let agent = (tool.kind == ToolKind::Agent).then(|| agent_started(&tool.id));
        self.ready.push_back(DriverEvent::ToolStart(ToolStart {
            id: tool.id,
            name: tool.name,
            kind: tool.kind,
            input: tool.input,
        }));
        self.ready.extend(agent);
    }

    fn turn_end(&mut self, end: translate::TurnEnd, usage: Value) {
        if !matches!(self.phase, Phase::Starting | Phase::Running { .. }) {
            return;
        }
        self.leave_turn(Phase::Idle);
        self.images = Images::default();
        self.our_calls.clear();
        for ask in self.asks.keys().copied().collect::<Vec<_>>() {
            self.reply(ask, Answer::Deny, None, false);
        }
        let mut text = std::mem::take(&mut self.said);
        let end = match end {
            translate::TurnEnd::Completed => End::Completed,
            translate::TurnEnd::Interrupted => End::Interrupted,
            translate::TurnEnd::Failed(failure) => {
                text = failure_text(&self.app, &self.cli, &failure);
                End::Failed {
                    reason: failure.kind.end_reason(),
                    api_status: None,
                    message: text.clone(),
                    log: None,
                }
            }
        };
        self.ready.push_back(DriverEvent::TurnEnd(TurnEnd {
            end,
            text,
            session_id: Some(self.thread_id.clone()),
            usage,
            denied: 0,
            cost_turn: None,
            cost_session: None,
            context_follows: false,
            unsent: false,
        }));
    }

    pub(super) fn reply(
        &mut self,
        ask: AskId,
        answer: Answer,
        words: Option<String>,
        is_yes: bool,
    ) {
        let Some(asked) = self.asks.remove(&ask) else {
            return;
        };
        let words = words.map(|text| (text, self.turn_id()));
        let Some(thread) = &self.thread else {
            return;
        };
        let words = words.map(|(text, turn)| {
            let (connection, thread) = (self.connection.clone(), self.thread_id.clone());
            async move {
                let not_heard = "Codex did not hear why the user said no";
                let Ok(turn) = turn.await else {
                    return Some(format!("{not_heard}: its turn ended before Codex named it"));
                };
                let steered = connection
                    .steer(&thread, &turn, &[Input::Text { text }])
                    .await;
                (steered.err()).map(|e| format!("{not_heard}: {}", e.for_log("the agent")))
            }
        });
        let say = |answer| thread.answer(&self.connection, asked.number, answer);
        let no = (answer != Answer::Deny).then(|| say(Answer::Deny));
        let said = say(answer);
        self.work.spawn(async move {
            let could_not =
                |e: Error| format!("Codex could not take a no: {}", e.for_log("the agent"));
            let Some(no) = no else {
                return Done::Answered(match (said.await, words) {
                    (Ok(()), Some(words)) => words.await,
                    (Ok(()) | Err(Error::AskGone | Error::Closed(_)), _) => None,
                    (Err(e), _) => Some(could_not(e)),
                });
            };
            let (told_no, why) = match said.await {
                Ok(()) => return Done::Answered(None),
                Err(Error::AskGone | Error::Closed(_)) => (false, None),
                Err(e) => match no.await {
                    Ok(()) => {
                        let what = if is_yes { "yes" } else { "answer" };
                        let why = format!("Codex could not take the {what}; it was told no: {e}");
                        (true, Some(why))
                    }
                    Err(Error::AskGone | Error::Closed(_)) => (false, None),
                    Err(e) => (false, Some(could_not(e))),
                },
            };
            if !is_yes {
                return Done::Answered(why);
            }
            let why = why.unwrap_or_else(|| GONE.into());
            Done::NotSaid { ask, told_no, why }
        });
    }
}

pub(super) fn agent_started(id: &str) -> DriverEvent {
    DriverEvent::Agent(AgentLine::Started(TaskStartedLine {
        task_id: Some(id.to_owned()),
        tool_use_id: Some(id.to_owned()),
        description: None,
        subagent_type: None,
        task_type: None,
        background: false,
    }))
}

pub(super) fn step(step: Step) -> PlanStep {
    let status = match step.status {
        Status::InProgress => TaskStatus::InProgress,
        Status::Completed => TaskStatus::Completed,
        Status::Pending
        | Status::Failed
        | Status::Declined
        | Status::Interrupted
        | Status::Unknown => TaskStatus::Pending,
    };
    PlanStep {
        text: step.text,
        status,
    }
}
