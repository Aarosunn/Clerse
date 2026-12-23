//! When each running reply was last heard of. A line that the CLI lost leaves a reply running for
//! ever; the chat then says since when nothing came (`derive::quiet`).

use super::*;

/// Unix ms. Replies in the own chats of agents whose windows are open are included.
#[derive(Default)]
pub(super) struct Heard(HashMap<NodeId, i64>);

impl Heard {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn forget(&mut self, ids: impl Iterator<Item = NodeId>) {
        for id in ids {
            self.0.remove(&id);
        }
    }

    fn again(&mut self, id: NodeId, now_ms: i64) {
        if let Some(at) = self.0.get_mut(&id) {
            *at = now_ms;
        }
    }
}

impl Model {
    /// `None`: not running, or not connected.
    pub fn heard_at(&self, id: NodeId) -> Option<i64> {
        self.heard.0.get(&id).copied()
    }

    /// Before `ev` is applied: that forgets the request it answers.
    pub fn hear(&mut self, ev: &Event, now_ms: i64) {
        let id = match ev {
            Event::NodeCreated { node } | Event::NodeUpdated { node } => {
                let agent = node.content.agent_id;
                if node.status != NodeStatus::Streaming {
                    self.heard.0.remove(&node.id);
                } else if Some(node.project_id) == self.project
                    && agent.is_none_or(|a| self.agent_chats.keeps(a))
                {
                    self.heard.0.insert(node.id, now_ms);
                }
                if agent.is_none() {
                    return;
                }
                node.id
            }
            Event::Result { node_id, .. } => {
                self.heard.0.remove(node_id);
                return;
            }
            Event::AssistantDelta { node_id, .. }
            | Event::ThinkingDelta { node_id, .. }
            | Event::Compaction { node_id, .. }
            | Event::ContextFill { node_id, .. }
            | Event::ToolComing { node_id, .. }
            | Event::ToolUse { node_id, .. }
            | Event::ToolResult { node_id, .. }
            | Event::ToolOutput { node_id, .. }
            | Event::PlanUpdated { node_id, .. } => *node_id,
            Event::AgentUpdated { agent } => return self.hear_agent(agent.clone(), now_ms),
            Event::ShellUpdated { shell } => shell.parent_node_id,
            Event::ControlRequest(req) => return self.hear_request(&req.clone(), now_ms),
            Event::PermissionResolved { request_id, .. } => {
                let mut asked = self.permissions.iter().chain(&self.answered);
                if let Some(req) = asked.find(|r| r.request_id == *request_id).cloned() {
                    self.hear_request(&req, now_ms);
                }
                return;
            }
            _ => return,
        };
        self.heard.again(id, now_ms);
        if self.index_of(id).is_some() {
            return;
        }
        for id in self.waiting_for_agents() {
            self.heard.0.insert(id, now_ms);
        }
    }

    /// A message of an agent's own chat does not say which agent's: each reply that waits for one
    /// counts as heard.
    fn waiting_for_agents(&self) -> Vec<NodeId> {
        let waits = |id: &NodeId| self.agents.any_running_of(*id);
        self.heard.0.keys().copied().filter(waits).collect()
    }

