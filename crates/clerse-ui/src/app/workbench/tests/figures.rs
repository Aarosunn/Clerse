use super::*;
use crate::fixtures::figures::{ADDER, SEARCH, TREE};
use clerse_protocol::{ViewItem, ViewKind, ViewState};

const HERE: &str = "figure-4-0.1";
const TREE_BLOCK: &str = "1a89a2a552c0d941.0";
const ADDER_BLOCK: &str = "b86e2b42c71214cc.0";

pub(super) fn source(reply: &str) -> &str {
    let from = reply.find("```ui\n").unwrap() + 6;
    let end = reply[from..].find("\n```").unwrap();
    &reply[from..from + end]
}

pub(super) fn open_with<'a>(
    text: &str,
    streaming: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(2300.), px(1200.)));
    let mut reply = said(4, Some(3), Role::Assistant, text);
    if streaming {
        reply.status = clerse_protocol::NodeStatus::Streaming;
    }
    for node in [said(3, Some(2), Role::User, "draw it"), reply] {
        let ev = ServerMsg::event(Event::NodeCreated { node });
        incoming(&wb, cx, Incoming::msg(ev));
    }
    cx.update(|w, _| w.activate_window());
    land_rows(&wb, cx);
    sent(&wb, cx);
    (wb, cx)
}

pub(super) fn pull_out(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let at = cx.debug_bounds(HERE).expect("the figure in the chat");
    drag_by(
        cx,
        at.origin + point(px(40.), px(20.)),
        point(px(1500.), px(120.)),
    );
    sent(wb, cx)
}

pub(super) fn made(wb: &Entity<Workbench>, cx: &mut VisualTestContext, create: &Call) -> ViewItem {
    let Call::ViewCreate { item, node_id, .. } = create else {
        panic!("{create:?}")
    };
    let view = clerse_protocol::View {
        node_id: *node_id,
        ..a_view(9, item.clone())
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.on_response(create, Ok(json!(view)));
        l.dirty = true;
    });
    draw(cx);
    item.clone()
}

fn is_out(cx: &mut VisualTestContext) -> bool {
    draw(cx);
    cx.debug_bounds(HERE).is_none()
}

#[gpui::test]
fn a_figure_pulled_out_of_a_reply_is_a_card_and_undo_puts_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let drawn = cx.debug_bounds(HERE).unwrap().size;
    let calls = pull_out(&wb, cx);
    let [
        create @ Call::ViewCreate {
            linked_id: None, ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    let item = made(&wb, cx, create);
    assert_eq!((item.kind, &*item.title), (ViewKind::Figure, "Insert 5"));
    assert_eq!(
        (item.node_id, item.path.as_deref()),
        (Some(4), Some(TREE_BLOCK))
    );
    assert_eq!(item.text.as_deref().map(str::trim), Some(source(TREE)));
    assert!(is_out(cx), "it is on the card, not in the chat");
    let card = rect_of(&wb, cx, crate::viewer::view_win(9));
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    assert!(
        (card.w - (f32::from(drawn.width) / zoom + 28.)).abs() < 1.,
        "{card:?}"
    );
    sent(&wb, cx);
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert!(undo.contains(&Call::ViewDelete { view_id: 9 }), "{undo:?}");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::ViewDeleted { view_id: 9 });
        l.dirty = true;
    });
    assert!(!is_out(cx), "it is back in its reply");
}

#[gpui::test]
fn a_closed_figure_is_back_in_its_reply_and_comes_out_as_the_same_card(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(ADDER, false, cx);
    let calls = pull_out(&wb, cx);
    let mut item = made(&wb, cx, &calls[0]);
    item.text = Some("root = Stat(\"Changed\", 1)".into());
    for (state, out) in [
        (ViewState::Closed, false),
        (ViewState::Minimised, true),
        (ViewState::Closed, false),
    ] {
        let view = clerse_protocol::View {
            state,
            node_id: Some(4),
            ..a_view(9, item.clone())
        };
        view_answer(&wb, cx, view);
        assert_eq!(is_out(cx), out, "{state:?}");
    }
    sent(&wb, cx);
    let again = pull_out(&wb, cx);
    let opens = |c: &Call| {
        matches!(
            c,
            Call::ViewUpdate {
                view_id: 9,
                state: Some(ViewState::Open),
                item: None,
                ..
            }
        )
    };
    assert!(again.iter().any(opens), "{again:?}");
    assert!(!again.iter().any(|c| matches!(c, Call::ViewCreate { .. })));
}

