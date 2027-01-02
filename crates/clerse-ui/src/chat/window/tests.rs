use super::*;
use crate::chat::pane::WindowKind;
use clerse_theme::components::CommandPlace;

#[test]
fn messages_keep_a_centred_reading_column_and_full_screen_gives_it_80_percent() {
    let c = reading_column(1000., false);
    assert_eq!((c.side, c.column), (160., 680.), "centred");
    let n = reading_column(480., false);
    assert_eq!((n.side, n.column), (30., 420.), "30 on both sides");
    let new = reading_column(860., false);
    assert_eq!((new.side, new.column), (90., 680.), "a new chat");
    for w in [480., 1000., 2000., 4000.] {
        let e = reading_column(w, true);
        assert_eq!((e.side, e.column), (w * 0.1, w * 0.8));
        assert_eq!(full_composer_width(w), w * 0.8 + 32.);
    }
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

struct Row(&'static str, f32);

impl gpui::Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .w(px(self.1))
            .flex()
            .flex_col()
            .child(ui::tool_row_warned(
                (13., ui::AgentLook::Claude),
                Some(TEXT_HINT),
                ui::ToolText {
                    lead: "Write",
                    rest: self.0,
                    counts: "",
                    note: "did not apply · User denied in Clerse 0.0s",
                    command: None,
                },
                None,
                ui::ToolMark::Failed,
                None,
            ))
    }
}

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

fn bounds_of_a_path_with_room(cx: &mut gpui::TestAppContext) -> gpui::Pixels {
    let path = "/tmp/clerse-fixture-proj/some/deeper/folder/tree/note.txt";
    let (_, cx) = cx.add_window_view(|_, _| Row(path, 1200.));
    cx.run_until_parked();
    cx.debug_bounds("tool-target").unwrap().size.width
}

#[gpui::test]
fn only_a_path_is_cut_at_its_start(cx: &mut gpui::TestAppContext) {
    let mut row = |lead: &'static str, target: &'static str, note: &'static str| {
        let (_, cx) = cx.add_window_view(|_, _| {
            Line(
                ui::ToolText {
                    lead,
                    rest: target,
                    counts: "",
                    note,
                    command: None,
                },
                460.,
            )
        });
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

#[gpui::test]
fn a_long_command_keeps_its_start(cx: &mut gpui::TestAppContext) {
    let mut bounds = |target: &'static str| {
        let (_, cx) = cx.add_window_view(|_, _| {
            Line(
                ui::ToolText {
                    lead: "$",
                    rest: target,
                    counts: "",
                    note: "3.2s",
                    command: None,
                },
                460.,
            )
        });
        cx.run_until_parked();
        (
            cx.debug_bounds("tool-target").unwrap(),
            cx.debug_bounds("tool-target-box").unwrap(),
        )
    };
    let long = "cd crates/clerse-ui && cargo nextest run -p clerse-ui --no-fail-fast composer";
    let (text, room) = bounds(long);
    assert_eq!(text.origin.x, room.origin.x, "{text:?} {room:?}");
    assert!(text.right() <= room.right(), "{text:?} {room:?}");
    let (short, room) = bounds("ls");
    assert_eq!(short.origin.x, room.origin.x);
    assert!(short.size.width < px(30.), "{short:?}");
}

struct Pressed(Rc<Cell<u32>>);

impl gpui::Render for Pressed {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        use clerse_theme::components::KeepsPress;
        let presses = self.0.clone();
        let inner = div()
            .debug_selector(|| "kept-press".into())
            .size(px(40.))
            .keeps_press();
        div()
            .size(px(200.))
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, _| {
                presses.set(presses.get() + 1);
            })
            .child(inner)
    }
}

#[gpui::test]
fn a_press_on_what_keeps_it_does_not_reach_the_window_under_it(cx: &mut gpui::TestAppContext) {
    let presses = Rc::new(Cell::new(0));
    let (_, cx) = cx.add_window_view(|_, _| Pressed(presses.clone()));
    cx.run_until_parked();
    let at = cx.debug_bounds("kept-press").unwrap().center();
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::default());
    assert_eq!(presses.get(), 0);
    cx.simulate_mouse_down(
        at + gpui::point(px(100.), px(100.)),
        gpui::MouseButton::Left,
        gpui::Modifiers::default(),
    );
    assert_eq!(presses.get(), 1);
}

