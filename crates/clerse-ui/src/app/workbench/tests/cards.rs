//! Request cards that are not there, or only in part: what the keys do then.

use super::requests::decision_of;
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

/// The way the status line names is there: the Hub's Waiting has the request, and answers it.
#[gpui::test]
fn a_request_without_a_card_is_answered_in_the_hub(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    tell(&wb, cx, by_agent("a"));
    sent_again(&wb, cx);
    pause(&wb, cx);
    click_on(cx, "rail-Inbox");
    pause(&wb, cx);
    sent(&wb, cx);
    cx.simulate_keystrokes("n");
    // Held for the Hub's undo window, then sent (hub::live::due).
    let calls: Vec<_> = wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        (0..crate::hub::live::HOLD_TICKS)
            .flat_map(|_| crate::hub::live::due(&mut m.menu, &m.permissions, 0))
            .collect()
    });
    assert_eq!(responses(&calls), [("a".to_string(), Decision::Deny)]);
}

/// Q10: half of a card is not what it asks. All of it has to stand on the screen before a key answers.
#[gpui::test]
fn a_key_answers_only_a_card_that_shows_whole(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let mut r = permission("r", 1);
    r.details = (0..8).map(|i| format!("line {i}")).collect();
    tell(&wb, cx, Event::ControlRequest(r));
    pause(&wb, cx);
    let button = decision_of(&wb, cx, "r", "y");
    // The bottom row of the card is on the canvas, and most of it, but its head is above the edge. Then
    // the same at the left.
    for by in [(0., -1.), (-1., 0.)] {
        let at = cx.debug_bounds(button).unwrap();
        wb.update(cx, |t, cx| {
            t.camera_auto = false;
            t.glide = None;
            t.camera.pan.x += by.0 * (f32::from(at.left()) - 76.);
            t.camera.pan.y += by.1 * (f32::from(at.top()) - 90.);
            cx.notify();
        });
        cx.executor().advance_clock(PAUSE);
        draw(cx);
        cx.simulate_keystrokes("y");
        assert_eq!(responses(&sent(&wb, cx)), [], "{by:?}");
        let said = state(&wb, cx).2;
        assert!(said.contains("out of sight"), "{by:?}: {said}");
        pause(&wb, cx);
    }
    cx.simulate_keystrokes("y");
    let calls = sent(&wb, cx);
    assert_eq!(responses(&calls), [("r".to_string(), Decision::Allow)]);
}

/// However near one is: a card larger than the screen can be answered too.
#[gpui::test]
fn a_card_larger_than_the_screen_still_takes_keys(cx: &mut TestAppContext) {
    for (zoom, rows) in [(2., 1), (1., 80), (2., 80)] {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(900.), px(600.)));
        let mut r = permission("r", 1);
        r.details = (0..rows).map(|i| format!("line {i}")).collect();
        tell(&wb, cx, Event::ControlRequest(r));
        wb.update(cx, |t, cx| {
            t.camera_auto = false;
            t.glide = None;
            t.camera.zoom = zoom;
            cx.notify();
        });
        pause(&wb, cx);
        let mut presses = 0;
        while responses(&sent(&wb, cx)).is_empty() {
            presses += 1;
            assert!(presses < 5, "zoom {zoom}, {rows} rows: no key ever answers");
            cx.simulate_keystrokes("n");
            pause(&wb, cx);
        }
    }
}

/// Q8: all that stands on a card which can only be denied does something.
#[gpui::test]
fn every_button_of_a_card_that_can_only_be_denied_works(cx: &mut TestAppContext) {
    for key in ["n", "d", "r"] {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        let mut r = permission("r", 1);
        r.allow = clerse_protocol::Allow::No;
        tell(&wb, cx, Event::ControlRequest(r));
        pause(&wb, cx);
        let button = decision_of(&wb, cx, "r", key);
        let at = cx
            .debug_bounds(button)
            .unwrap_or_else(|| panic!("`{key}` has no click"));
        cx.simulate_click(at.center(), Modifiers::none());
        draw(cx);
        if key == "r" {
            assert!(wb.read_with(cx, |t, _| t.perm_reply.is_some()), "its field");
            continue;
        }
        let want = if key == "n" {
            Decision::Deny
        } else {
            Decision::Defer
        };
        assert_eq!(responses(&sent(&wb, cx)), [("r".to_string(), want)]);
    }
}
