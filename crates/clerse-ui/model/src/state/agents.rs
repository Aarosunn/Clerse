use super::stopping::Stoppable;
use super::*;
use crate::chat::agents::is_helper;
use clerse_protocol::{Agent, AgentId, AgentStatus, SPAWN_ROW, ToolCall, ToolStop};

fn asks_for_a_helper(t: &ToolCall) -> bool {
    t.name == SPAWN_ROW
}

fn may_have_run(t: &ToolCall) -> bool {
    match t.stop(true) {
        Some(stop) => stop == ToolStop::DuringRun,
        None => t.applied(),
    }
}

pub(crate) fn stops_alone_at(a: &Agent) -> Option<NodeId> {
    a.account_id?;
    a.child_node_id.filter(|_| a.status == AgentStatus::Running)
}

#[derive(Default)]
pub(super) struct AgentChats(HashMap<AgentId, AgentChat>);

#[derive(Default)]
struct AgentChat {
    nodes: Vec<Node>,
    asked: bool,
}

impl AgentChats {
    pub(super) fn read(&mut self, id: AgentId, nodes: Vec<Node>) {
        if let Some(chat) = self.0.get_mut(&id) {
            chat.nodes = nodes;
        }
    }

    pub(super) fn upsert(&mut self, node: Node) {
        let chat = node.content.agent_id.and_then(|id| self.0.get_mut(&id));
        let Some(chat) = chat else { return };
        match chat.nodes.iter_mut().find(|n| n.id == node.id) {
            Some(n) => *n = node,
            None => chat.nodes.push(node),
        }
    }

    pub(super) fn keeps(&self, id: AgentId) -> bool {
        self.0.contains_key(&id)
    }

    pub(super) fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.0.values().flat_map(|c| &c.nodes)
    }

    pub(super) fn nodes_mut(&mut self) -> impl Iterator<Item = &mut Node> {
        self.0.values_mut().flat_map(|c| &mut c.nodes)
    }

    pub(super) fn forget_asked(&mut self) {
        for chat in self.0.values_mut() {
            chat.asked = false;
        }
    }

    pub(super) fn ask_again(&mut self, id: AgentId) {
        if let Some(chat) = self.0.get_mut(&id) {
            chat.asked = false;
        }
    }
}

impl Model {
    pub fn agent_chat_open(&mut self, id: AgentId) -> Option<Call> {
        let listens = self.listens();
        let chat = self.agent_chats.0.entry(id).or_default();
        let ask = listens && !std::mem::replace(&mut chat.asked, listens);
        ask.then_some(Call::AgentNodes { agent_id: id })
    }

    pub fn agent_chats_keep(&mut self, shown: &[AgentId]) {
        let closed = (self.agent_chats.0.iter()).filter(|(id, _)| !shown.contains(id));
        self.heard
            .forget(closed.flat_map(|(_, c)| &c.nodes).map(|n| n.id));
        self.agent_chats.0.retain(|id, _| shown.contains(id));
    }

    pub fn agent_chat(&self, id: AgentId) -> &[Node] {
        self.agent_chats.0.get(&id).map_or(&[], |c| &c.nodes)
    }

    pub fn agents_of(&self, root: NodeId) -> &[Agent] {
        self.agents.of(root)
    }

    pub fn agent(&self, id: AgentId) -> Option<&Agent> {
        self.agents.find(id)
    }

    pub fn agent_calls(&self) -> HashMap<(NodeId, &str), &Agent> {
        (self.agents.all())
            .map(|a| ((a.parent_node_id, a.tool_call_id.as_str()), a))
            .collect()
    }

    pub fn in_chat(&self, node: NodeId) -> NodeId {
        let by = self.message(node).and_then(|n| n.content.agent_id);
        let mut agent = by.and_then(|id| self.agent(id));
        while let Some(up) = agent.and_then(|a| self.agent(a.parent_agent_id?)) {
            agent = Some(up);
        }
        agent.map_or(node, |a| a.parent_node_id)
    }

    pub fn stop_agent(&mut self, id: AgentId) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let found = match self.agent(id) {
            Some(a) if a.status != AgentStatus::Running => return vec![],
            a => a.and_then(|a| Some((stops_alone_at(a)?, a.description.clone()))),
        };
        let Some((node_id, name)) = found else {
            self.status = "cannot stop this agent alone: its chat is not known".into();
            return vec![];
        };
        self.say_stopping(Stoppable::Agent(id), &name);
        vec![Call::TurnCancel {
            node_id: Some(node_id),
        }]
    }

    pub(super) fn ask_which_helpers_run_on(&self, project: ProjectId) -> Vec<Call> {
        let nodes = self.menu_nodes.get(&project).map_or(&[][..], Vec::as_slice);
        let above: HashMap<_, _> = nodes.iter().map(|n| (n.id, n.toward_chat())).collect();
        let root = |n: &Node| {
            let mut at = n.id;
            while let Some(up) = above.get(&at).copied().flatten() {
                at = up;
            }
            at
        };
        let starters = (nodes.iter()).filter(|n| n.content.tools.iter().any(asks_for_a_helper));
        let chats: BTreeSet<_> = starters.map(root).collect();
        (chats.into_iter())
            .map(|node_id| Call::AgentList { node_id })
            .collect()
    }

    pub(super) fn ask_which_helpers_run_here(&mut self) -> Vec<Call> {
        let listens = self.listens();
        let started = |t: &ToolCall| asks_for_a_helper(t) && may_have_run(t);
        let starters = (self.nodes.iter()).filter(|n| n.content.tools.iter().any(started));
        let chats: BTreeSet<_> = starters.filter_map(|n| self.root_of(n.id)).collect();
        (chats.into_iter())
            .filter_map(|root| self.agents.request(root, listens))
            .collect()
    }

    pub(super) fn running_known(&mut self, list: &[Agent]) {
        let helpers = list
            .iter()
            .filter(|a| is_helper(a) && a.status == AgentStatus::Running);
        let Some(first) = helpers.min_by_key(|a| a.started_at) else {
            return;
        };
        let here = self.project == Some(first.project_id);
        let nodes = match here {
            true => Some(&self.nodes),
            false => self.menu_nodes.get(&first.project_id),
        };
        let replies = (nodes.into_iter().flatten()).filter(|n| n.status == NodeStatus::Streaming);
        let since = replies
            .map(|n| n.created_at)
            .chain([first.started_at])
            .min();
        self.activity.entry(first.project_id).or_insert(since);
    }

    pub fn agent_of_call(&self, node: NodeId, call: &str) -> Option<&Agent> {
        self.agents.of_call(node, call)
    }

    pub fn agents_request(&mut self, win: NodeId) -> Option<Call> {
        let root = self.root_of(win)?;
        self.agents.request(root, self.listens())
    }
}
