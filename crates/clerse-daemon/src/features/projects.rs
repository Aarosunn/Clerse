use super::chat::not_found;
use crate::App;
use crate::errors::{bad_request, internal};
use crate::features::collections;
use crate::in_time::Late;
use clerse_protocol::{CollectionId, Event, ItemState, Project, ProjectId, ProjectPatch, RpcError};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn update_project(
    app: &Arc<App>,
    id: ProjectId,
    collection_id: Option<CollectionId>,
    state: Option<ItemState>,
) -> Result<Project, RpcError> {
    if state == Some(ItemState::Unknown) {
        return Err(bad_request(super::chat::UNKNOWN_STATE));
    }
    let _order = app.workspace_changes();
    let (p, changed) = app
        .store
        .update_project(id, collection_id, state)
        .map_err(internal)?
        .map_err(collections::refused)?;
    if changed {
        app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
        app.inbox_changed.notify_waiters();
    }
    if p.state == ItemState::Archived {
        super::chat::end_put_away(app);
    }
    Ok(p)
}

const FOLDER_WAIT: Duration = Duration::from_secs(3);

pub(crate) fn folder_at(looking: &Late, path: &str) -> Result<(String, String), RpcError> {
    let named = PathBuf::from(path);
    let looked = looking.run(Path::new(path), FOLDER_WAIT, move |_| {
        let real = std::fs::canonicalize(named)?;
        let is_dir = real.is_dir();
        Ok::<_, std::io::Error>((real, is_dir))
    });
    let (real, is_dir) = looked
        .ok_or_else(|| bad_request(format!("{path} does not answer: is its drive connected?")))?
        .map_err(|e| bad_request(format!("{path}: {e}")))?;
    if !is_dir {
        return Err(bad_request(format!("{path} is not a directory")));
    }
    let name = real.file_name().map(|n| n.to_string_lossy().into_owned());
    let real = real
        .into_os_string()
        .into_string()
        .map_err(|_| bad_request("path is not valid UTF-8"))?;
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
            None => {
                let p = match collection_id {
                    Some(c) => app
                        .store
                        .add_project_in(path, name, c)
                        .map_err(internal)?
                        .map_err(collections::refused)?,
                    None => app.store.add_project(path, name).map_err(internal)?,
                };
                app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
                return Ok(p);
            }
        }
    };
    if known.state == ItemState::Archived {
        return restore(app, known.id);
    }
    Ok(known)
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
