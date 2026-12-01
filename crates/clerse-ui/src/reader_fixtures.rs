//! reading-1 and reading-2: read mode (V010-SPEC 8) built by the live `reader_scene` from a small
//! fixture model, so the shots draw exactly what the app draws (the hand-measured pre-run-7
//! Reader data is gone). reading-1: a chat read in the narrow layout, btws and a note on the
//! left, Views and branches on the right. reading-2: one of its branches read in the wide
//! layout ("from turn N" header) with the collection panel open.

use clerse_protocol::{Call, Project};
use serde_json::{Value, json};

use crate::derive::UiState;
use crate::reader::{ReaderScene, reader_scene};
use crate::state::Model;

pub fn load(name: &str) -> Option<ReaderScene> {
    match name {
        "reading-1" => scene(14, false, false),
        "reading-2" => scene(22, true, true),
        _ => None,
    }
}

/// Read mode with `selected` selected (it picks the thread read).
fn scene(selected: i64, wide: bool, pins: bool) -> Option<ReaderScene> {
    let mut m = model();
    m.select(Some(selected));
    m.collection_open = pins;
    reader_scene(&m, &UiState::default(), NOW, wide).map(|r| r.scene)
}

const NOW: i64 = 1_796_000_000_000;

fn node(id: i64, parent: Option<i64>, text: &str) -> Value {
    let role = if id % 2 == 1 { "user" } else { "assistant" };
    json!({"id": id, "project_id": 1, "parent_id": parent, "role": role, "status": "done",
           "content": {"text": text}, "x": 0.0, "y": 0.0, "created_at": NOW - 600_000 + id * 1000})
}

fn tab(kind: &str, title: &str, text: &str) -> Value {
    json!({"kind": kind, "title": title, "text": text, "path": format!("src/{title}")})
}

fn view(id: i64, at: i64, tabs: Vec<Value>) -> Value {
    json!({"id": id, "project_id": 1, "node_id": at, "state": "open", "tabs": tabs,
           "created_at": NOW, "updated_at": NOW})
}

