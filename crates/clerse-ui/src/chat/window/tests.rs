use super::*;

#[test]
fn item_keys_survive_folding_tool_lines() {
    let reply = || Item::Assistant {
        blocks: Default::default(),
        attachments: vec![],
        streaming: false,
    };
    let tool = || Item::ToolsFolded(2);
    let open = vec![Item::user(vec![]), tool(), reply(), tool()];
    let folded = vec![Item::user(vec![]), reply(), tool()];
    let a = item_keys(&open, &[Some(1), Some(1), Some(1), Some(1)]);
    let b = item_keys(&folded, &[Some(1), Some(1), Some(1)]);
    assert_eq!(a[2], b[1], "the reply keeps its key");
    assert_eq!(a[0], b[0]);
    // Without node ids (fixtures) each index is its own key.
    let c = item_keys(&open, &[]);
    assert_eq!(c.iter().collect::<HashSet<_>>().len(), 4);
}

#[test]
fn full_screen_text_widens_to_a_centred_1000_px_column_and_the_composer_to_1032() {
    // A full-screen chat on the 1600 x 1000 output: 1980 px wide at 80%.
    let e = expanded_column(1980.);
    assert_eq!((e.left, e.column), (490., 1000.), "centred");
    // The card (column + the 41 px icon lane) ends inside the right padding.
    assert_eq!(e.left + e.column + 41. + e.right, 1980.);
    assert_eq!(expanded_composer(1980.), 1032.);
    // Narrow: 30 px margin on the left, the lane and 18 px on the right, as any selected window.
    let n = expanded_column(800.);
    assert_eq!((n.left, n.right), (30., 18.));
    assert_eq!(n.column, 800. - 30. - 41. - 18.);
    // The composer keeps 16 px sides (artifact `min(calc(100% - 32px), 1032px)`).
    assert_eq!(expanded_composer(800.), 768.);
}

#[test]
fn a_chat_follows_only_within_forty_px_of_the_end() {
    let (max, slack) = (px(1000.), px(FOLLOW_SLACK));
    assert!(near_end(px(-1000.), max, slack), "at the end");
    assert!(near_end(px(-961.), max, slack), "39 px up still follows");
    assert!(near_end(px(-960.), max, slack), "40 px up is the edge");
    assert!(!near_end(px(-959.), max, slack), "41 px up stops following");
    assert!(!near_end(px(0.), max, slack), "at the top");
    assert!(
        near_end(px(0.), px(0.), slack),
        "nothing to scroll: still following"
    );
}

/// One tool row in a column of the given width (520 px: room for a short target beside the
/// long note).
struct Row(&'static str, f32);

impl gpui::Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().w(px(self.1)).flex().flex_col().child(ui::tool_row(
            13.,
            true,
            [
                "Write",
                self.0,
                "did not apply · User denied in Clerse 0.0s",
            ],
            None,
            ui::ToolMark::Failed,
            0,
        ))
    }
}

/// Verify B v1: a long path is cut at its start, so its file name shows; a short one sits
/// left as before.
#[gpui::test]
fn a_long_tool_target_keeps_its_end(cx: &mut gpui::TestAppContext) {
    let bounds = |target: &'static str, cx: &mut gpui::TestAppContext| {
        let (_, cx) = cx.add_window_view(|_, _| Row(target, 520.));
        cx.run_until_parked();
        (
            cx.debug_bounds("tool-target").unwrap(),
            cx.debug_bounds("tool-target-box").unwrap(),
        )
    };
    // Longer than the row even after the note gave way (it shrinks first).
    let (text, clip) = bounds(
        "/tmp/clerse-fixture-proj/some/deeper/folder/tree/note.txt",
        cx,
    );
    assert!(text.origin.x < clip.origin.x, "the start is cut");
    assert!(
        (f32::from(text.right()) - f32::from(clip.right())).abs() < 1.,
        "the end shows: {text:?} in {clip:?}"
    );
    let (text, clip) = bounds("a.txt", cx);
    assert_eq!(
        text.origin.x, clip.origin.x,
        "a short one sits left: {text:?} {clip:?}"
    );
}

