use std::borrow::Cow;

use super::*;
use clerse_protocol::{ChatRepos, ItemState, Repo};

#[derive(Default)]
pub(super) struct Repos {
    of_chats: Option<IdMap<NodeId, Vec<Repo>>>,
    picked: IdMap<ProjectId, Vec<String>>,
    look_answered: bool,
}

impl Repos {
    pub(super) fn leave_canvas(&mut self) {
        self.of_chats = None;
    }

    fn listed(&mut self, chats: Vec<ChatRepos>) {
        let lists = chats.into_iter().map(|c| (c.chat_id, c.repos));
        self.of_chats = Some(lists.collect());
    }

    fn is_gone(&mut self, path: &str) {
        let lists = self.of_chats.iter_mut().flat_map(IdMap::values_mut);
        for repo in lists.flatten().filter(|r| r.path == path) {
            repo.there = false;
        }
    }

    fn known(&self, path: String) -> Repo {
        let mut known = self.of_chats.iter().flat_map(IdMap::values).flatten();
        let there = known.find(|r| r.path == path).is_none_or(|r| r.there);
        Repo {
            path,
            there,
            not_linked: None,
        }
    }

    fn changed(&mut self, chat: ChatRepos) {
        let lists = self.of_chats.get_or_insert_default();
        lists.insert(chat.chat_id, chat.repos);
    }

    pub(super) fn pick_used(&mut self, project: ProjectId) {
        self.picked.remove(&project);
    }
}

pub(crate) fn folder_of(project: &Project) -> Option<&String> {
    Some(&project.path).filter(|path| project.home.as_ref() != Some(*path))
}

impl Model {
    pub(super) fn repos_read(&mut self, project: ProjectId, chats: Vec<ChatRepos>) {
        let mut without: Vec<(String, String)> = vec![];
        for repo in chats.iter().flat_map(|c| &c.repos) {
            if let Some(why) = &repo.not_linked
                && without.iter().all(|(path, _)| *path != repo.path)
            {
                without.push((repo.path.clone(), why.clone()));
            }
        }
        self.not_linked.insert(project, without);
        if Some(project) == self.project {
            self.repos.listed(chats);
            self.settle_left_repos();
        }
    }

    pub(super) fn repos_changed(&mut self, chat: ChatRepos) {
        self.repos.changed(chat);
        self.settle_left_repos();
    }

    pub(super) fn repo_added(&mut self, node: NodeId, path: &str, chat: ChatRepos) -> Vec<Call> {
        let named = chat.repos.iter().find(|r| r.path == path);
        let added = named.or(chat.repos.last()).map(|r| r.path.clone());
        self.repos_changed(chat);
        added.map_or_else(Vec::new, |path| self.ask_about_added(node, path))
    }

