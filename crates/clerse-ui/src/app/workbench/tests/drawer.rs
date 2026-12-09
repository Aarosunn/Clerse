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

#[test]
fn the_add_menu_rows_are_the_artifacts_chat_note_image_file() {
    let labels: Vec<_> = ADD_ROWS.iter().map(|r| (r.label, r.disabled)).collect();
    assert_eq!(
        labels,
        [
            ("Chat", false),
            ("Note", false),
            ("Image", false),
            ("File", false)
        ]
    );
}

/// The Note row (artifact `addView("note")`): an empty note in a View that is not linked, at
/// the screen centre (saved as a placement once the daemon made it), and the drawer closes.
#[gpui::test]
fn the_note_row_makes_an_unlinked_empty_note_view_on_screen(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    open_drawer(cx);
    sent(&wb, cx);
    click_on(cx, "add-row-1");
    let calls = sent(&wb, cx);
    let Some(Call::ViewCreate {
        linked_id: None,
        tabs,
        ..
    }) = calls.first()
    else {
        panic!("{calls:?}")
    };
    assert_eq!(tabs[0].kind, clerse_protocol::ViewKind::Note);
    assert!(!wb.read_with(cx, |t, _| t.add_open), "picking closes it");
    view_answer(&wb, cx, a_view(3, tabs.clone()));
    let calls = sent(&wb, cx);
    assert!(matches!(&calls[..], [Call::CanvasSet { .. }]), "{calls:?}");
    let (r, cam) = (
        rect_of(&wb, cx, crate::viewer::view_win(3)),
        wb.read_with(cx, |t, _| t.camera),
    );
    let c = chrome::canvas_rect(1600., 1000.);
    let (sx, sy) = (cam.pan.x + r.x * cam.zoom, cam.pan.y + r.y * cam.zoom);
    assert!(
        sx >= c.x
            && sy >= c.y
            && sx + r.w * cam.zoom <= c.x + c.w
            && sy + r.h * cam.zoom <= c.y + c.h,
        "on screen: {r:?}"
    );
}

/// R-A9: a new empty note that comes in before the saved canvas loaded takes the keyboard at
/// once, and its spot is saved once `canvas.get` answers.
#[gpui::test]
fn a_new_note_before_the_canvas_loaded_is_focused_and_placed_later(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        l.model.layout = None;
    });
    open_drawer(cx);
    sent(&wb, cx);
    click_on(cx, "add-row-1");
    let calls = sent(&wb, cx);
    let Some(Call::ViewCreate { tabs, .. }) = calls.first() else {
        panic!("{calls:?}")
    };
    view_answer(&wb, cx, a_view(3, tabs.clone()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(sent(&wb, cx).is_empty(), "no save before canvas.get");
    assert!(
        cx.update(|w, app| wb.read(app).note_focused(w, app)),
        "the new note has the keys"
    );
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let get = Call::CanvasGet { project_id: 1 };
        let layout = clerse_protocol::CanvasLayout::default();
        l.model.on_response(&get, Ok(json!(layout)));
        l.dirty = true;
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    assert!(matches!(&calls[..], [Call::CanvasSet { .. }]), "{calls:?}");
}

/// V010 §4: a chat's progress tab (its drawer row went in C2a; C25u reaches it from the chat)
/// makes the chat's one progress tab; its own items tick by click.
#[gpui::test]
fn the_progress_tab_is_made_for_the_chat_and_its_items_tick_by_click(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    sent(&wb, cx);
    wb.update(cx, |t, cx| t.add_progress(cx));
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

/// C25u: typing a step + Enter in the Progress tab's inline input adds it, keeps focus, ignores
/// blank Enter, and clicking the added item ticks it.
#[gpui::test]
fn typing_a_step_in_the_progress_tab_adds_it_keeps_focus_and_clicking_ticks(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
    sent(&wb, cx);
    wb.update(cx, |t, cx| t.add_progress(cx));
    let calls = sent(&wb, cx);
    let Some(Call::ViewCreate { tabs, .. }) = calls.first() else {
        panic!("{calls:?}")
    };
    view_answer(&wb, cx, a_view(3, tabs.clone()));
    click_on(cx, "progress-step-input");
    cx.simulate_input("ship it");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let calls = sent(&wb, cx);
    let [
        Call::ViewUpdate {
            view_id: 3,
            tabs: Some(t1),
            ..
        },
    ] = &calls[..]
    else {
        panic!("expected ViewUpdate after Enter: {calls:?}")
    };
    assert_eq!(t1[0].text.as_deref(), Some("- [ ] ship it\n"));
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
            tabs: Some(t2),
            ..
        },
    ] = &calls[..]
    else {
        panic!("input should keep focus for next step: {calls:?}")
    };
    assert_eq!(t2[0].text.as_deref(), Some("- [ ] ship it\n- [ ] second\n"));
    view_answer(&wb, cx, a_view(3, t2.clone()));
    // Clicking the first own item ticks it.
    click_on(cx, "own-step-0");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ViewUpdate { view_id: 3, tabs: Some(t), .. }]
            if t[0].text.as_deref() == Some("- [x] ship it\n- [ ] second\n")),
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
