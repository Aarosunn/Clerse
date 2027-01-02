use super::composer::open_empty;
use super::unsent::select;
use super::*;
use crate::chat::slash::SuggestBody;
use clerse_protocol::{
    AccountId, CanvasChat, CanvasChats, ChatNodes, ErrorCode, Node, RpcError, SessionOpened,
};
use clerse_theme::components::SuggestKind;
use serde_json::Value;

type Answer = Result<Value, RpcError>;

const UNREAD: &str = "Clerse could not read the daemon's answer";
const LIST: Call = Call::SessionList { project_id: 1 };

fn goes(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent(wb, cx);
    calls.retain(|c| {
        !matches!(
            c,
            Call::ChatCommands { .. } | Call::CanvasSet { .. } | Call::ContextUsage { .. }
        )
    });
    calls
}

fn answer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, call: &Call, result: Answer) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, result);
            l.send_all(next);
            l.dirty = true;
        });
    });
    draw(cx);
}

fn session(id: &str, account: AccountId, title: &str, messages: u32) -> Value {
    json!({
        "session_id": id, "account_id": account, "title": title, "last_used": 0,
        "messages": messages,
    })
}

fn three_sessions() -> Value {
    json!([
        session("c", 1, "Fix the parser", 12),
        session("a", 2, "Tidy the tree", 1),
        session("b", 1, "Fix the login", 3),
    ])
}

fn no(code: ErrorCode, why: &str) -> Answer {
    Err(RpcError::new(code, why))
}

fn open_of(session: &str, account_id: AccountId) -> Call {
    Call::SessionOpen {
        project_id: 1,
        account_id,
        session_id: session.into(),
    }
}

fn labels(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    let rows = |body: &SuggestBody| match body {
        SuggestBody::Rows { rows, .. } => rows.iter().map(|r| r.label.to_string()).collect(),
        SuggestBody::Message(m) => vec![format!("says: {m}")],
    };
    wb.read_with(cx, |t, cx| {
        let mut boxes = t.windows.values().filter_map(|w| {
            let shown = w.read(cx).composer_ui.as_ref()?.suggest.as_ref()?;
            Some(rows(&shown.body))
        });
        boxes.next().unwrap_or_default()
    })
}

fn selected(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<NodeId> {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected)
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

fn types(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    draw(cx);
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    draw(cx);
}

fn two_chats(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    for node in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
        let made = Event::NodeCreated { node };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(made)));
    }
    select(&wb, cx, 2);
    goes(&wb, cx);
    (wb, cx)
}

fn listed(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = two_chats(cx);
    press(cx, "enter");
    types(cx, "/resume ");
    assert_eq!(goes(&wb, cx), [LIST]);
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    (wb, cx)
}

fn picked(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = listed(cx);
    types(cx, "parser");
    press(cx, "enter");
    assert_eq!(goes(&wb, cx), [open_of("c", 1)]);
    (wb, cx)
}

fn is_chat_10(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let opened = json!(SessionOpened { chat_id: 10 });
    answer(wb, cx, &open_of("c", 1), Ok(opened));
}

fn canvas_holds(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chats: &[NodeId]) {
    let chat = |&chat_id: &NodeId| CanvasChat {
        chat_id,
        folder_id: 1,
        pinned: false,
        used_at: 0,
        number: None,
        place: None,
    };
    let canvas = CanvasChats {
        project_id: 1,
        chats: chats.iter().map(chat).collect(),
    };
    let now = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
    incoming(wb, cx, Incoming::msg(now));
}

fn chat(id: NodeId) -> Vec<Node> {
    vec![
        said(id, None, Role::User, "fix it"),
        said(id + 1, Some(id), Role::Assistant, "done"),
    ]
}

fn messages_come(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: NodeId) {
    canvas_holds(wb, cx, &[1, 3, id]);
    let ask = Call::ChatNodes { node_id: id };
    assert_eq!(goes(wb, cx), std::slice::from_ref(&ask));
    let nodes = chat(id);
    let there = json!(ChatNodes { chat_id: id, nodes });
    answer(wb, cx, &ask, Ok(there));
}

