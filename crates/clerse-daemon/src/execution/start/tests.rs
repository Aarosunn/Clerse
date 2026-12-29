use super::*;
use crate::data::store::Starts;
use crate::drivers::Origin;
use crate::features::attachments::new_attachment;
use clerse_protocol::{Driver, ErrorCode, NodeContent, SavedPrompt};
use serde_json::Value;
use std::path::Path;

fn chat() -> (tempfile::TempDir, Arc<App>, [NodeId; 4]) {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let project = store.add_project("/tmp/turns", "demo").unwrap().id;
    let mut parent = None;
    let nodes = [Role::User, Role::Assistant, Role::User, Role::Assistant].map(|role| {
        let content = NodeContent {
            text: "hi".into(),
            ..Default::default()
        };
        let n = store.insert_node(project, parent, role, NodeStatus::Done, content);
        parent = Some(n.unwrap().id);
        parent.unwrap()
    });
    (dir, App::for_test(store), nodes)
}

#[tokio::test]
async fn a_reply_that_ended_just_before_the_claim_is_not_being_written() {
    let (_dir, app, nodes) = chat();
    let mut reply = app.store.get_node(nodes[3]).unwrap().unwrap();
    reply.status = NodeStatus::Streaming;
    app.store.save_node(&reply).unwrap();
    let asked = Request {
        node_id: reply.id,
        words: Words::Send("go on".into()),
        new_window: None,
        shell: None,
        options: TurnOptions::default(),
        attachments: vec![],
        send_id: None,
        goes_on: false,
    };
    let send = |ends: Option<&Node>| {
        let (mut place, wrong) = find(&app, &asked).unwrap();
        if let Some(reply) = ends {
            app.store.save_node(reply).unwrap();
        }
        let (_slot, epoch) = claim(&app, &mut place, wrong).unwrap();
        plan(&app, &place, epoch, &asked).map(|_| ())
    };
    assert_eq!(send(None).unwrap_err().code, ErrorCode::Busy);
    reply.status = NodeStatus::Done;
    send(Some(&reply)).unwrap();
}

fn plan(app: &App, place: &Place, epoch: u32, asked: &Request) -> Result<Plan, RpcError> {
    let folders = Folders::of(app, &place.project, None);
    super::plan(app, place, epoch, asked, folders)
}

fn send_from(node_id: NodeId) -> Request {
    Request {
        node_id,
        words: Words::Send("mine".into()),
        new_window: None,
        shell: None,
        options: TurnOptions::default(),
        attachments: vec![],
        send_id: None,
        goes_on: false,
    }
}

#[tokio::test]
async fn a_link_that_hangs_refuses_no_message() {
    let (dir, app, nodes) = chat();
    let repo = dir.path().canonicalize().unwrap();
    let repo = repo.to_str().unwrap();
    let project = app.store.list_projects().unwrap()[0].id;
    let linked = Some(clerse_protocol::RulesGo::Linked);
    let home = app
        .store
        .update_project(project, None, None, linked, Some("/c/x"));
    home.unwrap().unwrap();
    app.store.add_repo(nodes[3], repo).unwrap();
    let _hangs = crate::features::folder::tests::hang(&app.links, repo.as_ref());
    begin_turn(&app, send_from(nodes[3])).unwrap();
    let why = links::of(&app, project).unwrap()[repo].clone().unwrap();
    assert!(why.contains("did not answer in time"), "{why}");
}

#[tokio::test]
async fn nothing_starts_past_a_limit_that_cannot_be_read() {
    let (_dir, app, nodes) = chat();
    let send = || {
        let asked = send_from(nodes[3]);
        let (mut place, wrong) = find(&app, &asked)?;
        claim(&app, &mut place, wrong).map(|_| ())
    };
    let why = |e: RpcError, key: &str| {
        assert_eq!(e.code, ErrorCode::Internal);
        assert!(e.message.contains(key), "{}", e.message);
    };
    let keys = ["max_concurrent_turns", "max_agents"];
    let set = |value: Value| {
        for key in keys {
            app.store.set_setting("global", key, &value).unwrap();
        }
    };
    set("none".into());
    why(send().unwrap_err(), keys[0]);
    why(max_agents(&app).unwrap_err(), keys[1]);
    set(0.into());
    app.store.hide_table("settings", true);
    why(max_turns(&app).unwrap_err(), keys[0]);
    why(max_agents(&app).unwrap_err(), keys[1]);
    app.store.hide_table("settings", false);
    assert_eq!(max_agents(&app).unwrap(), 0);
    set(Value::Null);
    send().unwrap();
    assert_eq!(max_agents(&app).unwrap() as u64, MAX_AGENTS);
}

