use super::{CardTells, KeptOutput, Questions, TerminalCardView};
use crate::app::{FocusComposer, PanDown, PanLeft, PanRight, PanUp, bind_keys};
use clerse_theme::components::{StillRunning, TerminalSize, TerminalText};
use clerse_theme::tokens::{
    MONO_ADVANCE, TERMINAL_PAD_X, TERMINAL_PAD_Y, TERMINAL_ROW_H, TYPE_TERMINAL, u,
};
use gpui::{
    ClipboardItem, Context, Entity, EntityInputHandler, FocusHandle, KeyDownEvent, KeyUpEvent,
    Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, Subscription, TestAppContext, VisualTestContext, Window, div, point, prelude::*,
    px, size,
};
use std::time::{Duration, Instant};

const CARD: (f32, f32) = (344., 288.);
const ON_A_CARD: TerminalSize = TerminalSize {
    columns: 40,
    rows: 10,
};
const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const FULL_SCREEN: &str = "\x1b[?1049h";
const CLICKS: &str = "\x1b[?1000h\x1b[?1006h";
const DRAGS: &str = "\x1b[?1002h\x1b[?1006h";
const WORDS: &str = "one two three\r\nfour five six\r\nseven";

struct Desk {
    card: Entity<TerminalCardView>,
    focus: FocusHandle,
    is_in_sight: bool,
    told: Vec<CardTells>,
    told_at: Instant,
    shortcuts: usize,
    _tells: Subscription,
}

impl Desk {
    fn new(kept: &KeptOutput, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let card = cx.new(|cx| TerminalCardView::new(1, "zsh", CARD, kept, window, cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Desk {
            _tells: cx.subscribe(&card, |desk, _, tells: &CardTells, _| {
                desk.told.push(tells.clone());
                desk.told_at = Instant::now();
            }),
            card,
            focus,
            is_in_sight: true,
            told: vec![],
            told_at: Instant::now(),
            shortcuts: 0,
        }
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = div().absolute().left(u(60.)).top(u(40.));
        div()
            .key_context("Canvas")
            .track_focus(&self.focus)
            .on_action(cx.listener(|desk, _: &PanLeft, _, _| desk.shortcuts += 1))
            .on_action(cx.listener(|desk, _: &PanRight, _, _| desk.shortcuts += 1))
            .on_action(cx.listener(|desk, _: &PanUp, _, _| desk.shortcuts += 1))
            .on_action(cx.listener(|desk, _: &PanDown, _, _| desk.shortcuts += 1))
            .on_action(cx.listener(|desk, _: &FocusComposer, _, _| desk.shortcuts += 1))
            .size_full()
            .children(self.is_in_sight.then(|| card.child(self.card.clone())))
    }
}

struct Shown<'a> {
    cx: &'a mut VisualTestContext,
    desk: Entity<Desk>,
    zoom: f32,
}

fn open<'a>(cx: &'a mut TestAppContext, kept: &KeptOutput) -> Shown<'a> {
    open_and(cx, kept, |_, _| {})
}

fn open_and<'a>(
    cx: &'a mut TestAppContext,
    kept: &KeptOutput,
    at_once: fn(&mut TerminalCardView, &mut Context<TerminalCardView>),
) -> Shown<'a> {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(|cx| {
        clerse_theme::fonts::register(cx);
        clerse_theme::motion::hold_clock(0.);
        bind_keys(cx);
    });
    let (desk, cx) = cx.add_window_view(|window, cx| {
        let desk = Desk::new(kept, window, cx);
        desk.card.update(cx, at_once);
        desk
    });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.run_until_parked();
    Shown { cx, desk, zoom: 1. }
}

fn shown<'a>(cx: &'a mut TestAppContext, printed: &str) -> Shown<'a> {
    let mut shown = open(cx, &KeptOutput::default());
    assert_eq!(shown.told(), [CardTells::Size(ON_A_CARD)]);
    shown.print(printed);
    shown
}

fn with_keys<'a>(cx: &'a mut TestAppContext, printed: &str) -> Shown<'a> {
    let mut shown = shown(cx, "");
    shown.click(20, 5, NONE);
    shown.print(printed);
    assert_eq!(shown.told(), []);
    shown
}

fn numbered(numbers: std::ops::Range<usize>) -> String {
    numbers.map(|n| format!("\r\nline {n}")).collect()
}

