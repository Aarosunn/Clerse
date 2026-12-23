//! Per-window permission modes (`chat.set_mode`, `chat.get_mode`, `chat_mode_updated`; ADR 0023).
//!
//! Each chat or branch window owns its mode, stored in the `settings` table under
//! `window:<head>/permission_mode`. `settings.set` is blocked from touching `window:*` or
//! `permission_mode`, and the daemon reads no global setting, turn option or environment variable
//! for it: `Bypass` reaches the CLI only from a user's `chat.set_mode` pick for that window, or
//! for the window a branch was made from.
//!
//! A new chat is in `Auto`. A new branch (`branch.create`, `aside.branch`, a `turn.send` on a node
//! that already has a continuation) keeps the mode of its chat's window; a retry or an edit stays
//! in its window. An agent that gets a chat of its own never takes `Bypass` from its parent, no
//! client can change that chat's mode, and it never reads wider than its parent's (ADR 0023).
//!
//! `Bypass` is picked for one CLI, since it means something else in each: the pick is stored with
//! that CLI (`window:<head>/bypass_cli`), and counts for no other. The first turn on another one
//! ends it ([`moves_to`]), so going back does not bring it back.

use crate::App;
use crate::data::store::Store;
use crate::drivers::Purpose;
use crate::errors::{internal, not_found};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use clerse_protocol::{
    AccountId, ChatMode, Driver, Event, Node, NodeId, PermissionMode, ProjectId, RpcError,
};
use serde_json::json;
use std::sync::Arc;

const SETTING_KEY: &str = "permission_mode";
/// The CLI `Bypass` was picked for. Without it (a window that got its mode when it was made, a pick
/// from before this was stored): the CLI of the window's first message.
const CLI_KEY: &str = "bypass_cli";

fn scope(head: NodeId) -> String {
    format!("window:{head}")
}

/// True when `settings.set` must refuse `(scope, key)` so a client cannot forge a window mode or
/// try to configure a global permission mode outside `chat.set_mode`.
pub(crate) fn is_protected_setting(scope: &str, key: &str) -> bool {
    scope.starts_with("window:") || key == SETTING_KEY
}

/// Marks a new branch's first node as the head of its own window, in `mode`.
/// Roots (`parent_id == None`) are window heads without a row, and in `Auto` without one.
pub(crate) fn mark_window_head(
    store: &Store,
    head: NodeId,
    mode: PermissionMode,
) -> Result<(), RpcError> {
    store
        .set_setting(&scope(head), SETTING_KEY, &json!(mode))
        .map_err(internal)
}

/// Marks a node as the head of its own window, in `mode`, unless it is marked already.
pub(crate) fn ensure_window_head(
    store: &Store,
    head: NodeId,
    mode: PermissionMode,
) -> Result<(), RpcError> {
    if !store.is_marked_window_head(head).map_err(internal)? {
        mark_window_head(store, head, mode)?;
    }
    Ok(())
}

/// Tells clients of a new branch that is not in the default mode, so none shows `Auto` for it
/// until it asks. After the branch's `node_created`.
pub(crate) fn announce(app: &App, head: &Node, mode: PermissionMode) {
    if mode != PermissionMode::default() {
        app.emit(
            head.project_id,
            Event::ChatModeUpdated {
                node_id: head.id,
                mode,
                bypass_cli: bypass_cli(&app.store, head.id, mode),
            },
        );
    }
}

/// The mode a turn on `account` has in the window of `node_id`, and a branch made there for it.
pub(crate) fn for_account(
    store: &Store,
    node_id: NodeId,
    account: AccountId,
) -> Result<PermissionMode, RpcError> {
    for_window(store, window_head(store, node_id)?, account)
}

/// [`for_account`] for window `head`.
pub(crate) fn for_window(
    store: &Store,
    head: NodeId,
    account: AccountId,
) -> Result<PermissionMode, RpcError> {
    for_cli(store, head, driver_of(store, account)?)
}

