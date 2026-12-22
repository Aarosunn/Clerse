//! Going to another window (M51 the branch point chip, M55 "also edited in X").
use super::*;
use clerse_protocol::{CanvasLayout, ToolCall};
use clerse_theme::components::now_ms;
use clerse_theme::tokens::{FLASH_BODY_RING, FLASH_RING, color_a};

fn sel(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn said(id: NodeId, parent: Option<NodeId>, role: Role, text: &str) -> clerse_protocol::Node {
    let mut n = node(id, parent, role);
    n.content.text = text.into();
    n
}

fn edit(path: &str, n: usize) -> ToolCall {
    ToolCall {
        files: vec![],
        id: format!("t{n}"),
        name: "Edit".into(),
        kind: crate::fixtures::kind_of("Edit"),
        input: json!({"file_path": path, "old_string": "a", "new_string": "b"}),
        result: Some("ok".into()),
        is_error: false,
        started_at: Some(0),
        finished_at: Some(1),
        permission: None,
        text_offset: None,
    }
}

/// Chat 1 -> 2 -> 3 -> 4 and a branch 5 -> 6 forking reply 2. The chat's reply 2 edited two files
/// and the branch's reply 6 one of them.
fn open_branch(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let mut r2 = said(2, Some(1), Role::Assistant, "A clamped field");
    r2.content.tools = vec![edit("src/views/input.rs", 1), edit("src/other.rs", 2)];
    let mut r4 = said(4, Some(3), Role::Assistant, "Done");
    r4.content.tools = vec![edit("src/views/input.rs", 4)];
    let mut r6 = said(6, Some(5), Role::Assistant, "Bash 30 s");
    r6.content.tools = vec![edit("src/views/input.rs", 3)];
    let nodes = vec![
        said(1, None, Role::User, "Make the timeout configurable"),
        r2,
        said(3, Some(2), Role::User, "Deny when the timer fires"),
        r4,
        heads_branch(said(5, Some(2), Role::User, "Try a table keyed by tool")),
        r6,
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(json!(CanvasLayout::default())),
    );
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(2300.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 1.;
        t.camera.pan = point(-300., 0.);
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    sent(&wb, cx);
    (wb, cx)
}

fn flash(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Option<usize> {
    wb.read_with(cx, |t, cx| t.windows[&win].read(cx).flash)
}

/// The rings of a lit branch come and go although nothing but the lit window is drawn again: a
/// window that is not notified keeps the picture it has.
#[gpui::test]
fn a_lit_branch_gets_its_rings_and_loses_them(cx: &mut TestAppContext) {
    let (wb, cx) = open_branch(cx);
    // The windows have come: while one fades in its colours are not yet the ones looked for.
    wb.update(cx, |t, cx| {
        for w in t.windows.values() {
            w.update(cx, |w, _| w.stand());
        }
    });
    land_rows(&wb, cx);
    // A frame asked for while the chats opened.
    cx.next_frame();
    // The boxes in the flash's colour; gpui draws a wide ring in pieces.
    let rings = |cx: &mut VisualTestContext| {
        let colors = [FLASH_RING, FLASH_BODY_RING].map(|c| format!("{:?}", color_a(c)));
        let scene = cx.scene();
        colors.map(|c| scene.iter().filter(|l| l.contains(&c)).count())
    };
    assert_eq!(rings(cx), [0, 0]);
    let before = cx.scene().len();
    let start = cx.update(|w, _| w.draw_counters());
    wb.update(cx, |t, cx| t.flash_window(FlashAt::Window(5), 250, cx));
    cx.run_until_parked();
    assert!(rings(cx).iter().all(|n| *n > 0), "{:?}", rings(cx));
    while wb.read_with(cx, |t, cx| {
        t.windows[&5].read(cx).lit_strength(now_ms()) > 0.
    }) {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.next_frame();
    }
    // The frame after it has gone out.
    cx.next_frame();
    assert_eq!((rings(cx), cx.scene().len()), ([0, 0], before));
    let end = cx.update(|w, _| w.draw_counters());
    let (draws, views) = (end.draws - start.draws, end.views - start.views);
    assert!(views <= draws, "{views} windows drawn in {draws} frames");
}

/// M51: the chip in a branch's tab goes to the message it forks: that message is selected, and
/// lit for a moment; a chat has no chip.
#[gpui::test]
fn the_branch_point_chip_selects_and_flashes_the_message_the_branch_forks(cx: &mut TestAppContext) {
    let (wb, cx) = open_branch(cx);
    assert!(
        cx.debug_bounds("win-from-frame-1").is_none(),
        "a chat forks nothing"
    );
    let tip = wb.read_with(cx, |t, cx| t.windows[&5].read(cx).branch_from.clone());
    assert_eq!(tip.as_deref(), Some("Show the message this branch forks"));
    click_on(cx, "win-from-frame-5");
    let (selected, item) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let item = l
            .node_of_item
            .iter()
            .filter(|(k, v)| k.0 == 1 && **v == 2)
            .map(|(k, _)| k.1)
            .min();
        (l.model.selected, item)
    });
    assert_eq!(selected, Some(2), "the forked reply");
    assert_eq!(flash(&wb, cx, 1), item, "and it is lit");
    assert!(sent(&wb, cx).is_empty(), "going there is the UI's own");
    // It goes out by itself.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1500));
    cx.run_until_parked();
    assert_eq!(flash(&wb, cx, 1), None);
}

/// M55: the chat's edit row of a file the branch also edited says so in amber, its group line
/// carries the warning mark, and a click on the line goes to the branch.
#[gpui::test]
fn a_file_two_windows_edited_is_warned_about_on_both_sides(cx: &mut TestAppContext) {
    let (wb, cx) = open_branch(cx);
    let rows = wb.read_with(cx, |t, _| {
        let tools = |id: WinId| -> Vec<Item> {
            let w = t.scene.windows.iter().find(|w| w.id == id).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!()
            };
            items
                .iter()
                .filter(|i| matches!(i, Item::Tool(_) | Item::ToolGroup(_)))
                .cloned()
                .collect()
        };
        (tools(1), tools(5))
    });
    let (chat, branch) = rows;
    let Item::ToolGroup(g) = &chat[0] else {
        panic!("two edits are a group: {chat:?}")
    };
    assert_eq!(
        g.rows[0].also.as_ref().map(|a| (a.win, a.name.as_str())),
        Some((5, "Branch"))
    );
    assert_eq!(g.rows[1].also, None, "other.rs is only here");
    assert_eq!(g.warn.as_deref(), Some("input.rs: also edited in Branch"));
    let Item::Tool(r) = &branch[0] else {
        panic!("{branch:?}")
    };
    assert_eq!(
        r.also.as_ref().map(|a| a.win),
        Some(1),
        "and the branch names the chat"
    );
    // Warn only: nothing was sent, the group is drawn with its mark.
    assert!(sent(&wb, cx).is_empty());
    let group = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!()
        };
        items
            .iter()
            .position(|i| matches!(i, Item::ToolGroup(_)))
            .unwrap()
    });
    assert!(
        cx.debug_bounds(sel(format!("tools-warn-1-{group}")))
            .is_some(),
        "the mark"
    );
    // A lone edit row of the chat says it in amber too, and a click on that line goes to the other
    // window: its first node is selected (not the row's own click).
    let lone = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!()
        };
        items
            .iter()
            .position(|i| matches!(i, Item::Tool(_)))
            .unwrap()
    });
    click_on(cx, sel(format!("also-1-{lone}-0")));
    cx.run_until_parked();
    assert!(
        sent(&wb, cx).is_empty(),
        "the row's own click did not also fire"
    );
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected),
        Some(5)
    );
}
