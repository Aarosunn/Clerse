use super::inbox::{
    Cx, by_chat, inbox, is_there, message, now, says, says_so, sent_message, tell, three_chats,
    titled, two,
};
use super::side::settle;
use super::*;
use clerse_protocol::NodeStatus;

mod arm;
pub(super) mod keys;
mod over;

pub(super) const NOTES: NodeId = 940;
pub(super) const DOCS: NodeId = 950;
pub(super) const OTHER: NodeId = 960;

fn get() -> Call {
    Call::SettingsGet {
        scope: "global".into(),
        key: "agent_talk".into(),
    }
}

pub(super) fn talk_is(wb: &Entity<Workbench>, cx: Cx, how: &str) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.on_response(&get(), Ok(json!(how)));
        l.dirty = true;
    });
    advance_chats(cx, 1.);
}

pub(super) fn asks(wb: &Entity<Workbench>, cx: Cx, id: NodeId, from: NodeId, text: &str) {
    let mut node = sent_message(id, id - 1, Some(by_chat(Some(from))));
    node.content.text = text.into();
    tell(wb, cx, Event::NodeCreated { node });
}

pub(super) fn answers(wb: &Entity<Workbench>, cx: Cx, id: NodeId, text: &str) {
    let node = said(id, Some(id - 1), Role::Assistant, text);
    tell(wb, cx, Event::NodeCreated { node });
}

pub(super) fn own(wb: &Entity<Workbench>, cx: Cx, id: NodeId, text: &str) {
    let node = said(id, Some(id - 1), Role::User, text);
    tell(wb, cx, Event::NodeCreated { node });
}

pub(super) fn works(wb: &Entity<Workbench>, cx: Cx, id: NodeId, status: NodeStatus) {
    let mut node = said(id, Some(id - 1), Role::Assistant, "I look at it.");
    node.status = status;
    tell(wb, cx, Event::NodeCreated { node: node.clone() });
    tell(wb, cx, Event::NodeUpdated { node });
}

fn first_turn() -> [clerse_protocol::Node; 2] {
    let asked = said(1, None, Role::User, "Begin.");
    [asked, said(2, Some(1), Role::Assistant, "Ready.")]
}

pub(super) fn two_rows(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    clerse_theme::motion::force_on();
    let (wb, cx) = three_chats(cx);
    for node in first_turn() {
        tell(&wb, cx, Event::NodeUpdated { node });
    }
    for node in [titled(NOTES, "Release notes"), titled(DOCS, "Docs")] {
        tell(&wb, cx, Event::NodeCreated { node });
    }
    (wb, cx)
}

pub(super) fn talked(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = two_rows(cx);
    let node = titled(OTHER, "Slow start");
    tell(&wb, cx, Event::NodeCreated { node });
    asks(&wb, cx, 3, NOTES, "Is it done?");
    answers(&wb, cx, 4, "Yes.");
    asks(&wb, cx, 5, DOCS, "Which words?");
    answers(&wb, cx, 6, "These.");
    asks(&wb, cx, 7, NOTES, "Thanks\nand more");
    answers(&wb, cx, 8, "Fine.");
    own(&wb, cx, 9, "Go on.");
    answers(&wb, cx, 10, "I did.");
    done(&wb, cx);
    (wb, cx)
}

pub(super) fn done(wb: &Entity<Workbench>, cx: Cx) {
    settle(wb, cx);
    advance_chats(cx, 2.);
}

#[track_caller]
pub(super) fn top(cx: Cx, name: &str) -> f32 {
    let at = cx.debug_bounds(sel(name.to_string()));
    at.expect(name).top().into()
}

#[track_caller]
pub(super) fn stands(cx: Cx, name: &str, was: f32) {
    let is = top(cx, name);
    assert!((is - was).abs() <= 1., "{name}: {was} then {is}");
}

pub(super) fn points_at(cx: Cx, name: &str) {
    let at = cx.debug_bounds(sel(name.to_string()));
    let at = at.unwrap_or_else(|| panic!("{name} is drawn")).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    advance_chats(cx, 0.5);
}

pub(super) fn press(cx: Cx, name: &str) {
    click_on(cx, sel(name.to_string()));
    advance_chats(cx, 0.5);
}

pub(super) fn minimize(cx: Cx, key: NodeId) {
    points_at(cx, &format!("talk-count-{key}"));
    press(cx, &format!("talk-minus-{key}"));
}

pub(super) fn rows_laid_out(cx: Cx) -> usize {
    (0..500)
        .filter(|i| is_there(cx, &format!("msg-1-{i}")) || is_there(cx, &format!("reply-1-{i}")))
        .count()
}

