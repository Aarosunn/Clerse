//! A chat folded in place to its head and a strip (UX page `.cwin.min`, `bMin`).
use super::requests::set_guard_clock;
use super::views_windows::open_with_branch_card;
use super::*;
use clerse_theme::tokens::{FOLD_STRIP, TAB_SELECTED, TILE_TAB};

/// Every window's place, and whether it is folded.
fn places(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(WinId, Rect, bool)> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter();
        w.map(|w| (w.id, w.rect, w.folded)).collect()
    })
}

fn folded(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    places(wb, cx).iter().any(|w| w.0 == 1 && w.2)
}

/// `open` with chat 1 folded in place.
fn fold(open: &[(WinId, Rect, bool)]) -> Vec<(WinId, Rect, bool)> {
    let mut want = open.to_vec();
    let chat = want.iter_mut().find(|w| w.0 == 1).unwrap();
    (chat.1.h, chat.2) = (TILE_TAB + FOLD_STRIP, true);
    want
}

#[gpui::test]
fn the_dash_folds_a_chat_in_place_and_the_square_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_branch_card(cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(1), w, cx));
    let open = places(&wb, cx);
    assert!(open.len() > 2, "a branch and Views beside it: {open:?}");
    sent(&wb, cx);
    click_on(cx, "win-min-frame-1");
    assert_eq!(places(&wb, cx), fold(&open), "only the chat's height");
    wb.read_with(cx, |t, _| assert_eq!(t.scene.selected, Some(1)));
    click_on(cx, "win-min-frame-1");
    assert_eq!(places(&wb, cx), open);
    assert!(sent(&wb, cx).is_empty(), "nothing for the daemon");
}

/// Alone in its section its head is the high tab, and the section closes round what is left (UX page
/// `fitSection`, every frame).
#[gpui::test]
fn the_section_of_a_folded_chat_alone_closes_round_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let section = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.scene.sections[0].rect);
    let (open, round) = (rect_of(&wb, cx, 1), section(cx));
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Park(1), w, cx));
    draw(cx);
    let h = TAB_SELECTED + FOLD_STRIP;
    assert_eq!(rect_of(&wb, cx, 1), Rect { h, ..open });
    let gone = open.h - h;
    let want = Rect {
        h: round.h - gone,
        ..round
    };
    assert_eq!(section(cx), want);
}

/// As on the page: the fold is no step of its own, and a restart finds the chat open where it was.
#[gpui::test]
fn undo_leaves_a_fold_and_a_restart_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with_branch_card(cx);
    let open = places(&wb, cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Park(1), w, cx));
    assert_eq!(places(&wb, cx), fold(&open));
    cx.simulate_keystrokes("u");
    assert!(folded(&wb, cx), "u took back something else, or nothing");
    // What the daemon has of it.
    let mut m = live_model();
    wb.read_with(cx, |t, _| {
        let was = &t.live_ref().unwrap().model;
        (m.nodes, m.views) = (was.nodes.clone(), was.views.clone());
        m.layout = was.layout.clone();
    });
    let (again, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    // (Its width is the new app window's: this section was never arranged.)
    let chat = |w: &[(WinId, Rect, bool)]| {
        let (_, r, folded) = *w.iter().find(|w| w.0 == 1).unwrap();
        (r.x, r.y, r.h, folded)
    };
    assert_eq!(chat(&places(&again, cx)), chat(&open));
}

#[gpui::test]
fn what_needs_the_inside_of_a_folded_chat_opens_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let park = |cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Park(1), w, cx));
        assert!(folded(&wb, cx));
    };
    park(cx);
    cx.simulate_keystrokes("a");
    assert!(!folded(&wb, cx), "the Views list hangs from it");
    park(cx);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert!(l.model.left_popup.is_none(), "folding shut the list");
    });
    cx.simulate_keystrokes("i");
    assert!(!folded(&wb, cx), "the text box is in it");
    park(cx);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert_eq!(l.model.mode, Mode::Normal, "the box gave the keys back");
    });
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    assert!(!folded(&wb, cx), "full screen");
}

/// A request is answered only once it is seen.
#[gpui::test]
fn a_key_does_not_answer_a_request_that_a_fold_hides(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    set_guard_clock(&wb, cx, -3600);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Park(1), w, cx));
    incoming(&wb, cx, request("r1", 1));
    set_guard_clock(&wb, cx, 10);
    assert!(folded(&wb, cx));
    sent(&wb, cx);
    cx.simulate_keystrokes("y");
    assert!(!folded(&wb, cx), "the key shows the card");
    assert!(responses(&sent(&wb, cx)).is_empty());
    set_guard_clock(&wb, cx, 20);
    cx.simulate_keystrokes("y");
    assert_eq!(
        responses(&sent(&wb, cx)),
        vec![("r1".to_string(), Decision::Allow)]
    );
}
