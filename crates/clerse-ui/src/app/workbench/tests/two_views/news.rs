use super::super::versions::{docked_in_place, open_versions};
use super::super::zoom_places;
use super::*;
use crate::fixtures::figures::TREE;

fn two_come(wb: &Entity<Workbench>, cx: Cx, id: NodeId) {
    asks(wb, cx, id, OTHER, "One");
    answers(wb, cx, id + 1, "Yes.");
    asks(wb, cx, id + 2, OTHER, "Two");
    answers(wb, cx, id + 3, "Yes.");
    advance_chats(cx, 1.);
}

fn reconnects(wb: &Entity<Workbench>, cx: Cx) {
    wb.update(cx, |t, cx| {
        t.windows.clear();
        let l = t.live_mut().unwrap();
        l.model.on_closed("restart");
        l.model.on_connected();
        l.dirty = true;
        t.sync(cx);
    });
    done(wb, cx);
}

#[track_caller]
fn has_no_news(cx: Cx) {
    shows(cx, "Yours");
    assert!(!is_there(cx, "talk-news-1"));
}

fn starts_anew_after(cx: &mut TestAppContext, how: &str) {
    let (wb, cx) = with_views(cx);
    two_come(&wb, cx, 11);
    says_so(cx, "talk-news-1", "2");
    talk_is(&wb, cx, how);
    reconnects(&wb, cx);
    two_come(&wb, cx, 15);
    talk_is(&wb, cx, "views");
    has_no_news(cx);
    two_come(&wb, cx, 19);
    says_so(cx, "talk-news-1", "2");
}

#[gpui::test]
fn after_folded_boxes_and_a_reconnect_nothing_is_new(cx: &mut TestAppContext) {
    starts_anew_after(cx, "boxes");
}

#[gpui::test]
fn after_off_and_a_reconnect_nothing_is_new(cx: &mut TestAppContext) {
    starts_anew_after(cx, "off");
}

#[gpui::test]
fn nothing_is_new_when_the_choice_changed_while_no_window_was_drawn(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    two_come(&wb, cx, 11);
    says_so(cx, "talk-news-1", "2");
    wb.update(cx, |t, _| t.windows.clear());
    talk_is(&wb, cx, "boxes");
    two_come(&wb, cx, 15);
    talk_is(&wb, cx, "views");
    has_no_news(cx);
}

fn a_branch_starts_anew(cx: &mut TestAppContext, how: &str, turns_before: bool) {
    clerse_theme::motion::force_on();
    zoom_places::with_fonts(cx);
    let (wb, cx) = open_versions(cx);
    let writes = |cx: Cx, id: NodeId, parent: NodeId| {
        let node = sent_message(id, parent, Some(by_chat(Some(NOTES))));
        tell(&wb, cx, Event::NodeCreated { node });
        answers(&wb, cx, id + 1, "Yes.");
        advance_chats(cx, 1.);
    };
    writes(cx, 20, 4);
    writes(cx, 30, 6);
    talk_is(&wb, cx, "views");
    let ask = docked_in_place(&wb, cx);
    let turns = |cx: Cx, to: &str| {
        click_on(cx, sel(format!("att-1-{ask}-{to}")));
        advance_chats(cx, 1.);
    };
    advance_chats(cx, 1.);
    has_no_news(cx);
    turns(cx, "prev");
    writes(cx, 32, 31);
    talk_is(&wb, cx, how);
    if turns_before {
        turns(cx, "next");
    }
    writes(cx, 34, 33);
    talk_is(&wb, cx, "views");
    if !turns_before {
        turns(cx, "next");
    }
    assert!(is_there(cx, "talk-line-30"), "the branch is shown");
    has_no_news(cx);
    writes(cx, 36, 35);
    says_so(cx, "talk-news-1", "1");
}

#[gpui::test]
fn nothing_is_new_in_a_branch_he_turned_to_in_folded_boxes(cx: &mut TestAppContext) {
    a_branch_starts_anew(cx, "boxes", true);
}

#[gpui::test]
fn nothing_is_new_in_a_branch_he_turned_to_while_off(cx: &mut TestAppContext) {
    a_branch_starts_anew(cx, "off", true);
}

#[gpui::test]
fn nothing_is_new_in_a_branch_he_turns_to_after_folded_boxes(cx: &mut TestAppContext) {
    a_branch_starts_anew(cx, "boxes", false);
}

fn pulled_out_leaves_the_news(cx: Cx, name: &str, held: Modifiers) {
    points_at(cx, "talk-views-1");
    says_so(cx, "talk-news-1", "2");
    let at = cx.debug_bounds(sel(name.into())).expect("it is drawn");
    let seen = cx.debug_bounds("body-1").unwrap();
    let at = at.intersect(&seen).center();
    let chat = cx.debug_bounds("win-1").unwrap();
    let out = point(chat.right() + px(60.), at.y);
    let left = Some(MouseButton::Left);
    cx.simulate_mouse_move(at, None, held);
    cx.simulate_mouse_down(at, MouseButton::Left, held);
    cx.simulate_mouse_move(at + point(px(8.), px(0.)), left, held);
    cx.simulate_mouse_move(out, left, held);
    advance_chats(cx, 0.5);
    assert!(is_there(cx, "in-hand"), "it is in the hand");
    says_so(cx, "talk-news-1", "2");
    cx.simulate_mouse_up(out, MouseButton::Left, held);
    advance_chats(cx, 1.);
    says_so(cx, "talk-news-1", "2");
}

#[gpui::test]
fn a_reply_pulled_out_leaves_the_news(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    two_come(&wb, cx, 11);
    pulled_out_leaves_the_news(cx, "reply-1-9", Modifiers::control());
    let calls = sent(&wb, cx);
    let note = |c: &Call| matches!(c, Call::ViewCreate { .. });
    assert!(calls.iter().any(note), "{calls:?}");
}

#[gpui::test]
fn a_drawing_pulled_out_leaves_the_news(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    own(&wb, cx, 11, "Draw it.");
    answers(&wb, cx, 12, TREE);
    two_come(&wb, cx, 13);
    pulled_out_leaves_the_news(cx, "figure-12-0.1", Modifiers::default());
    let calls = sent(&wb, cx);
    let card = |c: &Call| matches!(c, Call::ViewCreate { .. });
    assert!(calls.iter().any(card), "{calls:?}");
}
