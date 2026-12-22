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
    /// Two windows in one place, a tab each, and a third minimised to its symbol; the branch is
    /// open and two cards were opened from it. The chat is selected.
    Stack,
    /// [`Look::Stack`] with the shown Views window selected.
    Lit,
}

impl Look {
    fn stacked(self) -> bool {
        matches!(self, Look::Stack | Look::Lit)
    }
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
        account_id: 1,
        claude_session_id: None,
        x: 0.,
        y: 0.,
        created_at: NOW - 4 * 60_000,
    };
    let mut nodes = vec![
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
    if look.stacked() {
        nodes.extend([
            node(3, Some(2), Role::User, "Go on, and cover it with a test."),
            node(4, Some(3), Role::Assistant, "Two tests, both green."),
            node(5, Some(2), Role::User, "Read it from the environment"),
            node(
                6,
                Some(5),
                Role::Assistant,
                "CLERSE_TIMEOUT wins over the file.",
            ),
        ]);
    }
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
    if look.stacked() {
        section.windows = [
            (1, vec![1, 2], false),
            (2, vec![3], false),
            (3, vec![4], true),
        ]
        .map(|(id, cards, minimised)| clerse_protocol::ViewsWindow {
            id,
            cards,
            minimised,
            ..Default::default()
        })
        .to_vec();
        section.stacks = vec![clerse_protocol::ViewsStack {
            tabs: vec![1, 2],
            shown: 1,
        }];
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
        (4, "Names", "CLERSE_TIMEOUT"),
    ];
    let shown = if look.stacked() { 4 } else { 3 };
    for (id, title, text) in cards.into_iter().take(shown) {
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
                node_id: Some(if look.stacked() && id % 2 == 0 { 6 } else { 2 }),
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
                call: None,
                created_at: 0,
                updated_at: 0,
            },
        });
    }
    let ui = crate::derive::UiState {
        new_chat_size: Some(size),
        zoom_percent: 100,
        views_sel: (look == Look::Lit).then_some(crate::canvas::views_window::Selected {
            chat: 1,
            id: 1,
            over: Some(1),
        }),
        ..Default::default()
    };
    crate::derive::derive(&m, &ui, NOW).scene
}
