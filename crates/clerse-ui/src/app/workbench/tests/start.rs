use super::*;
use crate::state::NoDaemon;
use clerse_protocol::CanvasLayout;

const FOLDER: &str = "/tmp/a";

fn start(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new(FOLDER);
    m.start_in_folder(FOLDER.into());
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    show_splash(&wb, cx);
    draw(cx);
    (wb, cx)
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: Call,
    value: serde_json::Value,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&call, Ok(value));
        });
    });
}

fn play(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(10));
        draw(cx);
    }
}

#[gpui::test]
fn the_splash_uncovers_the_canvas_whole_and_typing_goes_into_its_box(cx: &mut TestAppContext) {
    let (wb, cx) = start(cx);
    let splash = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.splash.is_some());
    let add = Call::ProjectAdd {
        path: FOLDER.into(),
        collection_id: None,
    };
    let project = clerse_model::test_support::project(1, "a");
    let steps = [
        (Call::ProjectList {}, json!([])),
        (add, json!(project)),
        (Call::NodeList { project_id: 1 }, json!([])),
        (Call::CanvasGet { project_id: 1 }, json!(null)),
    ];
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
        });
    });
    for (call, value) in steps {
        play(cx);
        assert!(splash(cx), "before {call:?} is answered");
        answer(&wb, cx, call, value);
    }
    play(cx);
    assert!(!splash(cx));
    wb.read_with(cx, |t, _| {
        assert_eq!(t.view(), View::Canvas);
        assert!(
            !t.menu_was_shown && t.menu_view.is_none(),
            "no Home on the way"
        );
        assert_eq!(t.composer_win, Some(EMPTY_WIN));
    });
    cx.simulate_input("hello");
    draw(cx);
    wb.read_with(cx, |t, cx| assert_eq!(t.input.read(cx).text(), "hello"));
}

#[gpui::test]
fn escape_after_the_splash_and_before_the_canvas_stays_in_force(cx: &mut TestAppContext) {
    let (wb, cx) = start(cx);
    let add = Call::ProjectAdd {
        path: FOLDER.into(),
        collection_id: None,
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
        });
    });
    answer(&wb, cx, Call::ProjectList {}, json!([]));
    answer(
        &wb,
        cx,
        add,
        json!(clerse_model::test_support::project(1, "a")),
    );
    play(cx);
    cx.simulate_keystrokes("space");
    play(cx);
    let state = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            (t.splash.is_some(), m.ready(), m.mode)
        })
    };
    assert_eq!(state(cx), (false, false, crate::state::Mode::Normal));
    cx.simulate_keystrokes("i");
    assert_eq!(state(cx), (false, false, crate::state::Mode::Insert));
    cx.simulate_keystrokes("escape");
    answer(&wb, cx, Call::NodeList { project_id: 1 }, json!([]));
    answer(&wb, cx, Call::CanvasGet { project_id: 1 }, json!(null));
    play(cx);
    assert_eq!(state(cx), (false, true, crate::state::Mode::Normal));
}

#[gpui::test]
fn without_a_daemon_the_empty_canvas_says_why(cx: &mut TestAppContext) {
    let (wb, cx) = start(cx);
    assert!(cx.debug_bounds("canvas-no-daemon").is_none());
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_unreachable(NoDaemon::Down("no room".into()));
        });
    });
    play(cx);
    assert!(wb.read_with(cx, |t, _| t.splash.is_none() && t.view() == View::Canvas));
    assert!(cx.debug_bounds("canvas-no-daemon").is_some());
    let button = cx.debug_bounds("canvas-restart").unwrap();
    click(cx, button.center());
    draw(cx);
    let pressed = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.pressed);
    assert_eq!(pressed, Some(crate::state::Press::TryAgain));
    let says = |cx: &mut VisualTestContext| {
        let c = crate::app::chrome::canvas_rect(1600., 1000.);
        wb.update(cx, |t, cx| t.no_daemon_notice(c, cx).is_some())
    };
    assert!(says(cx), "until one answers");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
        });
    });
    assert!(!says(cx));
}

