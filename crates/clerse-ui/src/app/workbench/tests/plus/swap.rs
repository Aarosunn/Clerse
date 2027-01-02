use super::*;
use crate::app::workbench::GLIDES;
use crate::canvas::placement;
use clerse_protocol::TurnStarted;

const SWAPPED: [(NodeId, u8); 5] = [(1, 2), (20, 1), (30, 0), (40, 3), (50, 4)];
pub(super) const START: f64 = 10_000.;
pub(super) const CLOCK: f64 = 360.;

pub(super) fn part(ms: f64) -> f32 {
    let t = (ms / CLOCK).clamp(0., 1.) as f32;
    if t < 0.5 {
        4. * t.powi(3)
    } else {
        1. - (2. - 2. * t).powi(3) / 2.
    }
}

pub(super) fn mix(from: f32, to: f32, e: f32) -> f32 {
    from + (to - from) * e
}

pub(super) fn at(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ms: f64) {
    wb.update(cx, |t, _| t.frozen_ms = Some(START + ms));
    draw(cx);
}

fn in_the_right_chat(cx: &mut TestAppContext, zoom: f32) -> (Entity<Workbench>, View<'_>) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    GLIDES.set(true);
    let (wb, cx) = five(cx, LARGE);
    comes(&wb, cx, said(31, Some(30), Role::Assistant, "a reply"));
    looks_into(&wb, cx, 31, zoom);
    (wb, cx)
}

type View<'a> = &'a mut VisualTestContext;

fn looks_into(wb: &Entity<Workbench>, cx: View, node: NodeId, zoom: f32) {
    picks(wb, cx, node);
    let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
    look_at(wb, cx, chat, zoom);
    advance_chats(cx, 3.);
    sent(wb, cx);
    at(wb, cx, -1000.);
}

fn seen(cx: View, name: &str) -> Option<(f32, f32)> {
    let b = cx.debug_bounds(sel(name.into()))?;
    Some((b.left().into(), b.top().into()))
}

fn chat_30(cx: View) -> (f32, f32) {
    seen(cx, "win-30").expect("the chat is in view")
}

pub(super) fn view(wb: &Entity<Workbench>, cx: View) -> (f32, f32) {
    let c = wb.read_with(cx, |t, _| t.drawn_camera());
    (c.pan.x, c.pan.y)
}

pub(in super::super) fn sends(wb: &Entity<Workbench>, cx: View, text: &str) -> Call {
    cx.simulate_keystrokes("enter");
    cx.simulate_input(text);
    cx.simulate_keystrokes("enter");
    draw(cx);
    let mut calls = goes_out(wb, cx);
    assert!(
        matches!(&calls[..], [Call::TurnSend { prompt, .. }] if prompt == text),
        "{calls:?}"
    );
    calls.remove(0)
}

pub(in super::super) fn answer_comes(
    wb: &Entity<Workbench>,
    cx: View,
    call: &Call,
    ids: [NodeId; 2],
) {
    let Call::TurnSend { node_id, .. } = call else {
        panic!("{call:?}")
    };
    let started = TurnStarted {
        user_node: said(ids[0], Some(*node_id), Role::User, "go on"),
        assistant_node: node(ids[1], Some(ids[0]), Role::Assistant),
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(call, Ok(json!(started)));
        });
    });
    draw(cx);
}

fn still(cx: View, was: (f32, f32), when: &str) {
    let now = chat_30(cx);
    let off = (now.0 - was.0).abs().max((now.1 - was.1).abs());
    assert!(off <= 0.5, "{when}: {was:?} {now:?}");
}

