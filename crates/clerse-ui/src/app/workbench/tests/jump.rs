use super::*;
use clerse_protocol::{CanvasLayout, ToolCall};
use clerse_theme::components::now_ms;
use clerse_theme::tokens::{FLASH_BODY_RING, FLASH_RING, color_a};

fn edit(path: &str, n: usize) -> ToolCall {
    ToolCall {
        files: vec![],
        id: format!("t{n}"),
        name: "Edit".into(),
        kind: crate::fixtures::kind_of("Edit"),
        input: json!({"file_path": path, "old_string": "a", "new_string": "b"}),
        result: Some("ok".into()),
        has_more: false,
        is_error: false,
        stopped: None,
        started_at: Some(0),
        finished_at: Some(1),
        permission: None,
        text_offset: None,
    }
}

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
    seen_from_300(&wb, cx);
    (wb, cx)
}

#[gpui::test]
fn a_file_that_only_a_command_changed_in_one_window_is_warned_about_on_both_sides(
    cx: &mut TestAppContext,
) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let mut r2 = said(2, Some(1), Role::Assistant, "A clamped field");
    r2.content.tools = vec![edit("src/views/input.rs", 1)];
    let mut r4 = said(4, Some(3), Role::Assistant, "Bash 30 s");
    r4.content.changed_files = Some(clerse_protocol::ChangedFiles {
        paths: vec!["/w/notes.txt".into(), "/w/src/views/input.rs".into()],
        shared: false,
    });
    let nodes = vec![
        said(
            1,
            None,
            Role::User,
            &"Make the timeout configurable ".repeat(8),
        ),
        r2,
        heads_branch(said(3, Some(2), Role::User, "Try a table keyed by tool")),
        r4,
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
    let (edit_row, changed) = wb.read_with(cx, |t, _| {
        let items = |id: WinId| {
            let w = t.scene.windows.iter().find(|w| w.id == id).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!()
            };
            items.clone()
        };
        let (chat, branch) = (items(1), items(3));
        let edit_row = chat.iter().find_map(|i| match i {
            Item::Tool(r) => Some(r.clone()),
            _ => None,
        });
        let changed = branch.iter().enumerate().find_map(|(at, i)| match i {
            Item::Changed(c) => Some((at, c.clone())),
            _ => None,
        });
        (
            edit_row.unwrap(),
            changed.expect("the branch shows what its commands changed"),
        )
    });
    let (at, changed) = changed;
    assert_eq!(changed.row.verb, crate::derive::CHANGED_BY_COMMANDS);
    assert_eq!(changed.row.target, "notes.txt, input.rs");
    assert_eq!(changed.paths, ["/w/notes.txt", "/w/src/views/input.rs"]);
    assert_eq!(
        changed.row.also.as_ref().map(|a| a.win),
        Some(1),
        "the branch names the chat"
    );
    assert_eq!(
        edit_row.also.as_ref().map(|a| a.win),
        Some(3),
        "and the chat's edit row names the branch"
    );
    seen_from_300(&wb, cx);
    land_rows(&wb, cx);
    cx.next_frame();
    let row = cx.debug_bounds("reply-changed").expect("drawn");
    let also = cx
        .debug_bounds(Box::leak(format!("also-3-{at}-0").into_boxed_str()))
        .expect("with its mark");
    assert!(row.intersects(&also), "{row:?} {also:?}");
    let half = row.size.width / 2.;
    assert!(
        also.size.width <= half,
        "the files keep their half: {row:?} {also:?}"
    );
}

fn flash(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Option<usize> {
    wb.read_with(cx, |t, cx| t.windows[&win].read(cx).flash)
}

#[gpui::test]
fn a_lit_branch_gets_its_rings_and_loses_them(cx: &mut TestAppContext) {
    let (wb, cx) = open_branch(cx);
    wb.update(cx, |t, cx| {
        for w in t.windows.values() {
            w.update(cx, |w, _| w.stand());
        }
    });
    land_rows(&wb, cx);
    cx.next_frame();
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
        cx.next_frame();
    }
    cx.next_frame();
    assert_eq!((rings(cx), cx.scene().len()), ([0, 0], before));
    let end = cx.update(|w, _| w.draw_counters());
    let (draws, views) = (end.draws - start.draws, end.views - start.views);
    assert!(views <= draws, "{views} windows drawn in {draws} frames");
}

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
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1500));
    cx.run_until_parked();
    assert_eq!(flash(&wb, cx, 1), None);
}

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
