use super::*;
use std::cell::Cell;
use std::rc::Rc;

use crate::canvas::camera::{ZOOM_HOME, start_camera};
use crate::canvas::layout::NEW_CHAT;

#[gpui::test]
fn a_replayed_turn_keeps_the_full_composer_on_its_window(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(Model::new("/w"), w, cx));
    cx.run_until_parked();
    play_tape(&wb, cx, "stream-allow.ndjson");
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
    assert_eq!(full_windows(&wb, cx), vec![1]);
}

pub(super) fn start_turn(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("enter");
    cx.simulate_input("plan");
    cx.simulate_keystrokes("enter");
    let calls = sent(wb, cx);
    let mut reply = node(4, Some(3), Role::Assistant);
    reply.status = clerse_protocol::NodeStatus::Streaming;
    let started = clerse_protocol::TurnStarted {
        user_node: node(3, Some(2), Role::User),
        assistant_node: reply,
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&calls[0], Ok(json!(started)));
        });
    });
    draw(cx);
}

fn stream_lines(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let delta = Event::AssistantDelta {
        node_id: 4,
        text: "a line\n\n".repeat(80),
        offset: None,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(delta)));
    draw(cx);
    advance_chats(cx, 3.);
}

fn follow_state(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (bool, Pixels, Pixels) {
    wb.read_with(cx, |t, cx| {
        let w = t.windows[&1].read(cx);
        let s = &w.scroll;
        (w.follow_tail, s.offset().y, s.max_offset().y)
    })
}

#[gpui::test]
fn a_sent_turn_keeps_following_its_reply_past_the_window_bottom(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    start_turn(&wb, cx);
    let (selected, followed) = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        (m.selected, m.followed)
    });
    assert_eq!(selected, Some(4), "the reply is selected");
    assert_eq!(followed, None, "the view took the follow, once");
    stream_lines(&wb, cx);
    let (follow, off, max) = follow_state(&wb, cx);
    assert!(max > px(0.), "the reply overflows the window");
    assert!(follow, "the window still follows the stream");
    assert_eq!(off, -max, "scrolled to the reply's end");
}

#[gpui::test]
fn moving_onto_a_streaming_reply_does_not_follow_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    start_turn(&wb, cx);
    stream_lines(&wb, cx);
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, _| {
            w.follow_tail = false;
            w.scroll.set_offset(point(px(0.), px(0.)));
        });
    });
    for key in ["k", "j"] {
        cx.simulate_keystrokes(key);
        draw(cx);
    }
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected),
        Some(4),
        "back on the reply"
    );
    assert!(!follow_state(&wb, cx).0, "not following");
    stream_lines(&wb, cx);
    let (follow, off, max) = follow_state(&wb, cx);
    assert!(!follow, "still not following");
    assert!(
        off > -max,
        "the new lines did not pull the view down: {off:?} vs {max:?}"
    );
}

#[gpui::test]
fn the_streaming_window_is_brought_into_view(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(Model::new("/w"), w, cx));
    cx.run_until_parked();
    play_tape_drawn(&wb, cx, "long-stream.ndjson", 0..200, 10);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let m = &mut l.model;
            let live =
                |n: &&clerse_protocol::Node| n.status == clerse_protocol::NodeStatus::Streaming;
            let reply = m.nodes.iter().find(live).expect("a reply streams").id;
            assert_ne!(m.selected, Some(reply));
            m.select(Some(reply));
            l.dirty = true;
        });
    });
    draw(cx);
    let (w, h) = cx.update(|w, _| size_f(w.viewport_size()));
    let c = chrome::canvas_rect(w, h);
    wb.read_with(cx, |t, _| {
        let sel = t.scene.selected.expect("a selected window");
        let win = t.scene.windows.iter().find(|w| w.id == sel).unwrap();
        assert!(win.status.live(), "the streaming window is selected");
        let pan = (t.camera.pan.x, t.camera.pan.y);
        assert_eq!(
            reveal(win.rect, pan, t.camera.zoom, c, t.scene.minimap),
            (0., 0.),
            "fully in view: {:?} at {:?}",
            win.rect,
            t.camera.pan
        );
        assert_ne!(t.camera.pan.y, 0., "it had to pan");
    });
}