pub(super) fn wheel_on(cx: Cx, name: &str, y: f32) {
    let at = cx.debug_bounds(sel(name.to_string())).unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(y))),
        ..Default::default()
    });
    draw(cx);
}

#[gpui::test]
fn what_agents_wrote_between_two_own_messages_is_one_box(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    says_so(cx, "talk-names-3", "Release notes, Docs");
    says_so(cx, "talk-count-3", "3 messages");
    says_so(cx, "talk-last-3", "Thanks");
    for hidden in ["msg-1-2", "reply-1-3", "talk-5", "msg-from-3"] {
        assert!(!is_there(cx, hidden), "{hidden}");
    }
    for shown in ["reply-1-1", "msg-1-8", "reply-1-9"] {
        assert!(is_there(cx, shown), "{shown}");
    }
    asks(&wb, cx, 11, OTHER, "One more");
    done(&wb, cx);
    says_so(cx, "talk-names-11", "Slow start");
    says_so(cx, "talk-count-11", "1 message");
}

#[gpui::test]
fn the_third_chat_is_only_counted(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, NOTES, "a");
    asks(&wb, cx, 12, DOCS, "b");
    asks(&wb, cx, 13, OTHER, "c");
    done(&wb, cx);
    says_so(cx, "talk-names-11", "Release notes, Docs+1");
}

pub(super) fn with_a_request(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, NOTES, "Please delete it");
    works(&wb, cx, 12, NodeStatus::Streaming);
    let asked = PermissionRequest {
        node_id: 12,
        ..permission("r1", 1)
    };
    let asked = ServerMsg::event(Event::ControlRequest(asked));
    incoming(&wb, cx, Incoming::msg(asked));
    advance_chats(cx, 2.);
    (wb, cx)
}

pub(super) fn is_answered(wb: &Entity<Workbench>, cx: Cx) {
    resolved(wb, cx, "r1", true);
    works(wb, cx, 12, NodeStatus::Done);
    draw(cx);
}

#[gpui::test]
fn a_permission_opens_its_box_until_the_answer(cx: &mut TestAppContext) {
    let (wb, cx) = with_a_request(cx);
    assert!(is_there(cx, "decide-1-12-y"), "the card is in full");
    assert!(is_there(cx, "msg-1-10"));
    press(cx, "talk-11");
    assert!(is_there(cx, "decide-1-12-y"), "a click does not fold it");
    assert!(!is_there(cx, "talk-minus-11"));
    is_answered(&wb, cx);
    assert!(is_there(cx, "msg-1-10"), "not at once");
    advance_chats(cx, 2.);
    assert!(!is_there(cx, "msg-1-10"));
    says_so(cx, "talk-count-11", "1 message");
}

#[gpui::test]
fn a_permission_is_shown_in_full_also_when_all_is_minimized(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    minimize(cx, 3);
    asks(&wb, cx, 11, NOTES, "Please delete it");
    works(&wb, cx, 12, NodeStatus::Streaming);
    advance_chats(cx, 1.);
    assert!(is_there(cx, "talk-icon-11"));
    assert!(is_there(cx, "talk-pulse-11"), "it works");
    let asked = PermissionRequest {
        node_id: 12,
        ..permission("r1", 1)
    };
    let asked = ServerMsg::event(Event::ControlRequest(asked));
    incoming(&wb, cx, Incoming::msg(asked));
    advance_chats(cx, 1.);
    assert!(is_there(cx, "decide-1-12-y"));
    assert!(!is_there(cx, "talk-icon-11"));
    is_answered(&wb, cx);
    advance_chats(cx, 2.);
    assert!(is_there(cx, "talk-icon-11"));
    assert!(is_there(cx, "talk-dot-11"));
}

#[gpui::test]
fn a_failed_reply_keeps_its_box_open(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, NOTES, "Please delete it");
    works(&wb, cx, 12, NodeStatus::Error);
    done(&wb, cx);
    assert!(is_there(cx, "msg-1-10"));
    assert!(!is_there(cx, "talk-minus-11"));
    own(&wb, cx, 13, "Leave it.");
    answers(&wb, cx, 14, "Okay.");
    done(&wb, cx);
    assert!(!is_there(cx, "msg-1-10"));
}

#[gpui::test]
fn the_last_box_is_open_while_it_works_and_folds_afterwards(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, NOTES, "Please look");
    works(&wb, cx, 12, NodeStatus::Streaming);
    advance_chats(cx, 1.);
    assert!(is_there(cx, "msg-1-10"));
    works(&wb, cx, 12, NodeStatus::Done);
    advance_chats(cx, 0.5);
    assert!(is_there(cx, "msg-1-10"), "it stays a moment");
    advance_chats(cx, 1.5);
    assert!(!is_there(cx, "msg-1-10"));
}

