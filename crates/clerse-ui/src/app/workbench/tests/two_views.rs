use super::agent_talk::{
    NOTES, OTHER, answers, asks, done, is_answered, many, own, points_at, press, rows_laid_out,
    stands, talk_is, talked, top, two_rows, wheel_on, with_a_request, works,
};
use super::inbox::{Cx, by_chat, is_there, says_so, sent_message, tell};
use super::*;
use clerse_protocol::NodeStatus;

mod again;
mod cards;
mod news;
mod sends;

fn with_views(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = talked(cx);
    talk_is(&wb, cx, "views");
    (wb, cx)
}

fn long(cx: &mut TestAppContext, n: NodeId) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = many(cx, n);
    talk_is(&wb, cx, "views");
    (wb, cx)
}

#[track_caller]
fn shows(cx: Cx, view: &str) {
    let name = format!("talk-shows-{view}-1");
    assert!(is_there(cx, &name), "{name}");
}

fn look_at(cx: Cx, view: &str) {
    points_at(cx, "talk-views-1");
    press(cx, &format!("talk-view-{view}-1"));
    shows(cx, &(view[..1].to_uppercase() + &view[1..]));
}

fn leave(cx: Cx) {
    let at = cx.debug_bounds("body-1").unwrap();
    let low = point(at.center().x, at.bottom() - px(90.));
    cx.simulate_mouse_move(low, None, Modifiers::default());
    draw(cx);
}

fn messages(cx: Cx, n: usize) -> Vec<String> {
    let all = (0..n).flat_map(|i| [format!("msg-1-{i}"), format!("reply-1-{i}")]);
    let mut there: Vec<(f32, String)> = all
        .filter_map(|name| {
            let at = cx.debug_bounds(sel(name.clone()))?;
            Some((f32::from(at.top()), name))
        })
        .collect();
    there.sort_by(|a, b| a.0.total_cmp(&b.0));
    there.into_iter().map(|t| t.1).collect()
}

fn with_permission(wb: &Entity<Workbench>, cx: Cx, node_id: NodeId, id: &str) {
    let asked = PermissionRequest {
        node_id,
        ..permission(id, 1)
    };
    let asked = ServerMsg::event(Event::ControlRequest(asked));
    incoming(wb, cx, Incoming::msg(asked));
    advance_chats(cx, 1.);
}

fn answered(wb: &Entity<Workbench>, cx: Cx) -> bool {
    let calls = sent(wb, cx);
    calls.iter().any(|c| format!("{c:?}").contains("\"r1\""))
}

#[gpui::test]
fn each_view_has_its_messages_in_order(cx: &mut TestAppContext) {
    let (_, cx) = with_views(cx);
    shows(cx, "Yours");
    let yours = ["msg-1-0", "reply-1-1", "msg-1-8", "reply-1-9"];
    assert_eq!(messages(cx, 10), yours);
    says_so(cx, "talk-says-3", "3 agent messages");
    let line = top(cx, "talk-line-3");
    assert!(top(cx, "reply-1-1") < line && line < top(cx, "msg-1-8"));
    look_at(cx, "agents");
    let agents = [
        "msg-1-2",
        "reply-1-3",
        "msg-1-4",
        "reply-1-5",
        "msg-1-6",
        "reply-1-7",
    ];
    assert_eq!(messages(cx, 10), agents);
    assert!(!is_there(cx, "talk-line-3"));
    look_at(cx, "everything");
    let all = [&yours[..2], &agents[..], &yours[2..]].concat();
    assert_eq!(messages(cx, 10), all);
    look_at(cx, "yours");
    assert_eq!(messages(cx, 10), yours);
}

#[gpui::test]
fn a_permission_of_agents_shows_in_yours_and_is_answered_there(cx: &mut TestAppContext) {
    let (wb, cx) = with_a_request(cx);
    talk_is(&wb, cx, "views");
    shows(cx, "Yours");
    assert!(!is_there(cx, "msg-1-10"), "only the card");
    assert!(top(cx, "talk-line-11") < top(cx, "decide-1-12-y"));
    sent(&wb, cx);
    click_on(cx, "decide-1-12-y");
    assert!(answered(&wb, cx));
    is_answered(&wb, cx);
    done(&wb, cx);
    assert!(!is_there(cx, "decide-1-12-y"));
    assert!(is_there(cx, "talk-line-11"));
}

