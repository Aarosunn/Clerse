use super::super::tests::{model, node, project};
use super::*;
use serde_json::json;

fn canvas(chats: &[(NodeId, bool)]) -> CanvasChats {
    let chat = |&(chat_id, pinned): &(NodeId, bool)| clerse_protocol::CanvasChat {
        chat_id,
        folder_id: 1,
        pinned,
        used_at: 0,
        number: None,
        place: None,
    };
    CanvasChats {
        project_id: 1,
        chats: chats.iter().map(chat).collect(),
    }
}

fn two_chats() -> Model {
    let mut m = model();
    m.upsert(node(20, None, Role::User));
    m.select(Some(2));
    m
}

#[test]
fn the_daemon_hears_once_which_chat_the_user_is_in() {
    let mut m = two_chats();
    let show = |node_id| Call::CanvasShow {
        project_id: 1,
        node_id,
    };
    let chats = Call::CanvasChats { project_id: 1 };
    assert_eq!(m.canvas_requests(), [show(1)]);
    m.select(Some(4));
    assert_eq!(m.canvas_requests(), [], "still in that chat");
    m.select(Some(20));
    assert_eq!(m.canvas_requests(), [show(20)]);
    let gone = RpcError::new(ErrorCode::NotFound, "no chat 20");
    m.on_response(&show(20), Err(gone));
    assert!(!m.status_is_error(), "{}", m.status);
    m.on_disconnected("test");
    assert_eq!(m.canvas_requests(), []);
    m.on_connected();
    let calls = m.on_response(&Call::ProjectList {}, Ok(json!(m.projects)));
    assert_eq!(calls[1], chats, "a new connection, before chats and layout");
    assert_eq!(m.canvas_requests(), [show(20)]);
}

#[test]
fn the_places_stay_until_the_next_connection_has_told_them_again() {
    let mut m = two_chats();
    let list = |project_id, place| {
        let mut list = canvas(&[(1, true)]);
        (list.project_id, list.chats[0].place) = (project_id, Some(place));
        json!(list)
    };
    let read = Call::CanvasChats { project_id: 1 };
    assert!(!m.has_places());
    m.on_response(&read, Ok(list(1, 0)));
    assert_eq!((m.has_places(), m.place_of(1)), (true, Some(0)));
    assert_eq!(m.place_of(20), None);

    m.on_disconnected("gone");
    m.on_connected();
    m.on_response(
        &Call::ProjectList {},
        Ok(json!([project(1, "a"), project(2, "b")])),
    );
    assert_eq!(m.place_of(1), Some(0), "the chats do not jump");
    assert_eq!(m.pinned(1), None, "but nothing old is offered to change");
    m.on_response(&read, Ok(list(1, 3)));
    assert_eq!((m.place_of(1), m.pinned(1)), (Some(3), Some(true)));
    assert!(!m.says_who_left(), "nobody left just now");

    m.open_project(2);
    assert!(!m.has_places(), "another canvas");
    m.on_response(&Call::CanvasChats { project_id: 2 }, Ok(list(2, 0)));
    assert!(m.has_places());
}

#[test]
fn a_pin_is_what_the_daemon_says_and_can_be_undone() {
    let mut m = two_chats();
    assert_eq!(m.pinned(1), None, "not known yet");
    assert!(m.toggle_pin(1).is_empty());
    m.on_response(
        &Call::CanvasChats { project_id: 1 },
        Ok(json!(canvas(&[(1, false), (20, false)]))),
    );
    let pin = |pinned| Call::CanvasPin { node_id: 1, pinned };
    assert_eq!(m.toggle_pin(1), [pin(true)]);
    let now = |chats| Event::CanvasChatsUpdated {
        canvas: canvas(chats),
    };
    m.apply(now(&[(1, true), (20, false)]));
    for older in [Call::CanvasChats { project_id: 1 }, pin(true)] {
        m.on_response(&older, Ok(json!(canvas(&[(1, false)]))));
    }
    assert_eq!((m.pinned(1), m.pinned(20)), (Some(true), Some(false)));
    assert_eq!(m.undo(), [pin(false)]);

    m.apply(now(&[(20, true)]));
    assert_eq!((m.pinned(1), m.pinned(20)), (Some(false), Some(true)));
    assert_eq!(m.pinned(2), None, "a reply is no chat");
    let elsewhere = CanvasChats {
        project_id: 2,
        chats: vec![],
    };
    m.apply(Event::CanvasChatsUpdated { canvas: elsewhere });
    assert_eq!(m.pinned(20), Some(true));
}

