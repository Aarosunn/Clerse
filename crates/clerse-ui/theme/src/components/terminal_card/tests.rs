use super::*;
use crate::motion::{force_on, hold_clock};
use gpui::{
    Bounds, Context, Entity, Modifiers, MouseDownEvent, Render, TestAppContext, VisualTestContext,
    point, px, size,
};
use std::cell::RefCell;

const SMALLEST: (f32, f32) = (340., 200.);
const LONG: &str =
    "cargo-nextest-run-with-a-name-of-eighty-letters-that-does-not-fit-in-any-card-00";

type Hits = Rc<RefCell<Vec<String>>>;

struct Page {
    size: (f32, f32),
    tabs: Vec<RowTab>,
    name: SharedString,
    agent: AgentLook,
    running: bool,
    keys: bool,
    text: Option<TerminalText>,
    branch: Option<SharedString>,
    new_lines: Option<u64>,
    asks: Option<StillRunning>,
    folded: bool,
    hits: Hits,
    renders: usize,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let (w, h) = self.size;
        let (window, card) = (self.hits.clone(), self.hits.clone());
        let label = format!("{} \u{b7} 1", self.name);
        let head = views_window(1, label, self.size, TabTone::Rest, move |hit, _, _| {
            window.borrow_mut().push(said("window", hit));
        });
        let words = TerminalPiece::new(0, 5, "words");
        let line = TerminalLine {
            row: vec![words].into(),
            selected: 0..0,
        };
        let screen = terminal_screen("screen", vec![line], None);
        let size = (w - 16., h - 42.);
        let card = terminal_card(1, self.name.clone(), size, screen, move |hit, _, _| {
            card.borrow_mut().push(said("card", hit));
        });
        let card = card
            .agent(self.agent)
            .running(self.running)
            .keys(self.keys)
            .text_to_send(self.text.clone())
            .to_branch(self.branch.clone())
            .scrolled_up(self.new_lines)
            .asks(self.asks.clone());
        let card = (!self.folded).then(|| div().absolute().left(u(8.)).top(u(34.)).child(card));
        let head = (head.terminals().tabs(self.tabs.clone()))
            .folded(self.folded)
            .running(self.folded);
        div().relative().w(u(w)).h(u(h)).child(head).children(card)
    }
}

fn said(of: &str, hit: impl std::fmt::Debug) -> String {
    let hit = format!("{hit:?}");
    let name = hit.split("Point").next().unwrap_or_default();
    format!("{of} {}", name.trim_end_matches([' ', ',', '(']))
}

fn text(name: &str, lines: u64) -> TerminalText {
    TerminalText {
        name: name.to_string().into(),
        lines,
    }
}

fn runs(command: &str, others: usize) -> StillRunning {
    StillRunning {
        command: command.to_string().into(),
        others,
    }
}

fn show(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(crate::fonts::register);
    hold_clock(0.);
    let page = Page {
        size: SMALLEST,
        tabs: vec![],
        name: "cargo test".into(),
        agent: AgentLook::Claude,
        running: false,
        keys: false,
        text: Some(text("cargo test", 48)),
        branch: None,
        new_lines: None,
        asks: None,
        folded: false,
        hits: Hits::default(),
        renders: 0,
    };
    let (page, cx) = cx.add_window_view(|_, _| page);
    cx.simulate_resize(size(px(2000.), px(1000.)));
    cx.run_until_parked();
    (page, cx)
}

fn change(page: &Entity<Page>, cx: &mut VisualTestContext, f: impl FnOnce(&mut Page)) {
    page.update(cx, |page, cx| {
        f(page);
        cx.notify();
    });
    cx.run_until_parked();
}

fn at(cx: &mut VisualTestContext, part: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(part)
        .unwrap_or_else(|| panic!("no {part} on the screen"))
}

fn click(page: &Entity<Page>, cx: &mut VisualTestContext, part: &'static str) -> Vec<String> {
    let to = at(cx, part).center();
    cx.simulate_click(to, Modifiers::none());
    page.read_with(cx, |page, _| page.hits.take())
}