fn start_with_chats(
    layout: serde_json::Value,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    start_in_window(gpui::size(px(1600.), px(1000.)), json!(null), layout, cx)
}

fn start_in_window(
    size: gpui::Size<Pixels>,
    places: serde_json::Value,
    layout: serde_json::Value,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = start(cx);
    cx.simulate_resize(size);
    let add = Call::ProjectAdd {
        path: FOLDER.into(),
        collection_id: None,
    };
    let mut nodes = vec![];
    for root in [1, 3, 5] {
        nodes.push(node(root, None, Role::User));
        nodes.push(node(root + 1, Some(root), Role::Assistant));
    }
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_connected();
        });
    });
    let steps = [
        (Call::ProjectList {}, json!([])),
        (add, json!(clerse_model::test_support::project(1, "a"))),
        (Call::CanvasChats { project_id: 1 }, places),
        (Call::NodeList { project_id: 1 }, json!(nodes)),
        (Call::CanvasGet { project_id: 1 }, layout),
    ];
    for (call, value) in steps {
        answer(&wb, cx, call, value);
        draw(cx);
    }
    play(cx);
    (wb, cx)
}

#[gpui::test]
fn a_canvas_with_chats_offers_to_try_again_when_the_daemon_stopped(cx: &mut TestAppContext) {
    let (wb, cx) = start_with_chats(json!(null), cx);
    let change = |cx: &mut VisualTestContext, f: &dyn Fn(&mut Model)| {
        wb.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| f(&mut l.model)));
        draw(cx);
    };
    let chat = cx.debug_bounds("win-5").expect("the chat");
    change(cx, &|m| m.on_disconnected("gone"));
    assert!(cx.debug_bounds("canvas-restart").is_none(), "not tried yet");
    change(cx, &|m| {
        m.on_unreachable(NoDaemon::Down("it stopped".into()));
    });
    let notice = cx.debug_bounds("canvas-no-daemon").expect("why");
    let c = crate::app::chrome::canvas_rect(1600., 1000.);
    for win in ["win-1", "win-3", "win-5"] {
        let covered = cx.debug_bounds(win).is_some_and(|w| w.intersects(&notice));
        assert!(!covered, "{win} under {notice:?}");
    }
    let bar = px(c.x + crate::canvas::fit::popout_start(c, crate::canvas::fit::BAR_LEN));
    assert!(notice.right() < bar && notice.bottom() < px(c.y + c.h));
    assert_eq!(cx.debug_bounds("win-5"), Some(chat), "the chats stay");
    let model = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            (m.pressed, m.unreachable().cloned())
        })
    };
    assert_eq!(model(cx).0, None, "it starts none by itself");
    let button = cx.debug_bounds("canvas-restart").unwrap();
    let old = NoDaemon::Old {
        work: Default::default(),
        restarting: false,
    };
    cx.simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::default());
    change(cx, &|m| m.on_unreachable(old.clone()));
    let instead = cx.debug_bounds("canvas-restart").unwrap();
    assert!(instead.contains(&button.center()), "in the same place");
    cx.simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::default());
    assert_eq!(model(cx), (None, Some(old)), "pressed on another one");
    change(cx, &|m| {
        m.on_unreachable(NoDaemon::Down("it stopped".into()));
    });
    click(cx, button.center());
    draw(cx);
    let starting = Some(NoDaemon::Starting(None));
    assert_eq!(model(cx), (Some(crate::state::Press::TryAgain), starting));
    change(cx, &|m| {
        m.on_connected();
    });
    wb.update(cx, |t, cx| assert!(t.no_daemon_notice(c, cx).is_none()));
}

fn stands(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Point<Pixels>, f32, i64) {
    wb.read_with(cx, |t, _| {
        let selected = t.live_ref().unwrap().model.selected.unwrap();
        let pan = point(px(t.camera.pan.x), px(t.camera.pan.y));
        (pan, t.camera.zoom, selected)
    })
}

