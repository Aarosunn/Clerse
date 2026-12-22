//! Views window fixtures: a chat drawn by `derive` as the app draws it, with its
//! Views window holding three cards, two windows, or with one card loose on the canvas.

use clerse_protocol::{
    Call, Event, Node, NodeContent, NodeStatus, Project, Role, View, ViewItem, ViewKind, ViewPlace,
    ViewState,
};

use crate::canvas::scene::Scene;

/// How the Views window is shown.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// Three cards tiled inside it.
    Three,
    /// Two cards in one window, the third in a second one.
    Two,
    /// Two cards inside, the third loose beside the section.
    Loose,
}

pub fn views_window(look: Look) -> Scene {
    const NOW: i64 = 1_764_200_000_000;
    let node = |id, parent_id, role, text: &str| Node {
        id,
        project_id: 1,
        parent_id,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            ..Default::default()
        },
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    };
    let nodes = vec![
        node(
            1,
            None,
            Role::User,
            "Make the permission timeout a setting.",
        ),
        node(
            2,
            Some(1),
            Role::Assistant,
            "A timeout field in PermissionSettings, clamped to a sane range.",
        ),
    ];
    let mut m = crate::state::Model::new("/w");
    m.on_connected();
    let project = Project {
        id: 1,
        path: "/w".into(),
        name: "clerse".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(serde_json::json!([project])));
    m.on_response(
        &Call::NodeList { project_id: 1 },
        Ok(serde_json::json!(nodes)),
    );
    let size = (440., 520.);
    let mut section = crate::canvas::section::Home::new(size, true).layout(1, (60., 100.));
    if look == Look::Two {
        section.windows = [(1, vec![1, 2]), (2, vec![3])]
            .map(|(id, cards)| clerse_protocol::ViewsWindow {
                id,
                cards,
                ..Default::default()
            })
            .to_vec();
    }
    let saved = clerse_protocol::CanvasLayout {
        sections: vec![section],
        ..Default::default()
    };
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(serde_json::json!(saved)),
    );
    m.select(Some(2));
    let cards = [
        (1, "Retry idea", "Deny on restart rather than replay."),
        (2, "cargo test", "test result: ok. 12 passed; 0 failed"),
        (
            3,
            "Open questions",
            "Who owns the timer?\nWhat if the socket drops?",
        ),
    ];
    for (id, title, text) in cards {
        let place = (look == Look::Loose && id == 3).then_some(ViewPlace {
            x: 1120.,
            y: 140.,
            w: 380.,
            h: 300.,
        });
        m.apply(Event::ViewUpdated {
            view: View {
                id,
                project_id: 1,
                node_id: Some(2),
                linked_id: place.is_none().then_some(1),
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
                place,
                created_at: 0,
                updated_at: 0,
            },
        });
    }
    let ui = crate::derive::UiState {
        new_chat_size: Some(size),
        zoom_percent: 100,
        ..Default::default()
    };
    crate::derive::derive(&m, &ui, NOW).scene
}
