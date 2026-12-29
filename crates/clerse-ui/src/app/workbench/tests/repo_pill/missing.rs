use super::*;
use clerse_protocol::{Driver, FolderChoice, RpcError};

const LIST: Call = Call::RepoList { project_id: 1 };

const GONE: &str = "api is not there any more. Put it back or remove it.";

fn hears_back(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    answer: Result<serde_json::Value, RpcError>,
) -> Vec<Call> {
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

    click_on(cx, "composer-box");
    cx.simulate_keystrokes("enter");
    assert_eq!(goes_out(&wb, cx), [LIST]);
    hears_back(&wb, cx, &LIST, Ok(looked_up(true)));
    assert_ne!(box_says(&wb, cx).as_deref(), Some(GONE), "it is back");
    cx.simulate_keystrokes("enter");
    assert_eq!(turns(&goes_out(&wb, cx)), ["go"]);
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
