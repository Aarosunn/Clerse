use super::*;
use crate::data::store::{About, AccountRow, Count, NewMessage, Starts, Taken};
use crate::drivers::event::BackgroundLine;
use crate::drivers::{Origin, Purpose};
use crate::features::attachments::new_attachment;
use crate::features::chat::{BranchAt, create_branch};
use crate::features::clear::clear_window;
use crate::features::quiet::tests::move_clock;
use crate::features::shells::Running;
use crate::features::{inbox, mode, quiet};
use clerse_protocol::{Driver, ErrorCode, NodeContent, SavedPrompt, Writer, WrittenBy};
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

#[test]
fn a_send_a_saved_prompt_and_a_retry_are_words_of_the_user() {
    let (_dir, app, [head, ..]) = chat();
    let prompt = app.store.add_saved_prompt(head, "mine", &[]).unwrap().0;
    let saved = saved_message(&app, prompt, TurnOptions::default(), 1).unwrap();
    assert_eq!(saved.words_of(), WordsOf::User);
    for words in [
        Words::Send("mine".into()),
        Words::Resend(None),
        Words::Resend(Some("mine".into())),
    ] {
        let asked = Request {
            words,
            ..send_from(1)
        };
        assert_eq!(asked.words_of(), WordsOf::User);
    }
    let report = Request {
        shell: Some(1),
        ..send_from(1)
    };
    assert_eq!(report.words_of(), WordsOf::Shell);
    for (writer, words) in [
        (Writer::Owner, WordsOf::User),
        (Writer::Chat, WordsOf::Another),
        (Writer::Clerse, WordsOf::Another),
    ] {
        let by = WrittenBy {
            writer,
            chat: None,
            reply: None,
        };
        let taken = Taken {
            head: 1,
            id: 1,
            along: vec![],
            counts: Count::Anew,
        };
        let asked = Request {
            words: Words::Message("theirs".into(), Written { by, taken }),
            ..send_from(1)
        };
        assert_eq!(asked.words_of(), words, "{writer:?}");
    }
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
    let keys = ["max_concurrent_turns", "max_agents_per_chat", "max_agents"];
    let set = |value: Value| {
        for key in keys {
            app.store.set_setting("global", key, &value).unwrap();
        }
    };
    set("none".into());
    why(send().unwrap_err(), keys[0]);
    why(agent_limits(&app).unwrap_err(), keys[1]);
    app.store.set_setting("global", keys[1], &0.into()).unwrap();
    why(agent_limits(&app).unwrap_err(), keys[2]);
    set(0.into());
    app.store.hide_table("settings", true);
    why(max_turns(&app).unwrap_err(), keys[0]);
    why(agent_limits(&app).unwrap_err(), keys[1]);
    app.store.hide_table("settings", false);
    let are = |in_chat, in_all| {
        let limits = AgentLimits { in_chat, in_all };
        assert_eq!(agent_limits(&app).unwrap(), limits);
    };
    are(0, 0);
    set(99.into());
    are(10, 30);
    set(Value::Null);
    send().unwrap();
    are(3, 10);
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
        let again = plan.retry.unwrap().told(&app, vec![]).unwrap().text.whole();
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
            upload: None,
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
async fn the_log_of_a_reply_whose_task_died_has_its_number_and_no_words() {
    let (_dir, app, [.., reply]) = chat();
    let mut node = app.store.get_node(reply).unwrap().unwrap();
    node.status = NodeStatus::Streaming;
    app.store.save_node(&node).unwrap();
    let mut events = app.events.subscribe();
    crate::log::take_said();
    in_task(&app, node, async { panic!("cut inside quokka") });
    let told = async {
        loop {
            if let Event::Error { message, .. } = &events.recv().await.unwrap().1.event {
                break message.clone();
            }
        }
    };
    let told = tokio::time::timeout(std::time::Duration::from_secs(5), told).await;
    let told = told.expect("the chat is told");
    let line = format!("clerse-daemon: turn task for node {reply} died");
    assert_eq!(crate::log::take_said(), [line]);

    let node = app.store.get_node(reply).unwrap().unwrap();
    let shown = node.content.error.unwrap();
    assert!(shown.starts_with("turn task failed: task "), "{shown}");
    let why = " panicked with message \"cut inside quokka\"";
    assert!(shown.ends_with(why), "{shown}");
    assert_eq!(told, shown);
    while let Ok((_, e)) = events.try_recv() {
        assert!(!matches!(e.event, Event::Error { .. }), "told twice");
    }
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

#[tokio::test]
async fn a_reply_that_panics_leaves_its_helper_running() {
    let (_dir, app, nodes) = chat();
    let mut reply = app.store.get_node(nodes[3]).unwrap().unwrap();
    reply.status = NodeStatus::Streaming;
    app.store.save_node(&reply).unwrap();
    let slot = app.claim_turn(None, 1).unwrap();
    slot.writes(reply.id);
    slot.starts_agents();
    let helper = app.claim_agent(reply.id, agent_limits(&app).unwrap());
    let helper = helper.unwrap();
    let mut events = app.events.subscribe();
    in_task(&app, reply.clone(), async move {
        let _slot = slot;
        panic!("a fault")
    });
    let told =
        async { while !matches!(events.recv().await.unwrap().1.event, Event::Error { .. }) {} };
    let told = tokio::time::timeout(std::time::Duration::from_secs(5), told).await;
    told.expect("it is told as failed");
    let stopped = helper.cancel.notified();
    let stopped = tokio::time::timeout(std::time::Duration::ZERO, stopped).await;
    assert!(stopped.is_err(), "the helper goes on");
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

async fn falls_silent(app: &Arc<App>, dir: &Path, reply: NodeId) -> (Running, i64) {
    tokio::spawn(quiet::run(app.clone()));
    let mut running = Running::new(app, 1);
    let (task, file) = ("b1".to_owned(), dir.join("b1.output"));
    std::fs::write(&file, "").unwrap();
    let begun = BackgroundLine::Started {
        task: task.clone(),
        shell: Some(("toolu_b1".into(), "Serve".into())),
    };
    let writes = BackgroundLine::Output {
        task,
        path: file,
        ours: false,
    };
    for line in [begun, writes] {
        running.on_line(line, reply, &[], true);
    }
    move_clock(std::time::Duration::from_secs(301)).await;
    let head = mode::window_head(&app.store, reply).unwrap();
    let (note, _) = app.store.waiting_notes(head).unwrap()[0];
    (running, note)
}

fn last_message(app: &App, head: NodeId) -> (Node, Vec<String>) {
    let line = app.store.window_line(head).unwrap();
    let last = line.into_iter().rfind(|n| n.role == Role::User).unwrap();
    let text = |id| app.store.get_attachment(id).unwrap().unwrap().data;
    let notes = last.content.attachments.iter().map(|a| text(a.id));
    let notes = notes.collect();
    (last, notes)
}

fn is_answered(app: &App, head: NodeId) -> NodeId {
    let mut reply = app.store.window_line(head).unwrap().pop().unwrap();
    reply.status = NodeStatus::Done;
    app.store.save_node(&reply).unwrap();
    reply.id
}

#[tokio::test(start_paused = true)]
async fn the_users_next_message_takes_the_note_about_a_silent_command_along_once() {
    let (dir, app, [head, reply, _, answer]) = chat();
    let (_running, note) = falls_silent(&app, dir.path(), reply).await;
    let send = |from, text: &str| {
        let asked = Request {
            words: Words::Send(text.into()),
            ..send_from(from)
        };
        store_after(&app, asked, || {}).unwrap();
        last_message(&app, head)
    };
    let mut events = app.events.subscribe();
    let (sent, notes) = send(answer, "go on");
    let [said] = &notes[..] else {
        panic!("{notes:?}");
    };
    assert!(said.contains("(\"Serve\")") && said.contains("at least 5 minutes"));
    let kept = app.store.message(note).unwrap().unwrap().0;
    assert_eq!(kept.sent_as, Some(sent.id));
    let empty =
        |e: &Event| matches!(e, Event::ChatInboxUpdated { inbox } if inbox.waiting.is_empty());
    let told = std::iter::from_fn(|| events.try_recv().ok()).any(|(_, msg)| empty(&msg.event));
    assert!(told, "the windows are told that it waits no longer");
    let (next, notes) = send(is_answered(&app, head), "and on");
    assert_ne!(next.id, sent.id);
    assert_eq!(notes, Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn a_retry_takes_the_note_along_only_when_its_chat_still_has_the_command() {
    for (retried, notes) in [(0, 0), (2, 1)] {
        let (dir, app, nodes) = chat();
        let (_running, note) = falls_silent(&app, dir.path(), nodes[1]).await;
        let asked = Request {
            words: Words::Resend(None),
            ..send_from(nodes[retried])
        };
        store_after(&app, asked, || {}).unwrap();
        let head = mode::window_head(&app.store, nodes[retried]).unwrap();
        let (sent, got) = last_message(&app, head);
        assert_eq!(got.len(), notes, "{retried}");
        let kept = app.store.message(note).unwrap().unwrap().0;
        assert_eq!(kept.sent_as, (notes > 0).then_some(sent.id), "{retried}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_from_the_inbox_takes_the_note_along_unless_its_cli_takes_nothing_with_it() {
    for (driver, text, takes) in [
        (Driver::Claude, "go on", true),
        (Driver::Codex, "go on", true),
        (Driver::Codex, "/compact", false),
    ] {
        let (dir, app, [head, reply, _, answer]) = chat();
        let project = app.store.list_projects().unwrap().remove(0);
        let home = (app.store).update_project(project.id, None, None, None, Some(&project.path));
        home.unwrap().unwrap();
        answered_by(&app, driver, answer);
        let (_running, note) = falls_silent(&app, dir.path(), reply).await;
        tokio::spawn(crate::execution::inbox::run(app.clone()));
        move_clock(std::time::Duration::from_secs(60)).await;
        let waiting = app.store.chat_inbox(head).unwrap().waiting;
        assert_eq!(waiting.len(), 1, "it starts no reply");
        let options = TurnOptions {
            account_id: Some(app.store.get_node(answer).unwrap().unwrap().account_id),
            ..Default::default()
        };
        let posted = inbox::post(&app, head, text, &options, vec![]).unwrap();
        let sent_as = |id| app.store.message(id).unwrap().unwrap().0.sent_as;
        move_clock(std::time::Duration::from_secs(1)).await;
        let (sent, notes) = last_message(&app, head);
        assert_eq!(sent_as(posted.id), Some(sent.id), "{driver:?} {text}");
        assert_eq!(notes.len(), usize::from(takes), "{driver:?} {text}");
        assert_eq!(sent_as(note), takes.then_some(sent.id));
    }
}

#[tokio::test(start_paused = true)]
async fn the_next_message_takes_the_notes_of_both_kinds_along_each_once() {
    for from_inbox in [false, true] {
        let (dir, app, [head, reply, _, answer]) = chat();
        let project = app.store.list_projects().unwrap().remove(0);
        let home = (app.store).update_project(project.id, None, None, None, Some(&project.path));
        home.unwrap().unwrap();
        answered_by(&app, Driver::Claude, answer);
        let (_running, silent) = falls_silent(&app, dir.path(), reply).await;
        let other = mode::window_head(&app.store, other_chat(&app)).unwrap();
        let about = About::SameFolder(other, "/p".into());
        let shared = NewMessage::note(head, about, "a shared folder");
        let shared = app.store.add_message(&shared).unwrap();
        let waits = || app.store.waiting_notes(head).unwrap();
        assert_eq!(waits().len(), 2);
        if from_inbox {
            tokio::spawn(crate::execution::inbox::run(app.clone()));
            let account = app.store.get_node(answer).unwrap().unwrap().account_id;
            let options = TurnOptions {
                account_id: Some(account),
                ..Default::default()
            };
            inbox::post(&app, head, "go on", &options, vec![]).unwrap();
            move_clock(std::time::Duration::from_secs(1)).await;
        } else {
            store_after(&app, send_from(answer), || {}).unwrap();
        }
        let (sent, mut notes) = last_message(&app, head);
        notes.sort_by_key(|note| note == "a shared folder");
        let [command, folder] = &notes[..] else {
            panic!("from the inbox: {from_inbox}, {notes:?}");
        };
        assert!(command.contains("at least 5 minutes"), "{command}");
        assert_eq!(folder, "a shared folder");
        let sent_as = |id| app.store.message(id).unwrap().unwrap().0.sent_as;
        assert_eq!([silent, shared].map(sent_as), [Some(sent.id); 2]);
        assert_eq!(waits(), []);
    }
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
    answered_by(app, Driver::Antigravity, answer);
}

fn answered_by(app: &App, driver: Driver, answer: NodeId) {
    let account = (app.store)
        .add_account(&crate::data::store::AccountRow {
            id: 0,
            driver,
            name: format!("{driver:?}"),
            bin: Some("/cli".into()),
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
        (plan.uses_up(), plan.told.text.whole())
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
    let second = second.told.text.whole();
    assert!(second.contains("hi"), "{second}");
}

fn task_list(app: &Arc<App>, asked: &Request) -> String {
    let (mut place, wrong) = find(app, asked).unwrap();
    let (_slot, epoch) = claim(app, &mut place, wrong).unwrap();
    plan(app, &place, epoch, asked).unwrap().setup.chat_key
}

fn list_named_by(app: &App, head: NodeId, ending: &str) -> String {
    let created = app.store.get_node(head).unwrap().unwrap().created_at;
    format!("clerse-{head}-{created}{ending}")
}

fn branch_at(app: &App, at: BranchAt) -> NodeId {
    let (BranchAt::Reply(id) | BranchAt::Message(id)) = at;
    let project = app.store.get_node(id).unwrap().unwrap().project_id;
    let made = create_branch(app, project, at, TurnOptions::default(), None);
    made.unwrap().id
}

fn answered(app: &App, draft: NodeId) -> NodeId {
    let sent = |n: &mut Node| n.status = NodeStatus::Done;
    let epoch = app.store.window_epoch(draft).unwrap();
    let reply = NodeContent {
        session_epoch: epoch,
        ..Default::default()
    };
    let turn = (app.store).send_draft(draft, sent, reply, Default::default());
    let (_, answer) = turn.unwrap().unwrap();
    let status = NodeStatus::Done;
    app.store.save_node(&Node { status, ..answer }).unwrap();
    answer.id
}

fn says_more(app: &App, reply: NodeId, session_epoch: u32) -> [NodeId; 2] {
    let project = app.store.get_node(reply).unwrap().unwrap().project_id;
    let mut parent = reply;
    [Role::User, Role::Assistant].map(|role| {
        let content = NodeContent {
            session_epoch,
            ..Default::default()
        };
        let n = (app.store).insert_node(project, Some(parent), role, NodeStatus::Done, content);
        parent = n.unwrap().id;
        parent
    })
}

fn wipe(app: &App, head: NodeId) -> NodeId {
    app.store.wipe(head, 1_000).unwrap().unwrap().wipe.heir
}

#[tokio::test]
async fn two_wiped_branches_made_at_one_message_have_a_task_list_each() {
    let (_dir, app, [first, _, second, _]) = chat();
    for message in [first, second] {
        let heirs = [(); 2].map(|()| wipe(&app, branch_at(&app, BranchAt::Message(message))));
        for heir in heirs {
            let list = task_list(&app, &send_from(heir));
            assert_eq!(list, list_named_by(&app, heir, "-e1"), "at {message}");
        }
    }
}

#[tokio::test]
async fn a_wiped_branch_and_the_cleared_chat_above_it_have_a_task_list_each() {
    let (_dir, app, [first, _, second, last]) = chat();
    let heir = wipe(&app, branch_at(&app, BranchAt::Message(second)));
    clear_window(&app, first).unwrap();
    let lists = [heir, last].map(|from| task_list(&app, &send_from(from)));
    let own = [heir, first].map(|head| list_named_by(&app, head, "-e1"));
    assert_eq!(lists, own);
}

#[tokio::test]
async fn a_wiped_branch_from_before_a_clear_has_a_task_list_of_its_own() {
    let (_dir, app, [first, .., last]) = chat();
    clear_window(&app, first).unwrap();
    let [_, newest] = says_more(&app, last, 1);
    let heir = wipe(&app, branch_at(&app, BranchAt::Reply(last)));
    let chats = list_named_by(&app, first, "-e1");
    assert_eq!(task_list(&app, &send_from(newest)), chats);
    let list = task_list(&app, &send_from(heir));
    assert!(list.starts_with(&list_named_by(&app, heir, "-e")), "{list}");
}

#[tokio::test]
async fn a_branch_of_a_wiped_branchs_new_chat_shares_its_task_list() {
    let (_dir, app, [_, _, second, _]) = chat();
    let heir = wipe(&app, branch_at(&app, BranchAt::Message(second)));
    answered(&app, heir);
    let branch = branch_at(&app, BranchAt::Message(heir));
    let list = task_list(&app, &send_from(branch));
    assert_eq!(list, list_named_by(&app, heir, "-e1"));
}

#[tokio::test]
async fn without_a_wipe_every_task_list_keeps_its_name() {
    let (_dir, app, [first, _, second, last]) = chat();
    let list = |from| task_list(&app, &send_from(from));
    let chats = list_named_by(&app, first, "");
    assert_eq!(list(last), chats);

    let at_first = branch_at(&app, BranchAt::Message(first));
    assert_eq!(list(at_first), chats, "a branch at the first message");
    let branch = branch_at(&app, BranchAt::Message(second));
    assert_eq!(list(branch), chats, "a branch at a later message");
    let answer = answered(&app, at_first);
    let inner = branch_at(&app, BranchAt::Message(at_first));
    assert_eq!(list(inner), chats, "a branch of a branch");

    let other = app.store.add_account(&AccountRow {
        id: 0,
        driver: Driver::Claude,
        name: "other".into(),
        bin: None,
        config_dir: Some("/tmp/other".into()),
    });
    let mut moved = send_from(answer);
    moved.options.account_id = Some(other.unwrap());
    assert_eq!(task_list(&app, &moved), format!("{chats}-m{answer}"));

    clear_window(&app, first).unwrap();
    for cut_loose in [at_first, branch, inner] {
        let from = if cut_loose == at_first {
            answer
        } else {
            cut_loose
        };
        assert_eq!(list(from), chats, "{cut_loose} after a clear");
    }
    let cleared = list_named_by(&app, first, "-e1");
    assert_eq!(list(last), cleared);
    let [next, newest] = says_more(&app, last, 1);
    let after = branch_at(&app, BranchAt::Message(next));
    assert_eq!(list(after), cleared, "at the first message after a clear");
    let before = branch_at(&app, BranchAt::Reply(last));
    assert_eq!(list(before), chats, "at a reply from before a clear");
    let itself = branch_at(&app, BranchAt::Reply(last));
    let answer = answered(&app, itself);
    clear_window(&app, itself).unwrap();
    let own = list_named_by(&app, itself, "-e1");
    assert_eq!(list(answer), own, "a branch that was cleared itself");
    clear_window(&app, first).unwrap();
    assert_eq!(list(after), cleared, "cut loose by the second clear");
    assert_eq!(list(before), chats, "from before both clears");
    assert_eq!(list(newest), list_named_by(&app, first, "-e2"));
}

#[tokio::test]
async fn what_the_terminal_said_changes_neither_whose_turn_it_is_nor_the_picks() {
    let by = |writer| WrittenBy {
        writer,
        chat: None,
        reply: None,
    };
    let (chats, bypass) = (Some(by(Writer::Chat)), PermissionMode::Bypass);
    for (written_by, runs_in) in [(chats, PermissionMode::Auto), (None, bypass)] {
        let (_dir, app, [head, _, message, reply]) = chat();
        let project = app.store.list_projects().unwrap().remove(0);
        let home = (app.store).update_project(project.id, None, None, None, Some(&project.path));
        home.unwrap().unwrap();
        mode::set_mode(&app, head, bypass, None).unwrap();
        let mut message = app.store.get_node(message).unwrap().unwrap();
        message.content.written_by = written_by;
        message.content.permission_mode = Some(runs_in);
        message.content.model = Some("haiku".into());
        message.content.effort = Some("low".into());
        app.store.save_node(&message).unwrap();
        let [_, last] = says_more(&app, reply, 0);
        app.store.set_resume_point(last, "a").unwrap();

        let report = NewMessage {
            head,
            by: by(Writer::Clerse),
            about: None,
            text: "helper 1 is done",
            goes_along: false,
            options: &TurnOptions::default(),
            attach: &[],
            schedule: None,
        };
        let taken = Taken {
            head,
            id: app.store.add_message(&report).unwrap(),
            along: vec![],
            counts: Count::Anew,
        };
        let started = message::start_message_turn(&app, taken).unwrap();
        let sent = (app.store.get_node(started.user_node.id).unwrap().unwrap()).content;
        assert_eq!(sent.permission_mode, Some(runs_in));
        let picks = (sent.model.as_deref(), sent.effort.as_deref());
        assert_eq!(picks, (Some("haiku"), Some("low")));
    }
}

#[tokio::test]
async fn a_mode_that_is_set_while_a_message_is_on_its_way_counts_for_it() {
    let (auto, bypass) = (PermissionMode::Auto, PermissionMode::Bypass);
    for (before, now) in [(bypass, auto), (auto, bypass)] {
        let (_dir, app, [head, .., last]) = chat();
        mode::set_mode(&app, head, before, None).unwrap();
        let asked = send_from(last);
        let (mut place, wrong) = find(&app, &asked).unwrap();
        let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
        let mut plan = plan(&app, &place, epoch, &asked).unwrap();
        assert_eq!(plan.mode, before);
        mode::set_mode(&app, head, now, None).unwrap();
        let stored = store_planned(&app, &mut place, &mut plan, asked, &slot).unwrap();
        assert_eq!(stored.user.content.permission_mode, Some(now));
        assert_eq!(
            (plan.mode, plan.setup.purpose),
            (now, Purpose::Chat { mode: now })
        );
    }
}

fn replies(app: &Arc<App>, reply: NodeId) -> TurnSlot {
    let slot = app.claim_turn(None, usize::MAX).unwrap();
    slot.writes(reply);
    slot.starts_agents();
    slot
}

fn start_one(app: &Arc<App>, reply: NodeId) -> Result<TurnSlot, String> {
    let limits = agent_limits(app).unwrap();
    app.claim_agent(reply, limits).map_err(|e| e.message)
}

fn start_some(app: &Arc<App>, reply: NodeId, count: usize) -> Vec<TurnSlot> {
    (0..count).map(|_| start_one(app, reply).unwrap()).collect()
}

fn refused(app: &Arc<App>, reply: NodeId) -> String {
    start_one(app, reply).map(drop).unwrap_err()
}

fn other_chat(app: &App) -> NodeId {
    let project = app.store.list_projects().unwrap()[0].id;
    let head = (app.store).insert_node(
        project,
        None,
        Role::User,
        NodeStatus::Done,
        NodeContent::default(),
    );
    says_more(app, head.unwrap().id, 0)[1]
}

fn limit(app: &App, key: &str, most: u64) {
    app.store.set_setting("global", key, &most.into()).unwrap();
}

const CHAT_FULL: &str =
    "3 agents run already in this chat, the most that can at once: wait until one has ended";
const ALL_FULL: &str =
    "10 agents run already in all chats, the most that can at once: wait until one has ended";

#[tokio::test]
async fn the_eleventh_agent_is_refused_in_any_chat() {
    let (_dir, app, [.., first]) = chat();
    let chats = [first; 5].map(|first| match app.replies().is_empty() {
        true => (first, replies(&app, first)),
        false => {
            let other = other_chat(&app);
            (other, replies(&app, other))
        }
    });
    let [a, b, c, d, e] = chats.each_ref().map(|(reply, _)| *reply);
    let mut running = vec![];
    for (reply, count) in [(a, 3), (b, 3), (c, 3), (d, 1)] {
        running.extend(start_some(&app, reply, count));
    }
    assert_eq!(refused(&app, d), ALL_FULL);
    assert_eq!(refused(&app, e), ALL_FULL);
    assert_eq!(refused(&app, a), CHAT_FULL);
    running.remove(0);
    let _last = start_one(&app, e).unwrap();
    assert_eq!(refused(&app, a), ALL_FULL);
}

#[tokio::test]
async fn two_branches_count_their_agents_apart() {
    let (_dir, app, [_, middle, _, last]) = chat();
    let branch = answered(&app, branch_at(&app, BranchAt::Reply(middle)));
    let _turns = [last, branch].map(|reply| replies(&app, reply));
    let _of_chat = start_some(&app, last, 3);
    let _of_branch = start_some(&app, branch, 3);
    assert_eq!(refused(&app, last), CHAT_FULL);
    assert_eq!(refused(&app, branch), CHAT_FULL);
}

#[tokio::test]
async fn a_retry_counts_the_agents_of_the_reply_it_replaced() {
    let (_dir, app, [.., message, old]) = chat();
    let turn = replies(&app, old);
    let mut ending = start_some(&app, old, 2);
    drop(turn);
    let asked = Request {
        words: Words::Resend(None),
        ..send_from(message)
    };
    let (mut place, wrong) = find(&app, &asked).unwrap();
    let (slot, epoch) = claim(&app, &mut place, wrong).unwrap();
    let mut told = plan(&app, &place, epoch, &asked).unwrap();
    let stored = store(&app, &mut place, &mut told, vec![], &slot).unwrap();
    slot.starts_agents();
    let new = stored.assistant.id;
    let _third = start_one(&app, new).unwrap();
    assert_eq!(refused(&app, new), CHAT_FULL);
    ending.pop();
    start_one(&app, new).unwrap();
}

#[tokio::test]
async fn after_a_clear_the_old_agents_count_in_the_same_chat() {
    let (_dir, app, [.., old]) = chat();
    let turn = replies(&app, old);
    let _ending = start_some(&app, old, 2);
    drop(turn);
    let epoch = clear_window(&app, old).unwrap().session_epoch;
    let [_, new] = says_more(&app, old, epoch);
    let _turn = replies(&app, new);
    let _third = start_one(&app, new).unwrap();
    assert_eq!(refused(&app, new), CHAT_FULL);
}

#[tokio::test]
async fn an_agent_that_could_not_be_stored_frees_its_place() {
    let (_dir, app, [.., reply]) = chat();
    let asked = send_from(reply);
    let (place, _) = find(&app, &asked).unwrap();
    let by = plan(&app, &place, 0, &asked).unwrap().setup;
    let _turn = replies(&app, reply);
    let _two = start_some(&app, reply, 2);
    app.store.hide_table("agents", true);
    let task = AgentTask {
        reply,
        call: "c".into(),
        name: "n".into(),
        task: "t".into(),
        cli: by.cli.clone(),
        by,
        model: None,
        effort: None,
    };
    let failed = start_agent_turn(&app, task).unwrap_err();
    assert_eq!(failed.code, ErrorCode::Internal, "{}", failed.message);
    app.store.hide_table("agents", false);
    let _third = start_one(&app, reply).unwrap();
    assert_eq!(refused(&app, reply), CHAT_FULL);
}

#[tokio::test]
async fn of_two_starts_at_once_one_gets_the_last_place() {
    let (_dir, app, [_, old, _, new]) = chat();
    let other = other_chat(&app);
    let _turns = [old, new, other].map(|reply| replies(&app, reply));
    let last_of = |key: &str, both: [NodeId; 2], full: &str| {
        limit(&app, key, 1);
        for _ in 0..50 {
            let at_once = std::sync::Barrier::new(2);
            let start = |reply| {
                at_once.wait();
                start_one(&app, reply)
            };
            let got = std::thread::scope(|s| {
                let started = both.map(|reply| s.spawn(move || start(reply)));
                started.map(|one| one.join().unwrap())
            });
            let no: Vec<_> = got.iter().filter_map(|one| one.as_ref().err()).collect();
            assert_eq!(no, [full], "{key}");
        }
    };
    let chat_full =
        "1 agent runs already in this chat, the most that can at once: wait until one has ended";
    last_of("max_agents_per_chat", [new, new], chat_full);
    last_of("max_agents_per_chat", [old, new], chat_full);
    limit(&app, "max_agents_per_chat", 3);
    let all_full =
        "1 agent runs already in all chats, the most that can at once: wait until one has ended";
    last_of("max_agents", [new, other], all_full);
}

#[tokio::test]
async fn a_limit_of_two_that_was_set_before_holds_for_all_chats() {
    let (_dir, app, [.., first]) = chat();
    let other = other_chat(&app);
    let _turns = [first, other].map(|reply| replies(&app, reply));
    limit(&app, "max_agents", 2);
    let _two = [first, other].map(|reply| start_one(&app, reply).unwrap());
    for reply in [first, other] {
        assert_eq!(
            refused(&app, reply),
            "2 agents run already in all chats, the most that can at once: wait until one has ended"
        );
    }
}

#[tokio::test]
async fn a_limit_of_none_is_no_reason_to_wait() {
    for (key, says) in [
        (
            "max_agents_per_chat",
            "no agent may start: the user has set the most in one chat to 0",
        ),
        (
            "max_agents",
            "no agent may start: the user has set the most in all chats to 0",
        ),
    ] {
        let (_dir, app, [.., reply]) = chat();
        let _turn = replies(&app, reply);
        limit(&app, key, 0);
        assert_eq!(refused(&app, reply), says);
    }
}

#[tokio::test]
async fn no_agent_starts_while_the_chats_cannot_be_read() {
    let (_dir, app, [.., reply]) = chat();
    let _turn = replies(&app, reply);
    app.store.hide_table("nodes", true);
    let why = refused(&app, reply);
    assert!(why.contains("no such table"), "{why}");
    app.store.hide_table("nodes", false);
    start_one(&app, reply).unwrap();
}
