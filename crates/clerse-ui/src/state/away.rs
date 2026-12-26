use super::*;
use clerse_protocol::ItemState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AwayChat {
    pub(crate) chat: NodeId,
    pub(crate) title: String,
    newest: NodeId,
}

pub(crate) const MOST_AWAY: usize = 30;

fn chats_of(nodes: &[Node], is_away: impl Fn(&Node) -> bool) -> Vec<AwayChat> {
    let up: HashMap<NodeId, Option<NodeId>> =
        nodes.iter().map(|n| (n.id, n.toward_chat())).collect();
    let chat = |mut at: NodeId| {
        while let Some(Some(next)) = up.get(&at) {
            at = *next;
        }
        at
    };
    let mut newest: HashMap<NodeId, NodeId> = HashMap::new();
    for n in nodes {
        let last = newest.entry(chat(n.id)).or_default();
        *last = n.id.max(*last);
    }
    let mut all: Vec<AwayChat> = (nodes.iter())
        .filter(|n| n.is_chat() && n.content.resend_of.is_none())
        .filter(|n| n.content.state != ItemState::Archived && is_away(n))
        .map(|n| AwayChat {
            chat: n.id,
            title: name_of(n),
            newest: newest[&n.id],
        })
        .collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.newest));
    all
}

fn name_of(chat: &Node) -> String {
    let said = || Some(crate::derive::title_of(&chat.content.text));
    let name = chat.content.title.clone().or_else(said);
    (name.filter(|t| !t.is_empty())).unwrap_or_else(|| "New chat".into())
}

impl Model {
    pub(crate) fn closed_here(&self) -> Vec<AwayChat> {
        chats_of(&self.nodes, |n| n.content.off_canvas)
    }
}

#[cfg(test)]
#[path = "tests/away.rs"]
mod tests;