#[gpui::test]
fn after_a_send_the_chat_stays_still_while_view_and_chats_swap_on_one_clock(
    cx: &mut TestAppContext,
) {
    for zoom in [0.9, 0.5] {
        let (wb, cx) = in_the_right_chat(cx, zoom);
        let before = sections(&wb, cx);
        let call = sends(&wb, cx, "go on");
        answer_comes(&wb, cx, &call, [32, 33]);
        let (was, from) = (chat_30(cx), view(&wb, cx));
        at(&wb, cx, 0.);
        stand(&wb, cx, &SWAPPED);
        let after = sections(&wb, cx);
        assert_eq!(after[2].x, -444.);
        assert_eq!(after[0].x, before[2].x, "the middle one goes to the right");
        for i in [1, 3, 4] {
            assert_eq!(after[i], before[i], "{:?} stays", PLUS[i]);
        }
        let way = (before[2].x - after[2].x) * zoom;
        for frame in 0..=10 {
            let ms = CLOCK * f64::from(frame) / 10.;
            at(&wb, cx, ms);
            let when = format!("at zoom {zoom}, {ms} ms");
            still(cx, was, &when);
            let pan = view(&wb, cx);
            let want = from.0 + way * part(ms);
            assert!((pan.0 - want).abs() < 0.5, "{when}: {pan:?}, not {want}");
            assert!((pan.1 - from.1).abs() < 0.5, "{when}: {pan:?}");
            if let Some(old_middle) = seen(cx, "chat-section-1") {
                let x = pan.0 + zoom * mix(before[0].x, after[0].x, part(ms));
                assert!((old_middle.0 - x).abs() < 1.1, "{when}: {old_middle:?} {x}");
            }
            assert_eq!(
                wb.read_with(cx, |t, _| t.sections_move),
                ms < CLOCK,
                "{when}"
            );
        }
        advance_chats(cx, 3.);
        let calls = sent(&wb, cx);
        let saved: Vec<_> = (calls.iter())
            .filter_map(|c| match c {
                Call::CanvasSet { layout, .. } => layout.camera.as_ref(),
                _ => None,
            })
            .collect();
        assert_eq!(saved.len(), 1, "{calls:?}");
        for c in saved {
            let end = view(&wb, cx);
            let c = wb.read_with(cx, |t, _| {
                placement::camera_restored(c, t.last_canvas.unwrap())
            });
            let off = (c.0.0 - end.0).abs().max((c.0.1 - end.1).abs());
            assert!(off < 0.5, "where the view rests: {end:?} {c:?}");
        }

        clerse_theme::motion::desktop_asks(true);
        let from = view(&wb, cx);
        stand(&wb, cx, &PLUS);
        assert!((view(&wb, cx).0 - (from.0 - way)).abs() < 0.5);
        still(cx, was, "with motion off");
        assert!(!wb.read_with(cx, |t, _| t.sections_move), "in one frame");
    }
}

#[gpui::test]
fn the_chosen_chat_is_in_front_of_the_one_that_passes_it(cx: &mut TestAppContext) {
    let (wb, cx) = in_the_right_chat(cx, 0.5);
    stand(&wb, cx, &SWAPPED);
    at(&wb, cx, -500.);
    looks_into(&wb, cx, 2, 0.5);
    at(&wb, cx, 0.);
    stand(&wb, cx, &PLUS);
    let mut passed = false;
    for ms in (0..=360).step_by(15) {
        at(&wb, cx, f64::from(ms));
        let bounds = |cx: View, name: &str| cx.debug_bounds(sel(name.into()));
        let chosen = bounds(cx, "win-1").expect("the chat is in view").center();
        if bounds(cx, "win-30").is_some_and(|other| other.contains(&chosen)) {
            passed = true;
            cx.simulate_click(chosen, Default::default());
            assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1), "{ms}");
        }
    }
    assert!(passed);
}

fn toggles_full_screen(wb: &Entity<Workbench>, cx: View, chat: WinId) {
    wb.update_in(cx, |t, w, cx| t.toggle_expand(chat, w, cx));
    draw(cx);
}