fn a_permission_arrives(cx: &mut TestAppContext, by_agents: bool, view: &str) {
    let (wb, cx) = with_views(cx);
    match by_agents {
        true => asks(&wb, cx, 11, NOTES, "Delete it"),
        false => own(&wb, cx, 11, "Delete it"),
    }
    look_at(cx, view);
    works(&wb, cx, 12, NodeStatus::Streaming);
    with_permission(&wb, cx, 12, "r1");
    sent(&wb, cx);
    click_on(cx, "decide-1-12-y");
    assert!(answered(&wb, cx), "{view}");
}

#[gpui::test]
fn a_permission_that_arrives_in_yours_is_answered_there(cx: &mut TestAppContext) {
    a_permission_arrives(cx, true, "yours");
}

#[gpui::test]
fn an_own_permission_that_arrives_in_agents_is_answered_there(cx: &mut TestAppContext) {
    a_permission_arrives(cx, false, "agents");
}

#[gpui::test]
fn a_minimized_part_shows_its_permission_until_the_answer(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    points_at(cx, "talk-line-3");
    press(cx, "talk-minus-3");
    assert!(is_there(cx, "talk-icon-3") && !is_there(cx, "talk-line-3"));
    asks(&wb, cx, 11, NOTES, "Delete it");
    works(&wb, cx, 12, NodeStatus::Streaming);
    advance_chats(cx, 1.);
    assert!(is_there(cx, "talk-pulse-11"), "it works");
    with_permission(&wb, cx, 12, "r1");
    assert!(is_there(cx, "talk-line-11") && is_there(cx, "decide-1-12-y"));
    is_answered(&wb, cx);
    done(&wb, cx);
    assert!(is_there(cx, "talk-icon-11") && !is_there(cx, "talk-line-11"));
}

#[gpui::test]
fn only_a_chat_where_agents_wrote_has_the_switch(cx: &mut TestAppContext) {
    let (wb, cx) = two_rows(cx);
    talk_is(&wb, cx, "off");
    let plain = cx.scene();
    talk_is(&wb, cx, "views");
    assert!(!is_there(cx, "talk-views-1"));
    assert_eq!(cx.scene(), plain, "nothing else changes");
    asks(&wb, cx, 3, NOTES, "Is it done?");
    advance_chats(cx, 0.5);
    assert!(is_there(cx, "talk-views-1"));
}

#[gpui::test]
fn the_message_one_reads_keeps_its_place_there_and_back(cx: &mut TestAppContext) {
    let (wb, cx) = long(cx, 30);
    points_at(cx, "talk-views-1");
    for id in (87..127).step_by(2) {
        own(&wb, cx, id, "Go on.");
        answers(&wb, cx, id + 1, "I did.");
    }
    done(&wb, cx);
    wheel_on(cx, "win-1", 300.);
    advance_chats(cx, 1.);
    let edge = top(cx, "body-1");
    let all = messages(cx, 126);
    let read = all.iter().find(|name| top(cx, name) > edge + 60.);
    let read = read.expect("a message is in sight").as_str();
    let at = top(cx, read);
    press(cx, "talk-view-everything-1");
    for _ in 0..8 {
        stands(cx, read, at);
        advance_chats(cx, 0.1);
    }
    assert!(!is_there(cx, "talk-line-3"));
    look_at(cx, "agents");
    assert!(!is_there(cx, read));
    look_at(cx, "yours");
    stands(cx, read, at);
}

#[gpui::test]
fn the_end_stays_the_end_there_and_back(cx: &mut TestAppContext) {
    let (_, cx) = long(cx, 30);
    wheel_on(cx, "win-1", -90_000.);
    advance_chats(cx, 1.);
    let at = top(cx, "reply-1-85");
    look_at(cx, "agents");
    look_at(cx, "yours");
    stands(cx, "reply-1-85", at);
}

#[gpui::test]
fn a_line_opens_everything_with_its_first_message_in_its_place(cx: &mut TestAppContext) {
    let (_, cx) = long(cx, 30);
    let at = top(cx, "talk-line-3");
    click_on(cx, "talk-line-3");
    for _ in 0..8 {
        draw(cx);
        if is_there(cx, "msg-1-2") {
            let is = cx.debug_bounds("talk-said-3").unwrap().top();
            assert!((f32::from(is) - at).abs() < 20., "{at} then {is}");
        }
        advance_chats(cx, 0.1);
    }
    shows(cx, "Everything");
    assert!(is_there(cx, "msg-1-2"));
}

