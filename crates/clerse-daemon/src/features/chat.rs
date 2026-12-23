//! Chat metadata (title, description, collection), what a reply shows, and branches: made, docked,
//! deleted, restored.
//!
//! A chat is the tree under a root node, so its metadata lives in the root node's `content_json`
//! (no migration); its `collection` is still free text.

use crate::errors::{bad_request, internal};
use crate::execution::start::check_options;
use crate::features::agents::refuse_agents_chat;
use crate::features::describe::shorten;
use crate::features::{mode, views};
use crate::{App, STOP_WAIT};
use clerse_protocol::FIRST_ACCOUNT;
use clerse_protocol::{
    Author, Event, ItemState, Node, NodeContent, NodeId, NodeStatus, ProjectId, Role, RpcError,
    TurnOptions, preorder,
};
use std::collections::HashSet;
use std::sync::Arc;

pub(super) const MAX_TITLE: usize = 80;
pub(super) const MAX_DESCRIPTION: usize = 200;
const MAX_COLLECTION: usize = 60;
const MAX_DISPLAY_TEXT: usize = 1_000_000;

pub struct ChatPatch {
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

/// `chat.update`.
pub fn update_chat(
    app: &Arc<App>,
    node_id: clerse_protocol::NodeId,
    p: ChatPatch,
) -> Result<Node, RpcError> {
    let _order = app.clear_changes();
    // The first attempt at a retried message keeps the chat's or branch's name.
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
    // Read, patch and write under one store lock: the agent's title (a turn task) and an owner's
    // edit (a connection task) must not overwrite each other's field.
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
    }
    Ok(node)
}

/// `reply.update` (P7, P8): set or clear `hidden` and `display_text` on a finished assistant
/// reply. Original `content.text` and Claude's history are untouched.
pub fn update_reply(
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
        app.emit(node.project_id, Event::NodeUpdated { node: node.clone() });
    }
    Ok(node)
}

/// `branch.dock` (P9): dock or undock the branch window `node_id` belongs to onto its parent
/// message's version switcher. Persisted in the branch head's `content.docked`; emits
/// `node_updated` when changed.
pub fn dock_branch(app: &Arc<App>, node_id: NodeId, docked: bool) -> Result<Node, RpcError> {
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

/// `node.delete`: the branch that starts at message `node_id`, every attempt at it, once the turns
/// that run in it are stopped.
pub async fn delete_branch(app: &App, node_id: NodeId) -> Result<(), RpcError> {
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
        let running = {
            // No turn starts in the branch between the look and the delete.
            let _order = app.clear_changes();
            let attempts = app.store.attempts(node_id).map_err(internal)?;
            let under = nodes_under(app, &attempts)?;
            let ids: HashSet<NodeId> = under.iter().map(|n| n.id).collect();
            // Its windows (a turn that has no node yet too), and, when `node_id` is a message in
            // the middle of a window, that one if its reply is among them.
            let mut running = app.busy_windows(&ids);
            for n in under.iter().filter(|n| n.status == NodeStatus::Streaming) {
                let head = mode::window_head(&app.store, n.id)?;
                if app.is_window_busy(head) {
                    running.push(head);
                }
            }
            if running.is_empty() {
                app.store.soft_delete_node(node_id).map_err(internal)?;
                app.live.end_resting(|tip| ids.contains(&tip));
                // The cards get their content before the nodes that had it go.
                views::announce_calls(app, node.project_id, &ids);
                for node_id in attempts {
                    app.emit(node.project_id, Event::NodeDeleted { node_id });
                }
                return Ok(());
            }
            running
        };
        app.stop_turns(&running, by).await?;
    }
}

/// The messages `attempts` and everything after them.
fn nodes_under(app: &App, attempts: &[NodeId]) -> Result<Vec<Node>, RpcError> {
    let mut under = vec![];
    for &a in attempts {
        under.extend(app.store.subtree(a).map_err(internal)?);
    }
    Ok(under)
}

