//! Sections drawn by the real derive: the dragged section, the pushed neighbour, and the
//! tiled section in its states.

use super::*;

/// C9 / C30: a chat drawn by `derive` as the app draws it: two turns, a branch from its first
/// reply and a note View made at its last reply, tiled in the chat's section; chats made 440 x 300.
/// `drag` = the section dragged by its title that far (canvas px) and still held: the layout the
/// hold puts on (`UiState::section_hold`), which derive draws.
pub(super) fn canvas_section(drag: Option<(f32, f32)>) -> Scene {
    use clerse_protocol::{
        Call, Event, Node, NodeContent, NodeStatus, Project, Role, View, ViewItem, ViewKind,
        ViewState,
    };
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
    let nodes = vec![
        node(
            1,
            None,
            Role::User,
            "Show permission requests on the canvas.",
        ),
        node(
            2,
            Some(1),
            Role::Assistant,
            "Requests now appear as an inline card.",
        ),
        node(3, Some(2), Role::User, "Time them out after 60 seconds."),
        node(
            4,
            Some(3),
            Role::Assistant,
            "Done: a timeout field, clamped.",
        ),
        node(5, Some(2), Role::User, "Try a table keyed by tool instead."),
        node(
            6,
            Some(5),
            Role::Assistant,
            "Bash 30 s, Edit 120 s, the rest the default.",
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
    m.apply(Event::ViewUpdated {
        view: View {
            id: 1,
            project_id: 1,
            node_id: Some(4),
            linked_id: None,
            state: ViewState::Open,
            item: ViewItem {
                kind: ViewKind::Note,
                title: "Retry idea".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: Some("Deny on restart rather than replay.".into()),
                media_type: None,
                data: None,
            },
            place: None,
            created_at: 0,
            updated_at: 0,
        },
    });
    let mut ui = crate::derive::UiState {
        new_chat_size: Some((440., 300.)),
        zoom_percent: 100,
        ..Default::default()
    };
    if let Some((dx, dy)) = drag {
        let d = crate::derive::derive(&m, &ui, NOW);
        let s = &d.sections[0].layout;
        ui.section_hold = Some(clerse_protocol::SectionLayout {
            x: s.x + f64::from(dx),
            y: s.y + f64::from(dy),
            ..s.clone()
        });
    }
    crate::derive::derive(&m, &ui, NOW).scene
}

/// C10 / C31: two derived chats (each with a note View, sized 440 x 260 so both sections fit a
/// shot at zoom 1), before and after dropping chat 1's section onto chat 2's through the real
/// drop path (`canvas::drag::arrange`: the dropped section stays, the other yields 80 px clear).
pub(super) fn canvas_push(drop_delta: Option<(f32, f32)>) -> Scene {
    use clerse_protocol::{
        Call, Event, Node, NodeContent, NodeStatus, Project, Role, View, ViewItem, ViewKind,
        ViewState,
    };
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
    let nodes = vec![
        node(1, None, Role::User, "Fix the retry timeout."),
        node(2, Some(1), Role::Assistant, "Timeout clamped to 60 s."),
        node(3, None, Role::User, "Add section push-down."),
        node(
            4,
            Some(3),
            Role::Assistant,
            "Overlapping chats now yield 80 px clear.",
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
    for (id, node_id, title, text) in [
        (1, 2, "Retry notes", "Back off 200 ms, cap at 5 s."),
        (2, 4, "Push notes", "Keep GAP = 80 px between sections."),
    ] {
        m.apply(Event::ViewUpdated {
            view: View {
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
                created_at: 0,
                updated_at: 0,
            },
        });
    }
    let ui = crate::derive::UiState {
        new_chat_size: Some((440., 260.)),
        zoom_percent: 100,
        ..Default::default()
    };
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(serde_json::json!(clerse_protocol::CanvasLayout::default())),
    );
    if let Some((dx, dy)) = drop_delta {
        let d = crate::derive::derive(&m, &ui, NOW);
        let s = &d.sections[0];
        let moved = clerse_protocol::SectionLayout {
            x: s.layout.x + f64::from(dx),
            y: s.layout.y + f64::from(dy),
            ..s.layout.clone()
        };
        let mover = crate::canvas::relax::Mover {
            section: s.id,
            dir: Some(crate::canvas::relax::dir_of(dx, dy)),
        };
        let was = &s.layout;
        let _ =
            crate::canvas::drag::arrange(&mut m, &d.sections, was, moved, mover, "move section");
    }
    crate::derive::derive(&m, &ui, NOW).scene
}

/// The states `canvas_tiles` shows its section in.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tiles {
    Plain,
    Waiting,
    Folded,
    Drag,
    Chat,
    Views,
}

/// C21-C25: a derived chat with two branches from its first reply and two note Views made at its
/// last reply: one section, the chat a whole column, then the branches and the Views window in a
/// row. Its saved section stands at (-360, 100), so the whole of it shows in a 2600 x 1200 shot at
/// zoom 1.
pub(super) fn canvas_tiles(variant: Tiles) -> Scene {
    use clerse_protocol::{
        Call, Event, Node, NodeContent, NodeStatus, Project, Role, View, ViewItem, ViewKind,
        ViewState,
    };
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
        node(3, Some(2), Role::User, "Deny when the timer fires."),
        node(
            4,
            Some(3),
            Role::Assistant,
            "Done: the daemon denies on timeout.",
        ),
        node(5, Some(2), Role::User, "Try a table keyed by tool instead."),
        node(
            6,
            Some(5),
            Role::Assistant,
            "Bash 30 s, Edit 120 s, the rest the default.",
        ),
        node(
            7,
            Some(2),
            Role::User,
            "What happens to a request on restart?",
        ),
        node(
            8,
            Some(7),
            Role::Assistant,
            "It is lost: I would deny on restart.",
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
    let mut first = crate::canvas::section::Home::new(size, true).layout(1, (-360., 100.));
    first.folded = variant == Tiles::Folded;
    // The part a shot is about on screen: the right end (the chat's landing box) or the left
    // (the waiting section's tab and dot). Folded fits in full at 62% zoom.
    first.x += match variant {
        Tiles::Chat | Tiles::Views => -400.,
        Tiles::Waiting => 120.,
        Tiles::Folded => 420.,
        _ => 0.,
    };
    let saved = clerse_protocol::CanvasLayout {
        sections: vec![first],
        ..Default::default()
    };
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(serde_json::json!(saved)),
    );
    m.select(Some(4));
    for (id, title, text) in [
        (1, "Retry idea", "Deny on restart rather than replay."),
        (2, "cargo test", "test result: ok. 12 passed; 0 failed"),
    ] {
        m.apply(Event::ViewUpdated {
            view: View {
                id,
                project_id: 1,
                node_id: Some(4),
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
                created_at: 0,
                updated_at: 0,
            },
        });
    }
    if variant == Tiles::Waiting {
        m.apply(Event::ControlRequest(clerse_protocol::PermissionRequest {
            driver: clerse_protocol::Driver::Claude,
            request_id: "r1".into(),
            project_id: 1,
            node_id: 8,
            agent_id: None,
            allow: clerse_protocol::Allow::Always,
            tool_name: "Bash".into(),
            kind: crate::fixtures::kind_of("Bash"),
            input: serde_json::json!({"command": "cargo test"}),
            description: None,
            decision_reason: None,
            requested_at: None,
            deadline_ms: 0,
            tool_use_id: None,
            mode: Default::default(),
        }));
    }
    let mut ui = crate::derive::UiState {
        new_chat_size: Some(size),
        zoom_percent: 100,
        ..Default::default()
    };
    // Held mid-drag, the pointer where the release would land it (as `canvas::drag` holds it).
    let d = crate::derive::derive(&m, &ui, NOW);
    let s = &d.sections[0];
    let solved = crate::canvas::section::solve(&s.layout, &s.open);
    use crate::canvas::section::{Held, SectionDrop};
    ui.section_drop = match variant {
        Tiles::Drag => {
            let t = clerse_protocol::SectionTile::Branch(7);
            let (chat, own) = (solved.chat, solved.tile(t).expect("branch 7 is a tile"));
            let at = (chat.x + 60., chat.y + chat.h / 2.);
            let (_, mark) = crate::canvas::section::tile_drop(s, t, at).expect("a move");
            let by = (at.0 - own.x - 120., at.1 - own.y - 20.);
            Some(SectionDrop {
                root: 1,
                held: Held::Tile(7, by),
                mark: Some(mark),
            })
        }
        Tiles::Views => {
            let at = (solved.chat.x + 60., solved.chat.y + solved.chat.h / 2.);
            let t = clerse_protocol::SectionTile::Views;
            let (_, mark) = crate::canvas::section::tile_drop(s, t, at).expect("a move");
            Some(SectionDrop {
                root: 1,
                held: Held::Views,
                mark: Some(mark),
            })
        }
        Tiles::Chat => {
            let f = s.frame();
            let at = (f.x + f.w - 200., f.y + 300.);
            let (_, mark) = crate::canvas::section::chat_drop(s, at).expect("a flip");
            Some(SectionDrop {
                root: 1,
                held: Held::Chat,
                mark: Some(mark),
            })
        }
        _ => None,
    };
    crate::derive::derive(&m, &ui, NOW).scene
}
