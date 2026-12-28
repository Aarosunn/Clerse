use super::super::tests::{model, node};
use super::*;
use serde_json::json;

fn canvas(chats: &[(NodeId, bool)]) -> CanvasChats {
    let chat = |&(chat_id, pinned): &(NodeId, bool)| clerse_protocol::CanvasChat {
        chat_id,
        folder_id: 1,
        pinned,
        used_at: 0,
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
    assert_eq!(m.canvas_requests(), [chats.clone(), show(1)]);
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
    m.on_response(&Call::ProjectList {}, Ok(json!(m.projects)));
    assert_eq!(m.canvas_requests(), [chats, show(20)], "a new connection");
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
