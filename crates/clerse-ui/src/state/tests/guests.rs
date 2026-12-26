use super::super::tests::{model, node, project};
use super::*;
use clerse_protocol::{CanvasChat, ErrorCode, ItemState};
use serde_json::json;

fn canvas(on: ProjectId, chats: &[(NodeId, ProjectId)]) -> CanvasChats {
    let chat = |&(chat_id, folder_id): &(NodeId, ProjectId)| CanvasChat {
        chat_id,
        folder_id,
        pinned: false,
        used_at: 0,
    };
    CanvasChats {
        project_id: on,
        chats: chats.iter().map(chat).collect(),
    }
}

fn told(m: &mut Model, on: ProjectId, chats: &[(NodeId, ProjectId)]) {
    let canvas = canvas(on, chats);
    m.apply(Event::CanvasChatsUpdated { canvas });
}

fn of_b(id: NodeId, parent: Option<NodeId>, role: Role) -> Node {
    Node {
        project_id: 2,
        ..node(id, parent, role)
    }
}

fn all_of_b() -> Vec<Node> {
    vec![
        of_b(20, None, Role::User),
        of_b(21, Some(20), Role::Assistant),
        of_b(30, None, Role::User),
    ]
}

fn card(id: i64, node: NodeId) -> Card {
    let view = json!({"id": id, "project_id": 2, "node_id": node, "state": "open",
        "item": {"kind": "note", "title": "n", "text": "t"}, "created_at": 1, "updated_at": 1});
    serde_json::from_value(view).unwrap()
}

fn btw(id: i64, node: NodeId) -> Aside {
    let aside = json!({"id": id, "project_id": 2, "node_id": node, "question": "q",
        "status": "done", "content": {}, "created_at": 1});
    serde_json::from_value(aside).unwrap()
}

fn listed(m: &mut Model) -> Vec<Call> {
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!(all_of_b())))
}

fn ids(m: &Model) -> Vec<NodeId> {
    let mut all: Vec<_> = m.nodes.iter().map(|n| n.id).collect();
    all.sort_unstable();
    all
}

fn two_folders() -> Model {
    let mut m = model();
    m.projects.push(project(2, "b"));
    m.canvas_requests();
    m
}

fn with_guest() -> Model {
    let mut m = two_folders();
    told(&mut m, 1, &[(1, 1), (20, 2)]);
    m.canvas_requests();
    listed(&mut m);
    let views = json!([card(5, 21), card(6, 30)]);
    m.on_response(&Call::ViewList { project_id: 2 }, Ok(views));
    let asides = json!([btw(7, 21), btw(8, 30)]);
    m.on_response(&Call::AsideList { project_id: 2 }, Ok(asides));
    m
}

#[test]
fn a_guest_is_read_once_from_its_folder_and_brings_nothing_else_along() {
    let mut m = two_folders();
    told(&mut m, 1, &[(1, 1), (20, 2)]);
    let list = Call::NodeList { project_id: 2 };
    assert_eq!(m.canvas_requests(), std::slice::from_ref(&list));
    assert_eq!(m.canvas_requests(), []);
    let calls = listed(&mut m);
    assert_eq!(ids(&m), [1, 2, 3, 4, 20, 21]);
    assert!(calls.contains(&Call::ContextUsage { node_id: 21 }));
    assert!(calls.contains(&Call::ViewList { project_id: 2 }));
    assert!(calls.contains(&Call::AsideList { project_id: 2 }));
    let again = listed(&mut m);
    assert!(!again.contains(&Call::ContextUsage { node_id: 21 }));

    let m = with_guest();
    assert_eq!(m.views.iter().map(|v| v.id).collect::<Vec<_>>(), [5]);
    assert_eq!(m.asides.iter().map(|a| a.id).collect::<Vec<_>>(), [7]);
    assert_eq!(m.guests_folder(20), Some("b"));
    assert_eq!(m.guests_folder(1), None);
}

