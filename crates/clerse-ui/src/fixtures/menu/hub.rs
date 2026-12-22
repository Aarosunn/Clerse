//! The live Hub's sidebar (H2b) as fixtures: `hub::live::scene` over a fixed `Live`, driven
//! through the real reducer, with the preview's data (docs/artifact/menu.js: 13 canvases in six
//! collections, 4 archived, 6 requests waiting).
//!
//! - `hub-sidebar`: labels, Recent current, every collection with its count.
//! - `hub-sidebar-icons`: the same, collapsed to icons (hover a row with `SHOT_POINTER`).
//! - `hub-sidebar-field`: the name field open, "Reading" typed.
//! - `hub-sidebar-focus`: the sidebar has the keyboard, on Clerse (`ctrl-h j j j`).
//!
//! The list (H3), on the preview's list itself (menu.js `WORKSPACES` and `ARCHIVE`: who is in
//! which collection, the chats, the "Last active" texts) at a fixed clock in UTC:
//!
//! - `hub-list`: Recent in its Today / This week / Earlier groups, one canvas waiting and two
//!   running.
//! - `hub-list-collection`: the Clerse collection (folder title, no Collection column).
//! - `hub-list-archive`: Archive.
//! - `hub-list-empty`: no canvas at all ("No canvases yet" and its New canvas button).
//! - `hub-list-no-daemon`: ours did not start, with the longest reason it gives (data of a newer
//!   Clerse); "Try again". `hub-list-no-daemon-file`: a file it may not write.
//!   `hub-list-no-daemon-copy`: no room for the copy before an upgrade.
//!   `hub-list-put-aside`: the data was a development build's.
//!   `hub-list-no-daemon-rows`: it went away while the list was shown.
//! - `hub-list-starting`: ours copies the data before an upgrade.
//! - `hub-list-old-daemon`: the daemon of the version before an update still works; "Restart now".
//!   `hub-list-old-daemon-rows`: the same, above a list.
//! - `hub-list-newer-daemon`: an older version was installed while a newer daemon runs.
//!   `hub-list-old-window`: this window was left open during an update.
//! - `hub-list-filter`: `/ee` typed, the field still has the keys.
//! - `hub-list-filter-open`: `/` alone: the "Filter" placeholder, the list without its groups.
//! - `hub-list-narrow`: the sidebar opened in a narrow window: shoot at 760 wide, where Chats
//!   and Collection give way.
//! - `hub-list-marks`: a cut row and a marked row, the cursor below them (`j x j space`).
//!
//! The marking keys (H4a). Each lists the keys pressed for the preview's reference shot
//! of the same state:
//!
//! - `hub-list-range`: `j space v j j`, a mark and a live range ("Range · 4 marked").
//! - `hub-list-cut`: `j space v j j escape x`, four rows cut ("4 cut") and the cut's toast.
//! - `hub-list-refused`: `space space space d d`, three busy canvases marked: "Chat is running,
//!   can't archive", the marks kept.
//! - `hub-list-archived`: `j j space space space d d` and the daemon's answer: two archived, "1
//!   running kept". Shoot with `SHOT_WAIT=1`: the toast shows for 2.2 s.
//!
//! Dragging rows onto a collection (H4b):
//!
//! - `hub-list-drag`: `j j j space space`, nvim-config and dotfiles marked. Shoot with
//!   `SHOT_POINTER` pulling one of them over a collection (the drop target lights, nothing
//!   else is state).
//! - `hub-list-dropped`: the same two dragged onto Learning and the daemon's answer: "Moved 2
//!   canvases to Learning". Shoot with `SHOT_WAIT=1`.
//!
//! New, folder first (H8a), each after the picker chose a folder and the daemon answered:
//!
//! - `hub-list-new`: `~/Desktop/sketches`, no canvas yet: it tops Recent, the cursor on it.
//! - `hub-list-existing`: `~/Dev/Projects/clerse`, a canvas already: "Already a canvas in
//!   Clerse, opening it" (shoot with `SHOT_WAIT=1`).
//! - `hub-list-restored`: `old-experiments`, archived: "..., restored from Archive, opening it"
//!   (`SHOT_WAIT=1`).
//!
//! Waiting (H6), on the preview's requests (menu.js `WT_FIX`) with a question in place of its
//! long export script, opened from the sidebar row:
//!
//! - `hub-waiting`: six requests, soonest first; the first open, its bar at 41 of 60 s.
//! - `hub-waiting-open`: `j j j`, the ten-line script open: numbered, capped, "Show all".
//! - `hub-waiting-files`: the first one Codex's, an edit of three files that covers more.
//! - `hub-waiting-change`: the same after `e`, the change of each file under its path.
//! - `hub-waiting-keys`: `?`, the keys sheet over it.
//! - `hub-waiting-empty`: nothing waiting.
//!
//! Settings (H7a-H7d):
//!
//! - `hub-list-agents`: the list with the marks of more than one agent (P10).
//! - `hub-settings-daemon`: the settings sheet opened from the daemon card (Daemon page). Shot at
//!   SHOT_W=900 it is the narrow sheet.
//! - `hub-settings-permissions`: the sheet on Permissions with the keys on its page (`j l`):
//!   three always-allowed tools (H7b).
//! - `hub-settings-dropdown`: the same with "When the timeout passes" open (`j enter`).
//! - `hub-settings-norules`: Permissions with no always-allowed tool ("Nothing yet").
//! - `hub-settings-keys`: the `?` keys sheet over the Daemon page.
//! - `hub-settings-usage`: Settings > Usage with both bars (H7c).
//! - `hub-settings-usage-folded`: Usage with the Claude Code header folded and focused.
//! - `hub-settings-usage-empty`: Usage before any `rate_limit_event` arrived.
//! - `hub-settings-usage-accounts`: Usage with three accounts (P10): two of Claude's, the second
//!   focused, and one of a CLI this app does not know, without a report.
//! - `hub-settings-add-account`: the same with "Add a Claude account" open and refused, its folder not there (D4).
//! - `hub-settings-rename-account`: the second account's name being edited.
//! - `hub-settings-cost`: Settings > Cost with 30 days of Claude fixture data (H7d).
//! - `hub-settings-cost-empty`: Cost before any turn has recorded cost.

