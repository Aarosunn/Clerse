use super::*;
use clerse_protocol::Node;

fn message(id: NodeId, parent: Option<NodeId>, ran_with: Option<&[&str]>) -> Node {
    let mut n = said(id, parent, Role::User, "go");
    n.content.repos = ran_with.map(|paths| paths.iter().map(ToString::to_string).collect());
    n
}

fn reply(id: NodeId, parent: NodeId) -> Node {
    said(id, Some(parent), Role::Assistant, "done")
}

/// Each row by its place: `message`, `reply`, or the words of a line.
fn shows(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId, rows: &[&str]) {
    draw(cx);
    let items = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
        match &w.body {
            Body::Thread { items, .. } => items.len(),
            _ => panic!("a chat"),
        }
    });
    for (i, row) in rows.iter().enumerate() {
        let drawn = match *row {
            "message" => format!("msg-{win}-{i}"),
            "reply" => format!("reply-{win}-{i}"),
            line => format!("repos-{win}-{i}: {line}"),
        };
        assert!(drawn_now(cx, &drawn), "{drawn} of {rows:?}");
    }
    assert_eq!(items, rows.len(), "nothing beside {rows:?}");
}

fn drawn_now(cx: &mut VisualTestContext, selector: &str) -> bool {
    cx.debug_bounds(sel(selector.into())).is_some()
}

fn comes(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: Node) {
    let event = Event::NodeCreated { node };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
}

#[gpui::test]
fn a_change_of_the_repos_stands_above_the_message_that_ran_with_it(cx: &mut TestAppContext) {
    let first = vec![message(1, None, Some(&["/w/api"])), reply(2, 1)];
    let (wb, cx) = canvas(first, vec![chat(&["/w/api"])], cx);
    shows(&wb, cx, 1, &["message", "reply"]);

    hears(&wb, cx, &["/w/api", "/w/web", "/w/docs"]);
    let added = ["message", "reply", "Added web and docs"];
    shows(&wb, cx, 1, &added);
    let with_both = Some(&["/w/api", "/w/web", "/w/docs"][..]);
    comes(&wb, cx, message(3, Some(2), with_both));
    let sent = [&added[..], &["message"]].concat();
    shows(&wb, cx, 1, &sent);
    comes(&wb, cx, reply(4, 3));

    hears(&wb, cx, &["/w/web", "/w/docs", "/w/new"]);
    let both = ["Added new", "Removed api"];
    let all = [&sent[..], &["reply"], &both].concat();
    shows(&wb, cx, 1, &all);
    let now = Some(&["/w/web", "/w/docs", "/w/new"][..]);
    comes(&wb, cx, message(5, Some(4), now));
    shows(&wb, cx, 1, &[&all[..], &["message"]].concat());
}

#[gpui::test]
fn three_repos_are_told_in_one_line_and_two_of_one_name_apart(cx: &mut TestAppContext) {
    let first = vec![message(1, None, Some(&["/w/api"])), reply(2, 1)];
    let (wb, cx) = canvas(first, vec![chat(&["/w/api"])], cx);
    hears(&wb, cx, &["/w/api", "/w/a", "/w/b", "/w/c"]);
    shows(&wb, cx, 1, &["message", "reply", "Added a, b and c"]);
    hears(&wb, cx, &["/x/api"]);
    let lines = ["Added x/api", "Removed w/api"];
    shows(&wb, cx, 1, &["message", "reply", lines[0], lines[1]]);
}

#[gpui::test]
fn a_branch_tells_what_changed_since_the_message_above_it(cx: &mut TestAppContext) {
    let nodes = vec![
        message(1, None, Some(&["/w/api"])),
        reply(2, 1),
        message(3, Some(2), Some(&["/w/api", "/w/docs"])),
        reply(4, 3),
        heads_branch(message(7, Some(2), Some(&["/w/web"]))),
        reply(8, 7),
    ];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api"])], cx);
    hears(&wb, cx, &["/w/web"]);
    wb.update_in(cx, |t, w, cx| t.fold(Some(1), w, cx));
    opened(cx);
    let own = ["Added web", "Removed api", "message", "reply"];
    shows(&wb, cx, 7, &own);
    wb.update_in(cx, |t, w, cx| t.fold(Some(1), w, cx));
    opened(cx);
    let main = ["message", "reply", "Added docs", "message", "reply"];
    let now = ["Added web", "Removed api and docs"];
    shows(&wb, cx, 1, &[&main[..], &now].concat());
}

#[gpui::test]
fn an_add_taken_back_before_a_message_leaves_nothing(cx: &mut TestAppContext) {
    let first = vec![message(1, None, Some(&["/w/api"])), reply(2, 1)];
    let (wb, cx) = canvas(first, vec![chat(&["/w/api"])], cx);
    hears(&wb, cx, &["/w/api", "/w/web"]);
    shows(&wb, cx, 1, &["message", "reply", "Added web"]);
    hears(&wb, cx, &["/w/api"]);
    shows(&wb, cx, 1, &["message", "reply"]);
    comes(&wb, cx, message(3, Some(2), Some(&["/w/api"])));
    shows(&wb, cx, 1, &["message", "reply", "message"]);
}

