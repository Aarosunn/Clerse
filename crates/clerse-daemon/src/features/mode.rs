//! Per-window permission modes (`chat.set_mode`, `chat.get_mode`, `chat_mode_updated`; ADR 0013).
//!
//! Each chat or branch window owns its permission mode, stored in the `settings` table under
//! `window:<head>/permission_mode` (migrations 0023 and 0025 only backfill marks for branches and
//! forks made before they existed). `settings.set` is blocked from touching
//! `window:*` or `permission_mode`, and the daemon never reads any global setting or environment
//! variable for permission mode, so `Auto` and `Bypass` reach the CLI ONLY from a user's explicit
//! `chat.set_mode` pick for that window.
//!
//! Every newly created window (a new root chat, a `branch.create` branch, an `aside.branch`
//! btw-branch, a direct fork via `turn.send` on a node that already has a continuation, or a
//! `turn.resend` retry/edit sibling) starts in `Ask` whatever its parent's mode.

use crate::App;
use crate::data::store::Store;
use crate::drivers::claude::{internal, not_found, not_hidden};
use clerse_protocol::{ChatMode, Event, NodeId, PermissionMode, RpcError};
use serde_json::json;
use std::sync::Arc;

const SETTING_KEY: &str = "permission_mode";

fn scope(head: NodeId) -> String {
    format!("window:{head}")
}

/// True when `settings.set` must refuse `(scope, key)` so a client cannot forge a window mode or
/// try to configure a global permission mode outside `chat.set_mode`.
pub(crate) fn is_protected_setting(scope: &str, key: &str) -> bool {
    scope.starts_with("window:") || key == SETTING_KEY
}

/// Mark a newly created non-root branch/fork/resend node as the head of its own window in `Ask`.
/// Roots (`parent_id == None`) are implicitly window heads and default to `Ask` without a row.
pub(crate) fn mark_window_head(store: &Store, head: NodeId) -> Result<(), RpcError> {
    store
        .set_setting(&scope(head), SETTING_KEY, &json!("ask"))
        .map_err(internal)
}

/// Ensure a non-root node is marked as a window head without overwriting any mode already set.
pub(crate) fn ensure_window_head(store: &Store, head: NodeId) -> Result<(), RpcError> {
    if !store.is_marked_window_head(head).map_err(internal)? {
        mark_window_head(store, head)?;
    }
    Ok(())
}

/// Remove the explicit window-head mark from a non-root node (used when another attempt takes
/// over the parent's continuation slot during `branch.promote`).
pub(crate) fn unmark_window_head(store: &Store, head: NodeId) -> Result<(), RpcError> {
    store
        .delete_setting(&scope(head), SETTING_KEY)
        .map_err(internal)
}

/// True when a new child of `parent_id` would not continue `parent_id`'s own window: a visible
/// child (not a `resend_of` sibling, not an explicitly marked branch/fork head) already continues
/// it or forked off it ([`Store::child_left`]).
pub(crate) fn has_continuation(store: &Store, parent_id: NodeId) -> Result<bool, RpcError> {
    store.child_left(parent_id).map_err(internal)
}

/// The head node of the chat or branch window `node_id` belongs to (delegates to the single
/// store-level window-boundary rule in [`Store::window_head`]).
pub(crate) fn window_head(store: &Store, node_id: NodeId) -> Result<NodeId, RpcError> {
    store
        .window_head(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))
}

/// Read the stored permission mode for window `head`. Missing or unrecognized values always fall
/// back to `PermissionMode::Ask` — never `Auto` or `Bypass`.
pub(crate) fn get_for_head(store: &Store, head: NodeId) -> Result<PermissionMode, RpcError> {
    let stored = store
        .get_setting(&scope(head), SETTING_KEY)
        .map_err(internal)?;
    Ok(stored
        .and_then(|v| serde_json::from_value::<PermissionMode>(v).ok())
        .unwrap_or(PermissionMode::Ask))
}

/// `chat.get_mode`: current permission mode of the window `node_id` belongs to.
pub(crate) fn get_mode(app: &App, node_id: NodeId) -> Result<ChatMode, RpcError> {
    app.store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    not_hidden(app, node_id)?;
    let head = window_head(&app.store, node_id)?;
    let mode = get_for_head(&app.store, head)?;
    Ok(ChatMode {
        node_id: head,
        mode,
    })
}

