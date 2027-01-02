use super::numbers::{button, event};
use super::*;
use clerse_theme::tokens::{RAIL_GROUP, color};
use gpui::{Bounds, ScrollDelta, ScrollEvent};

const NAMES: [(NodeId, &str); 5] = [
    (1, "Stay signed in"),
    (20, "Faster search"),
    (30, "New landing page"),
    (40, "Offline mode"),
    (50, "Fix the docs"),
];

type Shown<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

fn named(cx: &mut TestAppContext) -> Shown<'_> {
    let (wb, cx) = five(cx, LARGE);
    for (id, name) in NAMES {
        renamed(&wb, cx, id, name);
    }
    (wb, cx)
}

fn renamed(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: NodeId, name: &str) {
    let mut node = said(id, None, Role::User, "a chat");
    node.content.title = Some(name.into());
    event(wb, cx, Event::NodeUpdated { node });
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms));
    draw(cx);
}

fn settle(cx: &mut VisualTestContext) {
    draw(cx);
    wait(cx, 300);
    wait(cx, 300);
}

fn popup(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds("rail-popup")
}

fn says(cx: &mut VisualTestContext) -> Vec<&'static str> {
    let shown = |cx: &mut VisualTestContext, name: &str| {
        cx.debug_bounds(sel(format!("bulge-name-{name}"))).is_some()
    };
    (NAMES.iter().map(|n| n.1))
        .filter(|name| shown(cx, name))
        .collect()
}

fn card_coloured(cx: &mut VisualTestContext, kind: &str) -> Vec<Bounds<Pixels>> {
    let fill = format!("{:?}", gpui::Background::from(color(RAIL_GROUP)));
    let scale = cx.update(|w, _| w.scale_factor());
    (cx.scene().iter())
        .filter(|line| line.contains(&format!(" {kind} ")) && line.contains(&fill))
        .map(|line| {
            let mut place = line.split([' ', 'x']).map(|n| px(n.parse().unwrap_or(0.)));
            let mut next = || place.next().unwrap() / scale;
            Bounds::new(point(next(), next()), gpui::size(next(), next()))
        })
        .collect()
}

fn mouse_to(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    draw(cx);
}

fn hovers(cx: &mut VisualTestContext, number: u8) -> Pixels {
    let at = button(cx, number).expect("its number is in the bar");
    mouse_to(cx, at.center());
    settle(cx);
    at.center().y
}

fn away(cx: &mut VisualTestContext) {
    mouse_to(cx, point(px(700.), px(500.)));
}

#[gpui::test]
fn hovering_a_number_shows_name_and_repository_and_glides_to_the_next(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    let (wb, cx) = named(cx);
    let repo = wb.read_with(cx, |t, _| {
        let model = &t.live_ref().unwrap().model;
        model.current_project().unwrap().name.clone()
    });
    assert_eq!(popup(cx), None);

    let second = hovers(cx, 2);
    assert_eq!(says(cx), ["Faster search"]);
    let note = sel(format!("bulge-note-{repo}"));
    assert!(cx.debug_bounds(note).is_some(), "{repo}");
    let at = popup(cx).expect("it is out");
    assert_eq!(at.center().y, second);

    let fourth = button(cx, 4).unwrap().center();
    mouse_to(cx, fourth);
    wait(cx, 60);
    let on_the_way = popup(cx).unwrap().center().y;
    assert!(second < on_the_way && on_the_way < fourth.y, "{on_the_way}");
    settle(cx);
    assert_eq!(says(cx), ["Offline mode"]);
    assert_eq!(popup(cx).unwrap().center().y, fourth.y);
}

#[gpui::test]
fn the_popup_is_one_piece_with_the_card_of_the_numbers(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    let (_wb, cx) = named(cx);
    for window in [
        LARGE,
        (crate::canvas::fit::MIN_W, crate::canvas::fit::MIN_H),
    ] {
        resize(cx, window);
        for (number, (_, name)) in (1..).zip(NAMES) {
            let row = hovers(cx, number);
            let on_it = point(px(32.), row);
            let card = (card_coloured(cx, "quad").into_iter())
                .find(|card| card.contains(&on_it))
                .expect("the card of the numbers");
            let [popup] = card_coloured(cx, "path")[..] else {
                panic!("{number}: no popup in the card's colour");
            };
            let round_corner = if matches!(number, 1 | 5) { 14. } else { 1. };
            let off = popup.left() - (card.right() - px(round_corner));
            assert!(off.abs() < px(0.5), "{number}: {popup:?} at {card:?}");
            let name = cx.debug_bounds(sel(format!("bulge-name-{name}"))).unwrap();
            assert_eq!(
                name.left(),
                px(70.),
                "{number}: the text stays where it was"
            );
            assert!(name.right() < popup.right(), "{number}");
            mouse_to(cx, point(card.right() + px(1.), row));
            settle(cx);
            assert_eq!(
                says(cx).len(),
                1,
                "{number}: it takes the mouse from there on"
            );
        }
    }
}