/// W verify4 12: in a narrow window the long status text gives way first; the path keeps its
/// room ("Write proj/note.txt", not "Write txt").
#[gpui::test]
fn a_long_tool_status_shrinks_before_the_path(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Row("proj/note.txt", 360.));
    cx.run_until_parked();
    let text = cx.debug_bounds("tool-target").unwrap();
    let clip = cx.debug_bounds("tool-target-box").unwrap();
    assert_eq!(
        text.origin.x, clip.origin.x,
        "the whole path shows: {text:?} {clip:?}"
    );
    assert!(clip.size.width >= text.size.width, "{text:?} in {clip:?}");
}

#[test]
fn sending_a_message_refollows() {
    let thread = |items| Body::Thread {
        items,
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let (old, new) = (thread(vec![]), thread(vec![Item::user(vec![])]));
    assert!(sent(&old, &new));
    assert!(!sent(&new, &new), "nothing new");
    assert!(!sent(&new, &old));
}

#[test]
fn a_new_permission_card_refollows() {
    let thread = |items| Body::Thread {
        items,
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let card = Item::Permission(crate::canvas::scene::PermissionCard {
        title: String::new(),
        command: String::new(),
        seconds_left: 0,
        options: vec![],
        preview: vec![],
        preview_more: 0,
    });
    let base = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
    let win = |items| Win {
        body: thread(items),
        ..base.clone()
    };
    let mut t = ThreadWindow::new(win(vec![]), Default::default(), Rc::new(|_, _, _| {}));
    t.follow_tail = false;
    let apply = |t: &mut ThreadWindow, items| {
        let w = win(items);
        let v = WinView {
            win: &w,
            anchored: vec![],
            stack_back: vec![],
            closed: vec![],
            expanded: None,
            tile: false,
            staged: false,
        };
        t.apply(v, false, None);
    };
    apply(&mut t, vec![card.clone()]);
    assert!(t.follow_tail, "a card arrived");
    t.follow_tail = false;
    apply(&mut t, vec![card.clone(), Item::Stopped(None)]);
    assert!(!t.follow_tail, "no new card");
}

/// Review 5: a reply that runs a tool between two pieces of text is one turn streaming
/// throughout; the text after the tool does not re-follow a user who scrolled up.
#[test]
fn text_after_a_tool_does_not_refollow() {
    let thread = |items| Body::Thread {
        items,
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let said = || Item::Assistant {
        blocks: Default::default(),
        attachments: vec![],
        streaming: true,
    };
    let base = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
    let win = |items| Win {
        body: thread(items),
        ..base.clone()
    };
    let mut t = ThreadWindow::new(win(vec![]), Default::default(), Rc::new(|_, _, _| {}));
    let apply = |t: &mut ThreadWindow, items| {
        let w = win(items);
        let v = WinView {
            win: &w,
            anchored: vec![],
            stack_back: vec![],
            closed: vec![],
            expanded: None,
            tile: false,
            staged: false,
        };
        t.apply(v, false, None);
    };
    let you = Item::user(vec![]);
    apply(&mut t, vec![you.clone(), said()]);
    assert!(t.follow_tail, "the turn started");
    t.follow_tail = false;
    // A tool runs after the first words, then more words come.
    apply(&mut t, vec![you.clone(), said(), Item::ToolsFolded(1)]);
    apply(&mut t, vec![you, said(), Item::ToolsFolded(1), said()]);
    assert!(!t.follow_tail, "the user scrolled up mid-turn: stay there");
}

#[test]
fn the_message_buttons_outlast_the_pointer_until_their_timer_runs_out() {
    let mut h = HoverHold::default();
    use HoverPart::{Buttons, Message};
    let (m3, m5): (ItemKey, ItemKey) = ((3, 1, 0), (5, 0, 0));
    assert!(
        h.enter(m3, Message),
        "the pointer on message 3 shows its buttons"
    );
    let t = h.leave(m3, Message).unwrap();
    // Back on the message (or onto its buttons) before the timer: the old timer does nothing.
    assert!(!h.enter(m3, Message));
    assert!(!h.expire(t));
    assert_eq!(h.shown(), Some(m3));
    // Left for good: the timer hides them.
    let t = h.leave(m3, Message).unwrap();
    assert!(h.expire(t));
    assert_eq!(h.shown(), None);
    // They fade out for a moment first; coming back cuts the fade short.
    assert_eq!(h.leaving(), Some(m3));
    assert!(h.end_leave(m3) && h.leaving().is_none());
    assert!(!h.end_leave(m3));
    // Another message takes over at once; clearing (an edit opened) hides at once.
    h.enter(m3, Message);
    assert!(h.enter(m5, Message));
    assert_eq!(h.shown(), Some(m5));
    let t = h.leave(m5, Message).unwrap();
    h.clear();
    assert!(!h.expire(t) && h.shown().is_none());
    // One motion from the message onto its buttons, or onto another message, told in the order
    // "entered, left": the pointer is still on something, so nothing hides.
    h.enter(m3, Message);
    assert!(!h.enter(m3, Buttons));
    assert_eq!(h.leave(m3, Message), None);
    assert!(h.enter(m5, Message));
    assert_eq!(h.leave(m3, Buttons), None);
    assert_eq!(h.shown(), Some(m5));
    let t = h.leave(m5, Message).unwrap();
    assert!(h.expire(t), "off everything: the timer hides them");
    // The message leaves the thread under the pointer (a retry): nothing tells that it was left.
    h.enter(m3, Buttons);
    h.retain(&[m3, m5]);
    assert_eq!(h.shown(), Some(m3));
    h.retain(&[m5]);
    assert_eq!(h.shown(), None);
}

#[test]
fn a_dimmed_window_all_but_vanishes_only_in_the_focus_stage() {
    let mut win = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
    win.dimmed = true;
    let mut t = ThreadWindow::new(win, Default::default(), Rc::new(|_, _, _| {}));
    assert_eq!(t.rest_opacity(), 0.55, "a chat held by its tab");
    t.staged = true;
    assert_eq!(t.rest_opacity(), 0.18, "outside the focused window");
    Rc::make_mut(&mut t.win).dimmed = false;
    assert_eq!(t.rest_opacity(), 1., "the focused window");
}

/// UX page: a started chat's composer is 16 px in from each side and at most 712 px; a new
/// chat's card at most 540 px, 28 px in from each side.
#[test]
fn the_composer_is_712_wide_at_most_and_a_new_chats_card_540() {
    assert_eq!(composer_width(777.), 712.);
    assert_eq!(composer_width(500.), 468.);
    assert_eq!(empty_composer_width(777.), 540.);
    assert_eq!(empty_composer_width(400.), 344.);
}

/// `/clear` fades the messages out before the empty chat shows (page `clearSoft`): the window
/// keeps drawing them while that plays and then takes the newest thread it was handed. With
/// motion off it shows the empty chat at once.
#[test]
fn a_clear_holds_the_old_thread_until_its_fade_has_played() {
    let thread = |items| Body::Thread {
        items,
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let base = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
    let win = |items| Win {
        body: thread(items),
        ..base.clone()
    };
    let mut t = ThreadWindow::new(
        win(vec![Item::user(vec![]), Item::user(vec![])]),
        Default::default(),
        Rc::new(|_, _, _| {}),
    );
    let apply = |t: &mut ThreadWindow, items| {
        let w = win(items);
        let v = WinView {
            win: &w,
            anchored: vec![],
            stack_back: vec![],
            closed: vec![],
            expanded: None,
            tile: false,
            staged: false,
        };
        t.apply(v, false, None)
    };
    assert!(apply(&mut t, vec![]), "the change is drawn");
    let shown = |t: &ThreadWindow| match &t.win.body {
        Body::Thread { items, .. } => items.len(),
        _ => 0,
    };
    if clerse_theme::motion::disabled() {
        assert_eq!((shown(&t), t.clear_glide), (0, 1));
        return;
    }
    assert_eq!(shown(&t), 2, "the messages stay while they fade");
    assert_eq!(t.clear_glide, 0, "the composer waits for them");
    // A newer thread arriving meanwhile is what shows after.
    apply(&mut t, vec![Item::user(vec![])]);
    assert_eq!(shown(&t), 2);
    t.end_hold();
    assert_eq!(shown(&t), 1);
    assert!(t.hold.is_none());
}
