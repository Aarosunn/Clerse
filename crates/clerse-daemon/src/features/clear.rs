//! `/clear`: a chat or a branch starts a new session where it stands (ADR 0015). The old session's
//! transcript goes later (`transcripts`).

use crate::App;
use crate::data::store::{Replaced, Step, now_ms};
use crate::errors::{internal, not_found};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::{canvas_chats, mode, remote, repos, views};
use clerse_protocol::{ChatCleared, ErrorCode, Event, Node, NodeId, NodeStatus, RpcError};
use std::collections::HashSet;
use std::sync::Arc;

/// The tail of `chain` since the latest `/clear`: a cleared window, and what branches off it, never
/// resumes or replays older messages (ADR 0015).
pub(crate) fn epoch_suffix(chain: &[Step], epoch: u32) -> &[Step] {
    let start = chain
        .iter()
        .rposition(|n| n.session_epoch != epoch)
        .map_or(0, |i| i + 1);
    &chain[start..]
}

pub(crate) fn a_reply_runs(app: &App, head: NodeId) -> Result<bool, RpcError> {
    if app.is_window_busy(head)? || remote::takes_phone_message(app, head) {
        return Ok(true);
    }
    let nodes = app.store.window_nodes(head).map_err(internal)?;
    Ok(nodes.iter().any(|n| n.status == NodeStatus::Streaming))
}

pub(crate) async fn switch_remote_off(app: &Arc<App>, node_id: NodeId) {
    let Some(head) = app
        .window_of(node_id)
        .filter(|head| remote::refuse_on(app, *head).is_err())
    else {
        return;
    };
    if matches!(a_reply_runs(app, head), Ok(false)) {
        remote::off_in(app, head).await;
    }
}

pub(crate) fn clear_window(app: &Arc<App>, node_id: NodeId) -> Result<ChatCleared, RpcError> {
    let node = app
        .store
        .get_node(node_id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    not_hidden(app, node_id)?;
    refuse_agents_chat(&node)?;
    let project = app
        .store
        .get_project(node.project_id)
        .map_err(internal)?
        .ok_or_else(|| internal("node's project is missing"))?;

    let _canvas_order = app.canvases_stored();
    let order = app.clear_changes();
    let head = mode::window_head(&app.store, node_id)?;
    if a_reply_runs(app, head)? {
        return Err(RpcError::new(
            ErrorCode::Busy,
            "cannot clear while a turn is running in this window",
        ));
    }
    remote::refuse_on(app, head)?;
    app.stop_helpers_in_window_of(head)?;
    let nodes = app.store.window_nodes(head).map_err(internal)?;

    for (id, _) in mode::idle_in(app, head)? {
        app.live.expire(id);
    }

    let current_epoch = app.store.window_epoch(head).map_err(internal)?;
    let epoch_nodes: Vec<&Node> = nodes
        .iter()
        .filter(|n| n.content.session_epoch == current_epoch && n.status != NodeStatus::Draft)
        .collect();
    if epoch_nodes.is_empty() {
        return Ok(ChatCleared {
            node_id: head,
            session_epoch: current_epoch,
        });
    }

    let new_epoch = current_epoch + 1;
    let mut seen = HashSet::new();
    let mut replaced = Vec::new();
    for n in &epoch_nodes {
        if let Some(sid) = n.claude_session_id.as_ref()
            && seen.insert((n.account_id, sid.clone()))
        {
            replaced.push(Replaced {
                account: n.account_id,
                session: sid.clone(),
                cwd: repos::ran_in(app, &project, n)?,
            });
        }
    }
    // Branches of the cleared messages become chats of their own (ADR 0015, `detached_from`).
    let window_ids: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    let epoch_ids: Vec<NodeId> = epoch_nodes.iter().map(|n| n.id).collect();
    let (mut branch_heads, mut waiting_heads) = (vec![], vec![]);
    for id in app.store.made_at(&epoch_ids).map_err(internal)? {
        if window_ids.contains(&id) {
            continue;
        }
        if !app.store.is_hidden(id).map_err(internal)? {
            branch_heads.push(id);
        } else if app.store.waits_without_window(id).map_err(internal)? {
            waiting_heads.push(id);
        }
    }
    let cut_loose = [&branch_heads[..], &waiting_heads].concat();
    let cleared = app
        .store
        .clear_window(head, new_epoch, &replaced, &cut_loose, now_ms())
        .map_err(internal)?;
    for node in cleared.nodes {
        app.emit(node.project_id, Event::NodeUpdated { node });
    }
    views::note_rewritten(app, &cleared.cards)?;
    views::announce(app, cleared.cards);
    app.emit(
        node.project_id,
        Event::ChatCleared {
            node_id: head,
            session_epoch: new_epoch,
        },
    );
    drop(order);
    app.inbox_changed.notify_waiters();
    if !branch_heads.is_empty() {
        canvas_chats::settle_around(app, head)?;
    }
    Ok(ChatCleared {
        node_id: head,
        session_epoch: new_epoch,
    })
}

#[cfg(test)]
mod tests;