fn stands_in(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: NodeId, of: &str) {
    assert_eq!(selected(wb, cx), Some(chat + 1), "{of}");
    assert_eq!(status(wb, cx), "", "{of}");
    advance_chats(cx, 2.);
    types(cx, "go on");
    assert_eq!(box_text(wb, cx), "go on", "{of}: the caret is in its box");
    let (line, seen) = wb.read_with(cx, |t, _| (t.composer_win, t.seen_on_canvas().unwrap()));
    assert_eq!(line, Some(chat as WinId), "{of}");
    let at = rect_of(wb, cx, chat as WinId);
    let whole = seen.x <= at.x
        && seen.y <= at.y
        && at.x + at.w <= seen.x + seen.w
        && at.y + at.h <= seen.y + seen.h;
    assert!(whole, "{of}: {at:?} in {seen:?}");
}

#[gpui::test]
fn resume_writes_its_name_lists_the_sessions_and_asks_once(cx: &mut TestAppContext) {
    for (how, typed, keys) in [
        ("typed whole", "/resume", "enter"),
        ("typed, the list closed", "/resume", "escape enter"),
        ("picked from the list", "/resu", "enter"),
        ("picked with tab", "/resu", "tab"),
    ] {
        let (wb, cx) = two_chats(cx);
        press(cx, "enter");
        types(cx, typed);
        press(cx, keys);
        assert_eq!(box_text(&wb, cx), "/resume ", "{how}");
        assert_eq!(goes(&wb, cx), [LIST], "{how}");
        assert_eq!(labels(&wb, cx), [""; 0], "{how}: nothing is there yet");
        types(cx, "fix");
        assert_eq!(box_text(&wb, cx), "/resume fix", "{how}: the caret");
        answer(&wb, cx, &LIST, Ok(three_sessions()));
        types(cx, " th");
        assert_eq!(
            labels(&wb, cx),
            ["Fix the parser", "Fix the login"],
            "{how}"
        );
        assert_eq!(goes(&wb, cx), [], "{how}: a letter asks for nothing");
    }
}

#[gpui::test]
fn resume_works_in_an_empty_new_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_empty(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    goes(&wb, cx);
    press(cx, "enter");
    types(cx, "/resume");
    press(cx, "enter");
    assert_eq!(goes(&wb, cx), [LIST]);
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    press(cx, "enter");
    assert_eq!(goes(&wb, cx), [open_of("c", 1)]);
    is_chat_10(&wb, cx);
    canvas_holds(&wb, cx, &[10]);
    let ask = Call::ChatNodes { node_id: 10 };
    assert_eq!(goes(&wb, cx), std::slice::from_ref(&ask));
    let nodes = chat(10);
    let there = json!(ChatNodes { chat_id: 10, nodes });
    answer(&wb, cx, &ask, Ok(there));
    stands_in(&wb, cx, 10, "the first chat of the folder");
}

#[gpui::test]
fn a_refused_session_gives_its_words_back_to_the_empty_new_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_empty(cx);
    cx.update(|w, _| w.activate_window());
    press(cx, "enter");
    types(cx, "/resume ");
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    press(cx, "enter");
    assert_eq!(box_text(&wb, cx), "");
    let why = no(ErrorCode::NotFound, "the file is gone");
    answer(&wb, cx, &open_of("c", 1), why);
    assert_eq!(box_text(&wb, cx), "/resume ");
    assert_eq!(status(&wb, cx), "The file is gone");
    assert_eq!(labels(&wb, cx), [""; 0], "no list covers the line");
}

#[gpui::test]
fn the_sessions_stand_newest_first_and_a_word_leaves_those_that_match(cx: &mut TestAppContext) {
    let (wb, cx) = listed(cx);
    let rows = |cx: &mut VisualTestContext| {
        let body = wb.read_with(cx, |t, _| t.slash.view().map(|v| v.body));
        let Some(SuggestBody::Rows {
            rows,
            cursor: Some(cursor),
            ..
        }) = body
        else {
            panic!("no rows")
        };
        let row = |r: &clerse_theme::components::SuggestRow| {
            let SuggestKind::Session { messages } = &r.kind else {
                panic!("no session: {r:?}")
            };
            let note = r.note.clone().unwrap_or_default().to_string();
            let label = r.label.to_string();
            (label, r.matched.clone(), note, messages.to_string())
        };
        (rows.iter().map(row).collect::<Vec<_>>(), cursor)
    };
    let row = |label: &str, lit, messages: &str| {
        let note = "Jan 1".to_string();
        (label.to_string(), lit, note, messages.to_string())
    };
    let all = [
        row("Fix the parser", 0..0, "12 messages"),
        row("Tidy the tree", 0..0, "1 message"),
        row("Fix the login", 0..0, "3 messages"),
    ];
    assert_eq!(rows(cx), (all.to_vec(), 0));
    press(cx, "down down");
    assert_eq!(rows(cx).1, 2);
    types(cx, "tidy");
    let tidy = row("Tidy the tree", 0..4, "1 message");
    assert_eq!(rows(cx), (vec![tidy], 0));
}