#[test]
fn a_chat_that_finds_no_room_leaves_the_user_where_he_was() {
    let mut m = two_chats();
    let mut left = node(20, None, Role::User);
    left.content.off_canvas = true;
    m.upsert(left);
    for moved_on in [false, true] {
        m.select(Some(2));
        let calls = m.open_node(20);
        if moved_on {
            m.select(Some(3));
        }
        let [open @ Call::ChatCanvas { node_id: 20, .. }] = &calls[..] else {
            panic!("{calls:?}")
        };
        m.on_response(
            open,
            Err(RpcError::new(ErrorCode::CanvasFull, "the canvas is full")),
        );
        assert_eq!(m.live_selected(), Some(if moved_on { 3 } else { 2 }));
        assert!(!m.status_is_error());
        assert_eq!(m.status, "The canvas is full");
    }
}

#[test]
fn a_chat_of_another_workspace_that_finds_no_room_leaves_the_user_in_one_of_its_chats() {
    let list = Call::NodeList { project_id: 2 };
    let mut closed = node(30, None, Role::User);
    closed.content.off_canvas = true;
    let nodes = [
        node(40, None, Role::User),
        node(50, None, Role::User),
        closed,
    ];
    for (left, lands_in) in [(None, 50), (Some(40), 40)] {
        let mut m = two_chats();
        m.open_project(2);
        m.left_selection.extend(left.map(|chat| (2, chat)));
        m.select_after_load = Some(30);
        let calls = m.on_response(&list, Ok(json!(nodes)));
        let open = Call::ChatCanvas {
            node_id: 30,
            off_canvas: false,
        };
        assert!(calls.contains(&open), "{calls:?}");
        let full = RpcError::new(ErrorCode::CanvasFull, "the canvas is full");
        m.on_response(&open, Err(full));
        assert_eq!(m.live_selected(), Some(lands_in));
        assert_eq!(m.status, "The canvas is full");
    }
}

const FULL: &str = "The canvas is full: 1 works, 1 is pinned";

fn refused_by_a_full_canvas() -> Model {
    let mut m = two_chats();
    m.on_response(
        &Call::CanvasChats { project_id: 1 },
        Ok(json!(canvas(&[(1, true), (20, false)]))),
    );
    let open = Call::ChatCanvas {
        node_id: 30,
        off_canvas: false,
    };
    let full = RpcError::new(ErrorCode::CanvasFull, FULL);
    m.on_response(&open, Err(full));
    assert_eq!(m.status, FULL);
    m
}

#[test]
fn a_chat_that_opens_closes_or_is_unpinned_takes_only_the_line_of_a_full_canvas() {
    for (what, now) in [
        ("unpinned", &[(1, false), (20, false)][..]),
        ("the pinned one closed", &[(20, false)]),
        ("the other one closed", &[(1, true)]),
        ("one opened for another", &[(30, false), (1, true)]),
        ("one opened beside", &[(30, false), (1, true), (20, false)]),
    ] {
        for (said, left) in [(FULL, ""), ("message copied", "message copied")] {
            let mut m = refused_by_a_full_canvas();
            m.status = said.into();
            let canvas = canvas(now);
            m.apply(Event::CanvasChatsUpdated { canvas });
            assert_eq!(m.status, left, "{what}");
        }
    }
}