#[gpui::test]
fn it_stays_open_while_more_messages_wait(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, NOTES, "Please look");
    answers(&wb, cx, 12, "I did.");
    now(&wb, cx, inbox(&two()));
    advance_chats(cx, 2.);
    assert!(is_there(cx, "msg-1-10"));
    now(&wb, cx, inbox(&[]));
    advance_chats(cx, 2.);
    assert!(!is_there(cx, "msg-1-10"));
}

#[gpui::test]
fn a_box_opened_by_hand_stays_open_and_its_head_stands_still(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    let (at, above) = (top(cx, "talk-3"), top(cx, "reply-1-1"));
    click_on(cx, "talk-3");
    for _ in 0..8 {
        stands(cx, "talk-3", at);
        stands(cx, "reply-1-1", above);
        advance_chats(cx, 0.1);
    }
    for shown in ["msg-1-2", "reply-1-3", "msg-1-4", "msg-1-6"] {
        assert!(is_there(cx, shown), "{shown}");
    }
    let order = ["talk-3", "msg-1-2", "reply-1-3", "msg-1-4", "msg-1-8"].map(|n| top(cx, n));
    assert!(order.is_sorted(), "{order:?}");
    asks(&wb, cx, 11, DOCS, "Another");
    answers(&wb, cx, 12, "Here.");
    done(&wb, cx);
    assert!(is_there(cx, "msg-1-2"), "new messages do not fold it");
    press(cx, "talk-3");
    assert!(!is_there(cx, "msg-1-2"));
}

#[gpui::test]
fn the_head_stands_still_at_the_end_of_a_long_chat_when_frames_are_rare(cx: &mut TestAppContext) {
    let (wb, cx) = many(cx, 3);
    for id in [33, 35, 37] {
        asks(&wb, cx, id, NOTES, "How far?");
        answers(&wb, cx, id + 1, &"A long answer. ".repeat(60));
    }
    own(&wb, cx, 39, "Go on.");
    answers(&wb, cx, 40, "I did.");
    done(&wb, cx);
    wheel_on(cx, "win-1", -90_000.);
    advance_chats(cx, 1.);
    let at = top(cx, "talk-33");
    click_on(cx, "talk-33");
    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        draw(cx);
        stands(cx, "talk-33", at);
    }
    assert!(is_there(cx, "msg-1-32"));
}

#[gpui::test]
fn folding_keeps_the_head_where_it_is(cx: &mut TestAppContext) {
    let (_, cx) = many(cx, 30);
    press(cx, "talk-3");
    wheel_on(cx, "talk-3", -900.);
    advance_chats(cx, 0.5);
    assert!(is_there(cx, "talk-stuck-3"), "the head stays in sight");
    let at = top(cx, "talk-stuck-3");
    click_on(cx, "talk-stuck-3");
    for _ in 0..8 {
        stands(cx, "talk-3", at);
        advance_chats(cx, 0.1);
    }
    assert!(!is_there(cx, "talk-stuck-3"));
}

pub(super) fn many(cx: &mut TestAppContext, n: NodeId) -> (Entity<Workbench>, Cx<'_>) {
    clerse_theme::motion::force_on();
    let (wb, cx) = three_chats(cx);
    let mut nodes = first_turn().to_vec();
    for i in 0..n {
        let id = 3 + 2 * i;
        nodes.push(sent_message(id, id - 1, Some(by_chat(Some(NOTES)))));
        nodes.push(said(id + 1, Some(id), Role::Assistant, "An answer"));
    }
    let mut last = 3 + 2 * n;
    for _ in 0..12 {
        nodes.push(said(last, Some(last - 1), Role::User, "Go on."));
        nodes.push(said(last + 1, Some(last), Role::Assistant, "I did."));
        last += 2;
    }
    nodes.push(titled(NOTES, "Release notes"));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        (l.model).on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        l.dirty = true;
    });
    done(&wb, cx);
    wheel_on(cx, "win-1", 90_000.);
    advance_chats(cx, 1.);
    (wb, cx)
}

#[gpui::test]
fn two_hundred_folded_messages_are_not_laid_out(cx: &mut TestAppContext) {
    let (wb, cx) = many(cx, 200);
    says_so(cx, "talk-count-3", "200 messages");
    let laid_out = rows_laid_out(cx);
    assert!(laid_out < 30, "{laid_out}");
    for i in 2..402 {
        let (said, answered) = (format!("msg-1-{i}"), format!("reply-1-{i}"));
        assert!(!is_there(cx, &said) && !is_there(cx, &answered), "{i}");
    }
    let max = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.max_offset().y);
    assert!(f32::from(max) < 4000., "{max:?}: no room is kept for them");
}

