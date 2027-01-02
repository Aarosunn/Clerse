use super::*;

fn an_empty_canvas(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = a_chat(cx);
    on_model(&wb, cx, |m| {
        m.nodes.clear();
        m.select(None);
    });
    super::super::side::settle(&wb, cx);
    sent_all(&wb, cx);
    (wb, cx)
}

fn asks_for_a_chat(wb: &Entity<Workbench>, cx: Cx) -> Call {
    let mut calls = sent_all(wb, cx);
    let never = |c: &Call| matches!(c, Call::ScheduleAdd { .. } | Call::TurnSend { .. });
    assert!(!calls.iter().any(never), "not before the chat is there");
    calls.retain(|c| matches!(c, Call::BranchCreate { .. }));
    assert_eq!(calls.len(), 1, "one chat");
    calls.remove(0)
}

#[gpui::test]
fn the_first_box_of_an_empty_canvas_can_send_later(cx: &mut TestAppContext) {
    let (wb, cx) = an_empty_canvas(cx);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Tomorrow");
    press(cx, "later-go");
    let call = asks_for_a_chat(&wb, cx);
    answers(&wb, cx, &call, Err(no("no room")));
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(boxed(&wb, cx), WORDS);
    assert!(said(&wb, cx).starts_with("Not set: no room"));

    opens_later(&wb, cx, WORDS);
    press(cx, "later-go");
    let call = asks_for_a_chat(&wb, cx);
    let mut chat = node(9, None, Role::User);
    chat.status = clerse_protocol::NodeStatus::Draft;
    answers(&wb, cx, &call, Ok(json!(chat)));
    let when = When::Once {
        at: utc("2027-01-05T14:00:00Z"),
    };
    let add = Call::ScheduleAdd {
        node_id: 9,
        text: WORDS.into(),
        when,
    };
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&add));
    assert_eq!(boxed(&wb, cx), WORDS, "not before the daemon says yes");
    let new = Schedule {
        node_id: 9,
        ..schedule(1, when, utc("2027-01-05T14:00:00Z"))
    };
    hears(&wb, cx, std::slice::from_ref(&new));
    answers(&wb, cx, &add, Ok(json!(new)));
    assert_eq!(boxed(&wb, cx), "");
    assert_eq!(said(&wb, cx), "Goes tomorrow at 9:00 AM");
    assert!(is_there(cx, "later-count: 1"));
}

#[gpui::test]
fn a_first_chat_whose_answer_got_lost_keeps_the_words(cx: &mut TestAppContext) {
    for made in [false, true] {
        let (wb, cx) = an_empty_canvas(cx);
        opens_later(&wb, cx, WORDS);
        press(cx, "later-kind: Tomorrow");
        press(cx, "later-go");
        let call = asks_for_a_chat(&wb, cx);
        on_model(&wb, cx, |m| {
            m.on_closed("restart");
            m.on_lost(1, &call);
        });
        let calls = on_model(&wb, cx, Model::on_connected);
        let again = |c: &Call| matches!(c, Call::BranchCreate { .. } | Call::ScheduleAdd { .. });
        assert!(!calls.iter().any(again), "{calls:?}");
        let mut chat = node(9, None, Role::User);
        chat.status = clerse_protocol::NodeStatus::Draft;
        let nodes = if made { json!([chat]) } else { json!([]) };
        answers(&wb, cx, &Call::NodeList { project_id: 1 }, Ok(nodes));
        answers(&wb, cx, &Call::ScheduleList {}, Ok(json!([])));
        assert_eq!(asked(&wb, cx), []);
        assert_eq!(boxed(&wb, cx), WORDS);
        assert_eq!(said(&wb, cx), "Not set: the daemon did not answer");
    }
}

fn a_new_chat(cx: &mut TestAppContext) -> (Entity<Workbench>, Cx<'_>) {
    let (wb, cx) = a_chat(cx);
    let mut chat = node(1, None, Role::User);
    chat.status = clerse_protocol::NodeStatus::Draft;
    on_model(&wb, cx, |m| {
        m.nodes = vec![chat];
        m.select(Some(1));
    });
    super::super::side::settle(&wb, cx);
    sent_all(&wb, cx);
    (wb, cx)
}

fn stands_under_the_box(wb: &Entity<Workbench>, cx: Cx, words: &str) {
    assert_eq!(said(wb, cx), words);
    let the_box = cx.debug_bounds("composer-box").expect("the box");
    let line = cx.debug_bounds("composer-status");
    let line = line.unwrap_or_else(|| panic!("nobody can see: {words}"));
    assert!(line.top() > the_box.bottom(), "{line:?} {the_box:?}");
    let drawn = super::super::refused::inks(cx, "composer-status").len();
    assert_eq!(drawn, super::super::refused::letters(cx, words), "{words}");
}