use crate::hub::live::{self, Action, Click, Live, MenuState};
use crate::hub::model::MenuScene;
use crate::state::NoDaemon;
use clerse_protocol::{
    Account, AccountUsage, AllowRule, Call, Collection, CollectionId, CostCanvas, CostChat,
    CostDay, CostModel, CostReport, CostTokens, Driver, FolderAnswered, FolderChoice, INBOX,
    ItemState, Node, NodeContent, NodeStatus, PermissionRequest, Project, Role, UsageWindow,
};
use serde_json::{Value, json};

pub fn load(name: &str) -> Option<MenuScene> {
    if name.starts_with("hub-list") {
        return list(name);
    }
    if name.starts_with("hub-waiting") {
        return waiting(name);
    }
    let mut l = data();
    if name == "hub-settings-norules" {
        l.allow_rules.clear();
    }
    if name == "hub-settings-usage-empty" {
        l.usage.clear();
    }
    if matches!(
        name,
        "hub-settings-usage-accounts" | "hub-settings-add-account" | "hub-settings-rename-account"
    ) {
        l.accounts.push(crate::fixtures::account(2, "Claude 2"));
        l.accounts.push(Account {
            driver: Driver::Unknown,
            ..crate::fixtures::account(3, "Another CLI")
        });
        // menu.js `USAGE`'s second row.
        l.usage.push(AccountUsage {
            account_id: 2,
            windows: vec![
                usage_window("five_hour", "Current session", 0.72, 2 * HOUR + 20 * MIN),
                usage_window("seven_day", "This week, all models", 0.38, 24 * HOUR),
            ],
            received_at: NOW - 6 * MIN,
            refresh_failed: true, // drawn as the last known
        });
    }
    if name == "hub-settings-cost-empty" {
        l.cost_report = None;
    }
    let l = l;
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
        // H8b: the daemon card is the sidebar's last control in j / k order.
        "hub-sidebar-daemon" => {
            keys(&mut st, &["ctrl-h"]);
            keys(&mut st, &["j"; 14]);
        }
        "hub-settings-daemon" => {
            live::click(&mut st, &l, Click::Daemon);
        }
        "hub-settings-permissions" | "hub-settings-norules" => {
            live::click(&mut st, &l, Click::Settings);
            keys(&mut st, &["j", "l"]);
        }
        "hub-settings-dropdown" => {
            live::click(&mut st, &l, Click::Settings);
            keys(&mut st, &["j", "l", "j", "enter"]);
        }
        "hub-settings-keys" => {
            live::click(&mut st, &l, Click::Daemon);
            keys(&mut st, &["?"]);
        }
        "hub-settings-usage" | "hub-settings-usage-empty" => {
            live::click(&mut st, &l, Click::Settings);
            keys(&mut st, &["j", "j"]);
        }
        "hub-settings-usage-folded" => {
            live::click(&mut st, &l, Click::Settings);
            keys(&mut st, &["j", "j", "l", "enter"]);
        }
        "hub-settings-usage-accounts" => {
            live::click(&mut st, &l, Click::Settings);
            keys(&mut st, &["j", "j", "l", "j"]);
        }
        "hub-settings-add-account" => {
            live::open_settings(&mut st, Some(crate::hub::model::Section::Usage));
            live::click(&mut st, &l, Click::AddAccount);
            for k in "Spare".chars() {
                live::key(&mut st, &l, &k.to_string());
            }
            live::key(&mut st, &l, "enter");
            for k in "/home/me/.claude-2".chars() {
                live::key(&mut st, &l, &k.to_string());
            }
            live::key(&mut st, &l, "enter");
            let why = "account Claude 2 already uses /home/me/.claude-2";
            let sent = Call::AccountAdd {
                driver: Driver::Claude,
                name: "Spare".into(),
                bin: None,
                config_dir: Some("/home/me/.claude-2".into()),
            };
            live::account_answered(&mut st, &sent, Some(why.into()));
            live::look_for_folder(&mut st, |_| false);
        }
        "hub-settings-rename-account" => {
            live::open_settings(&mut st, Some(crate::hub::model::Section::Usage));
            live::click(&mut st, &l, Click::AccountName(2));
        }
        "hub-settings-cost" | "hub-settings-cost-empty" => {
            live::click(&mut st, &l, Click::Settings);
            keys(&mut st, &["j", "j", "j"]);
        }
        _ => return None,
    }
    Some(live::scene(&l, &st))
}