/// `node.restore`: undoes [`delete_branch`]. What came back, in preorder: a deeper branch deleted
/// on its own stays deleted.
pub async fn restore_branch(app: &App, node_id: NodeId) -> Result<Vec<Node>, RpcError> {
    let _in_turn = app.undo_order.lock().await;
    let node = (app.store.get_node(node_id).map_err(internal)?)
        .ok_or_else(|| not_found("node", node_id))?;
    {
        let _order = app.clear_changes();
        if !app.store.restore_node(node_id).map_err(internal)? {
            return Ok(vec![]);
        }
        app.windows_changed();
    }
    let attempts = app.store.attempts(node_id).map_err(internal)?;
    let under: HashSet<NodeId> = (nodes_under(app, &attempts)?.iter())
        .map(|n| n.id)
        .collect();
    let nodes = (app.store.list_visible_nodes(node.project_id)).map_err(internal)?;
    let back: Vec<Node> = (preorder(&nodes).into_iter())
        .map(|(i, _)| nodes[i].clone())
        .filter(|n| under.contains(&n.id))
        .collect();
    for n in &back {
        app.emit(node.project_id, Event::NodeCreated { node: n.clone() });
    }
    views::announce_calls(app, node.project_id, &under);
    Ok(back)
}

/// `branch.create`: an empty branch window (a draft user node) under the reply `parent_id`, beside
/// the message `message_id` (with the context that has: none for a chat's first message, so that
/// branch is a root), or, with neither, a new chat. `options` are kept on the draft.
pub fn create_branch(
    app: &App,
    project_id: ProjectId,
    parent_id: Option<NodeId>,
    message_id: Option<NodeId>,
    options: TurnOptions,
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
    let (parent, account, branch_of, epoch) = match (parent_id, message_id) {
        (Some(_), Some(_)) => {
            return Err(bad_request("give parent_id or message_id, not both"));
        }
        (None, Some(id)) => {
            let m = visible(id)?;
            if m.role != Role::User || m.status == NodeStatus::Draft {
                return Err(bad_request("a branch starts at a message that was sent"));
            }
            let parent = m.parent_id.map(visible).transpose()?;
            (
                parent,
                Some(m.account_id),
                Some(m.content.resend_of.unwrap_or(m.id)),
                // Its own, not its parent's: the first message after a `/clear` has no context.
                m.content.session_epoch,
            )
        }
        (Some(id), None) => {
            let p = visible(id)?;
            let epoch = p.content.session_epoch;
            (Some(p), None, next_message(app, id)?, epoch)
        }
        (None, None) => (None, None, None, 0),
    };
    let account = (options.account_id.or(account)).or(parent.as_ref().map(|p| p.account_id));
    // A branch keeps the mode of the chat window it is made from, if its CLI is the one that was
    // picked for (ADR 0023).
    let mode = (parent_id.or(message_id))
        .map(|id| mode::for_account(&app.store, id, account.unwrap_or(FIRST_ACCOUNT)))
        .transpose()?;
    let content = NodeContent {
        session_epoch: epoch,
        branch_head: parent_id.is_some() || message_id.is_some(),
        branch_of,
        model: options.model,
        effort: options.effort,
        ..Default::default()
    };
    let parent_id = parent.map(|p| p.id);
    let node = app
        .store
        .insert_draft(account, project_id, parent_id, content, mode)
        .map_err(internal)?;
    app.emit(project_id, Event::NodeCreated { node: node.clone() });
    mode::announce(app, &node, mode.unwrap_or_default());
    Ok(node)
}

/// The message a new branch at reply `parent` stands beside (`content.branch_of`): the one that
/// continues its window, if any does.
pub(crate) fn next_message(app: &App, parent: NodeId) -> Result<Option<NodeId>, RpcError> {
    app.store.window_continuation(parent).map_err(internal)
}

/// Owner beats agent; `""` clears. An agent's overlong text is cut, an owner's is refused.
fn set_text(
    slot: &mut Option<String>,
    who: &mut Option<Author>,
    v: String,
    by: Author,
    max: usize,
) -> Result<(), RpcError> {
    if by == Author::Agent && *who == Some(Author::Owner) {
        return Ok(()); // not an error: the agent path must never fail a turn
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
