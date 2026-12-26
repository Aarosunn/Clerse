use super::*;
use clerse_protocol::ItemState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AwayChat {
    pub(crate) chat: NodeId,
    pub(crate) title: String,
    pub(crate) folder: String,
    newest: NodeId,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Away {
    pub(crate) closed: Vec<AwayChat>,
    pub(crate) elsewhere: Vec<AwayChat>,
}

pub(crate) const MOST_AWAY: usize = 30;

impl Away {
    pub(crate) fn shown(&self) -> impl Iterator<Item = &AwayChat> {
        let most = |chats: &'_ [AwayChat]| chats.len().min(MOST_AWAY);
        let closed = &self.closed[..most(&self.closed)];
        closed
            .iter()
            .chain(&self.elsewhere[..most(&self.elsewhere)])
    }
}

pub(super) fn chat_of_each(nodes: &[Node]) -> HashMap<NodeId, NodeId> {
    let up: HashMap<NodeId, Option<NodeId>> =
        nodes.iter().map(|n| (n.id, n.toward_chat())).collect();
    let chat = |n: &Node| {
        let mut at = n.id;
        while let Some(next) = up
            .get(&at)
            .copied()
            .flatten()
            .filter(|id| up.contains_key(id))
        {
            at = next;
        }
        (n.id, at)
    };
    nodes.iter().map(chat).collect()
}

fn chats_of(nodes: &[Node], folder: impl Fn(&Node) -> Option<String>) -> Vec<AwayChat> {
    let mut newest: HashMap<NodeId, NodeId> = HashMap::new();
    for (id, chat) in chat_of_each(nodes) {
        let last = newest.entry(chat).or_default();
        *last = id.max(*last);
    }
    (nodes.iter())
        .filter(|n| n.is_chat() && n.content.resend_of.is_none())
        .filter(|n| n.content.state != ItemState::Archived)
        .filter_map(|n| {
            Some(AwayChat {
                chat: n.id,
                title: name_of(n),
                folder: folder(n)?,
                newest: newest[&n.id],
            })
        })
        .collect()
}

fn name_of(chat: &Node) -> String {
    let said = || Some(crate::derive::title_of(&chat.content.text));
    let name = chat.content.title.clone().or_else(said);
    (name.filter(|t| !t.is_empty())).unwrap_or_else(|| "New chat".into())
}

impl Model {
    pub(crate) fn other_folders(&mut self) -> Vec<Call> {
        let calls = self.load_others(self.project).into_iter();
        let closed = |id: &ProjectId| {
            let folder = self.projects.iter().find(|p| p.id == *id);
            folder.is_some_and(|p| !p.state.is_active())
        };
        calls
            .filter(|c| !matches!(c, Call::NodeList { project_id } if closed(project_id)))
            .collect()
    }

    pub(crate) fn away(&self) -> Away {
        let own = self.project;
        let is_own = |n: &Node| Some(n.project_id) == own;
        let mut closed = chats_of(&self.nodes, |n| {
            (is_own(n) && n.content.off_canvas).then(String::new)
        });
        let name = |id: ProjectId| {
            let folder = self.projects.iter().find(|p| p.id == id)?;
            folder.state.is_active().then(|| folder.name.clone())
        };
        let mut elsewhere = chats_of(&self.nodes, |n| {
            let away = is_own(n) && !n.content.off_canvas && self.is_closed(n);
            name(self.stands.on(n.id).filter(|_| away)?)
        });
        for (folder, nodes) in self.menu_nodes.iter().filter(|(p, _)| Some(**p) != own) {
            elsewhere.extend(chats_of(nodes, |n| {
                name(*folder).filter(|_| self.stands.on(n.id) != own)
            }));
        }
        for list in [&mut closed, &mut elsewhere] {
            list.sort_by_key(|c| std::cmp::Reverse(c.newest));
        }
        Away { closed, elsewhere }
    }
}

#[cfg(test)]
#[path = "tests/away.rs"]
mod tests;