#[gpui::test]
fn text_typed_before_the_composer_window_appears_is_kept(cx: &mut TestAppContext) {
    let mut m = Model::new("/w");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([])));
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    assert_eq!(wb.read_with(cx, |t, _| t.composer_win), None);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let p = Project {
                id: 1,
                path: "/w".into(),
                name: "w".into(),
                created_at: 0,
                ..Default::default()
            };
            let add = Call::ProjectAdd {
                path: "/w".into(),
                collection_id: None,
            };
            l.model.on_response(&add, Ok(json!(p)));
            l.model
                .on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
        });
        t.input.update(cx, |i, _| i.fill("hello".into()));
    });
    cx.run_until_parked();
    let (vw, vh) = cx.update(|w, _| size_f(w.viewport_size()));
    let c = chrome::canvas_rect(vw, vh);
    wb.read_with(cx, |t, cx| {
        assert_eq!(t.composer_win, Some(crate::derive::EMPTY_WIN));
        assert_eq!(t.input.read(cx).text().to_string(), "hello");
        let win = t.scene.windows.iter().find(|w| w.id == EMPTY_WIN).unwrap();
        let section = t.scene.sections[0].rect;
        let (hw, hh) = NEW_CHAT;
        assert_eq!((win.rect.w, win.rect.h), (hw, hh));
        assert_eq!(t.target_camera().zoom, ZOOM_HOME);
        let (start, _) = start_camera(section, c, None);
        assert_eq!((t.target_camera().pan.x, t.target_camera().pan.y), start);
    });
    wb.update(cx, |t, cx| t.set_zoom(2., point(400., 300.), cx));
    cx.simulate_keystrokes("0");
    cx.run_until_parked();
    wb.read_with(cx, |t, _| assert_eq!(t.target_camera().zoom, 1.));
}

fn empty_project(
    cx: &mut TestAppContext,
    (w, h): (f32, f32),
    layout_first: bool,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new("/w");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([])));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(w), px(h)));
    let add = Call::ProjectAdd {
        path: "/w".into(),
        collection_id: None,
    };
    let p = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        ..Default::default()
    };
    let nodes = (Call::NodeList { project_id: 1 }, json!([]));
    let camera = json!({"x": 900., "y": 900., "zoom": 0.4});
    let layout = json!({"camera": camera});
    let layout = (Call::CanvasGet { project_id: 1 }, layout);
    let mut answers = vec![nodes, layout];
    if layout_first {
        answers.reverse();
    }
    answers.insert(0, (add, json!(p)));
    for (call, answer) in answers {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.on_response(&call, Ok(answer));
            });
        });
        draw(cx);
    }
    (wb, cx)
}

fn at_the_start(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Rect, f32) {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let chat = t.scene.windows[0].rect;
        let cam = t.target_camera();
        let want = start_camera(t.scene.sections[0].rect, t.last_canvas.unwrap(), None);
        assert_eq!(((cam.pan.x, cam.pan.y), cam.zoom), want);
        (chat, cam.zoom)
    })
}