#[gpui::test]
fn the_buttons_of_a_walkthrough_do_not_take_it_out(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(SEARCH, false, cx);
    let next = cx.debug_bounds("on-4-1-0-1-0").expect("a way on");
    drag_by(cx, next.center(), point(px(1500.), px(120.)));
    assert_eq!(sent(&wb, cx), []);
    assert!(!is_out(cx));
    assert_eq!(pull_out(&wb, cx).len(), 1, "the rest of it does");
}

#[gpui::test]
fn a_button_that_leads_nowhere_does_not_take_a_walkthrough_out(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(SEARCH, false, cx);
    let [figure, on] = [HERE, "on-4-1-0-1-0"].map(|s| cx.debug_bounds(s).unwrap());
    let back = point(figure.left() + on.size.width, on.center().y);
    drag_by(cx, back, point(px(1500.), px(120.)));
    assert_eq!(sent(&wb, cx), []);
    assert!(!is_out(cx));
}

#[gpui::test]
fn the_buttons_work_on_a_card_at_every_zoom_and_do_not_move_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(SEARCH, false, cx);
    let calls = pull_out(&wb, cx);
    made(&wb, cx, &calls[0]);
    let card = crate::viewer::view_win(9);
    let row = crate::chat::window::RowId::new(0, crate::chat::window::RowKind::Other, 0);
    let mut leads = vec![];
    for zoom in [1., 0.5, 2.] {
        wb.update(cx, |t, cx| {
            (t.glide, t.camera_auto) = (None, false);
            t.camera.zoom = zoom;
            let r = t.scene.windows.iter().find(|w| w.id == card).unwrap().rect;
            t.camera.pan = point(-r.x * zoom + 100., -r.y * zoom + 100.);
            cx.notify();
        });
        draw(cx);
        sent(&wb, cx);
        let before = rect_of(&wb, cx, card);
        let button = |cx: &mut VisualTestContext, side: &str| {
            let name = sel(format!("{side}-{row}--0"));
            cx.debug_bounds(name)
        };
        let on = button(cx, "on").expect("a way on");
        drag_by(cx, on.center(), point(px(200.), px(120.)));
        assert_eq!(rect_of(&wb, cx, card), before, "{zoom}");
        click(cx, on.origin + point(px(1.), px(1.)));
        draw(cx);
        assert_eq!(sent(&wb, cx), [], "{zoom}");
        leads.push((button(cx, "back").is_some(), on.size.width));
        let back = button(cx, "back").unwrap();
        click(cx, back.center());
        draw(cx);
    }
    assert!(leads.iter().all(|l| l.0) && leads[1].1 < leads[0].1 && leads[0].1 < leads[2].1);
}

#[gpui::test]
fn a_figure_that_still_forms_stays_in_the_chat(cx: &mut TestAppContext) {
    let end = TREE.find("tree = ").unwrap();
    let (wb, cx) = open_with(&TREE[..end], true, cx);
    for _ in 0..30 {
        cx.next_frame();
    }
    assert_eq!(pull_out(&wb, cx), []);
    let said = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(said, "once this drawing is finished");
}

fn drag_from(sel: &'static str, by: (f32, f32), m: Modifiers, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(sel).expect("the figure in the chat").origin + point(px(40.), px(20.));
    let to = at + point(px(by.0), px(by.1));
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    cx.run_until_parked();
}

fn creates(calls: &[Call]) -> Vec<&Call> {
    let made = |c: &&Call| matches!(c, Call::ViewCreate { .. });
    calls.iter().filter(made).collect()
}

