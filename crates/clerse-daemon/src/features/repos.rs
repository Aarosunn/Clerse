use crate::App;
use crate::data::store::{DbResult, FirstRepos, Store};
use crate::errors::{bad_request, internal};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::chat::not_found;
use crate::features::projects::folder_at;
use clerse_protocol::{ChatRepos, Event, Node, NodeId, ProjectId, Repo, RpcError};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy)]
pub(crate) enum Of {
    Project(ProjectId),
    Chat(NodeId),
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
            Of::Chat(chat) => app.store.repos(chat).map(|list| vec![list]),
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

    /// `None`: a folder came since that was not looked at.
    pub(crate) fn seen(&self, app: &App) -> Result<Option<Vec<ChatRepos>>, RpcError> {
        let repo = |path: String| {
            let there = *self.there.get(&path)?;
            Some(Repo { path, there })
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

pub(crate) async fn tell(app: &App, changed: Changed) -> Result<Look, RpcError> {
    let mut look = Look::new(Of::Chat(changed.chat));
    let mut is_told = !changed.is_news;
    while !is_told {
        look.at_new_ones(app).await?;
        let _order = app.clear_changes();
        for chat in look.seen(app)?.into_iter().flatten() {
            app.emit(changed.project, Event::ChatReposUpdated { chat });
            is_told = true;
        }
    }
    Ok(look)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{Agent, ErrorCode, NodeContent, NodeStatus, Role};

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