struct Section(Rc<RefCell<Vec<u32>>>, u32);

impl gpui::Render for Section {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let (hits, n) = (self.0.clone(), self.1);
        let grips = ui::SectionGrips {
            chat: 1,
            rect: (20., 40., 300., 200.),
            gutters: vec![],
            tiles: vec![],
            head: ui::SectionHead {
                name: ui::SectionName::Title("Work".into()),
                dim: false,
                has_pin: false,
            },
        };
        let name = |chat| format!("section-{chat}");
        ui::section_grips(
            vec![grips],
            name,
            |_| vec![],
            move |_, _, _, _, _| {
                hits.borrow_mut().push(n);
            },
        )
    }
}

#[gpui::test]
fn a_section_drawn_again_alike_runs_the_handler_of_its_last_draw(cx: &mut gpui::TestAppContext) {
    let hits = Rc::new(RefCell::new(vec![]));
    let (view, cx) = cx.add_window_view(|_, _| Section(hits.clone(), 1));
    cx.run_until_parked();
    view.update(cx, |s, cx| {
        s.1 = 2;
        cx.notify();
    });
    cx.run_until_parked();
    let title = cx.debug_bounds("section-head").unwrap().center();
    cx.simulate_mouse_down(title, gpui::MouseButton::Left, gpui::Modifiers::default());
    assert_eq!(*hits.borrow(), [2]);
}

struct Line(ui::ToolText<'static>, f32);

impl gpui::Render for Line {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let warn = div().flex_none().w(px(150.)).h(px(10.));
        div()
            .w(px(self.1))
            .flex()
            .flex_col()
            .child(ui::tool_row_warned(
                (13., ui::AgentLook::Claude),
                None,
                self.0,
                None,
                ui::ToolMark::Done,
                Some(warn.into_any_element()),
            ))
    }
}

#[gpui::test]
fn a_summary_lines_counts_stand_after_its_words(cx: &mut gpui::TestAppContext) {
    let texts = ui::ToolText {
        lead: "Edited 2 files",
        rest: "",
        counts: "+24 \u{2212}8",
        note: "3.1s",
        command: None,
    };
    let (_, cx) = cx.add_window_view(|_, _| Line(texts, 520.));
    cx.run_until_parked();
    let counts = cx.debug_bounds("tool-counts").unwrap();
    let time = cx.debug_bounds("tool-note").unwrap();
    assert!(counts.right() < px(260.), "in the left half: {counts:?}");
    assert!(time.left() > px(400.), "at the end: {time:?}");
}

#[gpui::test]
fn a_narrow_line_keeps_its_counts(cx: &mut gpui::TestAppContext) {
    let path = "/tmp/some/deeper/folder/probe.txt";
    let command = "cargo test -p clerse-daemon permissions";
    for (lead, target, note, narrow) in [
        ("Write", path, "+12 \u{2212}3", 300.),
        ("$", command, "2 failed, 10 passed \u{b7}  12.3s", 460.),
    ] {
        let mut width = |w: f32| {
            let (_, cx) = cx.add_window_view(|_, _| {
                Line(
                    ui::ToolText {
                        lead,
                        rest: target,
                        counts: "",
                        note,
                        command: None,
                    },
                    w,
                )
            });
            cx.run_until_parked();
            cx.debug_bounds("tool-note").unwrap().size.width
        };
        let whole = width(900.);
        assert!(whole > px(40.));
        assert_eq!(width(narrow), whole, "{note}");
    }
}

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

struct ItemAt(Item, f32);

impl gpui::Render for ItemAt {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let row = crate::chat::items::tool_view(
            &self.0,
            (13., ui::AgentLook::Claude),
            "row",
            None,
            false,
            false,
        );
        div().w(px(self.1)).flex().flex_col().child(row)
    }
}

