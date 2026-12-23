//! Workspaces: adding one, its collection, archiving and restoring it. Its metadata lives in the
//! `projects` columns (its collection is a row of `collections`). Archive is soft: nothing here
//! deletes a row.

use super::chat::not_found;
use crate::App;
use crate::errors::{bad_request, internal};
use crate::features::collections;
use clerse_protocol::{CollectionId, Event, ItemState, Project, ProjectId, ProjectPatch, RpcError};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// `project.update`: the collection it moves to (one that exists and is not deleted), its state.
pub fn update_project(
    app: &Arc<App>,
    id: ProjectId,
    collection_id: Option<CollectionId>,
    state: Option<ItemState>,
) -> Result<Project, RpcError> {
    // Events in store order, with collection.delete / restore moving the same workspace.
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

/// How long a folder may take to say what it is: one on the network can hang.
const FOLDER_WAIT: Duration = Duration::from_secs(3);

/// The folder a user names as `path`: its canonical path, and its name.
pub fn folder_at(app: &App, path: &str) -> Result<(String, String), RpcError> {
    let named = PathBuf::from(path);
    let looked = app.looking.run(Path::new(path), FOLDER_WAIT, move |_| {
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

/// `project.add` of the canonical folder `path`: its workspace, made now when it has none
/// (`project_updated`), brought back when it is archived ([`restore`]). `collection_id` files a
/// new one only.
pub fn add_project(
    app: &Arc<App>,
    path: &str,
    name: &str,
    collection_id: Option<CollectionId>,
) -> Result<Project, RpcError> {
    let known = {
        // Held from the look-up to the event: a second add of the folder waits, and sees it.
        let _order = app.workspace_changes();
        match app.store.project_at(path).map_err(internal)? {
            Some(p) => p,
            None => {
                let p = match collection_id {
                    // The Hub's New: a new workspace lands in the collection it views (H8a).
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
    // Adding an archived workspace again brings it back to the top of Recent (picking its folder
    // restores it, menu.js).
    if known.state == ItemState::Archived {
        return restore(app, known.id);
    }
    Ok(known)
}

/// A message sent in an archived workspace brings it back to the top of Recent:
/// see [`restore`]. An active workspace is left alone (no event).
pub fn restore_on_send(app: &Arc<App>, project: &Project) -> Result<(), RpcError> {
    if project.state == ItemState::Archived {
        restore(app, project.id)?;
    }
    Ok(())
}

/// Bring archived workspace `id` back (adding its folder again, a send in it): active again, in
/// the collection it had, stamped `restored_at` so the Hub's Recent shows it on top (even when a
/// send was refused as busy and made no node), with the same `project_updated` as
/// `project.update`. An active workspace is returned as it is, no event. Not an archive's undo:
/// that is `project.update`, which keeps the canvas's old place.
pub fn restore(app: &Arc<App>, id: ProjectId) -> Result<Project, RpcError> {
    // Events in store order, with collection.delete / restore moving the same workspace.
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

/// `project.update_many`: every patch or none (one store transaction), then one
/// `project_updated` per workspace that changed, in order. A workspace named twice is a
/// `bad_request`: which of its patches should win is the caller's to say. No patches: `[]`, no
/// event.
pub fn update_projects(app: &Arc<App>, patches: &[ProjectPatch]) -> Result<Vec<Project>, RpcError> {
    let mut seen = std::collections::HashSet::new();
    if let Some(p) = patches.iter().find(|p| !seen.insert(p.project_id)) {
        return Err(bad_request(format!(
            "workspace {} is named twice",
            p.project_id
        )));
    }
    // Events in store order, with collection.delete / restore moving the same workspace.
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