#[gpui::test]
fn a_jump_to_a_message_opens_its_box(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    wb.update(cx, |t, cx| {
        t.scroll_to(1, 4, cx);
        t.sync(cx);
    });
    advance_chats(cx, 0.1);
    assert!(is_there(cx, "msg-1-4"));
    advance_chats(cx, 3.);
    assert!(is_there(cx, "msg-1-4"), "it stays open");
}

#[gpui::test]
fn a_jump_into_an_icon_opens_only_that_box(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, OTHER, "One more");
    done(&wb, cx);
    minimize(cx, 3);
    wb.update(cx, |t, cx| {
        t.scroll_to(1, 4, cx);
        t.sync(cx);
    });
    advance_chats(cx, 1.);
    assert!(is_there(cx, "msg-1-4"));
    assert!(is_there(cx, "talk-icon-11"));
}

#[gpui::test]
fn a_hidden_message_is_where_its_box_or_icon_is(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    let of = |cx: Cx| {
        wb.update(cx, |t, cx| {
            let row = t.rows_of(1)[4];
            t.windows[&1].read(cx).message_bounds(row)
        })
    };
    let head = cx.debug_bounds("talk-3").unwrap();
    assert!(of(cx).is_some_and(|b| head.intersects(&b)));
    minimize(cx, 3);
    let icon = cx.debug_bounds("talk-icon-3").unwrap();
    assert!(of(cx).is_some_and(|b| icon.intersects(&b)));
}

#[gpui::test]
fn the_minus_makes_icons_and_the_plus_brings_the_boxes_back(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, OTHER, "One more");
    done(&wb, cx);
    press(cx, "talk-3");
    let above = top(cx, "reply-1-1");
    minimize(cx, 3);
    stands(cx, "reply-1-1", above);
    for gone in ["talk-3", "msg-1-2", "talk-11", "talk-dot-3"] {
        assert!(!is_there(cx, gone), "{gone}");
    }
    let (reply, icon) = (
        cx.debug_bounds("reply-1-1").unwrap(),
        cx.debug_bounds("talk-icon-3").unwrap(),
    );
    assert!(reply.intersects(&icon), "after the last words");
    assert!(is_there(cx, "talk-icon-11"));
    points_at(cx, "talk-icon-3");
    press(cx, "talk-plus-3");
    stands(cx, "reply-1-1", above);
    assert!(is_there(cx, "talk-3") && is_there(cx, "talk-11"));
    assert!(!is_there(cx, "msg-1-2"), "they come back folded");
}

#[gpui::test]
fn after_a_list_the_icon_stands_behind_its_last_words(cx: &mut TestAppContext) {
    let (wb, cx) = two_rows(cx);
    own(&wb, cx, 3, "Where is it?");
    answers(&wb, cx, 4, "You find it by:\n\n- its name\n- a word");
    asks(&wb, cx, 5, NOTES, "Is it done?");
    answers(&wb, cx, 6, "Yes.");
    done(&wb, cx);
    let high = |cx: Cx| cx.debug_bounds("reply-1-3").unwrap().size.height;
    let was = high(cx);
    minimize(cx, 5);
    assert!(is_there(cx, "talk-icon-5"));
    assert_eq!(high(cx), was, "no line of its own");
}

#[gpui::test]
fn an_icon_opens_its_own_box(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, OTHER, "One more");
    done(&wb, cx);
    minimize(cx, 3);
    let above = top(cx, "reply-1-1");
    click_on(cx, "talk-icon-3");
    draw(cx);
    assert!(is_there(cx, "msg-1-2"), "at once");
    advance_chats(cx, 1.);
    stands(cx, "reply-1-1", above);
    assert!(is_there(cx, "talk-icon-11"));
}

#[gpui::test]
fn what_was_minimized_survives_new_messages_and_a_reconnect(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    asks(&wb, cx, 11, OTHER, "One more");
    done(&wb, cx);
    minimize(cx, 3);
    assert!(!is_there(cx, "talk-dot-11"));
    answers(&wb, cx, 12, "Here.");
    asks(&wb, cx, 13, OTHER, "And this");
    done(&wb, cx);
    assert!(is_there(cx, "talk-dot-11") && !is_there(cx, "talk-dot-3"));
    own(&wb, cx, 14, "Good.");
    answers(&wb, cx, 15, "Yes.");
    asks(&wb, cx, 16, NOTES, "A new one");
    done(&wb, cx);
    assert!(is_there(cx, "talk-icon-16"), "a new box begins as an icon");
    wb.update(cx, |t, cx| {
        t.windows.clear();
        let l = t.live_mut().unwrap();
        l.model.on_closed("restart");
        l.model.on_connected();
        l.dirty = true;
        t.sync(cx);
    });
    done(&wb, cx);
    for icon in ["talk-icon-3", "talk-icon-11", "talk-icon-16"] {
        assert!(is_there(cx, icon), "{icon}");
    }
}