fn last_layout(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> serde_json::Value {
    let saved = sent(wb, cx).into_iter().rev().find_map(|c| match c {
        Call::CanvasSet { layout, .. } => Some(json!(layout)),
        _ => None,
    });
    saved.expect("the canvas was saved")
}

fn assert_on_screen(cx: &mut VisualTestContext, win: i64) {
    let at = cx.debug_bounds(sel(format!("win-{win}"))).expect("drawn");
    let c = at.center();
    let inside = c.x > px(0.) && c.x < px(1600.) && c.y > px(0.) && c.y < px(1000.);
    assert!(inside, "chat {win} is at {at:?}");
}

#[gpui::test]
fn a_start_selects_the_chat_that_was_selected_last(cx: &mut TestAppContext) {
    let (layout, left) = {
        let (wb, cx) = start_with_chats(json!(null), cx);
        assert_eq!(stands(&wb, cx).2, 6, "nothing is known: the newest");
        wb.update(cx, |t, cx| {
            t.glide = None;
            t.camera.zoom = 0.3;
            t.camera.pan = point(60., 120.);
            cx.notify();
        });
        play(cx);
        sent(&wb, cx);
        let at = cx.debug_bounds("win-1").expect("the first chat");
        click(cx, point(at.center().x, at.top() + px(3.)));
        play(cx);
        let left = stands(&wb, cx);
        assert_eq!(left.2, 2);
        (last_layout(&wb, cx), left)
    };
    let (wb, cx) = start_with_chats(layout, cx);
    let there = stands(&wb, cx);
    let off = there.0 - left.0;
    assert!(off.x.abs() < px(0.1) && off.y.abs() < px(0.1), "{there:?}");
    assert_eq!((there.1, there.2), (left.1, left.2));
    assert_on_screen(cx, 1);
    cx.simulate_keystrokes("i");
    cx.simulate_input("hello");
    draw(cx);
    wb.read_with(cx, |t, cx| {
        assert_eq!(t.composer_win, Some(1));
        assert_eq!(t.input.read(cx).text(), "hello");
    });
    assert_eq!(stands(&wb, cx), there, "the box was on the screen");
}

#[gpui::test]
fn a_start_without_the_last_chat_selects_one_on_the_screen(cx: &mut TestAppContext) {
    let mut layout = {
        let (wb, cx) = start_with_chats(json!(null), cx);
        let first = wb.read_with(cx, |t, _| {
            let of = |w: &&Win| w.id == 1;
            t.scene.windows.iter().find(of).unwrap().rect
        });
        wb.update(cx, |t, cx| {
            t.glide = None;
            t.camera.zoom = 1.;
            t.camera.pan = point(200. - first.x, 100. - first.y);
            cx.notify();
        });
        play(cx);
        last_layout(&wb, cx)
    };
    let camera: clerse_protocol::Camera = serde_json::from_value(layout["camera"].clone()).unwrap();
    for selected in [json!(null), json!(99)] {
        layout["selected"] = selected;
        let (wb, cx) = start_with_chats(layout.clone(), cx);
        let (pan, zoom, node) = stands(&wb, cx);
        assert_eq!(node, 2);
        assert_on_screen(cx, 1);
        assert_eq!(zoom, camera.zoom as f32);
        assert!((f32::from(pan.x) + camera.x as f32).abs() < 1., "{pan:?}");
        assert!((f32::from(pan.y) + camera.y as f32).abs() < 1., "{pan:?}");
    }
}

#[gpui::test]
fn a_camera_from_a_window_of_another_size_goes_to_the_selected_chat(cx: &mut TestAppContext) {
    let chat = |chat_id: i64, place: u8| {
        json!({"chat_id": chat_id, "folder_id": 1, "pinned": false, "used_at": 0,
            "number": place + 1, "place": place})
    };
    let places = json!({"project_id": 1, "chats": [chat(1, 0), chat(3, 2), chat(5, 1)]});
    let (large, small) = (
        gpui::size(px(2600.), px(1400.)),
        gpui::size(px(1600.), px(1000.)),
    );
    let (layout, left) = {
        let (wb, cx) = start_in_window(large, places.clone(), json!(null), cx);
        wb.update(cx, |t, cx| {
            let l = t.live_mut().unwrap();
            l.model.select(Some(4));
            l.dirty = true;
            cx.notify();
        });
        draw(cx);
        let chat = rect_of(&wb, cx, 3);
        assert!(chat.x > 2500., "{chat:?}");
        wb.update(cx, |t, cx| {
            t.glide = None;
            t.camera.zoom = 0.9;
            t.camera.pan = point(400. - chat.x * 0.9, 200. - chat.y * 0.9);
            cx.notify();
        });
        play(cx);
        (last_layout(&wb, cx), stands(&wb, cx))
    };
    let (wb, cx) = start_in_window(large, places.clone(), layout.clone(), cx);
    let (pan, zoom, selected) = stands(&wb, cx);
    let off = pan - left.0;
    assert!(off.x.abs() < px(0.1) && off.y.abs() < px(0.1), "{pan:?}");
    assert_eq!((zoom, selected), (left.1, left.2), "the same view");
    let (wb, cx) = start_in_window(small, places, layout, cx);
    assert_eq!(stands(&wb, cx).2, 4);
    assert_on_screen(cx, 3);
}

fn goes_to_second(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    zoom: f32,
) -> (Point<Pixels>, f32, i64) {
    let c = wb.read_with(cx, |t, _| t.last_canvas.unwrap());
    let middle_of_a_fit = point(c.x + c.w / 2., c.y + 50. + (c.h - 50. - 74.) / 2.);
    let zooms = |cx: &mut VisualTestContext, zoom| {
        wb.update(cx, |t, cx| t.set_zoom(zoom, middle_of_a_fit, cx));
        play(cx);
    };
    zooms(cx, zoom.max(0.7));
    let number = cx.debug_bounds("rail-chat-2").expect("its number");
    click(cx, number.center());
    play(cx);
    zooms(cx, zoom);
    stands(wb, cx)
}

fn assert_stands(now: (Point<Pixels>, f32, i64), wanted: (Point<Pixels>, f32, i64), when: &str) {
    assert_eq!((now.1, now.2), (wanted.1, wanted.2), "{when}");
    let off = now.0 - wanted.0;
    assert!(off.x.abs() < px(1.), "{when}: {off:?} off");
    assert!(off.y.abs() < px(1.), "{when}: {off:?} off");
}

fn sends_to_the_middle(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    swapped: &[(i64, u8)],
    answered_first: bool,
) -> (Point<Pixels>, f32, i64) {
    use super::plus::stand;
    use super::plus::swap::{answer_comes, sends};
    let call = sends(wb, cx, "go on");
    if answered_first {
        answer_comes(wb, cx, &call, [33, 34]);
    }
    stand(wb, cx, swapped);
    if !answered_first {
        answer_comes(wb, cx, &call, [33, 34]);
    }
    play(cx);
    stands(wb, cx)
}

fn views_stored(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<CanvasLayout> {
    let calls = sent(wb, cx).into_iter();
    let layouts = calls.filter_map(|c| match c {
        Call::CanvasSet { layout, .. } => Some(layout),
        _ => None,
    });
    layouts.collect()
}

#[gpui::test]
fn a_chat_a_send_brought_to_the_middle_stands_as_before_after_a_start(cx: &mut TestAppContext) {
    use super::plus::list;
    for (size, at, zoom, answered_first) in [
        ((1600., 1000.), 1, 0.9, true),
        ((1600., 1000.), 2, 1.5, false),
        ((1600., 1000.), 2, 0.25, true),
        ((1600., 1000.), 3, 0.5, true),
        ((896., 561.), 4, 0.8, false),
    ] {
        let when = format!("{size:?}, place {at}, zoom {zoom}");
        let size = gpui::size(px(size.0), px(size.1));
        let other = at % 4 + 1;
        let swapped = [(1, at), (3, 0), (5, other)];
        let (layout, left) = {
            let places = json!(list(&[(1, 0), (3, at), (5, other)]));
            let (wb, cx) = start_in_window(size, places, json!(null), cx);
            let before = goes_to_second(&wb, cx, zoom);
            assert_eq!(before.2, 4, "{when}");
            sent(&wb, cx);
            let left = sends_to_the_middle(&wb, cx, &swapped, answered_first);
            assert_ne!(left.0, before.0, "{when}: the view went along");
            (last_layout(&wb, cx), (left.0, left.1, 4))
        };
        let (wb, cx) = start_in_window(size, json!(list(&swapped)), layout, cx);
        assert_stands(stands(&wb, cx), left, &when);
    }
}

#[gpui::test]
fn a_view_that_went_along_with_a_send_is_stored_without_its_way_for_a_popup(
    cx: &mut TestAppContext,
) {
    use super::plus::{list, stand, swap::sends};
    let (size, swapped) = (gpui::size(px(1600.), px(1000.)), [(1, 2), (3, 0), (5, 1)]);
    let (layout, left) = {
        let places = json!(list(&[(1, 0), (3, 2), (5, 1)]));
        let (wb, cx) = start_in_window(size, places, json!(null), cx);
        let before = goes_to_second(&wb, cx, 1.5);
        let is_open = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open())
        };
        sends(&wb, cx, "go on");
        cx.simulate_keystrokes("escape a");
        play(cx);
        assert_ne!(stands(&wb, cx).0, before.0, "the list takes its room");
        sent(&wb, cx);
        stand(&wb, cx, &swapped);
        play(cx);
        assert!(is_open(cx));
        let layout = last_layout(&wb, cx);
        cx.simulate_keystrokes("a");
        play(cx);
        assert!(!is_open(cx));
        (layout, stands(&wb, cx))
    };
    let (wb, cx) = start_in_window(size, json!(list(&swapped)), layout, cx);
    assert_stands(stands(&wb, cx), (left.0, left.1, 4), "the list is gone");
}