fn write(bytes: &str) -> CardTells {
    CardTells::Write(bytes.into())
}

fn vitest() -> StillRunning {
    StillRunning {
        command: "npx vitest".into(),
        others: 0,
    }
}

impl Shown<'_> {
    fn card<R>(
        &mut self,
        act: impl FnOnce(&mut TerminalCardView, &mut Window, &mut Context<TerminalCardView>) -> R,
    ) -> R {
        let card = self.desk.read_with(self.cx, |desk, _| desk.card.clone());
        let done = card.update_in(self.cx, act);
        self.cx.run_until_parked();
        done
    }

    fn told(&mut self) -> Vec<CardTells> {
        self.cx.run_until_parked();
        (self.desk).update(self.cx, |desk, _| std::mem::take(&mut desk.told))
    }

    fn shortcuts(&mut self) -> usize {
        (self.desk).update(self.cx, |desk, _| std::mem::take(&mut desk.shortcuts))
    }

    fn print(&mut self, printed: &str) {
        self.card(|card, _, cx| card.print(printed.as_bytes(), Questions::Answer, cx));
        while !self.card(|card, _, _| card.has_shown_all()) {
            self.cx.next_frame();
        }
        self.cx.next_frame();
    }

    fn show(&mut self, is_in_sight: bool) {
        self.desk.update(self.cx, |desk, cx| {
            desk.is_in_sight = is_in_sight;
            cx.notify();
        });
        self.cx.next_frame();
    }

    fn zoom(&mut self, zoom: f32) {
        self.zoom = zoom;
        self.cx.update(|window, _| {
            window.set_rem_size(px(16. * zoom));
            window.refresh();
        });
        self.cx.run_until_parked();
    }

    fn at(&mut self, columns: f32, rows: f32) -> Point<Pixels> {
        let corner = self.cx.debug_bounds("terminal-screen-1").unwrap().origin;
        let x = TERMINAL_PAD_X + columns * TYPE_TERMINAL * MONO_ADVANCE;
        let y = TERMINAL_PAD_Y + rows * TERMINAL_ROW_H;
        corner + point(px(x * self.zoom), px(y * self.zoom))
    }

    fn press(&mut self, column: usize, row: usize, clicks: usize, held: Modifiers) {
        let position = self.at(column as f32 + 0.3, row as f32 + 0.5);
        self.cx.simulate_event(MouseDownEvent {
            position,
            modifiers: held,
            button: MouseButton::Left,
            click_count: clicks,
            first_mouse: false,
        });
        self.cx.simulate_event(MouseUpEvent {
            position,
            modifiers: held,
            button: MouseButton::Left,
            click_count: clicks,
        });
    }

    fn click(&mut self, column: usize, row: usize, held: Modifiers) {
        self.press(column, row, 1, held);
    }

    fn drag_begins(&mut self, columns: f32, rows: f32, held: Modifiers) {
        let at = self.at(columns, rows);
        self.cx.simulate_mouse_down(at, MouseButton::Left, held);
    }

    fn drag_goes_to(&mut self, columns: f32, rows: f32, held: Modifiers) {
        let at = self.at(columns, rows);
        self.cx.simulate_mouse_move(at, MouseButton::Left, held);
    }

    fn drag_ends(&mut self, columns: f32, rows: f32, held: Modifiers) {
        let at = self.at(columns, rows);
        self.cx.simulate_mouse_up(at, MouseButton::Left, held);
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32), held: Modifiers) {
        self.drag_begins(from.0, from.1, held);
        self.drag_goes_to(to.0, to.1, held);
        self.drag_ends(to.0, to.1, held);
    }

    fn wheel(&mut self, notches: f32, held: Modifiers) {
        let position = self.at(2.5, 1.5);
        self.cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., 3. * notches)),
            modifiers: held,
            touch_phase: gpui::TouchPhase::Moved,
            source: Default::default(),
        });
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
    }

    fn press_on(&mut self, part: &'static str) {
        let part = self.cx.debug_bounds(part).expect(part);
        self.cx.simulate_click(part.center(), NONE);
    }

    fn is_there(&mut self, part: &'static str) -> bool {
        self.cx.debug_bounds(part).is_some()
    }

    fn selected(&mut self) -> Option<String> {
        self.card(|card, _, _| card.terminal.selected_text())
    }

    fn texts(&mut self) -> Vec<String> {
        let lines = self.card(|card, _, _| card.terminal.lines());
        let text = |piece: &clerse_theme::components::TerminalPiece| piece.text.to_string();
        let texts = lines.iter().map(|line| line.row.iter().map(text).collect());
        texts.collect()
    }

    fn clipboard(&mut self) -> Option<String> {
        self.cx.read_from_clipboard().and_then(|item| item.text())
    }

    fn draws(&mut self) -> usize {
        self.cx.update(|window, _| window.draw_counters().draws) as usize
    }
}