fn box_of(cx: View, name: &str) -> [f32; 4] {
    let b = cx.debug_bounds(sel(name.into())).expect("it is in view");
    [b.left(), b.top(), b.right(), b.bottom()].map(f32::from)
}

fn same_box(now: [f32; 4], was: [f32; 4], when: &str) {
    let off = now.iter().zip(was).map(|(a, b)| (a - b).abs());
    assert!(off.fold(0., f32::max) <= 0.5, "{when}: {was:?} {now:?}");
}

#[gpui::test]
fn in_full_screen_the_chat_stays_where_it_is_while_places_change(cx: &mut TestAppContext) {
    let (wb, cx) = in_the_right_chat(cx, 0.5);
    let small = chat_30(cx);
    toggles_full_screen(&wb, cx, 30);
    at(&wb, cx, -100.);
    let full = box_of(cx, "win-30");
    let call = sends(&wb, cx, "go on");
    answer_comes(&wb, cx, &call, [32, 33]);
    for (from, places) in [(0., SWAPPED), (1000., PLUS)] {
        at(&wb, cx, from);
        stand(&wb, cx, &places);
        for frame in 0..=10 {
            let ms = from + CLOCK * f64::from(frame) / 10.;
            at(&wb, cx, ms);
            same_box(box_of(cx, "win-30"), full, &format!("{places:?}, {ms} ms"));
        }
        assert!(!wb.read_with(cx, |t, _| t.sections_move));
    }
    toggles_full_screen(&wb, cx, 30);
    at(&wb, cx, 3000.);
    still(cx, small, "back in its own size");
}

#[gpui::test]
fn full_screen_opens_the_same_way_while_places_change(cx: &mut TestAppContext) {
    let mut opened = vec![];
    for swap in [-1000., -120.] {
        let (wb, cx) = in_the_right_chat(cx, 0.5);
        let small = chat_30(cx);
        at(&wb, cx, swap);
        stand(&wb, cx, &SWAPPED);
        at(&wb, cx, 0.);
        toggles_full_screen(&wb, cx, 30);
        let boxes = [0., 60., 120., 240., 600.].map(|ms| {
            at(&wb, cx, ms);
            box_of(cx, "win-30")
        });
        opened.push(boxes);
        toggles_full_screen(&wb, cx, 30);
        at(&wb, cx, 3000.);
        still(cx, small, "back in its own size");
    }
    for (now, was) in opened[1].iter().zip(opened[0]) {
        same_box(*now, was, "opened on the way");
    }
}

#[gpui::test]
fn only_the_change_of_places_starts_the_glide_and_only_once(cx: &mut TestAppContext) {
    for answer_first in [true, false] {
        let (wb, cx) = in_the_right_chat(cx, 0.5);
        looks_into(&wb, cx, 2, 0.5);
        let rests = |wb: &Entity<Workbench>, cx: View, from, what| {
            assert_eq!(view(wb, cx), from, "{what}");
            assert!(!wb.read_with(cx, |t, _| t.sections_move), "{what}");
        };
        let from = view(&wb, cx);
        let call = sends(&wb, cx, "in the middle");
        answer_comes(&wb, cx, &call, [3, 4]);
        stand(&wb, cx, &PLUS);
        rests(&wb, cx, from, "a send in the middle chat");

        looks_into(&wb, cx, 31, 0.5);
        let (was, from) = (chat_30(cx), view(&wb, cx));
        cx.simulate_keystrokes("enter");
        cx.simulate_input("half a word");
        draw(cx);
        rests(&wb, cx, from, "typing");
        cx.simulate_keystrokes("ctrl-a delete escape");
        let call = sends(&wb, cx, "go on");
        rests(&wb, cx, from, "a send that is on its way");

        at(&wb, cx, 0.);
        if answer_first {
            answer_comes(&wb, cx, &call, [32, 33]);
            rests(&wb, cx, from, "its answer");
        }
        stand(&wb, cx, &SWAPPED);
        at(&wb, cx, 90.);
        stand(&wb, cx, &SWAPPED);
        if !answer_first {
            answer_comes(&wb, cx, &call, [32, 33]);
        }
        let way = 0.5 * (section(&wb, cx, 1).x - section(&wb, cx, 30).x);
        for ms in [90., 180., 270., 360.] {
            at(&wb, cx, ms);
            let (x, want) = (view(&wb, cx).0, from.0 + way * part(ms));
            assert!((x - want).abs() < 0.5, "{answer_first} at {ms}: {x} {want}");
            still(cx, was, "all the way");
        }
        assert!(!wb.read_with(cx, |t, _| t.sections_move), "one glide");
    }
}

