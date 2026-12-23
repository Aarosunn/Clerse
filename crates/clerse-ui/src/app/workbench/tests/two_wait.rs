//! Requests that wait in several chats at once: which one a key and a click answer.

use super::requests::{active, click_decision_of, decision_of};
use super::*;
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);

/// Chat 1 (1, 2), its branch (5, 6) and chat 7 (7, 8), all on the screen.
fn three_windows(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(2400.), px(1400.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut branch = node(5, Some(2), Role::User);
        branch.content.branch_head = true;
        for n in [
            branch,
            node(6, Some(5), Role::Assistant),
            node(7, None, Role::User),
            node(8, Some(7), Role::Assistant),
        ] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.dirty = true;
    });
    draw(cx);
    wb.update(cx, |t, cx| {
        t.camera_auto = false;
        t.camera = Camera {
            pan: gpui::point(-50., -20.),
            zoom: 0.6,
        };
        cx.notify();
    });
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

fn at(id: &str, node: i64) -> PermissionRequest {
    let mut r = permission(id, 1);
    r.node_id = node;
    r
}

/// A card with two questions, their texts named after it.
fn question(id: &str, node: i64) -> PermissionRequest {
    let mut r = at(id, node);
    r.tool_name = "AskUserQuestion".into();
    r.kind = crate::fixtures::kind_of("AskUserQuestion");
    let q = |n: u32| json!({"question": format!("{id} {n}?"), "options": [{"label": "A"}, {"label": "B"}]});
    r.input = json!({"questions": [q(1), q(2)]});
    r
}

fn comes(wb: &Entity<Workbench>, cx: &mut VisualTestContext, r: PermissionRequest) {
    let msg = Incoming::msg(ServerMsg::event(Event::ControlRequest(r)));
    incoming(wb, cx, msg);
}

/// Everything is drawn, stands still and has stood there for a while.
fn rest(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    land_rows(wb, cx);
    opened(cx);
    cx.executor().advance_clock(PAUSE);
    draw(cx);
}

fn select(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) {
    wb.update_in(cx, |t, w, cx| {
        t.click_window(win, None, cx);
        w.focus(&t.focus.clone());
    });
    draw(cx);
}

fn selected(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<WinId> {
    wb.read_with(cx, |t, _| t.scene.selected)
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

fn to(id: &str, d: Decision) -> Vec<(String, Decision)> {
    vec![(id.to_string(), d)]
}

/// The tester's case: P waits longer, the user is in Q.
#[gpui::test]
fn the_selected_chats_card_answers_whoever_waits_longer(cx: &mut TestAppContext) {
    for (older, newer, win) in [(2, 8, 7), (8, 2, 1), (2, 6, 5), (6, 2, 1)] {
        let (wb, cx) = three_windows(cx);
        comes(&wb, cx, at("old", older));
        comes(&wb, cx, at("new", newer));
        select(&wb, cx, win);
        rest(&wb, cx);
        assert_eq!(active(&wb, cx), ["new"], "one card alone has the keys");
        cx.simulate_keystrokes("y");
        assert_eq!(responses(&sent(&wb, cx)), to("new", Decision::Allow));
        assert_eq!(selected(&wb, cx), Some(win), "the view stays");
        // A click answers the card it is on, here and in the other window.
        click_decision_of(&wb, cx, "new", "n");
        assert_eq!(responses(&sent(&wb, cx)), to("new", Decision::Deny));
        click_decision_of(&wb, cx, "old", "n");
        assert_eq!(responses(&sent(&wb, cx)), to("old", Decision::Deny));
    }
}

/// In a chat that waits for nothing a key only goes to the one that waits longest, and what follows at
/// once, or is held, answers nothing there.
#[gpui::test]
fn a_key_goes_to_the_oldest_card_and_only_the_next_one_answers_it(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("old", 2));
    comes(&wb, cx, question("new", 6));
    select(&wb, cx, 7);
    rest(&wb, cx);
    assert_eq!(active(&wb, cx), Vec::<String>::new());
    cx.simulate_keystrokes("y");
    draw(cx);
    assert_eq!(selected(&wb, cx), Some(1));
    assert_eq!(active(&wb, cx), ["old"]);
    let said = status(&wb, cx);
    assert!(said.starts_with("nothing answered: that chat"), "{said}");
    for _ in 0..3 {
        cx.simulate_keystrokes("y");
        cx.executor().advance_clock(Duration::from_millis(400));
        draw(cx);
    }
    let said = status(&wb, cx);
    assert!(said.starts_with("nothing answered: the card"), "{said}");
    cx.executor().advance_clock(PAUSE);
    let held = gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("y").unwrap(),
        is_held: true,
    };
    cx.simulate_event(held);
    assert_eq!(responses(&sent(&wb, cx)), []);
    rest(&wb, cx);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), to("old", Decision::Allow));
    // Answered: the next key goes to the other one, and answers nothing.
    resolved(&wb, cx, "old", true);
    rest(&wb, cx);
    cx.simulate_keystrokes("1");
    assert_eq!(selected(&wb, cx), Some(5));
    rest(&wb, cx);
    cx.simulate_keystrokes("1");
    rest(&wb, cx);
    cx.simulate_keystrokes("2");
    let calls = sent(&wb, cx);
    let answers = calls.iter().find_map(|c| match c {
        Call::PermissionRespond { updated_input, .. } => {
            Some(updated_input.clone()?["answers"].clone())
        }
        _ => None,
    });
    assert_eq!(answers, Some(json!({"new 1?": "A", "new 2?": "B"})));
}