#[gpui::test]
fn an_icon_opens_everything_and_is_a_line_afterwards(cx: &mut TestAppContext) {
    let (_, cx) = with_views(cx);
    points_at(cx, "talk-line-3");
    press(cx, "talk-minus-3");
    let above = top(cx, "reply-1-1");
    press(cx, "talk-icon-3");
    shows(cx, "Everything");
    stands(cx, "reply-1-1", above);
    look_at(cx, "yours");
    assert!(is_there(cx, "talk-line-3") && !is_there(cx, "talk-icon-3"));
}

#[gpui::test]
fn a_send_goes_to_the_end_and_shows_yours(cx: &mut TestAppContext) {
    let (wb, cx) = long(cx, 30);
    look_at(cx, "agents");
    wheel_on(cx, "win-1", 90_000.);
    advance_chats(cx, 1.);
    sent(&wb, cx);
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    wb.update_in(cx, |t, w, cx| t.on_submit("And now?".into(), w, cx));
    assert!(
        matches!(goes_out(&wb, cx)[..], [Call::TurnSend { node_id: 86, .. }]),
        "the whole chat"
    );
    advance_chats(cx, 1.);
    shows(cx, "Yours");
    assert!(is_there(cx, "reply-1-85"), "at the end");
}

#[gpui::test]
fn the_choice_goes_back_and_forth_without_a_restart(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    let boxes = cx.scene();
    for _ in 0..2 {
        talk_is(&wb, cx, "views");
        assert!(is_there(cx, "talk-views-1") && is_there(cx, "talk-line-3"));
        assert!(!is_there(cx, "talk-3"));
        talk_is(&wb, cx, "boxes");
        assert!(!is_there(cx, "talk-views-1") && is_there(cx, "talk-3"));
        assert_eq!(cx.scene(), boxes);
    }
}

#[gpui::test]
fn a_jump_goes_to_the_view_that_has_the_message(cx: &mut TestAppContext) {
    let (wb, cx) = long(cx, 30);
    for (view, hidden) in [("yours", 40), ("agents", 70)] {
        look_at(cx, view);
        wb.update(cx, |t, cx| {
            t.scroll_to(1, hidden, cx);
            t.sync(cx);
        });
        advance_chats(cx, 1.);
        shows(cx, "Everything");
        let name = format!("msg-1-{hidden}");
        let under = cx.debug_bounds("talk-views-1").unwrap().bottom();
        assert!(top(cx, &name) >= under.into(), "not under the switch");
    }
}

#[gpui::test]
fn two_hundred_hidden_messages_are_not_laid_out(cx: &mut TestAppContext) {
    let (_, cx) = long(cx, 200);
    says_so(cx, "talk-says-3", "200 agent messages");
    let laid_out = rows_laid_out(cx);
    assert!(laid_out < 30, "{laid_out}");
    assert!(!is_there(cx, "msg-1-2"));
}

#[gpui::test]
fn the_switch_goes_and_then_lets_every_click_through(cx: &mut TestAppContext) {
    let (wb, cx) = long(cx, 30);
    look_at(cx, "everything");
    look_at(cx, "yours");
    let at = cx.debug_bounds("talk-views-1").unwrap().center();
    advance_chats(cx, 4.);
    assert!(is_there(cx, "talk-views-1"), "it stays while pointed at");
    leave(cx);
    advance_chats(cx, 2.);
    assert!(is_there(cx, "talk-views-1"));
    advance_chats(cx, 2.);
    assert!(!is_there(cx, "talk-views-1") && !is_there(cx, "talk-fade-1"));
    click(cx, at);
    advance_chats(cx, 0.5);
    opens_the_line_under(&wb, cx, at);
}

fn opens_the_line_under(wb: &Entity<Workbench>, cx: Cx, at: Point<Pixels>) {
    assert!(!is_there(cx, "talk-views-1"), "a click there is not for it");
    let line = top(cx, "talk-line-3");
    wheel_on(cx, "win-1", f32::from(at.y) - line - 10.);
    draw(cx);
    let under = cx.debug_bounds("talk-line-3").unwrap();
    assert!(under.contains(&at), "{under:?} {at:?}");
    click(cx, at);
    advance_chats(cx, 0.5);
    shows(cx, "Everything");
    wb.read_with(cx, |t, _| assert_eq!(t.scene.selected, Some(1)));
}