#[gpui::test]
fn ctrl_dragging_on_a_figure_still_takes_the_whole_reply(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    drag_from(HERE, (1500., 120.), Modifiers::control(), cx);
    let calls = sent(&wb, cx);
    let [Call::ViewCreate { item, .. }] = creates(&calls)[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(
        (item.kind, item.text.as_deref()),
        (ViewKind::Note, Some(TREE))
    );
}

#[gpui::test]
fn a_block_dragged_again_before_the_daemon_answers_has_one_card(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    assert_eq!(creates(&pull_out(&wb, cx)).len(), 1);
    advance_chats(cx, 1.);
    assert_eq!(creates(&pull_out(&wb, cx)).len(), 0);
    incoming(&wb, cx, Incoming::Closed("gone".into()));
    draw(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.on_connected());
    draw(cx);
    sent(&wb, cx);
    assert_eq!(creates(&pull_out(&wb, cx)).len(), 1, "the answer is lost");
}

#[gpui::test]
fn each_block_of_a_reply_has_a_card_of_its_own(cx: &mut TestAppContext) {
    const SECOND: &str = "figure-4-0.4";
    let text = format!("{TREE}\n\n{ADDER}");
    let (wb, cx) = open_with(&text, false, cx);
    wb.update(cx, |t, _| t.camera.pan.y = -300.);
    land_rows(&wb, cx);
    drag_from(SECOND, (1500., 120.), Modifiers::default(), cx);
    let calls = sent(&wb, cx);
    let item = made(&wb, cx, &calls[0]);
    assert_eq!(item.path.as_deref(), Some(ADDER_BLOCK));
    assert_eq!(item.text.as_deref().map(str::trim), Some(source(ADDER)));
    assert!(
        cx.debug_bounds(SECOND).is_none(),
        "the second is on its card"
    );
    assert!(!is_out(cx), "the first stays");
}

#[gpui::test]
fn after_a_restart_the_card_and_the_empty_place_are_there(cx: &mut TestAppContext) {
    let item = ViewItem {
        kind: ViewKind::Figure,
        title: "Insert 5".into(),
        node_id: Some(4),
        tool_use_id: None,
        path: Some(TREE_BLOCK.into()),
        text: Some(source(TREE).into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    for (state, out) in [(ViewState::Open, true), (ViewState::Closed, false)] {
        let (wb, cx) = open_with(TREE, false, cx);
        assert!(!is_out(cx));
        let view = clerse_protocol::View {
            state,
            node_id: Some(4),
            ..a_view(9, item.clone())
        };
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model
                .on_response(&Call::ViewList { project_id: 1 }, Ok(json!([view])));
            l.dirty = true;
        });
        draw(cx);
        let card = crate::viewer::view_win(9);
        let stands = |t: &Workbench, _: &_| t.scene.windows.iter().any(|w| w.id == card);
        assert_eq!((is_out(cx), wb.read_with(cx, stands)), (out, out));
        assert_eq!(goes_out(&wb, cx), [], "nothing opens by itself");
    }
}

#[gpui::test]
fn a_finished_figure_of_a_reply_that_goes_on_can_be_taken_out(cx: &mut TestAppContext) {
    let end = TREE.find("one step").unwrap();
    let (wb, cx) = open_with(&TREE[..end], true, cx);
    advance_chats(cx, 5.);
    let calls = pull_out(&wb, cx);
    made(&wb, cx, creates(&calls)[0]);
    assert!(is_out(cx));
    for (text, status) in [
        (&TREE[..end + 8], clerse_protocol::NodeStatus::Streaming),
        (TREE, clerse_protocol::NodeStatus::Done),
    ] {
        let mut node = said(4, Some(3), Role::Assistant, text);
        node.status = status;
        let ev = ServerMsg::event(Event::NodeUpdated { node });
        incoming(&wb, cx, Incoming::msg(ev));
        advance_chats(cx, 2.);
        assert!(is_out(cx), "{status:?}");
    }
}

#[gpui::test]
fn undoing_the_close_of_a_figure_takes_it_out_of_its_reply_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let calls = pull_out(&wb, cx);
    let item = made(&wb, cx, &calls[0]);
    let state = |state| clerse_protocol::View {
        state,
        node_id: Some(4),
        ..a_view(9, item.clone())
    };
    let closes = wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        crate::viewer::set_state(m, 9, ViewState::Closed, "close")
    });
    view_answer(&wb, cx, state(ViewState::Closed));
    assert!(!closes.is_empty() && !is_out(cx));
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    let opens = crate::viewer::state_call(9, ViewState::Open);
    assert_eq!(undo, [opens]);
    view_answer(&wb, cx, state(ViewState::Open));
    assert!(is_out(cx));
}