/// While the camera is still on its way, a key answers nothing, however long the card has been there.
#[gpui::test]
fn no_key_answers_while_the_view_moves(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("r", 2));
    rest(&wb, cx);
    // Motion is off in tests, so nothing is ever under way by itself.
    wb.update(cx, |t, _| t.zooming = Some(gpui::Task::ready(())));
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), []);
    wb.update(cx, |t, _| t.zooming = None);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), [], "the pause begins again");
    rest(&wb, cx);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), to("r", Decision::Allow));
}

/// The card with the keys is off the screen: the first key brings it back.
#[gpui::test]
fn a_card_out_of_sight_is_shown_before_a_key_answers_it(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, question("r", 2));
    rest(&wb, cx);
    wb.update(cx, |t, cx| {
        t.camera_auto = false;
        t.camera.pan.x -= 5000.;
        cx.notify();
    });
    rest(&wb, cx);
    for key in ["n", "1", "enter"] {
        wb.update(cx, |t, cx| {
            t.camera.pan.x -= 5000.;
            cx.notify();
        });
        rest(&wb, cx);
        cx.simulate_keystrokes(key);
        let said = status(&wb, cx);
        assert!(said.contains("out of sight"), "{key}: {said}");
        assert_eq!(responses(&sent(&wb, cx)), [], "{key}");
        rest(&wb, cx);
    }
    cx.simulate_keystrokes("n");
    assert_eq!(responses(&sent(&wb, cx)), to("r", Decision::Deny));
}

/// Two half answered questions, clicked in turns: each card shows how far it is itself, and sends
/// what was picked on it.
#[gpui::test]
fn clicks_in_turns_on_two_questions_stay_apart(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, question("p", 2));
    comes(&wb, cx, question("q", 8));
    comes(&wb, cx, question("same", 8));
    rest(&wb, cx);
    let shown = |cx: &mut VisualTestContext| {
        use crate::canvas::scene::{Body, Item};
        draw(cx);
        let mut all: Vec<String> = wb.read_with(cx, |t, _| {
            let items = t.scene.windows.iter().filter_map(|w| match &w.body {
                Body::Thread { items, .. } => Some(items),
                _ => None,
            });
            (items.flat_map(|i| i.iter()))
                .filter_map(|i| match i {
                    Item::Permission(p) => Some(p.title.clone()),
                    _ => None,
                })
                .collect()
        });
        all.sort();
        all
    };
    assert_eq!(shown(cx), ["p 1?", "q 1?", "same 1?"]);
    click_decision_of(&wb, cx, "p", "1");
    assert_eq!(shown(cx), ["p 2?", "q 1?", "same 1?"]);
    click_decision_of(&wb, cx, "same", "2");
    rest(&wb, cx); // the other card of this window may have moved
    click_decision_of(&wb, cx, "q", "1");
    assert_eq!(shown(cx), ["p 2?", "q 2?", "same 2?"], "each at its own");
    assert_eq!(responses(&sent(&wb, cx)), []);
    for (id, key, want) in [
        ("p", "2", json!({"p 1?": "A", "p 2?": "B"})),
        ("same", "1", json!({"same 1?": "B", "same 2?": "A"})),
        ("q", "1", json!({"q 1?": "A", "q 2?": "A"})),
    ] {
        rest(&wb, cx);
        click_decision_of(&wb, cx, id, key);
        let calls = sent(&wb, cx);
        assert_eq!(responses(&calls), to(id, Decision::Allow));
        let Some(Call::PermissionRespond {
            updated_input: Some(input),
            ..
        }) = calls
            .iter()
            .find(|c| matches!(c, Call::PermissionRespond { .. }))
        else {
            panic!("{calls:?}")
        };
        assert_eq!(input["answers"], want);
    }
}

