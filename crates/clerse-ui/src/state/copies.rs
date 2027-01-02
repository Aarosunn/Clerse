use super::*;
use clerse_protocol::{CopyChat, FolderCopy, ProjectCopies, folder_names};

#[derive(Default)]
pub(super) struct Copies(Option<ProjectCopies>);

impl Copies {
    pub(super) fn leave_canvas(&mut self) {
        self.0 = None;
    }

    pub(super) fn daemon_left(&mut self) {
        if let Some(copies) = &mut self.0 {
            copies.read_at = i64::MIN;
        }
    }
}

pub(crate) enum Worker<'a> {
    Here(&'a Node),
    Gone,
    NotRead,
}

impl Model {
    pub(super) fn copies_read(&mut self, new: ProjectCopies) {
        if self.is_newer(&new) {
            self.copy_cards.listed(&new.copies);
            self.copies.0 = Some(new);
        }
    }

    fn is_newer(&self, new: &ProjectCopies) -> bool {
        let known = self.copies.0.as_ref();
        Some(new.project_id) == self.project && known.is_none_or(|old| old.read_at < new.read_at)
    }

    pub(super) fn copies_change(&self, new: &ProjectCopies) -> bool {
        let known = self.copies.0.as_ref().map_or(&[][..], |old| &old.copies);
        self.is_newer(new) && (known != new.copies || self.copy_cards.any())
    }

    pub(super) fn copies_are_read(&self) -> bool {
        self.copies.0.is_some()
    }

    pub(crate) fn copies(&self) -> impl Iterator<Item = &FolderCopy> + Clone {
        let all = self.copies.0.iter().flat_map(|all| &all.copies);
        all.filter(|copy| !copy.gone)
    }

    pub(crate) fn copies_request(&self) -> Option<Call> {
        let project_id = self.project.filter(|_| self.connected)?;
        Some(Call::CopyList { project_id })
    }

    pub(crate) fn worker(&self, chat: &CopyChat) -> Worker<'_> {
        let project_id = chat.project_id;
        let nodes = match Some(project_id) == self.project {
            true => &self.nodes[..],
            false => (self.menu_nodes.get(&project_id)).map_or(&[][..], Vec::as_slice),
        };
        if let Some(head) = nodes.iter().find(|n| n.id == chat.node_id) {
            return Worker::Here(head);
        }
        let is_read = self.listed.contains(&Call::NodeList { project_id });
        match is_read || self.projects.iter().all(|p| p.id != project_id) {
            true => Worker::Gone,
            false => Worker::NotRead,
        }
    }

    pub(crate) fn go_to_worker(&mut self, node: NodeId) -> Vec<Call> {
        let mut workers = self.copies().flat_map(|copy| &copy.chats);
        let of = workers.find(|chat| chat.node_id == node);
        let Some(project) = of.map(|chat| chat.project_id) else {
            return vec![];
        };
        drop(workers);
        let node = Some(node);
        self.perform(Action::Open { project, node })
    }

    pub(crate) fn only_repo_or_workspace_name(&self) -> Option<String> {
        let project = self.current_project()?;
        let own = repos::folder_of(project).map(String::as_str);
        let folders: BTreeSet<&str> = own.into_iter().chain(self.repos.paths()).collect();
        let only = folders.first().filter(|_| folders.len() == 1);
        Some(only.map_or_else(
            || project.name.clone(),
            |path| folder_names(&[path]).concat(),
        ))
    }
}