#[gpui::test]
fn a_chat_from_before_has_a_line_only_where_its_repos_change(cx: &mut TestAppContext) {
    let old = vec![
        message(1, None, None),
        reply(2, 1),
        message(3, Some(2), None),
        reply(4, 3),
    ];
    let rows = ["message", "reply", "message", "reply"];
    let (wb, cx) = canvas(old, vec![chat(&["/w"])], cx);
    shows(&wb, cx, 1, &rows);
    comes(&wb, cx, message(5, Some(4), Some(&["/w"])));
    comes(&wb, cx, reply(6, 5));
    let rows = [&rows[..], &["message", "reply"]].concat();
    shows(&wb, cx, 1, &rows);
    hears(&wb, cx, &["/w", "/x/web"]);
    let rows = [&rows[..], &["Added web"]].concat();
    shows(&wb, cx, 1, &rows);
    comes(&wb, cx, message(7, Some(6), Some(&["/w", "/x/web"])));
    shows(&wb, cx, 1, &[&rows[..], &["message"]].concat());
}

#[gpui::test]
fn no_line_before_the_first_message_nor_across_a_clear(cx: &mut TestAppContext) {
    let mut draft = node(1, None, Role::User);
    draft.status = clerse_protocol::NodeStatus::Draft;
    let (wb, cx) = canvas(vec![draft], vec![chat(&["/w/api"])], cx);
    hears(&wb, cx, &["/w/web"]);
    shows(&wb, cx, 1, &[]);
    let first = message(1, None, Some(&["/w/web"]));
    let event = Event::NodeUpdated { node: first };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    comes(&wb, cx, reply(2, 1));
    shows(&wb, cx, 1, &["message", "reply"]);

    let cleared = Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(cleared)));
    advance_chats(cx, 1.);
    hears(&wb, cx, &["/w/api"]);
    shows(&wb, cx, 1, &[]);
    let mut after = message(3, Some(2), Some(&["/w/api"]));
    after.content.session_epoch = 1;
    comes(&wb, cx, after);
    shows(&wb, cx, 1, &["message"]);
}

#[gpui::test]
fn a_line_under_a_running_reply_keeps_what_is_read_in_place(cx: &mut TestAppContext) {
    let mut runs = reply(2, 1);
    runs.status = clerse_protocol::NodeStatus::Streaming;
    runs.content.text = "word\n\n".repeat(60);
    let first = message(1, None, Some(&["/w/api"]));
    let (wb, cx) = canvas(vec![first, runs], vec![chat(&["/w/api"])], cx);
    let place = |cx: &mut VisualTestContext| {
        draw(cx);
        let t = wb.read_with(cx, |t, _| t.windows[&1].clone());
        t.read_with(cx, |t, _| (t.follow_tail, t.scroll.offset().y))
    };
    let line = "repos-1-2: Added web";
    hears(&wb, cx, &["/w/api", "/w/web"]);
    assert!(place(cx).0, "it goes on following");
    let at = |cx: &mut VisualTestContext| f32::from(cx.debug_bounds(line).expect(line).top());
    let stood = at(cx);
    let more = Event::AssistantDelta {
        node_id: 2,
        text: "more\n\n".repeat(9),
        offset: None,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(more)));
    advance_chats(cx, 2.);
    assert!((at(cx) - stood).abs() < 1., "the reply grows above it");

    hears(&wb, cx, &["/w/api"]);
    let view = wb.read_with(cx, |t, _| t.windows[&1].clone());
    view.update(cx, |t, _| {
        t.follow_tail = false;
        t.scroll.set_offset(point(px(0.), px(-300.)));
    });
    let reads = place(cx);
    assert_eq!(reads, (false, px(-300.)));
    hears(&wb, cx, &["/w/api", "/w/web"]);
    assert_eq!(place(cx), reads);
}

#[gpui::test]
fn a_message_typed_in_the_terminal_does_not_look_like_a_change(cx: &mut TestAppContext) {
    let nodes = vec![
        message(1, None, Some(&["/w/api"])),
        reply(2, 1),
        message(3, Some(2), None),
        reply(4, 3),
    ];
    let rows = ["message", "reply", "message", "reply"];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api"])], cx);
    shows(&wb, cx, 1, &rows);
    comes(&wb, cx, message(5, Some(4), Some(&["/w/api", "/w/web"])));
    hears(&wb, cx, &["/w/api", "/w/web"]);
    shows(&wb, cx, 1, &[&rows[..], &["Added web", "message"]].concat());
}

fn order(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!("a chat");
        };
        let name = |it: &Item| match it {
            Item::User { .. } => "message".into(),
            Item::Assistant { .. } => "reply".into(),
            Item::Tool(_) => "call".into(),
            Item::Permission(p) => format!("card {}", p.request_id),
            Item::Folder { .. } => "folder card".into(),
            Item::Repos { words, .. } => words.clone(),
            other => panic!("{other:?}"),
        };
        items.iter().map(name).collect()
    })
}