#[gpui::test]
fn an_empty_project_starts_whole_and_stays_so_through_resizes_and_the_first_message(
    cx: &mut TestAppContext,
) {
    for layout_first in [false, true] {
        let (wb, cx) = empty_project(cx, (896., 561.), layout_first);
        let (chat, zoom) = at_the_start(&wb, cx);
        assert_eq!((chat.w, chat.h), NEW_CHAT);
        assert!((zoom - 0.447).abs() < 1e-3, "{zoom}");
        for ((w, h), want) in [((1900., 1130.), ZOOM_HOME), ((896., 561.), zoom)] {
            cx.simulate_resize(gpui::size(px(w), px(h)));
            let (chat, zoom) = at_the_start(&wb, cx);
            assert_eq!(((chat.w, chat.h), zoom), (NEW_CHAT, want));
        }
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            for n in [node(1, None, Role::User), node(2, Some(1), Role::Assistant)] {
                l.model.apply(Event::NodeCreated { node: n });
            }
            l.model.select(Some(2));
            l.dirty = true;
        });
        assert_eq!(at_the_start(&wb, cx), (chat, zoom), "the first message");
        cx.simulate_resize(gpui::size(px(1900.), px(1130.)));
        assert_eq!(at_the_start(&wb, cx), (chat, ZOOM_HOME), "a chat keeps it");
        cx.simulate_resize(gpui::size(px(896.), px(561.)));
        assert_eq!(at_the_start(&wb, cx), (chat, zoom));
    }
}

#[gpui::test]
fn a_chat_added_in_a_small_window_is_seen_whole(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(896.), px(561.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.layout = Some(clerse_protocol::CanvasLayout::default());
        l.dirty = true;
    });
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera.zoom = ZOOM_HOME;
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeCreated {
            node: node(10, None, Role::User),
        });
        l.model.select(Some(10));
        l.dirty = true;
    });
    draw(cx);
    let chat = rect_of(&wb, cx, 10);
    assert_eq!((chat.w, chat.h), NEW_CHAT);
    let shown = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, _| {
            let cam = t.target_camera();
            let c = t.last_canvas.unwrap();
            let own = t.scene.sections.iter().find(|s| {
                let tiled = s.tiled.as_ref();
                tiled.is_some_and(|t| t.chat == 10)
            });
            let start = start_camera(own.unwrap().rect, c, Some(ZOOM_HOME));
            assert_eq!(((cam.pan.x, cam.pan.y), cam.zoom), start);
        });
    };
    shown(&wb, cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    shown(&wb, cx);
    cx.simulate_resize(gpui::size(px(896.), px(561.)));
    shown(&wb, cx);
}

#[gpui::test]
fn fifty_deltas_between_frames_cost_one_derive(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let before = wb.read_with(cx, |t, _| t.live_ref().unwrap().derives);
    wb.update_in(cx, |t, w, cx| {
        for i in 0..50 {
            let msg = Incoming::msg(ServerMsg::event(Event::AssistantDelta {
                node_id: 2,
                text: format!("w{i} "),
                offset: None,
            }));
            t.hear(w, cx, [msg]);
        }
    });
    cx.run_until_parked();
    let full: String = (0..50).map(|i| format!("w{i} ")).collect();
    wb.read_with(cx, |t, _| {
        assert_eq!(
            t.live_ref().unwrap().derives,
            before + 1,
            "one derive for the frame"
        );
        let shown = format!("{:?}", t.scene.windows);
        assert!(
            shown.contains(full.trim_end()),
            "the streamed text is complete"
        );
    });
}

#[gpui::test]
fn a_window_that_is_behind_catches_up_in_a_few_derives(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let before = wb.read_with(cx, |t, _| t.live_ref().unwrap().derives);
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let mut last = node(2, Some(1), Role::Assistant);
    for i in 0..1000 {
        last.content.text = format!("reply {i}");
        let node = last.clone();
        let msg = Incoming::msg(ServerMsg::event(Event::NodeUpdated { node }));
        tx.unbounded_send(msg).unwrap();
    }
    drop(tx);
    let pumped = wb.update_in(cx, |_, w, cx| {
        cx.spawn_in(w, async move |this, cx| {
            crate::chat::connection::pump(&this, cx, rx).await
        })
    });
    cx.run_until_parked();
    assert!(
        cx.foreground_executor().block_test(pumped),
        "the window is still there"
    );
    wb.read_with(cx, |t, _| {
        let derives = t.live_ref().unwrap().derives - before;
        assert!(derives <= 8, "{derives} derives for 1000 messages");
        assert!(format!("{:?}", t.scene.windows).contains("reply 999"));
    });
}