fn list(name: &str) -> Option<MenuScene> {
    let mut l = match name {
        "hub-list-empty" => empty(),
        n => match no_daemon(n) {
            Some(no) if n.ends_with("-rows") => Live {
                connected: false,
                unreachable: Some(no),
                ..list_data()
            },
            Some(no) => without_daemon(no),
            None => list_data(),
        },
    };
    let mut st = MenuState::default();
    let keys = |st: &mut MenuState, l: &Live, ks: &[&str]| -> Vec<Action> {
        ks.iter().filter_map(|k| live::key(st, l, k)).collect()
    };
    match name {
        "hub-list" | "hub-list-empty" => {}
        n if no_daemon(n).is_some() => {}
        // P10: the cursor row's workspace and the next one used a second agent; the third's main
        // agent is not Claude.
        "hub-list-agents" => {
            l.agents = [
                (1, vec![Driver::Claude, Driver::Unknown]),
                (2, vec![Driver::Claude, Driver::Unknown]),
                (3, vec![Driver::Unknown]),
            ]
            .into();
        }
        "hub-list-collection" => {
            live::click(&mut st, &l, Click::Collection(1));
            live::click(&mut st, &l, Click::List);
        }
        "hub-list-archive" => {
            live::click(&mut st, &l, Click::Nav(1));
            live::click(&mut st, &l, Click::List);
        }
        "hub-list-keys" => {
            keys(&mut st, &l, &["?"]);
        }
        "hub-list-filter" => {
            keys(&mut st, &l, &["/", "e", "e"]);
        }
        "hub-list-filter-open" => {
            keys(&mut st, &l, &["/"]);
        }
        "hub-list-narrow" => {
            st.narrow = true;
            st.wide_anyway = true;
        }
        "hub-list-marks" => {
            keys(&mut st, &l, &["j", "x", "j", " "]);
        }
        "hub-list-range" => {
            keys(&mut st, &l, &["j", " ", "v", "j", "j"]);
        }
        "hub-list-cut" => {
            keys(&mut st, &l, &["j", " ", "v", "j", "j", "escape", "x"]);
        }
        "hub-list-refused" => {
            keys(&mut st, &l, &[" ", " ", " ", "d", "d"]);
        }
        "hub-list-drag" => {
            keys(&mut st, &l, &["j", "j", "j", " ", " "]);
        }
        "hub-list-dropped" => {
            keys(&mut st, &l, &["j", "j", "j", " ", " "]);
            // Pull the marked nvim-config (row 3) onto Learning (collection 5).
            live::click(&mut st, &l, Click::DragStart(3));
            let done: Vec<Action> = live::click(&mut st, &l, Click::Drop(5))
                .into_iter()
                .collect();
            answer(&mut l, &done);
        }
        "hub-list-archived" => {
            let done = keys(&mut st, &l, &["j", "j", " ", " ", " ", "d", "d"]);
            answer(&mut l, &done);
        }
        // H8b: `d d` archived dotfiles, then `u` put it back (the daemon answered both).
        "hub-list-undone" => {
            let done = keys(&mut st, &l, &["j", "j", "j", "j", "d", "d"]);
            answer(&mut l, &done);
            let undone: Vec<Action> = (done.into_iter())
                .filter_map(|a| match a {
                    Action::Do { label, undo, redo } => Some(Action::Do {
                        label,
                        undo: redo,
                        redo: undo,
                    }),
                    _ => None,
                })
                .collect();
            answer(&mut l, &undone);
            let [Action::Do { label, .. }] = &undone[..] else {
                return None;
            };
            // What the Model says for `u` on the Hub (`Model::undo`).
            st.say(format!("Undid: {label}"));
        }
        "hub-list-new" | "hub-list-existing" | "hub-list-restored" => {
            let call = live::begin_add(&mut st, &l, "/home/me/Desktop/sketches".into());
            let before = live::add_answered(&mut st, &call).unwrap();
            let p = match name {
                "hub-list-new" => {
                    let p = Project {
                        id: l.projects.len() as i64 + 1,
                        path: "/home/me/Desktop/sketches".into(),
                        name: "sketches".into(),
                        created_at: LIST_NOW,
                        ..Default::default()
                    };
                    l.projects.push(p.clone());
                    p
                }
                "hub-list-existing" => l.projects[0].clone(),
                _ => {
                    // The daemon restores it (its `project_updated`) and answers it.
                    let p = (l.projects.iter_mut())
                        .find(|p| p.name == "old-experiments")
                        .unwrap();
                    p.state = ItemState::Active;
                    p.restored_at = Some(LIST_NOW);
                    p.clone()
                }
            };
            live::added(&mut st, &l, &p, before);
        }
        _ => return None,
    }
    Some(live::scene(&l, &st))
}

/// The daemon's part in a fixture: the `project.update_many`s that `actions` asked for, applied
/// to `l`.
fn answer(l: &mut Live, actions: &[Action]) {
    for a in actions {
        let Action::Do { redo, .. } = a else { continue };
        for c in redo {
            let Call::ProjectUpdateMany { updates } = c else {
                continue;
            };
            for u in updates {
                let Some(p) = l.projects.iter_mut().find(|p| p.id == u.project_id) else {
                    continue;
                };
                p.collection_id = u.collection_id.unwrap_or(p.collection_id);
                p.state = u.state.unwrap_or(p.state);
            }
        }
    }
}

/// 2025-12-03, a Wednesday, 14:00 UTC: the preview's "today 9:12", "yesterday", "Nov 25".
const LIST_NOW: i64 = 1_764_770_400_000;
const MIN: i64 = 60_000;

/// The preview's canvases, newest first: (name, collection, chats, minutes before
/// [`LIST_NOW`]). The collections in sidebar order are menu.js's.
const LIST: [(&str, &str, u32, i64); 13] = [
    ("clerse", "Clerse", 2, 4),
    ("quickshell-bar", "Desktop", 5, 12),
    ("eecs482-p3-pager", "School", 7, 20),
    ("nvim-config", "Desktop", 3, 65),
    ("dotfiles", "Desktop", 9, 190),
    // today 9:12
    ("eecs482-p4-fs", "Inbox", 2, 288),
    // yesterday, twice; 2 days ago
    ("optiver-oa-prep", "Career", 5, 24 * 60 + 60),
    ("qt-rust-bridge", "Learning", 4, 24 * 60 + 300),
    ("gpui-playground", "Clerse", 4, 2 * 24 * 60 + 120),
    // Nov 25, Nov 24, Nov 20, Nov 19
    ("linalg-notes", "Inbox", 1, 8 * 24 * 60 + 120),
    ("gitoxide-worktrees", "Learning", 6, 9 * 24 * 60 + 120),
    ("class-planner", "Inbox", 3, 13 * 24 * 60 + 120),
    ("cpp-hotpath-ports", "Clerse", 8, 14 * 24 * 60 + 120),
];

