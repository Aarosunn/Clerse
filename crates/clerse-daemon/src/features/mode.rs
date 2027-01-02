//! Per-window permission modes (ADR 0023). `Bypass` reaches the CLI only from a user's
//! `chat.set_mode` pick for that window, or for the window a branch was made from.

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
const CLI_KEY: &str = "bypass_cli";

fn scope(head: NodeId) -> String {
    format!("window:{head}")
}

pub(crate) fn is_protected_setting(scope: &str, key: &str) -> bool {
    scope.starts_with("window:") || key == SETTING_KEY
}

pub(crate) fn mark_window_head(
    store: &Store,
    head: NodeId,
    mode: PermissionMode,
) -> Result<(), RpcError> {
    store
        .set_setting(&scope(head), SETTING_KEY, &json!(mode))
        .map_err(internal)
}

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

pub(crate) fn announce(app: &App, head: &Node, mode: PermissionMode) {
    if mode != PermissionMode::default() {
        let cli = bypass_cli(&app.store, head.id, mode);
        tell(app, head.project_id, head.id, mode, cli);
    }
}

pub(crate) fn for_account(
    store: &Store,
    node_id: NodeId,
    account: AccountId,
) -> Result<PermissionMode, RpcError> {
    for_window(store, window_head(store, node_id)?, account)
}

pub(crate) fn for_window(
    store: &Store,
    head: NodeId,
    account: AccountId,
) -> Result<PermissionMode, RpcError> {
    for_cli(store, head, driver_of(store, account)?)
}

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

type Idle = Vec<(u64, Purpose)>;

pub(crate) struct BypassEnd {
    pub(crate) head: NodeId,
    idle: Idle,
}

pub(crate) fn bypass_end(
    app: &App,
    head: NodeId,
    driver: Driver,
) -> Result<Option<BypassEnd>, RpcError> {
    if for_cli(&app.store, head, driver)? == get_for_head(&app.store, head)? {
        return Ok(None);
    }
    let idle = idle_in(app, head)?;
    Ok(Some(BypassEnd { head, idle }))
}

impl BypassEnd {
    pub(crate) fn announce(&self, app: &App, project: ProjectId) {
        expire_others(app, &self.idle, PermissionMode::Auto);
        tell(app, project, self.head, PermissionMode::Auto, None);
    }
}

pub(crate) fn has_continuation(store: &Store, parent_id: NodeId) -> Result<bool, RpcError> {
    store.child_left(parent_id).map_err(internal)
}

pub(crate) fn window_head(store: &Store, node_id: NodeId) -> Result<NodeId, RpcError> {
    store
        .window_head(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))
}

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
    let _order = app.mode_changes();
    set_in_order(app, &node, mode, account)
}