#[gpui::test]
fn a_figure_dropped_beside_its_chat_stands_in_its_section(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let chat = rect_of(&wb, cx, 1);
    let figure = cx.debug_bounds(HERE).unwrap();
    let beside = wb.read_with(cx, |t, _| {
        t.camera.pan.x + (chat.x + chat.w + 60.) * t.camera.zoom
    });
    let by = beside - f32::from(figure.origin.x) - 40.;
    drag_from(HERE, (by, 60.), Modifiers::default(), cx);
    let calls = sent(&wb, cx);
    made(&wb, cx, &calls[0]);
    super::sections::settle(&wb, cx);
    let placed = sent(&wb, cx);
    assert_eq!(sections_saved(&placed).len(), 1, "{placed:?}");
    let tiled = wb.read_with(cx, |t, _| {
        let card = crate::viewer::view_win(9);
        (t.scene.windows.iter()).any(|w| w.id == card && w.section.is_some())
    });
    assert!(tiled && is_out(cx));
    let undo = wb.update(cx, |t, _| t.live_mut().unwrap().model.undo());
    assert!(undo.contains(&Call::ViewDelete { view_id: 9 }), "{undo:?}");
    assert_eq!(sections_saved(&undo).len(), 1, "one step");
}

#[gpui::test]
fn in_full_screen_a_dragged_figure_goes_back_wherever_it_is_dropped(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    view_answer(&wb, cx, a_view(1, super::notes::note_item("a note")));
    super::sections::settle(&wb, cx);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Expand(1), w, cx));
    land_rows(&wb, cx);
    sent(&wb, cx);
    let (hidden, below) = wb.read_with(cx, |t, _| {
        let s = t.scene.sections.iter().find_map(|s| s.tiled.as_ref());
        let views = s.expect("a tiled section").views[0].tile();
        let own = t.scene.windows.iter().find(|w| w.id == 1).unwrap().rect;
        let on_screen = |x: f32, y: f32| {
            let c = t.camera;
            point(px(c.pan.x + x * c.zoom), px(c.pan.y + y * c.zoom))
        };
        let middle = on_screen(views.x + views.w / 2., views.y + views.h / 2.);
        (middle, on_screen(own.x + own.w / 2., own.y + own.h + 20.))
    });
    draw(cx);
    let full = cx.debug_bounds("win-1").expect("the chat");
    let corner = full.origin + point(px(30.), px(200.));
    let under = point(full.center().x, full.bottom() + px(30.));
    for (place, to, inside) in [
        ("the hidden Views window", hidden, true),
        ("under the chat's own place", below, true),
        ("a corner of the chat", corner, true),
        ("the strip under the chat", under, false),
    ] {
        assert_eq!(full.contains(&to), inside, "{place}: {to:?} in {full:?}");
        let figure = cx.debug_bounds(HERE).expect("the figure in the reply");
        let at = figure.origin + point(px(40.), px(20.));
        let m = Modifiers::default();
        cx.simulate_mouse_move(at, None, m);
        cx.simulate_mouse_down(at, MouseButton::Left, m);
        cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
        super::sections::settle(&wb, cx);
        assert!(wb.read_with(cx, |t, _| t.in_hand()), "{place}");
        let mark = cx.debug_bounds("landing-box").expect("where it lands");
        assert!(
            (mark.origin.x - figure.origin.x).abs() < px(1.)
                && (mark.origin.y - figure.origin.y).abs() < px(1.),
            "{place}: {mark:?}, not {figure:?}"
        );
        cx.simulate_mouse_up(to, MouseButton::Left, m);
        super::sections::settle(&wb, cx);
        assert_eq!(sent(&wb, cx), [], "{place}");
        assert!(!is_out(cx), "{place}");
        let still_full = wb.read_with(cx, |t, _| t.expanded_win());
        assert_eq!(still_full, Some(1), "{place}");
    }
}