#[gpui::test]
fn a_refused_send_does_not_store_what_another_window_moves_later(cx: &mut TestAppContext) {
    use super::plus::{list, stand, swap::sends};
    let places = json!(list(&[(1, 0), (3, 2), (5, 1)]));
    let size = gpui::size(px(1600.), px(1000.));
    let (wb, cx) = start_in_window(size, places, json!(null), cx);
    let before = goes_to_second(&wb, cx, 0.9);
    let call = sends(&wb, cx, "go on");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let no = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::BadRequest, "no");
            l.model.on_response(&call, Err(no));
        });
    });
    play(cx);
    sent(&wb, cx);
    stand(&wb, cx, &[(1, 2), (3, 0), (5, 1)]);
    play(cx);
    assert_ne!(stands(&wb, cx).0, before.0, "the view went along");
    assert_eq!(views_stored(&wb, cx), []);
}

fn opens_from_the_hub(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    (project, node): (i64, Option<i64>),
    answers: Vec<(Call, serde_json::Value)>,
) {
    let there = crate::hub::live::Action::Open { project, node };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| drop(l.model.perform(there)));
    });
    draw(cx);
    for (call, value) in answers {
        answer(wb, cx, call, value);
        draw(cx);
    }
    play(cx);
}

fn leaves_and_returns(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    places: &[(i64, u8)],
    layout: serde_json::Value,
    picked: Option<i64>,
) -> (Point<Pixels>, f32, i64) {
    let nodes = wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.projects.push(clerse_model::test_support::project(2, "b"));
        json!(m.nodes)
    });
    let other = vec![
        (Call::NodeList { project_id: 2 }, json!([])),
        (Call::CanvasGet { project_id: 2 }, json!(null)),
    ];
    opens_from_the_hub(wb, cx, (2, None), other);
    sent(wb, cx);
    let places = json!(super::plus::list(places));
    let back = vec![
        (Call::CanvasChats { project_id: 1 }, places),
        (Call::NodeList { project_id: 1 }, nodes),
        (Call::CanvasGet { project_id: 1 }, layout),
    ];
    opens_from_the_hub(wb, cx, (1, picked), back);
    stands(wb, cx)
}