#[gpui::test]
fn the_switch_takes_the_mouse_over_its_whole_area_but_not_the_wheel(cx: &mut TestAppContext) {
    let (_, cx) = long(cx, 30);
    points_at(cx, "talk-views-1");
    let over = cx.debug_bounds("talk-views-1").unwrap();
    let line = top(cx, "talk-line-3");
    wheel_on(cx, "talk-views-1", f32::from(over.center().y) - line - 10.);
    draw(cx);
    let under = cx.debug_bounds("talk-line-3").unwrap();
    assert!(under.contains(&over.center()), "the wheel scrolls the chat");
    let edge = point(over.left() + px(1.5), over.center().y);
    click(cx, edge);
    advance_chats(cx, 0.5);
    shows(cx, "Yours");
}

const CARD: usize = 34;
const ALLOW: &str = "decide-1-34-y";

fn a_card_above_others<'a>(cx: &'a mut TestAppContext, view: &str) -> (Entity<Workbench>, Cx<'a>) {
    let (wb, cx) = long(cx, 3);
    look_at(cx, view);
    asks(&wb, cx, 33, NOTES, "Delete it");
    works(&wb, cx, 34, NodeStatus::Streaming);
    for i in 1..=8 {
        with_permission(&wb, cx, 34, &format!("r{i}"));
    }
    (wb, cx)
}

fn card_top(wb: &Entity<Workbench>, cx: Cx) -> f32 {
    wb.read_with(cx, |t, cx| {
        let (w, row) = (t.windows[&1].read(cx), t.rows_of(1)[CARD]);
        let seen = w.card_shows(row).expect("the whole card is in sight");
        (seen.top() - w.scroll.bounds().top()).into()
    })
}

fn rolls_the_card(wb: &Entity<Workbench>, cx: Cx, to: impl Fn(f32, f32) -> f32) {
    wb.update(cx, |t, cx| t.scroll_to(1, CARD, cx));
    advance_chats(cx, 1.);
    let button = top(cx, ALLOW) - top(cx, "body-1");
    let by = to(card_top(wb, cx), button);
    wheel_on(cx, "win-1", by);
    advance_chats(cx, 0.5);
    let edge = top(cx, "body-1");
    stands(cx, ALLOW, edge + button + by);
    sent(wb, cx);
}

#[gpui::test]
fn no_permission_is_pressed_unseen_under_the_fade(cx: &mut TestAppContext) {
    let (wb, cx) = a_card_above_others(cx, "everything");
    rolls_the_card(&wb, cx, |_, button| 12. - button);
    let under = cx.debug_bounds(ALLOW).unwrap().center();
    click(cx, under);
    assert!(!answered(&wb, cx), "nobody saw it");
    wheel_on(cx, "win-1", 120.);
    advance_chats(cx, 0.5);
    click_on(cx, ALLOW);
    assert!(answered(&wb, cx));
}

#[gpui::test]
fn a_key_answers_no_card_under_the_switch_but_brings_it_out(cx: &mut TestAppContext) {
    let (wb, cx) = a_card_above_others(cx, "everything");
    rolls_the_card(&wb, cx, |card, _| 4. - card);
    cx.simulate_keystrokes("y");
    assert!(!answered(&wb, cx), "the card is not in sight");
    advance_chats(cx, 1.);
    let switch = cx.debug_bounds("talk-views-1").unwrap();
    let edge = top(cx, "body-1");
    assert!(edge + card_top(&wb, cx) >= switch.bottom().into());
    cx.simulate_keystrokes("y");
    assert!(answered(&wb, cx), "now it is");
}

#[gpui::test]
fn a_key_answers_a_card_where_the_switch_is_gone(cx: &mut TestAppContext) {
    let (wb, cx) = a_card_above_others(cx, "yours");
    rolls_the_card(&wb, cx, |card, _| 4. - card);
    leave(cx);
    advance_chats(cx, 4.);
    assert!(!is_there(cx, "talk-fade-1"));
    cx.simulate_keystrokes("y");
    assert!(answered(&wb, cx));
}

