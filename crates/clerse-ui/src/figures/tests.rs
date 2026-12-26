use std::rc::Rc;
use std::time::Duration;

use clerse_genui::node::{Font, Measure};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use proptest::prelude::*;

use super::shown::Shown;
use crate::canvas::scene::{Body, Item, TabStatus, Win};
use crate::chat::window::ThreadWindow;
use crate::fixtures::figures::{ADDER, FILTER, SEARCH, TREE};
use crate::markdown::parse;

const BROKEN: &str = "```ui\nroot = Canvas([circle, square)\ncircle = Shape(\"round\"\n```";

fn chat(text: &str, streaming: bool) -> Win {
    let mut windows = crate::fixtures::load("canvas-1").unwrap().windows;
    let mut win = windows.remove(windows.iter().position(|w| w.id == 1).unwrap());
    let Body::Thread { items, .. } = &mut win.body else {
        panic!("window 1 is a chat")
    };
    items.truncate(2);
    let Item::Assistant {
        blocks,
        streaming: s,
        ..
    } = &mut items[1]
    else {
        panic!("a question and its reply")
    };
    (*blocks, *s) = (parse(text, streaming).into(), streaming);
    win.status = TabStatus::None;
    win
}

fn card(text: &str, _: bool) -> Win {
    let source = source_of(text).to_string();
    Win {
        kind: crate::canvas::scene::WinKind::Figure,
        body: Body::Figure {
            source,
            takes_btw: false,
        },
        ..chat("", false)
    }
}

fn open(win: Win, cx: &mut TestAppContext) -> (Entity<ThreadWindow>, &mut VisualTestContext) {
    let (chat, cx) = cx
        .add_window_view(|_, _| ThreadWindow::new(win, Default::default(), Rc::new(|_, _, _| {})));
    cx.simulate_resize(size(px(900.), px(1400.)));
    cx.run_until_parked();
    (chat, cx)
}

fn say(chat: &Entity<ThreadWindow>, win: Win, cx: &mut VisualTestContext) {
    chat.update(cx, |t, cx| {
        t.win = Rc::new(win);
        cx.notify();
    });
    cx.run_until_parked();
}

fn draws(cx: &mut VisualTestContext) -> u64 {
    cx.update(|w, _| w.draw_counters()).draws
}

fn frames_to_rest(cx: &mut VisualTestContext) -> u32 {
    for frame in 0..1200 {
        let before = draws(cx);
        cx.next_frame();
        if draws(cx) == before {
            return frame;
        }
    }
    panic!("never comes to rest")
}

fn height(chat: &Entity<ThreadWindow>, cx: &VisualTestContext) -> Option<f32> {
    chat.read_with(cx, |t, _| {
        let figures = t.figures.borrow();
        figures.shown.values().next().map(Shown::height)
    })
}

#[gpui::test]
fn an_old_chat_shows_its_figures_whole_and_at_rest(cx: &mut TestAppContext) {
    let (chat, cx) = open(chat(TREE, false), cx);
    assert!(height(&chat, cx).unwrap() > 200.);
    let rests = |t: &ThreadWindow, _: &_| t.figures.borrow().shown.values().all(Shown::rests);
    assert!(chat.read_with(cx, rests));
    frames_to_rest(cx);
    let first = cx.scene();
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(cx.scene(), first);

    let before = cx.update(|w, _| w.draw_counters());
    chat.update(cx, |t, cx| {
        t.selected = !t.selected;
        cx.notify();
    });
    cx.run_until_parked();
    let after = cx.update(|w, _| w.draw_counters());
    assert!(after.draws > before.draws);
    assert_eq!(after.shapes, before.shapes, "a redraw keeps the figure");
}

#[gpui::test]
fn a_figure_forms_while_its_text_comes_and_ends_like_an_old_one(cx: &mut TestAppContext) {
    for text in [TREE, ADDER, FILTER] {
        let (forming, cx) = open(chat("", true), cx);
        let mut heights = vec![];
        for end in (0..text.len())
            .step_by(9)
            .filter(|e| text.is_char_boundary(*e))
        {
            say(&forming, chat(&text[..end], true), cx);
            for _ in 0..3 {
                cx.next_frame();
            }
            heights.extend(height(&forming, cx));
        }
        let tallest = heights.iter().copied().fold(0., f32::max);
        assert!(tallest > 200., "{tallest}");
        for pair in heights.windows(2) {
            assert!((pair[1] - pair[0]).abs() < 170., "a jump: {pair:?}");
        }
        say(&forming, chat(text, false), cx);
        frames_to_rest(cx);
        say(&forming, chat(text, false), cx);
        let formed = cx.scene();
        let (_, cx) = open(chat(text, false), cx);
        frames_to_rest(cx);
        assert_eq!(formed, cx.scene());
    }
}

