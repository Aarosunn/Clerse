use super::*;
use clerse_protocol::{ChatRepos, ItemState, PermissionMode, Repo, Writer, WrittenBy};

const LIST: Call = Call::RepoList { project_id: 1 };

type Change = fn(&mut Node);

fn repo(path: &str) -> Repo {
    let there = true;
    let path = path.into();
    Repo {
        path,
        there,
        not_linked: None,
    }
}

fn gone(path: &str) -> Repo {
    Repo {
        there: false,
        ..repo(path)
    }
}

fn with(chat_id: NodeId, repos: &[Repo]) -> ChatRepos {
    let repos = repos.to_vec();
    ChatRepos { chat_id, repos }
}

fn changed(chat_id: NodeId, repos: &[Repo]) -> Event {
    let chat = with(chat_id, repos);
    Event::ChatReposUpdated { chat }
}

fn listed(chats: &[ChatRepos]) -> Model {
    let mut m = model();
    assert_eq!(m.on_response(&LIST, Ok(json!(chats))), []);
    m
}

fn add(node_id: NodeId, path: &str) -> Call {
    let path = path.into();
    Call::RepoAdd { node_id, path }
}

fn remove(node_id: NodeId, path: &str) -> Call {
    let path = path.into();
    Call::RepoRemove { node_id, path }
}

fn new_chat(project_id: ProjectId, repos: Option<&[&str]>) -> Call {
    Call::BranchCreate {
        project_id,
        parent_id: None,
        message_id: None,
        options: Default::default(),
        repos: repos.map(|paths| paths.iter().map(|p| (*p).into()).collect()),
    }
}

fn empty_canvases() -> Model {
    let mut m = Model::new("/home/me");
    m.on_connected();
    let blank = Project {
        home: Some("/tmp/b".into()),
        ..project(2, "b")
    };
    m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a"), blank])));
    open(&mut m, 1);
    m
}

fn open(m: &mut Model, project_id: ProjectId) {
    m.open_project(project_id);
    for list in [Call::NodeList { project_id }, Call::RepoList { project_id }] {
        m.on_response(&list, Ok(json!([])));
    }
}

fn draft(id: NodeId) -> Node {
    let mut n = node(id, None, Role::User);
    n.status = NodeStatus::Draft;
    n
}

#[test]
fn the_list_comes_when_a_canvas_opens_and_all_branches_of_a_chat_have_it() {
    let mut m = model();
    assert_eq!(m.repos_of(1), None, "not read yet");
    let mut beside = heads_branch(node(30, None, Role::User));
    beside.content.branch_of = Some(1);
    for n in [node(20, None, Role::User), beside] {
        m.upsert(n);
    }
    let two = [repo("/a"), gone("/b")];
    m.on_response(&LIST, Ok(json!([with(1, &two), with(20, &[])])));
    for at in [1, 2, 3, 4, 30] {
        assert_eq!(m.repos_of(at), Some(&two[..]), "message {at}");
    }
    assert_eq!(m.repos_of(20), Some(&[][..]), "a chat without a repo");
    assert_eq!(m.repos_of(99), None);

    m.apply(changed(1, &[repo("/b")]));
    for at in [1, 4, 30] {
        assert_eq!(m.repos_of(at), Some(&[repo("/b")][..]), "message {at}");
    }
    assert_eq!(m.repos_of(20), Some(&[][..]), "another chat");
}

#[test]
fn a_late_list_of_the_canvas_before_changes_nothing() {
    let mut m = listed(&[with(1, &[repo("/a")])]);
    m.projects.push(project(7, "b"));
    let calls = m.open_project(7);
    assert!(calls.contains(&Call::RepoList { project_id: 7 }));
    let mut n = node(8, None, Role::User);
    n.project_id = 7;
    m.on_response(&Call::NodeList { project_id: 7 }, Ok(json!([n])));
    let of_7 = Call::RepoList { project_id: 7 };
    m.on_response(&of_7, Ok(json!([with(8, &[repo("/c")])])));
    m.on_response(&LIST, Ok(json!([with(1, &[repo("/a")])])));
    assert_eq!(m.repos_of(8), Some(&[repo("/c")][..]));
    m.open_project(1);
    m.on_response(
        &Call::NodeList { project_id: 1 },
        Ok(json!([node(1, None, Role::User)])),
    );
    assert_eq!(m.repos_of(1), None, "read again");
}

