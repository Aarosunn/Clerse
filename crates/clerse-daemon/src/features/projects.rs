use super::chat::not_found;
use crate::App;
use crate::errors::{bad_request, internal};
use crate::features::collections;
use clerse_protocol::{CollectionId, Event, ItemState, Project, ProjectId, ProjectPatch, RpcError};
use std::sync::Arc;

pub fn update_project(
    app: &Arc<App>,
    id: ProjectId,
    collection_id: Option<CollectionId>,
    state: Option<ItemState>,
) -> Result<Project, RpcError> {
    let _order = app.workspace_changes();
    let (p, changed) = app
        .store
        .update_project(id, collection_id, state)
        .map_err(internal)?
        .map_err(collections::refused)?;
    if changed {
        app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
    }
    Ok(p)
}

pub fn add_project(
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

pub fn restore_on_send(app: &Arc<App>, project: &Project) -> Result<(), RpcError> {
    if project.state == ItemState::Archived {
        restore(app, project.id)?;
    }
    Ok(())
}

/// Stamped `restored_at`, so Recent shows it on top. Not an archive's undo: that is
/// `project.update`, which keeps the canvas's old place.
pub fn restore(app: &Arc<App>, id: ProjectId) -> Result<Project, RpcError> {
    let _order = app.workspace_changes();
    let (p, changed) = app
        .store
        .restore_project(id)
        .map_err(internal)?
        .ok_or_else(|| not_found("workspace", id))?;
    if changed {
        app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
    }
    Ok(p)
}

pub fn update_projects(app: &Arc<App>, patches: &[ProjectPatch]) -> Result<Vec<Project>, RpcError> {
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
        }
    }
    Ok(done.into_iter().map(|(p, _)| p).collect())
}
