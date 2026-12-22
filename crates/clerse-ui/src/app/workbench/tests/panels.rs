//! The left popups: the tool panel and what its rows open (M32), where it stands, and the view
//! that makes room for a popup and goes back.
use super::*;

/// Reply 2 ran `tools` (name, input), all finished.
fn ran(wb: &Entity<Workbench>, cx: &mut VisualTestContext, tools: &[(&str, serde_json::Value)]) {
    for (i, (name, input)) in tools.iter().enumerate() {
        let id = format!("t{i}");
        incoming(
            wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::ToolUse {
                node_id: 2,
                id: id.clone(),
                name: (*name).into(),
                kind: crate::fixtures::kind_of(name),
                input: input.clone(),
                started_at: None,
                text_offset: None,
            })),
        );
        incoming(
            wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::ToolResult {
                files: vec![],
                node_id: 2,
                tool_use_id: id,
                content: "ok".into(),
                is_error: false,
                stopped: None,
                finished_at: None,
            })),
        );
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// The debug selector of the line of the tool group right after reply 2's text.
fn group_line(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> &'static str {
    let (win, reply) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let at = l
            .node_of_item
            .iter()
            .filter(|(_, n)| **n == 2)
            .map(|(k, _)| *k);
        at.min_by_key(|k| k.1).unwrap()
    });
    Box::leak(format!("tools-{win}-{}", reply + 1).into_boxed_str())
}

fn reads() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        ("Read", json!({"file_path": "a.rs"})),
        ("Grep", json!({"pattern": "x"})),
    ]
}

fn edits() -> Vec<(&'static str, serde_json::Value)> {
    let edit = |p: &str| json!({"file_path": p, "old_string": "a", "new_string": "b"});
    vec![
        ("Edit", edit("a.rs")),
        ("Edit", edit("b.rs")),
        ("Edit", edit("a.rs")),
    ]
}

/// The tool uses the sent calls open as Views.
fn opened(calls: &[Call]) -> Vec<Option<&str>> {
    fn tool(c: &Call) -> Option<&str> {
        match c {
            Call::ViewCreate { item, .. } => item.tool_use_id.as_deref(),
            _ => None,
        }
    }
    calls.iter().map(tool).collect()
}

/// `f823207d`: "Edited 2 files" lists its files, each with the counts of all its edits, and a row
/// opens that file's diff.
#[gpui::test]
fn a_group_of_edits_lists_its_files_and_a_row_opens_its_diff(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    ran(&wb, cx, &edits());
    sent(&wb, cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    assert_eq!(sent(&wb, cx), vec![], "nothing opens by itself");
    let rows = wb.read_with(cx, |t, _| {
        let rows = &t.tools.panel.as_ref().expect("the panel").rows;
        let row = |r: &crate::popups::PanelRow| (r.target.clone(), r.counts);
        rows.iter().map(row).collect::<Vec<_>>()
    });
    let both = [("a.rs".into(), Some((2, 2))), ("b.rs".into(), Some((1, 1)))];
    assert_eq!(rows, both, "one row per file, its two edits added up");
    click_on(cx, "tools-row-1");
    assert_eq!(opened(&sent(&wb, cx)), [Some("t1")], "b.rs alone");
    // The x takes a press on its lower half too, where it hangs over the list.
    let x = cx.debug_bounds("tools-close").expect("the x");
    click(cx, point(x.center().x, x.bottom() - px(1.)));
    assert!(wb.read_with(cx, |t, _| t.tools.panel.is_none()), "closed");
}

/// A refused edit is in no count and no diff: its file's row opens the edits that applied.
#[gpui::test]
fn a_denied_edit_is_left_out_of_its_files_row(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    ran(&wb, cx, &edits());
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.content.tools[0].is_error = true;
        n.content.tools[0].permission = Some(clerse_protocol::ToolPermission {
            outcome: clerse_protocol::PermissionOutcome::Denied,
            requested_at: 0,
            resolved_at: None,
            message: None,
        });
        l.dirty = true;
    });
    sent(&wb, cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let rows = wb.read_with(cx, |t, _| t.tools.panel.as_ref().unwrap().rows.clone());
    let a = &rows[0];
    assert_eq!(
        (rows.len(), a.counts, &a.uses[..]),
        (2, Some((1, 1)), &[2][..])
    );
    click_on(cx, "tools-row-0");
    assert_eq!(opened(&sent(&wb, cx)), [Some("t2")]);
}

