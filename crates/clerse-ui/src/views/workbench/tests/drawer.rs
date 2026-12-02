use super::*;

/// Redraw, so `debug_bounds` reflects what the last click changed.
fn drawn(cx: &mut VisualTestContext, sel: &'static str) -> bool {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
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
            parent_id: None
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

#[gpui::test]
fn the_drawers_disabled_rows_do_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    open_drawer(cx);
    sent(&wb, cx);
    // Image and File (rows 2, 3) open the file picker since P3-fix; only Note is left.
    click_on(cx, "add-row-1");
    assert!(sent(&wb, cx).is_empty(), "Note sends nothing");
    assert!(wb.read_with(cx, |t, _| t.add_open), "Note keeps it open");
}

/// V010 §4: the drawer's Progress row (live since G2; it was disabled, rewritten out of
/// `the_drawers_disabled_rows_do_nothing`) makes the chat's one progress tab; its own items
/// tick by click.
#[gpui::test]
fn the_progress_row_makes_the_chats_progress_tab_and_items_tick(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    open_drawer(cx);
    sent(&wb, cx);
    click_on(cx, "add-row-4");
    let calls = sent(&wb, cx);
    let Some(Call::ViewCreate { tabs, .. }) = calls.first() else {
        panic!("{calls:?}")
    };
    assert_eq!(tabs[0].kind, clerse_protocol::ViewKind::Progress);
    let mut tab = tabs[0].clone();
    tab.text = Some("- [ ] write docs\n".into());
    view_answer(&wb, cx, a_view(3, vec![tab]));
    click_on(cx, "own-step-0");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 3, tabs: Some(t), .. }]
            if t[0].text.as_deref() == Some("- [x] write docs\n")),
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
