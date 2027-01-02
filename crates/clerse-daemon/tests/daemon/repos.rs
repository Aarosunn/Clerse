use crate::accounts::second_account;
use crate::folder::{add_hook, say_about};
use crate::harness::*;
use crate::send_message::{asks_of, call_of};
use crate::spawned::{HOLD, Mcp, calls, chat, spawn_line, until};
use clerse_protocol::{Event, NodeStatus, OpeningOutcome, Outcome, PermissionRequest};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(crate) fn folders<const N: usize>(env: &Env, names: [&str; N]) -> [PathBuf; N] {
    let dir = env.dir.path().canonicalize().unwrap();
    names.map(|name| {
        let folder = dir.join(name);
        std::fs::create_dir(&folder).unwrap();
        folder
    })
}

fn chat_with(chat: i64, repos: &[&PathBuf]) -> Value {
    let repos: Vec<_> = (repos.iter())
        .map(|path| json!({"path": path, "there": true}))
        .collect();
    json!({"chat_id": chat, "repos": repos})
}

pub(crate) fn named(node: i64, path: &Path) -> Value {
    json!({"node_id": node, "path": path})
}

pub(crate) async fn blank(c: &mut Client) -> i64 {
    let project = c.ask("project.create", json!({})).await["id"].clone();
    c.ask("events.subscribe", json!({"project_id": project}))
        .await;
    project.as_i64().unwrap()
}

pub(crate) async fn made(c: &mut Client, project: i64, repos: Value) -> i64 {
    let with = json!({"project_id": project, "repos": repos});
    c.ask("branch.create", with).await["id"].as_i64().unwrap()
}

async fn listed(c: &mut Client, project: i64) -> Value {
    c.ask("repo.list", json!({"project_id": project})).await
}

async fn repos_of(c: &mut Client, project: i64, chat: i64) -> Value {
    let all = listed(c, project).await;
    let all = all.as_array().unwrap();
    let its: Vec<_> = all.iter().filter(|of| of["chat_id"] == chat).collect();
    assert_eq!(its.len(), 1, "{all:?}");
    its[0].clone()
}

async fn refused(c: &mut Client, method: &str, params: Value) -> String {
    let (code, why) = c.try_ask(method, params).await.unwrap_err();
    assert_eq!(code, "bad_request", "{why}");
    why
}

async fn end_mark(by: &mut Client) {
    by.ask("collection.add", json!({"name": "the end"})).await;
}

async fn told_until_the_mark(c: &mut Client) -> Vec<Value> {
    let mut told = vec![];
    loop {
        let event = json!(c.wait_event(|_| true).await);
        if event["event"] == "collections_updated" {
            return told;
        }
        if event["event"] == "chat_repos_updated" {
            told.push(event["chat"].clone());
        }
    }
}

#[tokio::test]
async fn without_the_first_repo_the_second_is_first_and_the_projects_windows_hear_it() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let (mut same, mut other) = (env.client().await, env.client().await);
    same.ask("events.subscribe", json!({"project_id": project}))
        .await;
    blank(&mut other).await;
    let chat = c.new_chat(project).await;
    assert_eq!(listed(&mut c, project).await, json!([chat_with(chat, &[])]));

    let one = chat_with(chat, &[&a]);
    let both = chat_with(chat, &[&a, &b]);
    let second = chat_with(chat, &[&b]);
    assert_eq!(c.ask("repo.add", named(chat, &a)).await, one);
    assert_eq!(c.ask("repo.add", named(chat, &b)).await, both);
    assert_eq!(c.ask("repo.remove", named(chat, &a)).await, second);
    assert_eq!(listed(&mut same, project).await, json!([second]));
    end_mark(&mut c).await;
    let told = told_until_the_mark(&mut same).await;
    assert_eq!(told, [one, both, second]);
    let elsewhere = told_until_the_mark(&mut other).await;
    assert_eq!(elsewhere, [Value::Null; 0]);
}

#[tokio::test]
async fn what_is_there_already_is_not_added_and_the_clerse_folder_never_is() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    let link = b.join("link");
    std::os::unix::fs::symlink(&a, &link).unwrap();
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    let home = c.ask("project.list", json!({})).await[0]["home"].clone();
    let first = env.proj().canonicalize().unwrap();
    c.ask("repo.add", named(chat, &a)).await;

    let want = chat_with(chat, &[&first, &a]);
    for again in [&a, &link, &env.proj()] {
        assert_eq!(c.ask("repo.add", named(chat, again)).await, want);
    }
    let unknown = c.ask("repo.remove", named(chat, &b)).await;
    assert_eq!(unknown, want, "removing what is not in the list");
    let home = PathBuf::from(home.as_str().unwrap());
    for no_repo in [&home, &b.join("gone")] {
        let why = refused(&mut c, "repo.add", named(chat, no_repo)).await;
        assert!(why.contains(no_repo.to_str().unwrap()), "{why}");
        let with = json!({"project_id": project, "repos": [a, no_repo]});
        refused(&mut c, "branch.create", with).await;
    }
    for method in ["repo.add", "repo.remove"] {
        let nobody = c.try_ask(method, named(99, &a)).await;
        assert_eq!(nobody.unwrap_err().0, "not_found");
    }
    let nowhere = c.try_ask("repo.list", json!({"project_id": 99})).await;
    assert_eq!(nowhere.unwrap_err().0, "not_found");
    assert_eq!(listed(&mut c, project).await, json!([want]), "no new chat");
    end_mark(&mut env.client().await).await;
    let told = told_until_the_mark(&mut c).await;
    assert_eq!(told, [want], "only what changed is told");
}

#[tokio::test]
async fn a_new_chat_takes_the_repos_of_the_chat_sent_in_last() {
    let env = Env::new("allow").await;
    let [a, b, d] = folders(&env, ["a", "b", "d"]);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let first = c.new_chat(project).await;
    assert_eq!(
        repos_of(&mut c, project, first).await,
        chat_with(first, &[]),
        "a blank project's first chat"
    );
    let looked_at = made(&mut c, project, json!([d])).await;
    c.turn(looked_at, "one").await;
    for repo in [&b, &a] {
        c.ask("repo.add", named(first, repo)).await;
    }
    c.turn(first, "two").await;
    let unsent = made(&mut c, project, json!([d])).await;
    for chat in [unsent, looked_at] {
        let look = json!({"project_id": project, "node_id": chat});
        c.ask("canvas.show", look).await;
    }
    let new = c.new_chat(project).await;
    let its = repos_of(&mut c, project, new).await;
    assert_eq!(its, chat_with(new, &[&b, &a]));

    let mut other = env.client().await;
    let (project, opened_for) = other.setup(&env.proj()).await;
    let folder = env.proj().canonicalize().unwrap();
    let its = repos_of(&mut other, project, opened_for).await;
    assert_eq!(its, chat_with(opened_for, &[&folder]), "another canvas");
    let none = other.ask("repo.remove", named(opened_for, &folder)).await;
    assert_eq!(none, chat_with(opened_for, &[]));
    other.turn(opened_for, "hi").await;
    let new = other.new_chat(project).await;
    let its = repos_of(&mut other, project, new).await;
    assert_eq!(its, chat_with(new, &[]), "as the one before");
}

