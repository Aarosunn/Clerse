use super::super::versions::{docked_in_place, open_versions};
use super::super::zoom_places;
use super::*;

fn two_come(wb: &Entity<Workbench>, cx: Cx, id: NodeId) {
    asks(wb, cx, id, OTHER, "One");
    answers(wb, cx, id + 1, "Yes.");
    asks(wb, cx, id + 2, OTHER, "Two");
    answers(wb, cx, id + 3, "Yes.");
    advance_chats(cx, 1.);
}

#[track_caller]
fn has_no_news(cx: Cx) {
    shows(cx, "Yours");
    assert!(!is_there(cx, "talk-news-1"));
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
