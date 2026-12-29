use super::unsent::{App, app, chat, finds, left, opens, opens_with, select};
use super::*;
use crate::canvas::scene::{Body, Item, PermissionCard};
use crate::hub::live::{Editing, HOLD_TICKS, Layer};
use clerse_protocol::NodeStatus;

fn card_ready(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    draw(cx);
    land_rows(wb, cx);
    let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(grace);
    draw(cx);
}

fn asks(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ask: &PermissionRequest) {
    let event = Event::ControlRequest(ask.clone());
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    card_ready(wb, cx);
}

fn reads_requests(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    waiting: &[&PermissionRequest],
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let read = Call::EventsSubscribe { project_id: 1 };
            l.model.on_response(&read, Ok(json!(waiting)));
            l.dirty = true;
        });
    });
    draw(cx);
    card_ready(wb, cx);
}

fn field(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    let input = wb.read_with(cx, |t, _| t.perm_reply.as_ref().map(|r| r.input.clone()))?;
    Some(input.read_with(cx, |i, _| i.content.to_string()))
}

fn open(cx: &mut TestAppContext) -> App<'_> {
    app(cx, chat(NodeStatus::Streaming))
}

fn bash(id: &str) -> PermissionRequest {
    let mut ask = permission(id, 1);
    (ask.requested_at, ask.tool_use_id) = (Some(1), Some(format!("tool of {id}")));
    ask
}

fn question() -> PermissionRequest {
    let mut ask = bash("q1");
    ask.tool_name = "AskUserQuestion".into();
    ask.kind = crate::fixtures::kind_of("AskUserQuestion");
    ask.input = json!({"questions": [
        {"question": "one?", "options": [{"label": "A"}]},
        {"question": "two?", "options": [{"label": "B"}]},
    ]});
    ask
}

#[gpui::test]
fn a_reason_typed_on_a_card_outlives_the_app(cx: &mut TestAppContext) {
    let ask = bash("r1");
    let mut later = ask.clone();
    later.requested_at = Some(9);
    for folded in [false, true] {
        let (wb, first) = open(cx);
        asks(&wb, first, &ask);
        first.simulate_keystrokes("r");
        first.simulate_input("not thäre");
        if folded {
            wb.update_in(first, |t, w, cx| t.fold(Some(1), w, cx));
            draw(first);
            assert_eq!(field(&wb, first), None);
        }
        let all = left(&wb, first);
        assert_eq!(all.len(), 1, "folded: {folded}, {all:?}");

        for (waiting, in_field, in_box) in [
            (Some(&ask), "not thäre", ""),
            (Some(&later), "", "not thäre"),
            (None, "", "not thäre"),
        ] {
            let (wb, cx) = open(cx);
            finds(&wb, cx, all.clone());
            select(&wb, cx, 2);
            assert_eq!(box_text(&wb, cx), "", "not known yet");
            assert_eq!(left(&wb, cx), all);
            reads_requests(&wb, cx, &Vec::from_iter(waiting));
            assert_eq!(box_text(&wb, cx), in_box);
            if waiting.is_some() {
                assert_eq!(left(&wb, cx) == all, in_box.is_empty());
                cx.simulate_keystrokes("r");
                assert_eq!(field(&wb, cx).as_deref(), Some(in_field));
            }
            assert_eq!(responses(&sent(&wb, cx)), []);
        }
    }
}

#[gpui::test]
fn a_question_goes_on_where_the_last_app_left_it(cx: &mut TestAppContext) {
    let ask = question();
    let (wb, picks) = open(cx);
    asks(&wb, picks, &ask);
    picks.simulate_keystrokes("1");
    card_ready(&wb, picks);
    picks.simulate_keystrokes("2");
    picks.simulate_input("  ");
    assert_eq!(field(&wb, picks).as_deref(), Some("  "));
    assert_eq!(left(&wb, picks), [], "no words of the user's own");
    for (typed, in_box) in [("to", "to\n\nmine"), ("", "mine")] {
        let (wb, first) = open(cx);
        asks(&wb, first, &ask);
        first.simulate_keystrokes("2");
        first.simulate_input("mine");
        first.simulate_keystrokes("enter");
        card_ready(&wb, first);
        first.simulate_keystrokes("2");
        first.simulate_input(typed);
        assert_eq!(field(&wb, first).as_deref(), Some(typed));
        let all = left(&wb, first);

        let (wb, second) = open(cx);
        finds(&wb, second, all.clone());
        reads_requests(&wb, second, &[&ask]);
        assert_eq!(left(&wb, second), all);
        second.simulate_keystrokes("2");
        assert_eq!(field(&wb, second).as_deref(), Some(typed));
        second.simulate_input("o");
        second.simulate_keystrokes("enter");
        let calls = sent(&wb, second);
        let [
            Call::PermissionRespond {
                updated_input: Some(input),
                ..
            },
        ] = &calls[..]
        else {
            panic!("{calls:?}")
        };
        let said = json!({"one?": "mine", "two?": format!("{typed}o")});
        assert_eq!(input["answers"], said);

        let (wb, third) = open(cx);
        finds(&wb, third, all);
        reads_requests(&wb, third, &[]);
        select(&wb, third, 2);
        assert_eq!(box_text(&wb, third), in_box);
    }
}

