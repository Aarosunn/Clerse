use crate::data::store::{DbResult, FirstRepos, Starts};
use crate::errors::{bad_request, internal};
use crate::execution::reply;
use crate::execution::start::check_options;
use crate::features::agents::refuse_agents_chat;
use crate::features::describe::shorten;
use crate::features::{canvas_chats, mode, plan, remote, saved_prompts, schedules, views};
use crate::{App, STOP_WAIT};
use clerse_protocol::FIRST_ACCOUNT;
use clerse_protocol::{
    Author, Event, ItemState, Node, NodeContent, NodeId, NodeStatus, PermissionMode, ProjectId,
    Role, RpcError, TurnOptions, preorder,
};
use rusqlite::OptionalExtension;
use std::collections::HashSet;
use std::sync::Arc;

pub(super) const MAX_TITLE: usize = 80;
pub(super) const MAX_DESCRIPTION: usize = 200;
const MAX_COLLECTION: usize = 60;
const MAX_DISPLAY_TEXT: usize = 1_000_000;

pub(crate) struct ChatPatch {
    pub title: Option<String>,
    pub tab_named: Option<bool>,
    pub description: Option<String>,
    pub by: Author,
    pub collection: Option<String>,
    pub state: Option<ItemState>,
    pub off_canvas: Option<bool>,
}

pub(super) fn not_found(what: &str, id: i64) -> RpcError {
    crate::errors::not_found(format!("no {what} {id}"))
}

pub(crate) const UNKNOWN_STATE: &str = "state is \"active\" or \"archived\"";

pub(crate) fn update_chat(
    app: &App,
    node_id: clerse_protocol::NodeId,
    p: ChatPatch,
) -> Result<Node, RpcError> {
    let _order = app.clear_changes();
    let node_id = app.store.first_attempt(node_id).map_err(internal)?;
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found("node", node_id))?;
    refuse_agents_chat(&node)?;
    let is_branch_head = !node.is_chat()
        && node.role == Role::User
        && app.store.is_marked_window_head(node.id).map_err(internal)?;
    if !node.is_chat() && !is_branch_head {
        return Err(bad_request(
            "chat.update takes a chat root or branch head node",
        ));
    }
    if is_branch_head && (p.collection.is_some() || p.state.is_some() || p.off_canvas.is_some()) {
        return Err(bad_request(
            "collection, state and off_canvas require the chat's root node",
        ));
    }
    if p.state == Some(ItemState::Unknown) {
        return Err(bad_request(UNKNOWN_STATE));
    }
    if p.by == Author::Agent
        && (p.tab_named.is_some()
            || p.collection.is_some()
            || p.state.is_some()
            || p.off_canvas.is_some())
    {
        return Err(bad_request(
            "the agent may only write title and description",
        ));
    }
    let mut changed = false;
    let node = app
        .store
        .patch_visible_node(node_id, |node| {
            let before = node.content.clone();
            let c = &mut node.content;
            if let Some(t) = p.title {
                set_text(&mut c.title, &mut c.title_by, t, p.by, MAX_TITLE)?;
            }
            if let Some(named) = p.tab_named {
                c.tab_named = named;
            }
            if let Some(d) = p.description {
                set_text(
                    &mut c.description,
                    &mut c.described_by,
                    d,
                    p.by,
                    MAX_DESCRIPTION,
                )?;
            }
            if let Some(o) = p.off_canvas {
                c.off_canvas = o;
            }
            if let Some(col) = p.collection {
                c.collection = check_collection(col)?;
            }
            if let Some(st) = p.state {
                c.state = st;
            }
            changed = node.content != before;
            Ok::<(), RpcError>(())
        })
        .map_err(internal)?
        .ok_or_else(|| not_found("node", node_id))??;
    if changed {
        app.emit(node.project_id, Event::NodeUpdated { node: node.clone() });
        app.inbox_changed.notify_waiters();
    }
    if node.content.state == ItemState::Archived {
        end_put_away(app);
    }
    Ok(node)
}

pub(crate) fn end_put_away(app: &App) {
    app.live
        .end_resting(|tip| is_put_away(app, tip) == Some(true));
}