#[tokio::test]
async fn a_new_chat_gets_the_repos_it_is_made_with() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    let new = made(&mut c, project, json!([b, a, b])).await;
    let its = repos_of(&mut c, project, new).await;
    assert_eq!(its, chat_with(new, &[&b, &a]));
    let none = made(&mut c, project, json!([])).await;
    let its = repos_of(&mut c, project, none).await;
    assert_eq!(its, chat_with(none, &[]));

    let reply = c.turn(chat, "hi").await;
    for at in [json!({"parent_id": reply}), json!({"message_id": chat})] {
        let mut branch = json!({"project_id": project, "repos": [a]});
        (branch.as_object_mut().unwrap()).extend(at.as_object().unwrap().clone());
        let why = refused(&mut c, "branch.create", branch).await;
        assert!(why.contains("repos"), "{why}");
    }
}

#[tokio::test]
async fn a_branch_has_its_chats_repos_and_a_copy_of_them_once_clear_cuts_it_loose() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    let folder = env.proj().canonicalize().unwrap();
    let reply = c.turn(chat, "hi").await;
    let branch = json!({"project_id": project, "parent_id": reply});
    let branch = c.ask("branch.create", branch).await["id"].as_i64().unwrap();
    let beside = json!({"project_id": project, "message_id": chat});
    let beside = c.ask("branch.create", beside).await["id"].as_i64().unwrap();
    c.ask("repo.add", named(branch, &a)).await;
    let both = c.ask("repo.add", named(beside, &b)).await;
    assert_eq!(both, chat_with(chat, &[&folder, &a, &b]));
    assert_eq!(listed(&mut c, project).await, json!([both]));

    c.ask("chat.clear", json!({"node_id": chat})).await;
    c.ask("repo.remove", named(branch, &folder)).await;
    c.ask("repo.remove", named(chat, &a)).await;
    let all = json!([
        chat_with(chat, &[&folder, &b]),
        chat_with(branch, &[&a, &b]),
        chat_with(beside, &[&folder, &a, &b]),
    ]);
    assert_eq!(listed(&mut c, project).await, all);
}

#[tokio::test]
async fn a_folder_that_was_moved_away_is_not_there_and_can_be_removed() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = made(&mut c, project, json!([a, b])).await;
    let away = a.with_file_name("away");
    std::fs::rename(&a, &away).unwrap();
    let gone = json!({"chat_id": chat, "repos": [
        {"path": a, "there": false}, {"path": b, "there": true}]});
    assert_eq!(listed(&mut c, project).await, json!([gone]));
    std::fs::rename(&away, &a).unwrap();
    let back = listed(&mut c, project).await;
    assert_eq!(back, json!([chat_with(chat, &[&a, &b])]));
    std::fs::rename(&a, &away).unwrap();
    let left = c.ask("repo.remove", named(chat, &a)).await;
    assert_eq!(left, chat_with(chat, &[&b]));
}

#[tokio::test]
async fn a_message_keeps_the_repos_it_was_sent_with() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    let folder = env.proj().canonicalize().unwrap();
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    let one = c.turn(chat, "one").await;
    c.ask("repo.add", named(chat, &a)).await;
    let two = c.turn(one, "two").await;
    c.ask("repo.add", named(chat, &b)).await;
    c.resent(json!({"node_id": chat})).await;

    let nodes = c.ask("node.list", json!({"project_id": project})).await;
    let nodes = nodes.as_array().unwrap();
    let sent_with = |is: &dyn Fn(&Value) -> bool| {
        let found: Vec<_> = nodes.iter().filter(|n| is(n)).collect();
        assert_eq!(found.len(), 1);
        found[0]["content"]["repos"].clone()
    };
    assert_eq!(sent_with(&|n| n["id"] == chat), json!([folder]));
    let last = nodes.iter().find(|n| n["id"] == two).unwrap();
    let last = sent_with(&|n| n["id"] == last["parent_id"]);
    assert_eq!(last, json!([folder, a]), "after an add");
    let again = sent_with(&|n| n["content"]["resend_of"] == chat);
    assert_eq!(again, json!([folder, a, b]), "a retry");
    let replies: Vec<_> = nodes.iter().filter(|n| n["role"] == "assistant").collect();
    assert_eq!(replies.len(), 3);
    assert!(replies.iter().all(|n| n["content"]["repos"].is_null()));
}

#[tokio::test]
async fn an_agent_opens_a_chat_with_its_repos_or_with_the_one_it_names() {
    let text = |folder: &Value| json!({"text": format!("in {folder}"), "folder": folder});
    let env = chat(&[init_line()], HOLD).await;
    let [a, b, d, w] = folders(&env, ["a", "b", "d", "w"]);
    let like_this = json!({"text": "like this one"});
    let [one, workspace, unknown] = [&b, &w, &d].map(|folder| text(&json!(folder)));
    let asked = [&like_this, &one, &workspace, &unknown];
    let lines = asked.map(|input| call_of("open_chat", &input["text"].to_string(), input));
    let lines = [&[init_line()][..], &lines].concat();
    std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();

    let mut c = env.client().await;
    let elsewhere = c.ask("project.add", json!({"path": w})).await["id"].clone();
    let elsewhere = elsewhere.as_i64().unwrap();
    let (project, _) = c.setup(&env.proj()).await;
    let from = made(&mut c, project, json!([a, b])).await;
    calls(&mut c, from, "go", 4).await;
    let later = made(&mut c, project, json!([])).await;
    calls(&mut c, later, "go", 4).await;

    let mut mcp = Mcp::start(&env.argv(0)).await;
    for (input, project, want) in [
        (like_this, project, vec![&a, &b]),
        (one, project, vec![&b]),
        (workspace, elsewhere, vec![&w]),
    ] {
        let new = mcp.call("open_chat", input).await.unwrap();
        let new = new["chat"].as_i64().unwrap();
        let its = repos_of(&mut c, project, new).await;
        assert_eq!(its, chat_with(new, &want));
    }
    let why = mcp.call("open_chat", unknown).await.unwrap_err();
    let known = format!("Clerse has no folder {}", d.display());
    assert!(why.contains(&known), "{why}");
}

fn starts_in(asked: &PermissionRequest) -> Option<(String, Vec<String>)> {
    match &asked.opens.as_ref().unwrap().outcome {
        OpeningOutcome::Starts { folder, repos, .. } => Some((folder.clone()?, repos.clone())),
        OpeningOutcome::Nothing { .. } => None,
    }
}