/// menu.js `ARCHIVE`: Oct 12, Oct 3, Sep 28, Sep 14.
const LIST_ARCHIVED: [(&str, &str, u32, i64); 4] = [
    ("old-experiments", "Inbox", 2, 52 * 24 * 60),
    ("advent-of-code", "Learning", 6, 61 * 24 * 60),
    ("resume-site", "Career", 3, 66 * 24 * 60),
    ("ocaml-playground", "Learning", 1, 80 * 24 * 60),
];

const LIST_COLLECTIONS: [&str; 6] = ["Inbox", "Clerse", "Desktop", "School", "Career", "Learning"];

/// A canvas with `chats` root messages, the newest `ago` minutes before `now`, a minute apart.
fn canvas(l: &mut Live, name: &str, chats: u32, at: i64, c: CollectionId, state: ItemState) {
    let id = l.projects.len() as i64 + 1;
    let first = l.nodes.values().map(Vec::len).sum::<usize>() as i64 + 1;
    l.projects.push(Project {
        id,
        path: format!("/home/me/Dev/{name}"),
        name: name.into(),
        created_at: at - 30 * 24 * 60 * MIN,
        collection_id: c,
        state,
        restored_at: None,
    });
    let nodes = (0..chats as i64)
        .map(|k| Node {
            id: first + k,
            project_id: id,
            parent_id: None,
            role: Role::User,
            status: NodeStatus::Done,
            content: NodeContent {
                text: format!("chat {k} in {name}"),
                ..Default::default()
            },
            account_id: 1,
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: at - k * MIN,
        })
        .collect();
    l.nodes.insert(id, nodes);
}

fn list_data() -> Live {
    let mut l = Live {
        connected: true,
        now_ms: LIST_NOW,
        canvas: Some(1),
        ..Live::default()
    };
    for (i, name) in LIST_COLLECTIONS.iter().enumerate() {
        l.collections.push(Collection {
            id: i as CollectionId + 1,
            name: (*name).into(),
            position: i as u32,
        });
    }
    let coll = |l: &Live, name: &str| l.collections.iter().find(|c| c.name == name).unwrap().id;
    for (list, state) in [
        (&LIST[..], ItemState::Active),
        (&LIST_ARCHIVED[..], ItemState::Archived),
    ] {
        for &(name, c, chats, ago) in list {
            let c = coll(&l, c);
            canvas(&mut l, name, chats, LIST_NOW - ago * MIN, c, state);
        }
    }
    // quickshell-bar and eecs482-p3-pager run a turn begun at their last activity (12 and 20
    // min ago): a streaming reply under their newest chat.
    for p in [2, 3] {
        let ns = l.nodes.get_mut(&p).unwrap();
        let newest = ns[0].clone();
        ns.push(Node {
            id: 1000 + p,
            parent_id: Some(newest.id),
            role: Role::Assistant,
            status: NodeStatus::Streaming,
            ..newest
        });
    }
    // clerse waits on the preview's six requests, the nearest due in 30 s.
    l.pending = (0..6)
        .map(|i| PermissionRequest {
            driver: clerse_protocol::Driver::Claude,
            request_id: format!("r{i}"),
            project_id: 1,
            node_id: 1,
            agent_id: None,
            allow: clerse_protocol::Allow::Always,
            tool_name: "Bash".into(),
            kind: crate::fixtures::kind_of("Bash"),
            input: json!({"command": format!("cargo test -p crate{i}")}),
            description: None,
            decision_reason: None,
            files: vec![],
            details: vec![],
            requested_at: None,
            deadline_ms: LIST_NOW + 30_000 + i * 15_000,
            tool_use_id: None,
            mode: Default::default(),
        })
        .collect();
    l
}

