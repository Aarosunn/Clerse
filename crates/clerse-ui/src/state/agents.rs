//! A chat's subagents in the model (read only): the list per chat root (`chat::agents::Book`),
//! asked for by window and kept fresh by events.

use super::*;
use clerse_protocol::{Agent, AgentId};

impl Model {
    /// The agents started in chat `root`, oldest first.
    pub fn agents_of(&self, root: NodeId) -> &[Agent] {
        self.agents.of(root)
    }

    pub fn agent(&self, id: AgentId) -> Option<&Agent> {
        self.agents.find(id)
    }

    /// The read of the subagents of the chat window `win` belongs to, once per chat and
    /// connection (when the window is first shown); `agent_updated` keeps the list fresh.
    pub fn agents_request(&mut self, win: NodeId) -> Option<Call> {
        let root = self.root_of(win)?;
        self.agents.request(root, self.connected)
    }
}