#[gpui::test]
fn the_card_has_all_keys_and_no_shortcut_of_clerse_runs(cx: &mut TestAppContext) {
    let mut card = shown(cx, "");
    card.keys("right enter i");
    assert_eq!((card.told(), card.shortcuts()), (vec![], 3));

    card.click(3, 3, NONE);
    card.keys("a enter ctrl-c right");
    let umlaut = Keystroke {
        key_char: Some("ü".into()),
        ..Keystroke::parse("[").unwrap()
    };
    (card.cx).update(|window, cx| window.dispatch_keystroke(umlaut, cx));
    let expected = ["a", "\r", "\x03", "\x1b[C", "ü"].map(write);
    assert_eq!((card.told(), card.shortcuts()), (expected.into(), 0));

    let beside = point(px(1200.), px(800.));
    card.cx.simulate_click(beside, NONE);
    card.keys("right");
    assert_eq!((card.told(), card.shortcuts()), (vec![], 1));
}

#[gpui::test]
fn a_press_on_the_bottom_line_neither_gives_nor_takes_the_keys(cx: &mut TestAppContext) {
    let mut card = shown(cx, "");
    card.press_on("terminal-foot-1");
    card.keys("right");
    assert_eq!((card.told(), card.shortcuts()), (vec![], 1));
    card.click(3, 3, NONE);
    card.press_on("terminal-foot-1");
    card.keys("a");
    assert_eq!((card.told(), card.shortcuts()), (vec![write("a")], 0));
}

#[gpui::test]
fn escape_goes_to_the_program(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, FULL_SCREEN);
    card.keys("escape escape");
    assert_eq!(card.told(), [write("\x1b"), write("\x1b")]);
    card.keys("a");
    assert_eq!((card.told(), card.shortcuts()), (vec![write("a")], 0));
}

#[gpui::test]
fn a_program_that_asked_hears_repeats_releases_and_the_focus(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "\x1b[?1004h\x1b[>11u");
    let up = |key: &'static str| KeyUpEvent {
        keystroke: Keystroke::parse(key).unwrap(),
    };
    card.keys("a a");
    card.cx.simulate_event(up("a"));
    card.cx.simulate_event(up("b"));
    let expected = ["\x1b[97u", "\x1b[97;1:2u", "\x1b[97;1:3u"].map(write);
    assert_eq!(card.told(), expected);
    card.cx.deactivate_window();
    assert_eq!(card.told(), [write("\x1b[O")]);
    card.cx.update(|window, _| window.activate_window());
    assert_eq!(card.told(), [write("\x1b[I")]);
    card.keys("b");
    assert_eq!(card.told(), [write("\x1b[98u")]);
}

#[gpui::test]
fn a_card_that_goes_out_of_sight_gives_the_keys_back(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "\x1b[?1004h");
    card.show(false);
    assert_eq!(card.told(), [write("\x1b[O")]);
    card.keys("a");
    card.show(true);
    card.keys("a");
    assert_eq!(card.told(), []);
}

#[gpui::test]
fn a_card_whose_engine_failed_says_so(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, WORDS);
    assert!(!card.is_there("terminal-trouble"));
    let none = TerminalSize {
        columns: 0,
        rows: 2,
    };
    card.card(|card, _, cx| {
        card.terminal.resize(none, Questions::Answer);
        cx.notify();
    });
    assert!(card.is_there("terminal-trouble"));
    card.print("more");
    card.keys("a escape");
    assert_eq!(card.told(), []);
    assert!(card.is_there("terminal-trouble"));
}

