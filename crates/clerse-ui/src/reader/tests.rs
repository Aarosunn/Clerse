use super::*;
use clerse_protocol::{
    Call, Event, Node, NodeContent, NodeStatus, PermissionRequest, Project, Role, ToolCall,
};
use serde_json::json;

fn node(id: i64, parent: Option<i64>, role: Role, text: &str, tools: Vec<ToolCall>) -> Node {
    Node {
        id,
        project_id: 1,
        parent_id: parent,
        role,
        status: NodeStatus::Done,
        content: NodeContent {
            text: text.into(),
            tools,
            ..NodeContent::default()
        },
        claude_session_id: None,
        x: 0.0,
        y: 0.0,
        created_at: 0,
    }
}

fn tool(name: &str, input: serde_json::Value, result: Option<&str>) -> ToolCall {
    ToolCall {
        id: name.into(),
        name: name.into(),
        input,
        result: result.map(Into::into),
        is_error: false,
        ..Default::default()
    }
}

/// 1 "fix it" → 2 (Edit, Bash, Read, Grep) → 3 "more" → 4 "done", and a fork 5 under 2;
/// node 4 selected, with a Bash request pending on it.
fn live_model() -> Model {
    let mut m = Model::new("/w");
    m.on_connected();
    let p = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(
        &Call::ProjectList {
            include_trashed: true,
        },
        Ok(json!([p])),
    );
    let tools = vec![
        tool(
            "Edit",
            json!({"file_path": "/w/src/a.rs", "old_string": "x", "new_string": "y\nz"}),
            Some("ok"),
        ),
        tool("Bash", json!({"command": "cargo test"}), Some("12 passed")),
        tool(
            "Read",
            json!({"file_path": "/w/b.rs"}),
            Some("fn main() {}"),
        ),
        tool("Grep", json!({"pattern": "todo"}), Some("none")),
    ];
    let nodes = vec![
        node(1, None, Role::User, "fix it", vec![]),
        node(2, Some(1), Role::Assistant, "on it", tools),
        node(3, Some(2), Role::User, "more", vec![]),
        node(4, Some(3), Role::Assistant, "done", vec![]),
        node(5, Some(2), Role::User, "other way", vec![]),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.select(Some(4));
    m.apply(Event::ControlRequest(PermissionRequest {
        request_id: "r1".into(),
        project_id: 1,
        node_id: 4,
        tool_name: "Bash".into(),
        input: json!({"command": "rm -rf target"}),
        description: None,
        decision_reason: None,
        deadline_ms: 0,
        tool_use_id: None,
    }));
    m
}

fn side_items(c: &SideColumn) -> Vec<(SideKind, &str, Option<usize>)> {
    c.groups
        .iter()
        .flat_map(|g| &g.items)
        .map(|i| (i.kind, i.title.as_str(), i.anchor))
        .collect()
}

fn note_view(id: i64, node: i64, kind: clerse_protocol::ViewKind) -> clerse_protocol::View {
    clerse_protocol::View {
        id,
        project_id: 1,
        node_id: Some(node),
        linked_id: None,
        state: clerse_protocol::ViewState::Open,
        tabs: vec![clerse_protocol::ViewTab {
            kind,
            title: format!("tab {id}"),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some("- [ ] one".into()),
            media_type: None,
            data: None,
        }],
        created_at: 0,
        updated_at: 0,
    }
}

/// V010 §8 (replaces the run 6 test that put tool calls beside the chain): left = btw items
/// and note Views, right = branches and other Views, each level with its reply; tool calls
/// are only tool lines (no side items of their own).
#[test]
fn live_reader_shows_the_chain_with_its_branches_and_views() {
    let mut m = live_model();
    m.views = vec![
        note_view(7, 2, clerse_protocol::ViewKind::Note),
        note_view(8, 4, clerse_protocol::ViewKind::Progress),
        // On the other fork: not this thread's.
        note_view(9, 5, clerse_protocol::ViewKind::Note),
    ];
    let r = reader_scene(&m, &UiState::default(), 0, false).expect("a thread");
    assert_eq!(r.scene.validate(), Ok(()));
    assert_eq!(r.win, 1, "the main thread (head 1)");
    let kinds: Vec<&str> = r
        .scene
        .thread
        .items
        .iter()
        .map(|i| match &i.item {
            Item::User(_) => "user",
            Item::Assistant { .. } => "reply",
            Item::Permission(_) => "card",
            _ => "tool",
        })
        .collect();
    // The chain 1 → 2 → 3 → 4 with its tool lines (Read and Grep fold into one) and the card; the fork 5 is not in it.
    assert_eq!(
        kinds,
        [
            "user", "reply", "tool", "tool", "tool", "user", "reply", "card"
        ]
    );
    assert_eq!(r.cursor, Some(6), "node 4's reply");
    assert_eq!(
        r.card,
        Some(7),
        "the front request's card is in this thread"
    );
    assert_eq!(r.scene.thread.meta.files_changed, "1 file changed");
    assert!(
        r.scene.thread.from.is_none(),
        "the chat itself, not a branch"
    );
    let ids = |c: &SideColumn| {
        c.groups
            .iter()
            .flat_map(|g| &g.items)
            .map(|i| (i.kind, i.id.clone().unwrap(), i.anchor))
            .collect::<Vec<_>>()
    };
    let win = |v| format!("v{}", crate::viewer::view_win(v));
    // The note View beside node 2's reply; the progress View beside node 4's, and the
    // branch 5 (forked under 2) beside node 2's reply.
    assert_eq!(ids(&r.scene.left), [(SideKind::View, win(7), Some(1))]);
    assert_eq!(
        ids(&r.scene.right),
        [
            (SideKind::Branch, "b5".to_string(), Some(1)),
            (SideKind::View, win(8), Some(6))
        ]
    );
    // They are the canvas's own windows.
    for c in [&r.scene.left, &r.scene.right] {
        for it in c.groups.iter().flat_map(|g| &g.items) {
            assert!(matches!(it.body, SideBody::Window(_)), "{}", it.title);
        }
    }
    assert_eq!(r.scene.thread.items[1].icons.len(), 2);
    assert!(!r.scene.sample_data);
    // The collection panel lists the chat's Views (the fork's too: one chat).
    assert_eq!(r.scene.pins.len(), 3);
    // The full composer of the selected thread, as on the canvas.
    assert!(matches!(r.scene.thread.composer, Composer::Full { .. }));
}

#[test]
fn reading_a_branch_says_where_it_leaves_its_parent() {
    let mut m = live_model();
    m.select(Some(5));
    let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
    let from = r.scene.thread.from.expect("a branch");
    // Node 2 is the chat's first turn's reply; Esc goes back to it.
    assert_eq!((from.turn, from.node), (1, 2));
    assert!(!from.parent.is_empty());
}

#[test]
fn files_changed_counts_only_finished_edits() {
    let mut m = live_model();
    let edit = |id: &str, path: &str| Event::ToolUse {
        node_id: 4,
        id: id.into(),
        name: "Write".into(),
        input: json!({"file_path": path, "content": "x"}),
        started_at: None,
    };
    m.apply(edit("w1", "/w/pending.rs"));
    m.apply(edit("w2", "/w/failed.rs"));
    m.apply(Event::ToolResult {
        node_id: 4,
        tool_use_id: "w2".into(),
        content: "denied".into(),
        is_error: true,
        finished_at: None,
    });
    m.apply(Event::ToolUse {
        node_id: 4,
        id: "w3".into(),
        name: "Edit".into(),
        input: json!({}),
        started_at: None,
    });
    m.apply(Event::ToolResult {
        node_id: 4,
        tool_use_id: "w3".into(),
        content: "ok".into(),
        is_error: false,
        finished_at: None,
    });
    let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
    assert_eq!(
        r.scene.thread.meta.files_changed, "1 file changed",
        "a.rs only"
    );
}

#[test]
fn live_reader_shows_this_threads_side_questions_beside_their_message() {
    let mut m = live_model();
    let aside = |id: i64, node: i64, text: &str| clerse_protocol::Aside {
        branch_node_id: (id == 8).then_some(5),
        id,
        project_id: 1,
        node_id: Some(node),
        question: format!("q{id}"),
        status: clerse_protocol::NodeStatus::Done,
        content: clerse_protocol::NodeContent {
            text: text.into(),
            ..Default::default()
        },
        created_at: id,
    };
    // 2 is in the shown chain 1-2-3-4; 5 is the other fork.
    m.asides = vec![
        aside(9, 5, "elsewhere"),
        aside(8, 4, "last"),
        aside(7, 2, "first"),
    ];
    let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
    assert_eq!(r.scene.validate(), Ok(()));
    let btw: Vec<_> = r
        .scene
        .left
        .groups
        .iter()
        .flat_map(|g| &g.items)
        .filter(|i| i.kind == SideKind::Btw)
        .collect();
    // V010 §8: the tab says "btw"; the item keys by the aside id.
    assert_eq!(
        btw.iter()
            .map(|i| i.id.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["a7", "a8"],
        "oldest first, not the other fork's"
    );
    assert!(btw.iter().all(|i| i.title == "btw"));
    // A short meta, so a side item's tab shows it whole.
    let metas: Vec<_> = btw.iter().map(|i| i.meta.as_deref().unwrap()).collect();
    assert_eq!(metas, ["not in context", "→ branch"]);
    let SideBody::Chat { bubbles } = &btw[0].body else {
        panic!()
    };
    assert_eq!(
        (bubbles[0].from_user, bubbles[1].text.as_str()),
        (true, "first")
    );
    assert!(btw[0].anchor.is_some());
    assert!(
        r.scene
            .thread
            .items
            .iter()
            .any(|i| i.icons.iter().any(|m| m.kind == SideKind::Btw))
    );
    // Still in the fork the other way round.
    m.select(Some(5));
    let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
    assert_eq!(side_items(&r.scene.left).len(), 1);
}

#[test]
fn live_reader_follows_the_selection_into_a_fork() {
    let mut m = live_model();
    m.select(Some(5));
    let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
    assert_eq!(r.win, 5);
    assert_eq!(r.scene.thread.items.len(), 1);
    assert_eq!(r.card, None, "the card is in another thread");
    assert!(side_items(&r.scene.right).is_empty() && side_items(&r.scene.left).is_empty());
    // Its keys are inert while it is off screen; the first one brings it on screen.
    assert!(m.key("y").is_empty());
    assert_eq!(m.selected, Some(4));
    // No project: nothing to read.
    assert!(reader_scene(&Model::new("/w"), &UiState::default(), 0, false).is_none());
}

/// Anchored (or not) entries, nothing dragged, room enough to never push.
fn auto(items: &[(Option<f32>, f32)], start: f32, gap: f32) -> Vec<f32> {
    let w: Vec<Want> = items
        .iter()
        .map(|&(at, h)| Want {
            at,
            h,
            manual: false,
        })
        .collect();
    place(&w, start, gap, 1e9, None)
}

#[test]
fn level_when_there_is_room() {
    assert_eq!(
        auto(&[(Some(10.0), 20.0), (Some(100.0), 5.0)], 0.0, 8.0),
        [10.0, 100.0]
    );
}

#[test]
fn pushed_below_previous_plus_gap() {
    assert_eq!(
        auto(
            &[(Some(10.0), 50.0), (Some(20.0), 30.0), (Some(30.0), 10.0)],
            0.0,
            8.0
        ),
        [10.0, 68.0, 106.0]
    );
}

#[test]
fn unanchored_flow_and_start() {
    assert!(auto(&[], 0.0, 8.0).is_empty());
    assert_eq!(
        auto(&[(None, 10.0), (Some(5.0), 10.0), (None, 4.0)], 16.0, 8.0),
        [16.0, 34.0, 52.0]
    );
}

fn want(at: f32, h: f32, manual: bool) -> Want {
    Want {
        at: Some(at),
        h,
        manual,
    }
}

#[test]
fn a_dragged_entry_keeps_its_spot_and_the_others_make_way() {
    // B was dragged onto A's reply: B stays, A goes to the next free space below it.
    let ys = place(
        &[want(100., 50., false), want(90., 40., true)],
        16.,
        16.,
        800.,
        None,
    );
    assert_eq!(ys, [146., 90.]);
}

#[test]
fn a_drop_on_a_taken_spot_goes_to_the_next_free_space() {
    // C is dropped on A (both manual now): C moves below A, B below it keeps its place.
    let items = [
        want(100., 50., true),
        want(400., 50., true),
        want(110., 30., true),
    ];
    assert_eq!(place(&items, 16., 16., 800., Some(2)), [100., 400., 166.]);
    // A free gap above is not taken: the next free space is further down only.
    let items = [want(300., 50., false), want(310., 50., false)];
    assert_eq!(place(&items, 16., 16., 800., Some(1)), [300., 366.]);
}

#[test]
fn no_free_space_within_room_pushes_the_others_down() {
    // A tall stack below the drop point and a short room: the drop takes its spot and the
    // stack moves down, in order, keeping its gaps.
    let items = [
        want(100., 100., true),
        want(216., 100., true),
        want(110., 40., true),
    ];
    let ys = place(&items, 16., 16., 50., Some(2));
    assert_eq!(ys, [166., 282., 110.]);
}

use crate::views::fit::canvas_rect as canvas;

#[test]
fn fit_is_the_mockup_at_design_and_flexes_around_it() {
    for wide in [false, true] {
        let g = geometry(wide);
        let f = fit(wide, canvas(1600.0, 1000.0));
        assert_eq!(f.left, Some(g.left), "wide {wide}");
        assert_eq!(f.right, Some(g.right));
        assert_eq!(
            (f.thread_x, f.thread_w, f.thread_h),
            (g.thread_x, g.thread_w, 832.0)
        );
    }
    // Large: the thread keeps its reading width, sides grow, the group stays centred.
    let f = fit(false, canvas(2240.0, 1300.0));
    let (l, r) = (f.left.unwrap(), f.right.unwrap());
    assert_eq!(f.thread_w, 620.0);
    assert!(l.w > 320.0 && l.w <= 320.0 * 1.4 + 0.01);
    assert!(r.w > 464.0 && r.w <= 464.0 * 1.4 + 0.01);
    let c = canvas(2240.0, 1300.0);
    let (ml, mr) = (l.x - c.x, c.x + c.w - (r.x + r.w));
    assert!((ml - mr - 2.0).abs() < 0.01, "{ml} {mr}");
    assert_eq!(l.h, c.y + c.h - 24.0 - 132.0);
    // 1280: all three, the sides at or above their minimums, nothing overlaps.
    let f = fit(false, canvas(1280.0, 800.0));
    let (l, r) = (f.left.unwrap(), f.right.unwrap());
    assert!(l.w >= 220.0 && r.w >= 300.0 && f.thread_w >= 440.0);
    assert!(l.x + l.w < f.thread_x && f.thread_x + f.thread_w < r.x);
    assert!(r.x + r.w <= 1280.0 - 18.0);
    // 1000: the left column hides first.
    let f = fit(false, canvas(1000.0, 640.0));
    assert!(f.left.is_none() && f.right.is_some());
    assert!(f.thread_w >= 440.0);
    assert!(f.right.unwrap().x + f.right.unwrap().w <= 1000.0 - 18.0);
    // Narrow: the thread alone, centred, at most its reading width.
    let f = fit(true, canvas(800.0, 520.0));
    assert!(f.left.is_none() && f.right.is_none());
    let c = canvas(800.0, 520.0);
    assert!(f.thread_w <= 580.0 && f.thread_x >= c.x);
    assert!((f.thread_x - c.x - (c.x + c.w - f.thread_x - f.thread_w) - 2.0).abs() < 0.01);
}

#[test]
fn thumb_matches_the_measured_ones() {
    let g = geometry(false);
    let t = thumb(g.right, 1170.0, 0.0).unwrap();
    assert!((t.h - 566.0).abs() < 1.0 && t.x == 1548.0 && t.y == 148.5);
    assert!(thumb(g.right, 800.0, 0.0).is_none());
}

/// xorshift64: deterministic, no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self, max: f32) -> f32 {
        (self.next() % 10_000) as f32 / 10_000.0 * max
    }
}