#[gpui::test]
fn a_picked_session_opens_and_the_user_stands_in_its_chat(cx: &mut TestAppContext) {
    for how in ["enter", "click", "messages first"] {
        let (wb, cx) = listed(cx);
        match how {
            "click" => click_on(cx, "suggest-row-1"),
            _ => press(cx, "down enter"),
        }
        let open = open_of("a", 2);
        assert_eq!(goes(&wb, cx), std::slice::from_ref(&open), "{how}");
        assert_eq!(box_text(&wb, cx), "", "{how}");
        let opened = json!(SessionOpened { chat_id: 10 });
        if how == "messages first" {
            messages_come(&wb, cx, 10);
            assert_eq!(selected(&wb, cx), Some(2), "{how}");
            answer(&wb, cx, &open, Ok(opened));
        } else {
            answer(&wb, cx, &open, Ok(opened));
            assert_eq!(selected(&wb, cx), Some(2), "{how}: not there yet");
            messages_come(&wb, cx, 10);
        }
        stands_in(&wb, cx, 10, how);
        assert_eq!(goes(&wb, cx), [], "{how}: no message goes out");
        select(&wb, cx, 2);
        assert_eq!(box_text(&wb, cx), "", "{how}: the old box is empty");
    }
}

#[gpui::test]
fn a_session_that_is_a_chat_already_leads_there(cx: &mut TestAppContext) {
    for leaves_box in [false, true] {
        let (wb, cx) = picked(cx);
        if leaves_box {
            press(cx, "escape");
        }
        let opened = json!(SessionOpened { chat_id: 3 });
        answer(&wb, cx, &open_of("c", 1), Ok(opened));
        stands_in(&wb, cx, 3, "on the canvas");
        assert_eq!(goes(&wb, cx), []);
    }
}

#[gpui::test]
fn a_session_leads_to_the_box_and_not_to_the_card_last_used_there(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let mut card = a_view(3, super::notes::note_item("one"));
    card.item.kind = clerse_protocol::ViewKind::File;
    card.node_id = Some(4);
    view_answer(&wb, cx, card);
    select(&wb, cx, 4);
    wb.update(cx, |t, cx| t.pick_view(crate::viewer::view_win(3), cx));
    draw(cx);
    let lit = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.scene.views_lit);
    assert!(lit(cx));
    select(&wb, cx, 2);
    assert!(!lit(cx));
    press(cx, "enter");
    types(cx, "/resume ");
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    types(cx, "parser");
    press(cx, "enter");
    let opened = json!(SessionOpened { chat_id: 3 });
    answer(&wb, cx, &open_of("c", 1), Ok(opened));
    assert!(!lit(cx));
    types(cx, "bun");
    assert_eq!(
        (selected(&wb, cx), box_text(&wb, cx)),
        (Some(4), "bun".into())
    );
}

fn chat_3_is_closed(wb: &Entity<Workbench>, cx: &mut VisualTestContext, closed: bool) {
    let mut node = node(3, None, Role::User);
    node.content.off_canvas = closed;
    let now = Event::NodeUpdated { node };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(now)));
    draw(cx);
}

fn show_3() -> Call {
    Call::CanvasShow {
        project_id: 1,
        node_id: 3,
    }
}

fn shows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent_all(wb, cx);
    calls.retain(|c| matches!(c, Call::CanvasShow { .. } | Call::ChatCanvas { .. }));
    calls
}

#[gpui::test]
fn a_session_whose_chat_left_the_canvas_brings_it_back(cx: &mut TestAppContext) {
    let (wb, cx) = picked(cx);
    chat_3_is_closed(&wb, cx, true);
    shows(&wb, cx);
    let opened = json!(SessionOpened { chat_id: 3 });
    answer(&wb, cx, &open_of("c", 1), Ok(opened));
    assert_eq!(shows(&wb, cx), [show_3()]);
    answer(&wb, cx, &show_3(), Ok(json!(null)));
    assert_eq!(selected(&wb, cx), Some(2), "not there yet");
    assert_eq!(shows(&wb, cx), [], "once");
    chat_3_is_closed(&wb, cx, false);
    stands_in(&wb, cx, 3, "back on the canvas");
}