#[gpui::test]
fn ctrl_c_copies_a_selection_and_writes_nothing(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, WORDS);
    card.press(5, 0, 2, NONE);
    card.keys("ctrl-c");
    assert_eq!(card.clipboard().as_deref(), Some("two"));
    assert_eq!((card.selected(), card.told()), (None, vec![]));

    card.keys("ctrl-c");
    assert_eq!(card.told(), [write("\x03")]);

    card.press(5, 1, 2, NONE);
    card.keys("ctrl-shift-c ctrl-shift-c");
    assert_eq!(card.clipboard().as_deref(), Some("five"));
    assert_eq!(card.told(), []);
}

#[gpui::test]
fn a_paste_has_its_marks_when_the_program_asked(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "");
    let two_lines = ClipboardItem::new_string("one\ntwo".into());
    card.cx.write_to_clipboard(two_lines);
    card.keys("ctrl-v");
    assert_eq!(card.told(), [write("one\rtwo")]);
    card.print("\x1b[?2004h");
    card.keys("ctrl-v ctrl-shift-v");
    let marked = write("\x1b[200~one\ntwo\x1b[201~");
    assert_eq!(card.told(), [marked.clone(), marked]);
}

#[gpui::test]
fn the_mouse_selects_letters_a_word_and_a_line_at_each_zoom(cx: &mut TestAppContext) {
    let mut card = shown(cx, WORDS);
    for zoom in [1., 0.5, 1.7] {
        card.zoom(zoom);
        card.drag((4.2, 0.5), (3.8, 1.5), NONE);
        assert_eq!(card.selected().unwrap(), "two three\nfour", "{zoom}");
        card.drag((3.8, 1.5), (4.2, 0.5), NONE);
        assert_eq!(card.selected().unwrap(), "two three\nfour", "{zoom}");
        card.click(4, 0, NONE);
        assert_eq!(card.selected(), None, "{zoom}");
        card.press(4, 0, 2, NONE);
        assert_eq!(card.selected().unwrap(), "two", "{zoom}");
        card.press(4, 0, 3, NONE);
        assert_eq!(card.selected().unwrap(), "one two three", "{zoom}");
    }
    assert_eq!(card.told(), []);
}

#[gpui::test]
fn the_selection_is_drawn_only_as_far_as_the_text(cx: &mut TestAppContext) {
    let mut card = shown(cx, "one two\r\n\r\nthree\r\nfour");
    card.drag((4., 0.5), (3., 2.5), NONE);
    let lines = card.card(|card, _, _| card.terminal.lines());
    let drawn: Vec<_> = lines.into_iter().map(|line| line.selected).collect();
    assert_eq!(drawn[..4], [4..7, 0..1, 0..3, 0..0]);
}

#[gpui::test]
fn dragging_past_the_edge_scrolls_and_keeps_its_beginning(cx: &mut TestAppContext) {
    let mut card = shown(cx, &numbered(1..31));
    card.drag_begins(6.2, 9.5, NONE);
    card.drag_goes_to(0., -2., NONE);
    for _ in 0..200 {
        card.cx.next_frame();
    }
    card.drag_ends(0., -2., NONE);
    let selected = card.selected().unwrap();
    let expected = format!("{}\nline 3", &numbered(1..30).replace("\r\n", "\n")[1..]);
    assert_eq!(selected.trim_start(), expected);

    card.drag_begins(5.2, 2.5, NONE);
    card.drag_goes_to(6.8, 13., NONE);
    for _ in 0..200 {
        card.cx.next_frame();
    }
    card.drag_ends(6.8, 13., NONE);
    let expected = format!("2{}", numbered(3..31).replace("\r\n", "\n"));
    assert_eq!(card.selected().unwrap(), expected);
}

#[gpui::test]
fn output_that_comes_during_a_drag_moves_neither_text_nor_selection(cx: &mut TestAppContext) {
    let mut card = shown(cx, &numbered(1..31));
    let before = card.texts();
    card.drag_begins(0., 2.5, NONE);
    card.drag_goes_to(7., 2.5, NONE);
    card.print(&numbered(31..36));
    assert_eq!(card.texts(), before);
    card.drag_goes_to(7., 3.5, NONE);
    card.drag_ends(7., 3.5, NONE);
    assert_eq!(card.selected().unwrap(), "line 23\nline 24");
    assert!(card.is_there("shell-end"));

    card.keys("ctrl-c");
    card.press_on("shell-end");
    assert_eq!(card.texts()[9], "line 35");
    assert!(!card.is_there("shell-end"));
}

