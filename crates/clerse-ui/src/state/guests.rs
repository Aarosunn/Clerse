use super::away::chat_of_each;
use super::*;
use crate::undo::Surface;
use clerse_protocol::{CanvasChats, View as Card};

#[derive(Default)]
pub(super) struct Stands {
    at: HashMap<NodeId, ProjectId>,
    listed: HashSet<NodeId>,
    awaited: Option<NodeId>,
}

impl Stands {
    pub(super) fn ask_again(&mut self) {
        self.listed.clear();
    }

    pub(super) fn on(&self, chat: NodeId) -> Option<ProjectId> {
        self.at.get(&chat).copied()
    }

    fn told(&mut self, canvas: &CanvasChats) {
        let on = canvas.project_id;
        self.at.retain(|_, was| *was != on);
        let here = canvas.chats.iter().map(|c| (c.chat_id, on));
        self.at.extend(here);
    }
}

impl Model {
    fn is_own(&self, folder: ProjectId) -> bool {
        Some(folder) == self.project
    }

    pub(super) fn is_here(&self, n: &Node) -> bool {
        self.is_at_message(n.project_id, [Some(n.id), n.toward_chat()])
    }

    fn is_at_message(&self, folder: ProjectId, at: [Option<NodeId>; 2]) -> bool {
        let known = |id| self.message(id).is_some_and(|n| n.project_id == folder);
        self.is_own(folder) || at.into_iter().flatten().any(known)
    }

    pub(crate) fn request_is_here(&self, r: &PermissionRequest) -> bool {
        self.is_at_message(r.project_id, [Some(r.node_id), None])
    }

    pub(super) fn card_is_here(&self, v: &Card) -> bool {
        self.is_at_message(v.project_id, [v.node_id, v.linked_id])
    }

    pub(super) fn aside_is_here(&self, a: &Aside) -> bool {
        let on_card = a
            .view_id
            .is_some_and(|id| self.views.iter().any(|v| v.id == id));
        on_card || self.is_at_message(a.project_id, [a.node_id, None])
    }

    pub(crate) fn is_closed(&self, n: &Node) -> bool {
        let away = || {
            let on = self.stands.on(n.id).filter(|on| !self.is_own(*on))?;
            self.projects.iter().find(|p| p.id == on)
        };
        n.content.off_canvas || n.is_chat() && away().is_some_and(|p| p.state.is_active())
    }

    pub(crate) fn folder_of(&self, at: Option<NodeId>) -> Option<ProjectId> {
        let node = at.and_then(|id| self.message(id));
        node.map(|n| n.project_id).or(self.project)
    }

    pub(crate) fn path_of(&self, n: &Node) -> &str {
        let folder = self.projects.iter().find(|p| p.id == n.project_id);
        folder.map_or("", |p| &p.path)
    }

    pub(crate) fn guests_folder(&self, chat: NodeId) -> Option<&str> {
        let n = &self.nodes[self.index_of(chat)?];
        let folder = self.projects.iter().find(|p| p.id == n.project_id)?;
        (!self.is_own(folder.id)).then_some(&folder.name)
    }

    pub(crate) fn rules_folder(&self, r: &PermissionRequest) -> Option<&str> {
        self.project.filter(|own| *own != r.project_id)?;
        let folder = self.projects.iter().find(|p| p.id == r.project_id);
        Some(folder.map_or("another folder", |p| &p.name))
    }

    pub(super) fn surface_of(&self, n: &Node) -> Surface {
        let open = self.project.filter(|_| self.is_here(n));
        Surface::Canvas(open.unwrap_or(n.project_id))
    }

    fn guests(&self) -> impl Iterator<Item = (NodeId, ProjectId)> {
        let here = self.canvas.stands_here().map(|c| (c.chat_id, c.folder_id));
        here.filter(|(_, folder)| !self.is_own(*folder))
    }

    pub(super) fn folders_here(&self) -> Vec<ProjectId> {
        let mut all: Vec<_> = self.project.into_iter().collect();
        for (_, folder) in self.guests() {
            if !all.contains(&folder) {
                all.push(folder);
            }
        }
        all
    }

    pub(super) fn guest_requests(&mut self) -> Vec<Call> {
        let new: Vec<_> = (self.guests())
            .filter(|(chat, _)| !self.stands.listed.contains(chat))
            .collect();
        self.stands.listed.extend(new.iter().map(|(chat, _)| *chat));
        let folders: BTreeSet<ProjectId> = new.into_iter().map(|(_, folder)| folder).collect();
        let list = |project_id| Call::NodeList { project_id };
        folders.into_iter().map(list).collect()
    }

    pub(super) fn chats_moved(&mut self, canvas: &CanvasChats) {
        let own = self.is_own(canvas.project_id);
        let root = self.selected.and_then(|at| self.root_of(at));
        let leaves = root.filter(|root| {
            let listed = canvas.chats.iter().any(|c| c.chat_id == *root);
            listed != own && (!own || self.guests_folder(*root).is_some())
        });
        if let Some(root) = leaves {
            self.leave_chat(root);
        }
        let stays = |chat| canvas.chats.iter().any(|c| c.chat_id == chat);
        let here = |chat| self.stands.on(chat) == self.project;
        if own && (self.stands.awaited).is_some_and(|chat| here(chat) && !stays(chat)) {
            self.stands.awaited = None;
        }
        self.stands.told(canvas);
    }