#[gpui::test]
fn messages_without_a_pause_leave_the_window_its_turn(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let next = move |i: usize| {
        let msg = Incoming::msg(ServerMsg::event(Event::AssistantDelta {
            node_id: 2,
            text: format!("w{i} "),
            offset: None,
        }));
        tx.unbounded_send(msg).unwrap();
    };
    next(0);
    let came = Rc::new(Cell::new(1));
    let count = came.clone();
    let more = cx.update(|_, cx| {
        cx.observe(&wb, move |_, _| {
            if count.get() < 200 {
                next(count.get());
                count.set(count.get() + 1);
            }
        })
    });
    let pump = wb.update_in(cx, |_, w, cx| {
        cx.spawn_in(w, async move |this, cx| {
            crate::chat::connection::pump(&this, cx, rx).await
        })
    });
    let at_turn = Rc::new(Cell::new(0));
    let (turn, seen) = (at_turn.clone(), came.clone());
    let other = cx.update(|_, cx| cx.spawn(async move |_| turn.set(seen.get())));
    cx.run_until_parked();
    assert_eq!(came.get(), 200, "all came");
    assert!(at_turn.get() < 200, "a turn only after the last message");
    drop((more, pump, other));
}

fn long_chat_model() -> Model {
    let mut m = live_model();
    let reply = |id, parent| {
        let mut n = node(id, Some(parent), Role::Assistant);
        n.content.text = "a line\n\n".repeat(60);
        n
    };
    let nodes = vec![
        node(1, None, Role::User),
        reply(2, 1),
        node(3, Some(2), Role::User),
        reply(4, 3),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m
}

fn set_off_canvas(wb: &Entity<Workbench>, cx: &mut VisualTestContext, off: bool) {
    let mut root = node(1, None, Role::User);
    root.content.off_canvas = off;
    let call = Call::ChatCanvas {
        node_id: 1,
        off_canvas: off,
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&call, Ok(json!(root)));
        });
    });
    draw(cx);
}

#[gpui::test]
fn a_reopened_chat_opens_at_its_tail(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(long_chat_model(), w, cx));
    draw(cx);
    let (_, off, max) = follow_state(&wb, cx);
    assert!(max > px(0.), "the chat overflows its window");
    assert_eq!(off, -max, "first shown at its tail");
    for sel in [1, 4] {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| l.model.select(Some(sel)));
        });
        set_off_canvas(&wb, cx, true);
        assert!(
            wb.read_with(cx, |t, _| !t.windows.contains_key(&1)),
            "closed"
        );
        set_off_canvas(&wb, cx, false);
        let (follow, off, max) = follow_state(&wb, cx);
        assert!(max > px(0.));
        assert_eq!(off, -max, "reopened at its tail (selection on {sel})");
        assert!(follow, "and follows it (selection on {sel})");
    }
}

#[gpui::test]
fn the_working_mark_moves_without_rendering_its_chat(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_live(cx);
    start_turn(&wb, cx);
    cx.executor().advance_clock(clerse_theme::motion::dur(1000));
    cx.next_frame();
    cx.next_frame();
    let before = cx.update(|w, _| w.draw_counters());
    let scene = cx.scene();
    for _ in 0..5 {
        cx.executor().advance_clock(clerse_theme::motion::dur(20));
        cx.next_frame();
    }
    let after = cx.update(|w, _| w.draw_counters());
    assert_eq!(after.draws - before.draws, 5);
    assert_eq!(after.views, before.views);
    assert_ne!(cx.scene(), scene, "the mark moved");
}

