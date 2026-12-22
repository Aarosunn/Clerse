//! When each running reply was last heard of. A line that the CLI lost leaves a reply running for
//! ever; the chat then says since when nothing came (`derive::quiet`).

use super::*;

/// The last event of each running reply of the open project (unix ms).
#[derive(Default)]
pub(super) struct Heard(HashMap<NodeId, i64>);

impl Heard {
    /// Another project, or a lost socket: what comes meanwhile is not heard.
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

impl Model {
    /// When something last came of the running reply `id`; `None`: not running, or not connected.
    pub fn heard_at(&self, id: NodeId) -> Option<i64> {
        self.heard.0.get(&id).copied()
    }

    /// Event `ev` came at `now_ms`. Before it is applied: that forgets the request it answers.
    pub fn hear(&mut self, ev: &Event, now_ms: i64) {
        let id = match ev {
            Event::NodeCreated { node } | Event::NodeUpdated { node }
                if node.content.agent_id.is_none() =>
            {
                if node.status != NodeStatus::Streaming {
                    self.heard.0.remove(&node.id);
                } else if Some(node.project_id) == self.project {
                    self.heard.0.insert(node.id, now_ms);
                }
                return;
            }
            Event::Result { node_id, .. } => {
                self.heard.0.remove(node_id);
                return;
            }
            Event::NodeCreated { node } | Event::NodeUpdated { node } => node.id,
            Event::AssistantDelta { node_id, .. }
            | Event::ThinkingDelta { node_id, .. }
            | Event::ToolUse { node_id, .. }
            | Event::ToolResult { node_id, .. }
            | Event::ToolOutput { node_id, .. }
            | Event::PlanUpdated { node_id, .. } => *node_id,
            Event::AgentUpdated { agent } => self.reply_of(agent),
            Event::ShellUpdated { shell } => shell.parent_node_id,
            Event::ControlRequest(req) => self.asked_in(req),
            Event::PermissionResolved { request_id, .. } => {
                let mut asked = self.permissions.iter().chain(&self.answered);
                match asked.find(|r| r.request_id == *request_id) {
                    Some(req) => self.asked_in(req),
                    None => return,
                }
            }
            _ => return,
        };
        if self.index_of(id).is_some() {
            if let Some(at) = self.heard.0.get_mut(&id) {
                *at = now_ms;
            }
            return;
        }
        // A message of an agent's own chat does not say which agent's: each reply that waits for
        // one counts as heard, so that none is called silent wrongly.
        let waits = |id: &NodeId| self.agents.any_running_of(*id);
        let waiting: Vec<NodeId> = self.heard.0.keys().copied().filter(waits).collect();
        for id in waiting {
            self.heard.0.insert(id, now_ms);
        }
    }

    /// The running replies that an answer brought count from `now_ms`.
    pub fn hear_running(&mut self, now_ms: i64) {
        if !self.connected {
            return;
        }
        for n in &self.nodes {
            if n.status == NodeStatus::Streaming && n.role == Role::Assistant {
                self.heard.0.entry(n.id).or_insert(now_ms);
            }
        }
    }

    /// The reply of a chat that request `req` stops: its agents' requests stop it too.
    pub fn asked_in(&self, req: &PermissionRequest) -> NodeId {
        let agent = req.agent_id.and_then(|id| self.agents.find(id));
        agent.map_or(req.node_id, |a| self.reply_of(a))
    }

    /// The reply of a chat that `agent`, or the first of the agents it hangs under, was started by.
    fn reply_of(&self, agent: &clerse_protocol::Agent) -> NodeId {
        let mut a = agent;
        // Each is an outer one; as many steps as there can be levels, should the ids go round.
        for _ in 0..16 {
            match a.parent_agent_id.and_then(|id| self.agents.find(id)) {
                Some(outer) => a = outer,
                None => break,
            }
        }
        a.parent_node_id
    }
}
