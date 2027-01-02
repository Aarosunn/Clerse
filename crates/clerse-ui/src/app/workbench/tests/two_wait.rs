use super::cards::{PAUSE, pause};
use super::requests::{active, click_decision_of, decision_of};
use super::*;
use std::time::Duration;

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

fn select(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) {
    wb.update_in(cx, |t, w, cx| {
        t.click_window(win, None, cx);
        w.focus(&t.focus.clone(), cx);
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

#[gpui::test]
fn the_selected_chats_card_answers_whoever_waits_longer(cx: &mut TestAppContext) {
    for (older, newer, win) in [(2, 8, 7), (8, 2, 1), (2, 6, 5), (6, 2, 1)] {
        let (wb, cx) = three_windows(cx);
        comes(&wb, cx, at("old", older));
        comes(&wb, cx, at("new", newer));
        select(&wb, cx, win);
        pause(&wb, cx);
        assert_eq!(active(&wb, cx), ["new"], "one card alone has the keys");
        cx.simulate_keystrokes("y");
        assert_eq!(responses(&sent(&wb, cx)), to("new", Decision::Allow));
        assert_eq!(selected(&wb, cx), Some(win), "the view stays");
        click_decision_of(&wb, cx, "new", "n");
        assert_eq!(responses(&sent(&wb, cx)), to("new", Decision::Deny));
        click_decision_of(&wb, cx, "old", "n");
        assert_eq!(responses(&sent(&wb, cx)), to("old", Decision::Deny));
    }
}

#[gpui::test]
fn a_key_goes_to_the_oldest_card_and_only_the_next_one_answers_it(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("old", 2));
    comes(&wb, cx, question("new", 6));
    select(&wb, cx, 7);
    pause(&wb, cx);
    assert_eq!(active(&wb, cx), Vec::<String>::new());
    cx.simulate_keystrokes("y");
    draw(cx);
    assert_eq!(selected(&wb, cx), Some(1));
    assert_eq!(active(&wb, cx), ["old"]);
    let said = status(&wb, cx);
    assert!(said.starts_with("nothing answered: that chat"), "{said}");
    let whose = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status_scope());
    assert_eq!(whose, Some(2), "not the line of the next chat selected");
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
        prefer_character_input: false,
    };
    cx.simulate_event(held);
    assert_eq!(responses(&sent(&wb, cx)), []);
    pause(&wb, cx);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), to("old", Decision::Allow));
    resolved(&wb, cx, "old", true);
    pause(&wb, cx);
    cx.simulate_keystrokes("1");
    assert_eq!(selected(&wb, cx), Some(5));
    pause(&wb, cx);
    cx.simulate_keystrokes("1");
    pause(&wb, cx);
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

#[gpui::test]
fn no_key_answers_while_the_view_moves(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("r", 2));
    pause(&wb, cx);
    wb.update(cx, |t, _| t.zooming = Some(gpui::Task::ready(())));
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), []);
    wb.update(cx, |t, _| t.zooming = None);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), [], "the pause begins again");
    pause(&wb, cx);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), to("r", Decision::Allow));
}

#[gpui::test]
fn a_card_out_of_sight_is_shown_before_a_key_answers_it(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, question("r", 2));
    pause(&wb, cx);
    wb.update(cx, |t, cx| {
        t.camera_auto = false;
        t.camera.pan.x -= 5000.;
        cx.notify();
    });
    pause(&wb, cx);
    for key in ["n", "1", "enter"] {
        wb.update(cx, |t, cx| {
            t.camera.pan.x -= 5000.;
            cx.notify();
        });
        pause(&wb, cx);
        cx.simulate_keystrokes(key);
        let said = status(&wb, cx);
        assert!(said.contains("out of sight"), "{key}: {said}");
        assert_eq!(responses(&sent(&wb, cx)), [], "{key}");
        pause(&wb, cx);
    }
    cx.simulate_keystrokes("n");
    assert_eq!(responses(&sent(&wb, cx)), to("r", Decision::Deny));
}