#[gpui::test]
fn new_agent_messages_are_counted_in_yours_only(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    assert!(!is_there(cx, "talk-news-1"), "old ones are not new");
    asks(&wb, cx, 11, OTHER, "One");
    answers(&wb, cx, 12, "Yes.");
    asks(&wb, cx, 13, OTHER, "Two");
    advance_chats(cx, 1.);
    says_so(cx, "talk-news-1", "2");
    look_at(cx, "agents");
    assert!(!is_there(cx, "talk-news-1"));
    answers(&wb, cx, 14, "Yes.");
    asks(&wb, cx, 15, OTHER, "Three");
    advance_chats(cx, 1.);
    look_at(cx, "yours");
    assert!(!is_there(cx, "talk-news-1"), "seen there");
}

#[gpui::test]
fn the_line_one_reads_stands_still_when_agents_write(cx: &mut TestAppContext) {
    let (wb, cx) = long(cx, 30);
    for (view, read) in [("yours", 76), ("everything", 76), ("agents", 40)] {
        look_at(cx, view);
        let name = format!("msg-1-{read}");
        wb.update(cx, |t, cx| t.scroll_to(1, read, cx));
        advance_chats(cx, 1.);
        wheel_on(cx, "win-1", 20.);
        advance_chats(cx, 1.);
        let at = top(cx, &name);
        let id = 1 + wb.read_with(cx, |t, _| {
            t.rows_of(1).iter().map(|r| r.node).max().unwrap()
        });
        asks(&wb, cx, id, NOTES, "More");
        works(&wb, cx, id + 1, NodeStatus::Streaming);
        for _ in 0..6 {
            stands(cx, &name, at);
            advance_chats(cx, 0.1);
        }
        works(&wb, cx, id + 1, NodeStatus::Done);
        advance_chats(cx, 1.);
        stands(cx, &name, at);
    }
}

#[gpui::test]
fn the_view_outlives_a_reconnect_but_not_its_messages(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    look_at(cx, "agents");
    wb.update(cx, |t, cx| {
        t.windows.clear();
        let l = t.live_mut().unwrap();
        l.model.on_closed("restart");
        l.model.on_connected();
        l.dirty = true;
        t.sync(cx);
    });
    done(&wb, cx);
    shows(cx, "Agents");
    assert!(is_there(cx, "msg-1-2") && !is_there(cx, "msg-1-8"));
    let nodes = [
        said(1, None, Role::User, "Begin."),
        said(2, Some(1), Role::Assistant, "Ready."),
    ];
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        (l.model).on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        l.dirty = true;
    });
    done(&wb, cx);
    assert!(!is_there(cx, "talk-views-1"));
    assert_eq!(messages(cx, 10), ["msg-1-0", "reply-1-1"]);
    let mut node = sent_message(21, 2, Some(by_chat(Some(NOTES))));
    node.content.text = "Again".into();
    tell(&wb, cx, Event::NodeCreated { node });
    advance_chats(cx, 1.);
    shows(cx, "Yours");
}

#[gpui::test]
fn a_message_one_edits_stays_in_every_view(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    wb.update_in(cx, |t, w, cx| t.start_msg_edit(1, 8, w, cx));
    advance_chats(cx, 0.5);
    let typing =
        |wb: &Entity<Workbench>, cx: Cx| wb.update_in(cx, |t, w, cx| t.msg_edit_focused(w, cx));
    assert!(typing(&wb, cx));
    look_at(cx, "agents");
    assert!(!is_there(cx, "msg-1-0"));
    assert!(typing(&wb, cx), "the keys stay in it");
    cx.simulate_input(" And then");
    let text = wb.read_with(cx, |t, cx| {
        let edit = t.msg_edit.as_ref().expect("still open");
        edit.editor.read(cx).text().to_string()
    });
    assert!(text.contains("And then"), "{text}");
}

#[gpui::test]
fn the_switch_and_the_plan_do_not_lie_on_each_other(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    super::items::add_plan(&wb, cx);
    look_at(cx, "everything");
    let [switch, plan] = ["talk-views-1", "plan-float"].map(|n| cx.debug_bounds(sel(n.into())));
    let (switch, plan) = (switch.unwrap(), plan.expect("the plan floats"));
    assert!(!switch.intersects(&plan), "{switch:?} {plan:?}");
}