fn double_press(
    page: &Entity<Page>,
    cx: &mut VisualTestContext,
    part: &'static str,
) -> Vec<String> {
    let position = at(cx, part).center();
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    page.read_with(cx, |page, _| page.hits.take())
}

fn inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let slack = px(0.1);
    inner.left() >= outer.left() - slack
        && inner.top() >= outer.top() - slack
        && inner.right() <= outer.right() + slack
        && inner.bottom() <= outer.bottom() + slack
}

fn dots(cx: &mut VisualTestContext, part: &'static str, mono: bool) -> usize {
    let room = at(cx, part).scale(2.);
    let family = if mono { mono_font() } else { ui_font() };
    let weights = [WEIGHT_MEDIUM, WEIGHT_BOLD, gpui::FontWeight::NORMAL];
    let signs: Vec<_> = cx.update(|window, _| {
        let sign = |weight| {
            let mut font = gpui::font(family.clone());
            font.weight = weight;
            let run = gpui::TextRun {
                len: 3,
                font,
                color: color(TEXT),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let text = window.text_system();
            let line = text.shape_line("\u{2026}".into(), px(12.), &[run], None);
            (line.runs[0].font_id, line.runs[0].glyphs[0].id)
        };
        weights.map(sign).into()
    });
    (cx.glyphs().iter())
        .filter(|g| signs.contains(&g.glyph))
        .filter(|g| room.contains(&point(g.at.x.into(), g.at.y.into())))
        .count()
}

#[gpui::test]
fn a_click_on_each_part_reports_that_and_nothing_else(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    for (part, says) in [
        ("views-win-add", "window Add"),
        ("views-win-min", "window Minimise"),
        ("views-win-close", "window Close"),
        ("views-win-label", "window Hold"),
        ("terminal-name-1", "card Hold"),
        ("terminal-close-1", "card Close"),
        ("terminal-send-1", "card Send"),
    ] {
        assert_eq!(click(&page, cx, part), [says], "{part}");
    }
    assert_eq!(click(&page, cx, "terminal-screen-1"), [""; 0]);
    assert_eq!(click(&page, cx, "terminal-what-1"), [""; 0]);
    assert_eq!(double_press(&page, cx, "terminal-name-1"), ["card Rename"]);
    change(&page, cx, |page| page.new_lines = Some(3));
    assert_eq!(click(&page, cx, "shell-end"), ["card ToEnd"]);
    change(&page, cx, |page| page.asks = Some(runs("cargo test", 0)));
    assert_eq!(click(&page, cx, "terminal-yes-1"), ["card CloseAnyway"]);
    assert_eq!(click(&page, cx, "terminal-no-1"), ["card Keep"]);
}

#[gpui::test]
fn with_nothing_to_send_the_button_is_pale_and_reports_nothing(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    let lit = at(cx, "terminal-send-1");
    change(&page, cx, |page| page.text = None);
    assert_eq!(at(cx, "terminal-send-1"), lit, "it stays in its place");
    assert_eq!(click(&page, cx, "terminal-send-1"), [""; 0]);
    assert!(cx.debug_bounds("terminal-what-1").is_none());
    let pale = format!("{:?}", color(SIDE_NOTE).opacity(TERMINAL_SEND_PALE));
    let drawn = cx.scene().iter().filter(|l| l.contains(&pale)).count();
    assert_eq!(drawn, "Sendtochat".len(), "{:#?}", cx.scene());
}

#[gpui::test]
fn in_the_smallest_window_a_long_name_ends_with_dots_and_nothing_overlaps(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    assert_eq!(LONG.len(), 80);
    for zoom in [0.2, 1., 2.] {
        cx.update(|window, _| {
            window.set_rem_size(px(16. * zoom));
            window.refresh();
        });
        change(&page, cx, |page| {
            page.name = LONG.into();
            page.running = true;
            page.text = Some(text(LONG, 48));
            page.branch = Some(LONG.into());
            page.asks = None;
            page.new_lines = Some(12);
        });
        let card = at(cx, "terminal-card-1");
        let head = at(cx, "terminal-head-1");
        let foot = at(cx, "terminal-foot-1");
        let screen = at(cx, "terminal-screen-1");
        for part in [
            "terminal-name-1",
            "terminal-close-1",
            "terminal-what-1",
            "terminal-send-1",
            "shell-end",
        ] {
            assert!(inside(at(cx, part), card), "{part} at {zoom}");
        }
        assert!(at(cx, "terminal-name-1").right() < at(cx, "terminal-close-1").left());
        assert!(at(cx, "terminal-what-1").right() < at(cx, "terminal-send-1").left());
        assert!(at(cx, "views-win-label").right() < at(cx, "views-win-add").left());
        assert!(inside(at(cx, "terminal-send-1"), foot) && inside(at(cx, "shell-end"), screen));
        assert!(head.bottom() <= screen.top() && screen.bottom() <= foot.top());
        if zoom == 1. {
            assert_eq!(dots(cx, "terminal-name-1", true), 1);
            assert_eq!(dots(cx, "terminal-what-1", true), 1);
            assert_eq!(dots(cx, "terminal-send-1", false), 1);
        }
        change(&page, cx, |page| page.asks = Some(runs(LONG, 2)));
        let (asked, question) = (at(cx, "terminal-asked-1"), at(cx, "terminal-question-1"));
        let to_end = at(cx, "shell-end");
        assert!(to_end.top() >= head.bottom() && to_end.bottom() < question.top());
        for part in ["terminal-yes-1", "terminal-no-1"] {
            assert!(inside(at(cx, part), card), "{part} at {zoom}");
            assert!(asked.right() < at(cx, part).left(), "{part} at {zoom}");
        }
    }
}

fn letters_in(cx: &mut VisualTestContext, part: &'static str) -> usize {
    let room = at(cx, part).scale(2.);
    (cx.glyphs().iter())
        .filter(|g| g.whole && room.contains(&point(g.at.x.into(), g.at.y.into())))
        .count()
}

#[gpui::test]
fn the_question_shows_the_whole_command_and_leaves_the_way_to_the_newest_line(
    cx: &mut TestAppContext,
) {
    let (page, cx) = show(cx);
    change(&page, cx, |page| {
        page.size = (660., 290.);
        page.new_lines = Some(2);
        page.text = None;
    });
    let to_end = at(cx, "shell-end");
    let (foot, screen) = (at(cx, "terminal-foot-1"), at(cx, "terminal-screen-1"));
    assert_eq!(foot.top() - to_end.bottom(), px(10.));
    assert!((screen.right() - to_end.right() - px(16.)).abs() < px(0.1));
    change(&page, cx, |page| page.asks = Some(runs("cargo test", 0)));
    assert_eq!(at(cx, "terminal-question-1"), foot);
    assert_eq!(at(cx, "shell-end"), to_end);
    assert_eq!(click(&page, cx, "shell-end"), ["card ToEnd"]);
    assert_eq!(
        letters_in(cx, "terminal-asked-1"),
        "cargotestisstillrunning".len()
    );
    let one_line = at(cx, "terminal-words-1").size.height;
    change(&page, cx, |page| {
        page.size = (1400., 290.);
        page.asks = Some(runs(LONG, 0));
    });
    assert_eq!(at(cx, "terminal-words-1").size.height, one_line);
    let all_letters = letters_in(cx, "terminal-asked-1");
    assert!(all_letters > LONG.len());
    change(&page, cx, |page| page.size = (660., 290.));
    assert!(at(cx, "terminal-words-1").size.height > one_line);
    assert_eq!(letters_in(cx, "terminal-asked-1"), all_letters);
}

#[gpui::test]
fn a_command_too_long_for_the_card_can_be_scrolled_to_its_end(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    change(&page, cx, |page| {
        page.asks = Some(runs(&"wide ".repeat(200), 0))
    });
    let (asked, words) = (at(cx, "terminal-asked-1"), at(cx, "terminal-words-1"));
    assert!(words.top() == asked.top() && words.bottom() > asked.bottom());
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: asked.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-9000.))),
        ..Default::default()
    });
    assert_eq!(at(cx, "terminal-words-1").bottom(), asked.bottom());
}