#[test]
fn a_guest_is_heard_and_the_rest_of_its_folder_is_not() {
    let mut m = with_guest();
    for (id, parent) in [(22, 21), (31, 30)] {
        let node = of_b(id, Some(parent), Role::User);
        m.apply(Event::NodeCreated { node });
    }
    for (id, node) in [(9, 22), (10, 31)] {
        m.apply(Event::ViewUpdated {
            view: card(id, node),
        });
        m.apply(Event::AsideUpdated {
            aside: btw(id, node),
        });
    }
    assert_eq!(ids(&m), [1, 2, 3, 4, 20, 21, 22]);
    assert_eq!(m.views.iter().map(|v| v.id).collect::<Vec<_>>(), [5, 9]);
    assert_eq!(m.asides.iter().map(|a| a.id).collect::<Vec<_>>(), [9, 7]);
}

#[test]
fn a_guest_that_leaves_takes_everything_along_and_nothing_of_it_is_heard_again() {
    let mut m = with_guest();
    m.select(Some(21));
    told(&mut m, 1, &[(1, 1)]);
    assert_eq!(ids(&m), [1, 2, 3, 4]);
    assert!(m.views.is_empty() && m.asides.is_empty());
    let at = m.live_selected().and_then(|at| m.root_of(at));
    assert_eq!(at, Some(1), "the view goes on in a chat that is there");
    m.apply(Event::NodeUpdated {
        node: of_b(21, Some(20), Role::Assistant),
    });
    m.apply(Event::ViewUpdated { view: card(5, 21) });
    assert_eq!(ids(&m), [1, 2, 3, 4]);
    assert!(m.views.is_empty());
    told(&mut m, 1, &[(1, 1), (20, 2)]);
    assert_eq!(m.canvas_requests().len(), 1, "it is read again");
}

#[test]
fn an_answer_that_was_on_its_way_brings_no_guest_back() {
    let mut m = two_folders();
    told(&mut m, 1, &[(1, 1), (20, 2)]);
    m.canvas_requests();
    told(&mut m, 1, &[(1, 1)]);
    assert_eq!(listed(&mut m), []);
    assert_eq!(ids(&m), [1, 2, 3, 4]);
    let older = json!(canvas(1, &[(1, 1), (20, 2)]));
    m.on_response(&Call::CanvasChats { project_id: 1 }, Ok(older));
    assert_eq!(m.canvas_requests(), []);
}

#[test]
fn a_chat_of_this_folder_on_another_canvas_does_not_stand_here_too() {
    let mut m = two_folders();
    m.upsert(node(10, None, Role::User));
    m.select(Some(10));
    told(&mut m, 2, &[(10, 1)]);
    assert!(m.is_off_canvas(10) && !m.is_off_canvas(1));
    assert_ne!(m.live_selected(), Some(10));
    let show = Call::CanvasShow {
        project_id: 1,
        node_id: 10,
    };
    assert_eq!(m.open_node(10), [show]);
    told(&mut m, 1, &[(1, 1), (10, 1)]);
    told(&mut m, 2, &[]);
    assert_eq!(m.live_selected(), Some(10));

    told(&mut m, 2, &[(10, 1)]);
    m.projects[1].state = ItemState::Archived;
    assert!(!m.is_off_canvas(10), "an archived canvas keeps no chat");
}

#[test]
fn a_chat_of_another_folder_that_is_opened_here_gets_the_view_when_it_is_there() {
    let mut m = with_guest();
    m.select(Some(2));
    told(&mut m, 2, &[(30, 2)]);
    let show = Call::CanvasShow {
        project_id: 1,
        node_id: 30,
    };
    assert_eq!(m.open_here(30), std::slice::from_ref(&show));
    assert_eq!(m.live_selected(), Some(2));
    told(&mut m, 2, &[]);
    told(&mut m, 1, &[(1, 1), (20, 2), (30, 2)]);
    assert_eq!(m.canvas_requests(), [Call::NodeList { project_id: 2 }]);
    listed(&mut m);
    assert_eq!(m.live_selected(), Some(30));
}

