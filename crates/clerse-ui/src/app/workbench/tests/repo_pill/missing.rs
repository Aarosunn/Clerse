use super::*;
use clerse_protocol::{Driver, FolderChoice, RpcError};

const LIST: Call = Call::RepoList { project_id: 1 };

const GONE: &str = "api is not there any more. Put it back or remove it.";

const CHANGED: &str = "not sent: the text box changed while the app looked for the folder";

fn hears_back(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    answer: Result<serde_json::Value, RpcError>,
) -> Vec<Call> {
    if let Some(&own) = unanswered(wb, cx, call).last() {
        incoming(wb, cx, answer_to(own, answer));
        opened(cx);
        return vec![];
    }
    let next = wb.update_in(cx, |t, w, cx| {
        let mut next = vec![];
        t.with_live(w, cx, |l| {
            next = l.model.on_response(call, answer);
            l.dirty = true;
        });
        next
    });
    opened(cx);
    next
}

fn on_the_wire(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> impl Sized + use<> {
    let ((conn, _said), daemon) = crate::app::client::pair();
    wb.update(cx, |t, _| t.live_mut().unwrap().conn = Some(conn));
    daemon
}

fn unanswered(wb: &Entity<Workbench>, cx: &mut VisualTestContext, call: &Call) -> Vec<u64> {
    let mut ids: Vec<u64> = wb.read_with(cx, |t, _| {
        let conn = t.live_ref().unwrap().conn.as_ref();
        let open = conn
            .into_iter()
            .flat_map(crate::app::client::Conn::unanswered);
        open.filter(|(_, c)| *c == call).map(|(id, _)| id).collect()
    });
    ids.sort_unstable();
    ids
}

fn answer_to(id: u64, answer: Result<serde_json::Value, RpcError>) -> Incoming {
    let outcome = match answer {
        Ok(found) => clerse_protocol::Outcome::Result(found),
        Err(why) => clerse_protocol::Outcome::Error(why),
    };
    Incoming::msg(ServerMsg::Response(clerse_protocol::Response {
        id,
        outcome,
        again: false,
    }))
}

fn looked_up(api_is_there: bool) -> serde_json::Value {
    let mut chat = chat(&["/w/api", "/w/web"]);
    chat.repos[0].there = api_is_there;
    json!([chat])
}

fn box_says(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    draw(cx);
    let status = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).status.clone());
    status.map(|(words, _)| words)
}

fn turns(calls: &[Call]) -> Vec<&str> {
    let turns = calls.iter().filter_map(|call| match call {
        Call::TurnSend { prompt, .. } => Some(prompt.as_str()),
        _ => None,
    });
    turns.collect()
}

fn types(cx: &mut VisualTestContext, text: &str) {
    click_on(cx, "composer-box");
    cx.simulate_input(text);
    draw(cx);
}

#[gpui::test]
fn nothing_is_sent_while_a_repo_is_gone(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(&["/w/api", "/w/web"], cx);
    types(cx, "go");
    click_on(cx, PILL);
    assert_eq!(goes_out(&wb, cx), [LIST]);
    hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    assert!(drawn(cx, "folder-row: api"), "it is in the popup still");
    assert_eq!(box_says(&wb, cx).as_deref(), Some(GONE));

    cx.simulate_keystrokes("escape");
    click_on(cx, "composer-send");
    assert_eq!(goes_out(&wb, cx), [LIST], "it only looks again");
    assert_eq!(box_text(&wb, cx), "go");
    click_on(cx, "composer-box");
    cx.simulate_keystrokes("enter");
    assert_eq!(goes_out(&wb, cx), [LIST]);
    assert_eq!(box_text(&wb, cx), "go");
    assert_eq!(box_says(&wb, cx).as_deref(), Some(GONE));

    click_on(cx, PILL);
    click_on(cx, "folder-x: api");
    hears(&wb, cx, &["/w/web"]);
    cx.simulate_keystrokes("escape");
    assert_ne!(box_says(&wb, cx).as_deref(), Some(GONE));
    goes_out(&wb, cx);
    click_on(cx, "composer-send");
    assert_eq!(turns(&goes_out(&wb, cx)), ["go"]);
}