#[gpui::test]
fn typing_ends_a_drag(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, &numbered(1..31));
    card.drag_begins(0., 2.5, NONE);
    card.drag_goes_to(4., -2., NONE);
    card.print(&numbered(31..36));
    card.keys("x");
    card.drag_goes_to(4., 1.5, NONE);
    for _ in 0..20 {
        card.cx.next_frame();
    }
    assert_eq!((card.selected(), card.told()), (None, vec![write("x")]));
    assert_eq!(card.texts()[9], "line 35");
}

#[gpui::test]
fn a_click_while_output_comes_does_not_leave_the_end(cx: &mut TestAppContext) {
    let mut card = shown(cx, &numbered(1..31));
    card.drag_begins(2., 2.5, NONE);
    card.print(&numbered(31..36));
    card.drag_ends(2., 2.5, NONE);
    assert_eq!(card.texts()[9], "line 35");
    assert!(!card.is_there("shell-end"));
}

#[gpui::test]
fn a_button_let_go_outside_the_window_ends_the_drag(cx: &mut TestAppContext) {
    let mut card = shown(cx, WORDS);
    card.drag_begins(0., 0.5, NONE);
    card.drag_goes_to(3., 0.5, NONE);
    let at = card.at(9., 1.5);
    card.cx.simulate_mouse_move(at, None, NONE);
    assert_eq!(card.selected().unwrap(), "one");
}

#[gpui::test]
fn a_program_that_wants_the_mouse_gets_it_unless_shift_is_held(cx: &mut TestAppContext) {
    let mut card = shown(cx, &format!("{WORDS}{CLICKS}"));
    card.click(2, 1, NONE);
    assert_eq!(card.told(), [write("\x1b[<0;3;2M"), write("\x1b[<0;3;2m")]);
    assert_eq!(card.selected(), None);

    card.press(5, 0, 2, SHIFT);
    assert_eq!(card.selected().unwrap(), "two");
    card.drag((0., 1.5), (4., 1.5), SHIFT);
    assert_eq!(card.selected().unwrap(), "four");
    assert_eq!(card.told(), []);

    card.print(DRAGS);
    card.drag((0.5, 0.5), (4.5, 30.), NONE);
    let expected = ["\x1b[<0;1;1M", "\x1b[<32;5;10M", "\x1b[<0;5;10m"].map(write);
    assert_eq!(card.told(), expected);
}

#[gpui::test]
fn the_wheel_scrolls_the_history_or_goes_to_the_program(cx: &mut TestAppContext) {
    let mut card = shown(cx, &numbered(1..31));
    card.wheel(1., NONE);
    assert_eq!(card.texts()[9], "line 27");
    assert_eq!(card.told(), []);

    card.print(CLICKS);
    card.wheel(1., NONE);
    assert_eq!(card.told(), [write("\x1b[<64;3;2M")]);
    card.wheel(1., SHIFT);
    assert_eq!(card.texts()[9], "line 24");

    card.print("\x1b[?1000l");
    card.print(FULL_SCREEN);
    card.wheel(-1., NONE);
    let arrows: Vec<u8> = (card.told().into_iter())
        .flat_map(|told| match told {
            CardTells::Write(bytes) => bytes,
            other => panic!("{other:?}"),
        })
        .collect();
    let arrows = String::from_utf8(arrows).unwrap();
    assert!(!arrows.is_empty() && arrows.replace("\x1b[B", "").is_empty());
}

#[gpui::test]
fn a_new_size_is_told_once_and_a_new_zoom_not_at_all(cx: &mut TestAppContext) {
    let mut card = shown(cx, WORDS);
    let resized = |card: &mut Shown, w, h| card.card(|card, _, cx| card.set_size((w, h), cx));
    let cell = TYPE_TERMINAL * MONO_ADVANCE;
    resized(&mut card, CARD.0 + 10. * cell, CARD.1 + 2. * TERMINAL_ROW_H);
    card.cx.next_frame();
    let expected = TerminalSize {
        columns: 50,
        rows: 12,
    };
    assert_eq!(card.told(), [CardTells::Size(expected)]);
    resized(
        &mut card,
        CARD.0 + 10. * cell + 1.,
        CARD.1 + 2. * TERMINAL_ROW_H + 1.,
    );
    for zoom in [0.5, 0.31, 1.7, 1.] {
        card.zoom(zoom);
        card.cx.next_frame();
    }
    assert_eq!(card.told(), []);
}