#[test]
fn a_repo_is_added_and_removed_by_a_call_and_stands_once_in_any_order() {
    let mut m = listed(&[with(1, &[repo("/a")])]);
    let both = [repo("/a"), repo("/b")];
    assert_eq!(m.add_repo(4, "/b".into()), [add(4, "/b")]);
    assert_eq!(m.repos_of(4), Some(&both[..1]), "the daemon decides");
    m.apply(changed(1, &both));
    assert_eq!(m.repos_of(4), Some(&both[..]));
    m.on_response(&add(4, "/b"), Ok(json!(with(1, &both))));
    assert_eq!(m.repos_of(4), Some(&both[..]), "the event came first");

    assert_eq!(m.remove_repo(1, "/a".into()), [remove(1, "/a")]);
    m.on_response(&remove(1, "/a"), Ok(json!(with(1, &both[1..]))));
    assert_eq!(m.repos_of(1), Some(&both[1..]));
    m.apply(changed(1, &both[1..]));
    assert_eq!(m.repos_of(1), Some(&both[1..]), "the answer came first");
}

#[test]
fn a_refused_change_is_told_and_changes_nothing() {
    let mut m = listed(&[with(1, &[repo("/a")])]);
    for call in [add(1, "/b"), remove(1, "/a")] {
        m.status.clear();
        let why = RpcError::new(ErrorCode::BadRequest, "no folder there");
        assert_eq!(m.on_response(&call, Err(why)), []);
        assert_eq!(m.status, "No folder there");
        assert!(m.status_is_error());
        assert_eq!(m.repos_of(1), Some(&[repo("/a")][..]));
    }
    for call in [LIST, add(1, "/b"), remove(1, "/a")] {
        m.status.clear();
        m.on_response(&call, Ok(json!("no list")));
        assert_eq!(m.status, "Clerse could not read the daemon's answer");
        assert_eq!(m.repos_of(1), Some(&[repo("/a")][..]));
    }
}

#[test]
fn an_error_knows_the_folder_it_names() {
    let mut m = listed(&[with(1, &[repo("/tmp/a/web"), gone("/tmp/b")])]);
    m.projects[0].path = "/tmp/a".into();
    m.projects[0].home = Some("/tmp/home".into());
    for (names, folder) in [
        ("/tmp/a", Some("/tmp/a")),
        ("/tmp/home", Some("/tmp/home")),
        ("/tmp/a/web", Some("/tmp/a/web")),
        ("/tmp/b", Some("/tmp/b")),
        ("/tmp/other", None),
    ] {
        m.set_error(format!("The folder {names} is not there"));
        assert_eq!(m.folder_in_status(), folder, "{names}");
    }

    let mut m = empty_canvases();
    m.pick_repo("/tmp/picked".into());
    m.set_error("The folder /tmp/picked is not there".into());
    assert_eq!(m.folder_in_status(), Some("/tmp/picked"));
}

#[test]
fn the_list_is_asked_for_again_for_a_chat_and_after_a_lost_connection() {
    let mut m = listed(&[with(1, &[repo("/a")])]);
    assert_eq!(m.repos_request(4), Some(LIST));
    assert_eq!(m.repos_request(99), None, "no such message");
    m.on_disconnected("test");
    assert_eq!(m.repos_request(4), None);
    for calls in [m.add_repo(1, "/b".into()), m.remove_repo(1, "/a".into())] {
        assert_eq!(calls, []);
        assert_eq!(m.status, "not connected");
    }
    m.on_connected();
    let calls = m.on_response(&Call::ProjectList {}, Ok(json!(m.projects)));
    assert_eq!(calls.iter().filter(|c| **c == LIST).count(), 1);
    m.on_response(&LIST, Ok(json!([with(1, &[gone("/c")])])));
    assert_eq!(m.repos_of(1), Some(&[gone("/c")][..]));
}

