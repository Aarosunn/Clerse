use super::*;
use clerse_protocol::{AgentId, EventMsg};

const AGENT_CHAIN_MAX: usize = 17;

#[derive(Default)]
pub(super) struct Heard {
    running: HashMap<NodeId, i64>,
    agents: HashMap<AgentId, i64>,
}

impl Heard {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn forget(&mut self, ids: impl Iterator<Item = NodeId>) {
        for id in ids {
            self.running.remove(&id);
        }
    }

    fn again(&mut self, who: Speaker, now_ms: i64) {
        match who {
            Speaker::Agent(id) => {
                self.agents.insert(id, now_ms);
            }
            Speaker::Reply(id) => {
                if let Some(at) = self.running.get_mut(&id) {
                    *at = now_ms;
                }
            }
        }
    }
}

enum Speaker {
    Agent(AgentId),
    Reply(NodeId),
}

impl Speaker {
    fn of(agent: Option<AgentId>, reply: NodeId) -> Self {
        agent.map_or(Self::Reply(reply), Self::Agent)
    }

    fn asks(req: &PermissionRequest) -> Self {
        Self::of(req.agent_id, req.node_id)
    }
}

impl Model {
    pub fn heard_at(&self, id: NodeId) -> Option<i64> {
        let own = *self.heard.running.get(&id)?;
        let itself = self.message(id).and_then(|n| n.content.agent_id);
        let under = (self.agents.all())
            .filter(|a| self.replies_above(a).any(|reply| reply == id))
            .map(|a| a.id);
        let agents = under.chain(itself);
        let heard = agents.filter_map(|a| self.heard.agents.get(&a).copied());
        Some(heard.fold(own, i64::max))
    }

    pub fn hear(&mut self, msg: &EventMsg, now_ms: i64) {
        let who = match &msg.event {
            Event::NodeCreated { node } | Event::NodeUpdated { node } => {
                if node.status != NodeStatus::Streaming {
                    self.heard.running.remove(&node.id);
                } else if Some(node.project_id) == self.project
                    && (node.content.agent_id).is_none_or(|a| self.agent_chats.keeps(a))
                {
                    self.heard.running.insert(node.id, now_ms);
                }
                Speaker::of(msg.from_agent, node.id)
            }
            Event::Result { node_id, .. } => {
                self.heard.running.remove(node_id);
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
            | Event::PlanUpdated { node_id, .. } => Speaker::of(msg.from_agent, *node_id),
            Event::AgentUpdated { agent } => Speaker::Agent(agent.id),
            Event::ShellUpdated { shell } => self.started(shell),
            Event::ControlRequest(req) => Speaker::asks(req),
            Event::PermissionResolved { request_id, .. } => {
                let mut asked = self.permissions.iter().chain(&self.answered);
                match asked.find(|r| r.request_id == *request_id) {
                    Some(req) => Speaker::asks(req),
                    None => return,
                }
            }
            _ => return,
        };
        self.heard.again(who, now_ms);
    }

    fn started(&self, shell: &clerse_protocol::Shell) -> Speaker {
        let reply = shell.parent_node_id;
        Speaker::of(self.agents.of_reply(reply).map(|a| a.id), reply)
    }

    pub fn touches(&self, msg: &EventMsg) -> Option<Vec<NodeId>> {
        let agent = |a: &clerse_protocol::Agent| -> Vec<NodeId> {
            let chat = std::iter::once(a.chat_id);
            chat.chain(self.replies_above(a)).collect()
        };
        let chats_of = |who: Speaker| match who {
            Speaker::Reply(id) => vec![id],
            Speaker::Agent(id) => self.agents.find(id).map_or(vec![], agent),
        };
        let of = |id: NodeId| chats_of(Speaker::of(msg.from_agent, id));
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
        match &msg.event {
            Event::NodeCreated { node } | Event::NodeUpdated { node } => {
                let mut chats = of(node.id);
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
                let mut chats = chats_of(self.started(shell));
                chats.push(shell.chat_id);
                Some(chats)
            }
            Event::AsideDelta { .. }
            | Event::AsideUpdated { .. }
            | Event::AsideDeleted { .. }
            | Event::ContextUsage { .. }
            | Event::UsageUpdated { .. }
            | Event::ProjectActivity { .. }
            | Event::ChatCommandsUpdated { .. }
            | Event::SavedPromptsUpdated { .. } => Some(vec![]),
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

    pub fn hear_running(&mut self, now_ms: i64) {
        if !self.connected {
            return;
        }
        for n in self.nodes.iter().chain(self.agent_chats.nodes()) {
            if n.status == NodeStatus::Streaming && n.role == Role::Assistant {
                self.heard.running.entry(n.id).or_insert(now_ms);
            }
        }
    }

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

    fn up_from<'a>(
        &'a self,
        agent: &'a clerse_protocol::Agent,
    ) -> impl Iterator<Item = &'a clerse_protocol::Agent> {
        let outer = |a: &&'a clerse_protocol::Agent| self.agents.find(a.parent_agent_id?);
        std::iter::successors(Some(agent), outer).take(AGENT_CHAIN_MAX)
    }
}
