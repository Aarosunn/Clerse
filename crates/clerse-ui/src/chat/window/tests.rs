use super::*;
use crate::chat::pane::WindowKind;

#[test]
fn messages_keep_a_centred_reading_column_and_full_screen_gives_it_80_percent() {
    // UX page `.cwin:not(.empty) .cwin-msgs`: padding max(30px, (100% - 680px) / 2).
    let c = reading_column(1000., false);
    assert_eq!((c.left, c.column, c.right), (160., 680., 160.), "centred");
    // Narrow: 30 px on the left; the right margin keeps room for the margin icons.
    let n = reading_column(480., false);
    assert_eq!((n.left, n.right), (30., ICON_LANE));
    assert_eq!(n.column, 480. - 30. - ICON_LANE);
    // Full screen (`.cwin.maxed`): 80% of the body at any width, and the composer's text with it.
    for w in [1000., 2000., 4000.] {
        let e = reading_column(w, true);
        assert_eq!((e.left, e.column, e.right), (w * 0.1, w * 0.8, w * 0.1));
        assert_eq!(full_composer_width(w), w * 0.8 + 32.);
    }
    // Zoomed far in the composer still keeps 16 px sides.
    assert_eq!(full_composer_width(300.), 268.);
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
        ))
    }
}

/// Verify B v1: a long path is cut at its start, so its file name shows (which letters:
/// `path_text`'s test); a short one sits left as before. It is not drawn past its room, where
/// the first letter was cut in two.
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
    let whole = bounds_of_a_path_with_room(cx);
    assert!(text.size.width < whole, "it is cut");
    assert_eq!(text.origin.x, clip.origin.x);
    assert!(
        (f32::from(text.right()) - f32::from(clip.right())).abs() < 1.,
        "all the room is its: {text:?} in {clip:?}"
    );
    let (text, clip) = bounds("a.txt", cx);
    assert_eq!(
        text.origin.x, clip.origin.x,
        "a short one sits left: {text:?} {clip:?}"
    );
}

/// How wide the path of [`a_long_tool_target_keeps_its_end`] is.
fn bounds_of_a_path_with_room(cx: &mut gpui::TestAppContext) -> gpui::Pixels {
    let path = "/tmp/clerse-fixture-proj/some/deeper/folder/tree/note.txt";
    let (_, cx) = cx.add_window_view(|_, _| Row(path, 1200.));
    cx.run_until_parked();
    cx.debug_bounds("tool-target").unwrap().size.width
}

/// What is no path is cut at its end, whatever tool it is of, and the note after a long path
/// keeps some words, with an ellipsis.
#[gpui::test]
fn only_a_path_is_cut_at_its_start(cx: &mut gpui::TestAppContext) {
    let mut row = |lead: &'static str, target: &'static str, note: &'static str| {
        let (_, cx) = cx.add_window_view(|_, _| Line([lead, target, "", note], 460.));
        cx.run_until_parked();
        let mut of = |name| cx.debug_bounds(name).unwrap();
        (of("tool-target"), of("tool-target-box"), of("tool-note"))
    };
    let command = "cargo nextest run -p clerse-ui --no-fail-fast composer";
    for lead in ["$", "Bash", "Search", "WebFetch"] {
        let (text, room, _) = row(lead, command, "3.2s");
        assert_eq!(text.origin.x, room.origin.x, "{lead}");
        assert!(text.right() <= room.right(), "{lead}");
    }
    let path = "/tmp/clerse-fixture-proj/some/deeper/folder/tree/note.txt";
    let long = "did not apply · String to replace not found in file.";
    let (_, _, note) = row("Edit", path, long);
    assert!(note.size.width >= px(16. * 12. * 0.6 - 1.), "{note:?}");
}

/// UX page `.ta`: a command that does not fit is cut at its end (with an ellipsis), so it still
/// says what it runs.
#[gpui::test]
fn a_long_command_keeps_its_start(cx: &mut gpui::TestAppContext) {
    let mut bounds = |target: &'static str| {
        let (_, cx) = cx.add_window_view(|_, _| Line(["$", target, "", "3.2s"], 460.));
        cx.run_until_parked();
        (
            cx.debug_bounds("tool-target").unwrap(),
            cx.debug_bounds("tool-target-box").unwrap(),
        )
    };
    let long = "cd crates/clerse-ui && cargo nextest run -p clerse-ui --no-fail-fast composer";
    let (text, room) = bounds(long);
    // Its box is what the ellipsis is measured against: no wider than the room.
    assert_eq!(text.origin.x, room.origin.x, "{text:?} {room:?}");
    assert!(text.right() <= room.right(), "{text:?} {room:?}");
    let (short, room) = bounds("ls");
    assert_eq!(short.origin.x, room.origin.x);
    assert!(short.size.width < px(30.), "{short:?}");
}

