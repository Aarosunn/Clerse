use super::*;
use crate::state::lost::{ChatField, Of};
use clerse_protocol::{CanvasChat, CanvasChats, ChatNodes, Driver, PermissionMode};

const LIST: Call = Call::NodeList { project_id: 1 };
const ASK: Call = Call::ChatNodes { node_id: 10 };

fn canvas(project_id: ProjectId, chats: &[(NodeId, ProjectId)]) -> Event {
    let chat = |&(chat_id, folder_id): &(NodeId, ProjectId)| CanvasChat {
        chat_id,
        folder_id,
        pinned: false,
        used_at: 0,
        number: None,
        place: None,
    };
    let chats = chats.iter().map(chat).collect();
    let canvas = CanvasChats { project_id, chats };
    Event::CanvasChatsUpdated { canvas }
}

fn hear(m: &mut Model, event: Event) -> Vec<Call> {
    m.apply(event);
    std::mem::take(&mut m.view_calls)
}

fn ten_comes(m: &mut Model) -> Vec<Call> {
    hear(m, canvas(1, &[(1, 1), (10, 1)]))
}

fn ten() -> Vec<Node> {
    let asks = node(10, None, Role::User);
    vec![asks, node(11, Some(10), Role::Assistant)]
}

fn answer(m: &mut Model, nodes: Vec<Node>) -> Vec<Call> {
    let chat = ChatNodes { chat_id: 10, nodes };
    m.on_response(&ASK, Ok(json!(chat)))
}

fn delta(node_id: NodeId, text: &str, offset: u32) -> Event {
    Event::AssistantDelta {
        node_id,
        text: text.into(),
        offset: Some(offset),
    }
}

fn context(node_id: NodeId) -> Call {
    Call::ContextUsage { node_id }
}

fn empty_workspace() -> Model {
    let mut m = Model::new("/home/me");
    connect_again(&mut m);
    m.on_response(&LIST, Ok(json!([])));
    m
}

#[test]
fn a_chat_the_window_does_not_have_is_asked_for_once_and_taken_in() {
    let mut m = model();
    m.select(Some(3));
    assert_eq!(ten_comes(&mut m), [ASK]);
    assert_eq!(ten_comes(&mut m), []);
    assert_eq!(answer(&mut m, ten()), [context(11)]);
    assert_eq!(ids(&m), [1, 2, 3, 4, 10, 11]);
    assert_eq!(m.depth, [0, 1, 2, 2, 0, 1]);
    assert_eq!(m.selected, Some(3));
    assert_eq!(ten_comes(&mut m), []);
}

#[test]
fn every_unknown_chat_of_the_event_is_asked_for() {
    let mut m = model();
    let two = canvas(1, &[(20, 1), (1, 1), (10, 1)]);
    assert_eq!(hear(&mut m, two), [Call::ChatNodes { node_id: 20 }, ASK]);
}

#[test]
fn a_chat_that_is_there_or_belongs_to_another_folder_is_not_asked_for() {
    let mut m = model();
    assert_eq!(hear(&mut m, canvas(1, &[(1, 1), (10, 2)])), []);
    assert_eq!(hear(&mut m, canvas(2, &[(10, 1), (20, 2)])), []);
    let node = node(10, None, Role::User);
    m.apply(Event::NodeCreated { node });
    assert_eq!(ten_comes(&mut m), [], "a new chat: its message came first");
}

#[test]
fn no_chat_is_asked_for_before_the_list_was_read() {
    let mut m = Model::new("/home/me");
    let list = || Ok(json!([node(1, None, Role::User)]));
    connect_again(&mut m);
    assert_eq!(ten_comes(&mut m), []);
    m.on_response(&LIST, list());
    assert_eq!(ten_comes(&mut m), [ASK]);

    m.on_disconnected("gone");
    connect_again(&mut m);
    assert_eq!(ten_comes(&mut m), [], "a new connection reads it anew");
    m.on_response(&LIST, list());
    assert_eq!(ten_comes(&mut m), [ASK], "the first answer never came");

    m.projects.push(project(2, "b"));
    m.open_project(2);
    m.open_project(1);
    assert_eq!(ten_comes(&mut m), [], "the list of before is gone");
}

#[test]
fn an_answer_for_a_workspace_that_was_left_changes_nothing() {
    let mut m = model();
    m.projects.push(project(2, "b"));
    let refused = || Err(rpc(ErrorCode::Internal));
    ten_comes(&mut m);
    m.open_project(2);
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!([])));
    assert_eq!(answer(&mut m, ten()), []);
    assert_eq!(m.on_response(&ASK, refused()), []);
    assert_eq!((ids(&m), m.status.as_str()), (vec![], ""));

    m.open_project(1);
    assert_eq!(answer(&mut m, ten()), [], "back again: the list has it");
    assert_eq!(ids(&m), [0; 0]);
    m.on_response(&LIST, Ok(json!(ten())));
    assert_eq!(answer(&mut m, vec![]), []);
    assert_eq!(ids(&m), [10, 11]);
}

