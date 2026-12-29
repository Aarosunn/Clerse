use super::*;

fn ran(wb: &Entity<Workbench>, cx: &mut VisualTestContext, tools: &[(&str, serde_json::Value)]) {
    for (i, (name, input)) in tools.iter().enumerate() {
        let id = format!("t{i}");
        tool_ran(wb, cx, &id, name, input.clone());
    }
    draw(cx);
}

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

fn opened(calls: &[Call]) -> Vec<Option<&str>> {
    fn tool(c: &Call) -> Option<&str> {
        match c {
            Call::ViewCreate { item, .. } => item.tool_use_id.as_deref(),
            _ => None,
        }
    }
    calls.iter().map(tool).collect()
}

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
    let x = cx.debug_bounds("tools-close").expect("the x");
    click(cx, point(x.center().x, x.bottom() - px(1.)));
    assert!(wb.read_with(cx, |t, _| t.tools.panel.is_none()), "closed");
}

fn listed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    wb.read_with(cx, |t, _| {
        let rows = t.tools.panel.iter().flat_map(|p| &p.rows);
        rows.map(|r| r.target.clone()).collect()
    })
}

fn reply_runs(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| {
        let nodes = &mut t.live_mut().unwrap().model.nodes;
        nodes.iter_mut().find(|n| n.id == 2).unwrap().status =
            clerse_protocol::NodeStatus::Streaming;
    });
}

#[gpui::test]
fn the_line_of_a_running_group_lists_the_calls_that_have_ended(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let read = |p: &str| json!({ "file_path": p });
    reply_runs(&wb, cx);
    for (id, file) in [("t0", "a.rs"), ("t1", "b.rs"), ("t2", "c.rs")] {
        tool_runs(&wb, cx, id, "Read", read(file));
    }
    let ends = |id: &str, cx: &mut VisualTestContext| {
        tool_ends(&wb, cx, id);
        draw(cx);
    };
    draw(cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    assert_eq!(listed(&wb, cx), [""; 0], "no call has ended");
    ends("t1", cx);
    sent(&wb, cx);
    click_on(cx, line);
    assert_eq!(listed(&wb, cx), ["b.rs"]);
    assert_eq!(sent(&wb, cx), vec![], "nothing opens by itself");
    click_on(cx, "tools-row-0");
    assert_eq!(opened(&sent(&wb, cx)), [Some("t1")]);
    ends("t0", cx);
    assert_eq!(listed(&wb, cx), ["a.rs", "b.rs"], "it joins the open list");
    camera_saved(&wb, cx);
    click_on(cx, "tools-row-0");
    assert_eq!(opened(&sent(&wb, cx)), [Some("t0")]);
    click_on(cx, line);
    assert_eq!(listed(&wb, cx), [""; 0], "a second click closes the list");
}

#[gpui::test]
fn the_panel_of_a_group_says_long_times_in_minutes(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let took = [
        (12_300, "12.3s"),
        (59_960, "1m 0s"),
        (240_000, "4m 0s"),
        (3_900_000, "1h 5m"),
    ];
    let files = ["a.rs", "b.rs", "c.rs", "d.rs"];
    ran(
        &wb,
        cx,
        &files.map(|file| ("Read", json!({ "file_path": file }))),
    );
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        for (tool, (ms, _)) in n.content.tools.iter_mut().zip(took) {
            (tool.started_at, tool.finished_at) = (Some(0), Some(ms));
        }
        l.dirty = true;
    });
    draw(cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let rows = wb.read_with(cx, |t, _| t.tools.panel.as_ref().unwrap().rows.clone());
    let notes: Vec<_> = rows.iter().map(|r| r.note.as_deref()).collect();
    assert_eq!(notes, took.map(|(_, says)| Some(says)));
}

#[gpui::test]
fn an_open_list_counts_the_last_edit_of_its_only_file(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    reply_runs(&wb, cx);
    let edit = json!({"file_path": "a.rs", "old_string": "a", "new_string": "b"});
    for id in ["t0", "t1"] {
        tool_runs(&wb, cx, id, "Edit", edit.clone());
    }
    tool_ends(&wb, cx, "t0");
    draw(cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let rows = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let rows = t.tools.panel.iter().flat_map(|p| &p.rows);
            rows.map(|r| (r.target.clone(), r.counts))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(rows(cx), [("a.rs".into(), Some((1, 1)))], "one has ended");
    tool_ends(&wb, cx, "t1");
    draw(cx);
    assert_eq!(rows(cx), [("a.rs".into(), Some((2, 2)))], "both have");
}

#[gpui::test]
fn a_press_on_a_list_that_moved_opens_no_other_call(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    reply_runs(&wb, cx);
    for (id, file) in [("t0", "a.rs"), ("t1", "b.rs")] {
        tool_runs(&wb, cx, id, "Read", json!({ "file_path": file }));
    }
    tool_ends(&wb, cx, "t1");
    draw(cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    super::opened(cx);
    let at = cx.debug_bounds("tools-row-0").expect("b.rs").center();
    sent(&wb, cx);
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    tool_ends(&wb, cx, "t0");
    draw(cx);
    assert_eq!(listed(&wb, cx), ["a.rs", "b.rs"], "a.rs took its place");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    assert!(!opened(&calls).contains(&Some("t0")), "{calls:?}");
    click(cx, at);
    assert!(
        opened(&sent(&wb, cx)).contains(&Some("t0")),
        "a whole click does"
    );
}

#[gpui::test]
fn a_press_on_a_file_counts_when_an_earlier_edit_of_it_ends(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    reply_runs(&wb, cx);
    let edit = json!({"file_path": "a.rs", "old_string": "a", "new_string": "b"});
    for id in ["t0", "t1", "t2"] {
        tool_runs(&wb, cx, id, "Edit", edit.clone());
    }
    tool_ends(&wb, cx, "t2");
    draw(cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    super::opened(cx);
    for ends in ["t1", "t0"] {
        let at = cx.debug_bounds("tools-row-0").expect("a.rs").center();
        camera_saved(&wb, cx);
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        tool_ends(&wb, cx, ends);
        draw(cx);
        assert_eq!(listed(&wb, cx), ["a.rs"], "one row all the time");
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let calls = sent(&wb, cx);
        assert!(opened(&calls).contains(&Some(ends)), "{ends}: {calls:?}");
    }
}

#[gpui::test]
fn an_open_list_goes_with_its_group(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    reply_runs(&wb, cx);
    tool_ran(&wb, cx, "t0", "Read", json!({"file_path": "a.rs"}));
    let comes = |call: serde_json::Value, cx: &mut VisualTestContext| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let reply = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
            reply.content.coming = serde_json::from_value(call).unwrap();
            l.dirty = true;
        });
        draw(cx);
    };
    comes(
        json!({"id": "t1", "name": "Read", "kind": "read", "input": {}}),
        cx,
    );
    let line = group_line(&wb, cx);
    click_on(cx, line);
    assert_eq!(listed(&wb, cx), ["a.rs"]);
    comes(serde_json::Value::Null, cx);
    draw(cx);
    wb.read_with(cx, |t, _| {
        assert!(t.tools.panel.is_none(), "a.rs is a row of its own again");
        assert!(!t.live_ref().unwrap().model.tools_open());
    });
}