/// The mode of window `head` for the CLI `driver`: `Bypass` only when it was picked for that one.
pub(crate) fn for_cli(
    store: &Store,
    head: NodeId,
    driver: Driver,
) -> Result<PermissionMode, RpcError> {
    let mode = get_for_head(store, head)?;
    if mode != PermissionMode::Bypass || picked_for(store, head)? == driver {
        return Ok(mode);
    }
    Ok(PermissionMode::Auto)
}

/// The CLI the mode of window `head`, `mode`, is for: that of a `Bypass`.
fn bypass_cli(store: &Store, head: NodeId, mode: PermissionMode) -> Option<Driver> {
    let picked = (mode == PermissionMode::Bypass).then(|| picked_for(store, head).ok());
    picked.flatten()
}

fn picked_for(store: &Store, head: NodeId) -> Result<Driver, RpcError> {
    let stored = store.get_setting(&scope(head), CLI_KEY).map_err(internal)?;
    if let Some(v) = stored {
        return Ok(serde_json::from_value(v).unwrap_or(Driver::Unknown));
    }
    let node = store.get_node(head).map_err(internal)?;
    let node = node.ok_or_else(|| not_found(format!("no node {head}")))?;
    driver_of(store, node.account_id)
}

fn driver_of(store: &Store, account: AccountId) -> Result<Driver, RpcError> {
    let row = store.account(account).map_err(internal)?;
    let row = row.ok_or_else(|| not_found(format!("no account {account}")))?;
    Ok(row.driver)
}

/// A turn on the CLI `driver` is about to go on in window `head`: a `Bypass` picked for another CLI
/// is over. Reads again under the lock, so a pick made meanwhile for this CLI stays.
pub(crate) fn moves_to(
    app: &Arc<App>,
    project: ProjectId,
    head: NodeId,
    driver: Driver,
) -> Result<(), RpcError> {
    let _order = app.mode_changes();
    if for_cli(&app.store, head, driver)? != get_for_head(&app.store, head)? {
        put(app, project, head, PermissionMode::Auto, None)?;
    }
    Ok(())
}

/// True when a new child of `parent_id` would not continue `parent_id`'s own window: a visible
/// child (not an explicitly marked branch/fork head) already continues it or forked off it ([`Store::child_left`]).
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
/// back to the default, `Auto`: never to `Bypass`. An agent's own chat is in `Bypass` only while
/// the chat that started it is too, for the agent's CLI.
pub(crate) fn get_for_head(store: &Store, head: NodeId) -> Result<PermissionMode, RpcError> {
    let stored = store
        .get_setting(&scope(head), SETTING_KEY)
        .map_err(internal)?;
    let mode = stored
        .and_then(|v| serde_json::from_value::<PermissionMode>(v).ok())
        .unwrap_or_default();
    if mode == PermissionMode::default() {
        return Ok(mode);
    }
    let node = store.get_node(head).map_err(internal)?;
    let Some((agent, account)) = node.and_then(|n| Some((n.content.agent_id?, n.account_id)))
    else {
        return Ok(mode);
    };
    match store.agent_parent(agent).map_err(internal)? {
        Some(parent) => for_account(store, parent, account),
        None => Ok(PermissionMode::default()),
    }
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
        bypass_cli: bypass_cli(&app.store, head, mode),
    })
}

/// `chat.set_mode`: set the permission mode for the window `node_id` belongs to, evict any idle
/// live process for that window whose mode now differs, and emit `chat_mode_updated` on change.
/// Refused for an agent's own chat: the user picks a mode for a chat they talk to.
/// `account`: whose CLI a `Bypass` is for; without it, that of the window's last message.
pub(crate) fn set_mode(
    app: &Arc<App>,
    node_id: NodeId,
    mode: PermissionMode,
    account: Option<AccountId>,
) -> Result<ChatMode, RpcError> {
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    not_hidden(app, node_id)?;
    refuse_agents_chat(&node)?;

    let _order = app.mode_changes();
    let head = window_head(&app.store, node_id)?;
    let mut cli = None;
    if mode == PermissionMode::Bypass {
        let account = match account {
            Some(id) => id,
            None => {
                let line = app.store.window_line_ids(head).map_err(internal)?;
                let last = line.last().map(|&id| app.store.get_node(id));
                let last = last.transpose().map_err(internal)?.flatten();
                last.map_or(node.account_id, |n| n.account_id)
            }
        };
        cli = Some(driver_of(&app.store, account)?);
    }
    put(app, node.project_id, head, mode, cli)?;
    Ok(ChatMode {
        node_id: head,
        mode,
        bypass_cli: cli,
    })
}