#[tokio::test]
async fn a_message_names_the_repos_its_cli_gets_though_the_list_changed_meanwhile() {
    let (_dir, app, [chat, .., last]) = chat();
    let repos = tempfile::tempdir().unwrap();
    let [a, b] = ["a", "b"].map(|name| {
        let repo = repos.path().canonicalize().unwrap().join(name);
        std::fs::create_dir(&repo).unwrap();
        repo.to_str().unwrap().to_owned()
    });
    app.store.add_repo(chat, &a).unwrap();
    let asked = send_from(last);
    let (mut place, wrong) = find(&app, &asked).unwrap();
    let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
    let folders = Folders::now(&app, &place.project, last).unwrap();
    let mut plan = super::plan(&app, &place, epoch, &asked, folders).unwrap();
    app.store.add_repo(chat, &b).unwrap();
    app.store.remove_repo(chat, &a).unwrap();
    let stored = store_planned(&app, &mut place, &mut plan, asked, &slot).unwrap();
    assert_eq!(plan.setup.cwd(), Path::new(&a));
    assert_eq!(stored.user.content.repos, Some(vec![a]));
}

#[tokio::test]
async fn a_draft_is_sent_once() {
    let (_dir, app, [_, reply, _, _]) = chat();
    let project = app.store.get_node(reply).unwrap().unwrap().project_id;
    let (done, content) = (NodeStatus::Done, NodeContent::default);
    let draft = (app.store).insert_draft(
        None,
        project,
        Some(reply),
        content(),
        Starts::Branch(PermissionMode::Auto),
    );
    let draft = draft.unwrap().id;
    let second = send_from(draft);
    let (mut place, wrong) = find(&app, &second).unwrap();
    let first = |n: &mut Node| {
        n.content.text = "theirs".into();
        n.status = done;
    };
    let (_, theirs) = (app
        .store
        .send_draft(draft, first, content(), Default::default()))
    .unwrap()
    .unwrap();
    app.store
        .save_node(&Node {
            status: done,
            ..theirs
        })
        .unwrap();
    let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
    let mut told = plan(&app, &place, epoch, &second).unwrap();
    let Err(e) = store(&app, &mut place, &mut told, vec![], &slot) else {
        panic!("sent twice");
    };
    assert_eq!(e.code, ErrorCode::BadRequest);
    let message = app.store.get_node(draft).unwrap().unwrap();
    assert_eq!(message.content.text, "theirs");
    assert_eq!(count(&app, draft), 2);
}

#[tokio::test]
async fn a_send_from_a_reply_that_was_answered_meanwhile_is_a_branch() {
    let (_dir, app, [.., answer]) = chat();
    let project = app.store.get_node(answer).unwrap().unwrap().project_id;
    let second = send_from(answer);
    let (mut place, wrong) = find(&app, &second).unwrap();
    assert!(place.head.is_some());
    let theirs = app.store.insert_node(
        project,
        Some(answer),
        Role::User,
        NodeStatus::Done,
        NodeContent::default(),
    );
    theirs.unwrap();
    let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
    let mut told = plan(&app, &place, epoch, &second).unwrap();
    let stored = store(&app, &mut place, &mut told, vec![], &slot).unwrap();
    assert!(stored.user.content.branch_head);
    let head = mode::window_head(&app.store, stored.assistant.id).unwrap();
    assert_eq!(head, stored.user.id);
    assert!(app.is_window_busy(head).unwrap());
}

