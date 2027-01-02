use super::*;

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
            repos: None,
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
    let calls = sent(&wb, cx);
    let kept = |c: &Call| matches!(c, Call::CanvasSet { layout, .. } if layout.sections[0].windows[0].cards == [clerse_protocol::Card::View(3)]);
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

#[gpui::test]
fn esc_closes_the_list_of_a_views_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    open_drawer(cx);
    click_on(cx, "add-row-1");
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

fn add_progress(t: &mut Workbench, cx: &mut gpui::Context<Workbench>) {
    let l = t.live_mut().expect("live");
    let node = l.model.live_selected().expect("a selected chat");
    let (calls, view) = crate::viewer::open_progress(&l.model, node);
    l.ui.view_sel = view.or(l.ui.view_sel);
    l.send_all(calls);
    l.dirty = true;
    cx.notify();
}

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
    sent(&wb, cx);
    click_on(cx, "own-step-0");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 3, item: Some(i), .. }]
            if i.text.as_deref() == Some("- [x] write docs\n")),
        "{calls:?}"
    );
}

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
    sent(&wb, cx);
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
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(sent(&wb, cx).is_empty(), "blank Enter sends nothing");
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

#[gpui::test]
fn the_closed_drawer_slides_back_and_then_is_gone(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let state = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| (t.add_open, t.add_leaving));
    open_drawer(cx);
    assert!(drawn(cx, "add-drawer"));
    cx.simulate_keystrokes("escape");
    assert_eq!(state(cx), (false, true));
    assert!(drawn(cx, "add-drawer-out"), "it slides back in");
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
            clerse_theme::motion::DRAWER_OUT.ms + 10,
        ));
    cx.run_until_parked();
    assert_eq!(state(cx), (false, false), "then it is gone");
    open_drawer(cx);
    cx.simulate_keystrokes("escape");
    open_drawer(cx);
    assert_eq!(state(cx), (true, false));
    assert_eq!(
        (
            clerse_theme::motion::DRAWER_IN.ms,
            clerse_theme::motion::DRAWER_OUT.ms
        ),
        (280, 180)
    );
}