fn long_chat_beside_a_branch(
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = super::sections::open_small(cx);
    super::sections::with_branches(&wb, cx, &[3]);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        n.content.text = "a line\n\n".repeat(80);
        l.model.select(Some(3));
        l.dirty = true;
    });
    super::sections::settle(&wb, cx);
    (wb, cx)
}

fn full_screen_and_back(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> [(Pixels, Pixels); 2] {
    [(); 2].map(|_| {
        click_on(cx, "win-max-frame-1");
        super::sections::settle(wb, cx);
        let (_, at, max) = follow_state(wb, cx);
        (at, max)
    })
}

#[gpui::test]
fn a_chat_at_its_end_stays_there_when_its_size_changes(cx: &mut TestAppContext) {
    let (wb, cx) = long_chat_beside_a_branch(cx);
    let (_, at, max) = follow_state(&wb, cx);
    assert!(
        max > px(0.) && at == -max,
        "it opens at its end: {at:?} {max:?}"
    );
    for (at, max) in full_screen_and_back(&wb, cx) {
        assert_eq!(at, -max, "full screen and back");
    }
    let (_, _, tall) = follow_state(&wb, cx);
    let chat = rect_of(&wb, cx, 1);
    let m = Modifiers::default();
    let grab = super::windows::head_of(cx, 3).center();
    let to = super::sections::screen(&wb, cx, (chat.x + chat.w / 2., chat.y + chat.h - 20.));
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
    super::sections::settle(&wb, cx);
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    super::sections::settle(&wb, cx);
    let (_, at, max) = follow_state(&wb, cx);
    assert!(rect_of(&wb, cx, 1).h < chat.h && max > tall, "it is lower");
    assert_eq!(at, -max, "a tile under it");
}

#[gpui::test]
fn a_chat_scrolled_up_stays_where_it_is_read(cx: &mut TestAppContext) {
    let (wb, cx) = long_chat_beside_a_branch(cx);
    let read_at = px(-120.);
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, _| {
            w.scroll.set_offset(point(px(0.), read_at));
            w.user_scrolled(true);
        });
    });
    super::sections::settle(&wb, cx);
    click_on(cx, "win-head-frame-1");
    super::sections::settle(&wb, cx);
    let selected = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
    assert_eq!(selected, Some(2), "the click selected the chat");
    assert_eq!(follow_state(&wb, cx).1, read_at, "and moved nothing");
    let [_, (at, max)] = full_screen_and_back(&wb, cx);
    assert!(at > -max * 0.5, "not at its end: {at:?} of {max:?}");
}

#[gpui::test]
fn a_chat_brought_to_its_end_by_a_key_rests_there(cx: &mut TestAppContext) {
    let (wb, cx) = long_chat_beside_a_branch(cx);
    let write = |cx: &mut VisualTestContext, id, text: String| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let n = l.model.nodes.iter_mut().find(|n| n.id == id).unwrap();
            n.content.text = text;
            l.dirty = true;
        });
    };
    write(cx, 1, "a line\n\n".repeat(80));
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.select(Some(1));
    });
    for words in [1, 505] {
        write(cx, 2, "word ".repeat(words));
        super::sections::settle(&wb, cx);
        for key in ["j", "k", "j"] {
            cx.simulate_keystrokes(key);
            super::sections::settle(&wb, cx);
        }
        let (follow, at, max) = follow_state(&wb, cx);
        assert_eq!((follow, at), (true, -max), "a last reply of {words} words");
    }
}

#[gpui::test]
fn a_growing_reply_looks_like_one_drawn_anew(cx: &mut TestAppContext) {
    clerse_theme::motion::desktop_asks(true);
    let (wb, cx) = open_live(cx);
    start_turn(&wb, cx);
    let over = point(px(800.), px(500.));
    for (i, piece) in super::work::PIECES.iter().cycle().take(60).enumerate() {
        let delta = Event::AssistantDelta {
            node_id: 4,
            text: (*piece).into(),
            offset: None,
        };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(delta)));
        advance_chats(cx, 0.2);
        if i > 40 {
            let by = if i % 3 == 0 { -31. } else { 40.4 };
            cx.simulate_event(gpui::ScrollEvent {
                position: over,
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
                ..Default::default()
            });
        }
        cx.run_until_parked();
        let kept = cx.scene();
        draw(cx);
        assert_eq!(kept, cx.scene(), "after piece {i}");
    }
}

