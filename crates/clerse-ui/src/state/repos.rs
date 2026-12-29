use super::*;
use clerse_protocol::{ChatRepos, ItemState, Repo};

#[derive(Default)]
pub(super) struct Repos {
    of_chats: Option<IdMap<NodeId, Vec<Repo>>>,
    picked: IdMap<ProjectId, Vec<Repo>>,
}

impl Repos {
    pub(super) fn leave_canvas(&mut self) {
        self.of_chats = None;
    }

    pub(super) fn listed(&mut self, chats: Vec<ChatRepos>) {
        let lists = chats.into_iter().map(|c| (c.chat_id, c.repos));
        self.of_chats = Some(lists.collect());
    }

    pub(super) fn changed(&mut self, chat: ChatRepos) {
        let lists = self.of_chats.get_or_insert_default();
        lists.insert(chat.chat_id, chat.repos);
    }

    pub(super) fn pick_used(&mut self, project: ProjectId) {
        self.picked.remove(&project);
    }
}

impl Model {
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
        let picked = self.repos.picked.values();
        let repos = (self.repos.of_chats.iter().flat_map(IdMap::values)).chain(picked);
        let folders = (own.flatten()).chain(repos.flatten().map(|r| &r.path));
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
            return Some(picked.clone());
        }
        if let Some(chat) = self.sent_in_last() {
            return self.repos_of(chat).map(<[Repo]>::to_vec);
        }
        let project = self.current_project()?;
        if project.home.as_ref() == Some(&project.path) {
            return Some(vec![]);
        }
        let mut known = self.repos.of_chats.iter().flat_map(IdMap::values).flatten();
        let there = known
            .find(|r| r.path == project.path)
            .is_none_or(|r| r.there);
        let path = project.path.clone();
        Some(vec![Repo {
            path,
            there,
            not_linked: None,
        }])
    }

    pub fn pick_repo(&mut self, path: String) {
        self.change_pick(|repos| {
            if repos.iter().all(|r| r.path != path) {
                repos.push(Repo {
                    path,
                    there: true,
                    not_linked: None,
                });
            }
        });
    }

    pub fn unpick_repo(&mut self, path: &str) {
        self.change_pick(|repos| repos.retain(|r| r.path != path));
    }

    fn change_pick(&mut self, change: impl FnOnce(&mut Vec<Repo>)) {
        let first = self.first_message.as_ref().map(|m| m.project);
        let coming = self.coming.all().filter_map(|c| c.project);
        let mut on_its_way = coming.chain(first);
        if on_its_way.any(|p| Some(p) == self.project) {
            self.status = "a new chat is on its way: change its folders when it is there".into();
            return;
        }
        if let (Some(project), Some(mut repos)) = (self.project, self.first_repos()) {
            change(&mut repos);
            self.repos.picked.insert(project, repos);
        }
    }

    fn picked_repos(&self) -> Option<&Vec<Repo>> {
        let picked = self.repos.picked.get(&self.project?)?;
        self.chat_roots().is_empty().then_some(picked)
    }

    pub(super) fn picked_paths(&self) -> Option<Vec<String>> {
        let picked = self.picked_repos()?.iter();
        Some(picked.map(|r| r.path.clone()).collect())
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