/// The processes that idle in window `head`, by their id in the pool. Err: that of one cannot be told.
pub(crate) fn idle_in(app: &App, head: NodeId) -> Result<Vec<(u64, Purpose)>, RpcError> {
    let mut there = vec![];
    // The pool's lock is free again before the store is asked.
    for (id, tip, purpose) in app.live.list() {
        if app.store.window_head(tip).map_err(internal)? == Some(head) {
            there.push((id, purpose));
        }
    }
    Ok(there)
}

/// Stores `mode` for window `head` (a `Bypass` with the CLI it is for), ends its idle processes of another one and says so. The caller
/// holds [`App::mode_changes`].
fn put(
    app: &Arc<App>,
    project: ProjectId,
    head: NodeId,
    mode: PermissionMode,
    cli: Option<Driver>,
) -> Result<(), RpcError> {
    let prev = get_for_head(&app.store, head)?;
    let prev = (prev, bypass_cli(&app.store, head, prev));
    // Those of another mode have to go (ADR 0009 / 0013): known before anything changes.
    let idle = idle_in(app, head)?;
    // Before the mode: a `Bypass` never stands beside the CLI of an older pick.
    if let Some(cli) = cli {
        (app.store.set_setting(&scope(head), CLI_KEY, &json!(cli))).map_err(internal)?;
    }
    let val = serde_json::to_value(mode).map_err(internal)?;
    app.store
        .set_setting(&scope(head), SETTING_KEY, &val)
        .map_err(internal)?;

    for (id, purpose) in idle {
        if purpose != (Purpose::Chat { mode }) {
            app.live.expire(id);
        }
    }

    if prev != (mode, cli) {
        app.emit(
            project,
            Event::ChatModeUpdated {
                node_id: head,
                mode,
                bypass_cli: cli,
            },
        );
    }
    Ok(())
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
    fn a_window_keeps_its_own_mode_through_branches_forks_and_retries() {
        let (_dir, app, pid) = test_app();
        // Main chat: R -> A1
        let r = add_node(&app, pid, None, Role::User, NodeStatus::Done, None);
        let a1 = add_node(&app, pid, Some(r), Role::Assistant, NodeStatus::Done, None);
        set_mode(&app, a1, PermissionMode::Bypass, None).unwrap();
        assert_eq!(get_mode(&app, r).unwrap().mode, PermissionMode::Bypass);
        assert_eq!(get_mode(&app, a1).unwrap().mode, PermissionMode::Bypass);

        // Branch created from tip A1 (A1 has no continuation yet): a window with a mode of its own.
        let b_tip = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Draft, None);
        mark_window_head(&app.store, b_tip, PermissionMode::Auto).unwrap();
        assert_eq!(window_head(&app.store, b_tip).unwrap(), b_tip);
        assert_eq!(get_mode(&app, b_tip).unwrap().mode, PermissionMode::Auto);
        // Continuing the main chat from A1 still sees no continuation yet, so U2 belongs to R!
        assert!(!has_continuation(&app.store, a1).unwrap());
        let u2 = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Done, None);
        let a2 = add_node(&app, pid, Some(u2), Role::Assistant, NodeStatus::Done, None);
        assert_eq!(window_head(&app.store, u2).unwrap(), r);
        assert_eq!(window_head(&app.store, a2).unwrap(), r);
        assert_eq!(get_mode(&app, a2).unwrap().mode, PermissionMode::Bypass);

        // Now A1 HAS continuation U2: another unmarked child F is a direct fork, a window of its own.
        assert!(has_continuation(&app.store, a1).unwrap());
        let f = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Done, None);
        let fa = add_node(&app, pid, Some(f), Role::Assistant, NodeStatus::Done, None);
        assert_eq!(window_head(&app.store, f).unwrap(), f);
        assert_eq!(window_head(&app.store, fa).unwrap(), f);
        assert_eq!(get_mode(&app, fa).unwrap().mode, PermissionMode::Auto);

        // A retry of U2 stands in its place in the same window, in that window's mode.
        let retry = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Done, Some(u2));
        let retry_a = add_node(
            &app,
            pid,
            Some(retry),
            Role::Assistant,
            NodeStatus::Done,
            None,
        );
        assert_eq!(window_head(&app.store, retry).unwrap(), r);
        assert_eq!(window_head(&app.store, retry_a).unwrap(), r);
        assert_eq!(
            get_mode(&app, retry_a).unwrap().mode,
            PermissionMode::Bypass
        );

        // Of the first message too: the window stays R's.
        let r_retry = add_node(&app, pid, None, Role::User, NodeStatus::Done, Some(r));
        assert_eq!(window_head(&app.store, r_retry).unwrap(), r);
        assert_eq!(
            get_mode(&app, r_retry).unwrap().mode,
            PermissionMode::Bypass
        );

        // Setting the mode of one changes only that one.
        set_mode(&app, b_tip, PermissionMode::Bypass, None).unwrap();
        set_mode(&app, r, PermissionMode::Auto, None).unwrap();
        assert_eq!(get_mode(&app, b_tip).unwrap().mode, PermissionMode::Bypass);
        assert_eq!(get_mode(&app, a2).unwrap().mode, PermissionMode::Auto);
    }

    /// Who the pick is for: the account named with it, else the one of the last message. A window
    /// that got its mode without a pick has it for the CLI it began with.
    #[test]
    fn bypass_counts_for_the_cli_it_was_picked_for() {
        use PermissionMode::{Auto, Bypass};
        let (_dir, app, pid) = test_app();
        let add = |driver, name: &str| {
            let row = crate::data::store::AccountRow {
                id: 0,
                driver,
                name: name.into(),
                bin: None,
                config_dir: Some(format!("/{name}")),
            };
            app.store.add_account(&row).unwrap()
        };
        let (second, codex) = (add(Driver::Claude, "two"), add(Driver::Codex, "codex"));
        let r = add_node(&app, pid, None, Role::User, NodeStatus::Done, None);
        let a = add_node(&app, pid, Some(r), Role::Assistant, NodeStatus::Done, None);
        let modes = || [1, second, codex].map(|id| for_account(&app.store, a, id).unwrap());

        set_mode(&app, a, Bypass, None).unwrap();
        assert_eq!(modes(), [Bypass, Bypass, Auto]);
        let mut events = app.events.subscribe();
        let set = set_mode(&app, a, Bypass, Some(codex)).unwrap();
        assert_eq!(modes(), [Auto, Auto, Bypass], "a new pick");
        assert_eq!(set.bypass_cli, Some(Driver::Codex));
        assert_eq!(get_mode(&app, a).unwrap(), set);
        let said = format!(
            "{:?}",
            events.try_recv().expect("the other apps hear of it")
        );
        assert!(said.contains("Codex"), "{said}");
        // A turn there keeps it, one elsewhere ends it for good.
        moves_to(&app, pid, r, Driver::Codex).unwrap();
        assert_eq!(modes(), [Auto, Auto, Bypass]);
        moves_to(&app, pid, r, Driver::Claude).unwrap();
        assert_eq!(modes(), [Auto, Auto, Auto]);
        let now = get_mode(&app, a).unwrap();
        assert_eq!((now.mode, now.bypass_cli), (Auto, None));
        assert!(set_mode(&app, a, Bypass, Some(99)).is_err());
        assert_eq!(modes(), [Auto, Auto, Auto]);

        let b = add_node(&app, pid, Some(a), Role::User, NodeStatus::Draft, None);
        mark_window_head(&app.store, b, Bypass).unwrap();
        let of = |id| for_account(&app.store, b, id).unwrap();
        assert_eq!([1, second, codex].map(of), [Bypass, Bypass, Auto]);
    }

    /// Whatever is stored for an agent's own chat, it is in `Bypass` only while every chat above
    /// it is.
    #[test]
    fn an_agents_chat_never_reads_wider_than_the_chat_that_started_it() {
        use PermissionMode::{Auto, Bypass};
        let (_dir, app, pid) = test_app();
        let s = &app.store;
        let chat = add_node(&app, pid, None, Role::User, NodeStatus::Done, None);
        // An agent of `parent`, with a chat of its own; its first message.
        let agent_chat = |parent: NodeId| {
            let agent = clerse_protocol::Agent {
                id: 0,
                project_id: pid,
                chat_id: chat,
                parent_node_id: parent,
                parent_agent_id: None,
                tool_call_id: "t".into(),
                child_node_id: None,
                description: String::new(),
                agent_type: None,
                model: None,
                account_id: None,
                effort: None,
                status: clerse_protocol::AgentStatus::Running,
                stuck: None,
                asks_folder: false,
                tool_call_count: 0,
                recent_tools: vec![],
                steps: vec![],
                answer: None,
                started_at: 1,
                ended_at: None,
            };
            let content = NodeContent {
                agent_id: Some(s.save_agent(&agent, None).unwrap().id),
                ..Default::default()
            };
            (s.insert_node(pid, None, Role::User, NodeStatus::Done, content))
                .unwrap()
                .id
        };
        let codex = {
            let row = crate::data::store::AccountRow {
                id: 0,
                driver: Driver::Codex,
                name: "Codex".into(),
                bin: None,
                config_dir: Some("/codex".into()),
            };
            s.add_account(&row).unwrap()
        };
        let child = agent_chat(chat);
        let grandchild = agent_chat(child);
        let read = || [child, grandchild].map(|id| get_mode(&app, id).unwrap().mode);

        set_mode(&app, chat, Bypass, None).unwrap();
        assert_eq!(read(), [Auto, Auto], "it takes no mode from its parent");
        mark_window_head(s, grandchild, Bypass).unwrap();
        assert_eq!(read(), [Auto, Auto], "capped by its own parent, an agent");
        mark_window_head(s, child, Bypass).unwrap();
        assert_eq!(read(), [Bypass, Bypass]);
        set_mode(&app, chat, Bypass, Some(codex)).unwrap();
        assert_eq!(read(), [Auto, Auto], "picked for another CLI than theirs");
        set_mode(&app, chat, Auto, None).unwrap();
        assert_eq!(read(), [Auto, Auto], "the user took it back");
    }

    #[test]
    fn corrupt_or_global_settings_never_produce_bypass() {
        let (_dir, app, pid) = test_app();
        let r = add_node(&app, pid, None, Role::User, NodeStatus::Draft, None);
        app.store
            .set_setting("global", "permission_mode", &json!("bypass"))
            .unwrap();
        app.store
            .set_setting("global", "default_permission_mode", &json!("bypass"))
            .unwrap();
        assert_eq!(get_mode(&app, r).unwrap().mode, PermissionMode::Auto);

        // Nor does a bogus value in the window's own row.
        for bogus in ["bypassPermissions", "ask", "plan"] {
            app.store
                .set_setting(&scope(r), SETTING_KEY, &json!(bogus))
                .unwrap();
            assert_eq!(get_for_head(&app.store, r).unwrap(), PermissionMode::Auto);
        }

        // Unknown and hidden nodes return not_found.
        assert_eq!(get_mode(&app, 9999).unwrap_err().code, ErrorCode::NotFound);
        let child = add_node(&app, pid, Some(r), Role::User, NodeStatus::Draft, None);
        app.store.soft_delete_node(child).unwrap();
        assert_eq!(
            set_mode(&app, child, PermissionMode::Auto, None)
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
    }
}