#[gpui::test]
fn an_empty_chat_shows_why_nothing_can_wait(cx: &mut TestAppContext) {
    for first in [false, true] {
        let (wb, cx) = match first {
            true => an_empty_canvas(cx),
            false => a_new_chat(cx),
        };
        press(cx, "later-clock");
        stands_under_the_box(&wb, cx, "Write the message first");
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(6));
        assert!(!is_there(cx, "composer-status"), "it goes by itself");

        typed(&wb, cx, WORDS);
        let file = AttachmentInput {
            kind: clerse_protocol::AttachmentKind::File,
            name: "notes.txt".into(),
            media_type: None,
            data: "aGk=".into(),
        };
        on_model(&wb, cx, |m| m.attach(file));
        press(cx, "later-clock");
        stands_under_the_box(&wb, cx, "Only text can wait, not a file");
    }
}

#[gpui::test]
fn an_empty_chat_shows_when_its_message_goes_or_why_not(cx: &mut TestAppContext) {
    let (wb, cx) = a_new_chat(cx);
    let when = When::Once {
        at: utc("2027-01-05T14:00:00Z"),
    };
    let call = add(WORDS, when);
    opens_later(&wb, cx, WORDS);
    press(cx, "later-kind: Tomorrow");
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&call));
    answers(&wb, cx, &call, Err(no("that time is over")));
    opened(cx);
    stands_under_the_box(&wb, cx, "Not set: that time is over");

    opens_later(&wb, cx, WORDS);
    press(cx, "later-go");
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&call));
    let new = schedule(1, when, utc("2027-01-05T14:00:00Z"));
    hears(&wb, cx, std::slice::from_ref(&new));
    answers(&wb, cx, &call, Ok(json!(new)));
    opened(cx);
    assert_eq!(boxed(&wb, cx), "");
    stands_under_the_box(&wb, cx, "Goes tomorrow at 9:00 AM");
}

const MOVED: &str = "api is not there any more. Put it back or remove it.";

fn its_folder_is_moved(wb: &Entity<Workbench>, cx: Cx) {
    let repos = json!([{"chat_id": 1, "repos": [{"path": "/w/api", "there": false}]}]);
    answers(wb, cx, &Call::RepoList { project_id: 1 }, Ok(repos));
    assert_eq!(said(wb, cx), MOVED);
}

#[gpui::test]
fn a_moved_folder_hides_no_answer_of_the_clock_and_is_told_again_after_it(cx: &mut TestAppContext) {
    for empty in [true, false] {
        let (wb, cx) = match empty {
            true => a_new_chat(cx),
            false => a_chat(cx),
        };
        its_folder_is_moved(&wb, cx);
        press(cx, "later-clock");
        assert_eq!(said(&wb, cx), "Write the message first");
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(6));
        assert_eq!(said(&wb, cx), MOVED);

        let when = When::Once {
            at: utc("2027-01-05T14:00:00Z"),
        };
        let call = add(WORDS, when);
        opens_later(&wb, cx, WORDS);
        press(cx, "later-kind: Tomorrow");
        press(cx, "later-go");
        assert_eq!(asked(&wb, cx), std::slice::from_ref(&call));
        let new = schedule(1, when, utc("2027-01-05T14:00:00Z"));
        hears(&wb, cx, std::slice::from_ref(&new));
        answers(&wb, cx, &call, Ok(json!(new)));
        opened(cx);
        assert_eq!(boxed(&wb, cx), "");
        match empty {
            true => stands_under_the_box(&wb, cx, "Goes tomorrow at 9:00 AM"),
            false => assert_eq!(said(&wb, cx), "Goes tomorrow at 9:00 AM"),
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(6));
        assert_eq!(said(&wb, cx), MOVED);
    }
}

#[gpui::test]
fn the_clock_answers_right_after_a_refused_drop(cx: &mut TestAppContext) {
    let (wb, cx) = a_new_chat(cx);
    let folder = tempfile::tempdir().unwrap();
    let paths = [folder.path().to_path_buf()];
    wb.update_in(cx, |t, w, cx| t.attach_paths(&paths, false, w, cx));
    assert!(said(&wb, cx).starts_with("Folders can't"));
    press(cx, "later-clock");
    stands_under_the_box(&wb, cx, "Write the message first");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(6));
    assert!(said(&wb, cx).starts_with("Folders can't"), "told whole");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(6));
    assert!(!is_there(cx, "composer-status"));
}
