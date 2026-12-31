use crate::agy_chats::{self, ONE};
use crate::harness::*;
use crate::spawned::{HOLD, Mcp, calls, ended, spawn_line};
use clerse_protocol::Event;
use serde_json::{Value, json};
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