#[gpui::test]
fn a_chat_that_cannot_come_back_gives_the_words_back(cx: &mut TestAppContext) {
    for (code, why, said) in [
        (
            ErrorCode::CanvasFull,
            "the canvas is full",
            "The canvas is full",
        ),
        (ErrorCode::BadRequest, "it is archived", "It is archived"),
    ] {
        let (wb, cx) = picked(cx);
        chat_3_is_closed(&wb, cx, true);
        let opened = json!(SessionOpened { chat_id: 3 });
        answer(&wb, cx, &open_of("c", 1), Ok(opened));
        answer(&wb, cx, &show_3(), no(code, why));
        assert_eq!(status(&wb, cx), said);
        assert_eq!(box_text(&wb, cx), "/resume parser", "{why}");
        chat_3_is_closed(&wb, cx, false);
        assert_eq!(selected(&wb, cx), Some(2), "{why}");
    }
}

#[gpui::test]
fn who_went_elsewhere_meanwhile_stays_there(cx: &mut TestAppContext) {
    for when in ["before the answer", "before the messages"] {
        let (wb, cx) = picked(cx);
        if when == "before the answer" {
            select(&wb, cx, 4);
            is_chat_10(&wb, cx);
        } else {
            is_chat_10(&wb, cx);
            select(&wb, cx, 4);
        }
        messages_come(&wb, cx, 10);
        assert_eq!(selected(&wb, cx), Some(4), "{when}");
        select(&wb, cx, 2);
        chat_3_is_closed(&wb, cx, false);
        assert_eq!(selected(&wb, cx), Some(2), "{when}: it is over");
    }
}

#[gpui::test]
fn who_went_to_another_folder_or_the_hub_stays_there(cx: &mut TestAppContext) {
    let (wb, cx) = picked(cx);
    let mut other = chat(20);
    other.iter_mut().for_each(|n| n.project_id = 2);
    open_workspace(&wb, cx, 2, &other);
    is_chat_10(&wb, cx);
    assert_eq!(selected(&wb, cx), Some(21));

    let (wb, cx) = picked(cx);
    click_on(cx, "rail-Settings");
    assert_eq!(view_of(&wb, cx), View::Menu);
    goes(&wb, cx);
    is_chat_10(&wb, cx);
    messages_come(&wb, cx, 10);
    assert_eq!(selected(&wb, cx), Some(2));
    assert_eq!(view_of(&wb, cx), View::Menu);
}

#[gpui::test]
fn a_refused_session_says_why_and_gives_the_words_back(cx: &mut TestAppContext) {
    for (refusal, said) in [
        (
            no(ErrorCode::CanvasFull, "the canvas is full: 5 work"),
            "The canvas is full: 5 work",
        ),
        (
            no(ErrorCode::BadRequest, "this session has no message yet"),
            "This session has no message yet",
        ),
        (Ok(json!("odd")), UNREAD),
    ] {
        let (wb, cx) = picked(cx);
        assert_eq!(box_text(&wb, cx), "");
        answer(&wb, cx, &open_of("c", 1), refusal);
        assert_eq!(status(&wb, cx), said);
        assert_eq!(box_text(&wb, cx), "/resume parser", "{said}");
        assert_eq!(labels(&wb, cx), [""; 0], "no list covers the line");
        assert_eq!(goes(&wb, cx), [], "{said}");
        assert_eq!(selected(&wb, cx), Some(2));
        let chats = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.chat_roots().len());
        assert_eq!(chats, 2);
        press(cx, "enter");
        assert_eq!(goes(&wb, cx), [LIST], "the list opens again");
        answer(&wb, cx, &LIST, Ok(three_sessions()));
        types(cx, "s");
        assert_eq!(labels(&wb, cx), ["says: No session matches"], "{said}");
    }
}

#[gpui::test]
fn the_words_of_a_refused_session_go_to_the_box_they_were_typed_in(cx: &mut TestAppContext) {
    let (wb, cx) = picked(cx);
    select(&wb, cx, 4);
    types(cx, "/mod");
    let list = labels(&wb, cx);
    assert_eq!(list, ["/model"]);
    let why = no(ErrorCode::BadRequest, "no");
    answer(&wb, cx, &open_of("c", 1), why);
    assert_eq!(box_text(&wb, cx), "/mod");
    assert_eq!(labels(&wb, cx), list, "its own list stays open");
    select(&wb, cx, 2);
    assert_eq!(box_text(&wb, cx), "/resume parser");
}