#[test]
fn a_chat_the_list_does_not_have_yet_is_asked_for() {
    let mut m = listed(&[with(1, &[repo("/a")])]);
    let mut asks = |event| {
        m.apply(event);
        std::mem::take(&mut m.view_calls)
    };
    let made = |node| Event::NodeCreated { node };
    let mut again = node(21, None, Role::User);
    again.content.resend_of = Some(1);
    assert_eq!(asks(made(again)), [], "a retry of the first message");
    assert_eq!(asks(made(node(22, Some(2), Role::User))), []);
    let mut beside = heads_branch(node(23, None, Role::User));
    beside.content.branch_of = Some(1);
    assert_eq!(asks(made(beside.clone())), [], "a branch");
    beside.content.detached_from = Some(1);
    let cut_loose = Event::NodeUpdated { node: beside };
    assert_eq!(asks(cut_loose), [LIST], "it has a copy of its own");
    assert_eq!(asks(made(draft(24))), [LIST], "a new chat");
    let sent = node(24, None, Role::User);
    assert_eq!(asks(Event::NodeUpdated { node: sent }), []);
    let mut m = model();
    m.apply(made(draft(24)));
    assert_eq!(m.view_calls, [], "the list on its way has it");
}

#[test]
fn a_pick_in_the_empty_box_goes_along_with_the_new_chat_and_not_before() {
    let mut m = empty_canvases();
    assert_eq!(m.first_repos(), Some(vec![repo("/tmp/a")]));
    m.pick_repo("/b".into());
    m.pick_repo("/b".into());
    assert_eq!(m.first_repos(), Some(vec![repo("/tmp/a"), repo("/b")]));
    m.unpick_repo("/tmp/a");
    m.pick_repo("/c".into());
    let picked = Some(vec![repo("/b"), repo("/c")]);
    assert_eq!(m.first_repos(), picked);
    assert_eq!(std::mem::take(&mut m.view_calls), [], "nothing is sent");

    open(&mut m, 2);
    assert_eq!(m.first_repos(), Some(vec![]), "another canvas, a blank one");
    assert_eq!(m.submit("there"), [new_chat(2, None)]);
    open(&mut m, 1);
    m.pick_repo("/d".into());
    m.unpick_repo("/d");
    let mut there = draft(8);
    there.project_id = 2;
    m.on_response(&new_chat(2, None), Ok(json!(there)));
    assert_eq!(m.first_repos(), picked, "kept for its own canvas");

    let create = new_chat(1, Some(&["/b", "/c"]));
    assert_eq!(m.submit("hi"), std::slice::from_ref(&create));
    m.pick_repo("/d".into());
    m.unpick_repo("/b");
    let why = "a new chat is on its way: change its folders when it is there";
    assert_eq!(m.status, why);
    assert_eq!(m.first_repos(), picked, "the chat is on its way with these");
    m.on_response(&create, Err(rpc(ErrorCode::BadRequest)));
    assert_eq!(m.first_repos(), picked, "it was refused");
    m.unpick_repo("/b");
    m.unpick_repo("/c");
    let none = new_chat(1, Some(&[]));
    assert_eq!(
        m.submit("hi"),
        std::slice::from_ref(&none),
        "none is a pick too"
    );
    m.on_response(&none, Ok(json!(draft(5))));
    m.apply(Event::NodeDeleted { node_id: 5 });
    assert_eq!(m.first_repos(), Some(vec![repo("/tmp/a")]), "used up");
}

#[test]
fn every_way_to_a_new_chat_takes_the_pick_while_the_box_is_there() {
    let ways: [fn(&mut Model) -> Vec<Call>; 3] =
        [|m| m.submit("hi"), Model::new_root_chat, Model::branch];
    for way in ways {
        let mut m = empty_canvases();
        assert_eq!(way(&mut m), [new_chat(1, None)], "nobody picked");
        let mut m = empty_canvases();
        m.pick_repo("/b".into());
        assert_eq!(way(&mut m), [new_chat(1, Some(&["/tmp/a", "/b"]))]);
        m.unpick_repo("/b");
        let on_its_way = Some(vec![repo("/tmp/a"), repo("/b")]);
        assert_eq!(m.first_repos(), on_its_way);

        let mut m = empty_canvases();
        m.pick_repo("/b".into());
        m.upsert(node(9, None, Role::User));
        assert_eq!(way(&mut m), [new_chat(1, None)], "the box is gone");
    }
    let mut m = empty_canvases();
    m.pick_repo("/b".into());
    m.upsert(node(9, None, Role::User));
    m.upsert(node(10, Some(9), Role::Assistant));
    m.select(Some(10));
    let calls = m.branch();
    let branch = matches!(
        calls[..],
        [Call::BranchCreate {
            parent_id: Some(10),
            repos: None,
            ..
        }]
    );
    assert!(branch, "{calls:?}");
}