    /// The chats whose windows `ev` can change, each by one of its messages; `None`: any. Asked
    /// before `ev` is applied: that forgets the request it answers.
    pub fn touches(&self, ev: &Event) -> Option<Vec<NodeId>> {
        let of = |id: NodeId| match self.index_of(id) {
            Some(_) => vec![id],
            None => self.waiting_for_agents(),
        };
        // Beside its chat: when that one's first message is gone, the replies stand in a chat of
        // another name.
        let agent = |a: &clerse_protocol::Agent| -> Vec<NodeId> {
            let chat = std::iter::once(a.chat_id);
            chat.chain(self.replies_above(a)).collect()
        };
        let asked = |req: &PermissionRequest| {
            let mut of = match req.agent_id {
                None => vec![],
                Some(id) => agent(self.agents.find(id)?),
            };
            of.push(req.node_id);
            Some(of)
        };
        let shown = |id: NodeId, call: Option<&str>| -> Vec<NodeId> {
            let of_it = self.views.iter().filter(|v| {
                let shows = v.item.tool_use_id.as_deref();
                v.item.node_id == Some(id)
                    && shows.is_some_and(|t| call.is_none_or(|call| call == t))
            });
            of_it.filter_map(|v| v.linked_id).collect()
        };
        match ev {
            Event::NodeCreated { node } | Event::NodeUpdated { node } => {
                let mut chats = match node.content.agent_id {
                    None => vec![node.id],
                    Some(_) => of(node.id),
                };
                chats.extend(shown(node.id, None));
                Some(chats)
            }
            Event::ToolUse {
                node_id, id: call, ..
            }
            | Event::ToolResult {
                node_id,
                tool_use_id: call,
                ..
            } => {
                let mut chats = of(*node_id);
                chats.extend(shown(*node_id, Some(call)));
                Some(chats)
            }
            Event::AssistantDelta { node_id, .. }
            | Event::ThinkingDelta { node_id, .. }
            | Event::Compaction { node_id, .. }
            | Event::ContextFill { node_id, .. }
            | Event::ToolComing { node_id, .. }
            | Event::ToolOutput { node_id, .. }
            | Event::Result { node_id, .. }
            | Event::PlanUpdated { node_id, .. } => Some(of(*node_id)),
            Event::ChatModeUpdated { node_id, .. } => Some(vec![*node_id]),
            Event::Error { node_id, .. } => Some(node_id.map_or(vec![], of)),
            Event::ControlRequest(req) => {
                let mut shown = self.permissions.iter();
                let namesake = shown.find(|r| r.request_id == req.request_id);
                (namesake.is_none_or(|r| r.node_id == req.node_id && r.agent_id == req.agent_id))
                    .then(|| asked(req))?
            }
            Event::PermissionDeadline { request_id, .. }
            | Event::PermissionResolved { request_id, .. } => {
                let mut known = self.permissions.iter().chain(&self.answered);
                asked(known.find(|r| r.request_id == *request_id)?)
            }
            Event::AgentUpdated { agent: a } => Some(agent(a)),
            Event::ShellUpdated { shell } => {
                let mut of = of(shell.parent_node_id);
                of.push(shell.chat_id);
                Some(of)
            }
            Event::AsideDelta { .. }
            | Event::AsideUpdated { .. }
            | Event::AsideDeleted { .. }
            | Event::ContextUsage { .. }
            | Event::UsageUpdated { .. }
            | Event::ProjectActivity { .. }
            | Event::ChatCommandsUpdated { .. } => Some(vec![]),
            Event::NodeDeleted { .. }
            | Event::ChatCleared { .. }
            | Event::ViewUpdated { .. }
            | Event::ViewDeleted { .. }
            | Event::ProjectUpdated { .. }
            | Event::CollectionsUpdated { .. }
            | Event::AllowRulesUpdated { .. }
            | Event::FolderAnswered(_)
            | Event::AccountsUpdated { .. } => None,
        }
    }

    /// Heard are its own reply and each one that waits for it.
    fn hear_agent(&mut self, agent: clerse_protocol::Agent, now_ms: i64) {
        let own = self.agent_chat(agent.id).iter().map(|n| n.id);
        let ids: Vec<NodeId> = own.chain(self.replies_above(&agent)).collect();
        for id in ids {
            self.heard.again(id, now_ms);
        }
    }

    fn hear_request(&mut self, req: &PermissionRequest, now_ms: i64) {
        match req.agent_id.and_then(|id| self.agents.find(id)).cloned() {
            Some(agent) => self.hear_agent(agent, now_ms),
            None => self.heard.again(req.node_id, now_ms),
        }
    }

    pub fn hear_running(&mut self, now_ms: i64) {
        if !self.connected {
            return;
        }
        for n in self.nodes.iter().chain(self.agent_chats.nodes()) {
            if n.status == NodeStatus::Streaming && n.role == Role::Assistant {
                self.heard.0.entry(n.id).or_insert(now_ms);
            }
        }
    }

    /// Its own request, or that of an agent it waits for.
    pub fn stops(&self, req: &PermissionRequest, n: &Node) -> bool {
        let agent = req.agent_id.and_then(|id| self.agents.find(id));
        let Some(agent) = agent else {
            return req.node_id == n.id;
        };
        let own = |a: &clerse_protocol::Agent| Some(a.id) == n.content.agent_id;
        (self.up_from(agent)).any(|a| own(a) || a.parent_node_id == n.id)
    }

    fn replies_above<'a>(
        &'a self,
        agent: &'a clerse_protocol::Agent,
    ) -> impl Iterator<Item = NodeId> + 'a {
        self.up_from(agent).map(|a| a.parent_node_id)
    }

    /// The outermost last.
    fn up_from<'a>(
        &'a self,
        agent: &'a clerse_protocol::Agent,
    ) -> impl Iterator<Item = &'a clerse_protocol::Agent> {
        let outer = |a: &&'a clerse_protocol::Agent| self.agents.find(a.parent_agent_id?);
        std::iter::successors(Some(agent), outer).take(17)
    }
}