#[gpui::test]
fn an_edit_that_did_not_apply_has_a_row_of_its_own(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    ran(&wb, cx, &edits());
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.content.tools[0].is_error = true;
        l.dirty = true;
    });
    sent(&wb, cx);
    let line = group_line(&wb, cx);
    click_on(cx, line);
    assert_eq!(listed(&wb, cx), ["a.rs", "b.rs", "a.rs"]);
    for (row, call) in [("tools-row-0", "t0"), ("tools-row-2", "t2")] {
        click_on(cx, row);
        assert_eq!(opened(&sent(&wb, cx)), [Some(call)], "{row}");
    }
}

#[gpui::test]
fn an_edit_that_did_not_apply_says_how_it_ended(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let [a, _, again] = &edits()[..] else {
        unreachable!()
    };
    ran(&wb, cx, &[a.clone(), again.clone()]);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        let [failed, denied] = &mut n.content.tools[..] else {
            panic!("two edits")
        };
        (failed.is_error, denied.is_error) = (true, true);
        failed.result = Some("String to replace not found in file.\nString: a".into());
        denied.permission = Some(clerse_protocol::ToolPermission {
            outcome: clerse_protocol::PermissionOutcome::Denied,
            requested_at: 0,
            resolved_at: None,
            message: Some("Not this file".into()),
        });
        l.dirty = true;
    });
    let line = group_line(&wb, cx);
    click_on(cx, line);
    let rows = wb.read_with(cx, |t, _| t.tools.panel.as_ref().unwrap().rows.clone());
    let of = |r: &crate::popups::PanelRow| (r.target.clone(), r.counts, r.note.clone());
    let failed = "did not apply \u{b7} String to replace not found in file.";
    assert_eq!(
        rows.iter().map(of).collect::<Vec<_>>(),
        [
            ("a.rs".into(), None, Some(failed.into())),
            ("a.rs".into(), None, Some("denied with a reply".into())),
        ]
    );
    super::opened(cx);
    let [long, short] = ["tools-note-0", "tools-note-1"].map(|n| cx.debug_bounds(n).expect(n));
    let row = cx.debug_bounds("tools-row-0").expect("the row");
    assert!(
        row.left() < long.left() && long.right() < row.right(),
        "{long:?} in {row:?}"
    );
    assert_eq!(long.size.height, short.size.height, "cut, on one line");
}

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
    let of = |r: &crate::popups::PanelRow| {
        let (target, note) = (r.target.clone(), r.note.clone());
        (target, r.counts, note, r.uses.clone())
    };
    assert_eq!(
        rows.iter().map(of).collect::<Vec<_>>(),
        [
            ("a.rs".into(), None, Some("denied".into()), vec![0]),
            ("b.rs".into(), Some((1, 1)), None, vec![1]),
            ("a.rs".into(), Some((1, 1)), None, vec![2]),
        ]
    );
    for (row, call) in [("tools-row-0", "t0"), ("tools-row-2", "t2")] {
        click_on(cx, row);
        assert_eq!(opened(&sent(&wb, cx)), [Some(call)], "{row}");
    }
}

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
    draw(cx);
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

fn cut_off(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Camera {
    let r = rect_of(wb, cx, 1);
    let rail = chrome::canvas_rect(0., 0.).x;
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.pan.x = rail + 10. - r.x * t.camera.zoom;
    });
    draw(cx);
    wb.read_with(cx, |t, _| t.camera)
}

#[gpui::test]
fn the_view_glides_back_when_the_last_left_popup_shuts(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    ran(&wb, cx, &reads());
    let before = cut_off(&wb, cx);
    let camera = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera);
    cx.simulate_keystrokes("a");
    let same = |a: Camera, b: Camera| {
        (a.pan.x - b.pan.x).abs() < 0.01 && (a.pan.y, a.zoom) == (b.pan.y, b.zoom)
    };
    let slid = camera(cx);
    assert!(slid.pan.x > before.pan.x, "the view made room");
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
    cx.run_until_parked();
    assert!(same(camera(cx), slid));
    wb.update_in(cx, super::super::Workbench::close_btw);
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
