use crate::harness::*;
use crate::send_message::{asks_of, call_of};
use crate::spawned::{HOLD, Mcp, calls, chat, until};
use clerse_protocol::Event;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn folders<const N: usize>(env: &Env, names: [&str; N]) -> [PathBuf; N] {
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

fn named(node: i64, path: &Path) -> Value {
    json!({"node_id": node, "path": path})
}

async fn blank(c: &mut Client) -> i64 {
    let project = c.ask("project.create", json!({})).await["id"].clone();
    c.ask("events.subscribe", json!({"project_id": project}))
        .await;
    project.as_i64().unwrap()
}

async fn made(c: &mut Client, project: i64, repos: Value) -> i64 {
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
    let details = asked.details.join("; ");
    let yes = json!({"request_id": asked.request_id, "decision": "allow"});
    c.ask("permission.respond", yes).await;
    let mut mcp = Mcp::start(&env.argv(0)).await;
    mcp.call("open_chat", input).await.unwrap();
    until("both work", || noted_folders(&env).len() == 2).await;
    let starts_in = noted_folders(&env)[1].display().to_string();
    let says = format!(
        "a new chat in {starts_in}, with the repo {}, opens",
        a.display()
    );
    assert!(details.contains(&says), "{details}");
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
    for (shown, turned, card_says) in [
        ("repo", "workspace", "with the repo "),
        ("workspace", "repo", "a new chat in "),
        ("unknown", "workspace", "nothing will open"),
        ("repo", "repo", "with the repo "),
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
        let details = asked.details.join("; ");
        assert!(details.contains(card_says), "{details}");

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

fn note_folders(env: &Env) {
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
    let [a, b] = folders(&env, ["a", "b"]);
    note_folders(&env);
    let mut c = env.client().await;
    let (project, chat) = c.setup(&env.proj()).await;
    c.turn(chat, "hi").await;
    for repos in [json!([a, b]), json!([])] {
        let chat = made(&mut c, project, repos).await;
        c.turn(chat, "hi").await;
    }
    let its_own_key = " --mcp-config ";
    let started = [0, 1, 2].map(|n| {
        let argv = env.argv(n);
        argv.split_once(its_own_key).unwrap().0.to_owned()
    });
    let words = started[0].split(' ');
    let flags: Vec<_> = words.filter(|word| word.starts_with("--")).collect();
    let before_there_were_repos = [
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
    ];
    assert_eq!(flags, before_there_were_repos);
    assert_eq!(started[1..], [started[0].clone(), started[0].clone()]);
    let folder = env.proj().canonicalize().unwrap();
    assert_eq!(noted_folders(&env), vec![folder; 3]);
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