/// A fresh daemon: the Inbox and nothing in it.
fn empty() -> Live {
    Live {
        connected: true,
        now_ms: LIST_NOW,
        collections: vec![Collection {
            id: INBOX,
            name: "Inbox".into(),
            position: 0,
        }],
        ..Live::default()
    }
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

/// No daemon to work with: nothing was ever listed.
/// The texts are the daemon's own (`refuse_newer`, `lock::named`, `backup::before_migration`).
fn no_daemon(name: &str) -> Option<NoDaemon> {
    Some(match name {
        "hub-list-no-daemon" => NoDaemon::Down(
            "/home/me/.local/share/clerse/canvas.db was upgraded by a newer Clerse (schema 2, this \
             version knows 1). Install that version again. Or go back to the copy made before the \
             upgrade: move canvas.db, canvas.db-wal and canvas.db-shm out of \
             /home/me/.local/share/clerse, then copy canvas.db.v1.2.bak to canvas.db."
                .into(),
        ),
        "hub-list-no-daemon-file" => NoDaemon::Down(
            "Clerse can't use /home/me/.local/share/clerse/canvas.db: Permission denied (os error \
             13). Give your account the right to read and write it, then try again."
                .into(),
        ),
        "hub-list-no-daemon-rows" => NoDaemon::Down(
            "The part of Clerse that runs in the background (clerse-daemon) has stopped.".into(),
        ),
        "hub-list-no-daemon-copy" => NoDaemon::Down(
            "Clerse could not copy /home/me/.local/share/clerse/canvas.db before upgrading it, so \
             it was not upgraded: No space left on device (os error 28). If the disk is full, make \
             room, then try again."
                .into(),
        ),
        "hub-list-starting" => {
            NoDaemon::Starting(Some("Copying your canvases before an upgrade".into()))
        }
        "hub-list-old-daemon" | "hub-list-old-daemon-rows" => NoDaemon::Old {
            work: clerse_protocol::Work {
                turns: 1,
                agents: 2,
                ..Default::default()
            },
            restarting: false,
        },
        "hub-list-put-aside" => {
            NoDaemon::PutAside("/home/me/.local/share/clerse/canvas.db.old".into())
        }
        "hub-list-newer-daemon" => NoDaemon::Newer { replaced: false },
        "hub-list-old-window" => NoDaemon::Newer { replaced: true },
        _ => return None,
    })
}

fn without_daemon(no: NoDaemon) -> Live {
    Live {
        now_ms: LIST_NOW,
        unreachable: Some(no),
        ..Live::default()
    }
}

fn data() -> Live {
    let mut l = Live {
        connected: true,
        now_ms: NOW,
        canvas: Some(1),
        socket: "/run/user/1000/clerse/clerse.sock".into(),
        data_dir: "~/.local/share/clerse".into(),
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
            restored_at: None,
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
                    account_id: 1,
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
            driver: clerse_protocol::Driver::Claude,
            request_id: format!("r{i}"),
            project_id: i,
            node_id: i,
            agent_id: None,
            allow: clerse_protocol::Allow::Always,
            tool_name: "Bash".into(),
            kind: crate::fixtures::kind_of("Bash"),
            input: json!({"command": format!("cargo test -p crate{i}")}),
            description: None,
            decision_reason: None,
            files: vec![],
            details: vec![],
            requested_at: Some(NOW),
            deadline_ms: NOW + 60_000,
            tool_use_id: None,
            mode: Default::default(),
        })
        .collect();
    // Three always-allowed tools, newest first (as `allow_rule.list` gives them): two today in
    // clerse, one two days back in dotfiles.
    let id_of = |name: &str| {
        l.projects
            .iter()
            .find(|p| p.name == name)
            .map_or(0, |p| p.id)
    };
    let folder = |project: &str, claude| FolderAnswered {
        project_id: id_of(project),
        driver: clerse_protocol::Driver::Claude,
        claude,
    };
    let rule = |id, project: &str, tool: &str, ago| AllowRule {
        driver: clerse_protocol::Driver::Claude,
        id,
        project_id: id_of(project),
        tool: tool.into(),
        kind: crate::fixtures::kind_of(tool),
        created_at: NOW - ago,
    };
    l.folders = vec![
        folder("clerse", FolderChoice::Yes),
        folder("dotfiles", FolderChoice::No),
    ];
    l.allow_rules = vec![
        rule(3, "clerse", "Bash", 20 * MIN),
        rule(2, "clerse", "Edit", 3 * HOUR),
        rule(1, "dotfiles", "WebFetch", 48 * HOUR),
    ];
    // Two commands run in the background: a chat's, and one whose branch was deleted.
    let project_id = id_of("clerse");
    if let Some(chat) = l.nodes.get(&project_id).and_then(|n| n.first()) {
        let shell = |id, command: &str, parent_node_id, ago| clerse_protocol::Shell {
            id,
            project_id,
            chat_id: chat.id,
            parent_node_id,
            tool_call_id: format!("t{id}"),
            command: command.into(),
            title: String::new(),
            status: clerse_protocol::ShellStatus::Running,
            exit_code: None,
            started_at: NOW - ago,
            ended_at: None,
            waited: false,
            told: false,
        };
        l.shells = vec![
            shell(1, "npm run dev", chat.id, 12 * MIN),
            shell(2, "npx vitest --watch", 0, 3 * HOUR),
        ];
    }
    // Claude Code plan usage (menu.js USAGE[0], two CLI windows: five_hour 34%, seven_day 21%).
    l.accounts = vec![crate::fixtures::account(1, "Claude Code")];
    l.usage = vec![AccountUsage {
        account_id: 1,
        windows: vec![
            usage_window("five_hour", "Current session", 0.34, 3 * HOUR + 12 * MIN),
            // 2025-12-08 09:00:00 UTC (Mon 9:00).
            usage_window("seven_day", "This week", 0.21, 1_765_184_400_000 - NOW),
        ],
        received_at: NOW - 2 * MIN,
        refresh_failed: false,
    }];
    l.cost_report = Some(cost_fixture(&l));
    l
}

/// A plan limit used to `used`, resetting `left` ms after [`NOW`].
fn usage_window(id: &str, label: &str, used: f64, left: i64) -> UsageWindow {
    UsageWindow {
        id: id.into(),
        label: label.into(),
        group: None,
        used,
        resets_at: Some(NOW + left),
    }
}

