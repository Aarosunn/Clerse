//! The commands that run on after their turn: told as background shells, looked for and ended.

use super::super::connection::Error;
use super::super::images;
use super::super::left::{Left, Stop as Ending};
use super::super::translate::{Event, ToolOutcome};
use super::{CodexSession, Done, LOOK_AFTER_STOP, LOOK_EVERY, agent_started};
use crate::drivers::event::{
    AgentLine, BackgroundLine, DriverEvent, Said, SubagentToolResultLine, SubagentToolUseLine,
};
use clerse_protocol::{ShellStatus, ToolKind};
use std::collections::{BTreeSet, HashMap, HashSet};
use tokio::time::Instant;

impl CodexSession {
    /// The command of the call `id` runs on without its turn: from now on it is a background shell.
    pub(super) fn left_running(
        &mut self,
        id: String,
        command: String,
        output: &str,
        child: Option<&str>,
    ) {
        if !self.is_chat || self.left.contains_key(&id) {
            return;
        }
        let thread = child.unwrap_or(&self.thread_id);
        let folder = images::folder(&self.app.data_dir);
        let (mut left, path) = match Left::new(thread, &folder) {
            Ok((left, path)) => (left, Some(path)),
            Err(e) => {
                let left = Left::without_file(thread);
                self.warn(format!("what a command writes is not kept: {e}"));
                (left, None)
            }
        };
        let written = left.wrote(output);
        if self.left.is_empty() {
            self.look_at = Instant::now() + LOOK_EVERY;
        }
        self.left.insert(id.clone(), left);
        self.background(BackgroundLine::Started {
            task: id.clone(),
            shell: Some((id.clone(), command)),
        });
        if let Some(path) = path {
            self.background(BackgroundLine::Output {
                task: id,
                path,
                ours: true,
            });
        }
        self.kept(written);
    }

    pub(super) fn left_wrote(&mut self, id: &str, text: &str) {
        if let Some(left) = self.left.get_mut(id) {
            let written = left.wrote(text);
            self.kept(written);
        }
    }

    fn kept(&mut self, written: std::io::Result<()>) {
        if let Err(e) = written {
            self.warn(format!("what a command writes is not kept any more: {e}"));
        }
    }

    /// Codex says how it ended. One that it ended itself has the exit code -1 (after `terminate`) or
    /// that of a signal (after `clean`): after a Stop of the user's that is `stopped`. A code of its
    /// own means that it was over before the Stop reached it.
    pub(super) fn left_ended(
        &mut self,
        id: &str,
        outcome: ToolOutcome,
        code: Option<i64>,
        output: &str,
    ) {
        let Some(left) = self.left.get_mut(id) else {
            return;
        };
        // A process has no exit code below 0.
        let code = code.filter(|c| *c >= 0);
        let its_own = code.is_some_and(|c| c < 128);
        let stopped = left.stop != Ending::No && !its_own
            || matches!(outcome, ToolOutcome::Stopped | ToolOutcome::Declined);
        let written = left.wrote_in_all(output);
        self.kept(written);
        let (status, code) = match (outcome, code) {
            _ if stopped => (ShellStatus::Stopped, None),
            (ToolOutcome::Done, None) | (_, Some(0)) => (ShellStatus::Done, code),
            (ToolOutcome::Unknown, None) => (ShellStatus::Unknown, None),
            _ => (ShellStatus::Failed, code),
        };
        self.over_with(id, status, code.and_then(|c| i32::try_from(c).ok()));
    }

    fn over_with(&mut self, id: &str, status: ShellStatus, exit_code: Option<i32>) {
        if self.left.remove(id).is_some() {
            self.background(BackgroundLine::Ended {
                task: id.to_owned(),
                status,
                exit_code,
                output: None,
            });
        }
    }

    fn background(&mut self, line: BackgroundLine) {
        self.ready.push_back(DriverEvent::Background(line));
    }

    pub(super) fn end_asked(&mut self, id: String, reply: Result<(), Error>) {
        let Some(left) = self.left.get_mut(&id) else {
            return; // it is over
        };
        match reply {
            Ok(()) if self.can_look => {
                left.stop = Ending::Asked;
                self.look_at = Instant::now() + LOOK_AFTER_STOP;
            }
            // This Codex has no list to look at: nobody saw it end.
            Ok(()) => self.over_with(&id, ShellStatus::Unknown, None),
            Err(Error::Closed(_)) => {} // it ends with its process, which the thread says next
            Err(e) => {
                let why = match e.not_served() {
                    true => "this version of Codex cannot end a single command; it still runs. \
                             Update Codex, or end it in a terminal"
                        .into(),
                    false => format!("{e}; it may still run"),
                };
                self.not_ended(id, why);
            }
        }
    }