#[gpui::test]
fn a_chat_a_send_brought_to_the_middle_stands_as_before_after_another_folder(
    cx: &mut TestAppContext,
) {
    use super::plus::list;
    for (zoom, picked) in [
        (0.7, None),
        (0.7, Some(4)),
        (0.9, None),
        (0.9, Some(4)),
        (1.5, None),
    ] {
        let places = json!(list(&[(1, 0), (3, 1), (5, 2)]));
        let size = gpui::size(px(1600.), px(1000.));
        let (wb, cx) = start_in_window(size, places, json!(null), cx);
        goes_to_second(&wb, cx, zoom);
        sent(&wb, cx);
        let swapped = [(1, 1), (3, 0), (5, 2)];
        let left = sends_to_the_middle(&wb, cx, &swapped, true);
        let layout = last_layout(&wb, cx);
        let now = leaves_and_returns(&wb, cx, &swapped, layout, picked);
        let left = (left.0, left.1, picked.unwrap_or(left.2));
        assert_stands(now, left, &format!("zoom {zoom}, picked: {picked:?}"));
    }
}

#[gpui::test]
fn a_view_that_is_brought_to_its_chat_by_itself_is_not_stored(cx: &mut TestAppContext) {
    use super::plus::list;
    let places = [(1, 1), (3, 0), (5, 2)];
    let size = gpui::size(px(1600.), px(1000.));
    let away = |selected: i64| {
        let camera = clerse_protocol::Camera {
            x: -9000.,
            y: 0.,
            zoom: 0.9,
        };
        json!({ "sections": [], "camera": camera, "selected": selected })
    };
    for selected in [3, 1] {
        let (wb, cx) = start_in_window(size, json!(list(&places)), away(selected), cx);
        assert_on_screen(cx, selected);
        assert_eq!(views_stored(&wb, cx), [], "after a start at {selected}");

        goes_to_second(&wb, cx, 0.9);
        sent(&wb, cx);
        let now = leaves_and_returns(&wb, cx, &places, away(selected), None);
        assert_eq!(now.2, 4);
        assert_on_screen(cx, 3);
        for stored in views_stored(&wb, cx) {
            assert_eq!(json!(stored.camera), away(selected)["camera"], "{selected}");
        }
    }
}