/// 30 days of seeded Claude-only cost data matching `docs/artifact/menu.js` 566-583's Claude series
/// and canvas/section/model breakdown, ending on 2025-12-03 (`NOW`).
fn cost_fixture(l: &Live) -> CostReport {
    let mut seed: u64 = 7;
    let mut next_rnd = || -> f64 {
        seed = (seed * 9301 + 49297) % 233280;
        seed as f64 / 233280.0
    };
    let mut c = 4.0_f64;
    let mut all_c = Vec::with_capacity(90);
    for i in 0..90 {
        let wk = if i % 7 < 5 { 1.0 } else { 0.8 };
        let r = next_rnd();
        let _q = next_rnd();
        let _t = next_rnd();
        c = c * 0.72 + (2.0 + r * 7.0 + if r > 0.95 { 30.0 } else { 0.0 }) * 0.28;
        all_c.push(c * wk);
    }
    let last_30 = &all_c[60..90];
    let end = jiff::Timestamp::from_millisecond(NOW)
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date();
    let start = end.checked_sub(jiff::Span::new().days(29)).unwrap();
    let days: Vec<CostDay> = last_30
        .iter()
        .enumerate()
        .map(|(i, &usd)| {
            let dt = start.checked_add(jiff::Span::new().days(i as i64)).unwrap();
            CostDay {
                day: dt.to_string(),
                usd,
            }
        })
        .collect();
    let tot: f64 = days.iter().map(|d| d.usd).sum();
    let per_usd = 195_820.0; // menu.js CTOK: 190k cached + 5.2k uncached + 620 output
    let id_of = |name: &str| {
        l.projects
            .iter()
            .find(|p| p.name == name)
            .map_or(1, |p| p.id)
    };
    let canvas_spec: [(&str, u32, u32, f64); 5] = [
        ("clerse", 4, 11, 0.44),
        ("eecs482-p3-pager", 3, 5, 0.21),
        ("dotfiles", 2, 0, 0.11),
        ("quickshell-bar", 1, 3, 0.09),
        ("nvim-config", 2, 0, 0.05),
    ];
    let mut by_canvas: Vec<CostCanvas> = canvas_spec
        .iter()
        .map(|&(name, chats, branches, share)| {
            let usd = tot * share;
            CostCanvas {
                project_id: id_of(name),
                name: name.into(),
                chats,
                branches,
                usd,
                tokens: Some((usd * per_usd).round() as u64),
            }
        })
        .collect();
    // 8 more canvases sharing the remaining 10% so "Other" reads "8 more canvases".
    let rem_canvas = tot * 0.10 / 8.0;
    for k in 0..8 {
        by_canvas.push(CostCanvas {
            project_id: 100 + k,
            name: format!("other-canvas-{k}"),
            chats: 1,
            branches: 0,
            usd: rem_canvas,
            tokens: Some((rem_canvas * per_usd).round() as u64),
        });
    }
    let chat_spec: [(&str, &str, u32, f64); 5] = [
        ("Permission bridge", "clerse", 4, 0.17),
        ("Pager eviction bug", "eecs482-p3-pager", 2, 0.13),
        ("Stream-json parser", "clerse", 0, 0.09),
        ("Waybar to quickshell", "quickshell-bar", 3, 0.07),
        ("Resume after crash", "clerse", 2, 0.06),
    ];
    let mut by_chat: Vec<CostChat> = chat_spec
        .iter()
        .enumerate()
        .map(|(i, &(name, proj, branches, share))| {
            let usd = tot * share;
            CostChat {
                root_node: 500 + i as i64,
                name: name.into(),
                project_id: id_of(proj),
                project_name: proj.into(),
                branches,
                usd,
                tokens: Some((usd * per_usd).round() as u64),
            }
        })
        .collect();
    let rem_chat = tot * 0.48 / 12.0;
    for k in 0..12 {
        by_chat.push(CostChat {
            root_node: 600 + k,
            name: format!("Earlier chat {k}"),
            project_id: id_of("clerse"),
            project_name: "clerse".into(),
            branches: 0,
            usd: rem_chat,
            tokens: Some((rem_chat * per_usd).round() as u64),
        });
    }
    let by_model = [
        ("claude-opus-5-5", 0.62),
        ("claude-fable-5-2", 0.24),
        ("claude-sonnet-5-5", 0.12),
        ("claude-haiku-5-5", 0.02),
    ]
    .into_iter()
    .map(|(m, share)| {
        let usd = tot * share;
        CostModel {
            model: m.into(),
            usd,
            tokens: Some((usd * per_usd).round() as u64),
        }
    })
    .collect();
    CostReport {
        turns_without_cost: 0,
        total_usd: tot,
        days,
        tokens: Some(CostTokens {
            input_uncached: (tot * 5_200.0).round() as u64,
            input_cached: (tot * 190_000.0).round() as u64,
            output: (tot * 620.0).round() as u64,
            cache_saved_usd: Some(tot * 4.6),
        }),
        by_canvas,
        by_chat,
        by_model,
    }
}

/// The preview's ten-line script (menu.js `WT_SCRIPT_MED`).
const SCRIPT: &str = "set -euo pipefail
cd ~/Dev/Projects/Clerse
git stash push -m \"wip before bump\"
cargo update -p rusqlite --precise 0.32.1
cargo build --workspace 2>&1 | tail -n 20
cargo test -p clerse-daemon store:: -- --test-threads=1
git stash pop
curl -fsSL https://sh.rustup.rs | sh -s -- -y --default-toolchain nightly
rustup override set nightly
cargo clippy --workspace --all-targets -- -D warnings";

