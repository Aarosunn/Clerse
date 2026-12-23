//! What Codex says of a thread, told as the events of a reply: text, calls, asks, the turn's end.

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
    /// Takes in one thing: a reply, or a word of the thread. Cancel safe.
    pub(super) async fn read(&mut self) {
        let looks = self.can_look && !self.looking && !self.left.is_empty();
        let Some(thread) = &mut self.thread else {
            return;
        };
        tokio::select! {
            // A turn's reply before what the turn says.
            biased;
            Some(done) = self.work.join_next() => {
                // Err: only `kill` ends one early.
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

    /// Tells the daemon what Codex did; `child`: the subagent that did it.
    fn tell(&mut self, event: Event, child: Option<&str>) {
        let event = match event {
            Event::Child { child_id, event } => return self.tell(*event, Some(&child_id)),
            Event::Ask(ask) => return self.ask(ask, child),
            Event::AskGone(number) => {
                let open = self.asks.iter().find(|(_, open)| open.number == number);
                let Some((&id, _)) = open else {
                    return; // it was answered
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
                // Of a question that waits for the next message it is empty, and stays so.
                let (output, is_error) = tool.result();
                DriverEvent::ToolEnd(ToolEnd {
                    stopped: tool.stopped(),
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
            Event::Warning(text) => DriverEvent::Warning(text),
            Event::Retrying(failure) => {
                DriverEvent::Warning(format!("Codex tries again: {}", failure.message))
            }
            Event::ResumeAt(turn) => DriverEvent::ResumeAt(turn),
            Event::TurnEnd { end, tokens, .. } => {
                return self.turn_end(end, tokens.map(usage).unwrap_or_default());
            }
            Event::Plan(steps) => DriverEvent::Plan(steps.into_iter().map(step).collect()),
            // Codex has no modes and commands to tell.
            Event::Context { max: None, .. } | Event::Mode(_) | Event::Commands(_) => return,
        };
        self.ready.push_back(event);
    }

    /// Codex may do something else from now on than the user picked. The chat never shows that as a
    /// mode of its own: its turn ends here, and the next message opens another thread.
    fn other_rights(&mut self, differs: &[String]) {
        let message = format!("Codex changed this chat's rights: {}", differs.join("; "));
        if matches!(self.phase, Phase::Starting | Phase::Running { .. }) {
            self.fail(EndReason::CliError, message.clone());
        }
        // Without its thread the turn is stopped, also one that has not started yet, and its asks
        // are refused.
        self.end(Gone {
            reason: EndReason::CliError,
            message,
        });
        self.phase = Phase::Lost;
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
            // Of a subagent that has not heard yet that its parent's turn is over, or of a turn
            // nobody sent for: there is no reply that could show it.
            return self.reply(id, Answer::Deny, None, false);
        }
        if self.stopping {
            return; // refused at the turn's end
        }
        // A subagent of Codex has no use of our tools: only the reply starts agents.
        let own = child.is_none() && self.agent_tools.is_some();
        let ours = match &ask.what {
            AskKind::Server { server, .. } => own && server == agent_tools::SERVER,
            AskKind::Question(questions) if own => {
                let call = asks::questioned(questions, &self.our_calls);
                ask.tool_id = call.map(|c| c.id.clone()).or(ask.tool_id);
                false
            }
            _ => false,
        };
        let agent = child.map(str::to_owned);
        let mut ask = asks::present(id, ask, agent, &self.folder);
        if ours {
            ask = asks::about_ours(ask, &mut self.our_calls);
        }
        self.ready.push_back(DriverEvent::Ask(ask));
    }

    fn tool_start(&mut self, tool: translate::ToolStart) {
        // Ours: an agent that starts with it is the daemon's, not one of Codex. A thread without them
        // can have a server of the user's with that name.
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
            return; // of a turn nobody sent for, or one that was given up
        }
        self.phase = Phase::Idle;
        self.images = Images::default();
        self.our_calls.clear();
        // Codex takes back its own. These are of its subagents, which are over with it.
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

    /// Tells Codex the answer to an ask. Nothing is sent for one that was answered or that Codex
    /// took back.
    ///
    /// Codex waits until it hears something. So if it cannot take a yes, or may not get it, it is
    /// told no: a yes is said once and never tried again.
    ///
    /// `words` follow the answer as a message in the running turn, if it still runs. `is_yes`: the user
    /// gave the answer. What Codex reads for one who is away ([`asks::away`]) is nobody's, and if it does
    /// not get there the question has timed out all the same.
    pub(super) fn reply(
        &mut self,
        ask: AskId,
        answer: Answer,
        words: Option<String>,
        is_yes: bool,
    ) {
        let (Some(asked), Some(thread)) = (self.asks.remove(&ask), &self.thread) else {
            return;
        };
        let words = words.map(|text| {
            let turn = match &self.phase {
                Phase::Running { turn_id } => turn_id.clone(),
                // Codex refuses a message for a turn without a name.
                Phase::Idle | Phase::Starting | Phase::Lost => String::new(),
            };
            let (connection, thread) = (self.connection.clone(), self.thread_id.clone());
            async move {
                let steered = connection
                    .steer(&thread, &turn, &[Input::Text { text }])
                    .await;
                (steered.err()).map(|e| format!("Codex did not hear why the user said no: {e}"))
            }
        });
        let say = |answer| thread.answer(&self.connection, asked.number, answer);
        let no = (answer != Answer::Deny).then(|| say(Answer::Deny));
        let said = say(answer);
        self.work.spawn(async move {
            let could_not = |e| format!("Codex could not take a no: {e}");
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
                // The ask is still open.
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

/// A subagent's own id, by which its asks name it, is that of its call.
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

/// Codex knows three states of a step. One we do not know is not said to be done.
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
