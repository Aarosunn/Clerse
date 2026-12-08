//! The live Hub's sidebar (H2b) as fixtures: `hub::live::scene` over a fixed `Live`, driven
//! through the real reducer, with the preview's data (artifact/menu.js: 13 canvases in six
//! collections, 4 archived, 6 requests waiting).
//!
//! - `hub-sidebar`: labels, Recent current, every collection with its count.
//! - `hub-sidebar-icons`: the same, collapsed to icons (hover a row with `SHOT_POINTER`).
//! - `hub-sidebar-field`: the name field open, "Reading" typed.
//! - `hub-sidebar-focus`: the sidebar has the keyboard, on Clerse (`ctrl-h j j j`).

use crate::hub::live::{self, Click, Live, MenuState};
use crate::hub::model::MenuScene;
use clerse_protocol::{
    Collection, CollectionId, ItemState, Node, NodeContent, NodeStatus, PermissionRequest, Project,
    Role,
};
use serde_json::json;

pub fn load(name: &str) -> Option<MenuScene> {
    let l = data();
    let mut st = MenuState::default();
    let keys = |st: &mut MenuState, ks: &[&str]| {
        for k in ks {
            live::key(st, &l, k);
        }
    };
    match name {
        "hub-sidebar" => {}
        "hub-sidebar-icons" => st.sidebar_collapsed = true,
        "hub-sidebar-field" => {
            live::click(&mut st, &l, Click::AddCollection);
            keys(&mut st, &["R", "e", "a", "d", "i", "n", "g"]);
        }
        "hub-sidebar-focus" => keys(&mut st, &["ctrl-h", "j", "j", "j"]),
        _ => return None,
    }
    Some(live::scene(&l, &st))
}

const NOW: i64 = 1_765_000_000_000;
const HOUR: i64 = 3_600_000;

/// The collections, in order, and their canvases: (name, chats).
const FILED: [(&str, &[(&str, u32)]); 6] = [
    (
        "Inbox",
        &[
            ("gitoxide-worktrees", 4),
            ("class-planner", 3),
            ("cpp-hotpath-ports", 5),
        ],
    ),
    (
        "Clerse",
        &[
            ("clerse", 21),
            ("gpui-playground", 6),
            ("qt-rust-bridge", 4),
        ],
    ),
    (
        "Desktop",
        &[("quickshell-bar", 7), ("dotfiles", 5), ("nvim-config", 6)],
    ),
    ("School", &[("eecs482-p4-fs", 4)]),
    ("Career", &[("optiver-oa-prep", 3)]),
    ("Learning", &[("linalg-notes", 2), ("eecs482-p3-pager", 3)]),
];

/// Archived canvases (in the Inbox): (name, chats).
const ARCHIVED: [(&str, u32); 4] = [
    ("old-experiments", 2),
    ("rust-ray-tracer", 3),
    ("notes-app", 2),
    ("sketches", 1),
];

fn data() -> Live {
    let mut l = Live {
        connected: true,
        now_ms: NOW,
        canvas: Some(1),
        ..Live::default()
    };
    let mut node_id = 0;
    let mut add = |l: &mut Live, name: &str, chats: u32, c: CollectionId, state: ItemState| {
        let id = l.projects.len() as i64 + 1;
        l.projects.push(Project {
            id,
            path: format!("/home/me/Dev/{name}"),
            name: name.into(),
            created_at: NOW - 30 * 24 * HOUR,
            collection_id: c,
            state,
        });
        // One root message per chat, the newest an hour apart per canvas.
        let nodes = (0..chats)
            .map(|k| {
                node_id += 1;
                Node {
                    id: node_id,
                    project_id: id,
                    parent_id: None,
                    role: Role::User,
                    status: NodeStatus::Done,
                    content: NodeContent {
                        text: format!("chat {k} in {name}"),
                        ..Default::default()
                    },
                    claude_session_id: None,
                    x: 0.,
                    y: 0.,
                    created_at: NOW - id * HOUR - k as i64 * 60_000,
                }
            })
            .collect();
        l.nodes.insert(id, nodes);
    };
    for (i, (coll, canvases)) in FILED.iter().enumerate() {
        let c = i as CollectionId + 1;
        l.collections.push(Collection {
            id: c,
            name: (*coll).into(),
            position: i as u32,
        });
        for (name, chats) in canvases.iter() {
            add(&mut l, name, *chats, c, ItemState::Active);
        }
    }
    for (name, chats) in ARCHIVED {
        add(&mut l, name, chats, 1, ItemState::Archived);
    }
    // Six requests waiting, on the first canvases.
    l.pending = (1..=6)
        .map(|i| PermissionRequest {
            request_id: format!("r{i}"),
            project_id: i,
            node_id: i,
            tool_name: "Bash".into(),
            input: json!({"command": format!("cargo test -p crate{i}")}),
            description: None,
            decision_reason: None,
            deadline_ms: NOW + 60_000,
            tool_use_id: None,
        })
        .collect();
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::model::SideItem;

    fn sidebar(n: &str) -> crate::hub::model::Sidebar {
        let sc = load(n).unwrap();
        assert_eq!(sc.validate(), Ok(()), "{n}");
        sc.screen.unwrap().shell.sidebar
    }

    #[test]
    fn the_fixtures_show_the_previews_sidebar() {
        let sb = sidebar("hub-sidebar");
        let counts: Vec<(&str, Option<u32>)> = sb
            .collections
            .iter()
            .map(|r| (r.label.as_str(), r.count))
            .collect();
        assert_eq!(
            counts,
            [
                ("Inbox", Some(3)),
                ("Clerse", Some(3)),
                ("Desktop", Some(3)),
                ("School", Some(1)),
                ("Career", Some(1)),
                ("Learning", Some(2)),
            ]
        );
        assert_eq!(sb.nav[1].count, Some(4), "Archive");
        assert_eq!(sb.waiting.count, Some(6));
        assert_eq!(sb.daemon_detail, "13 canvases, 81 chats");
        assert!(sidebar("hub-sidebar-icons").collapsed);
        assert_eq!(
            sidebar("hub-sidebar-field").name_field.as_deref(),
            Some("Reading")
        );
        assert_eq!(
            sidebar("hub-sidebar-focus").focus,
            Some(SideItem::Collection(1))
        );
        for n in [
            "hub-sidebar",
            "hub-sidebar-icons",
            "hub-sidebar-field",
            "hub-sidebar-focus",
        ] {
            assert!(crate::fixtures::all_names().contains(&n), "{n}");
        }
    }
}