#[gpui::test]
fn a_swap_from_another_window_keeps_the_chosen_chat_still(cx: &mut TestAppContext) {
    let (wb, cx) = in_the_right_chat(cx, 0.5);
    let (was, from) = (chat_30(cx), view(&wb, cx));
    at(&wb, cx, 0.);
    stand(&wb, cx, &[(1, 4), (20, 1), (30, 2), (40, 3), (50, 0)]);
    at(&wb, cx, 180.);
    assert_eq!(view(&wb, cx), from, "others swap");
    still(cx, was, "others swap");
    at(&wb, cx, 1000.);
    stand(&wb, cx, &[(1, 4), (20, 1), (30, 3), (40, 2), (50, 0)]);
    for ms in [1000., 1090., 1180., 1300., 1360.] {
        at(&wb, cx, ms);
        still(cx, was, "it is moved itself");
        let up = from.1 - view(&wb, cx).1;
        let way = section(&wb, cx, 30).y - section(&wb, cx, 40).y;
        assert!(
            (up - 0.5 * way * part(ms - 1000.)).abs() < 0.6,
            "{ms}: {up}"
        );
    }
}

#[gpui::test]
fn the_hand_stops_the_view_and_the_chats_go_on_to_their_places(cx: &mut TestAppContext) {
    type Hand = fn(&mut Workbench, &mut gpui::Context<Workbench>);
    let hands: [(&str, Hand); 3] = [
        ("a pan", |t, cx| t.pan_by(30., -20., cx)),
        ("a key", |t, cx| t.pan_key(30., -20., cx)),
        ("a zoom", |t, cx| t.set_zoom(0.4, point(400., 300.), cx)),
    ];
    for (what, hand) in hands {
        let (wb, cx) = in_the_right_chat(cx, 0.5);
        let from = view(&wb, cx);
        let way = section(&wb, cx, 30).x - section(&wb, cx, 1).x;
        at(&wb, cx, 0.);
        stand(&wb, cx, &SWAPPED);
        at(&wb, cx, 180.);
        let half = view(&wb, cx);
        assert!((half.0 - from.0 - 0.25 * way).abs() < 0.5, "{half:?}");
        let on_screen = |cx: View| {
            let c = wb.read_with(cx, |t, _| t.drawn_camera());
            (c.pan.x + 100. * c.zoom, c.pan.y + 100. * c.zoom)
        };
        wb.update(cx, hand);
        advance_keys(cx);
        let rests = on_screen(cx);
        if what != "a zoom" {
            let by = (half.0 + 50. + 30., half.1 + 50. - 20.);
            assert!(near(rests, by), "{what}: {rests:?} {by:?}");
        }
        let stands = |cx: View| {
            let (r, c) = (
                section(&wb, cx, 30),
                wb.read_with(cx, |t, _| t.drawn_camera()),
            );
            c.pan.x + r.x * c.zoom
        };
        at(&wb, cx, 270.);
        assert_eq!(on_screen(cx), rests, "{what}: the view stays");
        assert!(
            wb.read_with(cx, |t, _| t.sections_move),
            "{what}: they go on"
        );
        at(&wb, cx, 360.);
        assert_eq!(on_screen(cx), rests, "{what}: the view stays");
        assert!(!wb.read_with(cx, |t, _| t.sections_move), "{what}: arrived");
        let (chat, end) = (seen(cx, "chat-section-30"), stands(cx));
        if let Some((x, _)) = chat {
            assert!((x - end).abs() < 1., "{what}: {x} {end}");
        }
    }
}