#[gpui::test]
fn the_words_of_a_big_edit_stay_and_its_path_gives_up_room(cx: &mut gpui::TestAppContext) {
    let mut row = |path: usize, words: &str, width: f32| {
        let path = format!("/{}/note.txt", "p".repeat(path - 10));
        let item = crate::fixtures::tool("Edit", &path, Some(words));
        let (_, cx) = cx.add_window_view(|_, _| ItemAt(item, width));
        cx.run_until_parked();
        let mut of = |name| cx.debug_bounds(name).unwrap();
        (of("tool-target-box"), of("tool-note"))
    };
    let mark_and_gap = px(14. + 9.);
    for words in [
        "3,200 lines in 14 places \u{b7} opens whole",
        "3,200 lines in 14 places \u{b7} the rest was not kept",
        "+120 \u{2212}30 \u{b7} a part could not be read",
    ] {
        let whole = row(60, words, 1600.).1.size.width;
        assert!(whole > px(200.));
        for path in [60, 200] {
            let (target, note) = row(path, words, 700.);
            assert_eq!(note.size.width, whole, "{words}, a path of {path}");
            assert!(target.size.width > px(100.), "{target:?}");
            assert!(target.right() <= note.left());
        }
        let (target, note) = row(60, words, 220.);
        assert_eq!(target.size.width, px(0.), "the path goes before {words}");
        assert!(note.right() <= px(220.) - mark_and_gap, "{note:?}");
        assert!(note.size.width > px(100.), "{note:?}");
    }
}

struct Head {
    width: f32,
    at: usize,
}

impl gpui::Render for Head {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let stops = ui::Stops::new(&ScrollHandle::new());
        let nav = ui::HunkNav {
            at: self.at,
            count: 12_000,
            jumps: Some((stops, Rc::new(|_| {}))),
        };
        let path = "crates/clerse-ui/src/large.rs";
        let head = ui::diff_head(path, self.width, false, 12_000, 12_000, nav);
        div().w(px(self.width)).child(head)
    }
}