#[test]
fn without_a_pick_the_box_shows_what_the_daemon_would_take() {
    let turn = |id: NodeId, change: Change| {
        let mut message = node(id, None, Role::User);
        message.content.permission_mode = Some(PermissionMode::Auto);
        change(&mut message);
        [message, node(id + 1, Some(id), Role::Assistant)]
    };
    let first = |later: Option<[Node; 2]>| {
        let mut m = empty_canvases();
        for n in turn(10, |_| {})
            .into_iter()
            .chain(later.into_iter().flatten())
        {
            m.upsert(n);
        }
        let lists = [with(10, &[gone("/a")]), with(20, &[repo("/b"), repo("/c")])];
        m.on_response(&LIST, Ok(json!(lists)));
        m.first_repos()
    };
    let (one, other) = (vec![gone("/a")], vec![repo("/b"), repo("/c")]);
    assert_eq!(first(None), Some(one.clone()));
    assert_eq!(first(Some(turn(20, |_| {}))), Some(other), "sent in last");
    let do_not_count: [(&str, Change); 7] = [
        ("closed", |n| n.content.off_canvas = true),
        ("archived", |n| n.content.state = ItemState::Archived),
        ("woken", |n| n.content.woken = true),
        ("a shell's end", |n| n.content.shell_id = Some(1)),
        ("written by a chat", |n| {
            n.content.written_by = Some(WrittenBy {
                writer: Writer::Chat,
                chat: Some(10),
                reply: None,
            });
        }),
        ("typed in a terminal", |n| n.content.permission_mode = None),
        ("a branch, not a chat", |n| {
            n.content.branch_head = true;
            n.content.branch_of = Some(10);
        }),
    ];
    for (why, change) in do_not_count {
        assert_eq!(first(Some(turn(20, change))), Some(one.clone()), "{why}");
    }
    let mut in_the_older = turn(30, |_| {});
    in_the_older[0].parent_id = Some(11);
    let newer_chat = turn(20, |_| {});
    let mut m = empty_canvases();
    for n in [turn(10, |_| {}), newer_chat, in_the_older].concat() {
        m.upsert(n);
    }
    m.on_response(&LIST, Ok(json!([with(10, &one), with(20, &[])])));
    assert_eq!(m.first_repos(), Some(one.clone()), "a newer chat");
    let mut unanswered = turn(20, |_| {});
    unanswered[1].parent_id = Some(10);
    assert_eq!(first(Some(unanswered)), Some(one), "no reply yet");
}

#[test]
fn the_folder_of_the_project_is_gone_when_a_closed_chat_says_so() {
    let mut m = empty_canvases();
    let mut closed = node(10, None, Role::User);
    closed.content.off_canvas = true;
    m.upsert(closed);
    m.on_response(&LIST, Ok(json!([with(10, &[gone("/tmp/a")])])));
    assert_eq!(m.first_repos(), Some(vec![gone("/tmp/a")]));
}

#[test]
fn while_a_repo_is_gone_no_way_starts_a_turn_and_no_words_are_lost() {
    let mut m = listed(&[with(1, &[gone("/a"), repo("/b")])]);
    m.select(Some(2));
    m.attach(att("a.txt"));
    assert_eq!(m.submit("go"), [LIST], "it is looked up again");
    assert_eq!((m.prompt.text.as_str(), m.attachments.len()), ("go", 1));
    m.prompt.set("");
    let refused = |m: &mut Model, calls: Vec<Call>| {
        let [LIST, turn] = &calls[..] else {
            panic!("{calls:?}");
        };
        let why = RpcError::repo_missing("/a", "the folder /a is not there");
        assert_eq!(m.on_response(turn, Err(why)), [], "the daemon stops it");
        assert!(m.lacks_a_repo(Some(2)));
    };
    let queued = m.submit_to(2, "queued");
    refused(&mut m, queued);
    assert_eq!(m.returned, [(2, "queued".into())]);
    m.returned.clear();
    let retry = m.retry(3);
    refused(&mut m, retry);
    let edited = m.resend_edited(3, "edited");
    refused(&mut m, edited);
    assert_eq!((m.prompt.text.as_str(), m.resend), ("edited", Some(3)));

    m.apply(changed(1, &[repo("/b")]));
    assert!(matches!(m.retry(3)[..], [Call::TurnResend { .. }]));
}