    pub fn repos_shown(&self, chat: Option<NodeId>) -> Option<Cow<'_, [Repo]>> {
        match chat {
            Some(chat) => self.repos_of(chat).map(Cow::Borrowed),
            None => self.first_repos().map(Cow::Owned),
        }
    }

    pub(crate) fn lacks_a_repo(&self, chat: Option<NodeId>) -> bool {
        let repos = self.repos_shown(chat);
        repos.is_some_and(|repos| repos.iter().any(|r| !r.there))
    }

    pub(super) fn look_for_repos(&mut self) -> Vec<Call> {
        self.status.clear();
        let look = self.project.map(|project_id| Call::RepoList { project_id });
        look.into_iter().collect()
    }

    pub(super) fn look_answered(&mut self, call: &Call) {
        if let Call::RepoList { project_id } = call {
            self.repos.look_answered |= Some(*project_id) == self.project;
        }
    }

    pub(crate) fn take_look_answered(&mut self) -> bool {
        std::mem::take(&mut self.repos.look_answered)
    }

    pub(super) fn repo_missing(&mut self, call: &Call, why: &RpcError) -> Option<Vec<Call>> {
        let path = why
            .path
            .as_deref()
            .filter(|_| why.code == ErrorCode::RepoMissing)?;
        let chat = self.waits_at(call)?;
        let Some(repos) = self.repos_of(chat) else {
            return Some(self.look_for_repos());
        };
        if repos.iter().all(|r| r.path != path) {
            return None;
        }
        self.repos.is_gone(path);
        self.status.clear();
        Some(vec![])
    }

    pub fn repos_of(&self, node: NodeId) -> Option<&[Repo]> {
        let chat = self.root_of(node)?;
        let lists = self.repos.of_chats.as_ref()?;
        lists.get(&chat).map(Vec::as_slice)
    }

    pub fn folder_in_status(&self) -> Option<&str> {
        let project = self.current_project();
        let own = project
            .into_iter()
            .flat_map(|p| [Some(&p.path), p.home.as_ref()]);
        let picked = self.repos.picked.values().flatten();
        let repos = self.repos.of_chats.iter().flat_map(IdMap::values).flatten();
        let folders = own.flatten().chain(repos.map(|r| &r.path)).chain(picked);
        folders
            .map(String::as_str)
            .filter(|folder| self.status.contains(folder))
            .max_by_key(|folder| folder.len())
    }

    pub(super) fn ask_for_new_list(&mut self, chat: NodeId) {
        if self.repos.of_chats.is_some() && self.repos_of(chat).is_none() {
            let list = self.repos_request(chat);
            self.view_calls.extend(list);
        }
    }

    pub(super) fn repos_as_of(&mut self, other: NodeId, chat_id: NodeId) {
        let not_listed = self.repos_of(chat_id).is_none();
        if let Some(repos) = self.repos_of(other).filter(|_| not_listed) {
            let repos = repos.to_vec();
            self.repos.changed(ChatRepos { chat_id, repos });
        }
    }

    pub fn repos_request(&self, node: NodeId) -> Option<Call> {
        let project_id = self.any_node(node)?.project_id;
        (self.connected).then_some(Call::RepoList { project_id })
    }

    pub fn add_repo(&mut self, node_id: NodeId, path: String) -> Vec<Call> {
        self.change_repos(Call::RepoAdd { node_id, path })
    }

    pub fn remove_repo(&mut self, node_id: NodeId, path: String) -> Vec<Call> {
        self.change_repos(Call::RepoRemove { node_id, path })
    }

    fn change_repos(&mut self, change: Call) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        vec![change]
    }

    /// What a chat made in the empty box begins with (REPOS.md, `branch.create`). `None`: not known yet.
    pub fn first_repos(&self) -> Option<Vec<Repo>> {
        if let Some(picked) = self.picked_repos() {
            let known = |path: &String| self.repos.known(path.clone());
            return Some(picked.iter().map(known).collect());
        }
        if let Some(chat) = self.sent_in_last() {
            return self.repos_of(chat).map(<[Repo]>::to_vec);
        }
        let project = self.current_project()?;
        let own = folder_of(project).cloned();
        Some(own.map(|path| self.repos.known(path)).into_iter().collect())
    }

    pub fn pick_repo(&mut self, path: String) {
        self.change_pick(|repos| {
            if !repos.contains(&path) {
                repos.push(path);
            }
        });
    }

    pub fn unpick_repo(&mut self, path: &str) {
        self.change_pick(|repos| repos.retain(|p| p != path));
    }

    fn change_pick(&mut self, change: impl FnOnce(&mut Vec<String>)) {
        let first = self.first_message.as_ref().map(|m| m.project);
        let coming = self
            .coming
            .all()
            .filter(|c| !c.is_note())
            .filter_map(|c| c.project);
        let mut on_its_way = coming.chain(first);
        if on_its_way.any(|p| Some(p) == self.project) {
            self.status = "a new chat is on its way: change its folders when it is there".into();
            return;
        }
        if let (Some(project), Some(repos)) = (self.project, self.first_repos()) {
            let mut repos = repos.into_iter().map(|r| r.path).collect();
            change(&mut repos);
            self.repos.picked.insert(project, repos);
        }
    }

    fn picked_repos(&self) -> Option<&Vec<String>> {
        let picked = self.repos.picked.get(&self.project?)?;
        self.chat_roots().is_empty().then_some(picked)
    }

    pub(super) fn picked_paths(&self) -> Option<Vec<String>> {
        self.picked_repos().cloned()
    }

    fn sent_in_last(&self) -> Option<NodeId> {
        let roots = self.chat_roots().into_iter();
        let here: IdSet<NodeId> = roots
            .filter(|n| n.content.state != ItemState::Archived)
            .map(|n| n.id)
            .collect();
        if here.is_empty() {
            return None;
        }
        let by_the_user = |n: &&Node| {
            let c = &n.content;
            let by_nobody = c.woken || c.shell_id.is_some() || c.written_by.is_some();
            n.role == Role::User && c.permission_mode.is_some() && !by_nobody
        };
        let mut replies: Vec<&Node> = self.nodes.iter().collect();
        replies.sort_unstable_by_key(|n| std::cmp::Reverse(n.id));
        replies.into_iter().find_map(|reply| {
            let message = &self.nodes[self.index_of(reply.parent_id?)?];
            let chat = self.root_of(Some(message).filter(by_the_user)?.id)?;
            here.contains(&chat).then_some(chat)
        })
    }
}
