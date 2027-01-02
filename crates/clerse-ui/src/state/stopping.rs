use super::*;
use clerse_protocol::{AgentId, AgentStatus, ShellId, ShellStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stoppable {
    Agent(AgentId),
    Shell(ShellId),
}

impl Model {
    pub(super) fn say_stopping(&mut self, what: Stoppable, name: &str) {
        self.status = format!("stopping {name}");
        self.stopping = Some((what, self.status.clone()));
    }

    pub(super) fn unsay_stopping_once_ended(&mut self) {
        let ended = |(what, _): &(Stoppable, String)| !self.still_runs(*what);
        if self.stopping.as_ref().is_some_and(ended) {
            let line = self.stopping.take().map(|(_, line)| line);
            self.unsay(line);
        }
    }

    fn still_runs(&self, what: Stoppable) -> bool {
        match what {
            Stoppable::Agent(id) => {
                (self.agent(id)).is_some_and(|a| a.status == AgentStatus::Running)
            }
            Stoppable::Shell(id) => {
                (self.known_shell(id)).is_some_and(|s| s.status == ShellStatus::Running)
            }
        }
    }
}