fn cards(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<PermissionCard> {
    wb.read_with(cx, |t, _| {
        let of = |body: &Body| match body {
            Body::Thread { items, .. } => Vec::from_iter(items.iter().filter_map(|i| match i {
                Item::Permission(card) => Some(card.clone()),
                _ => None,
            })),
            _ => vec![],
        };
        t.scene.windows.iter().flat_map(|w| of(&w.body)).collect()
    })
}

fn several() -> PermissionRequest {
    let mut ask = question();
    ask.input = json!({"questions": [
        {"question": "one?", "multiSelect": true, "options": [{"label": "A"}, {"label": "B"}]},
    ]});
    ask
}

fn answer_is_lost(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let calls = sent(wb, cx);
    let mut answers = (calls.iter()).filter(|c| matches!(c, Call::PermissionRespond { .. }));
    let answer = answers.next().expect("an answer went out");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.on_lost(9, answer));
    });
    draw(cx);
}

#[gpui::test]
fn a_question_is_drawn_where_it_goes_on(cx: &mut TestAppContext) {
    for (ask, keys, lost) in [
        (question(), "2", false),
        (several(), "1 3", false),
        (question(), "2", true),
    ] {
        let (wb, first) = open(cx);
        asks(&wb, first, &ask);
        let begins = cards(&wb, first);
        first.simulate_keystrokes(keys);
        first.simulate_input("mine");
        first.simulate_keystrokes("enter");
        if lost {
            card_ready(&wb, first);
            first.simulate_keystrokes("2");
            first.simulate_input("too");
            first.simulate_keystrokes("enter");
            answer_is_lost(&wb, first);
        }
        draw(first);
        let was = cards(&wb, first);
        assert_ne!(was, begins, "{keys} {lost}");
        let all = left(&wb, first);
        assert_eq!(all.len(), 1);

        for found_first in [true, false] {
            let (wb, cx) = open(cx);
            if found_first {
                finds(&wb, cx, all.clone());
                reads_requests(&wb, cx, &[&ask]);
            } else {
                reads_requests(&wb, cx, &[&ask]);
                finds(&wb, cx, all.clone());
            }
            assert_eq!(cards(&wb, cx), was, "{keys} {lost} {found_first}");
        }
    }
}

#[gpui::test]
fn each_change_of_the_field_asks_for_a_save(cx: &mut TestAppContext) {
    let (wb, cx) = open(cx);
    asks(&wb, cx, &bash("r1"));
    cx.simulate_keystrokes("r");
    draw(cx);
    let saved = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        wb.update(cx, |t, _| t.kept.changed = false);
    };
    let changed = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        wb.read_with(cx, |t, _| t.kept.changed)
    };
    saved(cx);
    assert!(!changed(cx));
    cx.simulate_input("b");
    assert!(changed(cx), "a letter");
    assert_eq!(left(&wb, cx).len(), 1);
    saved(cx);
    cx.simulate_keystrokes("escape");
    assert!(changed(cx), "Esc");
    assert_eq!(left(&wb, cx), []);
    cx.simulate_keystrokes("r");
    cx.simulate_input("because");
    saved(cx);
    cx.simulate_keystrokes("enter");
    assert!(changed(cx), "Enter");
    assert_eq!(left(&wb, cx), [], "it is sent");
    assert_eq!(
        responses(&sent(&wb, cx)),
        [("r1".to_string(), Decision::Deny)]
    );
}

#[gpui::test]
fn a_field_opened_on_another_card_leaves_the_words_on_the_first(cx: &mut TestAppContext) {
    let (wb, cx) = open(cx);
    let click = |cx: &mut VisualTestContext, id: &str| {
        wb.update_in(cx, |t, w, cx| t.click_decision(1, id, "r", w, cx));
        draw(cx);
    };
    asks(&wb, cx, &bash("r1"));
    asks(&wb, cx, &bash("r2"));
    card_ready(&wb, cx);
    click(cx, "r1");
    cx.simulate_input("first");
    click(cx, "r2");
    assert_eq!(field(&wb, cx).as_deref(), Some(""));
    cx.simulate_input("second");
    assert_eq!(left(&wb, cx).len(), 2);
    click(cx, "r1");
    assert_eq!(field(&wb, cx).as_deref(), Some("first"));
    click(cx, "r1");
    assert_eq!(field(&wb, cx).as_deref(), Some("first"), "the same card");
    click(cx, "r2");
    assert_eq!(field(&wb, cx).as_deref(), Some("second"));
}