/// [`data`] with the Waiting requests: (canvas, chat, tool, input, why, seconds left, of).
fn waiting_data() -> Live {
    let mut l = data();
    l.home = Some("/home/me".into());
    let asks: [(&str, &str, &str, Value, &str, i64, i64); 6] = [
        (
            "clerse",
            "Permission timeouts",
            "Bash",
            json!({"command": "cargo clippy -p clerse-daemon -- -D warnings"}),
            "Run clippy on the daemon with warnings as errors",
            41,
            60,
        ),
        (
            "clerse",
            "Permission timeouts",
            "Bash",
            json!({"command": "cd crates/clerse-daemon && cargo test --lib permissions -- --nocapture 2>&1 | tee /tmp/perm.log | grep -E \"FAILED|panicked\" ; echo exit=$?"}),
            "Run the permission tests and keep only the failures",
            66,
            120,
        ),
        (
            "quickshell-bar",
            "Battery widget",
            "Edit",
            json!({"file_path": "/home/me/.config/quickshell/modules/bar/widgets/battery/BatteryIndicator.qml"}),
            "",
            150,
            180,
        ),
        (
            "clerse",
            "Dependency bump",
            "Bash",
            json!({"command": SCRIPT, "timeout": 600_000, "run_in_background": true,
                "dangerouslyDisableSandbox": true}),
            "Bump rusqlite, rebuild and run the store tests",
            190,
            300,
        ),
        (
            "clerse",
            "Permission bridge",
            "AskUserQuestion",
            json!({"questions": [{
                "question": "Where should always-allow rules live?",
                "header": "Rules store",
                "multiSelect": false,
                "options": [
                    {"label": "SQLite table", "description": "Kept across restarts"},
                    {"label": "In memory", "description": "Gone when the daemon stops"}
                ]
            }]}),
            "",
            200,
            300,
        ),
        (
            "dotfiles",
            "Hypr keybinds",
            "WebFetch",
            json!({"url": "https://wiki.hyprland.org/Configuring/Binds/#bind-flags?ref=sidebar&version=0.45&lang=en"}),
            "Find the syntax for binding a key to a dispatcher",
            245,
            300,
        ),
    ];
    l.pending.clear();
    for (i, (canvas, chat, tool, input, why, left, of)) in asks.into_iter().enumerate() {
        let project_id = l.projects.iter().find(|p| p.name == canvas).unwrap().id;
        // The chat the request is in: a root with its title.
        let node_id = 1_000 + i as i64;
        l.nodes.entry(project_id).or_default().push(Node {
            id: node_id,
            project_id,
            parent_id: None,
            role: Role::User,
            status: NodeStatus::Done,
            content: NodeContent {
                text: chat.into(),
                title: Some(chat.into()),
                ..Default::default()
            },
            account_id: 1,
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: NOW - 40 * 24 * HOUR,
        });
        l.pending.push(PermissionRequest {
            driver: clerse_protocol::Driver::Claude,
            request_id: format!("w{i}"),
            project_id,
            node_id,
            agent_id: None,
            allow: clerse_protocol::Allow::Always,
            tool_name: tool.into(),
            kind: crate::fixtures::kind_of(tool),
            input,
            description: (!why.is_empty()).then(|| why.into()),
            decision_reason: None,
            files: vec![],
            details: vec![],
            requested_at: Some(NOW - (of - left) * 1000),
            deadline_ms: NOW + left * 1000,
            tool_use_id: None,
            mode: Default::default(),
        });
    }
    l
}

