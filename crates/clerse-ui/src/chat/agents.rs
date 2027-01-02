use std::collections::{BTreeSet, HashMap};

use crate::hub::model::Helpers;
use clerse_protocol::{Agent, AgentId, AgentStatus, Call, NodeId, ProjectId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AgentTalk {
    #[default]
    Boxes,
    Views,
    Off,
}

impl AgentTalk {
    pub const ALL: [(AgentTalk, &str, &str, &str); 3] = [
        (
            AgentTalk::Boxes,
            "boxes",
            "Folded boxes",
            "What agents wrote to each other is one box that you can open.",
        ),
        (
            AgentTalk::Views,
            "views",
            "Two views",
            "A chat has two views: yours, and what agents wrote.",
        ),
        (
            AgentTalk::Off,
            "off",
            "Off",
            "Every message of another chat stands in the chat.",
        ),
    ];

    pub fn key(self) -> &'static str {
        let all = Self::ALL.iter();
        all.clone().find(|o| o.0 == self).map_or("", |o| o.1)
    }

    pub fn read(value: &serde_json::Value) -> Option<Self> {
        let key = value.as_str()?;
        Self::ALL.iter().find(|o| o.1 == key).map(|o| o.0)
    }
}

pub(crate) fn is_helper(a: &Agent) -> bool {
    a.account_id.is_some()
}

fn progress(a: &Agent) -> (bool, u32) {
    (a.status != AgentStatus::Running, a.tool_call_count)
}

#[derive(Default)]
pub struct Book {
    chats: HashMap<NodeId, Vec<Agent>>,
    asked: BTreeSet<NodeId>,
}

impl Book {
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

    pub fn folder_answered(&mut self, waits: impl Fn(&Agent) -> bool) {
        for a in self.chats.values_mut().flatten() {
            a.asks_folder &= !waits(a);
        }
    }

    pub fn of_call(&self, node: NodeId, call: &str) -> Option<&Agent> {
        (self.chats.values().flatten()).find(|a| a.parent_node_id == node && a.tool_call_id == call)
    }

    pub fn forget_asked(&mut self) {
        self.asked.clear();
    }

    pub fn ask_again(&mut self, root: NodeId) {
        self.asked.remove(&root);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn replace(&mut self, root: NodeId, list: Vec<Agent>) {
        self.asked.insert(root);
        let mut was = self.chats.remove(&root).unwrap_or_default();
        for other in self.chats.values_mut() {
            was.extend(other.extract_if(.., |a| list.iter().any(|n| n.id == a.id)));
        }
        let mut known: HashMap<AgentId, Agent> = was.into_iter().map(|a| (a.id, a)).collect();
        let mut chat: Vec<Agent> = (list.into_iter())
            .map(|a| match known.remove(&a.id) {
                Some(k) if progress(&k) > progress(&a) => Agent {
                    chat_id: a.chat_id,
                    ..k
                },
                _ => a,
            })
            .collect();
        chat.sort_by_key(|a| a.started_at);
        self.chats.insert(root, chat);
    }

    pub fn update(&mut self, agent: Agent) {
        for (&root, list) in &mut self.chats {
            if root != agent.chat_id {
                list.retain(|a| a.id != agent.id);
            }
        }
        let chat = self.chats.entry(agent.chat_id).or_default();
        match chat.iter_mut().find(|a| a.id == agent.id) {
            Some(a) => *a = agent,
            None => {
                chat.push(agent);
                chat.sort_by_key(|a| a.started_at);
            }
        }
    }

    pub fn helpers(&self) -> Helpers {
        let mut n = Helpers::default();
        for a in self
            .all()
            .filter(|a| is_helper(a) && a.status == AgentStatus::Running)
        {
            n.work += 1;
            n.silent += usize::from(a.quiet_since.is_some());
        }
        n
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
            reply_node_id: None,
            description: format!("task {id}"),
            agent_type: None,
            model: Some("claude-haiku".into()),
            account_id: None,
            effort: None,
            status,
            stuck: None,
            asks_folder: false,
            asks_about: None,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at,
            ended_at: None,
            quiet_since: None,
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
    fn an_agent_of_a_branch_that_was_cut_loose_is_one_agent() {
        let of = |chat_id, status| Agent {
            chat_id,
            ..agent("a", status, 20)
        };
        let (runs, done) = (AgentStatus::Running, AgentStatus::Done);
        let mut listed = Book::default();
        listed.replace(1, vec![of(1, runs)]);
        listed.replace(3, vec![of(3, done)]);
        let mut told = Book::default();
        told.replace(1, vec![of(1, runs)]);
        told.update(of(3, done));
        for b in [listed, told] {
            assert_eq!(b.all().count(), 1);
            assert_eq!(b.of(3)[0].status, done);
            assert!(!b.any_running(), "the clock stops");
        }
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