#[gpui::test]
fn a_repo_that_is_found_gone_at_the_send_gives_the_message_back(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(&["/w/api", "/w/web"], cx);
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    let calls = goes_out(&wb, cx);
    assert_eq!(turns(&calls), ["go"]);
    let send = calls.iter().find(|c| matches!(c, Call::TurnSend { .. }));
    let why = RpcError::repo_missing("/w/api", "the folder /w/api is not there");
    hears_back(&wb, cx, send.unwrap(), Err(why));
    assert_eq!(box_text(&wb, cx), "go");
    assert_eq!(box_says(&wb, cx).as_deref(), Some(GONE));

    let _daemon = on_the_wire(&wb, cx);
    click_on(cx, "composer-box");
    cx.simulate_keystrokes("enter");
    assert_eq!(goes_out(&wb, cx), [LIST]);
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_ne!(box_says(&wb, cx).as_deref(), Some(GONE), "it is back");
    assert_eq!(turns(&goes_out(&wb, cx)), ["go"], "one Enter is enough");
}

#[gpui::test]
fn a_repo_that_is_gone_does_not_hide_that_the_box_holds_a_description(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(&["/w/api", "/w/web"], cx);
    hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    assert_eq!(box_says(&wb, cx).as_deref(), Some(GONE));
    cx.simulate_keystrokes("shift-e");
    let sign = crate::app::workbench::tests::description::SIGN;
    assert_eq!(box_says(&wb, cx).as_deref(), Some(sign));
    cx.simulate_keystrokes("escape");
    assert_eq!(box_says(&wb, cx).as_deref(), Some(GONE));
}

#[gpui::test]
fn a_message_behind_a_running_reply_stays_in_the_box_too(cx: &mut TestAppContext) {
    let mut runs = node(2, Some(1), Role::Assistant);
    runs.status = clerse_protocol::NodeStatus::Streaming;
    let nodes = vec![node(1, None, Role::User), runs];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api", "/w/web"])], cx);
    hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(box_text(&wb, cx), "go");
    assert!(!drawn(cx, "queue-row-0"));
}

#[gpui::test]
fn a_queued_message_comes_back_when_a_repo_went_missing_meanwhile(cx: &mut TestAppContext) {
    let mut runs = node(2, Some(1), Role::Assistant);
    runs.status = clerse_protocol::NodeStatus::Streaming;
    let nodes = vec![node(1, None, Role::User), runs.clone()];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api", "/w/web"])], cx);
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    assert_eq!(box_text(&wb, cx), "", "it waits for the reply");
    hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    runs.status = clerse_protocol::NodeStatus::Done;
    let ended = Event::NodeUpdated { node: runs };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(ended)));
    draw(cx);
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(box_text(&wb, cx), "go");
    assert_eq!(box_says(&wb, cx).as_deref(), Some(GONE));
}

#[gpui::test]
fn a_running_reply_can_be_stopped_beside_the_question_about_an_added_repo(cx: &mut TestAppContext) {
    let mut runs = node(2, Some(1), Role::Assistant);
    runs.status = clerse_protocol::NodeStatus::Streaming;
    let nodes = vec![node(1, None, Role::User), runs];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api"])], cx);
    let path = "/w/web".to_owned();
    let add = Call::RepoAdd { node_id: 1, path };
    let read = hears_back(&wb, cx, &add, Ok(json!(chat(&["/w/api", "/w/web"]))));
    let record = json!({
        "project_id": 1, "path": "/w/web", "seen": "ab", "problems": [], "found": [],
        "files": [".mcp.json"],
    });
    assert_eq!(read.len(), 1, "the question is read");
    hears_back(&wb, cx, &read[0], Ok(record));
    assert!(drawn(cx, "folder-yes-1"));
    let win = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).win.clone());
    assert!(crate::chat::window::turn_runs(&win));
}