fn advance_keys(cx: View) {
    for _ in 0..60 {
        draw(cx);
    }
}

#[gpui::test]
fn a_second_send_starts_from_where_things_are(cx: &mut TestAppContext) {
    let zoom_with_both_in_sight = 0.23;
    let (wb, cx) = in_the_right_chat(cx, zoom_with_both_in_sight);
    let (was, from) = (chat_30(cx), view(&wb, cx));
    let way = zoom_with_both_in_sight * (section(&wb, cx, 30).x - section(&wb, cx, 1).x);
    at(&wb, cx, 0.);
    stand(&wb, cx, &SWAPPED);
    at(&wb, cx, 180.);
    stand(&wb, cx, &PLUS);
    for ms in [180., 270., 360., 450., 540.] {
        at(&wb, cx, ms);
        let want = from.0 + mix(0.5 * way, 0., part(ms - 180.));
        let x = view(&wb, cx).0;
        assert!((x - want).abs() < 0.5, "back at {ms}: {x} {want}");
        still(cx, was, "back");
    }
    assert_eq!(view(&wb, cx), from);

    at(&wb, cx, 1000.);
    stand(&wb, cx, &SWAPPED);
    at(&wb, cx, 1180.);
    let (other, there) = (seen(cx, "win-1").unwrap(), view(&wb, cx));
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.select(Some(2));
    });
    stand(&wb, cx, &PLUS);
    at(&wb, cx, 1180.);
    let now = view(&wb, cx);
    assert!((now.0 - there.0).abs() < 0.5, "no jump: {there:?} {now:?}");
    for ms in [1270., 1360., 1450., 1540.] {
        at(&wb, cx, ms);
        let now = seen(cx, "win-1").unwrap();
        assert!((now.0 - other.0).abs() <= 1., "{ms}: {other:?} {now:?}");
    }
}

#[gpui::test]
fn a_chat_that_grows_on_the_way_is_followed_to_where_it_ends(cx: &mut TestAppContext) {
    let (wb, cx) = in_the_right_chat(cx, 0.5);
    let own = [plain(1, 368., 112.), plain(30, 368., 2000.)];
    stored_canvas(&wb, cx, &own);
    at(&wb, cx, -500.);
    let (was, from) = (chat_30(cx), view(&wb, cx));
    let stood = section(&wb, cx, 30).x;
    at(&wb, cx, 0.);
    stand(&wb, cx, &SWAPPED);
    at(&wb, cx, 120.);
    let on_the_way = from.0 + 0.5 * (stood + 444.) * part(120.);
    assert!((view(&wb, cx).0 - on_the_way).abs() < 0.5);
    let mut wider = own.to_vec();
    wider[1].w += 200.;
    stored_canvas(&wb, cx, &wider);
    let ends = section(&wb, cx, 30);
    assert_eq!((ends.x, ends.w), (-544., 1088.), "it grows to both sides");
    for ms in [120., 200., 280., 360., 480.] {
        at(&wb, cx, ms);
        still(cx, was, &format!("at {ms}"));
    }
    let (end, want) = (view(&wb, cx).0, from.0 + 0.5 * (stood - ends.x));
    assert!((end - want).abs() < 0.5, "{end} {want}");
    assert!(!wb.read_with(cx, |t, _| t.sections_move));
}

fn shown(wb: &Entity<Workbench>, cx: View) -> crate::canvas::motion::Shown {
    wb.update(cx, |t, _| {
        let rects = t.scene.windows.iter().map(|w| (w.id, w.rect)).collect();
        let now = t.now_ms();
        t.motion.show(&t.scene, rects, now, glide_ms)
    })
}