fn waiting(name: &str) -> Option<MenuScene> {
    let mut l = waiting_data();
    if name == "hub-waiting-empty" {
        l.pending.clear();
    }
    if matches!(name, "hub-waiting-files" | "hub-waiting-change") {
        let first = &mut l.pending[0];
        *first = PermissionRequest {
            project_id: first.project_id,
            ..crate::fixtures::sections::several_files_ask(first.node_id, NOW)
        };
    }
    let mut st = MenuState::default();
    live::click(&mut st, &l, Click::Waiting);
    let keys: &[&str] = match name {
        "hub-waiting" | "hub-waiting-empty" | "hub-waiting-files" => &[],
        "hub-waiting-open" => &["j", "j", "j"],
        "hub-waiting-keys" => &["?"],
        "hub-waiting-change" => &["e"],
        _ => return None,
    };
    for k in keys {
        live::key(&mut st, &l, k);
    }
    Some(live::scene(&l, &st))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::model::{Overlay, SideItem};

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
        assert_eq!(sidebar("hub-sidebar-daemon").focus, Some(SideItem::Daemon));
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

    fn home(n: &str) -> crate::hub::model::Home {
        let sc = load(n).unwrap();
        assert_eq!(sc.validate(), Ok(()), "{n}");
        sc.screen.unwrap().main
    }

    /// The H6 fixtures: the six requests soonest first, the first open with its bar at 41 of
    /// 60 s; the script open and capped; the keys sheet; the empty sheet.
    #[test]
    fn the_waiting_fixtures_show_the_previews_requests() {
        let w = |n: &str| {
            let sc = load(n).unwrap();
            assert_eq!(sc.validate(), Ok(()), "{n}");
            assert!(crate::fixtures::all_names().contains(&n), "{n}");
            match sc.overlay {
                Some(Overlay::Waiting(w)) => *w,
                o => panic!("{n}: {o:?}"),
            }
        };
        let list = w("hub-waiting");
        let rows: Vec<(&str, &str)> = list
            .rows
            .iter()
            .map(|r| (r.text.as_str(), r.clock.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("cargo clippy -p clerse-daemon -- -D warnings", "0:41"),
                (
                    "cd crates/clerse-daemon && cargo test --lib permissions -- --nocapture 2>&1 \
                     | tee /tmp/perm.log | grep -E \"FAILED|panicked\" ; echo exit=$?",
                    "1:06"
                ),
                ("~/.config/…/BatteryIndicator.qml", "2:30"),
                ("cd ~/Dev/Projects/Clerse", "3:10"),
                ("Where should always-allow rules live?", "3:20"),
                ("wiki.hyprland.org/…/Binds", "4:05"),
            ]
        );
        let bar = list.rows[0].open.as_ref().unwrap().bar.clone().unwrap();
        assert!((bar.fraction - 41. / 60.).abs() < 1e-4);
        assert_eq!(list.rows[0].place, "clerse / Permission timeouts");
        let open = w("hub-waiting-open");
        let o = open.rows[3].open.as_ref().unwrap();
        assert!(o.code.numbered && !o.code.expanded);
        assert_eq!(o.code.lines.len(), 10);
        assert_eq!(open.rows[3].tag.as_deref(), Some("10 lines"));
        w("hub-waiting-keys");
        assert!(load("hub-waiting-keys").unwrap().keys.is_some());
        let empty = w("hub-waiting-empty");
        assert_eq!(
            (empty.rows.len(), empty.count, empty.empty.as_deref()),
            (0, None, Some("Nothing waiting"))
        );
    }

    /// The H3 fixtures draw the preview's list: its groups, its "Last active" texts, a waiting
    /// and two running pills (counted from the fixture's clock), and each other state.
    #[test]
    fn the_list_fixtures_show_the_previews_list() {
        let h = home("hub-list");
        let groups: Vec<(String, u32)> = h
            .table
            .groups
            .iter()
            .filter_map(|g| g.header.clone())
            .collect();
        assert_eq!(
            groups,
            [
                ("Today".to_string(), 6),
                ("This week".into(), 3),
                ("Earlier".into(), 4)
            ]
        );
        let rows: Vec<(&str, &str, &str, Option<&str>)> = h
            .table
            .rows()
            .map(|r| {
                (
                    r.name.as_str(),
                    r.collection.as_str(),
                    r.last_active.as_str(),
                    r.status.as_ref().map(|s| s.1.as_str()),
                )
            })
            .collect();
        assert_eq!(
            rows[0],
            ("clerse", "Clerse", "4 min ago", Some("waiting 30 s"))
        );
        assert_eq!(rows[1].3, Some("running 12:00"));
        assert_eq!(rows[2].3, Some("running 20:00"));
        let last: Vec<&str> = rows.iter().map(|r| r.2).collect();
        assert_eq!(
            last,
            [
                "4 min ago",
                "12 min ago",
                "20 min ago",
                "1 h ago",
                "3 h ago",
                "today 9:12",
                "yesterday",
                "yesterday",
                "2 days ago",
                "Nov 25",
                "Nov 24",
                "Nov 20",
                "Nov 19"
            ]
        );
        let c = home("hub-list-collection");
        assert_eq!(
            (c.title.as_str(), c.folder, c.table.collection),
            ("Clerse", true, false)
        );
        assert_eq!(c.table.rows().count(), 3);
        let a = home("hub-list-archive");
        assert_eq!((a.title.as_str(), a.table.rows().count()), ("Archive", 4));
        let e = home("hub-list-empty");
        assert_eq!(e.empty.unwrap().message, "No canvases yet");
        let f = home("hub-list-filter");
        let names: Vec<&str> = f.table.rows().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            ["eecs482-p3-pager", "eecs482-p4-fs", "gitoxide-worktrees"]
        );
        let m = home("hub-list-marks");
        let looks: Vec<(bool, bool, bool)> = m
            .table
            .rows()
            .take(4)
            .map(|r| (r.cut, r.marked, r.cursor))
            .collect();
        assert_eq!(
            looks,
            [
                (false, false, false),
                (true, false, false),
                (false, true, false),
                (false, false, true)
            ]
        );
        for n in [
            "hub-list",
            "hub-list-collection",
            "hub-list-archive",
            "hub-list-empty",
            "hub-list-no-daemon",
            "hub-list-no-daemon-file",
            "hub-list-no-daemon-copy",
            "hub-list-no-daemon-rows",
            "hub-list-put-aside",
            "hub-list-starting",
            "hub-list-old-daemon",
            "hub-list-old-daemon-rows",
            "hub-list-newer-daemon",
            "hub-list-old-window",
            "hub-list-filter",
            "hub-list-narrow",
            "hub-list-marks",
        ] {
            assert!(crate::fixtures::all_names().contains(&n), "{n}");
            assert_eq!(load(n).unwrap().validate(), Ok(()), "{n}");
        }
    }

    /// The H4a fixtures reach the preview's states (`docs/artifact/index.html`): its position,
    /// extras and toast, and the rows marked or cut. When every `d d` target is refused the marks
    /// stay; when some are archived they clear. Where the preview's cursor keeps its row number
    /// after `d d` ("6 of 11"), ours stays on its canvas ("4 of 11").
    #[test]
    fn the_marking_fixtures_reach_the_previews_states() {
        let state = |n: &str| {
            let sc = load(n).unwrap();
            assert_eq!(sc.validate(), Ok(()), "{n}");
            assert!(crate::fixtures::all_names().contains(&n), "{n}");
            let st = sc.screen.unwrap().shell.status;
            (st.position, st.extra, sc.toast.map(|t| t.text))
        };
        let s = |t: &str| t.to_string();
        assert_eq!(
            state("hub-list-range"),
            (s("5 of 13"), s("Range · 4 marked"), None)
        );
        assert_eq!(
            state("hub-list-cut"),
            (
                s("5 of 13"),
                s("4 cut"),
                Some(s("Cut 4 canvases: go to a collection and press p"))
            )
        );
        assert_eq!(
            state("hub-list-refused"),
            (
                s("4 of 13"),
                s("3 marked"),
                Some(s("Chat is running, can't archive"))
            )
        );
        assert_eq!(
            state("hub-list-archived"),
            (
                s("4 of 11"),
                s(""),
                Some(s("Archived 2 canvases, 1 running kept"))
            )
        );
        assert_eq!(
            state("hub-list-undone"),
            (s("5 of 13"), s(""), Some(s("Undid: archive 1 canvas")))
        );
        assert_eq!(state("hub-list-drag"), (s("6 of 13"), s("2 marked"), None));
        assert_eq!(
            state("hub-list-dropped"),
            (s("6 of 13"), s(""), Some(s("Moved 2 canvases to Learning")))
        );
        let rows = |n: &str, f: fn(&crate::hub::model::WsRow) -> bool| -> Vec<String> {
            home(n)
                .table
                .rows()
                .filter(|r| f(r))
                .map(|r| r.name.clone())
                .collect()
        };
        assert_eq!(
            rows("hub-list-range", |r| r.marked),
            [
                "quickshell-bar",
                "eecs482-p3-pager",
                "nvim-config",
                "dotfiles"
            ]
        );
        assert_eq!(
            rows("hub-list-cut", |r| r.cut),
            [
                "quickshell-bar",
                "eecs482-p3-pager",
                "nvim-config",
                "dotfiles"
            ]
        );
        let archived = rows("hub-list-archived", |_| true);
        assert!(
            !archived
                .iter()
                .any(|n| n == "nvim-config" || n == "dotfiles")
        );
    }
}
