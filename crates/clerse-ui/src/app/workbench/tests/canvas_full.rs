use super::*;
use clerse_protocol::{ErrorCode, RpcError};

fn off(id: NodeId, off_canvas: bool) -> clerse_protocol::Node {
    let mut root = said(id, None, Role::User, "an older chat");
    root.content.off_canvas = off_canvas;
    root
}

fn two_chats(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    heard(&wb, cx, off(20, false));
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.select(Some(2));
        t.live_mut().unwrap().dirty = true;
    });
    camera_saved(&wb, cx);
    (wb, cx)
}

fn heard(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: clerse_protocol::Node) {
    let updated = ServerMsg::event(Event::NodeUpdated { node });
    incoming(wb, cx, Incoming::msg(updated));
    draw(cx);
}

fn view(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (String, Rect) {
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    draw(cx);
    (
        wb.read_with(cx, |t, _| format!("{:?}", t.camera)),
        rect_of(wb, cx, 1),
    )
}

fn refuse(wb: &Entity<Workbench>, cx: &mut VisualTestContext, call: &Call) {
    let no = RpcError::new(ErrorCode::CanvasFull, "the canvas is full: 5 work");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, Err(no));
            l.send_all(next);
        });
    });
    draw(cx);
}

#[gpui::test]
fn a_chat_that_leaves_or_comes_back_moves_neither_the_view_nor_the_chat_in_it(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = two_chats(cx);
    let before = view(&wb, cx);
    let shown = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.scene.windows.iter().any(|w| w.id == 20))
    };
    for off_canvas in [true, false] {
        heard(&wb, cx, off(20, off_canvas));
        assert_eq!(view(&wb, cx), before, "off: {off_canvas}");
        assert_eq!(shown(&wb, cx), !off_canvas);
    }
}

#[gpui::test]
fn a_new_chat_without_room_leaves_the_view_and_says_why_in_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let before = view(&wb, cx);
    click_on(cx, "rail-New");
    click_on(cx, "add-row-0");
    let calls = sent(&wb, cx);
    let [made @ Call::BranchCreate { .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    cx.simulate_input("keep these words");
    refuse(&wb, cx, made);
    assert_eq!(view(&wb, cx), before);
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        assert_eq!(m.live_selected(), Some(2));
        assert_eq!(m.status, "The canvas is full: 5 work");
        assert!(!m.status_is_error());
    });
    assert_eq!(box_text(&wb, cx), "keep these words");
}

#[gpui::test]
fn the_pin_in_the_round_menu_pins_its_chat_and_u_takes_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let canvas = |pinned| clerse_protocol::CanvasChats {
        project_id: 1,
        chats: vec![clerse_protocol::CanvasChat {
            chat_id: 1,
            folder_id: 1,
            pinned,
            used_at: 0,
        }],
    };
    let lit = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| {
            let l = t.live_ref().unwrap();
            let buttons = t.fan_buttons(l, 1, cx);
            let pin = buttons.into_iter().find(|b| b.id == "radial-pin");
            pin.map(|b| (b.lit, b.tip.to_string()))
        })
    };
    assert_eq!(lit(&wb, cx), None, "the canvas is not read yet");
    for (pinned, tip) in [(false, "Keep on the canvas"), (true, "Unpin")] {
        let canvas = canvas(pinned);
        let now = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
        incoming(&wb, cx, Incoming::msg(now));
        assert_eq!(lit(&wb, cx), Some((pinned, tip.into())));
        crate::popups::radial::tests::open_left(&wb, cx);
        click_on(cx, "radial-pin");
        let pin = |pinned| Call::CanvasPin { node_id: 1, pinned };
        assert_eq!(sent(&wb, cx), [pin(!pinned)]);
        cx.simulate_keystrokes("escape u");
        assert_eq!(sent(&wb, cx), [pin(pinned)]);
    }
}

#[gpui::test]
fn a_chat_that_left_is_found_behind_the_chats_name_and_opens_with_a_click(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let opened = |chat| Call::ChatCanvas {
        node_id: chat,
        off_canvas: false,
    };
    let row = |cx: &mut VisualTestContext, i: usize| {
        let on = cx.debug_bounds(
            [
                "switcher-row-0-on",
                "switcher-row-1-on",
                "switcher-row-2-on",
            ][i],
        );
        on.or_else(|| cx.debug_bounds(["switcher-row-0", "switcher-row-1", "switcher-row-2"][i]))
    };
    click_on(cx, "crumb-thread");
    assert!(
        row(cx, 1).is_some() && row(cx, 2).is_none(),
        "both are open"
    );
    cx.simulate_keystrokes("escape");
    for (id, name) in [(20, "an older chat"), (30, "older still")] {
        let mut root = off(id, true);
        root.content.title = Some(name.into());
        heard(&wb, cx, root);
    }
    click_on(cx, "crumb-thread");
    let first = row(cx, 1).expect("one is open, two are closed");
    assert!(row(cx, 2).unwrap().top() > first.bottom());
    assert!(
        first.top() - row(cx, 0).unwrap().bottom() > px(15.),
        "a title is between"
    );
    sent(&wb, cx);
    cx.simulate_keystrokes("up up enter");
    draw(cx);
    assert!(sent(&wb, cx).contains(&opened(30)), "the newest is first");
    heard(&wb, cx, off(30, false));
    click_on(cx, "crumb-thread");
    let at = row(cx, 2).unwrap().center();
    cx.simulate_click(at, Default::default());
    assert!(sent(&wb, cx).contains(&opened(20)));
    assert_eq!(wb.read_with(cx, |t, _| t.switcher), None);
}

#[gpui::test]
fn the_line_of_a_full_canvas_leaves_the_box_when_another_chat_closes(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let on_canvas = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, chats: &[NodeId]| {
        let chat = |&chat_id: &NodeId| clerse_protocol::CanvasChat {
            chat_id,
            folder_id: 1,
            pinned: true,
            used_at: 0,
        };
        let canvas = clerse_protocol::CanvasChats {
            project_id: 1,
            chats: chats.iter().map(chat).collect(),
        };
        let now = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
        incoming(wb, cx, Incoming::msg(now));
        draw(cx);
    };
    let line = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).status.clone())
    };
    on_canvas(&wb, cx, &[1, 20]);
    let open = Call::ChatCanvas {
        node_id: 30,
        off_canvas: false,
    };
    refuse(&wb, cx, &open);
    let full = "The canvas is full: 5 work".to_string();
    let said = clerse_theme::components::Tone::Said;
    assert_eq!(line(&wb, cx), Some((full, said)));
    on_canvas(&wb, cx, &[1]);
    assert_eq!(line(&wb, cx), None);
}