#[tokio::test]
async fn a_send_that_goes_on_is_refused_once_something_follows() {
    let (_dir, app, [.., answer]) = chat();
    let project = app.store.get_node(answer).unwrap().unwrap().project_id;
    let draft = NodeContent {
        branch_head: true,
        ..Default::default()
    };
    let draft = (app.store)
        .insert_node(project, Some(answer), Role::User, NodeStatus::Draft, draft)
        .unwrap();
    let window = format!("window:{}", draft.id);
    (app.store)
        .set_setting(&window, "permission_mode", &serde_json::json!("auto"))
        .unwrap();
    let send = |node_id, goes_on| {
        let asked = Request {
            goes_on,
            ..send_from(node_id)
        };
        let (mut place, wrong) = find(&app, &asked).unwrap();
        claim(&app, &mut place, wrong)
            .map(|_| place.head)
            .map_err(|e| e.code)
    };
    assert!(send(answer, true).unwrap().is_some());
    assert_eq!(send(draft.id, true), Ok(Some(draft.id)));

    (app.store)
        .insert_node(
            project,
            Some(answer),
            Role::User,
            NodeStatus::Done,
            NodeContent::default(),
        )
        .unwrap();
    assert_eq!(send(answer, true), Err(ErrorCode::WentOn));
    assert_eq!(send(answer, false), Ok(None), "a direct fork");
    assert_eq!(send(draft.id, true), Ok(Some(draft.id)));

    let mut filled = app.store.get_node(draft.id).unwrap().unwrap();
    filled.status = NodeStatus::Done;
    app.store.save_node(&filled).unwrap();
    assert_eq!(send(draft.id, true), Err(ErrorCode::WentOn));
    assert_eq!(send(draft.id, false), Err(ErrorCode::BadRequest));
}

#[tokio::test]
async fn a_turn_whose_window_was_parted_before_it_was_stored_is_found_in_its_own() {
    let (_dir, app, [chat, _, _, answer]) = chat();
    let project = app.store.get_node(answer).unwrap().unwrap().project_id;
    let (user, done) = (Role::User, NodeStatus::Done);
    let old = (app.store).insert_node(project, Some(answer), user, done, NodeContent::default());
    let old = old.unwrap().id;
    app.store.soft_delete_node(old).unwrap();
    let mine = send_from(answer);
    let (mut place, wrong) = find(&app, &mine).unwrap();
    let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
    assert_eq!(slot.window(), Some(chat));
    let mut told = plan(&app, &place, epoch, &mine).unwrap();
    (crate::features::chat::restore_branch(&app, old).await).unwrap();
    let stored = store(&app, &mut place, &mut told, vec![], &slot).unwrap();
    let head = mode::window_head(&app.store, stored.assistant.id).unwrap();
    assert_eq!(head, stored.user.id);
    assert_eq!(slot.window(), Some(head));
}

#[tokio::test]
async fn a_turn_whose_window_cannot_be_read_is_looked_for_again() {
    let (_dir, app, [chat, _, _, answer]) = chat();
    let project = app.store.get_node(answer).unwrap().unwrap().project_id;
    let (user, done) = (Role::User, NodeStatus::Done);
    let old = (app.store).insert_node(project, Some(answer), user, done, NodeContent::default());
    let old = old.unwrap().id;
    app.store.soft_delete_node(old).unwrap();
    let mine = send_from(answer);
    let (mut place, wrong) = find(&app, &mine).unwrap();
    let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
    let mut told = plan(&app, &place, epoch, &mine).unwrap();
    let stored = store(&app, &mut place, &mut told, vec![], &slot).unwrap();
    assert_eq!(slot.window(), Some(chat));

    let refused = |head| app.claim_turn(Some(head), 9).map(drop).unwrap_err().code;
    assert!(app.store.restore_node(old).unwrap());
    app.store.hide_table("nodes", true);
    app.windows_changed();
    app.store.hide_table("nodes", false);
    assert!(!app.cancel_turns(Some(chat)), "it runs in its own by now");
    let own = mode::window_head(&app.store, stored.assistant.id).unwrap();
    assert_ne!(own, chat);
    assert_eq!(refused(own), ErrorCode::Busy);
    assert_eq!(slot.window(), Some(own));

    app.store.hide_table("nodes", true);
    slot.writes(stored.assistant.id);
    assert_eq!(slot.window(), None);
    assert_eq!(refused(own), ErrorCode::Internal, "one can run there");
    app.store.hide_table("nodes", false);
    assert_eq!(refused(own), ErrorCode::Busy);
}