pub(crate) fn is_put_away(app: &App, node: NodeId) -> Option<bool> {
    let read = || -> DbResult<bool> {
        if app.store.is_hidden(node)? {
            return Ok(true);
        }
        let Some(chat) = app.store.agents_chat(node).optional()? else {
            return Ok(false);
        };
        let Some(chat) = app.store.get_node(chat)? else {
            return Ok(false);
        };
        if chat.content.state == ItemState::Archived {
            return Ok(true);
        }
        let workspace = app.store.get_project(chat.project_id)?;
        Ok(workspace.is_some_and(|w| w.state == ItemState::Archived))
    };
    match read() {
        Ok(put_away) => Some(put_away),
        Err(e) => {
            eprintln!("clerse-daemon: whether node {node} is deleted or archived is unread: {e}");
            None
        }
    }
}

pub(crate) fn update_reply(
    app: &Arc<App>,
    node_id: NodeId,
    hidden: Option<bool>,
    display_text: Option<String>,
) -> Result<Node, RpcError> {
    let _order = app.clear_changes();
    crate::execution::start::not_hidden(app, node_id)?;
    if let Some(ref dt) = display_text
        && dt.chars().count() > MAX_DISPLAY_TEXT
    {
        return Err(bad_request(format!(
            "display_text over {MAX_DISPLAY_TEXT} characters"
        )));
    }
    let mut changed = false;
    let node = app
        .store
        .patch_visible_node(node_id, |node| {
            if node.role != Role::Assistant {
                return Err(bad_request("reply.update takes an assistant reply"));
            }
            if node.status == NodeStatus::Streaming {
                return Err(bad_request(
                    "wait for the reply to finish before editing or hiding it",
                ));
            }
            let before = node.content.clone();
            if let Some(h) = hidden {
                node.content.hidden = h;
            }
            if let Some(dt) = display_text {
                let t = dt.trim();
                node.content.display_text = (!t.is_empty()).then(|| t.to_owned());
            }
            changed = node.content != before;
            Ok::<(), RpcError>(())
        })
        .map_err(internal)?
        .ok_or_else(|| not_found("node", node_id))??;
    if changed {
        reply::tell(app, &node, Event::NodeUpdated { node: node.clone() });
    }
    Ok(node)
}

pub(crate) fn dock_branch(app: &Arc<App>, node_id: NodeId, docked: bool) -> Result<Node, RpcError> {
    let _order = app.clear_changes();
    crate::execution::start::not_hidden(app, node_id)?;
    let head = crate::features::mode::window_head(&app.store, node_id)?;
    let mut changed = false;
    let node = app
        .store
        .patch_visible_node(head, |node| {
            if node.is_chat() {
                return Err(bad_request("cannot dock a root chat"));
            }
            if node.content.docked != docked {
                node.content.docked = docked;
                changed = true;
            }
            Ok::<(), RpcError>(())
        })
        .map_err(internal)?
        .ok_or_else(|| not_found("node", head))??;
    if changed {
        app.emit(node.project_id, Event::NodeUpdated { node: node.clone() });
    }
    Ok(node)
}