#[gpui::test]
fn a_size_set_while_the_card_opens_is_told_once(cx: &mut TestAppContext) {
    let mut card = open_and(cx, &KeptOutput::default(), |card, cx| {
        card.set_size((CARD.0, CARD.1 + TERMINAL_ROW_H), cx);
    });
    let expected = TerminalSize {
        rows: 11,
        ..ON_A_CARD
    };
    assert_eq!(card.told(), [CardTells::Size(expected)]);
}

#[gpui::test]
fn the_told_size_is_what_the_card_has_room_for(cx: &mut TestAppContext) {
    let mut card = shown(cx, WORDS);
    for (w, h) in [(344., 288.), (350.3, 301.9), (640., 420.), (900.5, 611.)] {
        card.card(|card, _, cx| card.set_size((w, h), cx));
        for zoom in [1., 0.5, 1.7] {
            card.zoom(zoom);
            let screen = card.cx.debug_bounds("terminal-screen-1").unwrap();
            let grid = clerse_theme::components::TerminalGrid::at(px(16. * zoom));
            let told = card.card(|card, _, _| card.terminal.size());
            assert_eq!(told, grid.fits(screen.size), "{w} x {h} at {zoom}");
        }
    }
}

#[gpui::test]
fn the_button_counts_the_new_lines_and_a_key_goes_to_the_end(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, &numbered(1..31));
    assert!(!card.is_there("shell-end"));
    card.keys("shift-pageup");
    assert_eq!(card.texts()[9], "line 21");
    let new_lines = |card: &mut Shown| card.card(|card, _, _| card.terminal.new_lines());
    assert_eq!(new_lines(&mut card), Some(0));
    card.print(&numbered(31..43));
    assert_eq!(new_lines(&mut card), Some(12));
    assert_eq!(card.texts()[9], "line 21");
    assert!(card.is_there("shell-end"));
    assert_eq!(card.told(), []);

    card.keys("x");
    assert_eq!(card.told(), [write("x")]);
    assert_eq!(new_lines(&mut card), None);
    assert_eq!(card.texts()[9], "line 42");
    assert!(!card.is_there("shell-end"));
}

#[gpui::test]
fn scrolling_down_by_one_row_shows_the_right_rows(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, &numbered(1..31));
    card.keys("shift-pageup");
    for last in 22..=24 {
        card.card(|card, _, _| card.terminal.scroll(1));
        let expected: Vec<_> = (last - 9..=last).map(|n| format!("line {n}")).collect();
        assert_eq!(card.texts(), expected);
    }
    card.keys("shift-pagedown shift-pagedown");
    assert_eq!(card.texts()[9], "line 30");
}

#[gpui::test]
fn the_question_is_answered_with_escape_keep_or_close(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "");
    let asks = |card: &mut Shown| {
        card.card(|card, window, cx| card.ask_before_closing(vitest(), window, cx));
        assert!(card.is_there("terminal-question-1"));
    };
    card.press_on("terminal-close-1");
    assert_eq!(card.told(), [CardTells::Close { anyway: false }]);

    asks(&mut card);
    card.keys("a ctrl-v right escape");
    assert!(!card.is_there("terminal-question-1"));
    assert_eq!((card.told(), card.shortcuts()), (vec![], 0));
    card.keys("escape");
    assert_eq!(card.told(), [write("\x1b")]);

    asks(&mut card);
    card.press_on("terminal-no-1");
    assert!(!card.is_there("terminal-question-1"));
    card.keys("a");
    assert_eq!(card.told(), [write("a")]);

    asks(&mut card);
    card.press_on("terminal-yes-1");
    assert_eq!(card.told(), [CardTells::Close { anyway: true }]);

    asks(&mut card);
    card.keys("enter");
    assert_eq!(card.told(), [CardTells::Close { anyway: true }]);
}

