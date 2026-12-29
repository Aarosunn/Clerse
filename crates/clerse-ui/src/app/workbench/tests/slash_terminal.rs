use super::clear::open_family;
use super::composer::open_empty;
use super::unsent::select;
use super::*;
use crate::chat::slash::{SEND_FIRST, SuggestBody};
use clerse_protocol::{ErrorCode, RpcError};
use gpui::ClipboardItem;

const COPIED: &str = "Copied. Paste it into a terminal.";
const LINE: &str = "cd '/w' && claude --resume abc";

fn type_and_enter(cx: &mut VisualTestContext, typed: &str) {
    cx.simulate_keystrokes("enter");
    cx.simulate_input(typed);
    cx.simulate_keystrokes("enter");
}

fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent(wb, cx);
    calls.retain(|c| !matches!(c, Call::ChatCommands { .. }));
    calls
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    node_id: NodeId,
    result: Result<serde_json::Value, RpcError>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            drop(l.model.on_response(&Call::SessionLine { node_id }, result));
            l.dirty = true;
        });
    });
    draw(cx);
}

fn open_two_chats(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
        let e = Event::NodeCreated { node: n };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(e)));
    }
    select(&wb, cx, 2);
    (wb, cx)
}

fn line() -> serde_json::Value {
    json!({ "line": LINE })
}

fn refusal() -> Result<serde_json::Value, RpcError> {
    let why = "Nothing was said here yet";
    Err(RpcError::new(ErrorCode::BadRequest, why))
}

fn shown_above_the_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    wb.read_with(cx, |t, cx| {
        (t.windows.values()).find_map(|w| {
            match &w.read(cx).composer_ui.as_ref()?.suggest.as_ref()?.body {
                SuggestBody::Message(m) => Some(m.to_string()),
                SuggestBody::Rows { .. } => None,
            }
        })
    })
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.text())
}

fn mine(cx: &mut VisualTestContext) {
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("mine".into())));
}

#[gpui::test]
fn terminal_asks_for_the_window_of_the_box_and_copies_the_line(cx: &mut TestAppContext) {
    for (how, reply, in_place, head) in [
        ("the chat", 2, None, 1),
        ("a branch", 4, None, 3),
        ("a branch in place", 6, Some(5), 5),
    ] {
        let (wb, cx) = open_family(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            if let Some(branch) = in_place {
                l.ui.dock_pick.insert(1, branch);
            }
            l.dirty = true;
        });
        select(&wb, cx, reply);
        asked(&wb, cx);
        type_and_enter(cx, "/terminal");
        let ask = Call::SessionLine { node_id: head };
        assert_eq!(asked(&wb, cx), [ask], "{how}");
        assert_eq!(box_text(&wb, cx), "", "{how}");
        answer(&wb, cx, head, Ok(line()));
        assert_eq!(clipboard(cx).as_deref(), Some(LINE), "{how}");
        assert_eq!(
            shown_above_the_box(&wb, cx).as_deref(),
            Some(COPIED),
            "{how}"
        );
    }
}

#[gpui::test]
fn terminal_picked_from_the_list_asks_too(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    select(&wb, cx, 2);
    sent(&wb, cx);
    type_and_enter(cx, "/termin");
    assert_eq!(asked(&wb, cx), [Call::SessionLine { node_id: 1 }]);
    assert_eq!(box_text(&wb, cx), "");
}

#[gpui::test]
fn a_refused_terminal_says_why_and_leaves_the_clipboard(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    select(&wb, cx, 2);
    mine(cx);
    type_and_enter(cx, "/terminal");
    answer(&wb, cx, 1, refusal());
    let said = shown_above_the_box(&wb, cx);
    assert_eq!(said.as_deref(), Some("Nothing was said here yet"));
    assert_eq!(clipboard(cx).as_deref(), Some("mine"));
}

#[gpui::test]
fn terminal_in_an_empty_new_chat_asks_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_empty(cx);
    sent(&wb, cx);
    cx.update(|w, _| w.activate_window());
    type_and_enter(cx, "/terminal");
    assert_eq!(asked(&wb, cx), []);
    let said = wb.read_with(cx, |t, _| t.slash.message.clone());
    assert_eq!(said.as_deref(), Some(SEND_FIRST));
    assert_eq!(box_text(&wb, cx), "/terminal");
}

#[gpui::test]
fn an_answer_after_a_switch_says_nothing_above_the_other_box(cx: &mut TestAppContext) {
    for (result, copied) in [(Ok(line()), LINE), (refusal(), "mine")] {
        let (wb, cx) = open_two_chats(cx);
        mine(cx);
        type_and_enter(cx, "/terminal");
        select(&wb, cx, 4);
        answer(&wb, cx, 1, result);
        assert_eq!(clipboard(cx).as_deref(), Some(copied));
        assert_eq!(shown_above_the_box(&wb, cx), None);
        assert_eq!(wb.read_with(cx, |t, _| t.slash.message.clone()), None);
    }
}

#[gpui::test]
fn what_terminal_said_does_not_follow_the_box_to_another_chat(cx: &mut TestAppContext) {
    for (result, said) in [
        (Ok(line()), COPIED),
        (refusal(), "Nothing was said here yet"),
    ] {
        let (wb, cx) = open_two_chats(cx);
        type_and_enter(cx, "/terminal");
        answer(&wb, cx, 1, result);
        assert_eq!(shown_above_the_box(&wb, cx).as_deref(), Some(said));
        select(&wb, cx, 4);
        assert_eq!(shown_above_the_box(&wb, cx), None);
        select(&wb, cx, 2);
        assert_eq!(shown_above_the_box(&wb, cx), None);
    }
}

#[gpui::test]
fn an_answer_that_comes_with_the_switch_says_nothing_above_the_other_box(cx: &mut TestAppContext) {
    for (result, copied) in [(Ok(line()), LINE), (refusal(), "mine")] {
        let (wb, cx) = open_two_chats(cx);
        mine(cx);
        type_and_enter(cx, "/terminal");
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                drop((l.model).on_response(&Call::SessionLine { node_id: 1 }, result));
                l.model.select(Some(4));
                l.dirty = true;
            });
        });
        draw(cx);
        assert_eq!(clipboard(cx).as_deref(), Some(copied));
        assert_eq!(shown_above_the_box(&wb, cx), None);
    }
}