pub(crate) async fn delete_branch(app: &Arc<App>, node_id: NodeId) -> Result<(), RpcError> {
    let _in_turn = app.undo_order.lock().await;
    let first = app.store.first_attempt(node_id).map_err(internal)?;
    let node =
        (app.store.get_node(first).map_err(internal)?).ok_or_else(|| not_found("node", node_id))?;
    crate::execution::start::not_hidden(app, node_id)?;
    refuse_agents_chat(&node)?;
    if node.is_chat() {
        return Err(bad_request(
            "a chat goes to the archive: chat.update with state \"archived\"",
        ));
    }
    let by = tokio::time::Instant::now() + STOP_WAIT;
    loop {
        let before = {
            let _order = app.clear_changes();
            app.find_windows()?;
            let attempts = app.store.attempts(node_id).map_err(internal)?;
            let under = nodes_under(app, &attempts)?;
            let ids: HashSet<NodeId> = under.iter().map(|n| n.id).collect();
            let mut running = app.busy_windows(&ids);
            for n in under.iter().filter(|n| n.status == NodeStatus::Streaming) {
                let head = mode::window_head(&app.store, n.id)?;
                if app.is_window_busy(head)? {
                    running.push(head);
                }
            }
            let is_under = |reply| ids.contains(&reply);
            if !running.is_empty() {
                Before::Stop(running)
            } else if remote::is_on_among(app, is_under) {
                Before::SwitchOff(ids)
            } else {
                app.stop_helpers(|reply| Ok(ids.contains(&reply)))?;
                let prompts_went = saved_prompts::windows_among(app, node.project_id, &ids);
                app.store.soft_delete_node(node_id).map_err(internal)?;
                app.live.end_resting(|tip| ids.contains(&tip));
                views::announce_calls(app, node.project_id, &ids);
                for node_id in attempts {
                    app.emit(node.project_id, Event::NodeDeleted { node_id });
                }
                for head in prompts_went {
                    saved_prompts::announce(app, node.project_id, head, vec![]);
                }
                schedules::windows_went_or_came(app, &ids);
                app.inbox_changed.notify_waiters();
                return Ok(());
            }
        };
        match before {
            Before::Stop(running) => app.stop_turns(&running, by).await?,
            Before::SwitchOff(_) if by <= tokio::time::Instant::now() => {
                return Err(remote::still_on());
            }
            Before::SwitchOff(ids) => remote::off_among(app, |reply| ids.contains(&reply)).await,
        }
    }
}

enum Before {
    Stop(Vec<NodeId>),
    SwitchOff(HashSet<NodeId>),
}

fn nodes_under(app: &App, attempts: &[NodeId]) -> Result<Vec<Node>, RpcError> {
    let mut under = vec![];
    for &a in attempts {
        under.extend(app.store.subtree(a).map_err(internal)?);
    }
    Ok(under)
}

pub(crate) fn standing_under(app: &App, node_id: NodeId) -> Result<Vec<Node>, RpcError> {
    let attempts = app.store.attempts(node_id).map_err(internal)?;
    let mut visible = HashSet::new();
    for &a in &attempts {
        visible.extend(app.store.visible_under(a).map_err(internal)?);
    }
    let nodes = nodes_under(app, &attempts)?;
    let in_order = preorder(&nodes).into_iter().map(|(i, _)| nodes[i].clone());
    Ok(in_order.filter(|n| visible.contains(&n.id)).collect())
}

pub(crate) async fn restore_branch(app: &App, node_id: NodeId) -> Result<Vec<Node>, RpcError> {
    let _in_turn = app.undo_order.lock().await;
    let node = (app.store.get_node(node_id).map_err(internal)?)
        .ok_or_else(|| not_found("node", node_id))?;
    let _canvas_order = app.canvases_stored();
    let order = app.clear_changes();
    if !app.store.restore_node(node_id).map_err(internal)? {
        return Ok(vec![]);
    }
    app.windows_changed();
    let attempts = app.store.attempts(node_id).map_err(internal)?;
    let under = nodes_under(app, &attempts)?;
    let under: HashSet<NodeId> = under.iter().map(|n| n.id).collect();
    let mut back = standing_under(app, node_id)?;
    for n in &back {
        app.emit(node.project_id, Event::NodeCreated { node: n.clone() });
    }
    plan::announce_restored(app, &back);
    views::announce_calls(app, node.project_id, &under);
    saved_prompts::announce_restored(app, node.project_id, &under);
    schedules::windows_went_or_came(app, &under);
    app.inbox_changed.notify_waiters();
    drop(order);
    if let Some(chat) = back.iter_mut().find(|n| n.is_chat()) {
        canvas_chats::settle_around(app, chat.id)?;
        let now = app.store.get_node(chat.id).map_err(internal)?;
        *chat = now.ok_or_else(|| not_found("node", node_id))?;
    }
    Ok(back)
}

pub(crate) enum BranchAt {
    Reply(NodeId),
    Message(NodeId),
}