fn set_in_order(
    app: &Arc<App>,
    node: &Node,
    mode: PermissionMode,
    account: Option<AccountId>,
) -> Result<ChatMode, RpcError> {
    not_hidden(app, node.id)?;
    refuse_agents_chat(node)?;
    let head = window_head(&app.store, node.id)?;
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

pub(crate) fn idle_in(app: &App, head: NodeId) -> Result<Idle, RpcError> {
    let mut there = vec![];
    for (id, tip, setup) in app.live.list() {
        if app.store.window_head(tip).map_err(internal)? == Some(head) {
            there.push((id, setup.purpose));
        }
    }
    Ok(there)
}

fn put(
    app: &Arc<App>,
    project: ProjectId,
    head: NodeId,
    mode: PermissionMode,
    cli: Option<Driver>,
) -> Result<(), RpcError> {
    let prev = get_for_head(&app.store, head)?;
    let prev = (prev, bypass_cli(&app.store, head, prev));
    let idle = idle_in(app, head)?;
    if let Some(cli) = cli {
        (app.store.set_setting(&scope(head), CLI_KEY, &json!(cli))).map_err(internal)?;
    }
    let val = serde_json::to_value(mode).map_err(internal)?;
    app.store
        .set_setting(&scope(head), SETTING_KEY, &val)
        .map_err(internal)?;

    expire_others(app, &idle, mode);
    if prev != (mode, cli) {
        tell(app, project, head, mode, cli);
    }
    Ok(())
}

fn expire_others(app: &App, idle: &Idle, mode: PermissionMode) {
    for (id, purpose) in idle {
        if *purpose != (Purpose::Chat { mode }) {
            app.live.expire(*id);
        }
    }
}

fn tell(
    app: &App,
    project: ProjectId,
    node_id: NodeId,
    mode: PermissionMode,
    bypass_cli: Option<Driver>,
) {
    let told = Event::ChatModeUpdated {
        node_id,
        mode,
        bypass_cli,
    };
    app.emit(project, told);
}

pub(crate) fn event(store: &Store, node_id: NodeId, mode: PermissionMode) -> Event {
    Event::ChatModeUpdated {
        node_id,
        mode,
        bypass_cli: bypass_cli(store, node_id, mode),
    }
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
        let r = add_node(&app, pid, None, Role::User, NodeStatus::Done, None);
        let a1 = add_node(&app, pid, Some(r), Role::Assistant, NodeStatus::Done, None);
        set_mode(&app, a1, PermissionMode::Bypass, None).unwrap();
        assert_eq!(get_mode(&app, r).unwrap().mode, PermissionMode::Bypass);
        assert_eq!(get_mode(&app, a1).unwrap().mode, PermissionMode::Bypass);

        let b_tip = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Draft, None);
        mark_window_head(&app.store, b_tip, PermissionMode::Auto).unwrap();
        assert_eq!(window_head(&app.store, b_tip).unwrap(), b_tip);
        assert_eq!(get_mode(&app, b_tip).unwrap().mode, PermissionMode::Auto);
        assert!(!has_continuation(&app.store, a1).unwrap());
        let u2 = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Done, None);
        let a2 = add_node(&app, pid, Some(u2), Role::Assistant, NodeStatus::Done, None);
        assert_eq!(window_head(&app.store, u2).unwrap(), r);
        assert_eq!(window_head(&app.store, a2).unwrap(), r);
        assert_eq!(get_mode(&app, a2).unwrap().mode, PermissionMode::Bypass);

        assert!(has_continuation(&app.store, a1).unwrap());
        let f = add_node(&app, pid, Some(a1), Role::User, NodeStatus::Done, None);
        let fa = add_node(&app, pid, Some(f), Role::Assistant, NodeStatus::Done, None);
        assert_eq!(window_head(&app.store, f).unwrap(), f);
        assert_eq!(window_head(&app.store, fa).unwrap(), f);
        assert_eq!(get_mode(&app, fa).unwrap().mode, PermissionMode::Auto);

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

        let r_retry = add_node(&app, pid, None, Role::User, NodeStatus::Done, Some(r));
        assert_eq!(window_head(&app.store, r_retry).unwrap(), r);
        assert_eq!(
            get_mode(&app, r_retry).unwrap().mode,
            PermissionMode::Bypass
        );

        set_mode(&app, b_tip, PermissionMode::Bypass, None).unwrap();
        set_mode(&app, r, PermissionMode::Auto, None).unwrap();
        assert_eq!(get_mode(&app, b_tip).unwrap().mode, PermissionMode::Bypass);
        assert_eq!(get_mode(&app, a2).unwrap().mode, PermissionMode::Auto);
    }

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
        assert!(bypass_end(&app, r, Driver::Codex).unwrap().is_none());
        assert_eq!(modes(), [Auto, Auto, Bypass]);
        let end = bypass_end(&app, r, Driver::Claude).unwrap().unwrap();
        mark_window_head(&app.store, end.head, Auto).unwrap();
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

    #[test]
    fn an_agents_chat_never_reads_wider_than_the_chat_that_started_it() {
        use PermissionMode::{Auto, Bypass};
        let (_dir, app, pid) = test_app();
        let s = &app.store;
        let chat = add_node(&app, pid, None, Role::User, NodeStatus::Done, None);
        let agent_chat = |parent: NodeId| {
            let agent = clerse_protocol::Agent {
                chat_id: chat,
                ..clerse_protocol::Agent::started(pid, parent, "t", 1)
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

        for bogus in ["bypassPermissions", "ask", "plan"] {
            app.store
                .set_setting(&scope(r), SETTING_KEY, &json!(bogus))
                .unwrap();
            assert_eq!(get_for_head(&app.store, r).unwrap(), PermissionMode::Auto);
        }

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

    #[test]
    fn a_mode_that_comes_after_a_wipe_is_not_set() {
        let (_dir, app, pid) = test_app();
        let chat = add_node(&app, pid, None, Role::User, NodeStatus::Done, None);
        let node = app.store.get_node(chat).unwrap().unwrap();
        app.store.wipe(chat, 1).unwrap().unwrap();
        let late = set_in_order(&app, &node, PermissionMode::Bypass, None);
        assert_eq!(late.unwrap_err().code, ErrorCode::NotFound);
        let kept = get_for_head(&app.store, chat).unwrap();
        assert_eq!(kept, PermissionMode::Auto);
    }
}
