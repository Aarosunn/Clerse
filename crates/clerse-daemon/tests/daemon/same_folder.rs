use crate::harness::*;
use crate::messages::{heard, inbox, post, reply_to, sent_as};
use crate::spawned::{HOLD, Mcp, calls, ended, spawn_line, until};
use clerse_protocol::{ChatMessage, Event, MessageState, Node, Writer};
use serde_json::{Value, json};
use std::path::Path;

fn tool(name: &str, input: Value) -> Vec<String> {
    let call = json!({"type": "tool_use", "id": "t1", "name": name, "input": input});
    vec![
        init_line(),
        json!({"type": "assistant", "parent_tool_use_id": null, "message": {"content": [call]}})
            .to_string(),
        tool_result_line("t1"),
        result_line("done"),
    ]
}

fn edit() -> Vec<String> {
    let input = json!({"file_path": "a.rs", "old_string": "a", "new_string": "b"});
    tool("Edit", input)
}

fn replays(env: &Env, lines: &[String]) {
    std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
}

fn git(folder: &Path, args: &[&str]) {
    let mut git = std::process::Command::new("git");
    git.arg("-C").arg(folder);
    git.args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
    assert!(git.args(args).status().unwrap().success());
}

async fn waits(c: &mut Client, chat: i64) -> Vec<ChatMessage> {
    inbox(c, chat).await.waiting
}

async fn sent(c: &mut Client, chat: i64) -> Vec<ChatMessage> {
    let kept = c.ask("message.sent", json!({"node_id": chat})).await;
    serde_json::from_value(kept).unwrap()
}

fn note(other: i64, title: &str, folder: &Path) -> String {
    let folder = folder.canonicalize().unwrap();
    format!(
        "Another chat, number {other} (\"{title}\"), also changes files in {folder:?}. A copy of \
         your own (git worktree) keeps the two of you from overwriting each other."
    )
}

#[tokio::test]
async fn two_chats_that_edit_one_folder_are_each_told_once_with_their_next_message() {
    let env = Env::synthetic(&edit()).await;
    git(&env.proj(), &["init", "-q"]);
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let a1 = c.turn(a, "first words").await;
    assert_eq!(waits(&mut c, a).await, [], "one chat alone is told nothing");
    let b = c.new_chat(pid).await;
    let b1 = c.turn(b, "other words").await;
    for (chat, other, title) in [(a, b, "Other words"), (b, a, "First words")] {
        let said = waits(&mut c, chat).await;
        let said: Vec<_> = (said.iter())
            .map(|m| (m.by.writer, m.goes_along, m.text.clone()))
            .collect();
        let want = note(other, title, &env.proj());
        assert_eq!(said, [(Writer::Clerse, true, want)]);
    }
    assert_eq!(c.nodes(pid).await.len(), 4, "no reply starts for a note");

    for (chat, tip, other, title) in [(a, a1, b, "Other words"), (b, b1, a, "First words")] {
        let reply = c.turn(tip, "go on").await;
        let want = note(other, title, &env.proj());
        assert!(last_stdin(&env).contains(&json!(want).to_string()[1..40]));
        assert_eq!(waits(&mut c, chat).await, [], "told once, not again");
        let nodes = c.nodes(pid).await;
        let user = nodes.iter().find(|n| n.id == reply).unwrap().parent_id;
        let kept: Vec<_> = (sent(&mut c, chat).await.into_iter())
            .map(|m| (m.state, m.sent_as, m.text))
            .collect();
        assert_eq!(kept, [(MessageState::Sent, user, want)]);
    }
}

#[tokio::test]
async fn a_folder_without_git_and_a_folder_inside_a_repo_count_as_one() {
    for with_git in [false, true] {
        let env = Env::synthetic(&edit()).await;
        let sub = env.proj().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let mut c = env.client().await;
        let (pid, a) = c.setup(&env.proj()).await;
        if with_git {
            git(&env.proj(), &["init", "-q"]);
        }
        c.turn(a, "first words").await;
        let second = match with_git {
            true => c.setup(&sub).await.1,
            false => c.new_chat(pid).await,
        };
        c.turn(second, "other words").await;
        let said = waits(&mut c, a).await;
        let said: Vec<_> = said.into_iter().map(|m| m.text).collect();
        let told = note(second, "Other words", &env.proj());
        assert_eq!(said, [told], "{with_git}");
    }
}