pub(super) fn mixed_reply(i: usize) -> String {
    let words = "some words that wrap in a narrow column ".repeat(1 + i % 4);
    let cell = if i.is_multiple_of(2) { &words } else { "4" };
    format!(
        "Reply {i}, {words}\n\n---\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | {cell} |\n\n{words}\n\n\
         - one\n- two\n\n```rust\nlet a = {i};\nlet b = 2;\n```\n\n### A head\n\n---\n\n{words}\n\n"
    )
}

fn open_mixed(
    cx: &mut TestAppContext,
    turns: usize,
    zoom: f32,
    scale: f32,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    clerse_theme::motion::desktop_asks(true);
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes: Vec<_> = (0..turns as i64 * 2)
        .map(|i| {
            let role = [Role::User, Role::Assistant][i as usize % 2];
            let mut n = node(i + 1, (i > 0).then_some(i), role);
            n.content.text = match n.role {
                Role::Assistant => mixed_reply(i as usize / 2),
                _ => format!("Question {i}"),
            };
            n
        })
        .collect();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_scale(scale);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    super::sections::settle(&wb, cx);
    click_on(cx, "win-max-frame-1");
    wb.update(cx, |t, cx| t.set_zoom(zoom, point(300., 200.), cx));
    advance_chats(cx, 1.);
    super::sections::settle(&wb, cx);
    (wb, cx)
}

pub(super) struct Marks {
    pub marks: Vec<(f32, String)>,
    view: std::ops::Range<f32>,
    offset: f32,
}