#[test]
fn a_chat_that_left_before_it_was_read_does_not_take_the_view_when_it_comes_again() {
    let mut m = with_guest();
    m.select(Some(2));
    m.open_here(30);
    told(&mut m, 1, &[(1, 1), (20, 2)]);
    told(&mut m, 1, &[(1, 1), (30, 2)]);
    told(&mut m, 1, &[(1, 1)]);
    told(&mut m, 1, &[(1, 1), (30, 2)]);
    m.canvas_requests();
    listed(&mut m);
    assert!(m.index_of(30).is_some());
    assert_eq!(m.live_selected(), Some(2));
}

#[test]
fn a_full_canvas_says_so_and_the_chat_does_not_take_the_view_later() {
    let mut m = with_guest();
    m.select(Some(2));
    let calls = m.open_here(30);
    let full = RpcError::new(ErrorCode::CanvasFull, "the canvas is full: 5 work");
    m.on_response(&calls[0], Err(full));
    assert_eq!(m.status, "The canvas is full: 5 work");
    told(&mut m, 1, &[(1, 1), (30, 2)]);
    m.canvas_requests();
    listed(&mut m);
    assert_eq!(m.live_selected(), Some(2));

    let calls = m.open_here(20);
    let gone = RpcError::new(ErrorCode::NotFound, "no such chat");
    m.on_response(&calls[0], Err(gone));
    assert!(m.status.contains("No such chat"), "{}", m.status);
}

#[test]
fn what_is_made_at_a_guest_is_made_in_its_folder() {
    let mut m = with_guest();
    let folders = |calls: Vec<Call>| -> Vec<ProjectId> {
        let of = |c: &Call| match c {
            Call::BranchCreate { project_id, .. }
            | Call::ViewCreate { project_id, .. }
            | Call::ProjectFiles { project_id, .. } => Some(*project_id),
            _ => None,
        };
        calls.iter().filter_map(of).collect()
    };
    for (at, folder) in [(21, 2), (2, 1)] {
        m.select(Some(at));
        assert_eq!(folders(m.branch()), [folder]);
        assert_eq!(
            folders(m.files_request("a").into_iter().collect()),
            [folder]
        );
        let note = crate::viewer::reply_note(&m, at, "words").unwrap();
        assert_eq!(folders(note), [folder]);
        let note = crate::viewer::window_view(&m, at, "Note").unwrap();
        assert_eq!(folders(note), [folder]);
    }
    assert_eq!(folders(m.branch_beside(20, Default::default())), [2]);
    assert_eq!(folders(m.new_root_chat()), [1]);
}

#[test]
fn a_branch_made_at_a_guest_is_there_and_undone_on_the_canvas_it_was_made_on() {
    let mut m = with_guest();
    let calls = m.branch_beside(20, Default::default());
    let mut head = of_b(40, None, Role::User);
    (head.content.branch_head, head.content.branch_of) = (true, Some(20));
    head.status = NodeStatus::Draft;
    m.on_response(&calls[0], Ok(json!(head)));
    assert!(m.index_of(40).is_some());
    let undone = m.undo();
    assert_eq!(undone, [Call::NodeDelete { node_id: 40 }]);
}

#[test]
fn reading_the_open_folder_again_keeps_its_guests() {
    let mut m = with_guest();
    let own = [node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(own)));
    assert_eq!(ids(&m), [1, 2, 20, 21]);
    m.on_response(&Call::ViewList { project_id: 1 }, Ok(json!([])));
    m.on_response(&Call::AsideList { project_id: 1 }, Ok(json!([])));
    assert_eq!((m.views.len(), m.asides.len()), (1, 1));
    m.on_closed("gone");
    m.on_connected();
    m.on_response(
        &Call::ProjectList {},
        Ok(json!([project(1, "a"), project(2, "b")])),
    );
    assert_eq!(ids(&m), [1, 2, 20, 21]);
    m.canvas_requests();
    told(&mut m, 1, &[(1, 1), (20, 2)]);
    assert_eq!(m.canvas_requests(), [Call::NodeList { project_id: 2 }]);
}