#[gpui::test]
fn over_a_round_corner_the_popup_grows_to_both_sides_at_once(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    let (_wb, cx) = named(cx);
    let first = button(cx, 1).unwrap().center();
    mouse_to(cx, first);
    let begins = popup(cx).expect("it begins");
    wait(cx, 60);
    let grows = popup(cx).unwrap();
    settle(cx);
    let out = popup(cx).unwrap();
    assert_eq!((begins.left(), out.left()), (px(52.), px(42.)));
    assert!(out.left() < grows.left() && grows.left() < begins.left());
    assert!(begins.right() < grows.right() && grows.right() < out.right());
}

#[gpui::test]
fn the_popup_of_the_last_chat_goes_with_the_card(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    let (wb, cx) = named(cx);
    hovers(cx, 2);
    for (id, _) in NAMES {
        let mut closed = said(id, None, Role::User, "a chat");
        closed.content.off_canvas = true;
        event(&wb, cx, Event::NodeUpdated { node: closed });
    }
    draw(cx);
    assert_eq!((button(cx, 1), popup(cx)), (None, None));
}

#[gpui::test]
fn the_popup_closes_80_ms_after_the_mouse_left_and_not_on_the_way_into_it(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    let (_wb, cx) = named(cx);
    let row = hovers(cx, 2);
    let full = popup(cx).unwrap().size.width;

    mouse_to(cx, point(px(58.), row));
    wait(cx, 60);
    mouse_to(cx, point(px(100.), row));
    wait(cx, 500);
    assert_eq!(popup(cx).map(|b| b.size.width), Some(full), "in the popup");

    away(cx);
    wait(cx, 79);
    assert_eq!(popup(cx).map(|b| b.size.width), Some(full), "79 ms after");
    wait(cx, 2);
    wait(cx, 90);
    let going = popup(cx).expect("it goes back into the bar").size.width;
    assert!(going < full, "{going:?} of {full:?}");
    settle(cx);
    assert_eq!(popup(cx), None);
}

#[gpui::test]
fn a_click_in_the_popup_goes_to_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = named(cx);
    let row = hovers(cx, 4);
    assert_eq!(in_view(&wb, cx), [1]);
    let at = point(px(100.), row);
    mouse_to(cx, at);
    click(cx, at);
    settle(cx);
    assert_eq!(in_view(&wb, cx), [40]);
}

#[gpui::test]
fn a_new_name_shows_at_once_and_a_chat_that_leaves_takes_its_popup(cx: &mut TestAppContext) {
    let (wb, cx) = named(cx);
    hovers(cx, 4);
    renamed(&wb, cx, 40, "Fix the docs");
    settle(cx);
    assert_eq!(says(cx), ["Fix the docs"]);
    let mut closed = said(40, None, Role::User, "a chat");
    closed.content.off_canvas = true;
    event(&wb, cx, Event::NodeUpdated { node: closed });
    settle(cx);
    assert_eq!(popup(cx), None);
    renamed(&wb, cx, 40, "Offline mode");
    settle(cx);
    assert!(button(cx, 4).is_some(), "it is back");
    assert_eq!(popup(cx), None, "and waits for the mouse");
}

#[gpui::test]
fn the_wheel_over_the_popup_neither_moves_nor_zooms_the_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = named(cx);
    let row = hovers(cx, 3);
    let camera = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera);
    let turns = |cx: &mut VisualTestContext, at, modifiers| {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(40.))),
            modifiers,
            ..Default::default()
        });
        draw(cx);
    };
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let over = point(px(100.), row);
    mouse_to(cx, over);
    let was = camera(cx);
    turns(cx, over, Modifiers::default());
    turns(cx, over, ctrl);
    assert_eq!(camera(cx), was);

    away(cx);
    settle(cx);
    turns(cx, over, ctrl);
    assert_ne!(camera(cx), was, "without the popup it zooms there");
}

#[gpui::test]
fn a_long_name_is_cut_and_the_popup_stays_in_the_narrowest_window(cx: &mut TestAppContext) {
    let (wb, cx) = named(cx);
    resize(cx, (crate::canvas::fit::MIN_W, crate::canvas::fit::MIN_H));
    renamed(&wb, cx, 20, &"Ünlängst benannt ".repeat(20));
    let row = hovers(cx, 2);
    let at = popup(cx).expect("it is out");
    assert!(at.right() <= px(crate::canvas::fit::MIN_W), "{at:?}");
    assert!((at.center().y - row).abs() <= px(1.), "{at:?} {row:?}");
}

#[gpui::test]
fn no_popup_shows_over_the_hub(cx: &mut TestAppContext) {
    let (wb, cx) = named(cx);
    hovers(cx, 2);
    assert_eq!(says(cx), ["Faster search"]);
    wb.update(cx, |t, cx| {
        t.live_mut().unwrap().model.view = View::Menu;
        cx.notify();
    });
    draw(cx);
    assert_eq!(popup(cx), None);
}