#[tokio::test]
async fn a_turn_in_a_long_chat_needs_no_more_memory_than_in_a_short_one() {
    let need = |replies: usize| {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
        let project = store.add_project("/tmp/turns", "demo").unwrap().id;
        let mut last = None;
        for role in [Role::User, Role::Assistant].repeat(replies) {
            let content = NodeContent {
                text: "a word ".repeat(500),
                ..Default::default()
            };
            let n = store.insert_node(project, last, role, NodeStatus::Done, content);
            let mut n = n.unwrap();
            n.claude_session_id = (role == Role::Assistant).then(|| "s".into());
            store.save_node(&n).unwrap();
            last = Some(n.id);
        }
        let app = App::for_test(store);
        let asked = Request {
            node_id: last.unwrap(),
            words: Words::Send("go on".into()),
            new_window: None,
            shell: None,
            options: TurnOptions::default(),
            attachments: vec![],
            send_id: None,
            goes_on: false,
        };
        let (plan, peak) = crate::memory::counted::peak(|| {
            let (mut place, wrong) = find(&app, &asked).unwrap();
            let (_slot, epoch) = claim(&app, &mut place, wrong).unwrap();
            plan(&app, &place, epoch, &asked).unwrap()
        });
        assert!(matches!(plan.origin, Origin::Fork { .. }));
        let again = plan.retry.unwrap().told(&app, vec![]).unwrap().text;
        assert_eq!(again.matches("Assistant: a word").count(), replies);
        peak
    };
    let (short, long) = (need(3), need(40));
    assert!(long < short + 20_000, "{short} -> {long} bytes");
}

fn count(app: &App, node: NodeId) -> usize {
    app.store.subtree(node).unwrap().len()
}

#[tokio::test]
async fn a_retry_that_gets_no_reply_leaves_the_old_attempt_in_its_place() {
    let (_dir, app, [_, first_reply, message, _]) = chat();
    app.store.refuse_replies();
    let mut events = app.events.subscribe();
    assert!(
        resend_turn(
            &app,
            message,
            Some("again".into()),
            TurnOptions::default(),
            1
        )
        .is_err()
    );
    assert_eq!(app.store.standing(message).unwrap(), message);
    assert_eq!(
        count(&app, first_reply),
        3,
        "and no attempt without a reply"
    );
    assert!(events.try_recv().is_err(), "nothing has happened");
}

#[tokio::test]
async fn a_message_that_gets_no_reply_is_not_stored() {
    let (_dir, app, [_, reply, message, answer]) = chat();
    let project = app.store.get_node(reply).unwrap().unwrap().project_id;
    let (user, draft) = (Role::User, NodeStatus::Draft);
    let draft = (app.store).insert_node(project, Some(reply), user, draft, Default::default());
    let draft = draft.unwrap();
    app.store.refuse_replies();
    let before = app.store.list_visible_nodes(project).unwrap();
    let mut events = app.events.subscribe();
    let branch = NewBranch {
        mode: PermissionMode::Bypass,
        aside: None,
    };
    for (node_id, new_window) in [(answer, None), (answer, Some(branch)), (draft.id, None)] {
        let asked = Request {
            node_id,
            words: Words::Send("go on".into()),
            new_window,
            shell: None,
            options: TurnOptions::default(),
            attachments: vec![],
            send_id: None,
            goes_on: false,
        };
        assert!(begin_turn(&app, asked).is_err());
    }
    assert_eq!(app.store.list_visible_nodes(project).unwrap(), before);
    assert_eq!(count(&app, message), 2);
    assert!(events.try_recv().is_err(), "nothing has happened");
}

#[tokio::test]
async fn a_message_that_is_not_stored_leaves_no_attachment_behind() {
    let (_dir, app, [_, reply, _, answer]) = chat();
    let project = app.store.get_node(reply).unwrap().unwrap().project_id;
    let draft = (app.store).insert_draft(
        None,
        project,
        Some(reply),
        Default::default(),
        Starts::Branch(PermissionMode::Auto),
    );
    let draft = draft.unwrap();
    app.store.refuse_replies();
    for node_id in [answer, draft.id] {
        let file = AttachmentInput {
            kind: clerse_protocol::AttachmentKind::File,
            name: "a.txt".into(),
            media_type: None,
            data: "what it says".into(),
        };
        let asked = Request {
            attachments: vec![new_attachment(file, None)],
            ..send_from(node_id)
        };
        assert!(begin_turn(&app, asked).is_err());
        assert!(app.store.get_attachment(1).unwrap().is_none());
    }
}

