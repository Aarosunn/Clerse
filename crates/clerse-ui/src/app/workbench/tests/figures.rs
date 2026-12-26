use super::*;
use crate::fixtures::figures::{ADDER, SEARCH, TREE};
use clerse_protocol::{ViewItem, ViewKind, ViewState};

const HERE: &str = "figure-4-0.1";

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
    assert_eq!((item.node_id, item.path.as_deref()), (Some(4), Some("0.1")));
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
    let next = cx.debug_bounds("turn-4-1-0-0.1-0-1").expect("a way on");
    drag_by(cx, next.center(), point(px(1500.), px(120.)));
    assert_eq!(sent(&wb, cx), []);
    assert!(!is_out(cx));
    assert_eq!(pull_out(&wb, cx).len(), 1, "the rest of it does");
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