#[gpui::test]
fn a_view_moved_away_from_its_chat_stays_after_a_resize_and_another_folder(
    cx: &mut TestAppContext,
) {
    use super::plus::list;
    let places = [(1, 1), (3, 0), (5, 2)];
    let size = gpui::size(px(1600.), px(1000.));
    let (wb, cx) = start_in_window(size, json!(list(&places)), json!(null), cx);
    goes_to_second(&wb, cx, 0.5);
    wb.update(cx, |t, cx| t.pan_by(-900., 0., cx));
    play(cx);
    let (layout, left) = (last_layout(&wb, cx), stands(&wb, cx));
    cx.simulate_resize(gpui::size(px(1400.), px(900.)));
    play(cx);
    let now = leaves_and_returns(&wb, cx, &places, layout, None);
    assert_stands(now, left, "no chat moved");
}

#[gpui::test]
fn a_start_goes_to_the_chat_it_sees_most_of_when_the_last_one_is_gone(cx: &mut TestAppContext) {
    use super::plus::list;
    let places = json!(list(&[(1, 0), (3, 1), (5, 2)]));
    let size = gpui::size(px(1600.), px(1000.));
    let (mut layout, middle) = {
        let (wb, cx) = start_in_window(size, places.clone(), json!(null), cx);
        let middle = goes_to_second(&wb, cx, 0.9);
        wb.update(cx, |t, cx| t.pan_by(-1000., 0., cx));
        play(cx);
        (last_layout(&wb, cx), middle)
    };
    layout["selected"] = json!(99);
    let (wb, cx) = start_in_window(size, places, layout, cx);
    assert_stands(stands(&wb, cx), middle, "the newest is 6");
}