#[tokio::test]
async fn a_message_that_is_not_stored_leaves_the_plan_note_for_the_next() {
    let (_dir, app, [.., answer]) = chat();
    (app.store)
        .update_plan(answer, |_, note| {
            *note = Some("Task #1 is now pending".into());
            true
        })
        .unwrap();
    app.store.refuse_attachments();
    assert!(begin_turn(&app, send_from(answer)).is_err());
    let (_, note) = app.store.plan_at(answer).unwrap().unwrap();
    assert_eq!(note.as_deref(), Some("Task #1 is now pending"));
}

#[tokio::test]
async fn a_turn_is_not_stored_in_a_branch_that_was_deleted_meanwhile() {
    let (_dir, app, [_, reply, message, answer]) = chat();
    let next = {
        let n = app.store.get_node(answer).unwrap().unwrap();
        let done = NodeStatus::Done;
        (app.store).insert_node(n.project_id, Some(answer), Role::User, done, n.content)
    };
    next.unwrap();
    let asked = Request {
        node_id: answer,
        words: Words::Send("a branch".into()),
        new_window: None,
        shell: None,
        options: TurnOptions::default(),
        attachments: vec![],
        send_id: None,
        goes_on: false,
    };
    let (mut place, wrong) = find(&app, &asked).unwrap();
    assert!(place.head.is_none());
    let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
    let mut plan = plan(&app, &place, epoch, &asked).unwrap();
    (crate::features::chat::delete_branch(&app, message).await).expect("it sees no turn there");
    let Err(e) = store(&app, &mut place, &mut plan, asked.attachments, &slot) else {
        panic!("a turn in a deleted branch");
    };
    assert_eq!(e.code, ErrorCode::NotFound);
    assert_eq!(count(&app, reply), 4);
}

#[tokio::test]
async fn a_retry_goes_with_the_branch_that_a_clear_cut_loose() {
    let (_dir, app, [first, reply, ..]) = chat();
    let project = app.store.get_node(reply).unwrap().unwrap().project_id;
    let content = NodeContent::default;
    let draft = (app.store).insert_draft(
        None,
        project,
        Some(reply),
        content(),
        Starts::Branch(PermissionMode::Auto),
    );
    let branch = draft.unwrap().id;
    let sent = |n: &mut Node| n.status = NodeStatus::Done;
    let (_, answer) = (app
        .store
        .send_draft(branch, sent, content(), Default::default()))
    .unwrap()
    .unwrap();
    let status = NodeStatus::Done;
    app.store.save_node(&Node { status, ..answer }).unwrap();

    let again = Request {
        words: Words::Resend(Some("mine".into())),
        ..send_from(branch)
    };
    let (mut place, wrong) = find(&app, &again).unwrap();
    assert_eq!(place.root, first);
    let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
    let mut told = plan(&app, &place, epoch, &again).unwrap();
    crate::features::clear::clear_window(&app, first).unwrap();
    let was = app.store.get_node(branch).unwrap().unwrap();
    assert_eq!(was.parent_id, None, "the clear cut it loose");
    let stored = store(&app, &mut place, &mut told, vec![], &slot).unwrap();
    assert_eq!(stored.user.parent_id, None);
    assert_eq!(place.root, branch);
}