pub(super) fn marks(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Marks {
    let scale = cx.update(|w, _| w.scale_factor());
    let (bounds, offset) = wb.read_with(cx, |t, cx| {
        let scroll = &t.windows[&1].read(cx).scroll;
        (scroll.bounds(), scroll.offset().y)
    });
    let mark = |line: String| {
        let (place, look) = line.split_once(" seen ")?;
        let (_, look) = look.split_once(" quad ")?;
        let (_order, look) = look.split_once(' ')?;
        let mut place = place.splitn(3, ' ');
        let (left, top, size) = (place.next()?, place.next()?, place.next()?);
        (left.parse::<f32>().unwrap() < f32::from(bounds.right() - px(30.)) * scale)
            .then_some(())?;
        Some((top.parse().unwrap(), format!("{left} {size} {look}")))
    };
    Marks {
        marks: cx.scene().into_iter().filter_map(mark).collect(),
        view: f32::from(bounds.top()) * scale + 20. ..f32::from(bounds.bottom()) * scale - 20.,
        offset: f32::from(offset) * scale,
    }
}

fn moved_as_one(was: &Marks, now: &Marks, by: f32) -> Result<usize, String> {
    let texts: Vec<_> = (was.marks.iter())
        .filter(|mark| !now.marks.contains(mark))
        .filter(|(y, _)| was.view.contains(y) && now.view.contains(&(y + by)))
        .collect();
    let is_at = |at: f32, look: &str| {
        let same = |m: &&(f32, String)| (m.0 - at).abs() < 0.03 && m.1 == look;
        now.marks.iter().any(|m| same(&m))
    };
    let lost = |by: f32| texts.iter().find(|(y, look)| !is_at(y + by, look));
    let tries = [0., 1., -1.].map(|more| by.round() + more);
    match tries.iter().any(|by| lost(*by).is_none()) {
        true => Ok(texts.len()),
        false => {
            let short = |look: &str| look.split(" Hsla").next().unwrap().to_owned();
            let (y, look) = lost(by.round()).unwrap();
            let there: Vec<_> = (now.marks.iter())
                .filter(|(at, _)| (at - y - by).abs() < 60.)
                .map(|(at, look)| (at, short(look)))
                .collect();
            Err(format!(
                "by {by}: {y} {} is not among {there:?}",
                short(look)
            ))
        }
    }
}

pub(super) fn wheel(cx: &mut VisualTestContext, by: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(800.), px(400.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    cx.run_until_parked();
}

const ZOOMS_AND_SCALES: [(f32, f32); 5] =
    [(1., 1.), (0.83, 1.), (1.17, 1.25), (1.4, 1.5), (0.77, 2.)];

#[gpui::test]
fn a_chat_that_scrolls_moves_as_one(cx: &mut TestAppContext) {
    for (zoom, scale) in ZOOMS_AND_SCALES {
        let of = format!("zoom {zoom}, scale {scale}");
        let (wb, cx) = open_mixed(cx, 14, zoom, scale);
        let mut places = std::collections::HashMap::new();
        let mut compared = 0;
        for (pass, step) in [97., -113., 81.4].into_iter().enumerate() {
            for i in 0..400 {
                let was = marks(&wb, cx);
                wheel(cx, step);
                let now = marks(&wb, cx);
                if was.offset == now.offset {
                    assert!(i > 20, "{of}: pass {pass} is over after {i} steps");
                    break;
                }
                let (_, at, max) = follow_state(&wb, cx);
                let ends = at == px(0.) || at == -max;
                let by = if ends || pass > 0 {
                    now.offset - was.offset
                } else {
                    step * scale
                };
                compared += moved_as_one(&was, &now, by)
                    .unwrap_or_else(|e| panic!("{of}, pass {pass}, step {i}: {e}"));
                if pass == 0 {
                    continue;
                }
                for item in 0..28 {
                    let name = ["msg", "reply"][item % 2];
                    let name = Box::leak(format!("{name}-1-{item}").into_boxed_str());
                    if let Some(b) = cx.debug_bounds(name) {
                        let pixels = |v: Pixels| (f32::from(v) * scale).round();
                        let place = (pixels(b.top()) - pixels(at), pixels(b.size.height));
                        let known = *places.entry(item).or_insert(place);
                        assert_eq!(known, place, "{of}, pass {pass}, step {i}: item {item}");
                    }
                }
            }
        }
        assert_eq!(places.len(), 28, "{of}: every message was seen");
        assert!(compared > 1000, "{of}: {compared} boxes compared");
    }
}

#[gpui::test]
fn a_chat_moves_as_one_while_its_reply_grows(cx: &mut TestAppContext) {
    for (zoom, scale) in ZOOMS_AND_SCALES {
        grows_as_one(cx, zoom, scale, None);
    }
}

pub(super) fn grows_as_one(cx: &mut TestAppContext, zoom: f32, scale: f32, tall: Option<f32>) {
    let (wb, cx) = open_mixed(cx, 6, zoom, scale);
    if let Some(tall) = tall {
        let chat = wb.read_with(cx, |t, _| t.windows[&1].clone());
        chat.update(cx, |chat, _| chat.first_row_is(tall));
    }
    let mut reply = node(14, Some(13), Role::Assistant);
    reply.status = clerse_protocol::NodeStatus::Streaming;
    for node in [node(13, Some(12), Role::User), reply] {
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::NodeCreated { node })),
        );
    }
    advance_chats(cx, 1.);
    let text = mixed_reply(3).repeat(3);
    let mut compared = 0;
    for (i, piece) in text.as_bytes().chunks(41).enumerate() {
        let was = marks(&wb, cx);
        let text = String::from_utf8(piece.to_vec()).unwrap();
        let delta = Event::AssistantDelta {
            node_id: 14,
            text,
            offset: None,
        };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(delta)));
        advance_chats(cx, 0.1);
        let now = marks(&wb, cx);
        let was = Marks {
            view: was.view.start..was.view.end - 0.5 * (was.view.end - was.view.start),
            ..was
        };
        compared += moved_as_one(&was, &now, now.offset - was.offset)
            .unwrap_or_else(|e| panic!("zoom {zoom}, scale {scale}, piece {i}: {e}"));
    }
    assert!(compared > 100, "{compared} boxes compared");
}

