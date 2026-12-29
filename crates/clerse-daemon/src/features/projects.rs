use super::chat::not_found;
use super::clerse_folder::{are_all_in, with_folder};
use crate::App;
use crate::errors::{bad_request, internal};
use crate::features::{collections, links};
use crate::in_time::Late;
use clerse_protocol::{
    CollectionId, Event, INBOX, ItemState, Project, ProjectId, ProjectPatch, RpcError, RulesGo,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn update_project(
    app: &Arc<App>,
    id: ProjectId,
    collection_id: Option<CollectionId>,
    state: Option<ItemState>,
    rules_go: Option<RulesGo>,
) -> Result<Project, RpcError> {
    if state == Some(ItemState::Unknown) {
        return Err(bad_request(super::chat::UNKNOWN_STATE));
    }
    if rules_go == Some(RulesGo::Unknown) {
        let known = "rules_go is \"clerse\", \"linked\" or \"repo\"";
        return Err(bad_request(known));
    }
    let order = app.workspace_changes();
    let update = |home: Option<&str>| {
        (app.store)
            .update_project(id, collection_id, state, rules_go, home)
            .map_err(internal)?
            .map_err(collections::refused)
    };
    let without_folder = match rules_go {
        None | Some(RulesGo::Repo) => None,
        Some(_) => (app.store.get_project(id).map_err(internal)?).filter(|p| p.home.is_none()),
    };
    let (p, changed) = match without_folder {
        Some(p) => with_folder(app, &p.name, |home| update(Some(home)))?,
        None => update(None)?,
    };
    if changed {
        app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
        app.inbox_changed.notify_waiters();
    }
    if p.state == ItemState::Archived {
        super::chat::end_put_away(app);
    }
    drop(order);
    if rules_go.is_some() {
        links::settle_and_tell(app, id, None);
    }
    Ok(p)
}

pub(crate) fn with_home(app: &App, project: &Project) -> Result<Project, RpcError> {
    let _order = app.workspace_changes();
    let project = (app.store.get_project(project.id).map_err(internal)?)
        .ok_or_else(|| not_found("project", project.id))?;
    if project.home.is_some() {
        return Ok(project);
    }
    let project = with_folder(app, &project.name, |home| {
        let updated = app
            .store
            .update_project(project.id, None, None, None, Some(home));
        let updated = updated.map_err(internal)?.map_err(collections::refused)?;
        Ok(updated.0)
    })?;
    app.emit_to_all(Event::ProjectUpdated {
        project: project.clone(),
    });
    Ok(project)
}

pub(super) const FOLDER_WAIT: Duration = Duration::from_secs(3);

pub(crate) enum NoFolder {
    Silent,
    Unread(std::io::Error),
    IsAFile,
    NotUtf8,
}

impl NoFolder {
    pub(crate) fn stops_a_message(&self, folder: &Path) -> String {
        let shown = folder.display();
        match self {
            Self::Unread(e) if e.kind() != std::io::ErrorKind::NotFound => {
                format!("The folder {shown} cannot be opened: {e}")
            }
            Self::Unread(_) | Self::IsAFile => format!(
                "The folder {shown} is not there: it was moved, renamed or deleted. Put it back, \
                 then send again."
            ),
            Self::Silent => {
                format!("The folder {shown} does not answer: is its drive connected?")
            }
            Self::NotUtf8 => {
                format!("The folder {shown} cannot be opened: its path is not valid UTF-8")
            }
        }
    }
}

pub(crate) fn folder_at(looking: &Late, path: &str) -> Result<(String, String), RpcError> {
    look_at(looking, path).map_err(|no| {
        bad_request(match no {
            NoFolder::Silent => format!("{path} does not answer: is its drive connected?"),
            NoFolder::Unread(e) => format!("{path}: {e}"),
            NoFolder::IsAFile => format!("{path} is not a directory"),
            NoFolder::NotUtf8 => "path is not valid UTF-8".into(),
        })
    })
}

pub(crate) fn look_at(looking: &Late, path: &str) -> Result<(String, String), NoFolder> {
    let named = PathBuf::from(path);
    let looked = looking.run(Path::new(path), FOLDER_WAIT, move |_| {
        let real = std::fs::canonicalize(named)?;
        let is_dir = real.is_dir();
        Ok::<_, std::io::Error>((real, is_dir))
    });
    let (real, is_dir) = (looked.ok_or(NoFolder::Silent)?).map_err(NoFolder::Unread)?;
    if !is_dir {
        return Err(NoFolder::IsAFile);
    }
    let name = real.file_name().map(|n| n.to_string_lossy().into_owned());
    let real = real.into_os_string().into_string();
    let real = real.map_err(|_| NoFolder::NotUtf8)?;
    let name = name.unwrap_or_else(|| real.clone());
    Ok((real, name))
}

pub(crate) fn add_project(
    app: &Arc<App>,
    path: &str,
    name: &str,
    collection_id: Option<CollectionId>,
) -> Result<Project, RpcError> {
    let known = {
        let _order = app.workspace_changes();
        match app.store.project_at(path).map_err(internal)? {
            Some(p) => p,
            None => return add_row(app, Some(path), name, collection_id),
        }
    };
    if known.state == ItemState::Archived {
        return restore(app, known.id);
    }
    Ok(known)
}

pub(crate) fn create_project(
    app: &Arc<App>,
    name: Option<&str>,
    collection_id: Option<CollectionId>,
) -> Result<Project, RpcError> {
    let _order = app.workspace_changes();
    let given = name.map(str::trim).filter(|n| !n.is_empty());
    let name = match given {
        Some(name) => name.to_owned(),
        None => {
            let projects = app.store.list_projects().map_err(internal)?;
            let taken: HashSet<String> = projects.into_iter().map(|p| p.name).collect();
            let mut names = (1..).map(|n| format!("Project {n}"));
            let free = names.find(|name| !taken.contains(name));
            free.expect("numbers do not end")
        }
    };
    add_row(app, None, &name, collection_id)
}

fn add_row(
    app: &Arc<App>,
    path: Option<&str>,
    name: &str,
    collection_id: Option<CollectionId>,
) -> Result<Project, RpcError> {
    let add = |path: &str, home: Option<&str>| {
        (app.store)
            .add_project_in(path, name, collection_id.unwrap_or(INBOX), home)
            .map_err(internal)?
            .map_err(collections::refused)
    };
    let p = match path {
        Some(path) if are_all_in(app, path)? => add(path, None)?,
        _ => with_folder(app, name, |home| add(path.unwrap_or(home), Some(home)))?,
    };
    app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
    Ok(p)
}

pub(crate) fn restore_on_send(app: &Arc<App>, project: &Project) -> Result<(), RpcError> {
    if project.state == ItemState::Archived {
        restore(app, project.id)?;
    }
    Ok(())
}

pub(crate) fn restore(app: &Arc<App>, id: ProjectId) -> Result<Project, RpcError> {
    let _order = app.workspace_changes();
    let (p, changed) = app
        .store
        .restore_project(id)
        .map_err(internal)?
        .ok_or_else(|| not_found("workspace", id))?;
    if changed {
        app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
        app.inbox_changed.notify_waiters();
    }
    Ok(p)
}

pub(crate) fn update_projects(
    app: &Arc<App>,
    patches: &[ProjectPatch],
) -> Result<Vec<Project>, RpcError> {
    if patches.iter().any(|p| p.state == Some(ItemState::Unknown)) {
        return Err(bad_request(super::chat::UNKNOWN_STATE));
    }
    let mut seen = std::collections::HashSet::new();
    if let Some(p) = patches.iter().find(|p| !seen.insert(p.project_id)) {
        return Err(bad_request(format!(
            "workspace {} is named twice",
            p.project_id
        )));
    }
    let _order = app.workspace_changes();
    let done = app
        .store
        .update_projects(patches)
        .map_err(internal)?
        .map_err(collections::refused)?;
    for (p, changed) in &done {
        if *changed {
            app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
            app.inbox_changed.notify_waiters();
        }
    }
    if done.iter().any(|(p, _)| p.state == ItemState::Archived) {
        super::chat::end_put_away(app);
    }
    Ok(done.into_iter().map(|(p, _)| p).collect())
}