#[gpui::test]
fn the_question_about_an_added_repo_comes_before_any_message(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(&["/w/api"], cx);
    click_on(cx, PILL);
    picks(&wb, cx, || Ok(Some("/w/web".into())));
    let add = Call::RepoAdd {
        node_id: 1,
        path: "/w/web".into(),
    };
    assert!(goes_out(&wb, cx).contains(&add));
    hears(&wb, cx, &["/w/api", "/w/web"]);
    let added = json!(chat(&["/w/api", "/w/web"]));
    let read = Call::FolderGet {
        project_id: 1,
        path: Some("/w/web".into()),
        driver: Driver::Claude,
    };
    assert_eq!(
        hears_back(&wb, cx, &add, Ok(added)),
        std::slice::from_ref(&read)
    );
    let mut record = json!({
        "project_id": 1, "path": "/w/web", "seen": "ab", "problems": [],
        "files": [".claude/settings.json"],
        "found": [{"kind": "hook", "file": ".claude/settings.json", "name": "Stop", "text": "make"}],
    });
    hears_back(&wb, cx, &read, Ok(record.clone()));
    assert!(drawn(cx, "folder-later-1"), "it can wait");
    let time = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(time);
    click_on(cx, "folder-yes-1");
    let yes = Call::FolderAnswer {
        project_id: 1,
        path: Some("/w/web".into()),
        driver: Driver::Claude,
        answer: FolderChoice::Yes,
        seen: Some("ab".into()),
    };
    assert_eq!(goes_out(&wb, cx), std::slice::from_ref(&yes));
    record["answer"] = json!("yes");
    assert_eq!(hears_back(&wb, cx, &yes, Ok(record)), [], "nothing waited");
    assert!(!drawn(cx, "folder-yes-1"));
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    assert_eq!(turns(&goes_out(&wb, cx)), ["go"]);
}

fn api_was_gone(
    cx: &mut TestAppContext,
) -> (
    Entity<Workbench>,
    impl Sized + use<>,
    &mut VisualTestContext,
) {
    let (wb, cx) = one_chat(&["/w/api", "/w/web"], cx);
    hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    assert_eq!(box_says(&wb, cx).as_deref(), Some(GONE));
    goes_out(&wb, cx);
    let daemon = on_the_wire(&wb, cx);
    (wb, daemon, cx)
}

#[gpui::test]
fn the_first_enter_sends_when_the_repo_is_found_there_again(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    types(cx, "is it there");
    cx.simulate_keystrokes("enter");
    assert_eq!(goes_out(&wb, cx), [LIST]);
    assert_eq!(box_text(&wb, cx), "is it there", "it stays until then");
    hears_back(&wb, cx, &Call::RepoList { project_id: 2 }, Ok(json!([])));
    assert_eq!(goes_out(&wb, cx), [], "that is another workspace");

    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), ["is it there"]);
    assert_eq!(box_text(&wb, cx), "");
    assert_ne!(box_says(&wb, cx).as_deref(), Some(GONE));

    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(goes_out(&wb, cx), [], "only once");
}

#[gpui::test]
fn an_enter_that_found_the_repo_gone_does_not_send_later_by_itself(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    types(cx, "go");
    let refused = RpcError::new(
        clerse_protocol::ErrorCode::Internal,
        "the database is locked",
    );
    for answer in [Ok(looked_up(false)), Err(refused)] {
        cx.simulate_keystrokes("enter");
        assert_eq!(goes_out(&wb, cx), [LIST]);
        hears_back(&wb, cx, &LIST, answer);
        hears(&wb, cx, &["/w/api", "/w/web"]);
        assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
        assert_eq!(box_text(&wb, cx), "go");
        hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    }

    cx.simulate_keystrokes("enter");
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), ["go"]);
}

