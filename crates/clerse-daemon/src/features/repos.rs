use crate::App;
use crate::data::store::{DbResult, FirstRepos, Kind, Step, Store, Thing, works_in};
use crate::drivers::Folders;
use crate::errors::{bad_request, internal};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::chat::not_found;
use crate::features::folder::Folder;
use crate::features::links;
use crate::features::projects::{folder_at, with_home};
use clerse_protocol::{
    ChatRepos, Event, Node, NodeId, NodeStatus, Project, ProjectId, Repo, Role, RpcError,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(crate) enum Of {
    Project(ProjectId),
    Chat(ProjectId, NodeId),
}

pub(crate) struct Look {
    of: Of,
    there: HashMap<String, bool>,
}

impl Look {
    pub(crate) fn new(of: Of) -> Self {
        let there = HashMap::new();
        Self { of, there }
    }

    fn lists(&self, app: &App) -> Result<Vec<(NodeId, Vec<String>)>, RpcError> {
        match self.of {
            Of::Chat(_, chat) => app.store.repos(chat).map(|list| vec![list]),
            Of::Project(project) => {
                if app.store.get_project(project).map_err(internal)?.is_none() {
                    return Err(not_found("project", project));
                }
                app.store.repos_in(project)
            }
        }
        .map_err(internal)
    }

    pub(crate) async fn at_new_ones(&mut self, app: &App) -> Result<(), RpcError> {
        let paths = self.lists(app)?.into_iter().flat_map(|(_, paths)| paths);
        let new: BTreeSet<String> = paths.filter(|p| !self.there.contains_key(p)).collect();
        let looks: Vec<_> = (new.into_iter())
            .map(|path| {
                let (looking, at) = (app.looking.clone(), path.clone());
                let look = move || folder_at(&looking, &at).is_ok();
                (path, tokio::task::spawn_blocking(look))
            })
            .collect();
        for (path, look) in looks {
            self.there.insert(path, look.await.unwrap_or(false));
        }
        Ok(())
    }

    pub(crate) fn now(mut self, app: &App) -> Result<Vec<ChatRepos>, RpcError> {
        loop {
            if let Some(chats) = self.if_all_seen(app)? {
                return Ok(chats);
            }
            for path in self.lists(app)?.into_iter().flat_map(|(_, paths)| paths) {
                let look = |path: &String| folder_at(&app.looking, path).is_ok();
                self.there.entry(path).or_insert_with_key(look);
            }
        }
    }

    pub(crate) fn if_all_seen(&self, app: &App) -> Result<Option<Vec<ChatRepos>>, RpcError> {
        let (Of::Project(project) | Of::Chat(project, _)) = self.of;
        let links = links::of(app, project)?;
        let repo = |path: String| {
            let there = *self.there.get(&path)?;
            let not_linked = links.get(&path).cloned().flatten();
            Some(Repo {
                path,
                there,
                not_linked,
            })
        };
        let chat = |(chat_id, paths): (_, Vec<_>)| {
            let repos = paths.into_iter().map(repo).collect::<Option<_>>()?;
            Some(ChatRepos { chat_id, repos })
        };
        Ok(self.lists(app)?.into_iter().map(chat).collect())
    }
}

fn repo_at(app: &App, project: ProjectId, path: &str) -> Result<String, RpcError> {
    let (path, _) = folder_at(&app.looking, path)?;
    let project = app.store.get_project(project).map_err(internal)?;
    if project.and_then(|p| p.home).as_ref() == Some(&path) {
        return Err(bad_request(format!(
            "{path} is the project's own folder in Clerse and no repo"
        )));
    }
    Ok(path)
}

pub(crate) fn first(
    app: &App,
    project: ProjectId,
    given: Option<Vec<String>>,
) -> Result<FirstRepos, RpcError> {
    let Some(given) = given else {
        return Ok(FirstRepos::LastUsed);
    };
    let repos = given.iter().map(|path| repo_at(app, project, path));
    Ok(FirstRepos::These(repos.collect::<Result<_, _>>()?))
}

pub(crate) fn look_at(app: &App, node: NodeId) -> Result<Look, RpcError> {
    let project = in_a_chat(app, node)?.project_id;
    let (chat, _) = app.store.repos(node).map_err(internal)?;
    Ok(Look::new(Of::Chat(project, chat)))
}

pub(crate) struct Changed {
    project: ProjectId,
    chat: NodeId,
    is_news: bool,
}

pub(crate) fn add(app: &App, node: NodeId, path: &str) -> Result<Changed, RpcError> {
    let path = repo_at(app, in_a_chat(app, node)?.project_id, path)?;
    change(app, node, |store| store.add_repo(node, &path))
}

pub(crate) fn remove(app: &App, node: NodeId, path: &str) -> Result<Changed, RpcError> {
    change(app, node, |store| store.remove_repo(node, path))
}

fn change(
    app: &App,
    node: NodeId,
    make: impl FnOnce(&Store) -> DbResult<bool>,
) -> Result<Changed, RpcError> {
    let _order = app.clear_changes();
    let project = in_a_chat(app, node)?.project_id;
    let is_news = make(&app.store).map_err(internal)?;
    let (chat, _) = app.store.repos(node).map_err(internal)?;
    if is_news {
        app.note(Thing::of(Kind::ChatRepos, chat), project);
        app.inbox_changed.notify_waiters();
    }
    Ok(Changed {
        project,
        chat,
        is_news,
    })
}

fn in_a_chat(app: &App, id: NodeId) -> Result<Node, RpcError> {
    let node = app.store.get_node(id).map_err(internal)?;
    let node = node.ok_or_else(|| not_found("node", id))?;
    not_hidden(app, id)?;
    refuse_agents_chat(&node)?;
    Ok(node)
}

pub(crate) async fn tell(app: &Arc<App>, changed: Changed) -> Result<Look, RpcError> {
    let Changed {
        project,
        chat,
        is_news,
    } = changed;
    let app_c = app.clone();
    let settle = move || links::settle(&app_c, project, Some(chat));
    let reasons = tokio::task::spawn_blocking(settle).await;
    let mut look = Look::new(Of::Chat(project, chat));
    if is_news {
        tell_of(app, project, &mut look, |_| true).await?;
    }
    let told = is_news.then_some(chat);
    tell_reasons(app, project, &reasons.map_err(internal)?, told).await?;
    Ok(look)
}

pub(crate) async fn tell_reasons(
    app: &App,
    project: ProjectId,
    changed_at: &BTreeSet<String>,
    told: Option<NodeId>,
) -> Result<(), RpcError> {
    if changed_at.is_empty() {
        return Ok(());
    }
    let is_news = |chat: &ChatRepos| {
        let has_changed = chat.repos.iter().any(|r| changed_at.contains(&r.path));
        has_changed && Some(chat.chat_id) != told
    };
    tell_of(app, project, &mut Look::new(Of::Project(project)), is_news).await
}

async fn tell_of(
    app: &App,
    project: ProjectId,
    look: &mut Look,
    is_news: impl Fn(&ChatRepos) -> bool,
) -> Result<(), RpcError> {
    loop {
        look.at_new_ones(app).await?;
        let _order = app.clear_changes();
        if let Some(chats) = look.if_all_seen(app)? {
            for chat in chats.into_iter().filter(&is_news) {
                app.emit(project, Event::ChatReposUpdated { chat });
            }
            return Ok(());
        }
    }
}

pub(crate) fn sent_with(app: &App, message: NodeId) -> Result<Option<Vec<String>>, RpcError> {
    let message = app.store.get_node(message).map_err(internal)?;
    Ok(message.and_then(|message| message.content.repos))
}

pub(crate) fn ran_in(app: &App, project: &Project, reply: &Node) -> Result<String, RpcError> {
    let repos = match reply.parent_id {
        Some(message) => sent_with(app, message)?,
        None => None,
    };
    let folder = works_in(project, repos.as_deref());
    Ok(folder.display().to_string())
}

pub(crate) fn message_beside(chain: &[Step], starts_from: Option<usize>) -> Option<NodeId> {
    let sent = |s: &&Step| s.role == Role::User && s.status != NodeStatus::Draft;
    let before = &chain[..starts_from.unwrap_or(chain.len())];
    before.iter().rfind(sent).map(|s| s.id)
}

impl Folders {
    pub(crate) fn now(app: &App, project: &Project, node: NodeId) -> Result<Self, RpcError> {
        let (_, repos) = app.store.repos(node).map_err(internal)?;
        let found = |path: &String| Folder::found(app, path.as_ref());
        let mut found = (repos.iter().map(found).collect::<Result<Vec<_>, _>>()?).into_iter();
        if let Some(first) = found.next() {
            return Ok(Self::in_folders(app, project, first, found.collect()));
        }
        if project.home.is_none() {
            return Ok(Self::of(app, &with_home(app, project)?, Some(&[])));
        }
        Ok(Self::of(app, project, Some(&[])))
    }

    pub(crate) fn of_message(
        app: &App,
        project: &Project,
        message: NodeId,
    ) -> Result<Self, RpcError> {
        let repos = sent_with(app, message)?;
        let mut folders = Self::of(app, project, repos.as_deref());
        folders.others.retain(Folder::is_there);
        Ok(folders)
    }

    pub(crate) fn beside(
        app: &App,
        project: &Project,
        node: NodeId,
        chain: &[Step],
        starts_from: Option<usize>,
    ) -> Result<Self, RpcError> {
        match message_beside(chain, starts_from) {
            Some(message) => Self::of_message(app, project, message),
            None => Self::now(app, project, node),
        }
    }

    pub(crate) fn of(app: &App, project: &Project, repos: Option<&[String]>) -> Self {
        let works_in = Folder::of(app, works_in(project, repos));
        let others = repos.and_then(|repos| repos.get(1..)).into_iter().flatten();
        let others = others.map(|path| Folder::of(app, path.as_ref())).collect();
        Self::in_folders(app, project, works_in, others)
    }

    fn in_folders(app: &App, project: &Project, works_in: Folder, others: Vec<Folder>) -> Self {
        let clerse = project.home.as_ref();
        let folders = Self {
            works_in,
            others,
            clerse: clerse.map(|home| Folder::of(app, home.as_ref())),
            rules_go: project.rules_go,
            is_blank_project: clerse == Some(&project.path),
            our_links: BTreeSet::new(),
        }
        .without_a_deleted_clerse_folder();
        let our_links = links::that_claude_reads(app, &folders);
        Self {
            our_links,
            ..folders
        }
    }

    pub(crate) fn again(&self, app: &App) -> Self {
        let folder = |was: &Folder| Folder::of(app, was.named());
        Self {
            works_in: folder(&self.works_in),
            others: self.others.iter().map(folder).collect(),
            clerse: self.clerse.as_ref().map(folder),
            rules_go: self.rules_go,
            is_blank_project: self.is_blank_project,
            our_links: self.our_links.clone(),
        }
        .without_a_deleted_clerse_folder()
    }

    fn without_a_deleted_clerse_folder(mut self) -> Self {
        if !self.works_in_clerse() {
            self.clerse = self.clerse.filter(Folder::is_there);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::folder::tests::hang;
    use clerse_protocol::{Agent, ErrorCode, NodeContent};

    #[test]
    fn a_side_run_has_the_folders_of_a_message_that_are_still_there() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let [works_in, gone, other, home] = ["works_in", "gone", "other", "home"].map(|name| {
            let folder = dir.path().canonicalize().unwrap().join(name);
            std::fs::create_dir(&folder).unwrap();
            folder.to_str().unwrap().to_owned()
        });
        let project = store.add_project("/p", "p").unwrap().id;
        let home = store.update_project(project, None, None, None, Some(&home));
        let (project, _) = home.unwrap().unwrap();
        let message = |repos| {
            let sent = NodeContent {
                repos,
                ..Default::default()
            };
            let node = store.insert_node(project.id, None, Role::User, NodeStatus::Done, sent);
            node.unwrap().id
        };
        let all = vec![works_in.clone(), gone.clone(), other.clone()];
        let [with, without, old] = [Some(all), Some(vec![]), None].map(message);
        let app = App::for_test(store);
        std::fs::remove_dir(&gone).unwrap();
        let of = |message| Folders::of_message(&app, &project, message).unwrap();
        let named = |folders: &Folders| -> Vec<String> {
            let all = folders.all().map(Folder::named);
            all.map(|folder| folder.display().to_string()).collect()
        };
        let home = project.home.as_deref().unwrap();
        let [works_in, other] = [&works_in, &other].map(String::as_str);
        let folders = of(with);
        assert_eq!(folders.repos(), [works_in, other]);
        assert_eq!(named(&folders), [works_in, other, home]);
        assert_eq!(of(without).repos(), [""; 0]);
        assert_eq!(named(&of(without)), [home]);
        assert_eq!(named(&of(old)), ["/p", home]);

        std::fs::remove_dir(home).unwrap();
        assert_eq!(named(&of(with)), [works_in, other]);
        assert_eq!(folders.again(&app), of(with));
        assert_eq!(named(&of(without)), [home], "there is no other folder");
        std::fs::remove_dir(works_in).unwrap();
        assert_eq!(named(&of(with)), [works_in, other], "the start fails");
    }

    #[test]
    fn a_repo_that_goes_while_the_others_are_looked_at_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let repos = ["one", "two", "three"].map(|name| {
            let repo = dir.path().canonicalize().unwrap().join(name);
            std::fs::create_dir(&repo).unwrap();
            repo.to_str().unwrap().to_owned()
        });
        for gone in &repos {
            let store = Store::open(&dir.path().join("a.db")).unwrap();
            let project = store.add_project("/p", "p").unwrap();
            let empty = NodeContent::default();
            let chat = store.insert_node(project.id, None, Role::User, NodeStatus::Draft, empty);
            let chat = chat.unwrap().id;
            for repo in &repos {
                store.add_repo(chat, repo).unwrap();
            }
            let app = App::for_test(store);
            let folders = Folders::now(&app, &project, chat).unwrap();
            assert_eq!(folders.repos(), repos);
            let _ends = hang(&app.folder_paths, gone.as_ref());
            let why = Folders::now(&app, &project, chat).err();
            let says = format!("The folder {gone} does not answer: is its drive connected?");
            assert_eq!(why, Some(RpcError::repo_missing(gone, says)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_repo_that_leads_to_a_folder_without_a_utf8_name_cannot_be_opened() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("repo");
        let folder = dir.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
        std::fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        let app = App::for_test(Store::open(&dir.path().join("a.db")).unwrap());
        let link = link.to_str().unwrap();
        let says = format!("The folder {link} cannot be opened: its path is not valid UTF-8");
        let why = Folder::found(&app, link.as_ref()).err();
        assert_eq!(why, Some(RpcError::repo_missing(link, says)));
    }

    #[test]
    fn neither_an_agents_chat_nor_a_deleted_branch_changes_its_repos() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let folder = folder.to_str().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let node = |parent, role| {
            let empty = NodeContent::default();
            let node = store.insert_node(project, parent, role, NodeStatus::Done, empty);
            node.unwrap().id
        };
        let chat = node(None, Role::User);
        let reply = node(Some(chat), Role::Assistant);
        let branch = node(Some(reply), Role::User);
        let agent = Agent::started(project, reply, "t", 1);
        let agent = store.insert_agent(&agent, Default::default(), Default::default());
        let (_, task, _) = agent.unwrap();
        store.add_repo(chat, folder).unwrap();
        store.soft_delete_node(branch).unwrap();
        let app = App::for_test(store);
        for (id, code) in [
            (task.id, ErrorCode::BadRequest),
            (branch, ErrorCode::NotFound),
        ] {
            for change in [add, remove] {
                let refused = change(&app, id, folder).err();
                assert_eq!(refused.map(|e| e.code), Some(code), "node {id}");
            }
        }
        assert_eq!(app.store.repos(chat).unwrap().1, [folder]);
    }
}
