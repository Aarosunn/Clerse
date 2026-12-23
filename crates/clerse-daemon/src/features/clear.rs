//! `/clear`: a chat or a branch starts a new session where it stands (ADR 0015). The old session's
//! transcript goes later (`transcripts`).

use crate::App;
use crate::data::store::{Step, now_ms};
use crate::errors::{internal, not_found};
use crate::execution::start::not_hidden;
use crate::features::agents::refuse_agents_chat;
use crate::features::mode;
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

/// `busy` while a turn runs in the window; nothing changes when nothing was said since the last clear.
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

    let _order = app.clear_changes();
    let head = mode::window_head(&app.store, node_id)?;
    if app.is_window_busy(head) {
        return Err(RpcError::new(
            ErrorCode::Busy,
            "cannot clear while a turn is running in this window",
        ));
    }
    let nodes = app.store.window_nodes(head).map_err(internal)?;
    if nodes.iter().any(|n| n.status == NodeStatus::Streaming) {
        return Err(RpcError::new(
            ErrorCode::Busy,
            "cannot clear while a turn is running in this window",
        ));
    }

    // Snapshot first: the pool's mutex and the store's are never nested.
    // Evict any idle live process parked for this window (ADR 0009 / 0015).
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
    let mut replaced_sids = Vec::new();
    for n in &epoch_nodes {
        if let Some(sid) = n.claude_session_id.as_ref()
            && seen.insert((n.account_id, sid.clone()))
        {
            replaced_sids.push((n.account_id, sid.clone()));
        }
    }
    // Branches of the cleared messages become chats of their own (ADR 0015, `detached_from`).
    let window_ids: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    let epoch_ids: HashSet<NodeId> = epoch_nodes.iter().map(|n| n.id).collect();
    let visible = app
        .store
        .list_visible_nodes(node.project_id)
        .map_err(internal)?;
    let branch_heads: Vec<NodeId> = visible
        .iter()
        .filter(|n| {
            let made_at = n.content.branch_of.filter(|_| n.is_branch());
            (n.parent_id.into_iter().chain(made_at)).any(|id| epoch_ids.contains(&id))
                && !window_ids.contains(&n.id)
                && n.content.resend_of.is_none()
        })
        .map(|n| n.id)
        .collect();
    let changed = app
        .store
        .clear_window(
            head,
            new_epoch,
            &project.path,
            &replaced_sids,
            &branch_heads,
            now_ms(),
        )
        .map_err(internal)?;
    for node in changed {
        app.emit(node.project_id, Event::NodeUpdated { node });
    }

    app.emit(
        node.project_id,
        Event::ChatCleared {
            node_id: head,
            session_epoch: new_epoch,
        },
    );
    Ok(ChatCleared {
        node_id: head,
        session_epoch: new_epoch,
    })
}

#[cfg(test)]
mod tests;