#[gpui::test]
fn a_card_behind_a_large_name_is_shown_before_a_key_answers_it(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    super::plus::stand(&wb, cx, &[(1, 0), (7, 1)]);
    select(&wb, cx, 1);
    click_on(cx, "minimap-open");
    pause(&wb, cx);
    let goes_far = |cx: &mut VisualTestContext, by_hand: Option<f32>| match by_hand {
        None => click_on(cx, "see-all"),
        Some(zoom) => wb.update(cx, |t, cx| t.set_zoom(zoom, gpui::point(1200., 700.), cx)),
    };
    let view =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| (t.drawn_camera().zoom, t.sees_all()));
    goes_far(cx, None);
    comes(&wb, cx, at("r", 2));
    for (by_hand, key) in [
        (None, "y"),
        (None, "a"),
        (None, "n"),
        (Some(0.2), "y"),
        (Some(0.3), "a"),
        (Some(0.37), "y"),
    ] {
        pause(&wb, cx);
        if view(cx).0 >= 0.4 {
            goes_far(cx, by_hand);
            pause(&wb, cx);
        }
        let (zoom, all) = view(cx);
        assert!(
            zoom < 0.4 && all == by_hand.is_none(),
            "{by_hand:?}: {zoom}"
        );
        cx.simulate_keystrokes(key);
        assert_eq!(responses(&sent(&wb, cx)), [], "{key} at {zoom}");
        let said = status(&wb, cx);
        assert!(said.contains("out of sight"), "{key} at {zoom}: {said}");
        pause(&wb, cx);
        let (near, all) = view(cx);
        assert!(near >= 0.4 && !all, "{key} at {zoom}: {near}");
    }
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), to("r", Decision::Allow));
}

#[gpui::test]
fn clicks_in_turns_on_two_questions_stay_apart(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, question("p", 2));
    comes(&wb, cx, question("q", 8));
    comes(&wb, cx, question("same", 8));
    pause(&wb, cx);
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
    pause(&wb, cx);
    click_decision_of(&wb, cx, "q", "1");
    assert_eq!(shown(cx), ["p 2?", "q 2?", "same 2?"], "each at its own");
    assert_eq!(responses(&sent(&wb, cx)), []);
    for (id, key, want) in [
        ("p", "2", json!({"p 1?": "A", "p 2?": "B"})),
        ("same", "1", json!({"same 1?": "B", "same 2?": "A"})),
        ("q", "1", json!({"q 1?": "A", "q 2?": "A"})),
    ] {
        pause(&wb, cx);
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

#[gpui::test]
fn a_card_that_goes_in_the_moment_of_the_press_passes_nothing_on(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("old", 2));
    comes(&wb, cx, at("a", 8));
    comes(&wb, cx, at("b", 8));
    select(&wb, cx, 7);
    pause(&wb, cx);
    let button = decision_of(&wb, cx, "a", "y");
    let place = cx.debug_bounds(button).unwrap().center();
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
        let (win, _) = *drawn.find(|(_, r)| *r == "a").expect("still drawn").0;
        t.click_decision(win, "a", "y", w, cx);
    });
    assert_eq!(responses(&sent(&wb, cx)), []);
    assert!(status(&wb, cx).contains("does not wait any more"));
    draw(cx);
    click(cx, place);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), []);
    pause(&wb, cx);
    goes(cx, "b");
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), [], "not the old one's");
    pause(&wb, cx);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), to("old", Decision::Allow));
}

#[gpui::test]
fn a_new_request_leaves_the_keys_where_they_are(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, question("mine", 8));
    pause(&wb, cx);
    assert_eq!(selected(&wb, cx), Some(7));
    cx.simulate_keystrokes("1");
    comes(&wb, cx, question("other", 2));
    draw(cx);
    assert_eq!(selected(&wb, cx), Some(7));
    assert_eq!(active(&wb, cx), ["mine"]);
    pause(&wb, cx);
    cx.simulate_keystrokes("1");
    assert_eq!(responses(&sent(&wb, cx)), to("mine", Decision::Allow));
}