#[gpui::test]
fn words_typed_while_the_app_looks_for_the_repo_are_not_sent_half_done(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    cx.simulate_input(" and th");
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(box_text(&wb, cx), "go and th");
    let says = box_says(&wb, cx);
    assert_eq!(says.as_deref(), Some(CHANGED));
}

fn two_chats_and_the_first_lacks_api(
    cx: &mut TestAppContext,
) -> (
    Entity<Workbench>,
    impl Sized + use<>,
    &mut VisualTestContext,
) {
    let nodes = [(1, None), (3, None)].map(|(id, after)| node(id, after, Role::User));
    let replies = [(2, 1), (4, 3)].map(|(id, to)| node(id, Some(to), Role::Assistant));
    let nodes = nodes.into_iter().chain(replies).collect();
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api"])], cx);
    go_to(&wb, cx, 2);
    hears_back(&wb, cx, &LIST, Ok(api_of_two_chats(false)));
    let daemon = on_the_wire(&wb, cx);
    wb.update_in(cx, |t, w, cx| t.type_in(1, w, cx));
    (wb, daemon, cx)
}

fn go_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, reply: NodeId) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.select(Some(reply)));
    });
    opened(cx);
}

fn api_of_two_chats(there: bool) -> serde_json::Value {
    let mut all = vec![chat(&["/w/api"]), chat(&[])];
    all[0].repos[0].there = there;
    all[1].chat_id = 3;
    json!(all)
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

#[gpui::test]
fn a_message_stays_in_its_chat_when_the_user_left_it_during_the_look(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = two_chats_and_the_first_lacks_api(cx);
    cx.simulate_input("go");
    cx.simulate_keystrokes("enter");
    assert_eq!(goes_out(&wb, cx), [LIST]);
    go_to(&wb, cx, 4);
    hears_back(&wb, cx, &LIST, Ok(api_of_two_chats(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(status(&wb, cx), CHANGED);
    go_to(&wb, cx, 2);
    assert_eq!(box_text(&wb, cx), "go");
}

#[gpui::test]
fn a_message_stays_in_its_chat_when_the_answer_comes_before_the_next_frame(
    cx: &mut TestAppContext,
) {
    let (wb, _daemon, cx) = two_chats_and_the_first_lacks_api(cx);
    cx.simulate_input("go");
    cx.simulate_keystrokes("enter");
    let own = unanswered(&wb, cx, &LIST)[0];
    wb.update_in(cx, |t, w, cx| {
        t.live_mut().unwrap().model.select(Some(4));
        t.hear(w, cx, [answer_to(own, Ok(api_of_two_chats(true)))]);
    });
    opened(cx);
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(status(&wb, cx), CHANGED);
    assert_eq!(box_text(&wb, cx), "");
    go_to(&wb, cx, 2);
    assert_eq!(box_text(&wb, cx), "go");
}

#[gpui::test]
fn an_edit_that_was_given_up_during_the_look_is_not_sent_as_a_new_message(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    types(cx, "go");
    wb.update(cx, |t, _| t.live_mut().unwrap().model.resend = Some(1));
    cx.simulate_keystrokes("enter");
    wb.update(cx, |t, _| t.live_mut().unwrap().model.resend = None);
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(box_text(&wb, cx), "go");
    assert_eq!(box_says(&wb, cx).as_deref(), Some(CHANGED));
}

fn file(name: &str) -> clerse_protocol::AttachmentInput {
    clerse_protocol::AttachmentInput {
        kind: clerse_protocol::AttachmentKind::File,
        name: name.into(),
        media_type: None,
        data: "one line".into(),
        upload: None,
    }
}

#[gpui::test]
fn only_the_files_that_were_there_at_the_enter_go_with_it(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    let attach = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &str| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| l.model.attach(file(name)));
        });
        draw(cx);
    };
    attach(&wb, cx, "a.txt");
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    attach(&wb, cx, "b.txt");
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(box_text(&wb, cx), "go");
    assert_eq!(box_says(&wb, cx).as_deref(), Some(CHANGED));

    hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    cx.simulate_keystrokes("enter");
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    let calls = goes_out(&wb, cx);
    let files = calls.iter().find_map(|call| match call {
        Call::TurnSend { attachments, .. } => Some(attachments.clone()),
        _ => None,
    });
    assert_eq!(files, Some(vec![file("a.txt"), file("b.txt")]));
}