#[gpui::test]
fn the_card_of_a_deleted_reply_stays_and_the_reply_comes_back_without_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let calls = pull_out(&wb, cx);
    made(&wb, cx, &calls[0]);
    let gone = ServerMsg::event(Event::NodeDeleted { node_id: 3 });
    incoming(&wb, cx, Incoming::msg(gone));
    draw(cx);
    let shown = wb.read_with(cx, |t, _| {
        let card = crate::viewer::view_win(9);
        let win = t.scene.windows.iter().find(|w| w.id == card);
        match win.map(|w| &w.body) {
            Some(Body::Figure { source, .. }) => source.trim().to_string(),
            other => panic!("{other:?}"),
        }
    });
    assert_eq!(shown, source(TREE));
    for node in [
        said(3, Some(2), Role::User, "draw it"),
        said(4, Some(3), Role::Assistant, TREE),
    ] {
        let ev = ServerMsg::event(Event::NodeCreated { node });
        incoming(&wb, cx, Incoming::msg(ev));
    }
    land_rows(&wb, cx);
    assert!(is_out(cx));
}

fn in_two_pieces(first: &str, then: &str) -> clerse_protocol::Node {
    let mut reply = said(4, Some(3), Role::Assistant, &format!("{first}{then}"));
    let tool =
        json!({"id": "t", "name": "Read", "input": {}, "result": "ok", "text_offset": first.len()});
    reply.content.tools = vec![serde_json::from_value(tool).unwrap()];
    reply
}

fn open_reply<'a>(
    reply: &clerse_protocol::Node,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = open_with("", false, cx);
    now_says(&wb, reply, None, cx);
    (wb, cx)
}

fn now_says(
    wb: &Entity<Workbench>,
    reply: &clerse_protocol::Node,
    edited: Option<&str>,
    cx: &mut VisualTestContext,
) {
    let mut node = reply.clone();
    node.content.display_text = edited.map(str::to_owned);
    let ev = ServerMsg::event(Event::NodeUpdated { node });
    incoming(wb, cx, Incoming::msg(ev));
    land_rows(wb, cx);
}

fn show_original(wb: &Entity<Workbench>, on: bool, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        match on {
            true => l.ui.reply_show_orig.insert(4),
            false => l.ui.reply_show_orig.remove(&4),
        };
        l.dirty = true;
    });
    land_rows(wb, cx);
}

fn closed(wb: &Entity<Workbench>, item: &ViewItem, cx: &mut VisualTestContext) {
    let view = clerse_protocol::View {
        state: ViewState::Closed,
        node_id: Some(4),
        ..a_view(9, item.clone())
    };
    view_answer(wb, cx, view);
    land_rows(wb, cx);
    sent(wb, cx);
}

fn places(cx: &mut VisualTestContext) -> Vec<&'static str> {
    const ALL: [&str; 8] = [
        HERE,
        "figure-4-0.2",
        "figure-4-0.3",
        "figure-4-0.4",
        "figure-4-0.5",
        "figure-4-1.0",
        "figure-4-1.1",
        "figure-4-1.2",
    ];
    draw(cx);
    let shown = |p: &&'static str| cx.debug_bounds(p).is_some();
    ALL.into_iter().filter(shown).collect()
}