#[gpui::test]
fn words_go_to_the_card_they_are_written_on(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("old", 2));
    comes(&wb, cx, at("a", 8));
    comes(&wb, cx, at("b", 8));
    pause(&wb, cx);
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

#[gpui::test]
fn a_slow_click_in_another_chat_answers_there(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    let mut tall = at("old", 2);
    tall.details = (0..60).map(|i| format!("line {i}")).collect();
    comes(&wb, cx, tall);
    comes(&wb, cx, at("new", 8));
    select(&wb, cx, 7);
    pause(&wb, cx);
    wb.update(cx, |t, cx| {
        t.windows[&1].update(cx, |w, cx| {
            w.follow_tail = true;
            w.scroll.set_offset(point(px(0.), px(-1e6)));
            w.user_scrolled(false);
            cx.notify();
        });
    });
    pause(&wb, cx);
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

pub(super) fn words_typed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let field = t.perm_reply.as_ref()?.input.read(cx);
        Some(field.content.to_string())
    })
}

#[gpui::test]
fn the_words_on_a_card_stay_when_the_field_of_another_opens(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("one", 2));
    comes(&wb, cx, at("two", 8));
    comes(&wb, cx, question("asks", 6));
    pause(&wb, cx);
    for (id, key, there, typed) in [
        ("one", "r", "", "keep the old näme"),
        ("two", "r", "", "not this file"),
        ("one", "r", "keep the old näme", " please"),
        ("asks", "3", "", "neither"),
        ("two", "r", "not this file", ""),
        ("asks", "3", "neither", ""),
        ("one", "r", "keep the old näme please", ""),
    ] {
        if id == "asks" {
            select(&wb, cx, 5);
        }
        click_decision_of(&wb, cx, id, key);
        assert_eq!(words_typed(&wb, cx).as_deref(), Some(there), "{id}");
        assert_eq!(active(&wb, cx), [id]);
        cx.simulate_input(typed);
    }
    assert_eq!(responses(&sent(&wb, cx)), []);
}

fn types(cx: &mut VisualTestContext, text: &str) {
    for c in text.chars() {
        cx.executor().advance_clock(Duration::from_millis(120));
        types_at_once(cx, c.encode_utf8(&mut [0; 4]));
    }
}

fn types_at_once(cx: &mut VisualTestContext, text: &str) {
    for c in text.chars() {
        let keystroke = gpui::Keystroke {
            key: if c == ' ' { "space".into() } else { c.into() },
            key_char: Some(c.into()),
            ..Default::default()
        };
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        draw(cx);
    }
}

fn waits_beside(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("old", 2));
    select(&wb, cx, 7);
    pause(&wb, cx);
    (wb, cx)
}

fn only_a_pause_gives_the_card_its_keys(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    assert_eq!(responses(&sent(wb, cx)), []);
    assert_eq!(selected(wb, cx), Some(1), "the card is shown");
    pause(wb, cx);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(wb, cx)), to("old", Decision::Allow));
}

#[gpui::test]
fn a_sentence_typed_beside_the_chat_that_waits_answers_nothing(cx: &mut TestAppContext) {
    for sentence in ["too many", "to zoom room"] {
        let (wb, cx) = waits_beside(cx);
        types(cx, sentence);
        only_a_pause_gives_the_card_its_keys(&wb, cx);
    }
}

fn writes(cx: &mut VisualTestContext, text: &str) {
    for c in text.chars() {
        cx.executor().advance_clock(Duration::from_millis(120));
        cx.simulate_keystrokes(&match c {
            ' ' => "space".to_string(),
            '\n' => "enter".to_string(),
            c => c.to_string(),
        });
        draw(cx);
    }
}

