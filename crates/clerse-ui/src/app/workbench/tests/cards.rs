//! Request cards that are not there, or only in part: what the keys do then.

use super::*;
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);

fn pause(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    land_rows(wb, cx);
    opened(cx);
    cx.executor().advance_clock(PAUSE);
    draw(cx);
}

fn tell(wb: &Entity<Workbench>, cx: &mut VisualTestContext, event: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
}

/// Message 1 was sent again: 3 and its reply 4 stand in its place.
fn sent_again(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let mut user = node(3, None, Role::User);
    user.content.resend_of = Some(1);
    tell(wb, cx, Event::NodeCreated { node: user });
    let node = node(4, Some(3), Role::Assistant);
    tell(wb, cx, Event::NodeCreated { node });
}

/// The request of an agent that works on behind the chat's reply 2.
fn by_agent(id: &str) -> Event {
    let mut r = permission(id, 1);
    r.agent_id = Some(7);
    Event::ControlRequest(r)
}

fn state(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Mode, u32, String) {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        (m.mode, t.scene.inbox, m.status.clone())
    })
}

/// Q6: no window draws the message such a request stands at, so there is no card. The canvas keys went
/// dead over it until it timed out.
#[gpui::test]
fn a_request_without_a_card_leaves_the_canvas_its_keys(cx: &mut TestAppContext) {
    for clear in [true, false] {
        for asked_before in [true, false] {
            let (wb, cx) = open_live(cx);
            cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
            let moves_on = |cx: &mut VisualTestContext| match clear {
                true => tell(&wb, cx, super::clear::cleared(1)),
                false => sent_again(&wb, cx),
            };
            if asked_before {
                tell(&wb, cx, by_agent("a"));
                assert_eq!(state(&wb, cx).0, Mode::Modal, "it has its card");
                moves_on(cx);
            } else {
                moves_on(cx);
                tell(&wb, cx, by_agent("a"));
            }
            pause(&wb, cx);
            let what = format!("clear {clear}, asked before {asked_before}");
            let (mode, waiting, said) = state(&wb, cx);
            assert_eq!((mode, waiting), (Mode::Normal, 1), "{what}");
            assert!(said.contains("Waiting"), "where it is answered: {said}");
            sent(&wb, cx);
            // The canvas has its keys: Enter writes.
            cx.simulate_keystrokes("y");
            cx.simulate_keystrokes("enter");
            cx.simulate_input("on we go");
            let text = wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string());
            assert_eq!(text, "on we go", "{what}");
            assert_eq!(responses(&sent(&wb, cx)), [], "{what}");
        }
    }
}

/// Beside one without a card, a card is answered as always; and a card that is drawn again takes the
/// keys again.
#[gpui::test]
fn a_request_without_a_card_is_in_nobodys_way(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    tell(&wb, cx, by_agent("a"));
    sent_again(&wb, cx);
    let mut r = permission("r", 1);
    r.node_id = 4;
    tell(&wb, cx, Event::ControlRequest(r));
    pause(&wb, cx);
    cx.simulate_keystrokes("y");
    let calls = sent(&wb, cx);
    assert_eq!(responses(&calls), [("r".to_string(), Decision::Allow)]);
    // The one that replaced its message is deleted: the message shows again, and so does the card.
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.permissions.retain(|p| p.request_id == "a");
    });
    tell(&wb, cx, Event::NodeDeleted { node_id: 3 });
    pause(&wb, cx);
    assert_eq!(state(&wb, cx).0, Mode::Modal);
    pause(&wb, cx);
    cx.simulate_keystrokes("n");
    let calls = sent(&wb, cx);
    assert_eq!(responses(&calls), [("a".to_string(), Decision::Deny)]);
}