#[gpui::test]
fn switched_off_every_message_stands_in_the_chat_as_before(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    talk_is(&wb, cx, "off");
    says_so(cx, "msg-from-3", "Release notes");
    says_so(cx, "msg-from-5", "Docs");
    assert!(!is_there(cx, "talk-3") && !is_there(cx, "talk-from-3"));
    let before = cx.scene();
    talk_is(&wb, cx, "boxes");
    assert!(is_there(cx, "talk-3"));
    assert_ne!(cx.scene(), before);
    talk_is(&wb, cx, "off");
    assert_eq!(cx.scene(), before);
}

#[gpui::test]
fn without_talk_the_setting_changes_nothing_node_by_node(cx: &mut TestAppContext) {
    let (wb, cx) = two_rows(cx);
    own(&wb, cx, 3, "Go on.");
    answers(&wb, cx, 4, "I did.");
    done(&wb, cx);
    let before = cx.scene();
    talk_is(&wb, cx, "off");
    assert_eq!(cx.scene(), before);
    asks(&wb, cx, 5, NOTES, "Is it done?");
    talk_is(&wb, cx, "boxes");
    assert!(is_there(cx, "talk-5"));
}

#[gpui::test]
fn the_setting_is_asked_for_after_a_restart(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    let asked = wb.update(cx, |t, _| t.live_mut().unwrap().model.on_connected());
    assert!(asked.contains(&get()), "{asked:?}");
    assert!(is_there(cx, "talk-3"), "folded boxes at first");
    talk_is(&wb, cx, "off");
    assert!(!is_there(cx, "talk-3"));
}

#[gpui::test]
fn the_line_one_reads_stands_still_when_a_box_above_changes(cx: &mut TestAppContext) {
    let (wb, cx) = many(cx, 30);
    press(cx, "talk-3");
    wb.update(cx, |t, cx| t.scroll_to(1, 76, cx));
    advance_chats(cx, 1.);
    wheel_on(cx, "msg-1-76", 20.);
    advance_chats(cx, 1.);
    let at = top(cx, "msg-1-76");
    talk_is(&wb, cx, "boxes");
    asks(&wb, cx, 87, NOTES, "More");
    works(&wb, cx, 88, NodeStatus::Streaming);
    advance_chats(cx, 1.);
    stands(cx, "msg-1-76", at);
    works(&wb, cx, 88, NodeStatus::Done);
    advance_chats(cx, 2.);
    stands(cx, "msg-1-76", at);
}

#[gpui::test]
fn the_arrow_of_a_message_leads_to_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = talked(cx);
    press(cx, "talk-3");
    assert_eq!(says(cx, "talk-said-3").as_deref(), Some("Isitdone?"));
    click_on(cx, "talk-from-5");
    let selected = wb.read_with(cx, |t, _| t.scene.selected);
    assert_eq!(selected, Some(DOCS as WinId));
}

#[gpui::test]
fn a_waiting_message_has_no_box_before_it_is_sent(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    now(&wb, cx, inbox(&[message(7, Some(NOTES), "Later")]));
    assert!(is_there(cx, "waits-from-7"));
    assert!(!is_there(cx, "talk-7"));
}

#[gpui::test]
fn a_chat_that_asks_about_its_folder_does_not_look_as_if_it_works(cx: &mut TestAppContext) {
    use super::inbox::{inbox, now, two};
    let (wb, cx) = talked(cx);
    minimize(cx, 3);
    asks(&wb, cx, 11, NOTES, "Please delete it");
    works(&wb, cx, 12, NodeStatus::Done);
    now(&wb, cx, inbox(&two()));
    advance_chats(cx, 2.);
    assert!(is_there(cx, "talk-pulse-11"), "the next one comes at once");
    let about = clerse_protocol::FolderAsked {
        driver: clerse_protocol::Driver::Claude,
        path: "/w".into(),
    };
    let asking = clerse_protocol::ChatInbox {
        asks_about: Some(about),
        ..inbox(&two())
    };
    now(&wb, cx, asking);
    advance_chats(cx, 2.);
    assert!(!is_there(cx, "talk-pulse-11"));
}