#[test]
fn a_full_canvas_is_said_through_every_other_change_until_a_chat_closes() {
    let mut elsewhere = canvas(&[]);
    elsewhere.project_id = 2;
    let mut used = canvas(&[(20, false), (1, true)]);
    used.chats[0].used_at = 9;
    for (what, canvas) in [
        ("another one was used", used),
        ("one more is pinned", canvas(&[(1, true), (20, true)])),
        ("another workspace", elsewhere),
    ] {
        let mut m = refused_by_a_full_canvas();
        m.apply(Event::CanvasChatsUpdated { canvas });
        assert_eq!(m.status, FULL, "{what}");
        let canvas = self::canvas(&[(1, true)]);
        m.apply(Event::CanvasChatsUpdated { canvas });
        assert_eq!(m.status, "", "{what}, then one closed");
    }
}

#[test]
fn a_canvas_read_after_the_refusal_leaves_the_line_and_the_next_change_takes_it() {
    let mut m = two_chats();
    let open = Call::ChatCanvas {
        node_id: 30,
        off_canvas: false,
    };
    m.on_response(&open, Err(RpcError::new(ErrorCode::CanvasFull, FULL)));
    m.on_response(
        &Call::CanvasChats { project_id: 1 },
        Ok(json!(canvas(&[(1, true), (20, false)]))),
    );
    assert_eq!(m.status, FULL);
    m.apply(Event::CanvasChatsUpdated {
        canvas: canvas(&[(1, true)]),
    });
    assert_eq!(m.status, "");
}

const LEFT: &str = "\"Chat 3\" left the canvas. It is under Closed, behind the chat's name.";

fn five_chats() -> Model {
    let mut m = model();
    m.nodes.clear();
    for id in 1..=5 {
        m.upsert(named(id, &format!("Chat {id}")));
    }
    m.select(Some(1));
    m.apply(stand(&[1, 2, 3, 4, 5]));
    m.status.clear();
    m
}

fn named(id: NodeId, title: &str) -> Node {
    let mut chat = node(id, None, Role::User);
    chat.content.title = Some(title.into());
    chat
}

fn stand(chats: &[NodeId]) -> Event {
    let chats: Vec<_> = chats.iter().map(|id| (*id, false)).collect();
    Event::CanvasChatsUpdated {
        canvas: canvas(&chats),
    }
}

fn leaves(m: &mut Model, id: NodeId) {
    let mut node = m.nodes[m.index_of(id).unwrap()].clone();
    node.content.off_canvas = true;
    m.apply(Event::NodeUpdated { node });
}

fn sixth_for_third(m: &mut Model) {
    m.apply(Event::NodeCreated {
        node: named(6, "Chat 6"),
    });
    leaves(m, 3);
    m.apply(stand(&[6, 1, 2, 4, 5]));
}

fn closed(m: &Model) -> Vec<NodeId> {
    m.closed_here().iter().map(|c| c.chat).collect()
}

#[test]
fn a_chat_that_left_for_another_is_named_with_the_place_where_it_is() {
    let mut m = five_chats();
    sixth_for_third(&mut m);
    assert_eq!(m.status, LEFT);
    assert!(!m.status_is_error());
    assert_eq!(closed(&m), [3]);
}

#[test]
fn chats_that_left_together_are_counted() {
    let mut m = five_chats();
    m.upsert(named(6, "Chat 6"));
    for id in [2, 3, 5] {
        leaves(&mut m, id);
    }
    m.apply(stand(&[6, 1, 4]));
    let said = "3 chats left the canvas. They are under Closed, behind the chat's name.";
    assert_eq!(m.status, said);
    assert_eq!(closed(&m), [5, 3, 2]);
}

#[test]
fn the_name_of_a_chat_that_left_is_short_enough_for_the_place_to_be_read() {
    for (title, said) in [
        (
            "A name of 28 letters, whole.",
            "A name of 28 letters, whole.",
        ),
        ("A name of 29 letters is short", "A name of 29 letters is…"),
        (
            "ééééééééééééééééééééééééééééé",
            "ééééééééééééééééééééééééééé…",
        ),
        ("", "New chat"),
    ] {
        let mut m = five_chats();
        m.upsert(named(3, title));
        sixth_for_third(&mut m);
        assert_eq!(m.status, LEFT.replace("Chat 3", said));
    }
}