#[gpui::test]
fn nothing_in_the_head_of_a_diff_comes_or_goes_while_one_jumps(cx: &mut gpui::TestAppContext) {
    const LAST: usize = 11_999;
    let (view, cx) = cx.add_window_view(|_, _| Head { width: 300., at: 0 });
    let mut head = |width: f32, at: usize| {
        view.update(cx, |h, cx| {
            (h.width, h.at) = (width, at);
            cx.notify();
        });
        cx.run_until_parked();
        let label = format!("diff-place-{}", at + 1);
        let label = cx.debug_bounds(Box::leak(label.into_boxed_str()));
        let path = cx.debug_bounds("diff-path");
        let arrows = ["diff-prev", "diff-next"].map(|a| cx.debug_bounds(a));
        for arrow in arrows {
            let right = arrow.expect("an arrow").right();
            assert!(right <= px(width), "{width}: {arrow:?}");
        }
        assert!(label.is_some() || path.is_none(), "{width}: the path first");
        (path, label.is_some(), arrows)
    };
    for at in [0, LAST] {
        assert!(!head(300., at).1, "no room for the words");
    }
    for width in (300..700).step_by(8) {
        let width = width as f32;
        assert_eq!(head(width, 0), head(width, LAST), "{width}");
    }
    let (path, words, _) = head(699., LAST);
    assert!(path.is_some() && words);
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
    let mut t = ThreadWindow::new(win(0), Rc::new(|_, _, _| {}));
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
        question: 0,
        active: true,
        title: String::new(),
        command: String::new(),
        asked: None,
        place: CommandPlace::Beside,
        opening: None,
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
    let mut t = ThreadWindow::new(win(vec![]), Rc::new(|_, _, _| {}));
    t.follow_tail = false;
    let apply = |t: &mut ThreadWindow, items| {
        let w = win(items);
        let v = WinView {
            win: &w,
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
    let Item::Permission(mut next) = card else {
        unreachable!()
    };
    next.seconds_left = Some(9);
    apply(&mut t, vec![Item::Permission(next.clone())]);
    assert!(!t.follow_tail, "the clock ran on");
    next.command = "ls".into();
    apply(&mut t, vec![Item::Permission(next)]);
    assert!(t.follow_tail && t.first_card() == Some(0));
    t.user_scrolled(true);
    assert_eq!(t.first_card(), None, "the user scrolls it");
}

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
    let mut t = ThreadWindow::new(win(vec![]), Rc::new(|_, _, _| {}));
    let apply = |t: &mut ThreadWindow, items| {
        let w = win(items);
        let v = WinView {
            win: &w,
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
    apply(&mut t, vec![you.clone(), said(), Item::ToolsFolded(vec![])]);
    apply(&mut t, vec![you, said(), Item::ToolsFolded(vec![]), said()]);
    assert!(!t.follow_tail, "the user scrolled up mid-turn: stay there");
}

#[test]
fn the_message_buttons_outlast_the_pointer_until_their_timer_runs_out() {
    let mut h = actions::HoverHold::default();
    use HoverPart::{Buttons, Message};
    let (m3, m5) = (
        RowId::new(3, RowKind::Reply, 0),
        RowId::new(5, RowKind::User, 0),
    );
    assert!(
        h.enter(m3, Message),
        "the pointer on message 3 shows its buttons"
    );
    let t = h.leave(m3, Message).unwrap();
    assert!(!h.enter(m3, Message));
    assert!(!h.expire(t));
    assert_eq!(h.shown(), Some(m3));
    let t = h.leave(m3, Message).unwrap();
    assert!(h.expire(t));
    assert_eq!(h.shown(), None);
    assert_eq!(h.leaving(), Some(m3));
    assert!(h.end_leave(m3) && h.leaving().is_none());
    assert!(!h.end_leave(m3));
    h.enter(m3, Message);
    assert!(h.enter(m5, Message));
    assert_eq!(h.shown(), Some(m5));
    let t = h.leave(m5, Message).unwrap();
    h.clear();
    assert!(!h.expire(t) && h.shown().is_none());
    h.enter(m3, Message);
    assert!(!h.enter(m3, Buttons));
    assert_eq!(h.leave(m3, Message), None);
    assert!(h.enter(m5, Message));
    assert_eq!(h.leave(m3, Buttons), None);
    assert_eq!(h.shown(), Some(m5));
    let t = h.leave(m5, Message).unwrap();
    assert!(h.expire(t), "off everything: the timer hides them");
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
    let mut t = ThreadWindow::new(win, Rc::new(|_, _, _| {}));
    assert_eq!(t.rest_opacity(), 0.55, "a chat held by its tab");
    t.staged = true;
    assert_eq!(t.rest_opacity(), 0.18, "outside the focused window");
    Rc::make_mut(&mut t.win).dimmed = false;
    assert_eq!(t.rest_opacity(), 1., "the focused window");
}

#[test]
fn the_composer_is_712_wide_at_most_and_a_new_chats_card_540() {
    assert_eq!(composer_width(777.), 712.);
    assert_eq!(composer_width(500.), 468.);
    assert_eq!(empty_composer_width(777.), 540.);
    assert_eq!(empty_composer_width(400.), 344.);
}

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
        Rc::new(|_, _, _| {}),
    );
    let apply = |t: &mut ThreadWindow, items| {
        let w = win(items);
        let v = WinView {
            win: &w,
            expanded: None,
            tile: false,
            staged: false,
        };
        t.apply(v, false, None)
    };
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
    apply(&mut t, vec![Item::user(vec![])]);
    assert_eq!(shown(&t), 2);
    t.end_hold();
    assert_eq!(shown(&t), 1);
    assert!(t.hold.is_none());
}

#[gpui::test]
fn a_clear_hold_drops_no_event_and_ends_without_a_draw(cx: &mut gpui::TestAppContext) {
    clerse_theme::motion::force_on();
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
    let (_, cx) = cx.add_window_view(|_, _| gpui::EmptyView);
    let t = cx.new(|_| ThreadWindow::new(first, Rc::new(move |e, _, _| log.borrow_mut().push(e))));
    let cleared = win(vec![]);
    let id = cleared.id;
    t.update(cx, |t, cx| {
        let v = WinView {
            win: &cleared,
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
    let copy = WinEvent::Row(id, RowId::new(1, RowKind::User, 0), RowHit::Copy);
    click(cx, copy.clone());
    click(cx, WinEvent::Select(id));
    assert_eq!(*got.borrow(), vec![copy, WinEvent::Select(id)]);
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
}

pub(super) type Told = Rc<RefCell<Vec<WinEvent>>>;

pub(super) fn draw_alone(
    win: Win,
    cx: &mut gpui::TestAppContext,
) -> (Told, Entity<ThreadWindow>, &mut gpui::VisualTestContext) {
    let told: Told = Default::default();
    let log = told.clone();
    let (t, cx) = cx.add_window_view(|_, _| {
        ThreadWindow::new(win, Rc::new(move |e, _, _| log.borrow_mut().push(e)))
    });
    cx.simulate_resize(gpui::size(px(900.), px(900.)));
    cx.run_until_parked();
    (told, t, cx)
}

pub(super) fn found(cx: &mut gpui::VisualTestContext, sel: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(sel.into_boxed_str()))
}

pub(super) fn one_turn(kind: WindowKind) -> Win {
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

#[gpui::test]
fn a_shell_is_lines_of_output_and_nothing_else(cx: &mut gpui::TestAppContext) {
    let mut shell = (crate::fixtures::load("canvas-panes")
        .unwrap()
        .windows
        .into_iter())
    .find(|w| w.pane == Some(WindowKind::Shell))
    .unwrap();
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
        let line = clerse_theme::tokens::CODE_SIZE * clerse_theme::tokens::CODE_LINE;
        let want = 2. * SHELL_PAD_Y + lines as f32 * line;
        let drawn = f32::from(t.scroll.max_offset().y) + f32::from(t.scroll.bounds().size.height);
        assert!((drawn - want).abs() < 1., "{drawn} {want}");
    });
}

struct Ask(crate::canvas::scene::PermissionCard, f32, Rc<Cell<bool>>);

impl gpui::Render for Ask {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let clicked = self.2.clone();
        let on_more = Rc::new(move |_: &mut gpui::Window, _: &mut gpui::App| clicked.set(true));
        let preview = crate::chat::items::perm_preview(
            &self.0,
            "0",
            clerse_theme::components::AgentLook::Claude,
            on_more,
        );
        gpui::div()
            .w(gpui::px(self.1))
            .child(clerse_theme::components::permission_card_with_soon(
                clerse_theme::components::PermAsk {
                    title: &self.0.title,
                    command: &self.0.command,
                    asked: self.0.asked.as_ref().map(|asked| &asked.shown),
                    on_part: None,
                    place: self.0.place,
                    time_left: "",
                    soon: false,
                    preview,
                    agent: clerse_theme::components::AgentLook::Claude,
                    room: None,
                },
                vec![],
            ))
    }
}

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
            question: 0,
            title: "Claude wants to use mcp__docs__search".into(),
            command: "{}".into(),
            active: true,
            asked: None,
            place: CommandPlace::Beside,
            opening: None,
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

#[gpui::test]
fn the_time_of_a_card_does_not_run_into_its_title(cx: &mut gpui::TestAppContext) {
    use crate::canvas::scene::PermissionCard;
    for (width, command, beside) in [
        (860., "ls", true),
        (330., "ls", false),
        (330., "", false),
        (860., &"cargo test ".repeat(30)[..], true),
        (330., &"cargo test ".repeat(30)[..], false),
    ] {
        let mut win = one_turn(WindowKind::Chat);
        win.rect.w = width;
        let Body::Thread { items, .. } = &mut win.body else {
            panic!("a chat");
        };
        items.push(Item::Permission(PermissionCard {
            request_id: "r".into(),
            question: 0,
            title: "Claude wants to run".into(),
            command: command.into(),
            active: false,
            asked: None,
            place: CommandPlace::Beside,
            opening: None,
            seconds_left: Some(41),
            options: vec![],
            files: Default::default(),
            open: false,
            details: vec![],
        }));
        let (_, _, cx) = draw_alone(win, cx);
        let of = |cx: &mut _, name: &str| found(cx, name.to_string()).expect("on the card");
        let (title, time) = (of(cx, "perm-title"), of(cx, "perm-time"));
        let card = of(cx, "perm-card");
        assert_eq!(time.left() >= title.right(), beside, "{width} {command}");
        assert_eq!(time.top() >= title.bottom(), !beside, "{width} {command}");
        assert!(
            time.right() <= card.right() && title.right() <= card.right(),
            "{width} {command}: {title:?} {time:?} {card:?}"
        );
    }
}

#[gpui::test]
fn a_whole_command_takes_the_rows_it_needs(cx: &mut gpui::TestAppContext) {
    let height = |cx: &mut gpui::TestAppContext, command: String| {
        let card = crate::canvas::scene::PermissionCard {
            request_id: String::new(),
            question: 0,
            active: true,
            title: "Codex wants to run".into(),
            command,
            asked: None,
            place: CommandPlace::Below,
            opening: None,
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
    assert!(height(cx, "x".repeat(600)) > row * 5.);
    assert!(height(cx, "a\nb\nc\nd\ne\nf\ng\nh".into()) > row * 4.);
}

fn opens_a_chat(folder: &str) -> crate::canvas::scene::PermissionCard {
    use clerse_theme::components::{PermOpening, PermOpeningRow};
    let row = |label, place: &str| PermOpeningRow {
        label,
        place: place.to_owned().into(),
        is_path: true,
    };
    crate::canvas::scene::PermissionCard {
        request_id: String::new(),
        question: 0,
        active: true,
        title: "Claude wants to open a new chat".into(),
        command: "\u{201c}Look at the drawings.\u{201d}".into(),
        asked: None,
        place: CommandPlace::Quote,
        opening: Some(PermOpening {
            rows: vec![row("Folder", folder), row("Repo", "/tmp/designs")],
            says: vec!["Starts at once".into(), "Uses the quota".into()],
        }),
        seconds_left: Some(41),
        options: vec![],
        files: Default::default(),
        open: false,
        details: vec!["one more line".into()],
    }
}

#[gpui::test]
fn what_an_opening_says_stands_beside_its_places_or_below_them(cx: &mut gpui::TestAppContext) {
    for (width, folder, is_beside) in [
        (680., "/tmp/shop".to_owned(), true),
        (680., "/tmp/shop".repeat(12), true),
        (420., "/tmp/shop".to_owned(), false),
        (240., "/tmp/shop".repeat(12), false),
    ] {
        let card = opens_a_chat(&folder);
        let (_, cx) = cx.add_window_view(|_, _| Ask(card, width, Rc::default()));
        cx.run_until_parked();
        let mut of = |name| cx.debug_bounds(name).expect(name);
        let (card, quote) = (of("perm-card"), of("perm-quote"));
        let [first, second] = ["perm-opening-0", "perm-opening-1"].map(&mut of);
        let (says, more) = (of("perm-opening-says"), of("perm-detail-0"));
        let case = format!("{width} {folder}");
        assert!(first.top() > quote.bottom(), "{case}");
        assert!(second.top() >= first.bottom(), "{case}");
        assert_eq!(says.top() == first.top(), is_beside, "{case}");
        assert_eq!(says.left() >= first.right(), is_beside, "{case}");
        assert_eq!(says.top() >= second.bottom(), !is_beside, "{case}");
        assert!(more.top() >= second.bottom().max(says.bottom()), "{case}");
        assert!(more.bottom() < card.bottom(), "{case}");
        for part in [quote, first, second, says] {
            assert!(
                part.left() > card.left() && part.right() < card.right(),
                "{case}"
            );
        }
        let is_long = folder.len() > 20;
        let wraps = first.size.height > second.size.height * 1.5;
        assert_eq!(wraps, is_long, "{case}");
    }
}

#[gpui::test]
fn a_card_that_opens_a_chat_elsewhere_is_a_new_one(cx: &mut gpui::TestAppContext) {
    let with = |folder| {
        let mut win = one_turn(WindowKind::Chat);
        let Body::Thread { items, .. } = &mut win.body else {
            panic!("a chat");
        };
        items.push(Item::Permission(opens_a_chat(folder)));
        win
    };
    let (_, t, cx) = draw_alone(with("/tmp/shop"), cx);
    t.update(cx, |t, _| {
        for (folder, is_new) in [("/tmp/shop", false), ("/tmp/other", true)] {
            (t.follow_tail, t.card_first) = (false, false);
            t.swap_win(&with(folder));
            assert_eq!((t.follow_tail, t.card_first), (is_new, is_new), "{folder}");
        }
    });
}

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
        question: 0,
        active: true,
        title: "Codex wants to edit".into(),
        command: "2 files".into(),
        asked: None,
        place: CommandPlace::Beside,
        opening: None,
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

#[gpui::test]
fn the_card_shows_every_line_of_a_change(cx: &mut gpui::TestAppContext) {
    use crate::canvas::scene::{AskFile, DiffKind, DiffLine, PermissionCard};
    let draw = |cx: &mut gpui::TestAppContext, lines: Vec<String>, open| {
        let row = |(i, text)| DiffLine {
            number: Some(i as u32 + 1),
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
            question: 0,
            active: true,
            title: "Codex wants to edit".into(),
            command: "1 file".into(),
            asked: None,
            place: CommandPlace::Beside,
            opening: None,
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
            return diff_line(None, "\u{2026} 12 unchanged lines", K::Gap);
        }
        let text = &texts[i % texts.len()];
        let number = (!i.is_multiple_of(3)).then_some(i as u32 + 1);
        let mut line = diff_line(number, text.clone(), kinds[i % 5 % 4]);
        line.runs = vec![CodeRun::new(text.clone(), 0xffffff)];
        line
    };
    (0..80).map(row).collect()
}

type Rows = Box<dyn Fn(bool) -> Vec<gpui::AnyElement>>;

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
        || rows(|| ui::preview_rows("rows", rows_of_all_kinds(), ui::AgentLook::Claude)),
        || rows(|| ui::output_rows("rows", rows_of_all_kinds())),
        || rows(|| ui::code_rows("rows", 1, rows_of_all_kinds())),
    ];
    let mut touching = 0;
    for (kind, make) in kinds.iter().enumerate() {
        for (width, rem) in [(233., 16.), (420., 11.52), (777.7, 17.3)] {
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
                (f32::from(scroll.max_offset().y), drawn)
            };
            let end = draw(true, &[0.]).0 - 2.;
            let down = [0., 333., 1000.5, end];
            let ((all, whole), (shown, part)) = (draw(true, &down), draw(false, &down));
            let of = format!("kind {kind}, {width} px, rem {rem}");
            assert!((all - shown).abs() <= 1., "{of}: {all} {shown}");
            assert_eq!(whole, part, "{of}");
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
            assert!(kind > 2 || whole.iter().any(|s| !s.is_empty()), "{of}");
        }
    }
    assert!(touching > 20, "{touching} rows that touch");
}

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
                .child(ui::account_line(1., line, ui::AgentLook::Claude))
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