#[test]
fn a_first_message_waits_for_a_repo_that_is_gone() {
    let mut m = empty_canvases();
    let mut closed = node(10, None, Role::User);
    closed.content.off_canvas = true;
    m.upsert(closed);
    m.on_response(&LIST, Ok(json!([with(10, &[gone("/tmp/a")])])));
    m.pick_repo("/b".into());
    assert_eq!(m.first_repos(), Some(vec![gone("/tmp/a"), repo("/b")]));
    assert_eq!(m.submit("go"), [LIST]);
    assert_eq!(m.prompt.text, "go");
    m.on_response(&LIST, Ok(json!([with(10, &[repo("/tmp/a")])])));
    assert_eq!(m.submit("go"), [new_chat(1, Some(&["/tmp/a", "/b"]))]);
}

#[test]
fn a_repo_found_gone_before_the_list_is_there_is_looked_up() {
    let mut m = model();
    let send = m.submit_to(2, "go").remove(0);
    let why = || RpcError::repo_missing("/a", "the folder /a is not there");
    assert_eq!(m.on_response(&send, Err(why())), [LIST]);
    assert_eq!((m.returned.len(), m.status.as_str()), (1, ""));

    let mut m = listed(&[with(1, &[repo("/b")])]);
    let send = m.submit_to(2, "go").remove(0);
    assert_eq!(m.on_response(&send, Err(why())), []);
    assert_eq!(m.status, "The folder /a is not there", "none of its repos");
    assert!(m.status_is_error());
}

#[test]
fn a_note_on_its_way_does_not_block_picking_a_folder() {
    let mut m = empty_canvases();
    let note = Call::ViewCreate {
        project_id: 1,
        node_id: None,
        linked_id: None,
        state: Default::default(),
        item: clerse_protocol::ViewItem {
            kind: clerse_protocol::ViewKind::Note,
            title: "note".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
    };
    m.go_to_new(note, String::new());
    m.pick_repo("/b".into());
    assert_eq!(m.first_repos(), Some(vec![repo("/tmp/a"), repo("/b")]));
    assert_eq!(m.status, "");

    m.unpick_repo("/tmp/a");
    assert_eq!(m.first_repos(), Some(vec![repo("/b")]));
    assert_eq!(m.status, "");

    open(&mut m, 2);
    m.new_root_chat();
    open(&mut m, 1);
    m.pick_repo("/c".into());
    assert_eq!(m.first_repos(), Some(vec![repo("/b"), repo("/c")]));
    assert_eq!(m.status, "");

    let why = "a new chat is on its way: change its folders when it is there";
    m.new_root_chat();
    m.pick_repo("/d".into());
    assert_eq!(m.status, why);
    assert_eq!(m.first_repos(), Some(vec![repo("/b"), repo("/c")]));

    let mut m = empty_canvases();
    m.submit("hi");
    m.pick_repo("/d".into());
    assert_eq!(m.status, why);
    assert_eq!(m.first_repos(), Some(vec![repo("/tmp/a")]));
}

#[test]
fn what_asks_again_or_answers_goes_at_the_first_click_when_the_repo_is_back() {
    let resend = |prompt: Option<&str>| Call::TurnResend {
        node_id: 3,
        prompt: prompt.map(str::to_owned),
        options: Default::default(),
    };
    let sends = Call::TurnSend {
        node_id: 2,
        prompt: "an answer".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    type Click = fn(&mut Model) -> Vec<Call>;
    let clicks: [(Click, Call, &str); 3] = [
        (|m| m.retry(3), resend(None), ""),
        (
            |m| m.resend_edited(3, "edited"),
            resend(Some("edited")),
            "edited",
        ),
        (|m| m.submit_to(2, "an answer"), sends, "an answer"),
    ];
    for (click, call, words) in clicks {
        let mut m = listed(&[with(1, &[gone("/a"), repo("/b")])]);
        m.select(Some(2));
        assert_eq!(click(&mut m), [LIST, call.clone()]);

        let still = RpcError::repo_missing("/a", "the folder /a is not there");
        assert_eq!(m.on_response(&call, Err(still)), []);
        let back = m.returned.iter().map(|(_, message)| message.text.as_str());
        assert_eq!(back.collect::<String>() + &m.prompt.text, words);
        assert_eq!(m.status, "", "the box says what is missing");
    }
}
