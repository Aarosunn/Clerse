//! A chat's subagents, read only: the daemon's list per chat root (`agent.list`, `agent_updated`).

use std::collections::{BTreeSet, HashMap};

use clerse_protocol::{Agent, AgentId, AgentStatus, Call, NodeId, ProjectId};

/// It only moves forward, so of two copies of one agent the further one is the newer.
fn progress(a: &Agent) -> (bool, u32) {
    (a.status != AgentStatus::Running, a.tool_call_count)
}

#[derive(Default)]
pub struct Book {
    chats: HashMap<NodeId, Vec<Agent>>,
    asked: BTreeSet<NodeId>,
}

impl Book {
    /// Once per chat and connection. A list from before a lost socket shows until the new read
    /// answers.
    pub fn request(&mut self, root: NodeId, connected: bool) -> Option<Call> {
        if !connected || !self.asked.insert(root) {
            return None;
        }
        Some(Call::AgentList { node_id: root })
    }

    pub fn of(&self, root: NodeId) -> &[Agent] {
        self.chats.get(&root).map_or(&[], Vec::as_slice)
    }

    pub fn all(&self) -> impl Iterator<Item = &Agent> {
        self.chats.values().flatten()
    }

    pub fn find(&self, id: AgentId) -> Option<&Agent> {
        self.all().find(|a| a.id == id)
    }

    pub fn ask_folder(&self, project: ProjectId) -> impl Iterator<Item = &Agent> {
        let waits = move |a: &&Agent| {
            a.asks_folder && a.status == AgentStatus::Running && a.project_id == project
        };
        self.chats.values().flatten().filter(waits)
    }

    pub fn folder_answered(&mut self, project: ProjectId) {
        let all = self.chats.values_mut().flatten();
        for a in all.filter(|a| a.project_id == project) {
            a.asks_folder = false;
        }
    }

    pub fn of_call(&self, node: NodeId, call: &str) -> Option<&Agent> {
        (self.chats.values().flatten()).find(|a| a.parent_node_id == node && a.tool_call_id == call)
    }

    pub fn forget_asked(&mut self) {
        self.asked.clear();
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The answer may have been read before an event: an agent that event took further keeps the
    /// event's copy.
    pub fn replace(&mut self, root: NodeId, list: Vec<Agent>) {
        self.asked.insert(root);
        let chat = self.chats.entry(root).or_default();
        let mut known: HashMap<AgentId, Agent> = std::mem::take(chat)
            .into_iter()
            .map(|a| (a.id, a))
            .collect();
        *chat = (list.into_iter())
            .map(|a| match known.remove(&a.id) {
                Some(k) if progress(&k) > progress(&a) => k,
                _ => a,
            })
            .collect();
        chat.sort_by_key(|a| a.started_at);
    }

    pub fn update(&mut self, agent: Agent) {
        let chat = self.chats.entry(agent.chat_id).or_default();
        match chat.iter_mut().find(|a| a.id == agent.id) {
            Some(a) => *a = agent,
            None => {
                chat.push(agent);
                chat.sort_by_key(|a| a.started_at);
            }
        }
    }

    pub fn any_running_of(&self, node: NodeId) -> bool {
        (self.chats.values().flatten())
            .any(|a| a.parent_node_id == node && a.status == AgentStatus::Running)
    }

    pub fn any_running(&self) -> bool {
        (self.chats.values())
            .flatten()
            .any(|a| a.status == AgentStatus::Running)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn agent(id: &str, status: AgentStatus, started_at: i64) -> Agent {
        Agent {
            id: id.as_bytes()[0].into(),
            project_id: 1,
            chat_id: 1,
            parent_node_id: 2,
            parent_agent_id: None,
            tool_call_id: id.into(),
            child_node_id: None,
            description: format!("task {id}"),
            agent_type: None,
            model: Some("claude-haiku".into()),
            account_id: None,
            effort: None,
            status,
            stuck: None,
            asks_folder: false,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at,
            ended_at: None,
        }
    }

    fn book() -> Book {
        let mut b = Book::default();
        b.replace(
            1,
            vec![
                agent("a", AgentStatus::Running, 20),
                agent("b", AgentStatus::Done, 10),
            ],
        );
        b
    }

    #[test]
    fn the_list_is_read_once_per_chat_and_connection() {
        let mut b = Book::default();
        let ask = Call::AgentList { node_id: 1 };
        assert_eq!(b.request(1, false), None, "not while disconnected");
        assert_eq!(b.request(1, true), Some(ask.clone()));
        assert_eq!(b.request(1, true), None);
        assert_eq!(b.request(2, true), Some(Call::AgentList { node_id: 2 }));
        b.forget_asked();
        assert_eq!(b.request(1, true), Some(ask));
    }

    fn seen(b: &Book) -> Vec<(AgentId, u32, bool)> {
        let runs = |a: &Agent| a.status == AgentStatus::Running;
        (b.of(1).iter())
            .map(|a| (a.id, a.tool_call_count, runs(a)))
            .collect()
    }

    #[test]
    fn an_update_replaces_by_id() {
        let mut b = book();
        assert!(b.any_running());
        let mut done = agent("a", AgentStatus::Done, 20);
        done.tool_call_count = 7;
        b.update(done);
        let (a, first) = (i64::from(b'a'), i64::from(b'b'));
        assert_eq!(seen(&b), [(first, 0, false), (a, 7, false)], "oldest first");
        assert!(!b.any_running());
    }

    #[test]
    fn a_stale_list_answer_never_takes_an_agent_back() {
        let mut b = Book::default();
        assert!(b.request(1, true).is_some());
        let mut ended = agent("a", AgentStatus::Done, 20);
        ended.tool_call_count = 6;
        b.update(ended.clone());
        let mut stale = agent("a", AgentStatus::Running, 20);
        stale.tool_call_count = 4;
        let mut fresh = agent("b", AgentStatus::Running, 30);
        fresh.tool_call_count = 2;
        b.replace(1, vec![stale, fresh]);
        let (ia, ib) = (i64::from(b'a'), i64::from(b'b'));
        assert_eq!(
            seen(&b),
            [(ia, 6, false), (ib, 2, true)],
            "a kept its end; b came from the list"
        );
        let mut on = agent("b", AgentStatus::Running, 30);
        on.tool_call_count = 3;
        b.replace(1, vec![ended, on]);
        assert_eq!(seen(&b)[1], (ib, 3, true));
    }

    #[test]
    fn clear_forgets_every_chat_and_every_read() {
        let mut b = book();
        assert!(b.any_running());
        b.clear();
        assert!(!b.any_running(), "the clock stops");
        assert!(b.of(1).is_empty());
        assert_eq!(b.request(1, true), Some(Call::AgentList { node_id: 1 }));
    }
}