    pub(super) fn guests_left(&mut self) {
        let left = |n: &Node| {
            let stands = |root| self.stands.on(root).is_some_and(|on| self.is_own(on));
            !self.is_own(n.project_id) && !self.root_of(n.id).is_some_and(stands)
        };
        let gone: HashSet<NodeId> = (self.nodes.iter().filter(|n| left(n)))
            .map(|n| n.id)
            .collect();
        if gone.is_empty() {
            return;
        }
        let all = std::mem::take(&mut self.nodes).into_iter();
        let (out, stay): (Vec<_>, Vec<_>) = all.partition(|n| gone.contains(&n.id));
        self.nodes = stay;
        put_back(&mut self.menu_nodes, out);
        self.reorder();
        if self.selected.is_some_and(|at| gone.contains(&at)) {
            (self.selected, self.followed) = (None, None);
            self.select(self.shown().first().map(|&i| self.nodes[i].id));
        }
        let views = std::mem::take(&mut self.views).into_iter();
        self.views = views.filter(|v| self.card_is_here(v)).collect();
        self.views_rev += 1;
        let asides = std::mem::take(&mut self.asides).into_iter();
        self.asides = asides.filter(|a| self.aside_is_here(a)).collect();
        let here: HashSet<NodeId> = self.guests().map(|(chat, _)| chat).collect();
        self.stands.listed.retain(|chat| here.contains(chat));
    }

    pub(super) fn take_guests(&mut self) -> Vec<Node> {
        let all = std::mem::take(&mut self.nodes).into_iter();
        let (own, guests) = all.partition(|n| self.is_own(n.project_id));
        self.nodes = own;
        guests
    }

    pub(super) fn back_to_folders(&mut self, own: ProjectId) {
        let guests = self.take_guests();
        self.menu_nodes.insert(own, std::mem::take(&mut self.nodes));
        put_back(&mut self.menu_nodes, guests);
    }

    pub(super) fn nodes_by_folder(&self) -> HashMap<ProjectId, Vec<Node>> {
        let mut all = self.menu_nodes.clone();
        if let Some(own) = self.project {
            all.insert(own, vec![]);
        }
        put_back(&mut all, self.nodes.clone());
        all
    }

    pub(super) fn guests_listed(&mut self, folder: ProjectId) -> Vec<Call> {
        let chats: HashSet<NodeId> = (self.guests())
            .filter(|(_, of)| *of == folder)
            .map(|(chat, _)| chat)
            .collect();
        let Some(all) = self.menu_nodes.get(&folder).filter(|_| !chats.is_empty()) else {
            return vec![];
        };
        let chat_of = chat_of_each(all);
        let theirs = |n: &&Node| chats.contains(&chat_of[&n.id]);
        let nodes: Vec<Node> = all.iter().filter(theirs).cloned().collect();
        let known: HashSet<NodeId> = self.nodes.iter().map(|n| n.id).collect();
        let new: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        self.nodes.retain(|n| n.project_id != folder);
        self.nodes.extend(nodes);
        self.reorder();
        if let Some(chat) = self.stands.awaited.take_if(|chat| new.contains(chat)) {
            self.select_chat(chat);
            self.show_front();
        }
        let is_new = |c: &Call| match c {
            Call::ContextUsage { node_id } => new.contains(node_id) && !known.contains(node_id),
            _ => true,
        };
        let mut calls = self.context_of_windows();
        calls.retain(is_new);
        calls.extend(self.plan_calls());
        calls.push(Call::ViewList { project_id: folder });
        calls.push(Call::AsideList { project_id: folder });
        calls
    }

    pub(super) fn guest_views(&mut self, folder: ProjectId, views: Vec<Card>) {
        self.views.retain(|v| v.project_id != folder);
        for v in views {
            if self.card_is_here(&v) {
                let v = self.with_ours(v);
                self.views.push(v);
            }
        }
        self.views.sort_by_key(|v| v.id);
        self.views_rev += 1;
    }

    pub(super) fn list_asides(&mut self, folder: ProjectId, asides: Vec<Aside>) {
        self.asides.retain(|a| a.project_id != folder);
        let here: Vec<_> = (asides.into_iter())
            .filter(|a| self.aside_is_here(a))
            .collect();
        self.asides.extend(here);
        self.asides.sort_by_key(|a| std::cmp::Reverse(a.id));
        self.settle_lost_asks(folder);
    }

    pub(super) fn comes(&mut self, chat: NodeId) {
        self.opens(chat, self.live_selected());
        match self.index_of(chat) {
            Some(_) => self.select_chat(chat),
            None => self.stands.awaited = Some(chat),
        }
    }

    pub(super) fn does_not_come(&mut self, chat: NodeId) {
        self.stands.awaited.take_if(|c| *c == chat);
    }

    pub(crate) fn open_here(&mut self, chat: NodeId) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let is_own = |n: &Node| self.is_own(n.project_id) && n.content.off_canvas;
        if self.any_node(chat).is_some_and(is_own) {
            return self.open_node(chat);
        }
        self.comes(chat);
        vec![Call::CanvasShow {
            project_id,
            node_id: chat,
        }]
    }
}

fn put_back(all: &mut HashMap<ProjectId, Vec<Node>>, nodes: Vec<Node>) {
    let ids: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    let folders: HashSet<ProjectId> = nodes.iter().map(|n| n.project_id).collect();
    for folder in &folders {
        if let Some(list) = all.get_mut(folder) {
            list.retain(|n| !ids.contains(&n.id));
        }
    }
    for n in nodes {
        if let Some(list) = all.get_mut(&n.project_id) {
            list.push(n);
        }
    }
}

#[cfg(test)]
#[path = "tests/guests.rs"]
mod tests;