#[gpui::test]
fn a_card_asked_from_elsewhere_hears_escape(cx: &mut TestAppContext) {
    let mut card = shown(cx, "");
    card.card(|card, window, cx| card.ask_before_closing(vitest(), window, cx));
    card.keys("escape");
    assert!(!card.is_there("terminal-question-1"));
    assert_eq!((card.told(), card.shortcuts()), (vec![], 0));
}

#[gpui::test]
fn a_late_full_screen_program_is_told_two_sizes(cx: &mut TestAppContext) {
    let late = KeptOutput {
        start_after_a_cut: Some(b"\x1b[?1049h"),
        shown: &[],
    };
    let one_less = TerminalSize {
        rows: 9,
        ..ON_A_CARD
    };
    let expected = [one_less, ON_A_CARD].map(CardTells::Size);
    assert_eq!(open(cx, &late).told(), expected);
}

#[gpui::test]
fn a_late_shell_and_a_whole_program_are_told_one_size(cx: &mut TestAppContext) {
    let whole = [super::ShownOutput {
        size: ON_A_CARD,
        bytes: b"\x1b[?1049h",
    }];
    let late_shell = KeptOutput {
        start_after_a_cut: Some(b"\x1b[?2004h"),
        shown: &[],
    };
    let whole_program = KeptOutput {
        start_after_a_cut: None,
        shown: &whole,
    };
    for kept in [late_shell, whole_program] {
        let mut cx = cx.new_app();
        assert_eq!(open(&mut cx, &kept).told(), [CardTells::Size(ON_A_CARD)]);
    }
}

fn a_piece_of_256_kb() -> String {
    let line = "   Compiling \x1b[32mclerse\x1b[m v0.3.0 (crates/clerse)\r\n";
    line.repeat(256 * 1024 / line.len())
}

#[gpui::test]
fn a_fast_program_costs_one_picture_a_frame(cx: &mut TestAppContext) {
    let mut card = shown(cx, "");
    let piece = a_piece_of_256_kb();
    let mut frames = 0;
    let draws = card.draws();
    for _ in 0..50_000_000 / piece.len() {
        card.card(|card, _, cx| card.print(piece.as_bytes(), Questions::Answer, cx));
        card.cx.next_frame();
        frames += 1;
    }
    while !card.card(|card, _, _| card.has_shown_all()) {
        card.cx.next_frame();
        frames += 1;
    }
    let drawn = card.draws() - draws;
    let one_each_16_ms = frames * 16_667 / 16_000 + 1;
    assert!(drawn <= one_each_16_ms, "{drawn} in {frames} frames");
}

#[gpui::test]
fn a_key_does_not_wait_for_a_fast_program(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "");
    let piece = a_piece_of_256_kb();
    let mut waits = vec![];
    for _ in 0..50_000_000 / piece.len() {
        let begins = Instant::now();
        card.card(|card, _, cx| card.print(piece.as_bytes(), Questions::Answer, cx));
        card.keys("a");
        assert_eq!(card.told(), [write("a")]);
        let told_at = card.desk.read_with(card.cx, |desk, _| desk.told_at);
        waits.push(told_at - begins);
        card.cx.next_frame();
    }
    waits.sort();
    let nearly_all = waits[waits.len() * 9 / 10];
    assert!(nearly_all < Duration::from_millis(50), "{nearly_all:?}");
}

#[gpui::test]
fn a_card_out_of_sight_draws_nothing_and_goes_on(cx: &mut TestAppContext) {
    let mut card = shown(cx, "");
    card.show(false);
    let draws = card.draws();
    let many = numbered(1..100_000);
    card.card(|card, _, cx| card.print(many.as_bytes(), Questions::Answer, cx));
    card.card(|card, _, cx| card.print(b"\x1b[6n", Questions::Answer, cx));
    for _ in 0..60 {
        card.cx.executor().advance_clock(Duration::from_millis(16));
        card.cx.run_until_parked();
    }
    assert_eq!(card.draws(), draws);
    assert_eq!(card.texts()[9], "line 99999");
    assert_eq!(card.told(), [write("\x1b[10;11R")]);
}

