//! A chat's subagents in the model (read only): the list per chat root (`chat::agents::Book`),
//! asked for by window and kept fresh by events.

use super::*;
use clerse_protocol::{Agent, AgentId};
use std::collections::HashSet;

/// The own chats of the agents whose windows are open: nothing is kept of any other agent.
#[derive(Default)]
pub(super) struct AgentChats(HashMap<AgentId, AgentChat>);

#[derive(Default)]
struct AgentChat {
    /// In tree preorder.
    nodes: Vec<Node>,
    /// On this connection.
    asked: bool,
}

impl AgentChats {
    /// The answer to `agent.nodes`; nothing if the window closed meanwhile.
    pub(super) fn read(&mut self, id: AgentId, nodes: Vec<Node>) {
        if let Some(chat) = self.0.get_mut(&id) {
            chat.nodes = nodes;
        }
    }

    /// A node of some agent's chat was made or changed.
    pub(super) fn upsert(&mut self, node: Node) {
        let chat = node.content.agent_id.and_then(|id| self.0.get_mut(&id));
        let Some(chat) = chat else { return };
        match chat.nodes.iter_mut().find(|n| n.id == node.id) {
            Some(n) => *n = node,
            None => chat.nodes.push(node),
        }
    }

    /// Its window is open.
    pub(super) fn keeps(&self, id: AgentId) -> bool {
        self.0.contains_key(&id)
    }

    pub(super) fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.0.values().flat_map(|c| &c.nodes)
    }

    pub(super) fn nodes_mut(&mut self) -> impl Iterator<Item = &mut Node> {
        self.0.values_mut().flat_map(|c| &mut c.nodes)
    }

    /// The socket is gone: what shows stays until it is read again.
    pub(super) fn forget_asked(&mut self) {
        for chat in self.0.values_mut() {
            chat.asked = false;
        }
    }
}

impl Model {
    /// The window of agent `id` shows: keeps its chat from now on. `Some`: the read of it, once
    /// per connection, so this can be called whenever the window is drawn from the model.
    pub fn agent_chat_open(&mut self, id: AgentId) -> Option<Call> {
        let listens = self.listens();
        let chat = self.agent_chats.0.entry(id).or_default();
        let ask = listens && !std::mem::replace(&mut chat.asked, listens);
        ask.then_some(Call::AgentNodes { agent_id: id })
    }

    /// Only the agents in `shown` still have a window: the chats of the others are dropped.
    pub fn agent_chats_keep(&mut self, shown: &[AgentId]) {
        let closed = (self.agent_chats.0.iter()).filter(|(id, _)| !shown.contains(id));
        self.heard
            .forget(closed.flat_map(|(_, c)| &c.nodes).map(|n| n.id));
        self.agent_chats.0.retain(|id, _| shown.contains(id));
    }

    /// The own chat of agent `id`, its task first; empty until it is read.
    pub fn agent_chat(&self, id: AgentId) -> &[Node] {
        self.agent_chats.0.get(&id).map_or(&[], |c| &c.nodes)
    }

    /// The agents started in chat `root`, oldest first.
    pub fn agents_of(&self, root: NodeId) -> &[Agent] {
        self.agents.of(root)
    }

    pub fn agent(&self, id: AgentId) -> Option<&Agent> {
        self.agents.find(id)
    }

    /// The calls that started an agent, each with its reply (a chat's, or an agent's).
    pub fn agent_calls(&self) -> HashSet<(NodeId, &str)> {
        (self.agents.all())
            .map(|a| (a.parent_node_id, a.tool_call_id.as_str()))
            .collect()
    }

    /// The agent that the call `call` of the reply `node` (a chat's, or an agent's) started.
    pub fn agent_of_call(&self, node: NodeId, call: &str) -> Option<&Agent> {
        self.agents.of_call(node, call)
    }

    /// The read of the subagents of the chat window `win` belongs to, once per chat and
    /// connection (when the window is first shown); `agent_updated` keeps the list fresh.
    pub fn agents_request(&mut self, win: NodeId) -> Option<Call> {
        let root = self.root_of(win)?;
        self.agents.request(root, self.listens())
    }
}