#[gpui::test]
fn a_message_of_yours_keeps_its_line_breaks(cx: &mut gpui::TestAppContext) {
    use clerse_theme::components as ui;
    use gpui::{InteractiveElement as _, IntoElement as _};
    let cx = cx.add_empty_window();
    let mut bubble = |text: &str| {
        let said = crate::markdown::written(text);
        let [b] = drawn_at(cx, 800., ["said"], || {
            let md = ui::markdown(&said, 15.).line(clerse_theme::tokens::BUBBLE_LINE);
            (ui::bubble_fit(md, 15., None, ui::AgentLook::Claude).debug_selector(|| "said".into()))
                .into_any_element()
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

#[gpui::test]
fn an_answers_single_line_breaks_take_a_line_each(cx: &mut gpui::TestAppContext) {
    use clerse_theme::components as ui;
    use gpui::{InteractiveElement as _, IntoElement as _, ParentElement as _};
    let cx = cx.add_empty_window();
    let mut height = |text: &str, streaming| {
        let said = crate::markdown::parse(text, streaming);
        let [b] = drawn_at(cx, 800., ["said"], || {
            let md = gpui::div().child(ui::markdown(&said, 15.));
            md.debug_selector(|| "said".into()).into_any_element()
        });
        f32::from(b.size.height)
    };
    for streaming in [false, true] {
        let (soft, hard) = (
            height("1\n2\n3", streaming),
            height("1  \n2  \n3", streaming),
        );
        assert_eq!(soft, hard);
        assert!((soft - 3. * height("1", streaming)).abs() < 2., "{soft}");
    }
}

#[gpui::test]
fn the_note_of_an_edit_stays_in_its_form(cx: &mut gpui::TestAppContext) {
    use clerse_theme::components as ui;
    use gpui::{IntoElement, ParentElement as _, Styled as _};
    struct Form(f32);
    impl gpui::Render for Form {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let field = gpui::div().into_any_element();
            let end = std::rc::Rc::new(|_, _: &mut _, _: &mut _| {});
            let form = ui::message_edit_form_mode(
                field,
                15.,
                ui::EditMode::Ask,
                ui::AgentLook::Claude,
                end,
            );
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