#[gpui::test]
fn without_a_row_the_list_says_why_and_enter_sends_nothing(cx: &mut TestAppContext) {
    let why = "the folder could not be read";
    for (result, typed, says) in [
        (Ok(three_sessions()), "nope", "No session matches"),
        (Ok(json!([])), "", "No Claude Code sessions in this folder"),
        (
            Ok(json!([])),
            "fix",
            "No Claude Code sessions in this folder",
        ),
        (no(ErrorCode::Internal, why), "", why),
        (Ok(json!("odd")), "", UNREAD),
    ] {
        let (wb, cx) = two_chats(cx);
        press(cx, "enter");
        types(cx, "/resume ");
        assert_eq!(goes(&wb, cx), [LIST]);
        types(cx, typed);
        let text = format!("/resume {typed}");
        press(cx, "enter");
        assert_eq!(labels(&wb, cx), [""; 0], "{says}: no answer yet");
        assert_eq!(box_text(&wb, cx), text, "{says}: no answer yet");
        answer(&wb, cx, &LIST, result);
        let says = [format!("says: {says}")];
        assert_eq!(labels(&wb, cx), says);
        press(cx, "enter");
        assert_eq!(labels(&wb, cx), says);
        click_on(cx, "composer-send");
        assert_eq!(labels(&wb, cx), says, "the button");
        assert_eq!(box_text(&wb, cx), text);
        assert_eq!(goes(&wb, cx), [], "{says:?}");
    }
}

#[gpui::test]
fn a_session_is_opened_once(cx: &mut TestAppContext) {
    let (wb, cx) = listed(cx);
    opened(cx);
    let at = cx.debug_bounds("suggest-row-0").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
    assert_eq!(goes(&wb, cx), [open_of("c", 1)]);
    press(cx, "enter");
    types(cx, "/resume ");
    assert_eq!(goes(&wb, cx), [LIST]);
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    press(cx, "enter");
    assert_eq!(goes(&wb, cx), [], "it is on its way");
    assert_eq!(box_text(&wb, cx), "");
    is_chat_10(&wb, cx);
    messages_come(&wb, cx, 10);
    stands_in(&wb, cx, 10, "once");
}

#[gpui::test]
fn of_two_picked_sessions_the_last_one_is_gone_to(cx: &mut TestAppContext) {
    let (wb, cx) = picked(cx);
    types(cx, "/resume tidy");
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    press(cx, "enter");
    assert_eq!(goes(&wb, cx), [LIST, open_of("a", 2)]);
    is_chat_10(&wb, cx);
    messages_come(&wb, cx, 10);
    assert_eq!(selected(&wb, cx), Some(2));
    let opened = json!(SessionOpened { chat_id: 3 });
    answer(&wb, cx, &open_of("a", 2), Ok(opened));
    stands_in(&wb, cx, 3, "the last");
}

#[gpui::test]
fn when_the_last_picked_session_is_refused_nobody_is_moved_to_the_one_before(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = picked(cx);
    types(cx, "/resume tidy");
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    press(cx, "enter");
    goes(&wb, cx);
    is_chat_10(&wb, cx);
    messages_come(&wb, cx, 10);
    let why = no(ErrorCode::BadRequest, "no");
    answer(&wb, cx, &open_of("a", 2), why);
    chat_3_is_closed(&wb, cx, false);
    assert_eq!(selected(&wb, cx), Some(2));
    assert_eq!(box_text(&wb, cx), "/resume tidy");
}

#[gpui::test]
fn a_chat_that_leaves_for_the_session_is_named_in_the_new_chat(cx: &mut TestAppContext) {
    let (wb, cx) = picked(cx);
    canvas_holds(&wb, cx, &[1, 3]);
    is_chat_10(&wb, cx);
    chat_3_is_closed(&wb, cx, true);
    canvas_holds(&wb, cx, &[1, 10]);
    let ask = Call::ChatNodes { node_id: 10 };
    assert_eq!(goes(&wb, cx), std::slice::from_ref(&ask));
    let nodes = chat(10);
    let there = json!(ChatNodes { chat_id: 10, nodes });
    answer(&wb, cx, &ask, Ok(there));
    assert_eq!(selected(&wb, cx), Some(11));
    let said = status(&wb, cx);
    assert!(said.contains("left the canvas"), "{said:?}");
}