#[gpui::test]
fn a_folded_window_is_its_head_over_a_line_with_the_running_sign(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    change(&page, cx, |page| page.size = (660., 28.));
    assert!(cx.debug_bounds("views-win-line").is_none());
    change(&page, cx, |page| page.folded = true);
    let line = at(cx, "views-win-line");
    assert_eq!((line.top(), line.bottom()), (px(26.), px(28.)));
    assert_eq!((line.left(), line.right()), (px(0.), px(660.)));
    let cream = format!("{:?}", color(CREAM));
    let is_square = |line: &&String| line.contains(&cream) && line.contains(" path ");
    assert_eq!(cx.scene().iter().filter(is_square).count(), 1);
    assert_eq!(click(&page, cx, "views-win-min"), ["window Minimise"]);
}

#[gpui::test]
fn the_controls_of_a_terminal_window_stand_where_the_drawing_has_them(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    change(&page, cx, |page| page.size = (660., 290.));
    let left = ["views-win-add", "views-win-min", "views-win-close"].map(|b| at(cx, b).left());
    assert_eq!(left, [570., 596., 622.].map(px));
}

#[gpui::test]
fn the_answers_stay_in_reach_in_the_narrowest_card(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    change(&page, cx, |page| {
        page.size = (186., 162.);
        page.asks = Some(runs(&"wide ".repeat(300), 0));
    });
    let card = at(cx, "terminal-card-1");
    for (part, says) in [
        ("terminal-yes-1", "card CloseAnyway"),
        ("terminal-no-1", "card Keep"),
    ] {
        assert!(inside(at(cx, part), card), "{part}");
        assert_eq!(click(&page, cx, part), [says]);
    }
}