#[gpui::test]
fn only_what_moves_is_drawn_while_a_figure_is_finished(cx: &mut TestAppContext) {
    let (chat_, cx) = open(chat("", true), cx);
    let cut = FILTER.find("plot = ").unwrap();
    say(&chat_, chat(&FILTER[..cut], true), cx);
    for _ in 0..240 {
        cx.next_frame();
    }
    say(&chat_, chat(FILTER, false), cx);
    let mut kept = 0;
    for _ in 0..400 {
        let before = cx.update(|w, _| w.draw_counters());
        cx.next_frame();
        let after = cx.update(|w, _| w.draw_counters());
        kept += u32::from(after.draws > before.draws && after.layouts == before.layouts);
    }
    assert!(kept > 20, "{kept} frames drew the figure alone");
}

#[gpui::test]
fn a_changed_figure_moves_into_its_new_form(cx: &mut TestAppContext) {
    let new = TREE.replace("\"5*\", null", "null, \"7*\"");
    let (shown, cx) = open(card(TREE, false), cx);
    let rests = |t: &ThreadWindow, _: &_| t.figures.borrow().shown.values().all(Shown::rests);
    assert!(shown.read_with(cx, rests));
    cx.executor().advance_clock(Duration::from_secs(5));
    say(&shown, card(&new, false), cx);
    assert!(!shown.read_with(cx, rests), "it moves");
    let first = cx.scene();
    frames_to_rest(cx);
    assert!(shown.read_with(cx, rests));
    let end = cx.scene();
    assert!(first != end);
    let (_, cx) = open(card(&new, false), cx);
    frames_to_rest(cx);
    assert_eq!(end, cx.scene());
}

fn turns(chat: &Entity<ThreadWindow>, cx: &VisualTestContext) -> (Vec<usize>, String) {
    chat.read_with(cx, |t, _| {
        let figures = t.figures.borrow();
        let figure = figures.shown.values().next().unwrap().figure();
        let to = figure.turns().iter().map(|(_, turn)| turn.to).collect();
        (to, format!("{:?}", figure.frame()))
    })
}

#[gpui::test]
fn a_walkthrough_is_turned_by_its_buttons_in_a_reply_and_on_a_card(cx: &mut TestAppContext) {
    for made in [chat as fn(&str, bool) -> Win, card] {
        let (shown, cx) = open(made(SEARCH, false), cx);
        let row = shown.read_with(cx, |t, _| {
            let figures = t.figures.borrow();
            let (row, place) = figures.shown.keys().next().unwrap();
            format!("{row}-{place}")
        });
        let press = |cx: &mut VisualTestContext, to: usize| {
            let button = format!("turn-{row}-0-{to}").leak();
            let at = cx.debug_bounds(button).unwrap().center();
            cx.simulate_click(at, Default::default());
            frames_to_rest(cx);
        };
        let (tall, first) = (height(&shown, cx), turns(&shown, cx));
        assert_eq!(first.0, [1]);
        press(cx, 1);
        let second = turns(&shown, cx);
        assert_eq!(second.0, [0, 2]);
        assert_ne!(second.1, first.1);
        assert_eq!(height(&shown, cx), tall);
        for width in [700., 900.] {
            cx.simulate_resize(size(px(width), px(1400.)));
            frames_to_rest(cx);
            assert_eq!(turns(&shown, cx).0, [0, 2], "{width}");
        }
        press(cx, 0);
        assert_eq!(turns(&shown, cx), first);
    }
}

#[gpui::test]
fn what_cannot_be_drawn_or_is_switched_off_shows_as_code(cx: &mut TestAppContext) {
    for (text, made) in [BROKEN, TREE]
        .into_iter()
        .flat_map(|t| [(t, chat as fn(&str, bool) -> Win), (t, card)])
    {
        let (off, cx) = open(made(text, false), cx);
        off.update(cx, |t, cx| {
            t.draws_figures = false;
            cx.notify();
        });
        cx.run_until_parked();
        let code = cx.scene();
        let (_, cx) = open(made(text, false), cx);
        assert_eq!(cx.scene() == code, text == BROKEN);
    }
}