/// `chat.set_mode`: set the permission mode for the window `node_id` belongs to, evict any idle
/// live process for that window whose mode now differs, and emit `chat_mode_updated` on change.
pub(crate) fn set_mode(
    app: &Arc<App>,
    node_id: NodeId,
    mode: PermissionMode,
) -> Result<ChatMode, RpcError> {
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    not_hidden(app, node_id)?;

    let _order = app.mode_changes();
    let head = window_head(&app.store, node_id)?;
    let prev = get_for_head(&app.store, head)?;
    let val = serde_json::to_value(mode).map_err(internal)?;
    app.store
        .set_setting(&scope(head), SETTING_KEY, &val)
        .map_err(internal)?;

    // Evict any idle process parked for this window under a different mode (ADR 0009 / 0013).
    // Snapshot first so the pool mutex and store mutex are never nested.
    for (id, tip, live_mode) in app.live.idle_modes() {
        if live_mode != mode && window_head(&app.store, tip).ok() == Some(head) {
            app.live.expire(id);
        }
    }

    if prev != mode {
        app.emit(
            node.project_id,
            Event::ChatModeUpdated {
                node_id: head,
                mode,
            },
        );
    }
    Ok(ChatMode {
        node_id: head,
        mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::Role;
    use clerse_protocol::{ErrorCode, NodeContent, NodeStatus};

    fn test_app() -> (tempfile::TempDir, Arc<App>, clerse_protocol::ProjectId) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("mode.db")).unwrap();
        let proj = store.add_project("/p/demo", "demo").unwrap();
        (dir, App::for_test(store), proj.id)
    }

    fn add_node(
        app: &App,
        pid: clerse_protocol::ProjectId,
        parent: Option<NodeId>,
        role: Role,
        status: NodeStatus,
        resend_of: Option<NodeId>,
    ) -> NodeId {
        app.store
            .insert_node(
                pid,
                parent,
                role,
                status,
                NodeContent {
                    text: "x".into(),
                    resend_of,
                    ..Default::default()
                },
            )
            .unwrap()
            .id
    }

    #[test]
    fn protected_settings_block_window_scopes_and_permission_mode_key() {
        assert!(is_protected_setting("window:1", "permission_mode"));
        assert!(is_protected_setting("window:99", "anything"));
        assert!(is_protected_setting("global", "permission_mode"));
        assert!(is_protected_setting("chat:1", "permission_mode"));
        assert!(!is_protected_setting("global", "model"));
        assert!(!is_protected_setting("chat:1", "slash_commands"));
        assert!(!is_protected_setting("project:1", "canvas_layout"));
    }

    #[test]
    fn window_head_isolates_branches_forks_and_resends_while_main_continues() {
        let (_dir, app, pid) = test_app();
        // Main chat: R -> A1
        let r = add_node(&app, pid, None, Role::User, NodeStatus::Done, None);
        let a1 = add_node(&app, pid, Some(r), Role::Assistant, NodeStatus::Done, None);
        set_mode(&app, a1, PermissionMode::Bypass).unwrap();
        assert_eq!(get_mode(&app, r).unwrap().mode, PermissionMode::Bypass);
        assert_eq!(get_mode(&app, a1).unwrap().mode, PermissionMode::Bypass);

        // Branch created from tip A1 (A1 has no continuation yet): must NOT inherit Bypass.
        let b_tip = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Draft, None);
        mark_window_head(&app.store, b_tip).unwrap();
        assert_eq!(window_head(&app.store, b_tip).unwrap(), b_tip);
        assert_eq!(get_mode(&app, b_tip).unwrap().mode, PermissionMode::Ask);
        // Continuing the main chat from A1 still sees no continuation yet, so U2 belongs to R!
        assert!(!has_continuation(&app.store, a1).unwrap());
        let u2 = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Done, None);
        let a2 = add_node(&app, pid, Some(u2), Role::Assistant, NodeStatus::Done, None);
        assert_eq!(window_head(&app.store, u2).unwrap(), r);
        assert_eq!(window_head(&app.store, a2).unwrap(), r);
        assert_eq!(get_mode(&app, a2).unwrap().mode, PermissionMode::Bypass);

        // Now A1 HAS continuation U2: another unmarked child F is a direct fork -> own window Ask.
        assert!(has_continuation(&app.store, a1).unwrap());
        let f = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Done, None);
        let fa = add_node(&app, pid, Some(f), Role::Assistant, NodeStatus::Done, None);
        assert_eq!(window_head(&app.store, f).unwrap(), f);
        assert_eq!(window_head(&app.store, fa).unwrap(), f);
        assert_eq!(get_mode(&app, fa).unwrap().mode, PermissionMode::Ask);

        // Resend of U2 (sibling under A1 with resend_of = Some(U2)): own window in Ask.
        let retry = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Done, Some(u2));
        let retry_a = add_node(
            &app,
            pid,
            Some(retry),
            Role::Assistant,
            NodeStatus::Done,
            None,
        );
        assert_eq!(window_head(&app.store, retry).unwrap(), retry);
        assert_eq!(window_head(&app.store, retry_a).unwrap(), retry);
        assert_eq!(get_mode(&app, retry_a).unwrap().mode, PermissionMode::Ask);

        // Resend of root R: new root with resend_of = Some(R) -> own window in Ask, never R!
        let r_retry = add_node(&app, pid, None, Role::User, NodeStatus::Done, Some(r));
        assert_eq!(window_head(&app.store, r_retry).unwrap(), r_retry);
        assert_eq!(get_mode(&app, r_retry).unwrap().mode, PermissionMode::Ask);

        // Setting mode on branch B_tip changes only B_tip, not R.
        set_mode(&app, b_tip, PermissionMode::Auto).unwrap();
        assert_eq!(get_mode(&app, b_tip).unwrap().mode, PermissionMode::Auto);
        assert_eq!(get_mode(&app, r).unwrap().mode, PermissionMode::Bypass);
    }

    #[test]
    fn corrupt_or_global_settings_never_produce_auto_or_bypass() {
        let (_dir, app, pid) = test_app();
        let r = add_node(&app, pid, None, Role::User, NodeStatus::Draft, None);
        app.store
            .set_setting("global", "permission_mode", &json!("bypass"))
            .unwrap();
        app.store
            .set_setting("global", "default_permission_mode", &json!("auto"))
            .unwrap();
        assert_eq!(get_mode(&app, r).unwrap().mode, PermissionMode::Ask);

        // Even a bogus value in the window's own row falls back safely to Ask.
        app.store
            .set_setting(&scope(r), SETTING_KEY, &json!("bypassPermissions"))
            .unwrap();
        assert_eq!(get_for_head(&app.store, r).unwrap(), PermissionMode::Ask);

        // Unknown and hidden nodes return not_found.
        assert_eq!(get_mode(&app, 9999).unwrap_err().code, ErrorCode::NotFound);
        let child = add_node(&app, pid, Some(r), Role::User, NodeStatus::Draft, None);
        app.store.soft_delete_node(child).unwrap();
        assert_eq!(
            set_mode(&app, child, PermissionMode::Auto)
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
    }
}