#[tokio::test]
async fn the_card_names_the_repo_a_chat_opens_with() {
    let env = chat(&[init_line()], HOLD).await;
    let [a] = folders(&env, ["a"]);
    let input = json!({"text": "look", "folder": a});
    let lines = [
        init_line(),
        call_of("open_chat", "t", &input),
        asks_of("open_chat", "t", &input),
    ];
    std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
    note_folders(&env);
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    let from = made(&mut c, project, json!([a])).await;
    c.start(from, "go").await.unwrap();
    let asked = c.control_request().await;
    let place = (a.to_str().unwrap().to_owned(), vec![]);
    assert_eq!(starts_in(&asked), Some(place));
    let yes = json!({"request_id": asked.request_id, "decision": "allow"});
    c.ask("permission.respond", yes).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    mcp.call("open_chat", input).await.unwrap();
    until("both work", || noted_folders(&env).len() == 2).await;
    assert_eq!(noted_folders(&env)[1], a);
}

#[tokio::test]
async fn an_agent_may_name_a_repo_by_the_link_the_user_added_it_by() {
    let env = chat(&[init_line()], HOLD).await;
    let [a, b] = folders(&env, ["a", "b"]);
    let [to_a, to_b] = ["to a", "to b"].map(|name| env.dir.path().join(name));
    std::os::unix::fs::symlink(&a, &to_a).unwrap();
    std::os::unix::fs::symlink(&b, &to_b).unwrap();
    let [known, unknown] = [&to_a, &to_b].map(|link| json!({"text": link, "folder": link}));
    let lines = [
        init_line(),
        call_of("open_chat", "known", &known),
        call_of("open_chat", "unknown", &unknown),
    ];
    std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
    let mut c = env.client().await;
    let (project, from) = c.setup(&env.proj()).await;
    c.ask("repo.add", named(from, &to_a)).await;
    calls(&mut c, from, "go", 2).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let new = mcp.call("open_chat", known).await.unwrap()["chat"].clone();
    let new = new.as_i64().unwrap();
    let its = repos_of(&mut c, project, new).await;
    assert_eq!(its, chat_with(new, &[&a]));
    let why = mcp.call("open_chat", unknown).await.unwrap_err();
    let as_asked = format!("Clerse has no folder {}", to_b.display());
    assert!(why.contains(&as_asked), "{why}");
}

#[tokio::test]
async fn a_link_that_is_turned_while_the_card_waits_opens_nothing() {
    let link_to = |to: &Path, link: &Path| {
        let new = link.with_extension("new");
        std::os::unix::fs::symlink(to, &new).unwrap();
        std::fs::rename(new, link).unwrap();
    };
    for (shown, turned) in [
        ("repo", "workspace"),
        ("workspace", "repo"),
        ("unknown", "workspace"),
        ("repo", "repo"),
    ] {
        let env = chat(&[init_line()], HOLD).await;
        let [repo, workspace, _] = folders(&env, ["repo", "workspace", "unknown"]);
        let link = env.dir.path().join("link");
        link_to(&repo.with_file_name(shown), &link);
        let input = json!({"text": "look", "folder": link});
        let lines = [
            init_line(),
            call_of("open_chat", "t", &input),
            asks_of("open_chat", "t", &input),
        ];
        std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
        let mut c = env.client().await;
        let theirs = c.ask("project.add", json!({"path": workspace})).await["id"].clone();
        let theirs = theirs.as_i64().unwrap();
        let (project, _) = c.setup(&env.proj()).await;
        let from = made(&mut c, project, json!([repo])).await;
        let before = [listed(&mut c, project).await, listed(&mut c, theirs).await];
        c.start(from, "go").await.unwrap();
        let asked = c.control_request().await;
        let real = repo.with_file_name(shown).to_str().unwrap().to_owned();
        let place = (shown != "unknown").then(|| (real, vec![]));
        assert_eq!(starts_in(&asked), place, "{shown}");

        link_to(&repo.with_file_name(turned), &link);
        let yes = json!({"request_id": asked.request_id, "decision": "allow"});
        c.ask("permission.respond", yes).await;
        let mut mcp = Mcp::start(&env.argv(0)).await;
        let opened = mcp.call("open_chat", input).await;
        if shown == turned {
            opened.unwrap();
            continue;
        }
        let why = opened.unwrap_err();
        assert!(why.contains("after the user was asked"), "{why}");
        let now = [listed(&mut c, project).await, listed(&mut c, theirs).await];
        assert_eq!(now, before, "no new chat");
    }
}

pub(crate) fn note_folders(env: &Env) {
    let cli = env.dir.path().join("claude.sh");
    let script = std::fs::read_to_string(&cli).unwrap();
    let notes = "#!/bin/sh\npwd >> \"$0.folders\"\n";
    std::fs::write(&cli, script.replacen("#!/bin/sh\n", notes, 1)).unwrap();
}

fn noted_folders(env: &Env) -> Vec<PathBuf> {
    let noted = std::fs::read_to_string(env.dir.path().join("claude.sh.folders"));
    noted.unwrap().lines().map(PathBuf::from).collect()
}

#[tokio::test]
async fn no_cli_is_started_with_anything_else_because_of_the_repos() {
    let env = Env::new("allow").await;
    let [a] = folders(&env, ["a"]);
    note_folders(&env);
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    env.db()
        .run("UPDATE projects SET home = NULL, rules_go = 'repo'");
    c.turn(chat, "hi").await;
    for repos in [json!([a]), json!([])] {
        let chat = made(&mut c, project, repos).await;
        c.turn(chat, "hi").await;
    }
    let its_own_key = " --mcp-config ";
    let started = [0, 1, 2].map(|n| {
        let argv = env.argv(n);
        argv.split_once(its_own_key).unwrap().0.to_owned()
    });
    let without_repos = [
        "--input-format",
        "--output-format",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "--thinking-display",
        "--forward-subagent-text",
        "--tools",
        "--permission-mode",
        "--settings",
        "--append-system-prompt",
        "--name",
    ];
    assert_eq!(flags_of(&started[0]), without_repos);
    assert_eq!(started[1..], [started[0].clone(), started[0].clone()]);
    let folder = env.proj().canonicalize().unwrap();
    let home = home_of(&mut c, project).await;
    assert_eq!(noted_folders(&env), [folder, a, home]);
}

#[tokio::test]
async fn a_repo_that_is_added_by_a_window_that_leaves_is_told_to_the_others() {
    let env = Env::new("allow").await;
    let [a] = folders(&env, ["a"]);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = c.new_chat(project).await;
    let mut leaves = env.client().await;
    let add = json!({"id": 9, "method": "repo.add", "params": named(chat, &a)});
    let sent = format!("{add}\n");
    tokio::io::AsyncWriteExt::write_all(&mut leaves.wr, sent.as_bytes())
        .await
        .unwrap();
    drop(leaves);
    let told = |e: &Event| json!(e)["event"] == "chat_repos_updated";
    let told = json!(c.wait_event(told).await);
    assert_eq!(told["chat"], chat_with(chat, &[&a]));
}

async fn home_of(c: &mut Client, project: i64) -> PathBuf {
    let all = c.ask("project.list", json!({})).await;
    let its = all.as_array().unwrap().iter().find(|p| p["id"] == project);
    PathBuf::from(its.unwrap()["home"].as_str().expect("a folder in Clerse"))
}