fn two_chats(runs: bool, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = long_chat_model();
    if runs {
        let mut n = m.nodes[3].clone();
        n.status = clerse_protocol::NodeStatus::Streaming;
        m.apply(Event::NodeUpdated { node: n });
    }
    for n in [node(5, None, Role::User), node(6, Some(5), Role::Assistant)] {
        m.apply(Event::NodeCreated { node: n });
    }
    m.select(Some(4));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    draw(cx);
    advance_chats(cx, 3.);
    (wb, cx)
}

fn selected_window(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<WinId> {
    wb.read_with(cx, |t, _| t.scene.selected)
}

type Way = fn(&Entity<Workbench>, &mut VisualTestContext, WinId);
const WAYS: [(&str, Way); 4] = [
    ("the chat list", |_, cx, to| {
        click_on(cx, "crumb-thread");
        cx.simulate_keystrokes(if to == 1 { "up enter" } else { "down enter" });
    }),
    ("the next chat's key", |_, cx, to| {
        cx.simulate_keystrokes(if to == 1 { "[" } else { "]" });
    }),
    ("a press on its window", |wb, cx, to| {
        wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(to), w, cx));
    }),
    ("its ring", |wb, cx, to| {
        wb.update_in(cx, |t, w, cx| {
            t.go_to_window(to, cx);
            cx.notify();
            w.refresh();
        });
    }),
];

#[gpui::test]
fn a_chat_one_comes_back_to_stands_where_it_was_left(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(false, cx);
    let (_, _, max) = follow_state(&wb, cx);
    assert!(max > px(500.), "the chat overflows its window: {max:?}");
    for at in [px(-120.), -max] {
        for (way, go) in WAYS {
            wb.update(cx, |t, cx| {
                t.windows[&1].update(cx, |w, cx| {
                    w.follow_tail = at == -max;
                    w.scroll.set_offset(point(px(0.), at));
                    cx.notify();
                });
            });
            draw(cx);
            for to in [5, 1] {
                go(&wb, cx, to);
                draw(cx);
                advance_chats(cx, 1.);
                assert_eq!(selected_window(&wb, cx), Some(to), "{way}");
            }
            let (_, off, _) = follow_state(&wb, cx);
            assert!((off - at).abs() < px(1.), "{way}: {at:?} -> {off:?}");
        }
    }
}

#[gpui::test]
fn a_running_reply_is_still_followed_after_a_visit_elsewhere(cx: &mut TestAppContext) {
    for (way, go) in WAYS {
        let (wb, cx) = two_chats(true, cx);
        assert!(follow_state(&wb, cx).0);
        go(&wb, cx, 5);
        draw(cx);
        stream_lines(&wb, cx);
        go(&wb, cx, 1);
        draw(cx);
        stream_lines(&wb, cx);
        let (follow, off, max) = follow_state(&wb, cx);
        assert!(follow && off == -max, "{way}: {follow} {off:?} of {max:?}");
    }
}

#[gpui::test]
fn a_message_that_is_named_is_scrolled_to_from_another_chat(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(false, cx);
    WAYS[2].1(&wb, cx, 5);
    draw(cx);
    cx.simulate_keystrokes("k k");
    draw(cx);
    advance_chats(cx, 1.);
    let selected = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
    assert_eq!((selected, selected_window(&wb, cx)), (Some(4), Some(1)));
    let (follow, off, max) = follow_state(&wb, cx);
    assert!(
        !follow && off > -max,
        "at the reply's start: {off:?} of {max:?}"
    );
}