#[test]
fn only_a_chat_that_comes_makes_a_missing_one_news() {
    let archive = |m: &mut Model| {
        let mut node = named(3, "Chat 3");
        node.content.state = clerse_protocol::ItemState::Archived;
        m.apply(Event::NodeUpdated { node });
    };
    type Goes = fn(&mut Model);
    let goes: [(&str, Goes); 3] = [
        ("closed", |m| leaves(m, 3)),
        ("archived", archive),
        ("on another canvas", |_| {}),
    ];
    for (what, go) in goes {
        let mut m = five_chats();
        go(&mut m);
        m.apply(stand(&[1, 2, 4, 5]));
        assert_eq!(m.status, "", "{what}");
        m.upsert(named(6, "Chat 6"));
        m.apply(stand(&[6, 1, 2, 4, 5]));
        assert_eq!(m.status, "", "{what}, then one came into its place");
        leaves(&mut m, 4);
        m.upsert(named(7, "Chat 7"));
        m.apply(stand(&[7, 6, 1, 2, 5]));
        assert_eq!(m.status, LEFT.replace('3', "4"), "{what}, then one left");
    }
}

#[test]
fn a_chat_that_is_archived_or_deleted_did_not_leave_for_the_next_one() {
    let mut archived = named(3, "Chat 3");
    archived.content.state = clerse_protocol::ItemState::Archived;
    for gone in [
        Event::NodeUpdated { node: archived },
        Event::NodeDeleted { node_id: 3 },
    ] {
        let mut m = five_chats();
        m.apply(gone);
        m.upsert(named(6, "Chat 6"));
        m.apply(stand(&[6, 1, 2, 4, 5]));
        assert_eq!(m.status, "");
        leaves(&mut m, 4);
        m.upsert(named(7, "Chat 7"));
        m.apply(stand(&[7, 6, 1, 2, 5]));
        assert_eq!(m.status, LEFT.replace('3', "4"));
    }
}

#[test]
fn another_workspace_and_the_first_list_of_a_connection_are_no_news() {
    let mut m = five_chats();
    let mut elsewhere = canvas(&[(6, false)]);
    elsewhere.project_id = 2;
    leaves(&mut m, 3);
    m.apply(Event::CanvasChatsUpdated { canvas: elsewhere });
    assert_eq!(m.status, "", "another workspace");
    m.on_disconnected("test");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!(m.projects)));
    m.status.clear();
    m.apply(stand(&[6, 1, 2, 4, 5]));
    assert_eq!(m.status, "", "the first list");
    leaves(&mut m, 4);
    m.apply(stand(&[7, 6, 1, 2, 5]));
    assert_eq!(m.status, LEFT.replace('3', "4"), "the second list");
}

#[test]
fn an_error_stays_and_any_other_line_makes_room_for_a_chat_that_left() {
    let mut m = five_chats();
    m.set_error("it broke".into());
    sixth_for_third(&mut m);
    assert_eq!(m.status, "it broke");
    assert!(m.status_is_error());
    let mut m = five_chats();
    m.status = "message copied".into();
    sixth_for_third(&mut m);
    assert_eq!(m.status, LEFT);
}

#[test]
fn the_line_of_a_chat_that_left_goes_when_it_comes_back() {
    let mut m = five_chats();
    sixth_for_third(&mut m);
    let mut pinned = canvas(&[(6, true), (1, false), (2, false), (4, false), (5, false)]);
    pinned.chats[1].used_at = 9;
    m.apply(Event::CanvasChatsUpdated { canvas: pinned });
    assert_eq!(m.status, LEFT, "a pin and a use change nothing");
    leaves(&mut m, 5);
    m.apply(stand(&[6, 1, 2, 4]));
    assert_eq!(m.status, LEFT, "the user closed another one");
    m.upsert(named(3, "Chat 3"));
    m.apply(stand(&[3, 6, 1, 2, 4]));
    assert_eq!(m.status, "");
}

const BRANCH_LEFT: &str =
    "\"Fix the login\" left the canvas. It is under Closed, behind the chat's name.";

const DOCS_LEFT: &str =
    "\"Write the docs\" left the canvas. It is under Closed, behind the chat's name.";