/// The request is taken back, or its time is up, in the moment of the press: the click falls on what
/// is still drawn, the key on what is not any more. Neither answers the card that is left.
#[gpui::test]
fn a_card_that_goes_in_the_moment_of_the_press_passes_nothing_on(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("old", 2));
    comes(&wb, cx, at("a", 8));
    comes(&wb, cx, at("b", 8));
    select(&wb, cx, 7);
    rest(&wb, cx);
    let button = decision_of(&wb, cx, "a", "y");
    let place = cx.debug_bounds(button).unwrap().center();
    // Gone in the model, not yet on the screen.
    let goes = |cx: &mut VisualTestContext, id: &str| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.on_incoming(Incoming::msg(ServerMsg::event(Event::PermissionResolved {
                request_id: id.into(),
                node_id: None,
                allowed: false,
                reason: String::new(),
                tool_use_id: None,
                agent_id: None,
                outcome: Some(clerse_protocol::PermissionOutcome::TimedOut),
                resolved_at: None,
                message: None,
            })));
        });
    };
    goes(cx, "a");
    wb.update_in(cx, |t, w, cx| {
        let l = t.live_ref().unwrap();
        let mut drawn = l.request_of_item.iter();
        let (win, item) = *drawn.find(|(_, r)| *r == "a").expect("still drawn").0;
        t.click_decision(win, item, "y", w, cx)
    });
    assert_eq!(responses(&sent(&wb, cx)), []);
    assert!(status(&wb, cx).contains("does not wait any more"));
    // Drawn: the next card stands where the button was. The second press of a double click is not
    // for it.
    draw(cx);
    click(cx, place);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), []);
    rest(&wb, cx);
    goes(cx, "b");
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), [], "not the old one's");
    rest(&wb, cx);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), to("old", Decision::Allow));
}

/// A request that comes elsewhere takes neither the view nor the keys from the card one reads.
#[gpui::test]
fn a_new_request_leaves_the_keys_where_they_are(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, question("mine", 8));
    rest(&wb, cx);
    assert_eq!(selected(&wb, cx), Some(7));
    cx.simulate_keystrokes("1");
    comes(&wb, cx, question("other", 2));
    draw(cx);
    assert_eq!(selected(&wb, cx), Some(7));
    assert_eq!(active(&wb, cx), ["mine"]);
    rest(&wb, cx);
    cx.simulate_keystrokes("1");
    assert_eq!(responses(&sent(&wb, cx)), to("mine", Decision::Allow));
}

/// `r` and "Other" open the field of the card they are on, and what is written goes to that one.
#[gpui::test]
fn words_go_to_the_card_they_are_written_on(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("old", 2));
    comes(&wb, cx, at("a", 8));
    comes(&wb, cx, at("b", 8));
    rest(&wb, cx);
    click_decision_of(&wb, cx, "b", "r");
    draw(cx);
    cx.simulate_input("not that");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert_eq!(responses(&calls), to("b", Decision::Deny));
    assert!(
        calls.iter().any(
            |c| matches!(c, Call::PermissionRespond { message: Some(m), .. } if m == "not that")
        )
    );
}

/// A press lasts some frames, and the chat it is in is the selected one from its first: the button
/// stays under the pointer until it is let go.
#[gpui::test]
fn a_slow_click_in_another_chat_answers_there(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    let mut tall = at("old", 2);
    tall.details = (0..60).map(|i| format!("line {i}")).collect();
    comes(&wb, cx, tall);
    comes(&wb, cx, at("new", 8));
    select(&wb, cx, 7);
    rest(&wb, cx);
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, cx| {
            w.follow_tail = true;
            w.user_scrolled(px(-1e6));
            cx.notify();
        })
    });
    rest(&wb, cx);
    let button = decision_of(&wb, cx, "old", "n");
    let place = cx.debug_bounds(button).unwrap().center();
    cx.simulate_mouse_down(place, gpui::MouseButton::Left, Default::default());
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(50));
        draw(cx);
    }
    cx.simulate_mouse_up(place, gpui::MouseButton::Left, Default::default());
    assert_eq!(responses(&sent(&wb, cx)), to("old", Decision::Deny));
    draw(cx);
    assert_eq!(
        selected(&wb, cx),
        Some(1),
        "its chat is the selected one now"
    );
}