/// A line `.1` px wide with these four texts and, on it, an "also edited" of 150 px.
struct Line([&'static str; 4], f32);

impl gpui::Render for Line {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let warn = div().flex_none().w(px(150.)).h(px(10.));
        div()
            .w(px(self.1))
            .flex()
            .flex_col()
            .child(ui::tool_row_warned(
                13.,
                None,
                self.0,
                None,
                ui::ToolMark::Done,
                Some(warn.into_any_element()),
            ))
    }
}

/// UX page `.tsum`: "Edited 2 files +24 \u{2212}8", and the time at the end of the line.
#[gpui::test]
fn a_summary_lines_counts_stand_after_its_words(cx: &mut gpui::TestAppContext) {
    let texts = ["Edited 2 files", "", "+24 \u{2212}8", "3.1s"];
    let (_, cx) = cx.add_window_view(|_, _| Line(texts, 520.));
    cx.run_until_parked();
    let counts = cx.debug_bounds("tool-counts").unwrap();
    let time = cx.debug_bounds("tool-note").unwrap();
    assert!(counts.right() < px(260.), "in the left half: {counts:?}");
    assert!(time.left() > px(400.), "at the end: {time:?}");
}

/// UX page `.trow .tm`: a narrow line cuts the path, never the counts at its end.
#[gpui::test]
fn a_narrow_line_keeps_its_counts(cx: &mut gpui::TestAppContext) {
    let path = "/tmp/some/deeper/folder/probe.txt";
    let command = "cargo test -p clerse-daemon permissions";
    for (lead, target, note, narrow) in [
        ("Write", path, "+12 \u{2212}3", 300.),
        // The line has 150 px of "also edited" as well.
        ("$", command, "2 failed, 10 passed \u{b7}  12.3s", 460.),
    ] {
        let mut width = |w: f32| {
            let (_, cx) = cx.add_window_view(|_, _| Line([lead, target, "", note], w));
            cx.run_until_parked();
            cx.debug_bounds("tool-note").unwrap().size.width
        };
        let whole = width(900.);
        assert!(whole > px(40.));
        assert_eq!(width(narrow), whole, "{note}");
    }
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
    let thread = |items: Vec<Item>| Body::Thread {
        items: items.into(),
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let (old, new) = (thread(vec![]), thread(vec![Item::user(vec![])]));
    assert!(sent(&old, &new));
    let reply = Item::reply(Vec::<crate::canvas::scene::Block>::new(), vec![], false);
    let answered = thread(vec![Item::user(vec![]), reply]);
    assert!(sent(&old, &answered), "its reply came with it");
    assert!(!sent(&new, &answered), "only its reply came");
    assert!(!sent(&new, &new), "nothing new");
    assert!(!sent(&new, &old));
}

/// The first message brings the composer down from the middle; each one after it is answered by
/// the small push, also in a chat that began empty.
#[test]
fn each_send_after_the_first_pushes_the_composer() {
    let thread = |items: Vec<Item>| Body::Thread {
        items: items.into(),
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let base = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
    let win = |n: usize| Win {
        body: thread(vec![Item::user(vec![]); n]),
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..base.clone()
    };
    let mut t = ThreadWindow::new(win(0), Default::default(), Rc::new(|_, _, _| {}));
    assert_eq!(t.sends, (0, None));
    t.swap_win(&win(1));
    assert_eq!(t.sends, (1, Some(SendMove::Glide)));
    t.win = Rc::new(win(1));
    t.swap_win(&win(2));
    assert_eq!(t.sends, (2, Some(SendMove::Recoil)));
}

#[test]
fn a_new_permission_card_refollows() {
    let thread = |items: Vec<Item>| Body::Thread {
        items: items.into(),
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let card = Item::Permission(crate::canvas::scene::PermissionCard {
        request_id: String::new(),
        active: true,
        title: String::new(),
        command: String::new(),
        whole: false,
        seconds_left: Some(0),
        options: vec![],
        files: Default::default(),
        open: false,
        details: vec![],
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
    // The next one to answer comes in the place of the last.
    let Item::Permission(mut next) = card else {
        unreachable!()
    };
    next.seconds_left = Some(9);
    apply(&mut t, vec![Item::Permission(next.clone())]);
    assert!(!t.follow_tail, "the clock ran on");
    next.command = "ls".into();
    apply(&mut t, vec![Item::Permission(next)]);
    assert!(t.follow_tail && t.first_card() == Some(0));
    t.user_scrolled(px(0.));
    assert_eq!(t.first_card(), None, "the user scrolls it");
}

/// A reply that runs a tool between two pieces of text is one turn streaming
/// throughout; the text after the tool does not re-follow a user who scrolled up.
#[test]
fn text_after_a_tool_does_not_refollow() {
    let thread = |items: Vec<Item>| Body::Thread {
        items: items.into(),
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let said = || Item::reply(Vec::<crate::canvas::scene::Block>::new(), vec![], true);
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
    apply(&mut t, vec![you.clone(), said(), Item::ToolsFolded(vec![])]);
    apply(&mut t, vec![you, said(), Item::ToolsFolded(vec![]), said()]);
    assert!(!t.follow_tail, "the user scrolled up mid-turn: stay there");
}

#[test]
fn the_message_buttons_outlast_the_pointer_until_their_timer_runs_out() {
    let mut h = HoverHold::default();
    use HoverPart::{Buttons, Message};
    let (m3, m5): (RowId, RowId) = ((3, 1, 0), (5, 0, 0));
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
    let thread = |items: Vec<Item>| Body::Thread {
        items: items.into(),
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let base = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
    let win = |items| Win {
        body: thread(items),
        pane: Some(WindowKind::Chat),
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
    // It opened empty, so both messages arrived while it was open.
    t.refresh_rows();
    assert!(!t.rows.ids().is_empty());
    t.settled = Some(Default::default());
    assert!(apply(&mut t, vec![]), "the change is drawn");
    let shown = |t: &ThreadWindow| match &t.win.body {
        Body::Thread { items, .. } => items.len(),
        _ => 0,
    };
    if clerse_theme::motion::disabled() {
        assert_eq!((shown(&t), t.cleared.is_some()), (0, true));
        return;
    }
    assert_eq!(shown(&t), 2, "the messages stay while they fade");
    let arrived = |t: &ThreadWindow| {
        let ids = t.rows.ids().iter();
        ids.filter(|k| !t.settled.as_ref().unwrap().contains(k))
            .count()
    };
    assert_eq!(arrived(&t), 0, "no message plays its arrival again");
    assert!(t.cleared.is_none(), "the composer waits for them");
    // A newer thread arriving meanwhile is what shows after.
    apply(&mut t, vec![Item::user(vec![])]);
    assert_eq!(shown(&t), 2);
    t.end_hold();
    assert_eq!(shown(&t), 1);
    assert!(t.hold.is_none());
}

/// During a /clear the window still draws the old thread, so its clicks that name
/// an item index are dropped (the workbench would read them against the new, empty thread);
/// the hold ends on its timer from the state change alone, without any draw.
#[gpui::test]
fn input_during_a_clear_hold_is_dropped_and_the_hold_ends_without_a_draw(
    cx: &mut gpui::TestAppContext,
) {
    clerse_theme::motion::force_on(); // without motion nothing is held
    let thread = |items: Vec<Item>| Body::Thread {
        items: items.into(),
        composer: Composer::Compact {
            placeholder: String::new(),
        },
    };
    let base = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
    let win = move |items| Win {
        body: thread(items),
        ..base.clone()
    };
    let got: Rc<RefCell<Vec<WinEvent>>> = Default::default();
    let log = got.clone();
    let first = win(vec![Item::user(vec![]), Item::user(vec![])]);
    // An empty window only lends a `Window` to the click handler; the chat is never drawn.
    let (_, cx) = cx.add_window_view(|_, _| gpui::EmptyView);
    let t = cx.new(|_| {
        ThreadWindow::new(
            first,
            Default::default(),
            Rc::new(move |e, _, _| log.borrow_mut().push(e)),
        )
    });
    let cleared = win(vec![]);
    let id = cleared.id;
    t.update(cx, |t, cx| {
        let v = WinView {
            win: &cleared,
            anchored: vec![],
            stack_back: vec![],
            closed: vec![],
            expanded: None,
            tile: false,
            staged: false,
        };
        t.apply(v, false, None);
        t.arm_hold(cx);
        assert!(t.in_hold(), "a /clear holds the old thread");
    });
    let on = t.read_with(cx, |t, _| t.on_event.clone());
    let click = |cx: &mut gpui::VisualTestContext, e: WinEvent| cx.update(|w, cx| on(e, w, cx));
    click(cx, WinEvent::Copy(id, 1));
    click(cx, WinEvent::Select(id));
    assert_eq!(
        *got.borrow(),
        vec![WinEvent::Select(id)],
        "the copy of a message no longer there is dropped; selecting goes through"
    );
    // The hold's timer was started by the state change: no draw is needed to end it.
    cx.executor()
        .advance_clock(hold::length(hold::Change::Clear, 2) + std::time::Duration::from_millis(50));
    cx.run_until_parked();
    t.read_with(cx, |t, _| {
        assert!(!t.in_hold(), "the hold ended on time");
        assert!(
            matches!(&t.win.body, Body::Thread { items, .. } if items.is_empty()),
            "the new thread shows"
        );
    });
    click(cx, WinEvent::Copy(id, 0));
    assert_eq!(
        got.borrow().len(),
        2,
        "after the hold, item clicks go through again"
    );
}

/// What a window told the workbench, and the window drawn alone in a 900 x 900 app window.
type Told = Rc<RefCell<Vec<WinEvent>>>;

fn draw_alone(
    win: Win,
    cx: &mut gpui::TestAppContext,
) -> (Told, Entity<ThreadWindow>, &mut gpui::VisualTestContext) {
    let told: Told = Default::default();
    let log = told.clone();
    let (t, cx) = cx.add_window_view(|_, _| {
        ThreadWindow::new(
            win,
            Default::default(),
            Rc::new(move |e, _, _| log.borrow_mut().push(e)),
        )
    });
    cx.simulate_resize(gpui::size(px(900.), px(900.)));
    cx.run_until_parked();
    (told, t, cx)
}

/// A drawn element by a selector made at run time.
fn found(cx: &mut gpui::VisualTestContext, sel: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(sel.into_boxed_str()))
}

/// A thread of one message of yours and its reply, as window 1.
fn one_turn(kind: WindowKind) -> Win {
    let mut windows = crate::fixtures::load("canvas-1")
        .unwrap()
        .windows
        .into_iter();
    let mut w = windows.find(|w| w.id == 1).unwrap();
    let Body::Thread { items, .. } = &mut w.body else {
        panic!("window 1 is a chat");
    };
    items.truncate(2);
    assert!(matches!(
        items[..],
        [Item::User { .. }, Item::Assistant { .. }]
    ));
    w.pane = Some(kind);
    w
}

/// The kinds differ in these and nothing else that a click can reach: the buttons under a message
/// of yours, the mark of a picked message, what the arrows do.
#[gpui::test]
fn the_kinds_differ_only_where_the_page_says(cx: &mut gpui::TestAppContext) {
    use clerse_theme::components::MessageMark::{Bar, Outline};
    let outlines = (Some(Outline), Some(Outline));
    let cases = [
        (WindowKind::Chat, (Some(Bar), None), [true; 4]),
        (WindowKind::Branch, outlines, [true; 4]),
        (WindowKind::Agent, outlines, [false, false, true, false]),
    ];
    for (kind, marks, buttons) in cases {
        let (told, t, cx) = draw_alone(one_turn(kind), cx);
        t.update(cx, |t, _| {
            let mut at = |i| {
                t.cursor = Some(i);
                t.mark(i)
            };
            assert_eq!((at(0), at(1)), marks, "{kind:?}");
            t.cursor = None;
        });
        let mine = found(cx, "msg-1-0".into()).expect("your message is drawn");
        cx.simulate_mouse_move(mine.center(), None, gpui::Modifiers::default());
        cx.run_until_parked();
        let drawn =
            ["retry", "edit", "copy", "branch"].map(|b| found(cx, format!("{b}-1-0")).is_some());
        assert_eq!(drawn, buttons, "{kind:?}");
        let reply = found(cx, "reply-1-1".into()).expect("the reply is drawn");
        cx.simulate_mouse_move(reply.center(), None, gpui::Modifiers::default());
        cx.run_until_parked();
        let drawn = ["rcopy", "rhide", "redit"].map(|b| found(cx, format!("{b}-1-1")).is_some());
        assert_eq!(drawn, [true; 3], "{kind:?}");
        let arrows = cx
            .debug_bounds("win-max-frame-1")
            .expect("the arrows are drawn");
        told.borrow_mut().clear();
        cx.simulate_click(arrows.center(), gpui::Modifiers::default());
        let want = if kind == WindowKind::Chat {
            WinEvent::Expand(1)
        } else {
            WinEvent::Focus(1)
        };
        assert!(
            told.borrow().contains(&want),
            "{:?} {kind:?} {arrows:?}",
            told.borrow()
        );
    }
}

/// An agent's text box is there but takes no click; a chat's does.
#[gpui::test]
fn only_a_window_you_type_in_has_live_composer_controls(cx: &mut gpui::TestAppContext) {
    for (kind, live) in [(WindowKind::Chat, true), (WindowKind::Agent, false)] {
        let (_, _, cx) = draw_alone(one_turn(kind), cx);
        assert_eq!(
            found(cx, "composer-attach".into()).is_some(),
            live,
            "{kind:?}"
        );
    }
}

/// A shell is lines of output from edge to edge: no text box, no mark after them.
#[gpui::test]
fn a_shell_is_lines_of_output_and_nothing_else(cx: &mut gpui::TestAppContext) {
    let mut shell = (crate::fixtures::load("canvas-panes")
        .unwrap()
        .windows
        .into_iter())
    .find(|w| w.pane == Some(WindowKind::Shell))
    .unwrap();
    // More than the window shows, so the scroll range tells their height.
    let lines = 60;
    shell.body = Body::Thread {
        items: (0..lines)
            .map(|n| Item::Output {
                n,
                line: format!("line {n}").into(),
            })
            .collect(),
        composer: Composer::Absent,
    };
    let (_, t, cx) = draw_alone(shell, cx);
    assert!(found(cx, "composer-attach".into()).is_none());
    t.update(cx, |t, _| {
        assert_eq!(t.rows.ids().len() as u64, lines);
        assert!(matches!(t.work, crate::chat::work::Work::Still));
        // One plain line each, and the padding: nothing between or after them.
        let line = clerse_theme::tokens::CODE_SIZE * clerse_theme::tokens::CODE_LINE;
        let want = 2. * SHELL_PAD_Y + lines as f32 * line;
        let drawn =
            f32::from(t.scroll.max_offset().height) + f32::from(t.scroll.bounds().size.height);
        assert!((drawn - want).abs() < 1., "{drawn} {want}");
    });
}

/// A request card alone, `1` wide.
struct Ask(crate::canvas::scene::PermissionCard, f32, Rc<Cell<bool>>);

impl gpui::Render for Ask {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let clicked = self.2.clone();
        let on_more = Rc::new(move |_: &mut gpui::Window, _: &mut gpui::App| clicked.set(true));
        let preview = crate::chat::items::perm_preview(&self.0, "0", on_more);
        gpui::div()
            .w(gpui::px(self.1))
            .child(clerse_theme::components::permission_card_with_soon(
                &self.0.title,
                &self.0.command,
                "",
                false,
                vec![],
                preview,
            ))
    }
}

/// An "always" says how far it reaches where a line of the card has room for that, else its tooltip does.
/// A tip of its own is there at any width.
#[gpui::test]
fn an_always_is_short_on_a_narrow_card_and_whole_in_its_tooltip(cx: &mut gpui::TestAppContext) {
    use crate::canvas::scene::{PermOption, PermissionCard};
    let label = "always allow mcp__docs__search in this project";
    let mut drawn = |w: f32, own: Option<&str>| {
        let mut win = one_turn(WindowKind::Chat);
        win.rect.w = w;
        let Body::Thread { items, .. } = &mut win.body else {
            panic!("a chat");
        };
        let always = PermOption {
            key: "a".into(),
            label: label.into(),
            short: Some("always allow mcp__docs__search".into()),
            tip: own.map(String::from),
            primary: false,
            picked: None,
        };
        items.push(Item::Permission(PermissionCard {
            request_id: "r".into(),
            title: "Claude wants to use mcp__docs__search".into(),
            command: "{}".into(),
            active: true,
            whole: false,
            seconds_left: Some(41),
            options: vec![always],
            files: Default::default(),
            open: false,
            details: vec![],
        }));
        let (_, _, cx) = draw_alone(win, cx);
        let button = found(cx, "decide-1-2-a".into()).expect("the button");
        cx.simulate_mouse_move(button.center(), None, gpui::Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        let tip = found(cx, format!("text-tip: {}", own.unwrap_or(label))).is_some();
        (f32::from(button.size.width), tip)
    };
    let (narrow, tip) = drawn(390., None);
    assert!(tip, "the tooltip has the whole");
    let (wide, tip) = drawn(860., None);
    assert!(!tip, "the button has it");
    for width in [390., 860.] {
        assert!(drawn(width, Some("any command")).1, "{width}");
    }
    assert!(narrow < wide, "{narrow} {wide}");
}

/// However long a command is, and without a place to break it, all of it is in the card.
#[gpui::test]
fn a_whole_command_takes_the_rows_it_needs(cx: &mut gpui::TestAppContext) {
    let height = |cx: &mut gpui::TestAppContext, command: String| {
        let card = crate::canvas::scene::PermissionCard {
            request_id: String::new(),
            active: true,
            title: "Codex wants to run".into(),
            command,
            whole: true,
            seconds_left: Some(0),
            options: vec![],
            files: Default::default(),
            open: false,
            details: vec![],
        };
        let (_, cx) = cx.add_window_view(|_, _| Ask(card, 420., Rc::default()));
        cx.run_until_parked();
        let card = cx.debug_bounds("perm-card").expect("the card");
        let whole = cx.debug_bounds("perm-whole").expect("the command");
        assert!(whole.left() > card.left() && whole.right() < card.right());
        assert!(whole.top() > card.top() && whole.bottom() < card.bottom());
        whole.size.height
    };
    let row = height(cx, "ls".into());
    // 420 px hold no more than 60 characters of 12.5 px, whose advance is 0.6 em.
    assert!(height(cx, "x".repeat(600)) > row * 5.);
    assert!(height(cx, "a\nb\nc\nd\ne\nf\ng\nh".into()) > row * 4.);
}

/// Every line of what an allow covers is drawn, the long ones on as many rows as they need.
#[gpui::test]
fn the_card_draws_every_detail_and_every_file(cx: &mut gpui::TestAppContext) {
    let file = |path: &str| crate::canvas::scene::AskFile {
        path: path.into(),
        change: None,
        added: 0,
        removed: 0,
        rows: vec![],
    };
    let card = crate::canvas::scene::PermissionCard {
        request_id: String::new(),
        active: true,
        title: "Codex wants to edit".into(),
        command: "2 files".into(),
        whole: false,
        seconds_left: Some(0),
        options: vec![],
        open: false,
        files: vec![file("a.rs"), file(&"a long folder/".repeat(12))].into(),
        details: vec!["short".into(), "opens a folder for writing ".repeat(12)],
    };
    let (_, cx) = cx.add_window_view(|_, _| Ask(card, 420., Rc::default()));
    cx.run_until_parked();
    let short = cx.debug_bounds("perm-detail-0").expect("first detail");
    let long = cx.debug_bounds("perm-detail-1").expect("second detail");
    assert!(
        long.size.height > short.size.height * 3.,
        "it wraps: {long:?}"
    );
    let (a, b) = (
        cx.debug_bounds("perm-file-0").expect("first file"),
        cx.debug_bounds("perm-file-1").expect("second file"),
    );
    assert!(a.top() >= long.bottom() && b.top() >= a.bottom());
    assert!(b.size.height > a.size.height * 2., "its whole path: {b:?}");
}

/// A line of a change is never cut off at the card's edge, and a click opens the rows left out.
#[gpui::test]
fn the_card_shows_every_line_of_a_change(cx: &mut gpui::TestAppContext) {
    use crate::canvas::scene::{AskFile, DiffKind, DiffLine, PermissionCard};
    let draw = |cx: &mut gpui::TestAppContext, lines: Vec<String>, open| {
        let row = |(i, text)| DiffLine {
            number: i as u32 + 1,
            new_number: None,
            text,
            kind: DiffKind::Added,
        };
        let file = AskFile {
            path: "a.rs".into(),
            change: None,
            added: lines.len(),
            removed: 0,
            rows: lines.into_iter().enumerate().map(row).collect(),
        };
        let card = PermissionCard {
            request_id: String::new(),
            active: true,
            title: "Codex wants to edit".into(),
            command: "1 file".into(),
            whole: false,
            seconds_left: Some(0),
            options: vec![],
            files: [file].into(),
            open,
            details: vec![],
        };
        let clicked = Rc::<Cell<bool>>::default();
        let (_, cx) = cx.add_window_view(|_, _| Ask(card, 420., clicked.clone()));
        cx.run_until_parked();
        let height = cx
            .debug_bounds("perm-file-0")
            .expect("the file")
            .size
            .height;
        let more = cx.debug_bounds("ask-more-0-0");
        if let Some(more) = more {
            cx.simulate_click(more.center(), gpui::Modifiers::default());
        }
        (height, more.is_some(), clicked.get())
    };
    let one = draw(cx, vec!["a".into()], false);
    assert!(!one.1, "nothing is left out");
    // Behind 300 spaces, and in one word without a place to break it.
    let far = draw(cx, vec![format!("a{}b();", " ".repeat(300))], false);
    let word = draw(cx, vec!["x".repeat(300)], false);
    assert!(
        far.0 > one.0 * 2. && word.0 > one.0 * 2.,
        "{far:?} {word:?}"
    );
    let many = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
    let nine = draw(cx, many(9), false);
    let cut = draw(cx, many(40), false);
    assert!(!nine.1 && cut.1 && cut.2, "a click on the rest is told");
    let open = draw(cx, many(40), true);
    assert!(!open.1 && open.0 > nine.0 * 3., "{open:?} after {nine:?}");
}

/// Rows of every kind: short, wrapped, with tabs, with letters of other fonts, empty, a gap.
fn rows_of_all_kinds() -> Vec<clerse_theme::components::DiffLine> {
    use clerse_theme::components::{CodeRun, DiffKind as K, diff_line};
    let texts = [
        "let a = 1;".into(),
        String::new(),
        "a_long_name(with, arguments) + and::a(path) ".repeat(9),
        "\tif tabs {".into(),
        "\t\tand then(some(more, tabs)); ".repeat(5),
        format!(
            "// H\u{e4}user \u{2192} \u{6771}\u{4eac} {}",
            "\u{6771}\u{4eac}\u{90fd} ".repeat(40)
        ),
        "x".repeat(400),
        format!("{}y", " ".repeat(120)),
    ];
    let kinds = [K::Context, K::Removed, K::Added, K::Added];
    let row = |i: usize| {
        if i % 13 == 12 {
            return diff_line(0, "\u{22ef} 12 unchanged lines", K::Gap);
        }
        let text = &texts[i % texts.len()];
        let mut line = diff_line(i as u32 + 1, text.clone(), kinds[i % 5 % 4]);
        line.runs = vec![CodeRun::new(text.clone(), 0xffffff)];
        line
    };
    (0..80).map(row).collect()
}

/// Makes a column's rows: all of them (`true`), or an element that builds those that show.
type Rows = Box<dyn Fn(bool) -> Vec<gpui::AnyElement>>;

/// A column that is scrolled, begun between two pixels and with a banner of odd height.
struct Column {
    rows: Rows,
    all: bool,
    width: f32,
    scroll: gpui::ScrollHandle,
}

impl gpui::Render for Column {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let banner = div().flex_none().h(px(21.3));
        let content = div()
            .id("column")
            .w(px(self.width))
            .h(px(300.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .child(banner)
            .child(div().flex().flex_col().children((self.rows)(self.all)));
        div().pl(px(7.3)).pt(px(5.6)).child(content)
    }
}

/// Where the tinted rows of `scene` start and end, from above.
fn row_ends(scene: &[String]) -> Vec<(f32, f32)> {
    let ends = |line: &String| {
        let (place, look) = line.split_once(" seen ")?;
        look.contains(" quad ").then_some(())?;
        let mut numbers = place.split([' ', 'x']).map(|n| n.parse::<f32>().unwrap());
        let (top, height) = (numbers.nth(1)?, numbers.nth(1)?);
        Some((top, top + height))
    };
    let mut rows: Vec<_> = scene.iter().filter_map(ends).collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows
}

/// Rows that are not built take exactly the room they have when they are, and those that show are
/// painted on the same pixels: in every kind of column, at widths that wrap them in different
/// places, wherever it is scrolled.
#[gpui::test]
fn rows_out_of_view_take_their_own_room(cx: &mut gpui::TestAppContext) {
    use clerse_theme::components as ui;
    fn rows<S: ui::RowSource>(make: impl Fn() -> ui::LongRows<S> + 'static) -> Rows {
        Box::new(move |all| match all {
            true => make().into_rows(),
            false => vec![make().into_any_element()],
        })
    }
    let kinds: [fn() -> Rows; 5] = [
        || rows(|| ui::diff_split("rows", rows_of_all_kinds())),
        || rows(|| ui::diff_stacked("rows", rows_of_all_kinds())),
        || rows(|| ui::preview_rows("rows", rows_of_all_kinds())),
        || rows(|| ui::output_rows("rows", rows_of_all_kinds())),
        || rows(|| ui::code_rows("rows", 1, rows_of_all_kinds())),
    ];
    let mut touching = 0;
    for (kind, make) in kinds.iter().enumerate() {
        for (width, rem) in [(233., 16.), (420., 11.52), (777.7, 17.3)] {
            // The scroll range, and what is painted that far down.
            let mut draw = |all: bool, down: &[f32]| {
                let scroll = gpui::ScrollHandle::new();
                let column = Column {
                    rows: make(),
                    all,
                    width,
                    scroll: scroll.clone(),
                };
                let (_, cx) = cx.add_window_view(|window, _| {
                    window.set_rem_size(px(rem));
                    column
                });
                let drawn = down.iter().map(|down| {
                    scroll.set_offset(gpui::point(px(0.), px(-down)));
                    cx.update(|window, _| window.refresh());
                    cx.run_until_parked();
                    cx.scene()
                });
                let drawn: Vec<_> = drawn.collect();
                (f32::from(scroll.max_offset().height), drawn)
            };
            let end = draw(true, &[0.]).0 - 2.;
            let down = [0., 333., 1000.5, end];
            let ((all, whole), (shown, part)) = (draw(true, &down), draw(false, &down));
            let of = format!("kind {kind}, {width} px, rem {rem}");
            assert!((all - shown).abs() <= 1., "{of}: {all} {shown}");
            assert_eq!(whole, part, "{of}");
            // The preview's rows touch: no tint lies on the next, no card shows between two.
            if kind == 2 {
                for scene in &part {
                    let ends = row_ends(scene);
                    for row in ends.windows(2) {
                        let apart = row[1].0 - row[0].1;
                        assert!(apart == 0. || apart > 10., "{of}: {row:?}");
                        touching += usize::from(apart == 0.);
                    }
                }
            }
            // The diffs tint rows and gaps, so there is something to compare.
            assert!(kind > 2 || whole.iter().any(|s| !s.is_empty()), "{of}");
        }
    }
    assert!(touching > 20, "{touching} rows that touch");
}

/// The quiet lines in the narrowest chat window: what does not fit goes on below, inside its row.
#[gpui::test]
fn quiet_lines_wrap_in_a_narrow_window(cx: &mut gpui::TestAppContext) {
    use clerse_theme::components as ui;
    use gpui::{IntoElement as _, ParentElement as _, Styled as _, point, size};
    let cx = cx.add_empty_window();
    let mut drawn = |w: f32| {
        cx.draw(point(px(0.), px(0.)), size(px(w), px(600.)), |_, _| {
            let line = "now on Work account of the Berlin team \u{b7} 128 older messages left out";
            let cue = [
                crate::chat::BYPASS_OFF_CUE,
                crate::chat::CACHE_RESET_CUE,
                crate::chat::NO_BYPASS_CUE,
            ];
            gpui::div()
                .w(px(w))
                .flex()
                .flex_col()
                .child(ui::account_line(1., line))
                .child(ui::composer_cue(cue.join(" \u{b7} ")))
                .child(ui::failed_row(13., line, None))
                .into_any_element()
        });
        ["account-line-words", "composer-cache-cue", "failed-why"]
            .map(|s| cx.debug_bounds(s).expect(s))
    };
    let wide = drawn(2000.);
    for (narrow, wide) in drawn(330.).into_iter().zip(wide) {
        assert!(narrow.size.height > wide.size.height * 1.9, "{narrow:?}");
        assert!(
            narrow.left() >= px(0.) && narrow.right() <= px(330.),
            "{narrow:?}"
        );
    }
}

/// Drawn at `w` px: `el`, and where the parts `names` came to stand.
fn drawn_at<const N: usize>(
    cx: &mut gpui::VisualTestContext,
    w: f32,
    names: [&'static str; N],
    el: impl FnOnce() -> gpui::AnyElement,
) -> [gpui::Bounds<Pixels>; N] {
    use gpui::{IntoElement as _, ParentElement as _, Styled as _, point, size};
    cx.draw(point(px(0.), px(0.)), size(px(w), px(600.)), |_, _| {
        gpui::div().w(px(w)).flex().child(el()).into_any_element()
    });
    names.map(|s| cx.debug_bounds(s).expect(s))
}

/// Each line you wrote is a line of the bubble, which is as wide as the longest; the guess of its
/// height before it is laid out counts them too.
#[gpui::test]
fn a_message_of_yours_keeps_its_line_breaks(cx: &mut gpui::TestAppContext) {
    use clerse_theme::components as ui;
    use gpui::{InteractiveElement as _, IntoElement as _};
    let cx = cx.add_empty_window();
    let mut bubble = |text: &str| {
        let said = crate::markdown::written(text);
        let [b] = drawn_at(cx, 800., ["said"], || {
            let md = ui::markdown(&said, 15.).line(clerse_theme::tokens::BUBBLE_LINE);
            (ui::bubble_fit(md, 15., None).debug_selector(|| "said".into())).into_any_element()
        });
        (b, text_rows(&Item::user(said), 40))
    };
    let (one, guess_one) = bubble("a longer line");
    let (four, guess_four) = bubble("a longer line\n    b\n\nd");
    let line = 15. * clerse_theme::tokens::BUBBLE_LINE;
    let more = f32::from(four.size.height - one.size.height);
    assert!(
        (more - 3. * line).abs() < 2.,
        "{more} for 3 lines of {line}"
    );
    assert_eq!(four.size.width, one.size.width);
    assert_eq!((guess_one, guess_four), (1, 4));
}

/// What a saved edit does is said inside the form, however narrow the window is.
#[gpui::test]
fn the_note_of_an_edit_stays_in_its_form(cx: &mut gpui::TestAppContext) {
    use clerse_theme::components as ui;
    use gpui::{IntoElement, ParentElement as _, Styled as _};
    struct Form(f32);
    impl gpui::Render for Form {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let field = gpui::div().into_any_element();
            let end = std::rc::Rc::new(|_, _: &mut _, _: &mut _| {});
            let form = ui::message_edit_form_mode(field, 15., ui::EditMode::Ask, end);
            gpui::div().w(px(self.0)).flex().child(form)
        }
    }
    let (form, cx) = cx.add_window_view(|_, _| Form(0.));
    for w in [240., 330., 700.] {
        form.update(cx, |f, cx| {
            f.0 = w;
            cx.notify();
        });
        cx.run_until_parked();
        let [form, note, cancel] =
            ["edit-form", "edit-note", "edit-cancel"].map(|s| cx.debug_bounds(s).expect(s));
        let place = format!("{w}: {note:?} in {form:?}, {cancel:?}");
        assert!(note.left() >= form.left() + px(12.), "{place}");
        assert!(note.right() <= cancel.left(), "{place}");
        assert!(note.bottom() <= form.bottom(), "{place}");
    }
}