#[test]
fn text_that_came_meanwhile_stands_once() {
    let mut m = model();
    ten_comes(&mut m);
    m.apply(delta(11, "Hel", 0));
    let mut chat = ten();
    chat[1].status = NodeStatus::Streaming;
    chat[1].content.text = "Hello".into();
    assert_eq!(answer(&mut m, chat), [], "no context while it runs");
    for (piece, offset) in [("lo", 3), ("o wor", 4), ("ld", 9)] {
        m.apply(delta(11, piece, offset));
    }
    assert_eq!(m.message(11).unwrap().content.text, "Hello world");
}

#[test]
fn a_message_that_came_before_its_chat_stands_once_and_in_its_place() {
    let mut m = model();
    ten_comes(&mut m);
    let mut early = node(12, Some(11), Role::User);
    m.apply(Event::NodeCreated {
        node: early.clone(),
    });
    early.content.text = "newer".into();
    let after = node(13, Some(12), Role::Assistant);
    answer(&mut m, [ten(), vec![early, after]].concat());
    assert_eq!(ids(&m), [1, 2, 3, 4, 10, 11, 12, 13]);
    assert_eq!(m.depth[4..], [0, 1, 2, 3]);
    assert_eq!(m.message(12).unwrap().content.text, "newer");
}

#[test]
fn a_chat_that_is_gone_is_no_error_and_any_other_refusal_is_said() {
    let mut m = model();
    m.status = "as it was".into();
    ten_comes(&mut m);
    assert_eq!(m.on_response(&ASK, Err(rpc(ErrorCode::NotFound))), []);
    assert_eq!(m.status, "as it was");
    assert_eq!(ten_comes(&mut m), [ASK], "undone meanwhile");
    assert_eq!(m.on_response(&ASK, Err(rpc(ErrorCode::Internal))), []);
    assert_eq!((m.status.as_str(), m.status_is_error()), ("Boom", true));
    ten_comes(&mut m);
    m.on_response(&ASK, Ok(json!({"chat_id": "?"})));
    assert_eq!(m.status, "Clerse could not read the daemon's answer");
    assert_eq!(ids(&m), [1, 2, 3, 4]);
}

#[test]
fn a_window_that_shows_nothing_shows_the_chat() {
    let mut m = empty_workspace();
    ten_comes(&mut m);
    answer(&mut m, ten());
    assert_eq!(m.selected, Some(11));
}

#[test]
fn only_the_ends_of_this_chats_windows_are_asked_about() {
    let mut m = model();
    let plans = || {
        vec![ToolCall {
            name: "TaskCreate".into(),
            ..Default::default()
        }]
    };
    m.nodes[1].content.tools = plans();
    m.select(Some(3));
    ten_comes(&mut m);
    let mut long = ten();
    for id in 12..810 {
        let role = [Role::User, Role::Assistant][id as usize % 2];
        long.push(node(id, Some(id - 1), role));
    }
    long.push(heads_branch(node(900, Some(401), Role::User)));
    long.push(node(901, Some(900), Role::Assistant));
    long[1].content.tools = plans();
    let plan = |node_id| Call::PlanGet { node_id };
    assert_eq!(
        answer(&mut m, long),
        [401, 809, 901]
            .map(context)
            .into_iter()
            .chain([809, 901].map(plan))
            .collect::<Vec<_>>()
    );
}

#[test]
fn what_waited_for_the_chat_is_done() {
    let mut m = empty_workspace();
    m.on_response(&Call::RepoList { project_id: 1 }, Ok(json!([])));
    m.accounts = vec![crate::fixtures::account(1, "Claude Code")];
    m.set_first_mode(
        &clerse_theme::components::PillClick::in_a_test(),
        PermissionMode::Bypass,
        None,
    );
    let closed = Of::Chat(10, ChatField::OffCanvas);
    assert_eq!(m.name_again(closed, json!(true), vec![json!(false)]), []);
    ten_comes(&mut m);
    let mut draft = node(10, None, Role::User);
    draft.status = NodeStatus::Draft;
    let mut beside = heads_branch(node(12, None, Role::User));
    beside.content.branch_of = Some(10);
    let reply = node(13, Some(12), Role::Assistant);

    let calls = answer(&mut m, vec![draft, beside, reply]);

    let close = Call::ChatCanvas {
        node_id: 10,
        off_canvas: true,
    };
    let repos = Call::RepoList { project_id: 1 };
    assert_eq!(calls, [context(13), close, repos]);
    assert_eq!(m.permission_mode(10), PermissionMode::Bypass);
    assert_eq!(m.menu_agents[&1], [Driver::Claude]);
}