#[test]
fn the_hub_counts_a_guest_in_its_own_folder_as_it_is_now() {
    let mut m = with_guest();
    let mut renamed = of_b(20, None, Role::User);
    renamed.content.title = Some("new name".into());
    m.apply(Event::NodeUpdated { node: renamed });
    let live = m.menu_live(0);
    let of = |p| -> Vec<NodeId> {
        let mut all: Vec<_> = live.nodes[&p].iter().map(|n| n.id).collect();
        all.sort_unstable();
        all
    };
    assert_eq!((of(1), of(2)), (vec![1, 2, 3, 4], vec![20, 21, 30]));
    let name = live.nodes[&2].iter().find(|n| n.id == 20);
    assert_eq!(name.unwrap().content.title.as_deref(), Some("new name"));

    m.open_project(2);
    assert!(m.nodes.is_empty());
    assert_eq!(m.menu_nodes[&1].len(), 4);
    let kept = m.menu_nodes[&2].iter().find(|n| n.id == 20);
    assert_eq!(kept.unwrap().content.title.as_deref(), Some("new name"));
}

#[test]
fn the_question_of_a_guests_folder_is_shown_at_it_and_answered_for_that_folder() {
    let mut m = with_guest();
    let send = Call::TurnSend {
        node_id: 21,
        prompt: "go".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    let mut asks = RpcError::new(ErrorCode::FolderQuestion, "the folder asks");
    asks.driver = Some(Driver::Claude);
    let get = m.on_response(&send, Err(asks));
    let of_guest = |project_id| Call::FolderGet {
        project_id,
        driver: Driver::Claude,
    };
    assert_eq!(get, [of_guest(2)]);
    let record = json!({"project_id": 2, "seen": "x", "files": [".mcp.json"],
        "found": [], "problems": []});
    m.on_response(&get[0], Ok(record));
    m.folder_request(1);
    let shown = m.folder_card(|n| n == 21).map(|(at, ..)| at);
    assert_eq!(shown, Some(21));
    assert!(m.folder_card(|n| n == 2).is_none());
    let yes = clerse_protocol::FolderChoice::Yes;
    let answer = m.answer_folder(Some(21), Driver::Claude, yes, 60_000);
    assert!(matches!(
        answer[..],
        [Call::FolderAnswer { project_id: 2, .. }]
    ));
}

#[test]
fn a_message_lost_on_its_way_to_a_guest_waits_for_the_list_of_its_folder() {
    let mut m = with_guest();
    let send = Call::TurnSend {
        node_id: 21,
        prompt: "did it arrive".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    m.batch_tokens(std::slice::from_ref(&send));
    m.on_lost(9, &send);
    m.on_closed("gone");
    m.on_connected();
    let own = [node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(own)));
    assert!(m.returned.is_empty(), "it is not known yet");
    listed(&mut m);
    assert_eq!(m.returned.len(), 1);
}

#[test]
fn other_folders_chats_are_offered_with_their_folder_until_they_stand_here() {
    let mut m = with_guest();
    m.projects.push(Project {
        state: ItemState::Archived,
        ..project(3, "old")
    });
    let lists = m.other_folders();
    assert_eq!(lists, [Call::NodeList { project_id: 2 }]);
    let mut own = node(10, None, Role::User);
    own.content.title = Some("on b".into());
    m.upsert(own);
    told(&mut m, 2, &[(10, 1)]);
    let away = m.away();
    assert_eq!(away.closed, []);
    let says: Vec<_> = (away.elsewhere.iter())
        .map(|c| (c.chat, &c.folder[..]))
        .collect();
    assert_eq!(says, [(30, "b"), (10, "b")]);
}