#[gpui::test]
fn behind_a_running_reply_the_first_enter_queues_once_the_repo_is_there(cx: &mut TestAppContext) {
    let mut runs = node(2, Some(1), Role::Assistant);
    runs.status = clerse_protocol::NodeStatus::Streaming;
    let nodes = vec![node(1, None, Role::User), runs];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api", "/w/web"])], cx);
    hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    let _daemon = on_the_wire(&wb, cx);
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(box_text(&wb, cx), "");
    assert!(drawn(cx, "queue-row-0"));

    hears_back(&wb, cx, &LIST, Ok(looked_up(false)));
    types(cx, "more");
    cx.simulate_keystrokes("enter");
    assert_eq!(box_text(&wb, cx), "more");
    hears(&wb, cx, &["/w/api", "/w/web"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(box_text(&wb, cx), "", "it is known before the answer");
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_ne!(box_says(&wb, cx).as_deref(), Some(CHANGED));
}

#[gpui::test]
fn a_look_that_the_connection_cut_off_sends_nothing_later(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    let lost = unanswered(&wb, cx, &LIST);
    incoming(&wb, cx, Incoming::Closed("gone".into()));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| drop(l.model.on_connected()));
    });
    let _new_daemon = on_the_wire(&wb, cx);
    while unanswered(&wb, cx, &LIST).last() < lost.last() {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| l.send_all(vec![LIST]));
        });
    }
    assert_eq!(unanswered(&wb, cx, &LIST).last(), lost.last());
    goes_out(&wb, cx);
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(box_text(&wb, cx), "go");
}

#[gpui::test]
fn the_first_message_of_a_chat_goes_with_one_enter_too(cx: &mut TestAppContext) {
    let mut closed = node(1, None, Role::User);
    closed.content.off_canvas = true;
    let (wb, cx) = canvas(vec![closed], vec![chat(&["/w"])], cx);
    let look = |there| {
        let mut all = chat(&["/w"]);
        all.repos[0].there = there;
        json!([all])
    };
    hears_back(&wb, cx, &LIST, Ok(look(false)));
    let _daemon = on_the_wire(&wb, cx);
    types(cx, "hi");
    cx.simulate_keystrokes("enter");
    assert_eq!(goes_out(&wb, cx), [LIST]);
    hears_back(&wb, cx, &LIST, Ok(look(true)));
    let calls = goes_out(&wb, cx);
    assert!(
        matches!(calls[..], [Call::BranchCreate { .. }]),
        "{calls:?}"
    );
    assert_eq!(box_text(&wb, cx), "");
}

#[gpui::test]
fn an_answer_from_before_the_enter_does_not_end_its_look(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    let [before, own] = a_look_of_the_pill_and_then_one_of_the_enter(&wb, cx);
    incoming(&wb, cx, answer_to(before, Ok(looked_up(false))));
    assert_eq!(box_text(&wb, cx), "go");
    incoming(&wb, cx, answer_to(own, Ok(looked_up(true))));
    assert_eq!(turns(&goes_out(&wb, cx)), ["go"]);
}

fn a_look_of_the_pill_and_then_one_of_the_enter(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
) -> [u64; 2] {
    click_on(cx, PILL);
    cx.simulate_keystrokes("escape");
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    unanswered(wb, cx, &LIST).try_into().unwrap()
}

