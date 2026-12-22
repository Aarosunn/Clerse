//! A chat's subagents in the model (read only): the strip's list per chat root and what the
//! owner did with it (`chat::agents::Book`), asked for by window and kept fresh by events.

use super::*;
use crate::chat::agents::{AgentHit, Agents};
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

    /// What the chat rooted at `root` shows above its window: `None` without a subagent.
    pub fn agents_strip(&self, root: NodeId, now_ms: i64) -> Option<Agents> {
        self.agents.strip(root, now_ms)
    }

    /// A click on the strip of the chat window `win` belongs to. Nothing is sent.
    pub fn agents_hit(&mut self, win: NodeId, hit: AgentHit) {
        if let Some(root) = self.root_of(win) {
            self.agents.hit(root, hit);
        }
    }

    /// Esc: the tabs of the chat window `win` belongs to close. The chat's root when they were
    /// open.
    pub fn agents_close(&mut self, win: NodeId) -> Option<NodeId> {
        self.root_of(win).filter(|&root| self.agents.close(root))
    }

    /// Every strip's tabs close (a chat went full screen, or came back).
    pub fn agents_quiet(&mut self) {
        self.agents.quiet();
    }
}