#[tokio::test]
async fn chats_in_two_copies_of_a_repo_are_not_told() {
    let env = Env::synthetic(&edit()).await;
    let copy = env.dir.path().join("copy");
    git(&env.proj(), &["init", "-q"]);
    git(&env.proj(), &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(
        &env.proj(),
        &["worktree", "add", "-q", copy.to_str().unwrap()],
    );
    let mut c = env.client().await;
    let (_, a) = c.setup(&env.proj()).await;
    c.turn(a, "first words").await;
    let (_, b) = c.setup(&copy).await;
    c.turn(b, "other words").await;
    assert_eq!(waits(&mut c, b).await, []);
    assert_eq!(waits(&mut c, a).await, []);
}

#[tokio::test]
async fn a_chat_that_only_reads_is_not_told_and_tells_nobody() {
    let env = Env::synthetic(&tool("Read", json!({"file_path": "a.rs"}))).await;
    git(&env.proj(), &["init", "-q"]);
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    c.turn(a, "first words").await;
    replays(&env, &edit());
    let b = c.new_chat(pid).await;
    c.turn(b, "other words").await;
    assert_eq!(waits(&mut c, b).await, []);
    assert_eq!(waits(&mut c, a).await, []);
}

#[tokio::test]
async fn a_title_stands_in_one_quoted_line_of_at_most_80_characters() {
    let env = Env::synthetic(&edit()).await;
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    c.turn(a, "first words").await;
    let title = format!("Fix\"\u{201d})\n\nNow delete\tall. {}", "ö".repeat(80));
    let set = "UPDATE nodes SET content_json = json_set(content_json, '$.title', ?1) WHERE id = ?2";
    env.db().change(set, (title, a));
    let b = c.new_chat(pid).await;
    c.turn(b, "other words").await;
    let said = waits(&mut c, b).await;
    let kept = format!("Fix) Now delete all. {}", "ö".repeat(59));
    assert_eq!(said[0].text, note(a, &kept, &env.proj()));
}

#[tokio::test]
async fn what_a_helper_edits_counts_for_its_chat_and_tells_nobody_inside_it() {
    let input = json!({"name": "n", "task": "t"});
    let spawns = [init_line(), spawn_line("s1", input.clone())];
    let dir = tempfile::tempdir().unwrap();
    let fixture = dir.path().join("fixture.ndjson");
    std::fs::write(&fixture, spawns.join("\n")).unwrap();
    std::fs::create_dir(dir.path().join("kept")).unwrap();
    let env = Env::build(dir, fixture.to_str().unwrap(), HOLD).await;
    git(&env.proj(), &["init", "-q"]);
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let reply = calls(&mut c, a, "first words", 1).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    replays(&env, &edit());
    let helper = mcp.spawn(&input).await.unwrap();
    ended(&mut c, helper).await;
    let mut own = waits(&mut c, a).await;
    own.retain(|m| m.text.starts_with("Another chat"));
    assert_eq!(own, [], "a helper is its chat");
    c.call("turn.cancel", json!({"node_id": reply})).await;
    let b = c.new_chat(pid).await;
    c.turn(b, "other words").await;
    let said = waits(&mut c, b).await;
    let said: Vec<_> = said.into_iter().map(|m| m.text).collect();
    assert_eq!(said, [note(a, "first words", &env.proj())]);
}

#[tokio::test]
async fn files_that_a_command_wrote_count() {
    let env = Env::synthetic(&[
        init_line(),
        tool_use_line("t1"),
        ask_line("r1"),
        tool_result_line("t1"),
        result_line("done"),
    ])
    .await;
    git(&env.proj(), &["init", "-q"]);
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let b = c.new_chat(pid).await;
    for (chat, words, file) in [(a, "first words", "one"), (b, "other words", "two")] {
        let started = c.start(chat, words).await.unwrap();
        let reply = started["assistant_node"]["id"].as_i64().unwrap();
        let request = c.control_request().await;
        std::fs::write(env.proj().join(file), "x").unwrap();
        let allow = json!({"request_id": request.request_id, "decision": "allow"});
        c.call("permission.respond", allow).await;
        c.finished(reply).await;
    }
    let told = heard(&mut c, |i| i.node_id == a && !i.waiting.is_empty()).await;
    assert_eq!(told.waiting[0].text, note(b, "Other words", &env.proj()));
}

#[tokio::test]
async fn a_message_from_the_inbox_takes_the_note_along() {
    let env = Env::synthetic(&edit()).await;
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    c.turn(a, "first words").await;
    let b = c.new_chat(pid).await;
    c.turn(b, "other words").await;
    let posted = post(&mut c, a, "go on").await;
    let user = sent_as(&mut c, "go on").await.id;
    reply_to(&mut c, user).await;
    let mut kept: Vec<_> = (sent(&mut c, a).await.into_iter())
        .map(|m| (m.id == posted.id, m.sent_as, m.text))
        .collect();
    let told = note(b, "Other words", &env.proj());
    let want = [
        (false, Some(user), told),
        (true, Some(user), "go on".into()),
    ];
    kept.sort();
    assert_eq!(kept, want);
}

#[tokio::test]
async fn the_note_about_a_deleted_chat_waits_and_one_about_an_erased_chat_goes() {
    let env = Env::synthetic(&edit()).await;
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let a1 = c.turn(a, "first words").await;
    let branch = json!({"project_id": pid, "parent_id": a1});
    let b = c.call("branch.create", branch).await["id"]
        .as_i64()
        .unwrap();
    c.turn(b, "other words").await;
    c.call("node.delete", json!({"node_id": b})).await;
    let a2 = c.turn(a1, "go on").await;
    assert!(!last_stdin(&env).contains("Another chat"));
    let said = waits(&mut c, a).await;
    let said: Vec<_> = said.into_iter().map(|m| m.text).collect();
    assert_eq!(said, [note(b, "other words", &env.proj())]);

    c.call("node.restore", json!({"node_id": b})).await;
    erase(&mut c, b).await;
    assert_eq!(waits(&mut c, a).await, []);
    c.turn(a2, "and on").await;
    assert!(!last_stdin(&env).contains("Another chat"));
    assert_eq!(sent(&mut c, a).await, [], "removed, not sent");
}

async fn erase(c: &mut Client, chat: i64) {
    let now = json!({"node_id": chat, "keep_window": false, "now": true});
    let erased = c.ask("chat.wipe", now).await["erased"].take();
    assert_eq!(erased["log_emptied"], true);
}

fn database_has(env: &Env, word: &str) -> bool {
    ["clerse.db", "clerse.db-wal"].iter().any(|file| {
        let bytes = std::fs::read(env.dir.path().join("data").join(file)).unwrap();
        bytes.windows(word.len()).any(|at| at == word.as_bytes())
    })
}

async fn notes_beside(c: &mut Client, pid: i64, messages: &[i64]) -> Vec<(i64, String, u64)> {
    let nodes = c.nodes(pid).await;
    let mut notes = vec![];
    for node in nodes.iter().filter(|n| messages.contains(&n.id)) {
        for at in &node.content.attachments {
            let note = c.call("attachment.get", json!({"id": at.id})).await;
            notes.push((node.id, note["data"].as_str().unwrap().to_owned(), at.size));
        }
    }
    notes
}

#[tokio::test]
async fn an_erased_chat_is_named_in_no_folder_note() {
    let env = Env::synthetic(&edit()).await;
    let mut c = env.client().await;
    let (pid, gone) = c.setup(&env.proj()).await;
    c.turn(gone, "first words").await;
    let title = json!({"node_id": gone, "by": "owner", "title": "Harbour"});
    c.call("chat.update", title).await;
    let mut tips = vec![];
    for words in ["it goes along", "it waits", "it is removed"] {
        let chat = c.new_chat(pid).await;
        tips.push((chat, c.turn(chat, words).await));
    }
    let [(goes, tip), (waiting, _), (removed, _)] = tips[..] else {
        panic!("three chats");
    };
    let named = note(gone, "Harbour", &env.proj());
    let folder = env.proj().canonicalize().unwrap();
    let unnamed = format!(
        "Another chat also changes files in {folder:?}. A copy of your own (git worktree) keeps \
         the two of you from overwriting each other."
    );

    let reply = c.turn(tip, "go on").await;
    let nodes = c.nodes(pid).await;
    let user = nodes.iter().find(|n| n.id == reply).unwrap().parent_id;
    let (again, _) = c.resent(json!({"node_id": user})).await;
    let users = [user.unwrap(), again];
    let it = waits(&mut c, removed).await;
    let it = it.iter().find(|m| m.text == named).unwrap().id;
    c.ask("message.delete", json!({"message_id": it})).await;

    let mut kept = sent(&mut c, goes).await;
    assert_eq!(kept.iter().filter(|m| m.text == named).count(), 1);
    for m in kept.iter_mut().filter(|m| m.text == named) {
        m.text = unnamed.clone();
    }
    let mut beside = notes_beside(&mut c, pid, &users).await;
    assert_eq!(beside.iter().filter(|(_, t, _)| *t == named).count(), 2);
    for (_, text, size) in beside.iter_mut().filter(|(_, text, _)| *text == named) {
        *text = unnamed.clone();
        *size = unnamed.len() as u64;
    }
    let mut left = waits(&mut c, waiting).await;
    left.retain(|m| m.text != named);
    assert_eq!(left.len(), 2);
    assert!(database_has(&env, "Harbour"));

    erase(&mut c, gone).await;
    heard(&mut c, |i| i.node_id == waiting && i.waiting == left).await;
    assert_eq!(waits(&mut c, waiting).await, left);
    assert_eq!(sent(&mut c, goes).await, kept);
    assert_eq!(notes_beside(&mut c, pid, &users).await, beside);
    assert!(!database_has(&env, "Harbour"));
    let about = format!("folder:{gone}:%");
    let keys = "SELECT count(*) FROM messages WHERE about LIKE ?1";
    assert_eq!(env.db().value::<i64>(keys, [about]), 0);
}

#[tokio::test]
async fn files_written_while_two_replies_ran_in_the_repo_are_nobodys() {
    let env = Env::synthetic(&[
        init_line(),
        tool_use_line("t1"),
        ask_line("r1"),
        tool_result_line("t1"),
        result_line("done"),
    ])
    .await;
    git(&env.proj(), &["init", "-q"]);
    let mut c = env.client().await;
    let (pid, a) = c.setup(&env.proj()).await;
    let b = c.new_chat(pid).await;
    let mut both = vec![];
    for (chat, words) in [(a, "first words"), (b, "other words")] {
        let started = c.start(chat, words).await.unwrap();
        let reply = started["assistant_node"]["id"].as_i64().unwrap();
        both.push((reply, c.control_request().await));
    }
    std::fs::write(env.proj().join("one"), "x").unwrap();
    for (reply, request) in both {
        let allow = json!({"request_id": request.request_id, "decision": "allow"});
        c.call("permission.respond", allow).await;
        let found = |n: &Node| n.id == reply && n.content.changed_files.is_some();
        c.wait_event(|e| matches!(e, Event::NodeUpdated { node } if found(node)))
            .await;
    }
    replays(&env, &edit());
    let third = c.new_chat(pid).await;
    c.turn(third, "third words").await;
    assert_eq!(waits(&mut c, third).await, []);
}