fn no_box_has_a_letter(wb: &Entity<Workbench>, cx: &mut VisualTestContext, typed: &str) {
    let (box_open, words) = cx.update(|w, cx| {
        let t = wb.read(cx);
        let mut words: Vec<String> = t.drafts.values().map(|m| m.text.clone()).collect();
        words.push(t.input.read(cx).text().to_string());
        words.retain(|w| !w.is_empty());
        (t.input.read(cx).focus.is_focused(w), words)
    });
    assert_eq!(words, Vec::<String>::new(), "{typed:?}");
    assert!(!box_open, "{typed:?}: the caret is in no box");
    let calls = sent_all(wb, cx);
    let message = |c: &&Call| matches!(c, Call::TurnSend { .. });
    assert_eq!(calls.iter().find(message), None, "{typed:?}");
    assert_eq!(responses(&calls), [], "{typed:?}");
}

#[gpui::test]
fn no_i_of_a_sentence_opens_the_box_of_the_chat_that_waits(cx: &mut TestAppContext) {
    let (wb, cx) = waits_beside(cx);
    writes(cx, "try it again\n");
    no_box_has_a_letter(&wb, cx, "try it again");
    only_a_pause_gives_the_card_its_keys(&wb, cx);
}

#[gpui::test]
fn no_i_or_enter_in_the_middle_of_the_words_opens_the_box(cx: &mut TestAppContext) {
    for typed in ["save this file\n", "send\nthen wait\n", "will do", "go\non"] {
        let (wb, cx) = waits_beside(cx);
        writes(cx, typed);
        no_box_has_a_letter(&wb, cx, typed);
    }
}

#[gpui::test]
fn no_i_opens_the_box_when_another_card_comes_to_the_front_meanwhile(cx: &mut TestAppContext) {
    for hangs in [Duration::ZERO, Duration::from_secs(1)] {
        let (wb, cx) = waits_beside(cx);
        comes(&wb, cx, at("next", 2));
        writes(cx, "try");
        cx.dispatcher.scheduler().clock().advance(hangs);
        resolved(&wb, cx, "old", true);
        draw(cx);
        assert_eq!(active(&wb, cx), ["next"]);
        cx.simulate_keystrokes("i");
        writes(cx, "t again\n");
        no_box_has_a_letter(&wb, cx, "try it again");
    }
}

#[gpui::test]
fn no_i_or_enter_opens_the_box_after_the_key_that_goes_to_the_waiting_chat(
    cx: &mut TestAppContext,
) {
    for typed in ["hi\n", "hi\nthere\n", "if so\n", "\nit works\n", "\n\nso\n"] {
        let (wb, cx) = waits_beside(cx);
        writes(cx, typed);
        assert_eq!(selected(&wb, cx), Some(1), "{typed:?}");
        no_box_has_a_letter(&wb, cx, typed);
    }
}

#[gpui::test]
fn no_enter_opens_the_box_after_an_i_that_is_held(cx: &mut TestAppContext) {
    for goes_there in ["i", "enter"] {
        let (wb, cx) = waits_beside(cx);
        cx.simulate_keystrokes(goes_there);
        draw(cx);
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("i").unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
        writes(cx, "\nso\n");
        no_box_has_a_letter(&wb, cx, goes_there);
    }
}

#[derive(Clone, Copy, Debug)]
enum NotReady {
    OutOfSight,
    Moves,
    Folded,
}