pub(crate) fn last_start(env: &Env) -> (PathBuf, String) {
    let folders = noted_folders(env);
    let last = folders.len() - 1;
    (folders[last].clone(), env.argv(last))
}

async fn sent_with(c: &mut Client, project: i64, reply: i64) -> Vec<String> {
    let nodes = c.nodes(project).await;
    let reply = nodes.iter().find(|n| n.id == reply).unwrap();
    assert_eq!(reply.status, NodeStatus::Done, "{:?}", reply.content.error);
    assert!(!reply.content.resume_fallback);
    let message = nodes.iter().find(|n| Some(n.id) == reply.parent_id);
    let repos = message.unwrap().content.repos.clone();
    repos.expect("a message names its repos")
}

fn texts(repos: &[&PathBuf]) -> Vec<String> {
    repos.iter().map(|p| p.to_str().unwrap().into()).collect()
}

#[tokio::test]
async fn a_chat_goes_to_its_first_repo_with_a_copy_and_on_from_there_in_that_session() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    note_folders(&env);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let home = home_of(&mut c, project).await;
    let chat = c.new_chat(project).await;
    let mut reply = c.turn(chat, "one").await;
    assert_eq!(last_start(&env).0, home);
    let mut efforts = ["low", "high"].into_iter().cycle();
    let mut effort = "medium";
    for (n, (change, repos, works_in, is_copy)) in [
        (Some(("repo.add", &a)), &[&a][..], &a, true),
        (None, &[&a], &a, false),
        (Some(("repo.add", &b)), &[&a, &b], &a, false),
        (Some(("repo.remove", &a)), &[&b], &b, true),
        (None, &[&b], &b, false),
        (Some(("repo.remove", &b)), &[], &home, true),
        (None, &[], &home, false),
    ]
    .into_iter()
    .enumerate()
    {
        let session = sid_of(&c.nodes(project).await, reply);
        match change {
            Some((method, repo)) => drop(c.ask(method, named(chat, repo)).await),
            None => effort = efforts.next().unwrap(),
        }
        (_, reply) = c.turn_with(reply, "on", json!({"effort": effort})).await;
        let (folder, argv) = last_start(&env);
        assert_eq!(spawns(&env), n + 2, "a process of its own: {change:?}");
        assert_eq!(&folder, works_in, "{change:?}");
        assert!(argv.contains(&format!("--resume {session} ")), "{argv}");
        assert_eq!(argv.contains("--fork-session"), is_copy, "{change:?}");
        let its = sent_with(&mut c, project, reply).await;
        assert_eq!(its, texts(repos), "{change:?}");
    }
}

#[tokio::test]
async fn a_chat_from_before_that_loses_its_only_repo_goes_on_in_a_new_clerse_folder() {
    let env = Env::new("allow").await;
    note_folders(&env);
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    env.db()
        .run("UPDATE projects SET home = NULL, rules_go = 'repo'");
    let folder = env.proj().canonicalize().unwrap();
    let one = c.turn(chat, "one").await;
    assert_eq!(last_start(&env).0, folder);
    let project_now = c.ask("project.list", json!({})).await[0].clone();
    assert!(project_now["home"].is_null(), "{project_now}");

    c.ask("repo.remove", named(chat, &folder)).await;
    let mut other = env.client().await;
    let two = c.turn(one, "two").await;
    let home = home_of(&mut c, project).await;
    let (works_in, argv) = last_start(&env);
    assert_eq!(works_in, home);
    assert!(argv.contains("--fork-session"), "{argv}");
    assert!(home.starts_with(env.clerse_home()) && home.is_dir());
    assert_eq!(sent_with(&mut c, project, two).await, texts(&[]));
    let told = |e: &Event| matches!(e, Event::ProjectUpdated { project: p } if p.home.is_some());
    other.wait_event(told).await;
    c.turn_with(two, "three", json!({"effort": "low"})).await;
    let (works_in, argv) = last_start(&env);
    assert_eq!(works_in, home);
    assert!(!argv.contains("--fork-session"), "{argv}");
    assert_eq!(home_of(&mut c, project).await, home, "one folder only");
}

#[tokio::test]
async fn a_change_while_a_reply_is_written_counts_from_the_next_message() {
    let env = Env::with_aside("deny", "aside_A", "").await;
    let [a] = folders(&env, ["a"]);
    note_folders(&env);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let home = home_of(&mut c, project).await;
    let chat = c.new_chat(project).await;
    async fn ends(c: &mut Client, request: &str, reply: i64) {
        let no = json!({"request_id": request, "decision": "deny"});
        c.ask("permission.respond", no).await;
        c.finished(reply).await;
    }
    let reply = |sent: Value| sent["assistant_node"]["id"].as_i64().unwrap();
    let one = reply(c.start(chat, "one").await.unwrap());
    let request = c.control_request().await.request_id;
    c.ask("repo.add", named(chat, &a)).await;
    let why = json!({"node_id": one, "prompt": "why?"});
    let aside = c.ask("aside.ask", why).await["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    ends(&mut c, &request, one).await;
    let asked_before_a_reply = noted_folders(&env);
    assert_eq!(asked_before_a_reply, [home.clone(), home.clone()]);
    assert_eq!(sent_with(&mut c, project, one).await, texts(&[]));

    let session = sid_of(&c.nodes(project).await, one);
    let two = reply(c.start(one, "two").await.unwrap());
    let request = c.control_request().await.request_id;
    ends(&mut c, &request, two).await;
    let (folder, argv) = last_start(&env);
    assert_eq!((folder, spawns(&env)), (a.clone(), 3));
    let copy = format!("--resume {session} --resume-session-at ");
    assert!(argv.contains(&copy), "{argv}");
    assert_eq!(sent_with(&mut c, project, two).await, texts(&[&a]));
}

#[tokio::test]
async fn what_is_asked_beside_a_chat_runs_where_its_last_reply_ran() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let [a, b] = folders(&env, ["a", "b"]);
    note_folders(&env);
    let mut c = env.client().await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let project = blank(&mut c).await;
    let chat = c.new_chat(project).await;
    let one = c.turn(chat, "one").await;
    c.ask("repo.add", named(chat, &a)).await;
    let two = c.turn(one, "two").await;
    c.ask("repo.add", named(chat, &b)).await;
    c.ask("repo.remove", named(chat, &a)).await;
    for (method, works_in) in [
        ("aside.ask", &a),
        ("chat.describe", &a),
        ("context.refresh", &a),
        ("turn.send", &b),
        ("aside.ask", &b),
    ] {
        let last = match works_in == &a {
            true => two,
            false => c.nodes(project).await.last().unwrap().id,
        };
        let last_ran_in = sid_of(&c.nodes(project).await, last);
        let before = spawns(&env);
        let done = c.ask(method, json!({"node_id": last, "prompt": "why?"}));
        let done = done.await;
        if method == "aside.ask" {
            c.aside_done(done["id"].as_i64().unwrap()).await;
        } else if method == "turn.send" {
            c.finished(done["assistant_node"]["id"].as_i64().unwrap())
                .await;
        }
        until(method, || spawns(&env) == before + 1).await;
        let (folder, argv) = last_start(&env);
        assert_eq!(&folder, works_in, "{method}");
        let from = format!("--resume {last_ran_in} ");
        assert!(argv.contains(&from), "{method}: {argv}");
    }
}