fn five_chats_with_branches() -> Model {
    let mut m = five_chats();
    m.upsert(node(11, Some(1), Role::Assistant));
    for (id, title) in [(12, "Fix the login"), (14, "Write the docs")] {
        let mut branch = super::super::tests::heads_branch(named(id, title));
        branch.parent_id = Some(11);
        m.upsert(branch);
        m.upsert(node(id + 1, Some(id), Role::Assistant));
    }
    m
}

fn cut_loose(m: &mut Model, id: NodeId, off_canvas: bool) {
    let mut node = m.nodes[m.index_of(id).unwrap()].clone();
    node.parent_id = None;
    node.content.docked = false;
    node.content.detached_from = Some(1);
    node.content.off_canvas = off_canvas;
    m.apply(Event::NodeUpdated { node });
}

#[test]
fn a_branch_that_a_clear_cuts_loose_on_a_full_canvas_is_named_with_its_place() {
    let mut m = five_chats_with_branches();
    cut_loose(&mut m, 12, false);
    m.apply(Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    });
    cut_loose(&mut m, 12, true);
    m.apply(stand(&[1, 2, 3, 4, 5]));
    assert_eq!(m.status, BRANCH_LEFT);
    assert!(m.says_who_left() && !m.status_is_error());
    assert_eq!(closed(&m), [12]);
}

#[test]
fn branches_cut_loose_together_are_counted() {
    let mut m = five_chats_with_branches();
    for id in [12, 14] {
        cut_loose(&mut m, id, true);
    }
    m.apply(stand(&[1, 2, 3, 4, 5]));
    let said = "2 chats left the canvas. They are under Closed, behind the chat's name.";
    assert_eq!(m.status, said);
}

#[test]
fn a_branch_cut_loose_and_the_chat_that_left_for_another_are_counted_together() {
    let mut m = five_chats_with_branches();
    cut_loose(&mut m, 12, false);
    cut_loose(&mut m, 14, true);
    leaves(&mut m, 3);
    m.apply(stand(&[12, 1, 2, 4, 5]));
    let said = "2 chats left the canvas. They are under Closed, behind the chat's name.";
    assert_eq!(m.status, said);
}

#[test]
fn a_branch_that_finds_a_place_is_no_news_and_neither_is_closing_it_later() {
    let mut m = five_chats_with_branches();
    leaves(&mut m, 5);
    m.apply(stand(&[1, 2, 3, 4]));
    cut_loose(&mut m, 12, false);
    m.apply(stand(&[12, 1, 2, 3, 4]));
    assert_eq!(m.status, "");
    leaves(&mut m, 12);
    m.apply(stand(&[1, 2, 3, 4]));
    assert_eq!(m.status, "", "the user closed it");
    cut_loose(&mut m, 14, true);
    m.apply(stand(&[1, 2, 3, 4]));
    assert_eq!(m.status, DOCS_LEFT, "only the one that leaves now");
}

#[test]
fn a_branch_that_no_window_showed_did_not_leave() {
    let mut m = five_chats_with_branches();
    let docked = m.index_of(12).unwrap();
    m.nodes[docked].content.docked = true;
    cut_loose(&mut m, 12, true);
    m.apply(stand(&[1, 2, 3, 4, 5]));
    assert_eq!(m.status, "", "it was minimised");
    cut_loose(&mut m, 14, true);
    m.apply(stand(&[1, 2, 3, 4, 5]));
    assert_eq!(m.status, DOCS_LEFT, "only the one that leaves now");

    let mut m = five_chats_with_branches();
    leaves(&mut m, 1);
    m.apply(stand(&[2, 3, 4, 5]));
    cut_loose(&mut m, 12, false);
    cut_loose(&mut m, 12, true);
    m.apply(stand(&[2, 3, 4, 5]));
    assert_eq!(m.status, "", "its chat was closed");
    m.upsert(named(1, "Chat 1"));
    m.apply(stand(&[1, 2, 3, 4, 5]));
    cut_loose(&mut m, 14, true);
    m.apply(stand(&[1, 2, 3, 4, 5]));
    assert_eq!(m.status, DOCS_LEFT, "only the one that leaves now");
}