fn runs_a_call(id: NodeId, parent: NodeId) -> Node {
    let mut n = reply(id, parent);
    n.status = clerse_protocol::NodeStatus::Streaming;
    n.content.tools = vec![clerse_protocol::ToolCall {
        id: "t1".into(),
        name: "Bash".into(),
        kind: crate::fixtures::kind_of("Bash"),
        input: json!({"command": "ls"}),
        ..Default::default()
    }];
    n
}

fn answered(id: &str) -> Incoming {
    Incoming::msg(ServerMsg::event(Event::PermissionResolved {
        request_id: id.into(),
        node_id: Some(2),
        allowed: true,
        reason: String::new(),
        tool_use_id: None,
        agent_id: None,
        outcome: None,
        resolved_at: None,
        message: None,
    }))
}

fn asks_about_its_settings(wb: &Entity<Workbench>, cx: &mut VisualTestContext, path: &str) {
    let get = Call::FolderGet {
        project_id: 1,
        path: Some(path.into()),
        driver: clerse_protocol::Driver::Claude,
    };
    let record = json!({"project_id": 1, "seen": "ab", "files": [".mcp.json"], "found": [],
        "problems": []});
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&get, Ok(record));
        });
    });
}

#[gpui::test]
fn no_line_comes_between_a_call_and_the_cards_that_ask_about_it(cx: &mut TestAppContext) {
    let nodes = vec![message(1, None, Some(&["/w/api"])), runs_a_call(2, 1)];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api"])], cx);
    let reply = ["message", "reply", "call"];
    let changes = ["Added web", "Removed api"];

    incoming(&wb, cx, request("r1", 1));
    hears(&wb, cx, &["/w/web"]);
    assert_eq!(
        order(&wb, cx),
        [&reply[..], &["card r1"], &changes].concat()
    );
    incoming(&wb, cx, request("r2", 1));
    let cards = ["card r1", "card r2"];
    assert_eq!(order(&wb, cx), [&reply[..], &cards, &changes].concat());
    incoming(&wb, cx, answered("r1"));
    incoming(&wb, cx, answered("r2"));
    assert_eq!(order(&wb, cx), [&reply[..], &changes].concat());
}

#[gpui::test]
fn the_question_about_an_added_repo_stands_below_its_line(cx: &mut TestAppContext) {
    let nodes = vec![message(1, None, Some(&["/w/api"])), reply(2, 1)];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api"])], cx);
    let add = Call::RepoAdd {
        node_id: 1,
        path: "/w/web".into(),
    };
    let both = json!(chat(&["/w/api", "/w/web"]));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&add, Ok(both));
        });
    });
    asks_about_its_settings(&wb, cx, "/w/web");
    let added = ["Added web", "folder card"];
    assert_eq!(order(&wb, cx), [&["message", "reply"][..], &added].concat());
    incoming(&wb, cx, request("r1", 1));
    let asked = ["message", "reply", "card r1"];
    assert_eq!(order(&wb, cx), [&asked[..], &added].concat());
}

#[gpui::test]
fn a_line_stands_below_the_folder_question_of_an_agent(cx: &mut TestAppContext) {
    let nodes = vec![message(1, None, Some(&["/w/api"])), reply(2, 1)];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api"])], cx);
    let mut waits = super::super::side::agent(1, 2, "Count");
    waits.asks_folder = true;
    let runs = Event::AgentUpdated { agent: waits };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(runs)));
    draw(cx);
    asks_about_its_settings(&wb, cx, "/w");
    hears(&wb, cx, &["/w/api", "/w/web"]);
    let rows = ["message", "reply", "folder card", "Added web"];
    assert_eq!(order(&wb, cx), rows);
}

#[gpui::test]
fn a_branch_not_sent_yet_stands_below_the_card_and_the_line(cx: &mut TestAppContext) {
    let draft = |on: Option<NodeId>| {
        let mut n = heads_branch(node(7, Some(2), Role::User));
        n.status = clerse_protocol::NodeStatus::Draft;
        n.content.docked = true;
        n.content.branch_of = on;
        n
    };
    let first = [message(1, None, Some(&["/w/api"])), runs_a_call(2, 1)];
    let second = [message(3, Some(2), Some(&["/w/api"])), reply(4, 3)];
    let empty = [&first[..], &[draft(None)]].concat();
    let instead = [&first[..], &second, &[draft(Some(3))]].concat();
    let rows = ["message", "reply", "call", "card r1", "Added web"];
    for (nodes, on, below) in [(empty, 1, &[][..]), (instead, 3, &["message"])] {
        let (wb, cx) = canvas(nodes, vec![chat(&["/w/api"])], cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.ui.dock_pick.insert(on, 7);
            l.dirty = true;
        });
        incoming(&wb, cx, request("r1", 1));
        hears(&wb, cx, &["/w/api", "/w/web"]);
        assert_eq!(order(&wb, cx), [&rows[..], below].concat(), "on {on}");
    }
}