#[tokio::test]
async fn a_branch_of_a_side_question_goes_on_from_the_folder_the_question_ran_in() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let [a, b] = folders(&env, ["a", "b"]);
    note_folders(&env);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = made(&mut c, project, json!([a])).await;
    let one = c.turn(chat, "one").await;
    c.ask("repo.add", named(chat, &b)).await;
    c.ask("repo.remove", named(chat, &a)).await;
    let why = json!({"node_id": one, "prompt": "why?"});
    let aside = c.ask("aside.ask", why).await["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    let branch = c.ask("aside.branch", json!({"aside_id": aside})).await;
    let branch = branch["branch_node_id"].as_i64();
    let nodes = c.nodes(project).await;
    let answer = nodes.iter().find(|n| n.parent_id == branch).unwrap();
    let asked = nodes.iter().find(|n| Some(n.id) == branch).unwrap();
    assert_eq!(asked.content.repos, Some(texts(&[&a])));
    let session = sid_of(&nodes, answer.id);
    let two = c.turn(answer.id, "two").await;
    let (folder, argv) = last_start(&env);
    assert_eq!(folder, b);
    assert!(argv.contains(&format!("--resume {session} ")), "{argv}");
    assert!(argv.contains("--fork-session"), "{argv}");
    assert_eq!(sent_with(&mut c, project, two).await, texts(&[&b]));
}

fn without_ids(argv: &str) -> String {
    let argv = argv.split(" --mcp-config ").next().unwrap();
    let is_id = |word: &&str| word.starts_with("fake-") || word.starts_with("u-fake-");
    let words = argv.split(' ').map(|word| match is_id(&word) {
        true => "ID",
        false => word,
    });
    words.collect::<Vec<_>>().join(" ")
}

fn flags_of(argv: &str) -> Vec<&str> {
    let flags = argv.split(' ').filter(|word| word.starts_with("--"));
    flags.map(|flag| flag.split('=').next().unwrap()).collect()
}

#[tokio::test]
async fn in_a_repo_every_start_has_the_arguments_it_has_in_a_chat_from_before() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let [a] = folders(&env, ["a"]);
    note_folders(&env);
    let mut c = env.client().await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let (project, old) = c.setup(&env.proj()).await;
    let new = made(&mut c, project, json!([a])).await;
    let mut started = vec![];
    for chat in [old, new] {
        let from = spawns(&env);
        let one = c.turn(chat, "one").await;
        let two = c.turn(one, "two").await;
        let nodes = c.nodes(project).await;
        let message = nodes.iter().find(|n| n.id == two).unwrap().parent_id;
        c.resent(json!({"node_id": message})).await;
        let why = json!({"node_id": two, "prompt": "why?"});
        let aside = c.ask("aside.ask", why).await["id"].as_i64().unwrap();
        c.aside_done(aside).await;
        c.ask("chat.describe", json!({"node_id": two})).await;
        c.ask("context.refresh", json!({"node_id": two})).await;
        until("it asks about the context", || spawns(&env) == from + 6).await;
        let argv = (from..from + 6).map(|n| without_ids(&env.argv(n)));
        started.push(argv.collect::<Vec<_>>());
    }
    assert_eq!(started[0], started[1]);
    let folder = env.proj().canonicalize().unwrap();
    let where_they_ran = [vec![folder; 6], vec![a; 6]].concat();
    assert_eq!(noted_folders(&env), where_they_ran);

    let start = [
        "--input-format",
        "--output-format",
        "--verbose",
        "--include-partial-messages",
    ];
    let of_a_chat = [
        "--permission-prompt-tool",
        "--thinking-display",
        "--forward-subagent-text",
        "--tools",
        "--permission-mode",
    ];
    let beside = ["--tools", "--permission-mode", "--permission-prompts"];
    let copy = ["--resume", "--resume-session-at", "--fork-session"];
    let kept = ["--settings", "--add-dir"];
    let told = ["--append-system-prompt"];
    let name = ["--name"];
    let unkept = ["--no-session-persistence"];
    let want: [Vec<&str>; 6] = [
        [&start[..], &of_a_chat, &kept, &told, &name].concat(),
        [&start[..], &of_a_chat, &["--resume"], &kept, &told, &name].concat(),
        [&start[..], &of_a_chat, &copy, &kept, &told, &name].concat(),
        [&start[..], &beside, &copy, &kept, &told, &name].concat(),
        [&start[..], &beside, &unkept, &copy, &kept, &told].concat(),
        [&start[..], &beside, &unkept, &copy, &kept, &told].concat(),
    ];
    for (argv, want) in started[0].iter().zip(want) {
        assert_eq!(flags_of(argv), want);
    }
}

fn after<'a>(argv: &'a str, flag: &str) -> Vec<&'a str> {
    let flag = format!(" {flag} ");
    let parts = argv.split(flag.as_str()).skip(1);
    parts
        .map(|part| part.split(" --").next().unwrap())
        .collect()
}

#[tokio::test]
async fn what_runs_beside_a_chat_is_given_the_folders_line_and_memory_of_the_chat() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let [a, b] = folders(&env, ["a", "b"]);
    let mut c = env.client().await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let project = blank(&mut c).await;
    let home = home_of(&mut c, project).await.display().to_string();
    let chat = made(&mut c, project, json!([a, b])).await;
    let reply = c.turn(chat, "one").await;
    let why = json!({"node_id": reply, "prompt": "why?"});
    let aside = c.ask("aside.ask", why).await["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    c.ask("chat.describe", json!({"node_id": reply})).await;
    c.ask("context.refresh", json!({"node_id": reply})).await;
    until("it asks about the context", || spawns(&env) == 4).await;

    let line = format!("live in {home}, never in the repository");
    let memory = json!({"autoMemoryDirectory": format!("{home}/memory")}).to_string();
    let memory = memory.trim_matches(['{', '}']);
    for n in 0..4 {
        let argv = env.argv(n);
        assert_eq!(after(&argv, "--add-dir"), [b.to_str().unwrap(), &home]);
        let settings = after(&argv, "--settings");
        assert!(
            settings.len() == 1 && settings[0].contains(memory),
            "{argv}"
        );
        assert_eq!(argv.matches(" --append-system-prompt ").count(), 1);
        assert!(argv.contains(&line), "{argv}");
    }
}