#[test]
fn a_btw_branch_turn_carries_both_one_time_notes_once_and_only_its_own_window_takes_the_deny_note()
{
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let p = store.add_project("/tmp/notes", "demo").unwrap();
    let app = App::for_test(store);
    let node = |parent, role| {
        app.store
            .insert_node(p.id, parent, role, NodeStatus::Done, NodeContent::default())
            .unwrap()
            .id
    };
    let root = node(None, Role::User);
    let reply = node(Some(root), Role::Assistant);
    let btw_user = node(Some(reply), Role::User);
    let btw_reply = node(Some(btw_user), Role::Assistant);
    let aside = app
        .store
        .insert_aside(p.id, Some(reply), None, "q")
        .unwrap();
    app.store.set_aside_branch(aside.id, btw_user).unwrap();
    app.store.set_aside_deny_note(aside.id, true).unwrap();
    let plan_note = |app: &App| {
        app.store
            .update_plan(btw_reply, |_, note| {
                *note = Some("Task #1 is now pending".into());
                true
            })
            .unwrap();
    };
    plan_note(&app);
    let notes = |continues: bool| {
        let (plan, deny) =
            one_time_notes(&app, btw_reply, 1, continues.then_some(btw_reply)).unwrap();
        (plan.is_some(), deny)
    };
    let told = || {
        let (plan, _) = one_time_notes(&app, btw_reply, 1, None).unwrap();
        crate::features::plan::take_note(&app, &plan.unwrap());
    };
    assert_eq!(notes(false), (true, false));
    told();
    assert_eq!(notes(false), (false, false));
    plan_note(&app);
    assert_eq!(notes(true), (true, true));
    assert_eq!(notes(true), (true, true));
    told();
    assert_eq!(notes(true), (false, true));
    let first = node(Some(btw_reply), Role::User);
    assert!(app.store.take_deny_note(btw_reply, first).unwrap());
    assert_eq!(notes(true), (false, false));
    app.store.soft_delete_node(first).unwrap();
    assert_eq!(notes(true), (false, true));
}