#[gpui::test]
fn the_bottom_line_says_what_is_sent(cx: &mut TestAppContext) {
    let mut card = shown(cx, "");
    let bottom_line = |card: &mut Shown| card.card(|card, _, _| card.text.clone());
    let rest = |card: &mut Shown| {
        (card.cx.executor()).advance_clock(Duration::from_millis(250));
        card.cx.run_until_parked();
    };
    let says = |name: &str, lines| {
        let name = name.to_string().into();
        Some(TerminalText { name, lines })
    };
    assert_eq!(bottom_line(&mut card), None);
    card.press_on("terminal-send-1");
    assert_eq!(card.told(), []);

    card.print("one two\r\nthree");
    rest(&mut card);
    assert_eq!(bottom_line(&mut card), says("Screen", 2));
    card.press(5, 0, 2, NONE);
    assert_eq!(bottom_line(&mut card), says("Selection", 1));
    card.press_on("terminal-send-1");
    assert_eq!(card.told(), [CardTells::SendToChat("two".into())]);
    assert_eq!(card.selected(), None);
    assert_eq!(bottom_line(&mut card), says("Screen", 2));

    card.click(0, 0, NONE);
    card.print("\r\n\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07a.rs\r\nb.rs\r\n");
    card.print("\x1b]133;D;0\x07");
    rest(&mut card);
    let command = bottom_line(&mut card).unwrap();
    card.press_on("terminal-send-1");
    let [CardTells::SendToChat(text)] = &card.told()[..] else {
        panic!("one text");
    };
    assert!(command.name.contains("ls") && text.contains("a.rs\nb.rs"));
}

#[gpui::test]
fn composed_text_stands_at_the_cursor_until_it_is_written(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "$ ");
    card.card(|card, window, cx| {
        card.replace_and_mark_text_in_range(None, "ni", None, window, cx);
    });
    let at = card.at(2., 0.);
    let composed = card.cx.debug_bounds("terminal-composed").unwrap();
    let apart = composed.origin - at;
    assert!(
        apart.x.abs() < px(1.) && apart.y.abs() < px(1.),
        "{apart:?}"
    );
    assert_eq!(card.told(), []);
    card.card(|card, window, cx| card.replace_text_in_range(None, "你", window, cx));
    assert_eq!(card.told(), [write("你")]);
    assert!(!card.is_there("terminal-composed"));
}

fn press(card: &mut Shown, key: &str, key_char: Option<&str>) {
    card.cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: NONE,
            key: key.into(),
            key_char: key_char.map(Into::into),
        },
        is_held: false,
        prefer_character_input: false,
    });
}

fn press_dead_key(card: &mut Shown, sign: &str) {
    card.card(|card, window, cx| {
        card.replace_and_mark_text_in_range(None, sign, None, window, cx);
    });
    press(card, "'", None);
}

#[gpui::test]
fn a_dead_keys_sign_goes_when_its_letter_comes(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "$ ");
    for (sign, letter_key, letter) in [
        ("´", "eacute", "é"),
        ("^", "asciicircum", "^"),
        ("~", "asciitilde", "~"),
    ] {
        press_dead_key(&mut card, sign);
        assert!(card.is_there("terminal-composed"), "{sign}");
        assert_eq!(card.told(), []);
        press(&mut card, letter_key, Some(letter));
        assert_eq!(card.told(), [write(letter)]);
        assert!(!card.is_there("terminal-composed"), "{sign}");
    }
}

#[gpui::test]
fn a_composed_letter_is_never_a_repeat(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "\x1b[>11u");
    let up = |key: &'static str| KeyUpEvent {
        keystroke: Keystroke::parse(key).unwrap(),
    };
    for _ in 0..2 {
        press_dead_key(&mut card, "´");
        card.cx.simulate_event(up("'"));
        press(&mut card, "eacute", Some("é"));
        card.cx.simulate_event(up("e"));
        assert_eq!(card.told(), [write("é")]);
    }
}

#[gpui::test]
fn a_program_cannot_write_the_clipboard(cx: &mut TestAppContext) {
    let mut card = shown(cx, "\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(card.clipboard(), None);
    assert_eq!(card.told(), []);
}

#[gpui::test]
fn what_is_typed_is_not_in_the_debug_output(cx: &mut TestAppContext) {
    let mut card = with_keys(cx, "");
    card.keys("q");
    assert_eq!(format!("{:?}", card.told()), "[Write(1 bytes)]");
    let sent = CardTells::SendToChat("secret".into());
    assert_eq!(format!("{sent:?}"), "SendToChat(6 bytes)");
}