#[gpui::test]
fn a_card_keeps_its_block_when_the_reply_is_edited_elsewhere(cx: &mut TestAppContext) {
    let reply = in_two_pieces("I look at the tree first.\n\n", TREE);
    let edited = reply.content.text.replace("first", "now");
    let (wb, cx) = open_reply(&reply, cx);
    assert_eq!(places(cx), ["figure-4-1.1"]);
    drag_from("figure-4-1.1", (1500., 120.), Modifiers::default(), cx);
    let calls = sent(&wb, cx);
    let item = made(&wb, cx, creates(&calls)[0]);
    assert!(places(cx).is_empty());
    now_says(&wb, &reply, Some(&edited), cx);
    for original in [false, true, false] {
        show_original(&wb, original, cx);
        assert!(places(cx).is_empty(), "original: {original}");
    }
    closed(&wb, &item, cx);
    for (original, place) in [(true, "figure-4-1.1"), (false, "figure-4-0.2")] {
        show_original(&wb, original, cx);
        assert_eq!(places(cx), [place]);
    }
    drag_from("figure-4-0.2", (1500., 120.), Modifiers::default(), cx);
    let again = sent(&wb, cx);
    assert!(creates(&again).is_empty(), "{again:?}");
    let same = |c: &Call| matches!(c, Call::ViewUpdate { view_id: 9, .. });
    assert!(again.iter().any(same), "{again:?}");
}

#[gpui::test]
fn another_figure_in_the_place_of_one_that_is_out_is_its_own(cx: &mut TestAppContext) {
    let reply = said(4, Some(3), Role::Assistant, &format!("{TREE}\n\n{ADDER}"));
    let only_adder = &ADDER[..ADDER.rfind("\n\n").unwrap()];
    let (wb, cx) = open_with(TREE, false, cx);
    let calls = pull_out(&wb, cx);
    let item = made(&wb, cx, &calls[0]);
    now_says(&wb, &reply, Some(only_adder), cx);
    assert_eq!(places(cx), [HERE], "the adder was never taken out");
    closed(&wb, &item, cx);
    let calls = pull_out(&wb, cx);
    let [Call::ViewCreate { item, .. }] = creates(&calls)[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(item.text.as_deref().map(str::trim), Some(source(ADDER)));
}

#[gpui::test]
fn a_figure_whose_own_text_was_edited_is_a_new_one(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let calls = pull_out(&wb, cx);
    made(&wb, cx, &calls[0]);
    let reply = said(4, Some(3), Role::Assistant, TREE);
    now_says(
        &wb,
        &reply,
        Some(&TREE.replace("Insert 5", "Insert five")),
        cx,
    );
    assert_eq!(places(cx), [HERE]);
    show_original(&wb, true, cx);
    assert!(places(cx).is_empty());
}

#[gpui::test]
fn two_equal_blocks_of_a_reply_are_told_apart(cx: &mut TestAppContext) {
    const SMALL: &str = "Look:\n\n```ui\nroot = Stat(\"Crates\", 128)\n```\n\n";
    let reply = in_two_pieces(SMALL, SMALL);
    let edited = reply.content.text.replacen("Look", "See", 1);
    let (wb, cx) = open_reply(&reply, cx);
    assert_eq!(places(cx), [HERE, "figure-4-1.1"]);
    drag_from("figure-4-1.1", (1500., 120.), Modifiers::default(), cx);
    let calls = sent(&wb, cx);
    let second = made(&wb, cx, creates(&calls)[0]);
    assert_eq!(places(cx), [HERE], "the other one stays");
    now_says(&wb, &reply, Some(&edited), cx);
    assert_eq!(
        places(cx),
        [HERE],
        "the second is out in the edited text too"
    );
    drag_from(HERE, (1500., 120.), Modifiers::default(), cx);
    let calls = sent(&wb, cx);
    let [Call::ViewCreate { item: first, .. }] = creates(&calls)[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(first.text, second.text);
    assert_ne!(first.path, second.path);
}

#[gpui::test]
fn equal_blocks_in_a_list_and_a_quote_are_told_apart(cx: &mut TestAppContext) {
    const SMALL: &str = "```ui\nroot = Stat(\"Crates\", 128)\n```";
    let within = |by: &str| SMALL.replace('\n', &format!("\n{by}"));
    let text = format!(
        "Look:\n\n{SMALL}\n\n- one\n\n  {}\n\n> {}\n",
        within("  "),
        within("> ")
    );
    let (wb, cx) = open_with(&text, false, cx);
    for (sel, nth) in [
        ("figure-4-0.3.0", ".2"),
        ("figure-4-0.2.0.1", ".1"),
        (HERE, ".0"),
    ] {
        drag_from(sel, (1500., 120.), Modifiers::default(), cx);
        let calls = sent(&wb, cx);
        let [Call::ViewCreate { item, .. }] = creates(&calls)[..] else {
            panic!("{sel}: {calls:?}")
        };
        let path = item.path.as_deref().unwrap();
        assert!(path.ends_with(nth), "{sel}: {path}");
        advance_chats(cx, 1.);
    }
}

fn copied(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    let reply = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let of = l.node_of_item.iter().find(|(_, n)| **n == 4).unwrap();
        of.0.1
    });
    wb.update(cx, |t, cx| t.copy_message(1, reply, cx));
    cx.read_from_clipboard().and_then(|c| c.text())
}