#[gpui::test]
fn each_opening_of_the_list_asks_and_an_answer_to_a_closed_list_shows_nothing(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = listed(cx);
    press(cx, "backspace");
    assert_eq!(goes(&wb, cx), []);
    types(cx, " ");
    assert_eq!(goes(&wb, cx), [LIST], "opened again");
    assert_eq!(labels(&wb, cx), [""; 0], "not the old list");
    press(cx, "backspace backspace");
    let commands = labels(&wb, cx);
    assert_eq!(commands[0], "/resume");
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    assert_eq!(labels(&wb, cx), commands);
}

#[gpui::test]
fn the_sessions_of_a_folder_that_was_left_are_not_shown(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    let list_2 = Call::SessionList { project_id: 2 };
    let mut other = chat(20);
    other.iter_mut().for_each(|n| n.project_id = 2);
    press(cx, "enter");
    types(cx, "/resume ");
    assert_eq!(goes(&wb, cx), [LIST]);
    open_workspace(&wb, cx, 2, &other);
    wb.update_in(cx, Workbench::focus_composer);
    types(cx, "/resume ");
    assert_eq!(goes(&wb, cx), std::slice::from_ref(&list_2));
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    assert_eq!(labels(&wb, cx), [""; 0]);
    let own = json!([session("z", 1, "Of the other folder", 2)]);
    answer(&wb, cx, &list_2, Ok(own));
    assert_eq!(labels(&wb, cx), ["Of the other folder"]);

    open_workspace(&wb, cx, 1, &chat(1));
    wb.update_in(cx, Workbench::focus_composer);
    draw(cx);
    assert_eq!(box_text(&wb, cx), "/resume ", "the draft of this folder");
    assert_eq!(goes(&wb, cx), [LIST], "asked anew");
    assert_eq!(labels(&wb, cx), [""; 0]);
}

#[gpui::test]
fn a_session_lost_with_the_connection_is_not_opened_again_by_itself(cx: &mut TestAppContext) {
    let (wb, cx) = picked(cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.on_lost(9, &open_of("c", 1)));
    });
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    wb.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| l.model.on_late()));
    draw(cx);
    assert_eq!(box_text(&wb, cx), "/resume parser");
    press(cx, "enter");
    assert_eq!(goes(&wb, cx), []);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let calls = l.model.on_connected();
            l.send_all(calls);
        });
    });
    let mut nodes = chat(1);
    nodes.extend(chat(3));
    let projects = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.projects.clone());
    answer(&wb, cx, &Call::ProjectList {}, Ok(json!(projects)));
    let list = Call::NodeList { project_id: 1 };
    answer(&wb, cx, &list, Ok(json!(nodes)));
    let said = status(&wb, cx);
    assert!(
        said.contains("may not be done: open a Claude Code session"),
        "{said}"
    );
    let calls = goes(&wb, cx);
    assert!(!calls.contains(&open_of("c", 1)), "{calls:?}");
    assert!(calls.contains(&LIST), "the open list asks: {calls:?}");
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    assert_eq!(labels(&wb, cx), ["Fix the parser"]);
}

#[gpui::test]
fn messages_that_come_with_a_new_connection_move_nobody(cx: &mut TestAppContext) {
    let (wb, cx) = picked(cx);
    is_chat_10(&wb, cx);
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| drop(l.model.on_connected()));
    });
    let projects = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.projects.clone());
    answer(&wb, cx, &Call::ProjectList {}, Ok(json!(projects)));
    let mut nodes = chat(1);
    nodes.extend(chat(10));
    let list = Call::NodeList { project_id: 1 };
    answer(&wb, cx, &list, Ok(json!(nodes)));
    assert_eq!(selected(&wb, cx), Some(2));
}

#[gpui::test]
fn without_a_connection_the_words_stay_and_nothing_opens(cx: &mut TestAppContext) {
    let (wb, cx) = listed(cx);
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    press(cx, "enter");
    assert_eq!(box_text(&wb, cx), "/resume ");
    assert_eq!(status(&wb, cx), "not connected");
}

#[gpui::test]
fn what_stands_behind_the_caret_stays_in_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    press(cx, "enter");
    types(cx, "and my draft");
    press(cx, "home");
    types(cx, "/resu");
    press(cx, "enter");
    assert_eq!(box_text(&wb, cx), "/resume and my draft");
    answer(&wb, cx, &LIST, Ok(three_sessions()));
    assert_eq!(labels(&wb, cx).len(), 3, "it is not looked for");
    press(cx, "enter");
    assert_eq!(goes(&wb, cx), [LIST, open_of("c", 1)]);
    assert_eq!(box_text(&wb, cx), "and my draft");
}