fn model() -> Model {
    let mut m = Model::new("/home/user");
    m.on_connected();
    let p = Project {
        id: 1,
        path: "/home/user/code/clerse".into(),
        name: "clerse".into(),
        created_at: NOW,
        ..Default::default()
    };
    m.on_response(
        &Call::ProjectList {
            include_trashed: true,
        },
        Ok(json!([p])),
    );
    // The chat: 1 -> 2 -> ... -> 14 (odd = user). Branches: 21 -> 22 -> 23 -> 24 off reply 4,
    // 31 -> 32 off reply 8.
    let turns = [
        (
            "How does the daemon talk to the UI?",
            "Over one Unix socket, newline-delimited JSON. Requests carry an id; events carry none and arrive in order.",
        ),
        (
            "Where is the socket path decided?",
            "`clerse_protocol::socket_path`: `$CLERSE_SOCKET`, else the runtime dir.",
        ),
        (
            "What happens when the daemon restarts mid-turn?",
            "The turn is marked interrupted; the UI shows Retry on it.",
        ),
        (
            "Can two windows answer the same permission?",
            "The first answer wins; the other gets `not_found` and drops its card.",
        ),
        (
            "How are Views sent as context?",
            "Every linked View's tabs go before the next message, newest first, inside the size cap.",
        ),
        (
            "And closed Views?",
            "Closing a View unlinks it, so it is no longer sent.",
        ),
        (
            "Summarise the open risks.",
            "Replay tapes predate the load calls; image tabs draw no picture yet; Note has no editor.",
        ),
    ];
    let mut nodes = vec![];
    for (i, (q, a)) in turns.iter().enumerate() {
        let u = 2 * i as i64 + 1;
        nodes.push(node(u, (u > 1).then_some(u - 1), q));
        nodes.push(node(u + 1, Some(u), a));
    }
    nodes.extend([
        node(21, Some(4), "Use a TCP port instead?"),
        node(
            22,
            Some(21),
            "A port is reachable by every local user; the socket sits in your runtime dir.",
        ),
        node(23, Some(22), "And on macOS?"),
        node(24, Some(23), "Same: `$TMPDIR` is per user there."),
        node(31, Some(8), "What if both answers arrive together?"),
        node(
            32,
            Some(31),
            "The daemon serialises them; the second is `not_found`.",
        ),
    ]);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let aside = |id: i64, at: i64, q: &str, a: &str| {
        json!({"id": id, "project_id": 1, "node_id": at, "question": q, "status": "done",
               "content": {"text": a}, "created_at": NOW})
    };
    m.on_response(
        &Call::AsideList { project_id: 1 },
        Ok(json!([
            aside(
                1,
                2,
                "is NDJSON the same as JSON Lines?",
                "Yes: one JSON value per line."
            ),
            aside(2, 10, "newest first, or oldest?", "Newest first."),
            aside(
                3,
                22,
                "does the runtime dir survive a reboot?",
                "No: a tmpfs, made per login."
            ),
        ])),
    );
    m.on_response(
        &Call::ViewList { project_id: 1 },
        Ok(json!([
            view(
                5,
                24,
                vec![tab("file", "paths.rs", "pub fn socket_path() -> PathBuf")]
            ),
            view(
                1,
                2,
                vec![tab(
                    "file",
                    "ipc.rs",
                    "pub fn serve(listener: UnixListener) { .. }"
                )]
            ),
            view(
                2,
                6,
                vec![tab(
                    "note",
                    "restart",
                    "Retry re-sends the user message unchanged."
                )]
            ),
            view(
                3,
                10,
                vec![
                    tab(
                        "file",
                        "view.rs",
                        "fn linked_context(..) -> Vec<ViewTab> { .. }"
                    ),
                    tab(
                        "file",
                        "claude.rs",
                        "// the linked Views go before the prompt"
                    ),
                ]
            ),
            view(
                4,
                14,
                vec![tab("file", "HUMAN.md", "- [ ] Note editor\n- [ ] Organize")]
            ),
        ])),
    );
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::{SideBody, SideKind};

    #[test]
    fn the_fixtures_are_read_mode_with_both_columns() {
        let s = load("reading-1").unwrap();
        assert!(s.thread.from.is_none());
        let kinds = |c: &crate::reader::SideColumn| -> Vec<SideKind> {
            c.groups
                .iter()
                .flat_map(|g| &g.items)
                .map(|i| i.kind)
                .collect()
        };
        assert_eq!(
            kinds(&s.left)
                .iter()
                .filter(|k| **k == SideKind::Btw)
                .count(),
            2
        );
        assert!(kinds(&s.left).contains(&SideKind::View), "the note View");
        let right = kinds(&s.right);
        assert!(right.contains(&SideKind::View) && right.contains(&SideKind::Branch));
        // No pre-run-7 Reader cards.
        for it in s
            .left
            .groups
            .iter()
            .chain(&s.right.groups)
            .flat_map(|g| &g.items)
        {
            assert!(matches!(
                it.body,
                SideBody::Chat { .. } | SideBody::Window(_)
            ));
        }
        // `z` focus on the canvas does not dim read mode's columns (review P3 #92).
        let mut m = model();
        m.select(Some(14));
        let ui = UiState {
            focus: true,
            ..Default::default()
        };
        let f = reader_scene(&m, &ui, NOW, false).unwrap().scene;
        for it in f.right.groups.iter().flat_map(|g| &g.items) {
            if let SideBody::Window(w) = &it.body {
                assert!(!w.dimmed, "{}", it.title);
            }
        }
        let b = load("reading-2").unwrap();
        assert_eq!(b.thread.from.map(|f| f.node), Some(4), "a branch read");
        assert!(b.pins_open);
    }

    /// `ReaderScene::validate` still checks anchors and stacks (the test that covered it went
    /// with the hand-measured fixtures in 0bc155c; review-p4 low).
    #[test]
    fn invalid_anchor_and_stacks_are_rejected() {
        let base = load("reading-2").unwrap();
        assert_eq!(base.validate(), Ok(()));
        let mut s = base.clone();
        s.left.groups[0].items[0].anchor = Some(99);
        assert!(s.validate().is_err());
        // Two front tabs in one stack.
        let mut s = base.clone();
        let g = &mut s.right.groups[0].items;
        g[0].stack = Some(77);
        let mut twin = g[0].clone();
        twin.front = g[0].front;
        g.push(twin);
        assert!(s.validate().unwrap_err().contains("front tabs"));
    }
}
