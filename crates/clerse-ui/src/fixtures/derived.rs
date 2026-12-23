//! A small project as the daemon would tell of it, drawn by the real derive: what the scenes in
//! `sections`, `views` and `sides` are made with, a chat with branches, and one after `/clear`.

use super::*;
use crate::derive::UiState;
use crate::state::Model;
use clerse_protocol::{
    Call, CanvasLayout, Event, Node, NodeContent, NodeId, NodeStatus, Project, Role, View, ViewId,
    ViewItem, ViewKind, ViewState,
};
use serde_json::json;

/// When these scenes are looked at.
pub(super) const NOW: i64 = 1_764_200_000_000;

/// Your message `id` after `parent_id`, four minutes old.
pub(super) fn you(id: NodeId, parent_id: Option<NodeId>, text: &str) -> Node {
    node(id, parent_id, Role::User, text)
}

/// A finished reply.
pub(super) fn agent(id: NodeId, parent_id: Option<NodeId>, text: &str) -> Node {
    node(id, parent_id, Role::Assistant, text)
}

fn node(id: NodeId, parent_id: Option<NodeId>, role: Role, text: &str) -> Node {
    Node {
        id,
        project_id: 1,
        parent_id,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        account_id: 1,
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    }
}

/// A connected model whose one project has `nodes`.
pub(super) fn model_of(nodes: &[Node]) -> Model {
    let mut m = Model::new("/w");
    m.on_connected();
    let project = Project {
        id: 1,
        path: "/w".into(),
        name: "clerse".into(),
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(json!([project])));
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m
}

/// The daemon has this layout saved.
pub(super) fn laid_out(m: &mut Model, saved: CanvasLayout) {
    m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(saved)));
}

/// An open note made at message `node_id`.
pub(super) fn note(id: ViewId, node_id: NodeId, title: &str, text: &str) -> View {
    View {
        id,
        project_id: 1,
        node_id: Some(node_id),
        linked_id: None,
        state: ViewState::Open,
        item: ViewItem {
            kind: ViewKind::Note,
            title: title.into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some(text.into()),
            media_type: None,
            data: None,
        },
        place: None,
        call: None,
        created_at: 0,
        updated_at: 0,
    }
}

/// The view at zoom 1, a new chat `size` big.
pub(super) fn ui_of(size: (f32, f32)) -> UiState {
    UiState {
        new_chat_size: Some(size),
        zoom_percent: 100,
        ..Default::default()
    }
}

pub(super) fn drawn(m: &Model, ui: &UiState) -> Scene {
    crate::derive::derive(m, ui, NOW).scene
}

/// C13: a derived chat (the artifact's Prefilled "Permission timeouts") with two sibling
/// branches off its replies and a sub-branch off the first branch, placed by the real derive:
/// each branch at its parent's bottom-right corner, the second sibling under the first
/// (`canvas::branches`). Windows 400 x 260 so the tree fits a 1800 x 1100 shot at zoom 1.
pub(super) fn canvas_branches() -> Scene {
    let mut nodes = vec![
        you(1, None, "Make the permission timeout a setting."),
        agent(2, Some(1), "A timeout field, clamped to a sane range."),
        you(3, Some(2), "Should Bash get a different timeout?"),
        agent(4, Some(3), "Probably: a command is judged in seconds."),
        you(5, Some(2), "Try a table keyed by tool instead."),
        agent(6, Some(5), "Bash 30 s, Edit 120 s, the rest the default."),
        you(7, Some(4), "What happens to a pending request on restart?"),
        agent(8, Some(7), "It is lost: I would deny on restart."),
        you(9, Some(6), "And WebFetch?"),
        agent(10, Some(9), "45 s, like a slow page."),
    ];
    for n in nodes.iter_mut().filter(|n| [5, 7, 9].contains(&n.id)) {
        n.content.branch_head = true;
    }
    drawn(&model_of(&nodes), &ui_of((400., 260.)))
}

/// A chat after `/clear` (REF `P9-clear`): the empty welcome under "New chat", its branch cut loose
/// where it stood ("forked from a cleared chat"), and its Views window with a card of each. A
/// second branch was minimised: it is a closed chat, so nothing here shows it.
pub(super) fn canvas_cleared() -> Scene {
    let cut = |id, text, off_canvas| {
        let mut n = you(id, None, text);
        n.content.branch_head = true;
        n.content.detached_from = Some(1);
        n.content.off_canvas = off_canvas;
        n
    };
    let mut nodes = vec![
        you(1, None, "Should Bash get a longer timeout?"),
        agent(2, Some(1), "Probably: a command can run for minutes."),
        cut(
            10,
            "Try a table keyed by tool instead of one number.",
            false,
        ),
        agent(
            11,
            Some(10),
            "Bash 30 s, Edit and Write 120 s, the rest the default.",
        ),
        cut(20, "What happens to a request over a restart?", true),
        agent(21, Some(20), "It is denied."),
    ];
    nodes[0].content.window_session_epoch = Some(1);
    let mut m = model_of(&nodes);
    for (id, at, text) in [(1, 2, "Bash is the slow one"), (2, 11, "30 s, then 120 s")] {
        let view = note(id, at, "note", text);
        m.apply(Event::ViewUpdated { view });
    }
    m.select(Some(1));
    let ui = UiState {
        zoom_percent: 76,
        ..ui_of((460., 640.))
    };
    drawn(&m, &ui)
}