#[gpui::test]
fn an_older_look_that_is_answered_last_does_not_hold_the_message_back(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    let [before, own] = a_look_of_the_pill_and_then_one_of_the_enter(&wb, cx);
    incoming(&wb, cx, answer_to(own, Ok(looked_up(true))));
    assert_eq!(turns(&goes_out(&wb, cx)), ["go"]);
    incoming(&wb, cx, answer_to(before, Ok(looked_up(false))));
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0], "only once");
}

#[gpui::test]
fn two_answers_at_once_that_differ_make_the_app_look_again(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    let [before, own] = a_look_of_the_pill_and_then_one_of_the_enter(&wb, cx);
    goes_out(&wb, cx);
    let both =
        [(own, true), (before, false)].map(|(id, there)| answer_to(id, Ok(looked_up(there))));
    wb.update_in(cx, |t, w, cx| t.hear(w, cx, both));
    draw(cx);
    assert_eq!(goes_out(&wb, cx), [LIST]);
    assert_eq!(box_text(&wb, cx), "go");
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(turns(&goes_out(&wb, cx)), ["go"]);
}

#[gpui::test]
fn a_look_of_the_pill_after_the_enter_does_not_send_what_the_enter_could_not(
    cx: &mut TestAppContext,
) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    click_on(cx, PILL);
    let [own, after] = unanswered(&wb, cx, &LIST)[..] else {
        panic!("one of the enter, one of the pill");
    };
    incoming(&wb, cx, answer_to(own, Ok(looked_up(false))));
    incoming(&wb, cx, answer_to(after, Ok(looked_up(true))));
    assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
    assert_eq!(box_text(&wb, cx), "go");
}

#[gpui::test]
fn only_the_recalled_message_is_sent_and_the_draft_stays(cx: &mut TestAppContext) {
    for looks_twice in [false, true] {
        let (wb, _daemon, cx) = api_was_gone(cx);
        wb.update(cx, |t, _| t.sent_history(Some(1)).push("one"));
        click_on(cx, PILL);
        cx.simulate_keystrokes("escape");
        types(cx, "half");
        cx.simulate_keystrokes("up");
        assert_eq!(box_text(&wb, cx), "one");
        cx.simulate_keystrokes("enter");
        let [before, own] = unanswered(&wb, cx, &LIST)[..] else {
            panic!("one of the pill, one of the enter");
        };
        let mut heard = vec![answer_to(own, Ok(looked_up(true)))];
        if looks_twice {
            heard.push(answer_to(before, Ok(looked_up(false))));
        }
        wb.update_in(cx, |t, w, cx| t.hear(w, cx, heard));
        draw(cx);
        if looks_twice {
            assert_eq!(turns(&goes_out(&wb, cx)), [""; 0]);
            hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
        }
        assert_eq!(turns(&goes_out(&wb, cx)), ["one"], "{looks_twice}");
        assert_eq!(box_text(&wb, cx), "half", "{looks_twice}");
    }
}

#[gpui::test]
fn a_chat_that_is_also_open_in_a_terminal_warns_before_it_sends(cx: &mut TestAppContext) {
    let (wb, _daemon, cx) = api_was_gone(cx);
    let elsewhere = Call::SessionElsewhere { node_id: 1 };
    hears_back(&wb, cx, &elsewhere, Ok(json!({ "open": true })));
    assert_eq!(box_says(&wb, cx).as_deref(), Some(GONE));
    types(cx, "go");
    cx.simulate_keystrokes("enter");
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_eq!(goes_out(&wb, cx), [LIST], "no message and no branch");
    assert_eq!(box_text(&wb, cx), "go");
    let says = box_says(&wb, cx);
    assert_eq!(says.as_deref(), Some("Also open in a terminal"));

    cx.simulate_keystrokes("enter");
    let calls = goes_out(&wb, cx);
    assert!(
        matches!(calls[..], [Call::BranchCreate { .. }]),
        "{calls:?}"
    );
}