#[test]
fn a_branch_cut_loose_before_the_connection_broke_is_no_news_after_it() {
    let mut m = five_chats_with_branches();
    cut_loose(&mut m, 12, true);
    m.on_disconnected("test");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!(m.projects)));
    m.status.clear();
    m.apply(stand(&[1, 2, 3, 4, 5]));
    m.apply(stand(&[1, 2, 3, 4, 5]));
    assert_eq!(m.status, "");
    cut_loose(&mut m, 14, true);
    m.apply(stand(&[1, 2, 3, 4, 5]));
    assert_eq!(m.status, DOCS_LEFT, "only the one that leaves now");
}

#[test]
fn an_error_stays_when_a_branch_leaves() {
    let mut m = five_chats_with_branches();
    m.set_error("it broke".into());
    cut_loose(&mut m, 12, true);
    m.apply(stand(&[1, 2, 3, 4, 5]));
    assert_eq!(m.status, "it broke");
    m.status.clear();
    cut_loose(&mut m, 14, true);
    m.apply(stand(&[1, 2, 3, 4, 5]));
    assert_eq!(m.status, DOCS_LEFT, "only the one that leaves now");
}

const SEVEN_CLOSED: &str = "7 more chats are under Closed, behind the chat's name.";

fn opened(prefs: &std::path::Path, on: NodeId, closed: NodeId) -> Model {
    let mut m = model();
    m.load_prefs(prefs.into());
    let chats: Vec<_> = (1..=on).map(|id| (id, false)).collect();
    m.on_response(
        &Call::CanvasChats { project_id: 1 },
        Ok(json!(canvas(&chats))),
    );
    let nodes: Vec<_> = (1..=on + closed)
        .map(|id| {
            let mut chat = named(id, &format!("Chat {id}"));
            chat.content.off_canvas = id > on;
            chat
        })
        .collect();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.canvas_requests();
    m
}

#[test]
fn the_first_full_canvas_says_once_how_many_chats_are_closed() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("ui-prefs.json");
    let m = opened(&prefs, 5, 7);
    assert_eq!(m.status, SEVEN_CLOSED);
    assert!(!m.status_is_error());
    assert_ne!(opened(&prefs, 5, 7).status, SEVEN_CLOSED, "said before");
}

#[test]
fn one_closed_chat_is_said_as_one() {
    let dir = tempfile::tempdir().unwrap();
    let m = opened(&dir.path().join("ui-prefs.json"), 5, 1);
    let said = "1 more chat is under Closed, behind the chat's name.";
    assert_eq!(m.status, said);
}

#[test]
fn a_canvas_with_room_or_without_closed_chats_leaves_the_line_for_later() {
    for (what, on, closed) in [("room", 4, 7), ("nothing closed", 5, 0)] {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("ui-prefs.json");
        let m = opened(&prefs, on, closed);
        assert!(!m.status.contains("under Closed"), "{what}");
        assert_eq!(opened(&prefs, 5, 7).status, SEVEN_CLOSED, "{what}");
    }
}

#[test]
fn a_chat_that_left_for_another_counts_as_said() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("ui-prefs.json");
    let mut m = five_chats();
    m.load_prefs(prefs.clone());
    sixth_for_third(&mut m);
    assert_eq!(m.status, LEFT);
    assert_ne!(opened(&prefs, 5, 7).status, SEVEN_CLOSED);
}

#[test]
fn a_canvas_that_fills_after_it_was_opened_says_nothing_of_closed_chats() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = opened(&dir.path().join("ui-prefs.json"), 4, 7);
    m.status.clear();
    m.apply(stand(&[1, 2, 3, 4, 5]));
    m.canvas_requests();
    assert_eq!(m.status, "");
}

fn full() -> CanvasChats {
    canvas(&[(1, false), (2, false), (3, false), (4, false), (5, false)])
}

fn switched_away_and_back(m: &mut Model) -> Vec<Node> {
    let nodes = m.nodes.clone();
    m.open_project(2);
    m.open_project(1);
    nodes
}

