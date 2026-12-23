use super::*;

/// Redraw, so `debug_bounds` reflects what the last click changed.
fn drawn(cx: &mut VisualTestContext, sel: &'static str) -> bool {
    draw(cx);
    cx.debug_bounds(sel).is_some()
}

fn open_drawer(cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    click_on(cx, "rail-New");
}

#[gpui::test]
fn the_rail_plus_opens_the_add_drawer_not_add_workspace(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    assert!(!wb.read_with(cx, |t, _| t.add_open));
    click_on(cx, "rail-New");
    assert!(
        cx.debug_bounds("add-drawer").is_some(),
        "the drawer is open"
    );
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode
        != Mode::AddProject));
    // The same button again closes it (the click lands on the backdrop).
    click_on(cx, "rail-New");
    assert!(!wb.read_with(cx, |t, _| t.add_open));
}

#[gpui::test]
fn the_drawers_chat_row_makes_a_root_branch(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    open_drawer(cx);
    sent(&wb, cx);
    click_on(cx, "add-row-0");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::BranchCreate {
            project_id: 1,
            parent_id: None,
            message_id: None,
            options: Default::default(),
        }]
    );
    assert!(!wb.read_with(cx, |t, _| t.add_open), "picking closes it");
}

#[gpui::test]
fn opening_the_drawer_while_typing_leaves_insert(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode),
        Mode::Insert
    );
    open_drawer(cx);
    assert!(wb.read_with(cx, |t, _| t.add_open));
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode),
        Mode::Normal
    );
}

#[test]
fn the_add_menu_rows_are_the_ux_pages_chat_and_view() {
    let labels: Vec<_> = ADD_ROWS.iter().map(|r| (r.label, r.disabled)).collect();
    assert_eq!(labels, [("Chat", false), ("View", false)]);
}

/// The chat's section as drawn last.
fn section_of(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> clerse_protocol::SectionLayout {
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        l.sections
            .iter()
            .find(|s| s.layout.root == 1)
            .unwrap()
            .layout
            .clone()
    })
}

/// V7 (UX `C.addView("view")`): View opens an empty Views window in the selected chat's
/// section, and a second one as a tab beside it (one undo step each).
#[gpui::test]
fn each_view_row_opens_one_more_empty_views_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    open_drawer(cx);
    sent(&wb, cx);
    click_on(cx, "add-row-1");
    let calls = sent(&wb, cx);
    assert!(matches!(&calls[..], [Call::CanvasSet { .. }]), "{calls:?}");
    assert!(!wb.read_with(cx, |t, _| t.add_open), "picking closes it");
    assert!(drawn(cx, "views-win"), "the empty window shows");
    assert!(section_of(&wb, cx).windows[0].empty);
    open_drawer(cx);
    click_on(cx, "add-row-1");
    let two = section_of(&wb, cx);
    assert_eq!(two.windows.iter().filter(|w| w.empty).count(), 2);
    assert_eq!(two.stacks[0].tabs, [1, 2], "a tab in the window used last");
    assert_eq!(two.stacks[0].shown, 2);
    assert!(drawn(cx, "views-tab-1") && drawn(cx, "views-tab-2"));
    wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    let calls = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert!(
        matches!(&calls[..], [Call::CanvasSet { layout, .. }] if layout.sections[0].windows.iter().all(|w| !w.empty)),
        "undo shuts it: {calls:?}"
    );
}

/// V4 (UX `vpmenu`): the Views window's + menu makes a View of the chosen type in this chat,
/// linked to it; it tiles into the window, and a new note takes the keyboard.
#[gpui::test]
fn the_views_window_plus_makes_a_linked_note_that_tiles_in_and_takes_the_keys(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    open_drawer(cx);
    click_on(cx, "add-row-1");
    sent(&wb, cx);
    click_on(cx, "views-win-add");
    click_on(cx, "popover-row-0");
    let calls = sent(&wb, cx);
    let Some(
        made @ Call::ViewCreate {
            linked_id: Some(1),
            node_id: Some(2),
            item,
            ..
        },
    ) = calls.first()
    else {
        panic!("{calls:?}")
    };
    assert_eq!(item.kind, clerse_protocol::ViewKind::Note);
    assert!(
        wb.read_with(cx, |t, _| t.views_menu.is_none()),
        "the menu shuts"
    );
    view_made(&wb, cx, made, a_view(3, item.clone()));
    // It tiles: the View gets no place, the section keeps it in its window.
    let calls = sent(&wb, cx);
    let kept = |c: &Call| matches!(c, Call::CanvasSet { layout, .. } if layout.sections[0].windows[0].cards == [3]);
    assert!(calls.iter().all(kept), "{calls:?}");
    let win = wb.read_with(cx, |t, _| {
        let s = t
            .scene
            .sections
            .iter()
            .find_map(|s| s.tiled.as_ref()?.views.first().cloned());
        s.unwrap()
    });
    let r = rect_of(&wb, cx, crate::viewer::view_win(3));
    assert_eq!(
        (win.label(), r),
        (
            "Views \u{b7} 1".into(),
            crate::viewer::panel::room(win.frame)
        )
    );
    assert!(
        cx.update(|w, app| wb.read(app).note_focused(w, app)),
        "the new note has the keys"
    );
}

/// The open + list of a Views window has the keys, as every list: Esc closes it, and no other does a
/// thing.
#[gpui::test]
fn esc_closes_the_list_of_a_views_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    open_drawer(cx);
    click_on(cx, "add-row-1");
    // Typing before: the list takes the keys all the same.
    cx.simulate_keystrokes("enter");
    click_on(cx, "views-win-add");
    sent(&wb, cx);
    let open = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| (t.views_menu.is_some(), t.renaming.is_some()))
    };
    cx.simulate_keystrokes("e");
    assert_eq!(open(cx), (true, false));
    cx.simulate_keystrokes("escape");
    assert_eq!(open(cx), (false, false));
    assert!(sent(&wb, cx).is_empty());
}