#[gpui::test]
fn copying_a_reply_gives_all_its_text_while_a_figure_is_out(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let calls = pull_out(&wb, cx);
    made(&wb, cx, &calls[0]);
    assert_eq!(copied(&wb, cx).as_deref(), Some(TREE));
}

#[gpui::test]
fn copying_an_edited_reply_gives_the_text_on_screen(cx: &mut TestAppContext) {
    let (wb, cx) = open_with("as it was", false, cx);
    let reply = said(4, Some(3), Role::Assistant, "as it was");
    now_says(&wb, &reply, Some("as edited"), cx);
    assert_eq!(copied(&wb, cx).as_deref(), Some("as edited"));
    show_original(&wb, true, cx);
    assert_eq!(copied(&wb, cx).as_deref(), Some("as it was"));
    show_original(&wb, false, cx);
    assert_eq!(copied(&wb, cx).as_deref(), Some("as edited"));
}

#[gpui::test]
fn switched_off_a_figure_is_its_text(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let (scope, key) = (String::from("global"), String::from("figures"));
    let asked = wb.update(cx, |t, _| t.live_mut().unwrap().model.on_connected());
    let get = Call::SettingsGet { scope, key };
    assert!(asked.contains(&get), "{asked:?}");
    let turn = |cx: &mut VisualTestContext, on: bool| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.on_response(&get, Ok(json!(on)));
            l.dirty = true;
        });
        draw(cx);
        cx.debug_bounds(HERE).is_some()
    };
    assert!(!turn(cx, false));
    assert!(turn(cx, true));
}

#[gpui::test]
fn switched_off_a_reply_in_the_hand_shows_its_figure_as_text_too(cx: &mut TestAppContext) {
    use crate::canvas::carrying::{Pull, Pulled};
    let (wb, cx) = open_with(TREE, false, cx);
    let what = Pulled {
        win: 1,
        item: 1,
        what: Pull::Stays(""),
    };
    for on in [true, false] {
        let mini = wb.update(cx, |t, _| {
            t.live_mut().unwrap().model.figures = Some(on);
            t.pulled_window(&what, (400., 300.)).unwrap()
        });
        assert_eq!(mini.draws_figures, on);
    }
}

#[gpui::test]
fn a_figure_on_its_card_is_text_in_both_places_while_figures_are_off(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(TREE, false, cx);
    let calls = pull_out(&wb, cx);
    made(&wb, cx, &calls[0]);
    sent(&wb, cx);
    for on in [true, false, true] {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.figures = Some(on);
            l.dirty = true;
        });
        draw(cx);
        let draws = wb.read_with(cx, |t, cx| {
            let card = crate::viewer::view_win(9);
            [1, card].map(|w| t.windows[&w].read(cx).draws_figures)
        });
        assert_eq!(draws, [on, on]);
        assert!(
            cx.debug_bounds(HERE).is_none(),
            "nothing to drag in the reply"
        );
    }
    assert_eq!(sent(&wb, cx), [], "the card itself is not changed");
}

const AMID: &str = "figure-4-0.61";

fn scroll_chat(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    to: impl Fn(&gpui::ScrollHandle) -> Pixels,
) {
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, cx| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), to(&w.scroll)));
            cx.notify();
        });
    });
    land_rows(wb, cx);
}