#[test]
fn one_line_is_not_said_as_many() {
    assert_eq!(to_end_label(0), "\u{2193} Latest");
    assert_eq!(to_end_label(1), "\u{2193} 1 new line");
    assert_eq!(to_end_label(2), "\u{2193} 2 new lines");
    assert_eq!(text("ls", 0).words(), "ls \u{b7} 0 lines");
    assert_eq!(text("ls", 1).words(), "ls \u{b7} 1 line");
    assert_eq!(text("ls", 2).words(), "ls \u{b7} 2 lines");
}

#[test]
fn the_button_says_where_the_text_goes() {
    let branch = SharedString::from("Permission timeouts");
    assert_eq!(send_label(None), "Send to chat");
    let to_branch = "Send to \u{201c}Permission timeouts\u{201d}";
    assert_eq!(send_label(Some(&branch)), to_branch);
}

#[test]
fn the_question_names_the_command_and_how_many_more_run() {
    let says = |command, others| runs(command, others).words();
    assert_eq!(says("cargo test", 0), "cargo test is still running");
    let two = "cargo test and 2 more are still running";
    assert_eq!(says("cargo test", 2), two);
    assert_eq!(says(LONG, 0), format!("{LONG} is still running"));
}

#[gpui::test]
fn the_question_covers_the_bottom_line_and_leaves_the_text_in_its_place(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    let (screen, foot) = (at(cx, "terminal-screen-1"), at(cx, "terminal-foot-1"));
    let send = at(cx, "terminal-send-1").center();
    change(&page, cx, |page| page.asks = Some(runs("cargo test", 0)));
    assert_eq!(at(cx, "terminal-screen-1"), screen);
    assert_eq!(at(cx, "terminal-question-1"), foot);
    cx.simulate_click(send, Modifiers::none());
    let hits = page.read_with(cx, |page, _| page.hits.take());
    assert!(!hits.contains(&"card Send".to_string()), "{hits:?}");
}