#[gpui::test]
fn a_figure_keeps_to_the_width_it_has(cx: &mut TestAppContext) {
    let (chat, cx) = open(chat(ADDER, false), cx);
    for (w, h) in [(896., 561.), (420., 561.), (1400., 900.)] {
        cx.simulate_resize(size(px(w), px(h)));
        frames_to_rest(cx);
        let (figure, column) = chat.read_with(cx, |t, _| {
            let figures = t.figures.borrow();
            let shown = figures.shown.values().next().unwrap();
            (shown.figure().width(), t.body_width())
        });
        assert!(figure <= column && figure > 200., "{figure} in {column}");
    }
}

#[gpui::test]
fn the_text_of_a_figure_on_a_card_breaks_its_lines_at_the_edge(cx: &mut TestAppContext) {
    let (off, cx) = open(card(TREE, false), cx);
    off.update(cx, |t, _| t.draws_figures = false);
    let mut height = |w: f32| {
        cx.simulate_resize(size(px(w), px(900.)));
        cx.run_until_parked();
        cx.debug_bounds("figure-text").unwrap().size.height
    };
    let (wide, narrow) = (height(2400.), height(420.));
    assert!(narrow > wide * 2., "{narrow:?} against {wide:?}");
}

#[gpui::test]
fn the_next_figure_is_first_laid_out_at_the_width_of_the_last(cx: &mut TestAppContext) {
    let (chat, cx) = open(chat(TREE, false), cx);
    chat.update_in(cx, |t, w, _| {
        let mut figures = t.figures.borrow_mut();
        let ruler = figures.ruler(w);
        let width = figures.shown.values().next().unwrap().figure().width();
        let key = (super::CARD, "next".to_string());
        figures.show(&key, source_of(ADDER), true, &ruler);
        assert_eq!(figures.shown[&key].figure().width(), width);
    });
}

struct Rough;
impl Measure for Rough {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * 0.55
    }
}

fn source_of(reply: &str) -> &str {
    let from = reply.find("```ui\n").unwrap() + 6;
    &reply[from..from + reply[from..].find("```").unwrap()]
}

#[test]
fn a_new_width_keeps_the_frame_also_without_motion() {
    for still in [true, false] {
        let mut shown = Shown::new(source_of(SEARCH), true, still, 640., &Rough);
        let next = shown.figure().turns()[0].1;
        shown.turn(next, &Rough);
        shown.fit(400., &Rough);
        let to: Vec<_> = shown.figure().turns().iter().map(|t| t.1.to).collect();
        assert_eq!(to, [0, 2], "{still}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]
    #[test]
    fn any_text_at_any_width_comes_to_rest(
        which in 0..3usize,
        damage in prop::collection::vec((any::<prop::sample::Index>(), "[\\[\\]()\",*a-z0-9\n`]{0,3}"), 0..6),
        cuts in prop::collection::vec((any::<prop::sample::Index>(), 40f32..1000.), 1..8),
        still: bool,
    ) {
        let mut text: Vec<char> = source_of([TREE, ADDER, FILTER][which]).chars().collect();
        for (at, new) in damage {
            let at = at.index(text.len());
            text.splice(at..(at + 1), new.chars());
        }
        let mut now = clerse_theme::motion::now();
        let mut shown = Shown::new("", false, still, 640., &Rough);
        for (cut, width) in cuts {
            let part: String = text[..cut.index(text.len() + 1)].iter().collect();
            shown.read(&part, false, still, &Rough);
            shown.fit(width, &Rough);
            now += Duration::from_millis(16);
            shown.advance(now);
            prop_assert!(shown.height().is_finite() && shown.height() >= 0.);
        }
        let all: String = text.iter().collect();
        shown.read(&all, true, still, &Rough);
        let mut frames = 0;
        while !shown.rests() {
            now += Duration::from_millis(16);
            shown.advance(now);
            frames += 1;
            prop_assert!(frames < 60 * 20, "never comes to rest");
        }
        prop_assert!((shown.height() - shown.figure().size().1).abs() < 0.01);
    }
}