pub(crate) fn create_branch(
    app: &App,
    project_id: ProjectId,
    at: BranchAt,
    options: TurnOptions,
    mode: Option<PermissionMode>,
) -> Result<Node, RpcError> {
    check_options(app, &options)?;
    let visible = |id: NodeId| {
        let node = app.store.get_node(id).map_err(internal)?;
        let node = node
            .filter(|n| n.project_id == project_id)
            .ok_or_else(|| not_found(&format!("node in project {project_id}:"), id))?;
        crate::execution::start::not_hidden(app, id)?;
        refuse_agents_chat(&node)?;
        Ok::<Node, RpcError>(node)
    };
    let (parent, account, branch_of, epoch) = match at {
        BranchAt::Message(id) => {
            let m = visible(id)?;
            if m.role != Role::User || m.status == NodeStatus::Draft {
                return Err(bad_request("a branch starts at a message that was sent"));
            }
            let parent = m.parent_id.map(visible).transpose()?;
            (
                parent,
                Some(m.account_id),
                Some(m.content.resend_of.unwrap_or(m.id)),
                m.content.session_epoch,
            )
        }
        BranchAt::Reply(id) => {
            let p = visible(id)?;
            let epoch = p.content.session_epoch;
            (Some(p), None, next_message(app, id)?, epoch)
        }
    };
    let account = (options.account_id.or(account)).or(parent.as_ref().map(|p| p.account_id));
    let (BranchAt::Reply(id) | BranchAt::Message(id)) = at;
    let mode = match mode {
        Some(mode) => mode,
        None => mode::for_account(&app.store, id, account.unwrap_or(FIRST_ACCOUNT))?,
    };
    let content = NodeContent {
        session_epoch: epoch,
        branch_head: true,
        branch_of,
        model: options.model,
        effort: options.effort,
        ..Default::default()
    };
    let parent_id = parent.map(|p| p.id);
    let node = app
        .store
        .insert_draft(
            account,
            project_id,
            parent_id,
            content,
            Starts::Branch(mode),
        )
        .map_err(internal)?;
    announce_new(app, &node, mode);
    Ok(node)
}

pub(crate) fn create_chat(
    app: &App,
    project_id: ProjectId,
    options: TurnOptions,
    repos: FirstRepos,
) -> Result<Node, RpcError> {
    check_options(app, &options)?;
    let content = NodeContent {
        model: options.model,
        effort: options.effort,
        ..Default::default()
    };
    let (account, starts) = (options.account_id, Starts::Chat(repos));
    let node = app
        .store
        .insert_draft(account, project_id, None, content, starts)
        .map_err(internal)?;
    announce_new(app, &node, PermissionMode::default());
    Ok(node)
}

fn announce_new(app: &App, head: &Node, mode: PermissionMode) {
    app.emit(head.project_id, Event::NodeCreated { node: head.clone() });
    mode::announce(app, head, mode);
}

pub(crate) fn next_message(app: &App, parent: NodeId) -> Result<Option<NodeId>, RpcError> {
    app.store.window_continuation(parent).map_err(internal)
}

fn set_text(
    slot: &mut Option<String>,
    who: &mut Option<Author>,
    v: String,
    by: Author,
    max: usize,
) -> Result<(), RpcError> {
    if by == Author::Agent && *who == Some(Author::Owner) {
        return Ok(());
    }
    let v = v.trim();
    let v = if v.chars().count() > max {
        if by == Author::Owner {
            return Err(bad_request(format!("text over {max} characters")));
        }
        shorten(v, max)
    } else {
        v.to_owned()
    };
    if v.is_empty() {
        *slot = None;
        *who = None;
    } else {
        *slot = Some(v);
        *who = Some(by);
    }
    Ok(())
}

fn check_collection(c: String) -> Result<Option<String>, RpcError> {
    let c = c.trim();
    if c.chars().count() > MAX_COLLECTION {
        return Err(bad_request(format!(
            "collection over {MAX_COLLECTION} characters"
        )));
    }
    Ok((!c.is_empty()).then(|| c.to_owned()))
}

#[cfg(test)]
mod tests;