#[tokio::test]
async fn an_agent_works_where_the_reply_that_started_it_works() {
    let task = json!({"name": "n", "task": "t"});
    let env = chat(&[init_line(), spawn_line("c", task.clone())], HOLD).await;
    let [a, b] = folders(&env, ["a", "b"]);
    note_folders(&env);
    let mut c = env.client().await;
    let (project, old) = c.setup(&env.proj()).await;
    let folder = env.proj().canonicalize().unwrap();
    let new = made(&mut c, project, json!([a, b])).await;
    for (n, (chat, works_in)) in [(old, &folder), (new, &a)].into_iter().enumerate() {
        calls(&mut c, chat, "go", 1).await;
        c.ask("repo.remove", named(chat, works_in)).await;
        let mut mcp = Mcp::start(&env.argv(2 * n)).await;
        mcp.spawn(&task).await.unwrap();
        until("the agent runs", || spawns(&env) == 2 * n + 2).await;
    }
    let all = noted_folders(&env);
    assert_eq!(all, [folder.clone(), folder, a.clone(), a]);
    let home = home_of(&mut c, project).await.display().to_string();
    let b = b.to_str().unwrap();
    let [of_old, of_new] = [1, 3].map(|n| env.argv(n));
    assert_eq!(after(&of_old, "--add-dir"), [&home]);
    assert_eq!(after(&of_new, "--add-dir"), [b, &home]);
    assert_eq!(of_new.replacen(&format!(" --add-dir {b}"), "", 1), of_old);
}

async fn refused_whole(c: &mut Client, method: &str, params: Value) -> Value {
    let line = json!({"id": 77, "method": method, "params": params});
    match c.raw(&format!("{line}\n")).await.outcome {
        Outcome::Error(e) => json!(e),
        Outcome::Result(done) => panic!("{method} was not refused: {done}"),
    }
}

#[tokio::test]
async fn a_message_to_a_chat_with_a_repo_that_is_gone_leaves_no_trace() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = made(&mut c, project, json!([a, b])).await;
    let one = c.turn(chat, "one").await;
    let away = a.with_file_name("away");
    let before = c.nodes(project).await;
    for (gone, is_a_file) in [(&a, false), (&b, false), (&b, true)] {
        std::fs::rename(gone, &away).unwrap();
        if is_a_file {
            std::fs::write(gone, "").unwrap();
        }
        for (method, params) in [
            ("turn.send", json!({"node_id": one, "prompt": "two"})),
            ("turn.resend", json!({"node_id": chat})),
        ] {
            let why = refused_whole(&mut c, method, params).await;
            assert_eq!(why["code"], "repo_missing", "{why}");
            assert_eq!(why["path"], json!(gone));
            let says = why["message"].as_str().unwrap();
            assert!(says.contains(gone.to_str().unwrap()), "{says}");
        }
        if is_a_file {
            std::fs::remove_file(gone).unwrap();
        }
        assert_eq!(c.nodes(project).await, before, "nothing is stored");
        assert_eq!(spawns(&env), 1, "nothing is started");
        std::fs::rename(&away, gone).unwrap();
    }
    std::fs::rename(&b, &away).unwrap();
    c.ask("repo.remove", named(chat, &b)).await;
    let two = c.turn(one, "two").await;
    assert_eq!(sent_with(&mut c, project, two).await, texts(&[&a]));
}

#[tokio::test]
async fn a_week_after_clear_the_sessions_are_gone_from_every_folder_the_chat_ran_in() {
    let mut env = Env::new("allow").await;
    let [a] = folders(&env, ["a"]);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let home = home_of(&mut c, project).await;
    let chat = c.new_chat(project).await;
    let one = c.turn(chat, "one").await;
    c.ask("repo.add", named(chat, &a)).await;
    let two = c.turn(one, "two").await;
    let ran = [
        (one, &home, "517bc130-eb58-4bfa-9d11-feafcda18516"),
        (two, &a, "617bc130-eb58-4bfa-9d11-feafcda18516"),
    ];
    let files = ran.map(|(reply, folder, session)| {
        let named = "UPDATE nodes SET claude_session_id = ?1 WHERE id = ?2";
        assert_eq!(env.db().change(named, (session, reply)), 1);
        let key = (folder.to_str().unwrap().chars()).map(|c| match c.is_ascii_alphanumeric() {
            true => c,
            false => '-',
        });
        let dir = (env.dir.path().join("transcripts")).join(key.collect::<String>());
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{session}.jsonl"));
        std::fs::write(&file, "{}\n").unwrap();
        file
    });
    c.ask("chat.clear", json!({"node_id": two})).await;
    let old = "UPDATE replaced_sessions SET replaced_at = 0";
    assert_eq!(env.db().change(old, []), 2);
    env.restart().await;
    let left = || -> i64 {
        let left = "SELECT count(*) FROM replaced_sessions";
        env.db().value(left, [])
    };
    until("both are looked at", || left() == 0).await;
    assert_eq!(files.map(|file| file.exists()), [false, false]);
}

#[tokio::test]
async fn each_folder_of_a_chat_is_asked_about_and_one_no_counts_for_all() {
    const LEFT_OUT: &str = "--setting-sources user";
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    note_folders(&env);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let home = home_of(&mut c, project).await;
    let all = [&a, &b, &home];
    all.into_iter().for_each(|folder| add_hook(folder));
    let chat = made(&mut c, project, json!([a, b])).await;
    let before = c.nodes(project).await;
    let send = |node: i64| json!({"node_id": node, "prompt": "go"});
    let about = |folder: &PathBuf| json!({"project_id": project, "path": folder});
    for folder in all {
        let why = refused_whole(&mut c, "turn.send", send(chat)).await;
        assert_eq!(why["code"], "folder_question", "{why}");
        assert_eq!(why["path"], json!(folder));
        assert_eq!(c.nodes(project).await, before, "nothing is stored");
        say_about(&mut c, about(folder), "yes").await;
    }
    assert_eq!(spawns(&env), 0);
    let mut reply = c.turn(chat, "go").await;
    assert!(!env.argv(0).contains(LEFT_OUT));
    for (n, folder) in all.into_iter().enumerate() {
        say_about(&mut c, about(folder), "no").await;
        reply = c.turn(reply, "go").await;
        assert_eq!(spawns(&env), 2 * n + 2, "{folder:?}: it had the old answer");
        assert!(env.argv(2 * n + 1).contains(LEFT_OUT), "{folder:?}");
        say_about(&mut c, about(folder), "yes").await;
        reply = c.turn(reply, "go").await;
        assert!(!env.argv(2 * n + 2).contains(LEFT_OUT), "{folder:?}");
    }

    say_about(&mut c, about(&home), "no").await;
    std::fs::remove_dir_all(&home).unwrap();
    c.turn(reply, "go").await;
    let (folder, argv) = last_start(&env);
    assert_eq!(folder, a);
    assert!(!argv.contains(LEFT_OUT), "its folder is gone: {argv}");
    assert!(!home.exists(), "and is not made again");
}