#[gpui::test]
fn no_i_opens_the_box_after_a_letter_that_only_shows_the_card(cx: &mut TestAppContext) {
    use NotReady::*;
    for (card, typed) in [
        (OutOfSight, "will do\n"),
        (OutOfSight, "nice work\n"),
        (OutOfSight, "right, do it\n"),
        (OutOfSight, "time to go\n"),
        (OutOfSight, "kill it\n"),
        (Moves, "will do\n"),
        (Moves, "right, do it\n"),
        (Folded, "nice work\n"),
        (Folded, "did it\n"),
    ] {
        let (wb, cx) = waits_beside(cx);
        select(&wb, cx, 1);
        pause(&wb, cx);
        wb.update(cx, |t, cx| {
            match card {
                OutOfSight => {
                    t.camera_auto = false;
                    t.camera.pan.x -= 5000.;
                }
                Moves => t.zooming = Some(gpui::Task::ready(())),
                Folded => {
                    let l = t.live_mut().unwrap();
                    l.ui.folded_chats.insert(1);
                    l.dirty = true;
                }
            }
            cx.notify();
        });
        pause(&wb, cx);
        writes(cx, typed);
        no_box_has_a_letter(&wb, cx, &format!("{card:?} {typed}"));
    }
}

fn opens_the_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext, key: &str, why: &str) {
    cx.simulate_keystrokes(key);
    draw(cx);
    writes(cx, "it is");
    let text = wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string());
    assert_eq!(text, "it is", "{key}, {why}");
    assert_eq!(selected(wb, cx), Some(1), "{key}, {why}");
    assert_eq!(responses(&sent(wb, cx)), [], "{key}, {why}");
}

#[gpui::test]
fn i_and_enter_open_the_box_when_nothing_was_typed_before(cx: &mut TestAppContext) {
    for key in ["i", "enter"] {
        let (wb, cx) = three_windows(cx);
        select(&wb, cx, 1);
        comes(&wb, cx, at("old", 2));
        opens_the_box(&wb, cx, key, "the first key");

        let (wb, cx) = waits_beside(cx);
        select(&wb, cx, 1);
        opens_the_box(&wb, cx, key, "after a click");

        let (wb, cx) = waits_beside(cx);
        select(&wb, cx, 1);
        cx.simulate_keystrokes("shift-left ctrl-shift-y left");
        opens_the_box(&wb, cx, key, "after keys that type nothing");

        let (wb, cx) = waits_beside(cx);
        writes(cx, "try");
        cx.executor().advance_clock(PAUSE);
        opens_the_box(&wb, cx, key, "after a pause");

        let (wb, cx) = waits_beside(cx);
        writes(cx, "try");
        let head = super::windows::head_of(cx, 1).center();
        click(cx, head);
        draw(cx);
        opens_the_box(&wb, cx, key, "after letters and a click");

        let (wb, cx) = waits_beside(cx);
        select(&wb, cx, 1);
        cx.simulate_keystrokes("i");
        writes(cx, "wait");
        wb.update(cx, |t, cx| t.input.update(cx, |i, _| i.fill(String::new())));
        cx.simulate_keystrokes("escape");
        opens_the_box(&wb, cx, key, "after letters in the box");
    }
}

#[gpui::test]
fn a_window_that_hangs_makes_no_pause_in_the_typing(cx: &mut TestAppContext) {
    for (before, after) in [("t", "ya"), ("too", " many")] {
        let (wb, cx) = waits_beside(cx);
        types(cx, before);
        let clock = cx.dispatcher.scheduler().clock();
        clock.advance(Duration::from_secs(1));
        types_at_once(cx, after);
        only_a_pause_gives_the_card_its_keys(&wb, cx);
    }
}

#[gpui::test]
fn a_pause_after_a_held_key_gives_the_card_its_keys_back(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    comes(&wb, cx, at("r", 2));
    select(&wb, cx, 1);
    pause(&wb, cx);
    let mut keystroke = gpui::Keystroke::parse("s").unwrap();
    keystroke.key_char = Some("s".into());
    let held = gpui::KeyDownEvent {
        keystroke,
        is_held: true,
        prefer_character_input: false,
    };
    cx.simulate_event(held);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), []);
    cx.executor().advance_clock(PAUSE);
    cx.simulate_keystrokes("y");
    assert_eq!(responses(&sent(&wb, cx)), to("r", Decision::Allow));
}