#[gpui::test]
fn a_new_chat_shows_in_the_middle_and_the_view_goes_straight_to_it(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let four = [(1, 0), (20, 1), (30, 2), (40, 3)];
    let (wb, cx) = chats(cx, LARGE, &four);
    wb.update(cx, |t, cx| t.pan_by(-600., 0., cx));
    GLIDES.set(true);
    advance_chats(cx, 3.);
    at(&wb, cx, 0.);
    let mut last = view(&wb, cx).0;
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: None,
        message_id: None,
        options: Default::default(),
        repos: None,
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let chat = said(60, None, Role::User, "a new chat");
            l.model.on_response(&made, Ok(json!(chat)));
        });
    });
    draw(cx);
    at(&wb, cx, 20.);
    stand(&wb, cx, &[(60, 0), (20, 1), (30, 2), (40, 3), (1, 4)]);
    let place = rect_of(&wb, cx, 60);
    assert_eq!(middle_of(place), (0., 0.));
    let end = wb.read_with(cx, |t, _| t.target_camera().pan.x);
    for ms in (20..=420).step_by(20) {
        at(&wb, cx, f64::from(ms));
        let now = shown(&wb, cx);
        let drawn = now.rects.iter().find(|(id, _)| *id == 60);
        assert_eq!(drawn, Some(&(60, place)), "it flies nowhere: {ms}");
        let now = view(&wb, cx).0;
        assert!(now >= last - 0.5, "it never turns back: {ms}: {last} {now}");
        last = now;
    }
    assert!((last - end).abs() < 0.5, "{last} {end}");
    let seen = wb.read_with(cx, |t, _| t.drawn_camera().visible(t.last_canvas.unwrap()));
    assert!(
        seen.x < place.x && seen.x + seen.w > place.x + place.w,
        "{seen:?}"
    );
}

#[gpui::test]
fn a_chat_that_leaves_fades_first_and_one_that_comes_fades_in_later(cx: &mut TestAppContext) {
    let (wb, cx) = in_the_right_chat(cx, 0.4);
    let fades = |cx: View, chat: WinId| {
        let now = shown(&wb, cx);
        let there = now.rects.iter().any(|(id, _)| *id == chat);
        there.then(|| now.look.get(&chat).map_or(1., |l| l.opacity))
    };
    at(&wb, cx, 0.);
    let mut left = node(50, None, Role::User);
    left.content.off_canvas = true;
    let updated = |node| Incoming::msg(ServerMsg::event(Event::NodeUpdated { node }));
    wb.update_in(cx, |t, w, cx| {
        let made = said(60, None, Role::User, "a new chat");
        let canvas = list(&[(1, 0), (20, 1), (30, 2), (40, 3), (60, 4)]);
        let all = [
            updated(left),
            Incoming::msg(ServerMsg::event(Event::NodeCreated { node: made })),
            Incoming::msg(ServerMsg::event(Event::CanvasChatsUpdated { canvas })),
        ];
        t.hear(w, cx, all);
    });
    for (part, gone, new) in [
        (0., Some(1.), 0.),
        (0.2, Some(1. - 0.2 / 0.45), 0.),
        (0.3, Some(1. - 0.3 / 0.45), 0.),
        (0.44, Some(1. - 0.44 / 0.45), 0.2),
        (0.5, None, 0.2 / 0.7),
        (0.65, None, 0.5),
        (1., None, 1.),
    ] {
        at(&wb, cx, CLOCK * part);
        let close = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() < 0.01,
            (a, b) => a == b,
        };
        let now = (fades(cx, 50), fades(cx, 60));
        assert!(close(now.0, gone), "leaves, at {part}: {now:?}");
        assert!(close(now.1, Some(new)), "comes, at {part}: {now:?}");
    }
    assert!(!wb.read_with(cx, |t, _| t.sections_move));
}