#[tokio::test]
async fn after_a_stop_a_chat_goes_to_another_folder_as_text() {
    let env = Env::new("deny").await;
    let [a] = folders(&env, ["a"]);
    note_folders(&env);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = c.new_chat(project).await;
    let sent = c.start(chat, "count to ten").await.unwrap();
    let reply = sent["assistant_node"]["id"].as_i64().unwrap();
    c.control_request().await;
    c.ask("turn.cancel", json!({"node_id": reply})).await;
    c.finished(reply).await;
    c.ask("repo.add", named(chat, &a)).await;
    c.start(reply, "go on").await.unwrap();
    c.control_request().await;
    let (folder, argv) = last_start(&env);
    assert_eq!((folder, spawns(&env)), (a, 2));
    assert!(!argv.contains("--resume"), "{argv}");
    let told = last_stdin(&env);
    assert!(told.contains("Earlier conversation"), "{told}");
    assert!(told.contains("count to ten"), "{told}");
}

#[tokio::test]
async fn a_retry_and_a_branch_run_in_the_first_repo_of_now() {
    let env = Env::new("allow").await;
    let [a, b] = folders(&env, ["a", "b"]);
    note_folders(&env);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = made(&mut c, project, json!([a])).await;
    let one = c.turn(chat, "one").await;
    let two = c.turn(one, "two").await;
    let nodes = c.nodes(project).await;
    let session = sid_of(&nodes, one);
    let message = nodes.iter().find(|n| n.id == two).unwrap().parent_id;
    let branch = json!({"project_id": project, "parent_id": one});
    let branch = c.ask("branch.create", branch).await["id"].as_i64().unwrap();
    c.ask("repo.add", named(chat, &b)).await;
    c.ask("repo.remove", named(chat, &a)).await;
    let retry = c.resent(json!({"node_id": message})).await.1;
    let in_a_branch = c.turn(branch, "else").await;
    for (n, reply) in [(1, retry), (2, in_a_branch)] {
        assert_eq!(noted_folders(&env)[n], b);
        let argv = env.argv(n);
        let copy = format!("--resume {session} --resume-session-at ");
        assert!(argv.contains(&copy), "{argv}");
        assert!(argv.contains("--fork-session"), "{argv}");
        assert_eq!(sent_with(&mut c, project, reply).await, texts(&[&b]));
    }
    c.resent(json!({"node_id": chat})).await;
    let (folder, argv) = last_start(&env);
    assert_eq!(folder, b);
    assert!(!argv.contains("--resume"), "the first message: {argv}");
}

#[tokio::test]
async fn a_chat_opens_only_with_the_repos_its_card_named() {
    for is_changed in [true, false] {
        let env = chat(&[init_line()], HOLD).await;
        let [a, b, d] = folders(&env, ["a", "b", "d"]);
        let input = json!({"text": "look"});
        let lines = [
            init_line(),
            call_of("open_chat", "t", &input),
            asks_of("open_chat", "t", &input),
        ];
        std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
        let mut c = env.client().await;
        let project = blank(&mut c).await;
        let from = made(&mut c, project, json!([a, b])).await;
        c.start(from, "go").await.unwrap();
        let asked = c.control_request().await;
        let [a, b] = [a, b].map(|folder| folder.display().to_string());
        assert_eq!(starts_in(&asked), Some((a, vec![b])));
        if is_changed {
            c.ask("repo.add", named(from, &d)).await;
        }
        let before = listed(&mut c, project).await;
        let yes = json!({"request_id": asked.request_id, "decision": "allow"});
        c.ask("permission.respond", yes).await;
        let mut mcp = Mcp::start(&env.argv(0)).await;
        let opened = mcp.call("open_chat", input).await;
        if !is_changed {
            opened.unwrap();
            continue;
        }
        let why = opened.unwrap_err();
        assert!(why.contains("after the user was asked"), "{why}");
        assert_eq!(listed(&mut c, project).await, before, "no new chat");
    }
}

#[tokio::test]
async fn a_repo_that_is_another_folder_while_the_card_waits_opens_nothing() {
    for (names_it, is_gone) in [(false, false), (true, false), (true, true)] {
        let env = chat(&[init_line()], HOLD).await;
        let [first, repo, other] = folders(&env, ["first", "repo", "other"]);
        let input = match names_it {
            true => json!({"text": "look", "folder": repo}),
            false => json!({"text": "look"}),
        };
        let lines = [
            init_line(),
            call_of("open_chat", "t", &input),
            asks_of("open_chat", "t", &input),
        ];
        std::fs::write(env.dir.path().join("fixture.ndjson"), lines.join("\n")).unwrap();
        let mut c = env.client().await;
        let project = blank(&mut c).await;
        let from = made(&mut c, project, json!([first, repo])).await;
        let before = listed(&mut c, project).await;
        c.start(from, "go").await.unwrap();
        let asked = c.control_request().await;
        let [starts, beside] = [&first, &repo].map(|path| path.to_str().unwrap().to_owned());
        let shown = match names_it {
            true => (beside, vec![]),
            false => (starts, vec![beside]),
        };
        assert_eq!(starts_in(&asked), Some(shown));

        std::fs::rename(&repo, repo.with_file_name("away")).unwrap();
        if !is_gone {
            std::os::unix::fs::symlink(&other, &repo).unwrap();
        }
        let yes = json!({"request_id": asked.request_id, "decision": "allow"});
        c.ask("permission.respond", yes).await;
        let mut mcp = Mcp::start(&env.argv(0)).await;
        let why = mcp.call("open_chat", input).await.unwrap_err();
        let says = match is_gone {
            true => repo.to_str().unwrap(),
            false => "after the user was asked",
        };
        assert!(why.contains(says), "{why}");
        let mut now = listed(&mut c, project).await;
        now[0]["repos"][1]["there"] = json!(true);
        assert_eq!(now, before, "no new chat");
    }
}

#[tokio::test]
async fn an_agent_that_waits_names_the_folder_and_the_cli_it_asks_about() {
    let task = json!({"name": "n", "task": "t"});
    let env = chat(&[init_line(), spawn_line("c", task.clone())], HOLD).await;
    let [a, b] = folders(&env, ["a", "b"]);
    let mut c = env.client().await;
    let (project, _) = c.setup(&env.proj()).await;
    let from = made(&mut c, project, json!([a, b])).await;
    calls(&mut c, from, "go", 1).await;
    [&a, &b].into_iter().for_each(|folder| add_hook(folder));
    let mut mcp = Mcp::start(&env.argv(0)).await;
    let id = mcp.spawn(&task).await.unwrap();
    for folder in [&a, &b] {
        let about = json!({"driver": "claude", "path": folder});
        let asks = |e: &Event| {
            let agent = &json!(e)["agent"];
            agent["id"] == id && agent["asks_about"] == about
        };
        let told = c.wait_event(asks).await;
        let waits = c.ask("agent.waiting", json!({})).await;
        assert_eq!(waits, json!([json!(told)["agent"]]));
        assert_eq!(spawns(&env), 1, "it does not run yet");
        let answered = json!({"project_id": project, "path": folder});
        say_about(&mut c, answered, "yes").await;
    }
    let goes = |e: &Event| matches!(e, Event::AgentUpdated { agent } if agent.id == id && !agent.asks_folder);
    let told = json!(c.wait_event(goes).await);
    assert_eq!(told["agent"].get("asks_about"), None);
    until("it runs", || spawns(&env) == 2).await;
}