fn figure_in_chat(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> [gpui::Bounds<Pixels>; 2] {
    let chat = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.bounds());
    [cx.debug_bounds(AMID).expect("the figure is built"), chat]
}

#[gpui::test]
fn the_box_for_a_held_figures_own_place_covers_only_what_the_chat_shows(cx: &mut TestAppContext) {
    let around = "a line\n\n".repeat(60);
    let (wb, cx) = open_with(&format!("{around}{ADDER}\n\n{around}"), false, cx);
    let m = Modifiers::default();
    for zoom in [1., 0.5] {
        wb.update(cx, |t, cx| {
            (t.glide, t.camera_auto) = (None, false);
            let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap().rect;
            t.camera.zoom = zoom;
            t.camera.pan = point(200. - chat.x * zoom, 150. - chat.y * zoom);
            cx.notify();
        });
        land_rows(&wb, cx);
        scroll_chat(&wb, cx, |s| -s.max_offset().y / 2.);
        let sliver = px(6. * zoom);
        let least = px(24. * zoom);
        for part in [
            "all",
            "its end",
            "its start",
            "a sliver above",
            "a sliver below",
        ] {
            for _ in 0..3 {
                let [figure, chat] = figure_in_chat(&wb, cx);
                let by = match part {
                    "all" => chat.center().y - figure.center().y,
                    "its end" => chat.top() - figure.center().y,
                    "its start" => chat.bottom() - figure.center().y,
                    "a sliver above" => chat.top() + sliver - figure.bottom(),
                    _ => chat.bottom() - sliver - figure.top(),
                };
                scroll_chat(&wb, cx, |s| s.offset().y + by);
            }
            let [figure, chat] = figure_in_chat(&wb, cx);
            let (top, bottom) = match part {
                "all" => (figure.top(), figure.bottom()),
                "its end" => (chat.top(), figure.bottom()),
                "its start" => (figure.top(), chat.bottom()),
                "a sliver above" => (chat.top(), chat.top() + least),
                _ => (chat.bottom() - least, chat.bottom()),
            };
            let seen = figure.intersect(&chat);
            let at = point(seen.left() + seen.size.width * 0.75, seen.center().y);
            let aside = at + point(px(12.), px(0.));
            cx.simulate_mouse_move(at, None, m);
            cx.simulate_mouse_down(at, MouseButton::Left, m);
            cx.simulate_mouse_move(aside, Some(MouseButton::Left), m);
            super::sections::settle(&wb, cx);
            let mark = cx.debug_bounds("landing-box").expect("its own place");
            let near = |a: Pixels, b: Pixels| (a - b).abs() < px(1.);
            assert!(
                near(mark.top(), top)
                    && near(mark.bottom(), bottom)
                    && near(mark.left(), figure.left())
                    && near(mark.right(), figure.right()),
                "{part} at {zoom}: {mark:?}, not {top:?} to {bottom:?} of {figure:?} in {chat:?}"
            );
            cx.simulate_mouse_up(aside, MouseButton::Left, m);
            super::sections::settle(&wb, cx);
            assert_eq!(creates(&sent(&wb, cx)).len(), 0, "{part}: it went home");
        }
    }
}

#[gpui::test]
fn the_box_for_a_held_replys_own_place_covers_only_what_the_chat_shows(cx: &mut TestAppContext) {
    let around = "a line\n\n".repeat(60);
    let (wb, cx) = open_with(&format!("{around}{ADDER}\n\n{around}"), false, cx);
    scroll_chat(&wb, cx, |s| -s.max_offset().y / 2.);
    let [figure, chat] = figure_in_chat(&wb, cx);
    let m = Modifiers::control();
    let at = figure.center();
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.simulate_mouse_move(at + point(px(12.), px(0.)), Some(MouseButton::Left), m);
    super::sections::settle(&wb, cx);
    let mark = cx.debug_bounds("landing-box").expect("its own place");
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(1.);
    assert!(
        near(mark.top(), chat.top()) && near(mark.bottom(), chat.bottom()),
        "{mark:?} in {chat:?}"
    );
    cx.simulate_mouse_up(at, MouseButton::Left, m);
}