fn read_full(m: &mut Model, nodes: &[Node]) {
    m.on_response(&Call::CanvasChats { project_id: 1 }, Ok(json!(full())));
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.canvas_requests();
}

#[test]
fn an_error_or_a_refusal_stays_and_the_next_opening_says_the_closed_chats() {
    for refused in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("ui-prefs.json");
        let mut m = opened(&prefs, 4, 7);
        let nodes = switched_away_and_back(&mut m);
        if refused {
            let open = Call::ChatCanvas {
                node_id: 9,
                off_canvas: false,
            };
            m.on_response(&open, Err(RpcError::new(ErrorCode::CanvasFull, FULL)));
        } else {
            m.set_error("disk full".into());
        }
        let line = m.status.clone();
        read_full(&mut m, &nodes);
        assert_eq!(m.status, line);
        assert_eq!(opened(&prefs, 5, 7).status, SEVEN_CLOSED);
    }
}

#[test]
fn the_closed_chats_are_said_when_the_canvas_shows_and_not_behind_the_hub() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("ui-prefs.json");
    let mut m = opened(&prefs, 4, 7);
    let nodes = switched_away_and_back(&mut m);
    m.start_in_menu();
    read_full(&mut m, &nodes);
    assert!(!m.status.contains("under Closed"), "{}", m.status);
    m.view = View::Canvas;
    m.canvas_requests();
    assert_eq!(
        m.status,
        "7 more chats are under Closed, behind the chat's name."
    );
}

#[test]
fn the_sidebar_is_saved_beside_what_was_said() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("ui-prefs.json");
    let mut m = opened(&prefs, 5, 7);
    m.menu.sidebar_collapsed = true;
    m.save_prefs();
    let saved = crate::app::prefs::UiPrefs::load(&prefs);
    assert!(saved.closed_said && saved.sidebar_collapsed);
}

#[test]
fn after_a_reconnect_the_closed_chats_are_counted_from_the_new_nodes() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = opened(&dir.path().join("ui-prefs.json"), 5, 0);
    let mut nodes = m.nodes.clone();
    m.on_disconnected("update");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!(m.projects)));
    m.on_response(&Call::CanvasChats { project_id: 1 }, Ok(json!(full())));
    m.canvas_requests();
    for id in 6..=12 {
        let mut chat = named(id, "sent off");
        chat.content.off_canvas = true;
        nodes.push(chat);
    }
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.canvas_requests();
    assert_eq!(m.status, SEVEN_CLOSED);
}

#[test]
fn a_canvas_read_before_its_nodes_waits_for_them_to_count_the_closed_chats() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = opened(&dir.path().join("ui-prefs.json"), 4, 7);
    let nodes = switched_away_and_back(&mut m);
    m.on_response(&Call::CanvasChats { project_id: 1 }, Ok(json!(full())));
    m.canvas_requests();
    assert_eq!(m.status, "");
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.canvas_requests();
    assert_eq!(m.status, SEVEN_CLOSED);
}

fn stands_in_the_middle(m: &mut Model, middle: NodeId) -> bool {
    let mut list = canvas(&[(1, false), (20, false)]);
    for c in &mut list.chats {
        c.place = Some(u8::from(c.chat_id != middle));
    }
    m.canvas_is(list);
    m.take_sent_to_middle()
}

fn with_set_messages(ids: &[i64]) -> Model {
    let set = |&id: &i64| clerse_protocol::Schedule {
        id,
        node_id: 20,
        project_id: 1,
        text: "later".into(),
        when: clerse_protocol::When::Once { at: 1 },
        zone: None,
        next_at: Some(1),
        missed_at: None,
        created_at: 0,
    };
    let mut m = two_chats();
    m.schedules_are(ids.iter().map(set).collect());
    assert!(!stands_in_the_middle(&mut m, 1));
    m
}

fn waits_in_inbox(m: &mut Model, schedules: &[i64], paused: bool) {
    let held = match paused {
        true => json!({"paused": "stopped"}),
        false => json!({}),
    };
    waits_held_by(m, schedules, &held);
}