    fn not_ended(&mut self, id: String, why: String) {
        if let Some(left) = self.left.get_mut(&id) {
            left.stop = Ending::No;
            self.background(BackgroundLine::NotEnded { task: id, why });
        }
    }

    /// Asks Codex what still runs, in each thread that left something.
    pub(super) fn look(&mut self) {
        self.looking = true;
        self.look_at = Instant::now() + LOOK_EVERY;
        let threads: BTreeSet<_> = self.left.values().map(|l| l.thread.clone()).collect();
        for thread in threads {
            let asked = (self.left.iter())
                .filter(|(_, l)| l.thread == thread && l.stop == Ending::Asked)
                .map(|(id, _)| id.clone())
                .collect();
            let connection = self.connection.clone();
            self.work.spawn(async move {
                let runs = connection.left_running(&thread).await;
                Done::Looked {
                    thread,
                    asked,
                    runs,
                }
            });
        }
    }

    /// Codex lists what runs. A command that it lists no more is over, though it may be about to say
    /// how: so that counts the second time, or at once after a Stop.
    pub(super) fn looked(
        &mut self,
        thread: &str,
        asked: &[String],
        runs: Result<HashMap<String, String>, Error>,
    ) {
        self.looking = false;
        let runs: HashSet<String> = match runs {
            Ok(runs) => runs.into_keys().collect(),
            Err(Error::Closed(_)) => return, // the thread says next that all is over
            Err(e) => {
                self.can_look &= !e.not_served();
                self.warn(format!("Codex did not say which commands still run: {e}"));
                // A Stop must get its answer.
                for id in asked {
                    let why = "Codex did not say whether it has ended; it may still run";
                    self.not_ended(id.clone(), why.into());
                }
                return;
            }
        };
        let here: Vec<_> = (self.left.iter())
            .filter(|(_, l)| l.thread == thread)
            .map(|(id, _)| id.clone())
            .collect();
        for id in here {
            let was_asked = asked.contains(&id);
            let Some(left) = self.left.get_mut(&id) else {
                continue;
            };
            let missing = !runs.contains(&id);
            match (missing, was_asked) {
                (true, true) => self.over_with(&id, ShellStatus::Stopped, None),
                (true, false) if left.missing => self.over_with(&id, ShellStatus::Unknown, None),
                (false, true) => {
                    self.not_ended(id, "Codex was asked to end it, and it still runs".into());
                }
                _ => left.missing = missing,
            }
        }
    }

    /// What the subagent `agent` does goes into its own chat.
    pub(super) fn tell_of(&mut self, agent: &str, event: Event) {
        let call = agent.to_owned();
        let said = match event {
            Event::ToolStart(tool) => {
                let started = (tool.kind == ToolKind::Agent).then(|| agent_started(&tool.id));
                let line = AgentLine::ToolUse(Box::new(SubagentToolUseLine {
                    parent_tool_use_id: call.clone(),
                    tool_use_id: tool.id,
                    name: tool.name,
                    kind: tool.kind,
                    input: tool.input,
                    model: None,
                    agent_id: Some(call),
                    subagent_type: None,
                    task_description: None,
                }));
                self.ready.push_back(DriverEvent::Agent(line));
                self.ready.extend(started);
                return;
            }
            Event::ToolEnd(tool) => {
                let (content, is_error) = tool.result();
                let line = AgentLine::ToolResult(SubagentToolResultLine {
                    parent_tool_use_id: call,
                    stopped: tool.stopped(),
                    tool_use_id: tool.id,
                    content,
                    is_error,
                    files: tool.files,
                });
                self.ready.push_back(DriverEvent::Agent(line));
                return;
            }
            Event::TextStart => Said::TextStart,
            Event::Text(text) => Said::Text(text),
            Event::Thinking(text) => Said::Thinking(text),
            Event::BlockEnd => Said::BlockEnd,
            Event::ToolOutput { id, text } => Said::ToolOutput { id, text },
            // Its turns are its parent's doing, and its context is its own.
            _ => return,
        };
        let line = AgentLine::Said { call, said };
        self.ready.push_back(DriverEvent::Agent(line));
    }
}
