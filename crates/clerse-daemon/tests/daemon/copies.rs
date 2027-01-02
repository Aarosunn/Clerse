use crate::agy_chats::{self, ONE};
use crate::harness::*;
use crate::once::{Asked, ID, is_again, is_new};
use crate::spawned::{HOLD, Mcp, calls, ended, spawn_line};
use clerse_protocol::Event;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn try_git(folder: &Path, args: &[&str]) -> Output {
    let mut git = Command::new("git");
    git.arg("-C").arg(folder);
    git.args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
    git.args(args).output().unwrap()
}

fn git(folder: &Path, args: &[&str]) -> String {
    let out = try_git(folder, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn write(folder: &Path, file: &str, text: &str) {
    std::fs::write(folder.join(file), text).unwrap();
}

fn commit(folder: &Path, file: &str, text: &str) {
    write(folder, file, text);
    git(folder, &["add", "."]);
    git(folder, &["commit", "-q", "-m", file]);
}

fn head(folder: &Path) -> String {
    git(folder, &["rev-parse", "HEAD"])
}

fn repo_at(folder: &Path) {
    git(folder, &["init", "-q", "-b", "main"]);
    commit(folder, "a.rs", "one\n");
    commit(folder, "b.rs", "one\n");
}

fn add_copy(repo: &Path, copy: &Path, branch: &str) {
    let copy = copy.to_str().unwrap();
    git(repo, &["worktree", "add", "-q", copy, "-b", branch]);
}

struct Copies {
    env: Env,
    repo: PathBuf,
}

impl Copies {
    async fn of(names: &[&str]) -> Copies {
        Self::held(names, "").await
    }

    async fn held(names: &[&str], extra: &str) -> Copies {
        let dir = tempfile::tempdir().unwrap();
        let fixture = dir.path().join("fixture.ndjson");
        std::fs::write(&fixture, "").unwrap();
        let env = Env::build(dir, fixture.to_str().unwrap(), extra).await;
        let repo = env.proj().canonicalize().unwrap();
        repo_at(&repo);
        let copies = Copies { env, repo };
        for name in names {
            add_copy(&copies.repo, &copies.at(name), name);
        }
        copies
    }

    fn at(&self, name: &str) -> PathBuf {
        self.repo.parent().unwrap().join(name)
    }

    fn cli_says(&self, lines: &[String]) {
        write(
            self.env.dir.path(),
            "fixture.ndjson",
            &[&[init_line()], lines, &[result_line("done")]]
                .concat()
                .join("\n"),
        );
    }

    async fn chat(&self, c: &mut Client, project: i64, lines: &[String]) -> i64 {
        self.cli_says(lines);
        let chat = c.new_chat(project).await;
        c.turn(chat, "go").await;
        chat
    }

    async fn edits(&self, c: &mut Client, project: i64, file: &Path) -> i64 {
        self.chat(c, project, &edit(file)).await
    }

    async fn runs(&self, c: &mut Client, project: i64, command: &str) -> i64 {
        self.chat(c, project, &bash(command)).await
    }
}

fn call(id: &str, name: &str, input: &Value) -> String {
    call_of(None, id, name, input)
}

fn call_of(agent: Option<&str>, id: &str, name: &str, input: &Value) -> String {
    let call = json!({"type": "tool_use", "id": id, "name": name, "input": input});
    json!({"type": "assistant", "parent_tool_use_id": agent, "message": {"content": [call]}})
        .to_string()
}

fn edit(file: &Path) -> Vec<String> {
    let input = json!({"file_path": file, "old_string": "a", "new_string": "b"});
    vec![call("t1", "Edit", &input), tool_result_line("t1")]
}

fn bash(command: &str) -> Vec<String> {
    let input = json!({"command": command});
    vec![call("t1", "Bash", &input), tool_result_line("t1")]
}

async fn list(c: &mut Client, project: i64) -> Vec<Value> {
    let copies = c.ask("copy.list", json!({"project_id": project})).await;
    assert_eq!(copies["project_id"], project);
    assert!(copies["read_at"].as_i64().unwrap() > 0);
    copies["copies"].as_array().unwrap().clone()
}

async fn paths(c: &mut Client, project: i64) -> Vec<String> {
    let copies = list(c, project).await;
    let path = |copy: &Value| copy["path"].as_str().unwrap().to_owned();
    copies.iter().map(path).collect()
}

async fn told(c: &mut Client) -> Value {
    let is_it = |e: &Event| serde_json::to_value(e).unwrap()["event"] == "copies_updated";
    serde_json::to_value(c.wait_event(is_it).await).unwrap()
}

fn chats_in(copy: &Value) -> Vec<i64> {
    let chats = copy["chats"].as_array().unwrap();
    let id = |chat: &Value| chat["node_id"].as_i64().unwrap();
    chats.iter().map(id).collect()
}

fn with(copy: &Value, also: &Value) -> Value {
    let mut all = copy.clone();
    let also = also.as_object().unwrap().clone();
    all.as_object_mut().unwrap().extend(also);
    all
}

#[tokio::test]
async fn two_chats_in_two_copies_are_each_shown_in_theirs() {
    let copies = Copies::of(&["one", "two"]).await;
    let [one, two] = ["one", "two"].map(|name| copies.at(name));
    commit(&one, "c.rs", "new\n");
    commit(&one, "d.rs", "new\n");
    write(&one, "e.rs", "new\n");
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    let a = copies.edits(&mut c, pid, &one.join("e.rs")).await;
    let b = copies.runs(&mut c, pid, "cd ../two && make").await;
    let file = |path: &str| json!({"path": path});
    let want = [
        json!({
            "path": one, "branch": "one", "head": head(&one),
            "chats": [{"node_id": a, "project_id": pid}],
            "ahead": 2, "uncommitted": true,
            "files": {"count": 3, "listed": [file("c.rs"), file("d.rs"), file("e.rs")]},
        }),
        json!({
            "path": two, "branch": "two", "head": head(&two),
            "chats": [{"node_id": b, "project_id": pid}],
            "ahead": 0, "uncommitted": false, "files": {"count": 0, "listed": []},
        }),
    ];
    assert_eq!(list(&mut c, pid).await, want);
}

#[tokio::test]
async fn a_file_that_two_change_names_the_other_and_so_does_the_folder_itself() {
    let copies = Copies::of(&["one", "two", "users"]).await;
    let [one, two, users] = ["one", "two", "users"].map(|name| copies.at(name));
    commit(&one, "a.rs", "of one\n");
    write(&two, "a.rs", "of two\n");
    write(&two, "own.rs", "of two\n");
    for file in ["a.rs", "own.rs", "b.rs"] {
        write(&users, file, "of the user\n");
    }
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    copies.edits(&mut c, pid, &one.join("a.rs")).await;
    copies.edits(&mut c, pid, &two.join("a.rs")).await;
    let files = |also_one: Value, also_two: Value| {
        [
            json!([{"path": "a.rs", "also_in": also_one}]),
            json!([{"path": "a.rs", "also_in": also_two}, {"path": "own.rs"}]),
        ]
    };
    let listed = |copies: Vec<Value>| -> [Value; 2] {
        let listed = copies.iter().map(|copy| copy["files"]["listed"].clone());
        listed.collect::<Vec<_>>().try_into().unwrap()
    };
    let got = listed(list(&mut c, pid).await);
    assert_eq!(got, files(json!([two]), json!([one])));

    write(&copies.repo, "a.rs", "not committed\n");
    let got = listed(list(&mut c, pid).await);
    let repo = &copies.repo;
    assert_eq!(got, files(json!([repo, two]), json!([repo, one])));

    commit(&copies.repo, "a.rs", "committed since\n");
    let got = listed(list(&mut c, pid).await);
    assert_eq!(got, files(json!([repo, two]), json!([repo, one])));
}

#[tokio::test]
async fn a_worktree_that_no_chat_worked_in_is_not_there() {
    let copies = Copies::of(&["agents", "users"]).await;
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    let users = copies.at("users");
    copies
        .runs(&mut c, pid, "git worktree add ../users -b users")
        .await;
    let read = json!({"file_path": users.join("a.rs")});
    let read = [call("t1", "Read", &read), tool_result_line("t1")];
    copies.chat(&mut c, pid, &read).await;
    copies
        .runs(&mut c, pid, "echo 'cd ../users' && ls ../users")
        .await;
    assert_eq!(paths(&mut c, pid).await, [""; 0]);
    copies
        .runs(&mut c, pid, "git -C ../agents commit -am x")
        .await;
    let agents = copies.at("agents").display().to_string();
    assert_eq!(paths(&mut c, pid).await, [agents]);
}

#[tokio::test]
async fn a_copy_in_a_special_state_is_told_as_such_and_the_others_stay() {
    let names = [
        "detached", "gone", "locked", "merging", "plain", "rebasing", "replaced", "stopped",
    ];
    let copies = Copies::of(&names).await;
    let at = |name: &str| copies.at(name);
    for name in ["merging", "rebasing", "stopped"] {
        commit(&at(name), "a.rs", name);
    }
    commit(&copies.repo, "a.rs", "main\n");
    git(&at("detached"), &["checkout", "-q", "--detach"]);
    git(&copies.repo, &["worktree", "lock", "../locked"]);
    assert!(!try_git(&at("merging"), &["merge", "main"]).status.success());
    let rebase = ["rebase", "main"];
    assert!(!try_git(&at("rebasing"), &rebase).status.success());
    let apply = ["rebase", "--apply", "main"];
    assert!(!try_git(&at("stopped"), &apply).status.success());
    let [gone, replaced] = ["gone", "replaced"].map(|name| {
        let was = head(&at(name));
        std::fs::remove_dir_all(at(name)).unwrap();
        was
    });
    std::fs::create_dir(at("replaced")).unwrap();
    repo_at(&at("replaced"));
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    for name in names {
        copies.edits(&mut c, pid, &at(name).join("a.rs")).await;
    }
    let mut got = list(&mut c, pid).await;
    for copy in &mut got {
        let copy = copy.as_object_mut().unwrap();
        copy.remove("chats").expect("who worked there");
        copy.remove("files");
    }
    let clean = |name: &str| {
        json!({
            "path": at(name), "branch": name, "head": head(&at(name)),
            "ahead": 0, "uncommitted": false,
        })
    };
    let mut detached = clean("detached");
    detached.as_object_mut().unwrap().remove("branch");
    let rebasing = |name: &str| {
        json!({
            "path": at(name), "head": head(&copies.repo),
            "ahead": 0, "uncommitted": true, "doing": "rebase",
        })
    };
    let no_more = |name: &str, was: &str| json!({"path": at(name), "branch": name, "head": was, "ahead": 0, "gone": true});
    let merging = json!({"ahead": 1, "uncommitted": true, "doing": "merge"});
    let want = [
        detached,
        no_more("gone", &gone),
        with(&clean("locked"), &json!({"locked": true})),
        with(&clean("merging"), &merging),
        clean("plain"),
        rebasing("rebasing"),
        no_more("replaced", &replaced),
        rebasing("stopped"),
    ];
    assert_eq!(got, want);
}

#[tokio::test]
async fn no_program_that_the_folder_names_runs() {
    let copies = Copies::of(&[]).await;
    let mark = copies.at("mark");
    let marks = format!("touch '{}'; cat", mark.display());
    write(&copies.repo, ".gitattributes", "*.rs filter=x diff=x\n");
    commit(&copies.repo, "a.rs", "two\n");
    let one = copies.at("one");
    add_copy(&copies.repo, &one, "one");
    commit(&one, "a.rs", "of one\n");
    for key in [
        "filter.x.clean",
        "filter.x.process",
        "diff.x.command",
        "diff.x.textconv",
        "diff.external",
        "core.fsmonitor",
    ] {
        git(&copies.repo, &["config", key, &marks]);
    }
    let hook = copies.repo.join(".git/hooks/post-index-change");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\n{marks}\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(one.join("b.rs"), "changed\n").unwrap();
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    copies.edits(&mut c, pid, &one.join("b.rs")).await;
    let got = list(&mut c, pid).await;
    let files = json!({"count": 2, "listed": [{"path": "a.rs"}, {"path": "b.rs"}]});
    assert_eq!(got[0]["files"], files);
    assert!(!mark.exists(), "a program of the folder ran");
    try_git(&one, &["status"]);
    assert!(mark.exists(), "the trap does not work");
}

#[tokio::test]
async fn without_git_or_without_copies_the_list_is_empty_and_git_is_not_asked() {
    let copies = Copies::of(&[]).await;
    let mut c = copies.env.client().await;
    let plain = copies.at("plain");
    std::fs::create_dir(&plain).unwrap();
    let broken = copies.at("broken");
    std::fs::create_dir_all(broken.join(".git")).unwrap();
    assert!(!try_git(&broken, &["worktree", "list"]).status.success());
    for folder in [&copies.repo, &plain, &broken] {
        let (pid, _) = c.setup(folder).await;
        copies.edits(&mut c, pid, &folder.join("a.rs")).await;
        assert_eq!(list(&mut c, pid).await, [json!(null); 0], "{folder:?}");
    }
    let unknown = c.try_ask("copy.list", json!({"project_id": 999})).await;
    assert_eq!(unknown.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn the_event_comes_after_a_reply_that_worked_in_a_copy_and_only_then() {
    let copies = Copies::of(&["one"]).await;
    let sub = copies.at("sub");
    std::fs::create_dir(&sub).unwrap();
    repo_at(&sub);
    let sub = sub.to_str().unwrap();
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    git(&copies.repo, &[&add[..], &[sub, "sub"]].concat());
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    copies.edits(&mut c, pid, &copies.repo.join("a.rs")).await;
    copies
        .edits(&mut c, pid, &copies.repo.join("sub/a.rs"))
        .await;
    copies.runs(&mut c, pid, "make").await;
    copies
        .runs(&mut c, pid, "git worktree add ../two && cat ../one/a.rs")
        .await;
    let there = copies
        .edits(&mut c, pid, &copies.at("one").join("a.rs"))
        .await;
    let first = told(&mut c).await;
    let copy = &first["copies"][0];
    assert_eq!(chats_in(copy), [there], "the first event is of that reply");
    let asked = c.ask("copy.list", json!({"project_id": pid})).await;
    assert!(asked["read_at"].as_i64() > first["read_at"].as_i64());
    let mut same = first.clone();
    same["read_at"] = asked["read_at"].clone();
    same.as_object_mut().unwrap().remove("event");
    assert_eq!(same, asked);

    let one = copies.at("one").display().to_string();
    let removes = format!("cd {one} && git worktree remove --force {one}");
    git(&copies.repo, &["worktree", "remove", &one]);
    copies.runs(&mut c, pid, &removes).await;
    assert_eq!(told(&mut c).await["copies"], json!([]), "it is gone");
    let log = copies.env.db().events("copies_updated");
    assert!(log.iter().all(|e| e.get("copies").is_none()), "{log:?}");
    assert_eq!(log.len(), 2);
}

#[tokio::test]
async fn the_folder_that_antigravity_gives_a_command_is_where_it_worked() {
    let mut copies = Copies::of(&["one", "two"]).await;
    let mut script = agy_chats::start();
    for (turn, (name, copy)) in (60..).zip([("Cwd", "one"), ("working_directory", "two")]) {
        let args = json!({"CommandLine": "git commit -am x", name: copies.at(copy)});
        let ran = json!({
            "sessionUpdate": "tool_call", "toolCallId": copy, "name": "run_command",
            "kind": "execute", "title": "Commit", "status": "completed", "args": args, "rawInput": args,
        });
        script.extend([
            agy_chats::prompt(ONE, turn),
            agy_chats::update(ONE, ran),
            agy_chats::ends(turn, "end_turn"),
        ]);
    }
    copies.env.agy_bin = Some(agy_chats::agy_bin(&copies.env, &script, ""));
    copies.env.restart().await;
    let mut c = copies.env.client().await;
    let (pid, chat) = c.setup(&copies.repo).await;
    let accounts = c.ask("account.list", json!({})).await;
    let mut accounts = accounts.as_array().unwrap().iter();
    let agy = accounts.find(|a| a["driver"] == "antigravity").unwrap();
    let on = json!({"account_id": agy["id"]});
    let (_, first) = c.turn_with(chat, "go", on.clone()).await;
    let [one, two] = ["one", "two"].map(|name| json!([copies.at(name), [chat]]));
    let seen = |copies: &[Value]| -> Vec<Value> {
        let seen = |copy: &Value| json!([copy["path"], chats_in(copy)]);
        copies.iter().map(seen).collect()
    };
    assert_eq!(seen(&list(&mut c, pid).await), std::slice::from_ref(&one));
    let event = told(&mut c).await;
    assert_eq!(
        seen(event["copies"].as_array().unwrap()),
        std::slice::from_ref(&one)
    );
    c.turn_with(first, "go", on).await;
    assert_eq!(seen(&list(&mut c, pid).await), [one, two]);
}

#[tokio::test]
async fn a_chat_whose_reply_still_runs_works_there_now() {
    let copies = Copies::held(&["one"], HOLD).await;
    let lines = [&[init_line()], &bash("cd ../one && make")[..]].concat();
    write(
        copies.env.dir.path(),
        "fixture.ndjson",
        &(lines.join("\n") + "\n"),
    );
    let mut c = copies.env.client().await;
    let (pid, chat) = c.setup(&copies.repo).await;
    let started = c.start(chat, "go").await.unwrap();
    c.wait_event(|e| matches!(e, Event::ToolResult { .. }))
        .await;
    let works = json!([{"node_id": chat, "project_id": pid, "works_now": true}]);
    assert_eq!(list(&mut c, pid).await[0]["chats"], works);
    let reply = &started["assistant_node"]["id"];
    c.call("turn.cancel", json!({"node_id": reply})).await;
    let over = json!([{"node_id": chat, "project_id": pid}]);
    assert_eq!(told(&mut c).await["copies"][0]["chats"], over);
}

#[tokio::test]
async fn a_command_that_was_refused_did_not_work_there() {
    let copies = Copies::of(&["one"]).await;
    let mut c = copies.env.client().await;
    let (pid, chat) = c.setup(&copies.repo).await;
    let command = json!({"command": "cd ../one && make"});
    let ask = json!({"type": "control_request", "request_id": "r1", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "input": command, "tool_use_id": "t1"}});
    copies.cli_says(&[
        call("t1", "Bash", &command),
        ask.to_string(),
        tool_result_line("t1"),
    ]);
    let started = c.start(chat, "go").await.unwrap();
    let request = c.control_request().await;
    let deny = json!({"request_id": request.request_id, "decision": "deny"});
    c.call("permission.respond", deny).await;
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    c.finished(reply).await;
    assert_eq!(paths(&mut c, pid).await, [""; 0]);
}

#[tokio::test]
async fn what_the_clis_own_agent_edits_counts_for_its_chat() {
    let copies = Copies::of(&["one"]).await;
    let file = copies.at("one").join("a.rs");
    let task = json!({"description": "d", "prompt": "p"});
    let edit = json!({"file_path": file, "old_string": "a", "new_string": "b"});
    let result = json!({"type": "tool_result", "tool_use_id": "e", "content": "ok"});
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    let lines = [
        call("a", "Agent", &task),
        json!({"type": "system", "subtype": "task_started", "task_id": "t-a", "tool_use_id": "a",
            "description": "d", "task_type": "local_agent"})
        .to_string(),
        call_of(Some("a"), "e", "Edit", &edit),
        json!({"type": "user", "parent_tool_use_id": "a", "message": {"content": [result]}})
            .to_string(),
        tool_result_line("a"),
    ];
    let chat = copies.chat(&mut c, pid, &lines).await;
    assert_eq!(chats_in(&told(&mut c).await["copies"][0]), [chat]);
}

#[tokio::test]
async fn what_a_helper_did_counts_for_the_chat_that_started_it_until_that_is_hidden() {
    let mut copies = Copies::held(&["one"], HOLD).await;
    let input = json!({"name": "n", "task": "t"});
    let spawns = [init_line(), spawn_line("s1", input.clone())];
    write(copies.env.dir.path(), "fixture.ndjson", &spawns.join("\n"));
    let mut c = copies.env.client().await;
    let (pid, chat) = c.setup(&copies.repo).await;
    let reply = calls(&mut c, chat, "first words", 1).await;
    let mut mcp = Mcp::start(&copies.env.argv(0)).await;
    copies.cli_says(&edit(&copies.at("one").join("a.rs")));
    let helper = mcp.spawn(&input).await.unwrap();
    ended(&mut c, helper).await;
    assert_eq!(chats_in(&told(&mut c).await["copies"][0]), [chat]);
    c.call("turn.cancel", json!({"node_id": reply})).await;
    c.finished(reply).await;

    drop((mcp, c));
    copies.env.restart().await;
    let mut c = copies.env.client().await;
    assert_eq!(chats_in(&list(&mut c, pid).await[0]), [chat]);
    let wiped = c.call("chat.wipe", json!({"node_id": chat})).await;
    assert_eq!(paths(&mut c, pid).await, [""; 0]);
    let back = json!({"wipe_id": wiped["wipe_id"]});
    c.call("chat.unwipe", back).await;
    assert_eq!(chats_in(&list(&mut c, pid).await[0]), [chat]);
}

#[tokio::test]
async fn each_project_on_the_repo_is_told_and_no_other() {
    let copies = Copies::of(&["one"]).await;
    let one = copies.at("one");
    let other = copies.at("other");
    std::fs::create_dir(&other).unwrap();
    repo_at(&other);
    add_copy(&other, &copies.at("others"), "others");
    let mut c = copies.env.client().await;
    let (on_other, _) = c.setup(&other).await;
    let (on_repo, _) = c.setup(&copies.repo).await;
    let (on_copy, _) = c.setup(&one).await;
    let chat = copies.runs(&mut c, on_copy, "make").await;
    let first = told(&mut c).await;
    let second = told(&mut c).await;
    let projects = [&first, &second].map(|e| e["project_id"].as_i64().unwrap());
    assert_eq!(projects, [on_repo, on_copy]);
    let chats = json!([{"node_id": chat, "project_id": on_copy}]);
    for event in [first, second] {
        assert_eq!(event["copies"][0]["chats"], chats);
        assert_eq!(event["copies"][0]["path"], json!(one));
    }
    assert_eq!(paths(&mut c, on_other).await, [""; 0]);
}

#[tokio::test]
async fn a_repo_that_only_a_chat_names_is_looked_at_too() {
    let copies = Copies::of(&["one"]).await;
    let plain = copies.at("plain");
    std::fs::create_dir(&plain).unwrap();
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&plain).await;
    copies.cli_says(&edit(&copies.at("one").join("a.rs")));
    let chat = c.new_chat(pid).await;
    let repo = json!({"node_id": chat, "path": copies.repo});
    c.call("repo.add", repo).await;
    c.turn(chat, "go").await;
    let event = told(&mut c).await;
    assert_eq!(event["project_id"], pid);
    assert_eq!(chats_in(&event["copies"][0]), [chat]);
}

#[tokio::test]
async fn a_shared_file_is_listed_before_the_cut_at_200() {
    let copies = Copies::of(&["one", "two"]).await;
    let [one, two] = ["one", "two"].map(|name| copies.at(name));
    for n in 0..250 {
        write(&one, &format!("n{n:03}"), "new\n");
    }
    write(&one, "zz", "new\n");
    write(&two, "zz", "new\n");
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    copies.edits(&mut c, pid, &one.join("zz")).await;
    copies.edits(&mut c, pid, &two.join("zz")).await;
    let files = list(&mut c, pid).await[0]["files"].clone();
    assert_eq!(files["count"], 251);
    let listed = files["listed"].as_array().unwrap();
    assert_eq!(listed.len(), 200);
    assert_eq!(listed[0], json!({"path": "zz", "also_in": [two]}));
    assert_eq!(listed[1], json!({"path": "n000"}));
    assert_eq!(listed[199], json!({"path": "n198"}));
}

#[tokio::test]
async fn a_copy_inside_the_folder_and_one_behind_a_link_are_found() {
    let copies = Copies::of(&["far"]).await;
    let inner = copies.repo.join("trees/inner");
    add_copy(&copies.repo, &inner, "inner");
    let links = copies.at("links");
    std::fs::create_dir(&links).unwrap();
    std::os::unix::fs::symlink(copies.at("far"), links.join("far")).unwrap();
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    let a = copies.edits(&mut c, pid, &inner.join("a.rs")).await;
    let first = told(&mut c).await;
    assert_eq!(first["copies"][0]["path"], json!(inner));
    let b = copies.edits(&mut c, pid, &links.join("far/a.rs")).await;
    told(&mut c).await;
    let got = list(&mut c, pid).await;
    let got: Vec<_> = (got.iter())
        .map(|copy| (copy["path"].clone(), chats_in(copy)))
        .collect();
    let far = copies.at("far");
    assert_eq!(got, [(json!(far), vec![b]), (json!(inner), vec![a])]);
}

#[tokio::test]
async fn ahead_counts_from_what_the_main_folder_has_checked_out() {
    let copies = Copies::of(&["one"]).await;
    let one = copies.at("one");
    commit(&one, "c.rs", "new\n");
    commit(&one, "d.rs", "new\n");
    git(&copies.repo, &["checkout", "-q", "-b", "next", "one~1"]);
    commit(&copies.repo, "e.rs", "new\n");
    let mut c = copies.env.client().await;
    let (pid, _) = c.setup(&copies.repo).await;
    copies.edits(&mut c, pid, &one.join("a.rs")).await;
    let copy = &list(&mut c, pid).await[0];
    assert_eq!(copy["ahead"], 1);
    let files = json!({"count": 1, "listed": [{"path": "d.rs"}]});
    assert_eq!(copy["files"], files);
}

struct Finished {
    copies: Copies,
    c: Client,
    pid: i64,
    one: PathBuf,
}

impl Finished {
    async fn new(extra: &str) -> Finished {
        let copies = Copies::held(&["one"], extra).await;
        for (key, value) in [("user.name", "t"), ("user.email", "t@example.invalid")] {
            git(&copies.repo, &["config", key, value]);
        }
        let one = copies.at("one");
        commit(&one, "a.rs", "of one\n");
        commit(&one, "c.rs", "new\n");
        let mut c = copies.env.client().await;
        let (pid, _) = c.setup(&copies.repo).await;
        copies.edits(&mut c, pid, &one.join("a.rs")).await;
        told(&mut c).await;
        Finished {
            copies,
            c,
            pid,
            one,
        }
    }

    async fn diff(&mut self) -> Value {
        let of = json!({"project_id": self.pid, "path": self.one});
        self.c.ask("copy.diff", of).await
    }

    async fn merge(&mut self, head: &str) -> Result<Value, (String, String)> {
        merge(&mut self.c, self.pid, &self.one, head).await
    }

    fn state(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut state = BTreeMap::new();
        for folder in [&self.copies.repo, &self.one] {
            add_state(folder, &mut state);
        }
        state
    }

    async fn is_refused(&mut self, path: &Path, head: &str, why: (&str, &str), case: &str) {
        let before = self.state();
        let (code, says) = merge(&mut self.c, self.pid, path, head).await.unwrap_err();
        assert_eq!(code, why.0, "{case}: {says}");
        assert!(says.contains(why.1), "{case}: {says}");
        assert!(self.state() == before, "{case}: something was changed");
    }
}

async fn merge(
    c: &mut Client,
    project: i64,
    path: &Path,
    head: &str,
) -> Result<Value, (String, String)> {
    let of = json!({"project_id": project, "path": path, "head": head});
    c.try_ask("copy.merge", of).await
}

fn add_state(at: &Path, state: &mut BTreeMap<PathBuf, Vec<u8>>) {
    let Ok(entries) = std::fs::read_dir(at) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.ends_with(".git/objects") {
            continue;
        }
        let is_folder = path.is_dir();
        let holds = if is_folder {
            vec![]
        } else {
            std::fs::read(&path).unwrap()
        };
        state.insert(path.clone(), holds);
        if is_folder {
            add_state(&path, state);
        }
    }
}

fn read(folder: &Path, file: &str) -> String {
    std::fs::read_to_string(folder.join(file)).unwrap()
}

fn install(repo: &Path, hook: &str, marks: &str) {
    let hook = repo.join(".git/hooks").join(hook);
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\n{marks}\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn a_copy_is_shown_as_a_diff() {
    let mut f = Finished::new("").await;
    commit(&f.copies.repo, "d.rs", "main's own\n");
    write(&f.copies.repo, ".git/info/exclude", ".env\ntarget/\n");
    std::fs::write(f.one.join("bin"), b"\0\x01").unwrap();
    std::fs::remove_file(f.one.join("b.rs")).unwrap();
    git(&f.one, &["add", "."]);
    git(&f.one, &["commit", "-q", "-m", "more"]);
    let files = json!([
        {"path": "a.rs", "hunks": [{"old_start": 1, "new_start": 1, "lines": ["-one", "+of one"]}]},
        {"path": "b.rs", "change": "deleted",
            "hunks": [{"old_start": 1, "new_start": 0, "lines": ["-one"]}]},
        {"path": "bin", "change": "added", "cut": {"kind": "unreadable"}},
        {"path": "c.rs", "change": "added",
            "hunks": [{"old_start": 0, "new_start": 1, "lines": ["+new"]}]},
    ]);
    let clean = json!({"head": head(&f.one), "files": files, "count": 4,
        "uncommitted": false, "ignored": []});
    assert_eq!(f.diff().await, clean);

    write(&f.one, "later.rs", "not committed\n");
    write(&f.one, ".env", "secret\n");
    std::fs::create_dir(f.one.join("target")).unwrap();
    write(&f.one, "target/out", "built\n");
    let more = json!({"uncommitted": true, "ignored": [".env", "target/"]});
    assert_eq!(f.diff().await, with(&clean, &more));
}

#[tokio::test]
async fn a_file_that_became_a_link_keeps_the_next_files_diff_its_own() {
    let mut f = Finished::new("").await;
    std::fs::remove_file(f.one.join("b.rs")).unwrap();
    std::os::unix::fs::symlink("a.rs", f.one.join("b.rs")).unwrap();
    git(&f.one, &["commit", "-qam", "link"]);
    let files = f.diff().await["files"].clone();
    let lines = |at: usize| -> Vec<Value> {
        let hunks = files[at]["hunks"].as_array().unwrap().iter();
        hunks.map(|hunk| hunk["lines"].clone()).collect()
    };
    assert_eq!(lines(1), [json!(["-one"]), json!(["+a.rs"])]);
    assert_eq!(lines(2), [json!(["+new"])]);
}

#[tokio::test]
async fn a_big_diff_is_cut() {
    let mut f = Finished::new("").await;
    write(&f.copies.repo, ".git/info/exclude", "*.log\n");
    for n in 0..205 {
        write(&f.one, &format!("n{n:03}"), "new\n");
        write(&f.one, &format!("n{n:03}.log"), "ignored\n");
    }
    commit(&f.one, "b.rs", &"a longer line\n".repeat(7000));
    let diff = f.diff().await;
    assert_eq!(diff["count"], 3 + 205);
    assert_eq!(diff["ignored"].as_array().unwrap().len(), 200);
    let files = diff["files"].as_array().unwrap();
    assert_eq!(files.len(), 200);
    let size = json!({"added": 7000, "removed": 1, "places": 1});
    let cut = json!({"kind": "first_part", "size": size, "kept": false});
    assert_eq!(files[1]["cut"], cut);
    assert_eq!(files[0].get("cut"), None);
    assert_eq!(files[199]["path"], "n196");
    assert_eq!(files[199]["hunks"][0]["lines"], json!(["+new"]));

    commit(&f.one, "b.rs", &"a longer line\n".repeat(700_000));
    let diff = f.diff().await;
    let unreadable = json!({"kind": "unreadable"});
    let cuts = [0, 1, 2].map(|at: usize| diff["files"][at]["cut"].clone());
    assert_eq!(cuts, [json!(null), unreadable.clone(), unreadable]);
    assert_eq!(diff["count"], 3 + 205);
}

#[tokio::test]
async fn a_merged_copy_is_gone_and_its_branch_stays() {
    let mut f = Finished::new("").await;
    let repo = f.copies.repo.clone();
    commit(&repo, "d.rs", "main's own\n");
    write(&repo, "b.rs", "not committed\n");
    write(&repo, ".git/info/exclude", "target\n");
    write(&f.one, "target", "built\n");
    git(&repo, &["config", "branch.main.mergeOptions", "--squash"]);
    git(&repo, &["config", "merge.verifySignatures", "true"]);
    let (mains, ones) = (head(&repo), head(&f.one));
    let seen = f.diff().await["head"].as_str().unwrap().to_owned();
    assert_eq!(seen, ones);
    let merged = f.merge(&seen).await.unwrap();
    assert_eq!(merged, json!({"commit": head(&repo)}));
    let files = ["a.rs", "b.rs", "c.rs", "d.rs"].map(|file| read(&repo, file));
    assert_eq!(
        files,
        ["of one\n", "not committed\n", "new\n", "main's own\n"]
    );
    assert_eq!(git(&repo, &["status", "--porcelain"]), "M b.rs");
    let parents = git(&repo, &["log", "-1", "--format=%P|%s"]);
    assert_eq!(parents, format!("{mains} {ones}|Merge branch 'one'"));
    assert_eq!(git(&repo, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(git(&repo, &["rev-parse", "one"]), ones);
    assert!(!f.one.exists());
    let trees = git(&repo, &["worktree", "list", "--porcelain"]);
    assert_eq!(trees.matches("worktree ").count(), 1, "{trees}");
    assert_eq!(told(&mut f.c).await["copies"], json!([]));
}

#[tokio::test]
async fn a_commit_after_the_diff_is_refused() {
    let mut f = Finished::new("").await;
    let seen = f.diff().await["head"].as_str().unwrap().to_owned();
    commit(&f.one, "later.rs", "new\n");
    let one = f.one.clone();
    let why = ("conflict", "newer commit");
    f.is_refused(&one, &seen, why, "a commit").await;
    let seen = f.diff().await["head"].as_str().unwrap().to_owned();
    f.merge(&seen).await.unwrap();
    assert_eq!(read(&f.copies.repo, "later.rs"), "new\n");
}

#[tokio::test]
async fn a_conflict_leaves_both_sides() {
    let mut f = Finished::new("").await;
    commit(&f.copies.repo, "a.rs", "main's\n");
    let one = f.one.clone();
    let why = ("bad_request", "both sides changed a.rs");
    f.is_refused(&one, &head(&one), why, "a conflict").await;
}

type Prepare = fn(&Path, &Path);

#[tokio::test]
async fn a_refused_merge_changes_nothing() {
    let cases: [(&str, Prepare, &str); 10] = [
        (
            "changed",
            |_, one| write(one, "b.rs", "x\n"),
            "not committed: b.rs",
        ),
        (
            "new-file",
            |_, one| write(one, "e.rs", "x\n"),
            "not committed: e.rs",
        ),
        (
            "assumed-unchanged",
            |_, one| {
                git(one, &["update-index", "--assume-unchanged", "b.rs"]);
                write(one, "b.rs", "x\n");
            },
            "told not to look at b.rs",
        ),
        (
            "skipped",
            |_, one| {
                git(one, &["update-index", "--skip-worktree", "b.rs"]);
                write(one, "b.rs", "x\n");
            },
            "told not to look at b.rs",
        ),
        (
            "locked",
            |repo, one| _ = git(repo, &["worktree", "lock", one.to_str().unwrap()]),
            "locked",
        ),
        (
            "gone",
            |_, one| std::fs::remove_dir_all(one).unwrap(),
            "not there any more",
        ),
        (
            "detached",
            |_, one| _ = git(one, &["checkout", "-q", "--detach"]),
            "no branch",
        ),
        (
            "merging",
            |_, one| assert!(!try_git(one, &["merge", "main"]).status.success()),
            "a merge has begun in",
        ),
        (
            "rebasing",
            |_, one| assert!(!try_git(one, &["rebase", "main"]).status.success()),
            "a rebase has begun in",
        ),
        (
            "one-inside",
            |repo, one| {
                write(repo, ".git/info/exclude", "inner\n");
                add_copy(repo, &one.join("inner"), "inner");
            },
            "another copy stands in it",
        ),
    ];
    let mut f = Finished::new("").await;
    let repo = f.copies.repo.clone();
    for (case, ..) in cases {
        add_copy(&repo, &f.copies.at(case), case);
        commit(&f.copies.at(case), "a.rs", "of the copy\n");
    }
    commit(&repo, "a.rs", "main's\n");
    for (case, prepare, says) in cases {
        let copy = f.copies.at(case);
        prepare(&repo, &copy);
        let seen = match case {
            "gone" => git(&repo, &["rev-parse", case]),
            _ => head(&copy),
        };
        (f.copies.edits(&mut f.c, f.pid, &copy.join("a.rs"))).await;
        f.one.clone_from(&copy);
        let why = ("bad_request", says);
        f.is_refused(&copy, &seen, why, case).await;
    }
}

#[tokio::test]
async fn a_main_folder_that_cannot_take_the_merge_stays_as_it_is() {
    let cases: [(&str, Prepare, &str); 8] = [
        (
            "main changed",
            |repo, _| write(repo, "a.rs", "x\n"),
            "would overwrite a.rs, not committed in MAIN",
        ),
        (
            "main new",
            |repo, _| write(repo, "c.rs", "x\n"),
            "would overwrite c.rs, not committed in MAIN",
        ),
        (
            "main ignored",
            |repo, one| {
                write(repo, ".git/info/exclude", ".env\n");
                write(repo, ".env", "secret\n");
                write(one, ".env", "theirs\n");
                git(one, &["add", "-f", ".env"]);
                git(one, &["commit", "-q", "-m", "env"]);
            },
            "would overwrite .env, not committed in MAIN",
        ),
        (
            "main in the way of a folder",
            |repo, one| {
                std::fs::create_dir(one.join("dir")).unwrap();
                commit(one, "dir/e.rs", "new\n");
                write(repo, "dir", "a file\n");
            },
            "would overwrite dir, not committed in MAIN",
        ),
        (
            "main merging",
            |repo, _| {
                git(repo, &["branch", "other"]);
                commit(repo, "b.rs", "main's\n");
                git(repo, &["checkout", "-q", "other"]);
                commit(repo, "b.rs", "other's\n");
                assert!(!try_git(repo, &["merge", "main"]).status.success());
            },
            "a merge has begun in MAIN",
        ),
        (
            "main rebasing",
            |repo, _| {
                git(repo, &["branch", "other"]);
                commit(repo, "b.rs", "main's\n");
                git(repo, &["checkout", "-q", "other"]);
                commit(repo, "b.rs", "other's\n");
                assert!(!try_git(repo, &["rebase", "main"]).status.success());
            },
            "a rebase has begun in MAIN",
        ),
        (
            "main detached",
            |repo, _| _ = git(repo, &["checkout", "-q", "--detach"]),
            "no branch is checked out in MAIN",
        ),
        (
            "nobody's name",
            |repo, _| _ = git(repo, &["config", "user.name", ""]),
            "git commit-tree",
        ),
    ];
    for (case, prepare, says) in cases {
        let mut f = Finished::new("").await;
        let (repo, one) = (f.copies.repo.clone(), f.one.clone());
        prepare(&repo, &one);
        let says = says.replace("MAIN", repo.to_str().unwrap());
        let why = ("bad_request", says.as_str());
        f.is_refused(&one, &head(&one), why, case).await;
    }
}

#[tokio::test]
async fn what_is_no_copy_of_the_project_is_not_merged() {
    let mut f = Finished::new("").await;
    let (repo, one, users) = (f.copies.repo.clone(), f.one.clone(), f.copies.at("users"));
    add_copy(&repo, &users, "users");
    let not_one = ("not_found", "no copy");
    f.is_refused(&users, &head(&users), not_one, "nobody's")
        .await;
    f.is_refused(&one.join("x"), &head(&one), not_one, "nowhere")
        .await;
    let main = ("bad_request", "is the folder itself");
    f.is_refused(&repo, &head(&repo), main, "main").await;
    f.pid = 999;
    let unknown = ("not_found", "no project 999");
    f.is_refused(&one, &head(&one), unknown, "project").await;
}

#[tokio::test]
async fn a_copy_where_somebody_still_works_is_not_merged() {
    let one = "cd ../one && make";
    let bash = |more: Value| call("t1", "Bash", &with(&json!({"command": one}), &more));
    let begun = |tool: &str, kind: &str| {
        json!({"type": "system", "subtype": "task_started", "task_id": "x", "tool_use_id": tool,
            "description": "d", "is_backgrounded": true, "task_type": kind})
        .to_string()
    };
    let edit = json!({"file_path": "../one/a.rs", "old_string": "a", "new_string": "b"});
    let edited = json!({"type": "tool_result", "tool_use_id": "e", "content": "ok"});
    let edited =
        json!({"type": "user", "parent_tool_use_id": "t1", "message": {"content": [edited]}});
    let command = vec![
        bash(json!({"run_in_background": true})),
        begun("t1", "local_bash"),
        tool_result_line("t1"),
        result_line("done"),
    ];
    let agent = vec![
        call(
            "t1",
            "Agent",
            &json!({"description": "d", "prompt": "p", "run_in_background": true}),
        ),
        begun("t1", "local_agent"),
        call_of(Some("t1"), "e", "Edit", &edit),
        edited.to_string(),
        tool_result_line("t1"),
        result_line("done"),
    ];
    for (case, lines, in_the_copy) in [
        (
            "a reply",
            vec![bash(json!({})), tool_result_line("t1")],
            false,
        ),
        ("a reply in the copy", vec![], true),
        ("a command", command, false),
        ("an agent", agent, false),
    ] {
        let mut f = Finished::new(HOLD).await;
        let lines = [&[init_line()], &lines[..]].concat().join("\n") + "\n";
        write(f.copies.env.dir.path(), "fixture.ndjson", &lines);
        let ends = lines.contains(&result_line("done"));
        let folder = if in_the_copy { &f.one } else { &f.copies.repo };
        let (_, chat) = f.c.setup(&folder.clone()).await;
        let started = f.c.start(chat, "go").await.unwrap();
        let reply = started["assistant_node"]["id"].as_i64().unwrap();
        if ends {
            f.c.finished(reply).await;
        } else if !in_the_copy {
            (f.c.wait_event(|e| matches!(e, Event::ToolResult { .. }))).await;
        }
        let one = f.one.clone();
        let why = ("busy", "still works in");
        f.is_refused(&one, &head(&one), why, case).await;
        if !ends {
            f.c.call("turn.cancel", json!({"node_id": reply})).await;
            f.c.finished(reply).await;
            f.merge(&head(&one)).await.unwrap();
        }
    }
}

#[tokio::test]
async fn a_chat_of_the_copy_whose_reply_names_no_folder_yet_keeps_it_from_the_merge() {
    let later = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(&later, init_line() + "\n").unwrap();
    let extra = format!(
        "{HOLD} FAKE_CLAUDE_LATER_FIXTURE='{}'",
        later.path().display()
    );
    let mut f = Finished::new(&extra).await;
    let last = f.c.nodes(f.pid).await.iter().map(|node| node.id).max();
    let started = f.c.start(last.unwrap(), "go on").await.unwrap();
    let reply = started["assistant_node"]["id"].as_i64().unwrap();
    let one = f.one.clone();
    let why = ("busy", "still at work");
    f.is_refused(&one, &head(&one), why, "no tool call").await;
    f.c.call("turn.cancel", json!({"node_id": reply})).await;
    f.c.finished(reply).await;
    f.merge(&head(&one)).await.unwrap();
}

#[tokio::test]
async fn a_folder_that_became_a_file_or_a_link_is_merged() {
    for (case, own) in [("a file", false), ("a link", false), ("a file", true)] {
        let mut f = Finished::new("").await;
        let (repo, one) = (f.copies.repo.clone(), f.one.clone());
        write(&repo, ".git/info/exclude", "*.log\n");
        std::fs::create_dir_all(repo.join("dir/in")).unwrap();
        commit(&repo, "dir/a", "one\n");
        commit(&repo, "dir/in/b", "one\n");
        std::os::unix::fs::symlink("dir", repo.join("link")).unwrap();
        git(&repo, &["add", "link"]);
        git(&repo, &["commit", "-q", "-m", "link"]);
        git(&one, &["merge", "-q", "--no-edit", "main"]);
        git(&one, &["rm", "-r", "-q", "dir", "link"]);
        std::fs::create_dir(one.join("link")).unwrap();
        write(&one, "link/a", "in a folder\n");
        match case {
            "a file" => write(&one, "dir", "a file\n"),
            _ => std::os::unix::fs::symlink("a.rs", one.join("dir")).unwrap(),
        }
        git(&one, &["add", "."]);
        git(&one, &["commit", "-q", "-m", case]);
        if own {
            write(&repo, "dir/in/own.log", "mine\n");
            let why = (
                "bad_request",
                "would overwrite dir/in/own.log, not committed",
            );
            f.is_refused(&one, &head(&one), why, case).await;
            continue;
        }
        let merged = f.merge(&head(&one)).await.unwrap();
        assert_eq!(merged, json!({"commit": head(&repo)}), "{case}");
        assert!(!repo.join("dir").symlink_metadata().unwrap().is_dir());
        assert_eq!(read(&repo, "link/a"), "in a folder\n");
        assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    }
}

#[tokio::test]
async fn an_ignored_file_where_the_merge_needs_a_folder_is_refused_before_git_is_asked() {
    let mut f = Finished::new("").await;
    let one = f.one.clone();
    write(&f.copies.repo, ".git/info/exclude", "out\n");
    write(&f.copies.repo, "out", "mine\n");
    std::fs::create_dir(one.join("out")).unwrap();
    write(&one, "out/a", "theirs\n");
    git(&one, &["add", "-f", "out/a"]);
    git(&one, &["commit", "-q", "-m", "out"]);
    let why = ("bad_request", "would overwrite out, not committed");
    f.is_refused(&one, &head(&one), why, "ignored").await;
}

#[tokio::test]
async fn a_copy_with_a_folder_that_cannot_be_emptied_stays_whole() {
    let mut f = Finished::new("").await;
    let one = f.one.clone();
    write(&f.copies.repo, ".git/info/exclude", "cache/\n");
    let closed = one.join("cache/mod");
    std::fs::create_dir_all(&closed).unwrap();
    write(&closed, "a.go", "package a\n");
    let mode = |mode| std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(&closed, mode(0o555)).unwrap();
    let mut before = BTreeMap::new();
    add_state(&one, &mut before);
    let merged = f.merge(&head(&one)).await.unwrap();
    let mut after = BTreeMap::new();
    add_state(&one, &mut after);
    std::fs::set_permissions(&closed, mode(0o755)).unwrap();
    assert!(before == after, "{merged}");
    let kept = merged["kept"].as_str().unwrap();
    assert!(kept.contains(closed.to_str().unwrap()), "{kept}");
    assert_eq!(told(&mut f.c).await["copies"][0]["path"], json!(one));
    let again = f.merge(&head(&one)).await.unwrap();
    assert_eq!(again, json!({"commit": merged["commit"]}));
    assert!(!one.exists());
}

#[tokio::test]
async fn a_copy_that_cannot_be_deleted_stays_and_is_told() {
    let mut f = Finished::new("").await;
    let sub = f.copies.at("sub");
    std::fs::create_dir(&sub).unwrap();
    repo_at(&sub);
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    git(
        &f.one,
        &[&add[..], &[sub.to_str().unwrap(), "sub"]].concat(),
    );
    git(&f.one, &["commit", "-q", "-m", "sub"]);
    let merged = f.merge(&head(&f.one)).await.unwrap();
    assert_eq!(merged["commit"], json!(head(&f.copies.repo)));
    let kept = merged["kept"].as_str().unwrap();
    assert!(kept.contains("submodules"), "{kept}");
    assert_eq!(read(&f.copies.repo, "c.rs"), "new\n");
    assert_eq!(read(&f.one, "c.rs"), "new\n");
    let copies = told(&mut f.c).await["copies"].clone();
    assert_eq!(copies[0]["path"], json!(f.one));
    assert_eq!(copies[0]["ahead"], 0);
}

#[tokio::test]
async fn a_merged_copy_left_behind_is_deleted() {
    let mut f = Finished::new("").await;
    let repo = f.copies.repo.clone();
    git(&repo, &["merge", "-q", "one"]);
    write(&repo, "a.rs", "not committed\n");
    let was = head(&repo);
    let merged = f.merge(&head(&f.one)).await.unwrap();
    assert_eq!(merged, json!({"commit": was}));
    assert_eq!(head(&repo), was);
    assert_eq!(read(&repo, "a.rs"), "not committed\n");
    assert!(!f.one.exists());
}

#[tokio::test]
async fn two_clicks_merge_once() {
    let mut f = Finished::new("").await;
    let mut second = f.copies.env.client().await;
    let (pid, one, seen) = (f.pid, f.one.clone(), head(&f.one));
    let both = tokio::join!(f.merge(&seen), merge(&mut second, pid, &one, &seen));
    let (won, lost) = match both {
        (Ok(won), Err(lost)) | (Err(lost), Ok(won)) => (won, lost),
        both => panic!("{both:?}"),
    };
    assert_eq!(won, json!({"commit": head(&f.copies.repo)}));
    assert_eq!(lost.0, "not_found");
    let merges = ["rev-list", "--count", "--merges", "HEAD"];
    assert_eq!(git(&f.copies.repo, &merges), "1");
    assert_eq!(list(&mut f.c, pid).await, [json!(null); 0]);
}

struct Programs<'a> {
    case: &'a str,
    hooks: &'a [&'a str],
    keys: &'a [&'a str],
    attributes: &'a str,
    refused: Option<&'a str>,
}

#[tokio::test]
async fn no_program_of_the_folder_runs_in_a_merge() {
    let hooks = [
        "post-checkout",
        "post-index-change",
        "post-merge",
        "pre-merge-commit",
        "reference-transaction",
    ];
    let cases = [
        Programs {
            case: "hooks",
            hooks: &hooks,
            keys: &["core.fsmonitor"],
            attributes: "",
            refused: None,
        },
        Programs {
            case: "a merge program",
            hooks: &[],
            keys: &["merge.x.driver"],
            attributes: "a.rs merge=x\n",
            refused: Some("both sides changed a.rs"),
        },
        Programs {
            case: "a filter",
            hooks: &[],
            keys: &["filter.x.clean", "filter.x.smudge"],
            attributes: "c.rs filter=x\n",
            refused: Some("the filter x"),
        },
    ];
    for programs in cases {
        let Programs { case, refused, .. } = programs;
        let mut f = Finished::new("").await;
        let (repo, one) = (f.copies.repo.clone(), f.one.clone());
        if case == "a merge program" {
            let lines = |first: &str, last: &str| format!("{first}\n2\n3\n4\n5\n{last}\n");
            commit(&repo, "a.rs", &lines("one", "six"));
            git(&one, &["reset", "-q", "--hard", "main"]);
            commit(&one, "a.rs", &lines("one", "of one"));
            commit(&repo, "a.rs", &lines("main's", "six"));
        }
        write(&repo, ".git/info/attributes", programs.attributes);
        let mark = f.copies.at("mark");
        let marks = format!("touch '{}'; cat", mark.display());
        for hook in programs.hooks {
            install(&repo, hook, &marks);
        }
        for key in programs.keys {
            git(&repo, &["config", key, &marks]);
        }
        let ones = head(&one);
        let trap = match refused {
            None => {
                f.merge(&ones).await.unwrap();
                ["commit", "--allow-empty", "-qmx"]
            }
            Some(says) => {
                let why = ("bad_request", says);
                f.is_refused(&one, &ones, why, case).await;
                ["merge", "-q", "one"]
            }
        };
        assert!(!mark.exists(), "{case}: a program of the folder ran");
        try_git(&repo, &trap);
        assert!(mark.exists(), "{case}: the trap does not work");
    }
}

#[tokio::test]
async fn agents_have_no_tool_for_copies() {
    let mut f = Finished::new(HOLD).await;
    f.diff().await;
    let spawns = [
        init_line(),
        spawn_line("s1", json!({"name": "n", "task": "t"})),
    ];
    write(
        f.copies.env.dir.path(),
        "fixture.ndjson",
        &(spawns.join("\n") + "\n"),
    );
    let chat = f.c.new_chat(f.pid).await;
    calls(&mut f.c, chat, "go", 1).await;
    let mut mcp = Mcp::start(&f.copies.env.argv(1)).await;
    let tools = mcp.ask("tools/list", json!({})).await.unwrap();
    let names = tools["tools"].as_array().unwrap().iter();
    let names: Vec<_> = names.map(|tool| tool["name"].as_str().unwrap()).collect();
    let of_copies = |name: &&&str| name.contains("copy") || name.contains("merge");
    assert!(names.contains(&"spawn_agent"), "{names:?}");
    assert_eq!(names.iter().find(of_copies), None);
    let of = json!({"project_id": f.pid, "path": f.one, "head": head(&f.one)});
    let before = f.state();
    for method in ["copy.diff", "copy.merge"] {
        let as_a_tool = json!({"name": method, "arguments": of});
        for (ask, with) in [("tools/call", &as_a_tool), (method, &of)] {
            assert_eq!(mcp.ask(ask, with.clone()).await, Some(json!(null)), "{ask}");
        }
    }
    assert!(f.state() == before, "an agent merged a copy");
}

#[tokio::test]
async fn a_copy_is_merged_once_and_a_repeat_leaves_the_repo_as_it_is() {
    let mut f = Finished::new("").await;
    let of = json!({"project_id": f.pid, "path": f.one, "head": head(&f.one)});
    let merge = Asked::new(&f.c, ID, "copy.merge", of);
    assert!(is_new(&merge.by(&mut f.c).await)["commit"].is_string());
    let after = f.state();
    assert_eq!(is_again(&merge.by(&mut f.c).await), &Value::Null);
    assert!(f.state() == after, "the repeat changed something");
}

#[tokio::test]
async fn a_file_in_a_copy_is_read_by_a_window_elsewhere_once_a_chat_worked_there() {
    let copies = Copies::of(&["fix"]).await;
    let mut c = copies.env.client().await;
    let (project, _) = c.setup(&copies.repo).await;
    let file = copies.at("fix").join("a.rs");
    let read = json!({"project_id": project, "path": file, "from": 0, "most": 9});
    let refused = c.try_ask("file.read", read.clone()).await.unwrap_err();
    assert_eq!(refused.0, "not_allowed");
    copies.edits(&mut c, project, &file).await;
    for _ in 0..2 {
        let piece = c.ask("file.read", read.clone()).await;
        assert_eq!(
            (&piece["path"], &piece["data"]),
            (&json!(file), &json!("b25lCg=="))
        );
    }
}