fn waits_held_by(m: &mut Model, schedules: &[i64], held: &Value) {
    let message = |id: &i64| {
        json!({
            "id": id + 100, "node_id": 20, "writer": "owner", "state": "waiting",
            "text": "later", "created_at": 0, "schedule_id": id,
        })
    };
    let waiting: Vec<_> = schedules.iter().map(message).collect();
    let inbox = json!({
        "node_id": 20, "project_id": 1, "receives": true, "in_row": 0,
        "paused": held["paused"], "asks_about": held["asks_about"], "waiting": waiting,
    });
    let inbox = serde_json::from_value(inbox).unwrap();
    m.apply(Event::ChatInboxUpdated { inbox });
}

#[test]
fn a_set_message_that_waits_counts_as_his_send_until_it_is_gone_or_held() {
    let waits = || {
        let mut m = with_set_messages(&[7, 8]);
        for id in [7, 8] {
            assert_eq!(m.send_schedule(20, id).len(), 1);
        }
        waits_in_inbox(&mut m, &[7, 8], false);
        m
    };
    let mut m = waits();
    assert!(stands_in_the_middle(&mut m, 20), "its turn starts");

    let mut m = waits();
    waits_in_inbox(&mut m, &[8], false);
    assert!(
        stands_in_the_middle(&mut m, 20),
        "the other one still waits"
    );

    let mut m = waits();
    m.project = Some(2);
    waits_in_inbox(&mut m, &[], false);
    m.project = Some(1);
    assert!(!stands_in_the_middle(&mut m, 20), "both were removed");

    let mut m = waits();
    waits_in_inbox(&mut m, &[7, 8], true);
    assert!(!stands_in_the_middle(&mut m, 20), "they are held back");

    let mut m = waits();
    let asks = json!({"asks_about": {"driver": "claude", "path": "/tmp/a"}});
    waits_held_by(&mut m, &[7, 8], &asks);
    assert!(!stands_in_the_middle(&mut m, 20), "the folder holds them");

    let mut m = waits();
    m.canvas.renumber(20, 21);
    m.canvas.renumber(21, 20);
    assert!(!stands_in_the_middle(&mut m, 20), "the chat was wiped");

    let mut m = waits();
    m.on_closed("test");
    assert!(!stands_in_the_middle(&mut m, 20), "nobody knows any more");
}

#[test]
fn only_his_own_send_that_went_out_brings_a_chat_to_the_middle_for_him() {
    let stand = stands_in_the_middle;
    let no = || Err(RpcError::new(ErrorCode::BadRequest, "no"));
    let writes: [fn(&mut Model) -> Vec<Call>; 2] =
        [|m| m.submit_to(20, "go on"), |m| m.send_schedule(20, 7)];
    for write in writes {
        let mut m = with_set_messages(&[7]);
        assert!(!stand(&mut m, 20), "another window did it");
        stand(&mut m, 1);
        let calls = write(&mut m);
        assert!(!stand(&mut m, 1), "not yet: {calls:?}");
        assert!(stand(&mut m, 20), "{calls:?}");
        stand(&mut m, 1);
        assert!(!stand(&mut m, 20), "once");

        let mut m = with_set_messages(&[7]);
        let calls = write(&mut m);
        let call = calls.last().expect("it goes out");
        m.on_response(call, no());
        assert!(!stand(&mut m, 20), "refused: {call:?}");
    }
}

#[test]
fn a_send_that_waits_for_the_folder_question_counts_once_it_goes_out() {
    let mut m = with_set_messages(&[]);
    let calls = m.submit_to(20, "go on");
    let call = calls.last().expect("it goes out");
    let asks = RpcError::folder_question(clerse_protocol::Driver::Claude, "/tmp/a", "ask");
    m.on_response(call, Err(asks));
    assert!(!stands_in_the_middle(&mut m, 20), "another window did it");
    stands_in_the_middle(&mut m, 1);
    let yes = json!({
        "project_id": 1, "path": "/tmp/a", "answer": "yes",
        "seen": "ab", "files": [], "found": [], "problems": [],
    });
    let sent = m.folder_answered(serde_json::from_value(yes).unwrap());
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(stands_in_the_middle(&mut m, 20), "now his own");
}