#[tokio::test]
async fn a_side_question_keeps_its_folder_when_the_draft_it_was_asked_at_goes_elsewhere() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let [a, b] = folders(&env, ["a", "b"]);
    note_folders(&env);
    let mut c = env.client().await;
    let (second, _) = second_account(&env, &mut c).await;
    let project = blank(&mut c).await;
    let chat = made(&mut c, project, json!([a])).await;
    let of_the_second = json!({"account_id": second});
    let (_, one) = c.turn_with(chat, "one", of_the_second).await;
    let draft = json!({"project_id": project, "parent_id": one, "account_id": 1});
    let draft = c.ask("branch.create", draft).await["id"].as_i64().unwrap();
    let why = json!({"node_id": draft, "prompt": "why?"});
    let aside = c.ask("aside.ask", why).await;
    assert_eq!(aside["account_id"], 1);
    let aside = aside["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    assert_eq!(last_start(&env).0, a);
    c.ask("repo.add", named(draft, &b)).await;
    c.ask("repo.remove", named(draft, &a)).await;
    let two = c.turn(draft, "two").await;
    assert_eq!(sent_with(&mut c, project, two).await, texts(&[&b]));
    let branch = c.ask("aside.branch", json!({"aside_id": aside})).await;
    let nodes = c.nodes(project).await;
    let asked = nodes.iter().find(|n| branch["branch_node_id"] == n.id);
    let asked = asked.unwrap();
    assert_eq!(asked.content.repos, Some(texts(&[&a])));
    let answer = nodes.iter().find(|n| n.parent_id == Some(asked.id));
    assert_eq!(answer.unwrap().content.repos, None);
}

#[tokio::test]
async fn a_refused_message_leaves_an_archived_project_where_it_is() {
    let env = Env::new("allow").await;
    let [a] = folders(&env, ["a"]);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = made(&mut c, project, json!([a])).await;
    let archive = json!({"project_id": project, "state": "archived"});
    let archived = c.ask("project.update", archive).await;
    let away = a.with_file_name("away");
    std::fs::rename(&a, &away).unwrap();
    let mut other = env.client().await;
    let send = json!({"node_id": chat, "prompt": "go"});
    let why = refused_whole(&mut c, "turn.send", send).await;
    assert_eq!(why["code"], "repo_missing", "{why}");
    let listed = c.ask("project.list", json!({})).await;
    assert_eq!(listed, json!([archived]));
    end_mark(&mut c).await;
    let next = |e: &Event| {
        matches!(
            e,
            Event::ProjectUpdated { .. } | Event::CollectionsUpdated { .. }
        )
    };
    let told = other.wait_event(next).await;
    assert!(!matches!(told, Event::ProjectUpdated { .. }), "{told:?}");

    std::fs::rename(&away, &a).unwrap();
    c.turn(chat, "go").await;
    let listed = c.ask("project.list", json!({})).await;
    assert!(listed[0]["restored_at"].is_i64(), "{listed}");
}

fn write(file: &Path) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, "").unwrap();
}

async fn files(c: &mut Client, project: i64, chat: i64, query: &str) -> Value {
    let ask = json!({"project_id": project, "node_id": chat, "query": query});
    c.ask("project.files", ask).await
}

#[tokio::test]
async fn repos_share_one_walk() {
    let env = Env::new("allow").await;
    let [big, small] = folders(&env, ["big", "small"]);
    for dir in 0..20 {
        for file in 0..1500 {
            write(&big.join(format!("dir_{dir:02}/{file:04}.txt")));
        }
    }
    for repo in [&big, &small] {
        write(&repo.join("a/main.rs"));
    }
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = made(&mut c, project, json!([big, small])).await;
    let both = json!({
        "files": ["a/main.rs", "small/a/main.rs"],
        "paths": {"1": small.join("a/main.rs")},
        "truncated": true,
    });
    assert_eq!(files(&mut c, project, chat, "main.rs").await, both);
}

#[tokio::test]
async fn each_file_once_under_the_inner_repo() {
    let env = Env::new("allow").await;
    let [app] = folders(&env, ["app"]);
    let lib = app.join("libs/lib");
    let (outer, inner) = (app.join("src/a.rs"), lib.join("b.rs"));
    write(&outer);
    write(&inner);
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let of_outer = made(&mut c, project, json!([app, lib])).await;
    let its = files(&mut c, project, of_outer, "").await;
    let want =
        json!({"files": ["lib/b.rs", "src/a.rs"], "paths": {"0": inner}, "truncated": false});
    assert_eq!(its, want);

    let of_inner = made(&mut c, project, json!([lib, app])).await;
    let its = files(&mut c, project, of_inner, "").await;
    let want =
        json!({"files": ["app/src/a.rs", "b.rs"], "paths": {"0": outer}, "truncated": false});
    assert_eq!(its, want);
}

#[tokio::test]
async fn a_gone_first_repo_keeps_the_others_names() {
    let env = Env::new("allow").await;
    let [work, old] = folders(&env, ["work", "old"]).map(|folder| folder.join("api"));
    for repo in [&work, &old] {
        write(&repo.join("x.rs"));
    }
    let mut c = env.client().await;
    let project = blank(&mut c).await;
    let chat = made(&mut c, project, json!([work, old])).await;
    let path = old.join("x.rs");
    let both = json!({"files": ["old/api/x.rs", "x.rs"], "paths": {"0": path}, "truncated": false});
    assert_eq!(files(&mut c, project, chat, "").await, both);

    std::fs::remove_dir_all(&work).unwrap();
    let one = json!({"files": ["old/api/x.rs"], "paths": {"0": path}, "truncated": false});
    assert_eq!(files(&mut c, project, chat, "").await, one);

    std::fs::remove_dir_all(&old).unwrap();
    let ask = json!({"project_id": project, "node_id": chat});
    let (code, why) = c.try_ask("project.files", ask).await.unwrap_err();
    assert_eq!(code, "not_found", "{why}");
}

#[tokio::test]
async fn a_chat_without_a_repo_has_no_files_and_one_of_another_canvas_none_here() {
    let env = Env::new("allow").await;
    write(&env.proj().join("mine.rs"));
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    let none = made(&mut c, project, json!([])).await;
    let its = files(&mut c, project, none, "").await;
    assert_eq!(its, json!({"files": [], "truncated": false}));
    let its = files(&mut c, project, chat, "").await;
    assert_eq!(its, json!({"files": ["mine.rs"], "truncated": false}));

    let other = blank(&mut c).await;
    for (project, chat) in [(other, chat), (project, chat + 1000)] {
        let ask = json!({"project_id": project, "node_id": chat});
        let (code, why) = c.try_ask("project.files", ask).await.unwrap_err();
        assert_eq!(code, "not_found", "{why}");
    }
    let its = made(&mut c, other, json!([])).await;
    let without = json!({"project_id": other});
    let of_the_canvas = c.ask("project.files", without).await;
    assert_eq!(files(&mut c, other, its, "").await, of_the_canvas);
}