#[gpui::test]
fn the_line_around_a_card_turns_lighter_while_it_has_the_keys(cx: &mut TestAppContext) {
    force_on();
    let (page, cx) = show(cx);
    let lines = |cx: &mut VisualTestContext, line: u32| {
        let line = format!("{:?}", color(line));
        cx.scene().iter().filter(|l| l.contains(&line)).count()
    };
    let rest = lines(cx, CHAT_LINE.claude);
    assert_eq!(lines(cx, TERMINAL_KEYS_LINE), 0);
    change(&page, cx, |page| page.keys = true);
    hold_clock(200.);
    change(&page, cx, |_| {});
    let edges = lines(cx, TERMINAL_KEYS_LINE);
    assert!(edges > 0);
    assert_eq!(lines(cx, CHAT_LINE.claude), rest - edges);
    change(&page, cx, |page| page.keys = false);
    hold_clock(400.);
    change(&page, cx, |_| {});
    assert_eq!(lines(cx, TERMINAL_KEYS_LINE), 0);
    assert_eq!(lines(cx, CHAT_LINE.claude), rest);
    change(&page, cx, |page| page.agent = AgentLook::Codex);
    hold_clock(600.);
    change(&page, cx, |_| {});
    assert_eq!(lines(cx, CHAT_LINE.codex), edges);
}

#[gpui::test]
fn a_running_shell_has_its_square_in_the_head_the_tab_and_the_symbol(cx: &mut TestAppContext) {
    let (page, cx) = show(cx);
    let squares = |cx: &mut VisualTestContext| {
        let cream = format!("{:?}", color(CREAM));
        let is_square = |line: &&String| line.contains(&cream) && line.contains(" path ");
        cx.scene().iter().filter(is_square).count()
    };
    assert_eq!(squares(cx), 0);
    change(&page, cx, |page| page.running = true);
    assert_eq!(squares(cx), 1, "in the card's head");
    let tab = |id, mark| RowTab {
        id,
        label: "Terminals".into(),
        shown: id == 1,
        own: false,
        mark,
        tip: None,
    };
    let tabs = vec![tab(1, None), tab(2, Some(SideMark::Running))];
    change(&page, cx, |page| page.tabs = tabs);
    assert_eq!(squares(cx), 2, "and in the tab of the other window");
    let press_then_click = ["window HoldTab(2", "window Show(2)"];
    assert_eq!(click(&page, cx, "views-tab-2"), press_then_click);
}

#[gpui::test]
fn only_the_symbol_of_a_running_terminal_window_is_marked(cx: &mut TestAppContext) {
    type Look = fn(ViewsSymbol) -> ViewsSymbol;
    struct Symbol(Look);
    impl Render for Symbol {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            (self.0)(views_symbol(1, symbol_tip("Terminals", 2), |_, _| {}))
        }
    }
    let (symbol, cx) = cx.add_window_view(|_, _| Symbol(|s| s.terminals(true)));
    assert!(cx.debug_bounds("symbol-runs").is_some());
    let quiet: [Look; 2] = [|s| s.terminals(false), |s| s];
    for look in quiet {
        symbol.update(cx, |symbol, cx| {
            symbol.0 = look;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("symbol-runs").is_none());
    }
}

#[gpui::test]
fn the_square_turns_without_drawing_the_window_again_and_rests_without_motion(
    cx: &mut TestAppContext,
) {
    force_on();
    let (page, cx) = show(cx);
    change(&page, cx, |page| page.running = true);
    let renders = page.read_with(cx, |page, _| page.renders);
    let square = |cx: &mut VisualTestContext| {
        let cream = format!("{:?}", color(CREAM));
        let scene = cx.scene();
        let square = scene
            .iter()
            .find(|l| l.contains(&cream) && l.contains(" path "));
        square.expect("a square").clone()
    };
    let still = square(cx);
    hold_clock(400.);
    cx.next_frame();
    assert_ne!(square(cx), still, "it turns");
    assert_eq!(page.read_with(cx, |page, _| page.renders), renders);
    crate::motion::desktop_asks(true);
    cx.next_frame();
    assert_eq!(square(cx), still, "it rests");
}
