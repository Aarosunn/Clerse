use super::*;
use clerse_protocol::{AgentId, EventMsg};

const AGENT_CHAIN_MAX: usize = 17;

#[derive(Default)]
pub(super) struct Heard {
    running: HashMap<NodeId, i64>,
    unknown_agents: HashMap<AgentId, i64>,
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

    fn again(&mut self, id: NodeId, now_ms: i64) {
        if let Some(at) = self.running.get_mut(&id) {
            *at = now_ms;
        }
    }

    fn earlier(&mut self, id: NodeId, at_ms: i64) {
        if let Some(at) = self.running.get_mut(&id) {
            *at = at_ms.max(*at);
        }
    }

    fn unknown(&mut self, id: AgentId, at_ms: i64) {
        let at = self.unknown_agents.entry(id).or_insert(at_ms);
        *at = at_ms.max(*at);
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
        self.heard.running.get(&id).copied()
    }

    pub fn hear(&mut self, msg: &EventMsg, now_ms: i64) {
        let open = self.project;
        let here = |project| Some(project) == open;
        let who = match &msg.event {
            Event::NodeCreated { node } | Event::NodeUpdated { node } if here(node.project_id) => {
                if node.status != NodeStatus::Streaming {
                    self.heard.running.remove(&node.id);
                } else if (node.content.agent_id).is_none_or(|a| self.agent_chats.keeps(a)) {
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
            Event::AgentUpdated { agent } if here(agent.project_id) => Speaker::Agent(agent.id),
            Event::ShellUpdated { shell } if here(shell.project_id) => {
                Speaker::of(msg.from_agent, shell.parent_node_id)
            }
            Event::ControlRequest(req) if here(req.project_id) => Speaker::asks(req),
            Event::PermissionResolved { request_id, .. } => {
                let mut asked = self.permissions.iter().chain(&self.answered);
                match asked.find(|r| r.request_id == *request_id) {
                    Some(req) if here(req.project_id) => Speaker::asks(req),
                    _ => return,
                }
            }
            _ => return,
        };
        match who {
            Speaker::Reply(id) => self.heard.again(id, now_ms),
            Speaker::Agent(id) => {
                let own: Vec<NodeId> = self.agent_chat(id).iter().map(|n| n.id).collect();
                let record = match &msg.event {
                    Event::AgentUpdated { agent } => Some(agent),
                    _ => self.agents.find(id),
                };
                let (above, unknown) = self.known_above(id, record);
                for reply in own.into_iter().chain(above) {
                    self.heard.again(reply, now_ms);
                }
                if let Some(agent) = unknown {
                    self.heard.unknown(agent, now_ms);
                }
            }
        }
    }

    pub(super) fn hear_known_agents(&mut self) {
        for (id, at_ms) in std::mem::take(&mut self.heard.unknown_agents) {
            let (above, unknown) = self.known_above(id, self.agents.find(id));
            for reply in above {
                self.heard.earlier(reply, at_ms);
            }
            if let Some(agent) = unknown {
                self.heard.unknown(agent, at_ms);
            }
        }
    }

    fn known_above(
        &self,
        id: AgentId,
        record: Option<&clerse_protocol::Agent>,
    ) -> (Vec<NodeId>, Option<AgentId>) {
        let (mut above, mut unknown) = (vec![], Some(id));
        for agent in record.into_iter().flat_map(|a| self.up_from(a)) {
            above.push(agent.parent_node_id);
            unknown = agent.parent_agent_id;
        }
        (above, unknown)
    }

    pub fn touches(&self, msg: &EventMsg) -> Option<Vec<NodeId>> {
        let agent = |a: &clerse_protocol::Agent| -> Vec<NodeId> {
            let chat = std::iter::once(a.chat_id);
            chat.chain(self.replies_above(a)).collect()
        };
        let of = |id: NodeId| match msg.from_agent {
            None => vec![id],
            Some(from) => self.agents.find(from).map_or(vec![], agent),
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
            Event::ChatInboxUpdated { inbox } => Some(vec![inbox.node_id]),
            Event::ChatReposUpdated { chat } => Some(vec![chat.chat_id]),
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
                let mut chats = of(shell.parent_node_id);
                chats.push(shell.chat_id);
                Some(chats)
            }
            Event::AsideUpdated { aside } => Some(fixed_in(aside)),
            Event::AsideDeleted { aside_id } => {
                let gone = self.asides.iter().find(|a| a.id == *aside_id);
                Some(gone.map_or(vec![], fixed_in))
            }
            Event::AsideDelta { .. }
            | Event::ContextUsage { .. }
            | Event::UsageUpdated { .. }
            | Event::ProjectActivity { .. }
            | Event::ChatCommandsUpdated { .. }
            | Event::SavedPromptsUpdated { .. }
            | Event::CanvasChatsUpdated { .. }
            | Event::TerminalUpdated { .. }
            | Event::TerminalClosed { .. } => Some(vec![]),
            Event::SchedulesUpdated { schedules } => {
                let all = self.schedules.list.iter().chain(schedules);
                Some(all.map(|s| s.node_id).collect())
            }
            Event::CopiesUpdated(copies) => (!self.copies_change(copies)).then(Vec::new),
            Event::ChatRemoteControlUpdated { chat } => Some(vec![chat.node_id]),
            Event::NodeDeleted { .. }
            | Event::ChatCleared { .. }
            | Event::ChatWiped { .. }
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

    pub(super) fn replies_above<'a>(
        &'a self,
        agent: &'a clerse_protocol::Agent,
    ) -> impl Iterator<Item = NodeId> + 'a {
        self.up_from(agent).map(|a| a.parent_node_id)
    }

    pub(super) fn up_from<'a>(
        &'a self,
        agent: &'a clerse_protocol::Agent,
    ) -> impl Iterator<Item = &'a clerse_protocol::Agent> {
        let outer = |a: &&'a clerse_protocol::Agent| self.agents.find(a.parent_agent_id?);
        std::iter::successors(Some(agent), outer).take(AGENT_CHAIN_MAX)
    }
}

fn fixed_in(aside: &clerse_protocol::Aside) -> Vec<NodeId> {
    let of_a_formula = aside.content.formula.is_some();
    (aside.node_id.filter(|_| of_a_formula)).map_or(vec![], |id| vec![id])
}
