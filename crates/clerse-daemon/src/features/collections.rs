//! Collections (hub-spec 1, migration 0018): the Hub's named, ordered groups of workspaces, the
//! Inbox first. The store keeps the order and the rules (`data/store/collections.rs`); this checks
//! names, answers a refusal with a typed error, and tells every connection what changed: a
//! `project_updated` for each workspace that moved, then `collections_updated` with the list.
//! Each change and its events happen under [`App::workspace_changes`], so events go out in the
//! order the changes were stored.

use crate::App;
use crate::data::store::Refusal;
use crate::drivers::claude::{bad_request, internal, not_found};
use clerse_protocol::{Collection, CollectionId, ErrorCode, Event, Project, ProjectId, RpcError};

/// Longest name, in characters (as the free-text collection it replaces).
const MAX_NAME: usize = 60;

/// `collection.list`.
pub fn list(app: &App) -> Result<Vec<Collection>, RpcError> {
    app.store.list_collections().map_err(internal)
}

/// `collection.add`: last in the list.
pub fn add(app: &App, name: &str) -> Result<Collection, RpcError> {
    let name = check_name(name)?;
    let _order = app.workspace_changes();
    let c = app
        .store
        .add_collection(name)
        .map_err(internal)?
        .map_err(refused)?;
    announce(app, &[]);
    Ok(c)
}

/// `collection.move`: to index `to`.
pub fn move_to(app: &App, id: CollectionId, to: u32) -> Result<Collection, RpcError> {
    let _order = app.workspace_changes();
    let (c, moved) = app
        .store
        .move_collection(id, to)
        .map_err(internal)?
        .map_err(refused)?;
    if moved {
        announce(app, &[]);
    }
    Ok(c)
}

/// `collection.delete`: soft; its workspaces go to the Inbox. Returns their ids.
pub fn delete(app: &App, id: CollectionId) -> Result<Vec<ProjectId>, RpcError> {
    let _order = app.workspace_changes();
    let moved = app
        .store
        .delete_collection(id)
        .map_err(internal)?
        .map_err(refused)?;
    announce(app, &moved);
    Ok(moved.iter().map(|p| p.id).collect())
}

/// `collection.restore`: undo `collection.delete`; only the listed workspaces still in the Inbox
/// move back (no event when it was not deleted).
pub fn restore(
    app: &App,
    id: CollectionId,
    project_ids: &[ProjectId],
) -> Result<Collection, RpcError> {
    let _order = app.workspace_changes();
    let (c, moved) = app
        .store
        .restore_collection(id, project_ids)
        .map_err(internal)?
        .map_err(refused)?;
    if let Some(moved) = moved {
        announce(app, &moved);
    }
    Ok(c)
}

/// The answer to a refusal of the store's rules.
pub(crate) fn refused(r: Refusal) -> RpcError {
    match r {
        Refusal::NoCollection(id) => not_found(format!("no collection {id}")),
        Refusal::NoProject(id) => not_found(format!("no project {id}")),
        Refusal::InboxLocked => RpcError::new(
            ErrorCode::InboxLocked,
            "the Inbox stays first: it can't be deleted or moved, and nothing moves before it",
        ),
        Refusal::NameTaken => RpcError::new(
            ErrorCode::AlreadyExists,
            "a collection already has that name",
        ),
        Refusal::PastTheEnd => bad_request("that position is past the end of the list"),
    }
}

/// The name as it is stored: trimmed, then refused when empty, over [`MAX_NAME`] characters or
/// with a control character (a name is one line in the sidebar).
fn check_name(name: &str) -> Result<&str, RpcError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(bad_request("a collection needs a name"));
    }
    if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(bad_request(format!(
            "a collection name is at most {MAX_NAME} characters, with no control characters"
        )));
    }
    Ok(name)
}

/// Tell every connection: each workspace that moved, then the whole list as it is now. The caller
/// holds [`App::workspace_changes`], so the snapshots are still current. The change is stored
/// already, so a failure to read the list back is logged, not answered.
fn announce(app: &App, moved: &[Project]) {
    for p in moved {
        app.emit_to_all(Event::ProjectUpdated { project: p.clone() });
    }
    match app.store.list_collections() {
        Ok(collections) => app.emit_to_all(Event::CollectionsUpdated { collections }),
        Err(e) => eprintln!("clerse-daemon: could not read the collections back: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_trimmed_and_must_be_one_short_line() {
        assert_eq!(check_name("  Work ").unwrap(), "Work");
        assert_eq!(check_name(&"é".repeat(60)).unwrap().chars().count(), 60);
        for bad in ["", "   ", "a\nb", "tab\there", &"x".repeat(61)] {
            assert_eq!(
                check_name(bad).unwrap_err().code,
                ErrorCode::BadRequest,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn each_refusal_has_its_own_code() {
        let code = |r| refused(r).code;
        assert_eq!(code(Refusal::NoCollection(3)), ErrorCode::NotFound);
        assert_eq!(code(Refusal::NoProject(3)), ErrorCode::NotFound);
        assert_eq!(code(Refusal::InboxLocked), ErrorCode::InboxLocked);
        assert_eq!(code(Refusal::NameTaken), ErrorCode::AlreadyExists);
        assert_eq!(code(Refusal::PastTheEnd), ErrorCode::BadRequest);
    }
}