#[test]
fn model_names_are_one_plain_token() {
    for ok in ["opus", "claude-haiku-5-5", "a".repeat(100).as_str()] {
        assert!(check_model(ok).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "-p",
        "--help",
        "a b",
        "a\nb",
        "a\tb",
        "a".repeat(101).as_str(),
    ] {
        assert_eq!(
            check_model(bad).unwrap_err().code,
            ErrorCode::BadRequest,
            "{bad:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_reply_whose_task_died_ends_once_it_can_be_read() {
    let (_dir, app, [.., reply]) = chat();
    let mut node = app.store.get_node(reply).unwrap().unwrap();
    node.status = NodeStatus::Streaming;
    app.store.save_node(&node).unwrap();
    let mut events = app.events.subscribe();
    app.store.hide_table("nodes", true);
    let turn = async { panic!("on purpose") };
    in_task(&app, node, turn);
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    let mut told = 0;
    while let Ok((_, e)) = events.try_recv() {
        told += usize::from(
            matches!(&e.event, Event::Error { node_id, .. } if *node_id == Some(reply)),
        );
    }
    assert_eq!(told, 1);
    app.store.hide_table("nodes", false);
    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    let node = app.store.get_node(reply).unwrap().unwrap();
    assert_eq!(node.status, NodeStatus::Error);
}

#[tokio::test(start_paused = true)]
async fn an_agents_reply_whose_task_died_names_the_agent() {
    for unreadable in [true, false] {
        let (_dir, app, [.., parent]) = chat();
        let mut known = agents::TurnAgents::new(1, parent);
        let agent = known.on_spawn("a", &serde_json::json!({"description": "x"}), 1);
        known.publish(&app, agent);
        let agent = agents::list(&app, parent).unwrap()[0].id;
        let content = NodeContent {
            agent_id: Some(agent),
            ..Default::default()
        };
        let reply = (app.store)
            .insert_node(1, None, Role::Assistant, NodeStatus::Streaming, content)
            .unwrap();
        let id = reply.id;
        let mut events = app.events.subscribe();
        if unreadable {
            app.store.hide_table("nodes", true);
        }
        in_task(&app, reply, async { panic!("on purpose") });
        let mut told = vec![];
        let both = async {
            while told.len() < 2 {
                let (_, e) = events.recv().await.unwrap();
                match &e.event {
                    Event::Error { node_id, .. } if *node_id == Some(id) => {
                        told.push(("error", e.from_agent));
                        if unreadable {
                            app.store.hide_table("nodes", false);
                        }
                    }
                    Event::NodeUpdated { node } if node.id == id => {
                        told.push(("node_updated", e.from_agent));
                    }
                    _ => {}
                }
            }
        };
        let both = tokio::time::timeout(std::time::Duration::from_secs(60), both).await;
        both.expect("its error and its end are told");
        let want = [("error", Some(agent)), ("node_updated", Some(agent))];
        assert_eq!(told, want, "unreadable: {unreadable}");
    }
}

#[test]
fn a_cli_is_only_started_in_a_mode_it_has() {
    for mode in [PermissionMode::Auto, PermissionMode::Bypass] {
        check_mode(Driver::Claude, mode).unwrap();
        check_mode(Driver::Codex, mode).unwrap();
        let refused = check_mode(Driver::Unknown, mode).unwrap_err();
        assert_eq!(refused.code, ErrorCode::BadRequest);
    }
}

#[tokio::test]
async fn a_call_that_was_being_written_goes_with_a_turn_that_panics() {
    let (_dir, app, nodes) = chat();
    let mut reply = app.store.get_node(nodes[3]).unwrap().unwrap();
    reply.status = NodeStatus::Streaming;
    app.store.save_node(&reply).unwrap();
    app.store.set_coming(reply.id, Some(Default::default()));
    let read = || app.store.get_node(reply.id).unwrap().unwrap();
    assert!(read().content.coming.is_some());
    in_task(&app, reply.clone(), async { panic!("a fault") });
    let failed = async {
        while read().status != NodeStatus::Error {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let failed = tokio::time::timeout(std::time::Duration::from_secs(5), failed).await;
    failed.expect("it is told as failed");
    assert_eq!(read().content.coming, None);
}

fn saved_in(app: &App, node: NodeId) -> (Request, SavedPrompt) {
    let saved = saved_prompts::save(app, node, "mine", vec![]).unwrap();
    let asked = saved_message(app, saved.id, TurnOptions::default(), 1).unwrap();
    (asked, saved)
}

fn store_after(app: &Arc<App>, asked: Request, meanwhile: impl FnOnce()) -> Result<(), ErrorCode> {
    let (mut place, wrong) = find(app, &asked).unwrap();
    let (slot, epoch) = claim(app, &mut place, wrong).map_err(|e| e.code)?;
    let mut told = plan(app, &place, epoch, &asked).unwrap();
    meanwhile();
    let stored = store_planned(app, &mut place, &mut told, asked, &slot);
    stored.map(drop).map_err(|e| e.code)
}

#[tokio::test]
async fn a_saved_prompt_that_changed_while_it_was_sent_is_not_sent() {
    let (_dir, app, [chat, .., answer]) = chat();
    let (asked, saved) = saved_in(&app, answer);
    let edit = || drop(saved_prompts::update(&app, saved.id, 1, Some("new".into()), None).unwrap());
    let refused = store_after(&app, asked, edit);
    assert_eq!(refused, Err(ErrorCode::Conflict));
    assert_eq!(app.store.saved_prompts(chat).unwrap()[0].text, "new");

    let asked = saved_message(&app, saved.id, TurnOptions::default(), 1).unwrap();
    let remove = || saved_prompts::delete(&app, saved.id).unwrap();
    let refused = store_after(&app, asked, remove);
    assert_eq!(refused, Err(ErrorCode::NotFound));
    assert!(!is_followed(&app, answer).unwrap(), "no message was stored");
    saved_prompts::restore(&app, saved.id).unwrap();
}

#[tokio::test]
async fn a_saved_prompt_goes_to_no_other_line_when_its_own_went_on_meanwhile() {
    let (_dir, app, [chat, .., answer]) = chat();
    let project = app.store.get_node(answer).unwrap().unwrap().project_id;
    let (user, done) = (Role::User, NodeStatus::Done);
    let old = (app.store).insert_node(project, Some(answer), user, done, NodeContent::default());
    let old = old.unwrap().id;
    app.store.soft_delete_node(old).unwrap();
    let (asked, saved) = saved_in(&app, answer);
    let late = saved_message(&app, saved.id, TurnOptions::default(), 2).unwrap();
    let comes_back = || assert!(app.store.restore_node(old).unwrap());
    let refused = store_after(&app, asked, comes_back);
    assert_eq!(refused, Err(ErrorCode::WentOn));
    assert_eq!(store_after(&app, late, || {}), Err(ErrorCode::WentOn));
    assert_eq!(app.store.saved_prompts(chat).unwrap(), [saved]);
}

#[tokio::test]
async fn a_saved_prompt_is_not_sent_in_a_line_that_became_another_window_meanwhile() {
    let (_dir, app, [chat, .., answer]) = chat();
    let project = app.store.get_node(answer).unwrap().unwrap().project_id;
    let add = |parent, role| {
        let node = NodeContent::default();
        let node = (app.store).insert_node(project, Some(parent), role, NodeStatus::Done, node);
        node.unwrap().id
    };
    let old = add(answer, Role::User);
    add(old, Role::Assistant);
    app.store.soft_delete_node(old).unwrap();
    let replacement = add(add(answer, Role::User), Role::Assistant);
    let (asked, saved) = saved_in(&app, replacement);
    assert_eq!(saved.node_id, chat);
    let comes_back = || {
        assert!(app.store.restore_node(old).unwrap());
        assert_ne!(mode::window_head(&app.store, replacement).unwrap(), chat);
    };
    let refused = store_after(&app, asked, comes_back);
    assert_eq!(refused, Err(ErrorCode::WentOn));
    assert_eq!(app.store.saved_prompts(chat).unwrap(), [saved]);
}

fn answered_by_agy(app: &App, answer: NodeId) {
    let account = (app.store)
        .add_account(&crate::data::store::AccountRow {
            id: 0,
            driver: Driver::Antigravity,
            name: "agy".into(),
            bin: Some("/agy".into()),
            config_dir: None,
        })
        .unwrap();
    let mut reply = app.store.get_node(answer).unwrap().unwrap();
    reply.account_id = account;
    reply.claude_session_id = Some("s".into());
    app.store.save_node(&reply).unwrap();
    app.store.set_resume_point(answer, "m").unwrap();
}

fn plan_a_branch(
    app: &Arc<App>,
    answer: NodeId,
    works_in: &str,
) -> (Place, Plan, Request, TurnSlot) {
    let asked = Request {
        new_window: Some(NewBranch {
            mode: PermissionMode::Auto,
            aside: None,
        }),
        ..send_from(answer)
    };
    let (mut place, wrong) = find(app, &asked).unwrap();
    let (slot, epoch) = claim(app, &mut place, wrong).unwrap();
    let folders = Folders::unread(works_in.as_ref());
    let plan = super::plan(app, &place, epoch, &asked, folders).unwrap();
    (place, plan, asked, slot)
}

#[tokio::test]
async fn of_two_messages_planned_for_one_agy_session_the_second_stored_takes_the_history() {
    let (_dir, app, [.., answer]) = chat();
    answered_by_agy(&app, answer);
    let planned = || {
        let (place, plan, asked, slot) = plan_a_branch(&app, answer, "/tmp/turns");
        assert_eq!(plan.uses_up(), Some(answer));
        (place, plan, asked, slot)
    };
    let both = [planned(), planned()];
    let told = both.map(|(mut place, mut plan, asked, slot)| {
        store_planned(&app, &mut place, &mut plan, asked, &slot).unwrap();
        (plan.uses_up(), plan.told.text)
    });
    assert_eq!(told[0], (Some(answer), "mine".into()));
    assert_eq!(told[1].0, None);
    assert!(told[1].1.contains("hi"), "{}", told[1].1);
}

#[tokio::test]
async fn a_move_planned_before_the_agy_session_goes_on_takes_the_history() {
    let (_dir, app, [.., answer]) = chat();
    answered_by_agy(&app, answer);
    let goes_on = plan_a_branch(&app, answer, "/tmp/turns");
    let moves = plan_a_branch(&app, answer, "/tmp/there");
    let copy = Origin::Fork {
        session_id: "s".into(),
        at: Some("m".into()),
        moves: true,
    };
    assert_eq!((&moves.1.origin, moves.1.uses_up()), (&copy, None));
    let [first, second] = [goes_on, moves].map(|(mut place, mut plan, asked, slot)| {
        store_planned(&app, &mut place, &mut plan, asked, &slot).unwrap();
        plan
    });
    assert_eq!(first.uses_up(), Some(answer));
    assert_eq!(second.origin, Origin::New);
    assert!(second.told.text.contains("hi"), "{}", second.told.text);
}