#[gpui::test]
fn words_from_before_do_not_touch_what_is_begun_now(cx: &mut TestAppContext) {
    let fold = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| t.fold(Some(1), w, cx));
        draw(cx);
    };
    for (ask, open_field, now) in [
        (bash("r1"), "r", "typed"),
        (bash("r1"), "r", "folded"),
        (bash("r1"), "r", "sent"),
        (question(), "2", "picked"),
        (several(), "3", "ticked"),
    ] {
        let (wb, first) = open(cx);
        asks(&wb, first, &ask);
        first.simulate_keystrokes(open_field);
        first.simulate_input("before");
        let all = left(&wb, first);
        assert_eq!(all.len(), 1, "{now}");

        let (wb, cx) = open(cx);
        reads_requests(&wb, cx, &[&ask]);
        select(&wb, cx, 2);
        if open_field == "r" {
            cx.simulate_keystrokes("r");
            cx.simulate_input("now");
        } else {
            cx.simulate_keystrokes("1");
        }
        match now {
            "folded" => fold(&wb, cx),
            "sent" => cx.simulate_keystrokes("enter"),
            _ => {}
        }
        finds(&wb, cx, all);
        assert_eq!(box_text(&wb, cx), "before", "{now}");
        if now == "folded" {
            fold(&wb, cx);
            wb.update_in(cx, |t, w, cx| t.start_perm_reply(None, w, cx));
        }
        let in_field = ["typed", "folded"].contains(&now).then_some("now");
        assert_eq!(field(&wb, cx).as_deref(), in_field, "{now}");
    }
}

#[gpui::test]
fn a_reason_waits_for_the_workspace_of_its_card(cx: &mut TestAppContext) {
    let ask = bash("r1");
    let (wb, first) = open(cx);
    asks(&wb, first, &ask);
    first.simulate_keystrokes("r");
    first.simulate_input("because");
    opens(&wb, first, 2);
    assert_eq!(field(&wb, first), None);
    let all = left(&wb, first);
    assert_eq!(all.len(), 1, "{all:?}");

    let (wb, cx) = open(cx);
    opens(&wb, cx, 2);
    finds(&wb, cx, all.clone());
    reads_requests(&wb, cx, &[&ask]);
    assert_eq!((left(&wb, cx), box_text(&wb, cx)), (all, String::new()));
    opens_with(&wb, cx, 1, chat(NodeStatus::Streaming));
    select(&wb, cx, 2);
    card_ready(&wb, cx);
    cx.simulate_keystrokes("r");
    assert_eq!(field(&wb, cx).as_deref(), Some("because"));
}

fn in_the_hub(wb: &Entity<Workbench>, cx: &mut VisualTestContext, keys: &str) {
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.view = View::Menu;
        m.menu.layer = Layer::Waiting;
        m.menu.request = Some("r1".into());
    });
    for key in keys.split(' ') {
        wb.update_in(cx, |t, w, cx| t.model_key(key, false, w, cx));
    }
}

#[gpui::test]
fn words_from_before_outlive_an_answer_in_the_hub(cx: &mut TestAppContext) {
    let ask = bash("r1");
    for lost in [false, true] {
        let (wb, first) = open(cx);
        asks(&wb, first, &ask);
        first.simulate_keystrokes("r");
        first.simulate_input("before");
        if lost {
            first.simulate_keystrokes("enter");
            answer_is_lost(&wb, first);
        }
        let all = left(&wb, first);
        assert_eq!(all.len(), 1);
        for (keys, in_box) in [
            ("y", "before"),
            ("n", "before"),
            ("N", "before"),
            ("N x enter", "before"),
            ("y u", ""),
        ] {
            let (wb, cx) = open(cx);
            reads_requests(&wb, cx, &[&ask]);
            select(&wb, cx, 2);
            in_the_hub(&wb, cx, keys);
            finds(&wb, cx, all.clone());
            assert_eq!(box_text(&wb, cx), in_box, "{keys}, lost: {lost}");
        }
    }
}