#[test]
fn place_properties() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for case in 0..500 {
        let n = (rng.next() % 12) as usize;
        let start = rng.f(40.0);
        let gap = rng.f(24.0);
        let room = rng.f(600.0);
        let items: Vec<Want> = (0..n)
            .map(|_| Want {
                at: (!rng.next().is_multiple_of(4)).then(|| rng.f(1500.0)),
                h: 1.0 + rng.f(300.0),
                manual: rng.next().is_multiple_of(3),
            })
            .collect();
        let last = (n > 0 && rng.next().is_multiple_of(2)).then(|| rng.next() as usize % n);
        let tops = place(&items, start, gap, room, last);
        assert_eq!(tops.len(), n, "case {case}");
        for (i, (w, &t)) in items.iter().zip(&tops).enumerate() {
            assert!(t >= start, "case {case} item {i}: above the start");
            if let Some(a) = w.at {
                assert!(t >= a, "case {case} item {i}: above where it wants to be");
            }
            // Never two on top of each other (gap kept).
            for (j, (v, &u)) in items.iter().zip(&tops).enumerate().skip(i + 1) {
                assert!(
                    t + w.h + gap <= u + 1e-3 || u + v.h + gap <= t + 1e-3,
                    "case {case}: items {i} and {j} overlap"
                );
            }
        }
    }
}