/// Ask the selected chat for its one progress card, as `tool_click` does for a `TodoWrite` row.
fn add_progress(t: &mut Workbench, cx: &mut gpui::Context<Workbench>) {
    let l = t.live_mut().expect("live");
    let node = l.model.live_selected().expect("a selected chat");
    let (calls, view) = crate::viewer::open_progress(&l.model, node);
    l.ui.view_sel = view.or(l.ui.view_sel);
    l.send_all(calls);
    l.dirty = true;
    cx.notify();
}

/// A chat's progress card (its drawer row went in C2a; C25u reaches it from the chat)
/// makes the chat's one progress card; its own items tick by click.
#[gpui::test]
fn the_progress_card_is_made_for_the_chat_and_its_items_tick_by_click(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    sent(&wb, cx);
    wb.update(cx, add_progress);
    let calls = sent(&wb, cx);
    let Some(Call::ViewCreate { item, .. }) = calls.first() else {
        panic!("{calls:?}")
    };
    assert_eq!(item.kind, clerse_protocol::ViewKind::Progress);
    let mut item = item.clone();
    item.text = Some("- [ ] write docs\n".into());
    view_answer(&wb, cx, a_view(3, item));
    click_on(cx, "own-step-0");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 3, item: Some(i), .. }]
            if i.text.as_deref() == Some("- [x] write docs\n")),
        "{calls:?}"
    );
}

/// C25u: typing a step + Enter in the progress card's inline input adds it, keeps focus, ignores
/// blank Enter, and clicking the added item ticks it.
#[gpui::test]
fn typing_a_step_in_the_progress_card_adds_it_keeps_focus_and_clicking_ticks(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    sent(&wb, cx);
    wb.update(cx, add_progress);
    let calls = sent(&wb, cx);
    let Some(Call::ViewCreate { item, .. }) = calls.first() else {
        panic!("{calls:?}")
    };
    view_answer(&wb, cx, a_view(3, item.clone()));
    click_on(cx, "progress-step-input");
    cx.simulate_input("ship it");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let [
        Call::ViewUpdate {
            view_id: 3,
            item: Some(t1),
            ..
        },
    ] = &calls[..]
    else {
        panic!("expected ViewUpdate after Enter: {calls:?}")
    };
    assert_eq!(t1.text.as_deref(), Some("- [ ] ship it\n"));
    view_answer(&wb, cx, a_view(3, t1.clone()));
    // Blank Enter does nothing and keeps focus.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(sent(&wb, cx).is_empty(), "blank Enter sends nothing");
    // Input kept focus: typing another step + Enter adds it without re-clicking.
    cx.simulate_input("second");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let [
        Call::ViewUpdate {
            view_id: 3,
            item: Some(t2),
            ..
        },
    ] = &calls[..]
    else {
        panic!("input should keep focus for next step: {calls:?}")
    };
    assert_eq!(t2.text.as_deref(), Some("- [ ] ship it\n- [ ] second\n"));
    view_answer(&wb, cx, a_view(3, t2.clone()));
    // Clicking the first own item ticks it.
    click_on(cx, "own-step-0");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 3, item: Some(i), .. }]
            if i.text.as_deref() == Some("- [x] ship it\n- [ ] second\n")),
        "{calls:?}"
    );
}

#[gpui::test]
fn esc_or_a_click_outside_closes_the_drawer(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    open_drawer(cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!wb.read_with(cx, |t, _| t.add_open), "esc closes it");
    open_drawer(cx);
    sent(&wb, cx);
    assert!(wb.read_with(cx, |t, _| t.add_open), "reopened");
    assert!(drawn(cx, "add-drawer"));
    click(cx, point(px(1300.), px(100.)));
    assert!(
        !wb.read_with(cx, |t, _| t.add_open),
        "a click outside closes it"
    );
    assert!(sent(&wb, cx).is_empty());
}

/// V7 (UX `rlExt`): the drawer extends from the rail; closed, it slides back in for 0.18 s
/// (drawn, not clickable), then it is gone. (gpui's test `debug_bounds` keeps selectors from
/// earlier frames, so "gone" is read from the workbench.)
#[gpui::test]
fn the_closed_drawer_slides_back_and_then_is_gone(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let state = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| (t.add_open, t.add_leaving));
    open_drawer(cx);
    assert!(drawn(cx, "add-drawer"));
    cx.simulate_keystrokes("escape");
    assert_eq!(state(cx), (false, true));
    assert!(drawn(cx, "add-drawer-out"), "it slides back in");
    // Its rows answer nothing while it leaves.
    sent(&wb, cx);
    let row = cx
        .debug_bounds("add-row-0")
        .expect("its rows are still drawn")
        .center();
    cx.simulate_click(row, Modifiers::default());
    assert!(
        !matches!(&sent(&wb, cx)[..], [Call::BranchCreate { .. }]),
        "the Chat row does nothing"
    );
    assert_eq!(state(cx), (false, true));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(
            clerse_theme::motion::DRAWER_OUT_MS + 10,
        ));
    cx.run_until_parked();
    assert_eq!(state(cx), (false, false), "then it is gone");
    // Opening again while it leaves brings the full drawer back at once.
    open_drawer(cx);
    cx.simulate_keystrokes("escape");
    open_drawer(cx);
    assert_eq!(state(cx), (true, false));
    assert_eq!(
        (
            clerse_theme::motion::DRAWER_IN.ms,
            clerse_theme::motion::DRAWER_OUT_MS
        ),
        (280, 180)
    );
}