#[gpui::test]
fn a_reason_typed_in_the_hub_is_on_its_card_in_the_next_app(cx: &mut TestAppContext) {
    let ask = bash("r1");
    for undoable in [false, true] {
        let (wb, first) = open(cx);
        asks(&wb, first, &ask);
        if !undoable {
            first.simulate_keystrokes("r");
            first.simulate_input("on the card");
        }
        in_the_hub(&wb, first, "N n o");
        if undoable {
            wb.update_in(first, |t, w, cx| t.model_key("enter", false, w, cx));
        }
        let all = left(&wb, first);
        assert_eq!(all.len(), 1, "undoable: {undoable}");
        if undoable {
            wb.update(first, |t, _| {
                let m = &mut t.live_mut().unwrap().model;
                let due = (0..HOLD_TICKS)
                    .flat_map(|_| crate::hub::live::due(&mut m.menu, &m.permissions, 0));
                for call in Vec::from_iter(due) {
                    m.answer_sent(&call);
                }
            });
            assert_eq!(left(&wb, first), [], "it is sent");
        }

        let (wb, cx) = open(cx);
        finds(&wb, cx, all);
        reads_requests(&wb, cx, &[&ask]);
        select(&wb, cx, 2);
        cx.simulate_keystrokes("r");
        let words = if undoable { "no" } else { "on the card no" };
        assert_eq!(field(&wb, cx).as_deref(), Some(words));
        assert_eq!(responses(&sent(&wb, cx)), []);
    }
}

fn hub(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Editing, String, Option<String>) {
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        assert_eq!(m.view, View::Menu);
        (m.menu.editing, m.menu.text.clone(), m.menu.filter.clone())
    })
}

fn names_a_collection_and_filters(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    click_on(cx, "rail-Clerse");
    draw(cx);
    click_on(cx, "menu-add-collection");
    cx.simulate_input("my work");
    assert_eq!(hub(wb, cx), (Editing::Collection, "my work".into(), None));
    cx.simulate_keystrokes("escape");
    assert_eq!(hub(wb, cx).0, Editing::None);
    draw(cx);
    click_on(cx, "menu-search");
    cx.simulate_input("find y");
    let filter = Some("find y".into());
    assert_eq!(hub(wb, cx), (Editing::Filter, String::new(), filter));
}

#[gpui::test]
fn the_fields_of_the_hub_take_the_keys_while_a_card_has_words(cx: &mut TestAppContext) {
    let (wb, cx) = open(cx);
    asks(&wb, cx, &bash("r1"));
    cx.simulate_keystrokes("r");
    cx.simulate_input("on the card");
    let on_card = |cx: &mut VisualTestContext| field(&wb, cx);

    click_on(cx, "rail-Inbox");
    draw(cx);
    click_on(cx, "wait-btn-N");
    cx.simulate_input("not yes");
    assert_eq!(hub(&wb, cx), (Editing::Why, "not yes".into(), None));
    assert_eq!(on_card(cx).as_deref(), Some("on the card"));
    cx.simulate_keystrokes("escape");
    assert_eq!(hub(&wb, cx).0, Editing::None);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(view_of(&wb, cx), View::Canvas);
    assert_eq!(on_card(cx).as_deref(), Some("on the card"));

    names_a_collection_and_filters(&wb, cx);
    assert_eq!(on_card(cx).as_deref(), Some("on the card"));
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(view_of(&wb, cx), View::Canvas);
    cx.simulate_keystrokes("y");
    assert_eq!(on_card(cx).as_deref(), Some("on the card"));
    assert_eq!(responses(&sent(&wb, cx)), [], "a key beside the open field");

    click_on(cx, "rail-Inbox");
    draw(cx);
    click_on(cx, "wait-btn-N");
    cx.simulate_input("no");
    cx.simulate_keystrokes("enter");
    let due = wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        let ticks = 0..HOLD_TICKS;
        Vec::from_iter(ticks.flat_map(|_| crate::hub::live::due(&mut m.menu, &m.permissions, 0)))
    });
    let denied = Call::PermissionRespond {
        request_id: "r1".into(),
        decision: Decision::Deny,
        updated_input: None,
        message: Some("no".into()),
    };
    assert_eq!(due, [denied]);
}

#[gpui::test]
fn the_fields_of_the_hub_take_the_keys_while_a_name_waits_for_the_daemon(cx: &mut TestAppContext) {
    for of_card in [true, false] {
        let (wb, cx) = open_with_viewer(cx);
        cx.update(|w, _| w.activate_window());
        draw(cx);
        wb.update_in(cx, |t, w, cx| match of_card {
            true => t.start_rename(FILE_CARD, w, cx),
            false => t.start_about_edit(1, w, cx),
        });
        cx.simulate_input("kept");
        wb.update(cx, |t, _| t.live_mut().unwrap().model.connected = false);
        let typed = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, cx| match of_card {
                true => Some(t.renaming.as_ref()?.input.read(cx).content.to_string()),
                false => Some(t.about_edit.as_ref()?.editor.read(cx).text().to_string()),
            })
        };
        draw(cx);
        names_a_collection_and_filters(&wb, cx);
        assert_eq!(typed(cx).as_deref(), Some("kept"), "of card: {of_card}");
    }
}