/// Edits of one file have nothing to choose from: the line opens the diff at once.
#[gpui::test]
fn edits_of_one_file_open_its_diff_at_once(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let [a, _, again] = &edits()[..] else {
        unreachable!()
    };
    ran(&wb, cx, &[a.clone(), again.clone()]);
    sent(&wb, cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    assert_eq!(opened(&sent(&wb, cx)), [Some("t0")]);
    assert!(wb.read_with(cx, |t, _| t.tools.panel.is_none()));
}

/// M32: the panel stands on the chat's left edge, and inside the chat while it is in full screen.
#[gpui::test]
fn the_tool_panel_stands_beside_the_chat_and_inside_it_in_full_screen(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    ran(&wb, cx, &reads());
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let chat = cx.debug_bounds("win-1").expect("the chat");
    let panel = cx.debug_bounds("tools-panel").expect("the panel");
    assert!(
        panel.origin.x < chat.origin.x,
        "beside: left of the chat's edge: {panel:?} {chat:?}"
    );
    let lit =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).lit_line);
    let group = line.rsplit('-').next().unwrap().parse::<usize>().unwrap();
    assert_eq!(lit(cx), Some(group), "its line stays lit");
    click_on(cx, "tools-close");
    assert!(
        wb.read_with(cx, |t, _| t.tools.panel.is_none()),
        "the x closes it"
    );
    cx.run_until_parked();
    assert_eq!(lit(cx), None);
    wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let chat = cx.debug_bounds("win-1").expect("the expanded chat");
    let panel = cx
        .debug_bounds("tools-panel")
        .expect("the panel opens in full screen");
    assert!(
        panel.origin.x >= chat.origin.x
            && panel.origin.x + panel.size.width <= chat.origin.x + chat.size.width,
        "inside: {panel:?} in {chat:?}"
    );
}

/// Chat 1 stands so far left that a left popup slides the view: the camera before it.
fn cut_off(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Camera {
    let r = rect_of(wb, cx, 1);
    let rail = chrome::canvas_rect(0., 0.).x;
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan.x = rail + 10. - r.x * t.camera.zoom;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    wb.read_with(cx, |t, _| t.camera)
}

/// `631eef7a`: the slide was only for the popup, so shutting it takes the view back.
#[gpui::test]
fn the_view_glides_back_when_the_last_left_popup_shuts(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    ran(&wb, cx, &reads());
    let before = cut_off(&wb, cx);
    let camera = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera);
    cx.simulate_keystrokes("a");
    // (A hundredth of a px: the slide adds and takes fractions.)
    let same = |a: Camera, b: Camera| {
        (a.pan.x - b.pan.x).abs() < 0.01 && (a.pan.y, a.zoom) == (b.pan.y, b.zoom)
    };
    let slid = camera(cx);
    assert!(slid.pan.x > before.pan.x, "the view made room");
    // The btw panel takes the list's place: the view stays for it.
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
    cx.run_until_parked();
    assert!(same(camera(cx), slid));
    wb.update_in(cx, |t, w, cx| t.close_btw(w, cx));
    cx.run_until_parked();
    assert!(same(camera(cx), before), "and goes back with the last one");
}

#[gpui::test]
fn a_view_the_user_moved_meanwhile_stays(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cut_off(&wb, cx);
    cx.simulate_keystrokes("a");
    wb.update(cx, |t, cx| t.pan_by(0., 40., cx));
    let moved = wb.read_with(cx, |t, _| t.camera);
    cx.simulate_keystrokes("a");
    assert!(!wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
    assert_eq!(wb.read_with(cx, |t, _| t.camera), moved);
}

/// Opening a diff widens the section, which the camera then fits: the tool panel it was opened
/// from stays clear of the rail.
#[gpui::test]
fn a_diff_opened_from_the_tool_panel_leaves_the_panel_on_screen(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1400.), px(900.)));
    ran(&wb, cx, &edits());
    let line = group_line(&wb, cx);
    click_on(cx, line);
    sent(&wb, cx);
    click_on(cx, "tools-row-1");
    let calls = sent(&wb, cx);
    let item = (calls.iter())
        .find_map(|c| match c {
            Call::ViewCreate { item, .. } => Some(item.clone()),
            _ => None,
        })
        .expect("the diff");
    view_answer(&wb, cx, a_view(1, item));
    super::sections::settle(&wb, cx);
    super::opened(cx);
    assert!(wb.read_with(cx, |t, _| t.tools.panel.is_some()));
    let panel = cx.debug_bounds("tools-panel").expect("the panel");
    let rail = chrome::canvas_rect(0., 0.).x;
    assert!(f32::from(panel.left()) >= rail, "{panel:?}");
}
