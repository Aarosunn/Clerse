use crate::harness::*;
use crate::repos::named;
use crate::spawned::until;
use clerse_protocol::Event;
use serde_json::{Value, json};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

const LINK: &str = "CLAUDE.local.md";

fn git(at: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(at)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn status(at: &Path) -> String {
    git(at, &["status", "--porcelain", "--untracked-files=all"])
}

fn repo(env: &Env, name: &str) -> PathBuf {
    let repo = env.dir.path().canonicalize().unwrap().join(name);
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["commit", "-qm", "a", "--allow-empty"]);
    repo
}

fn exclude(repo: &Path) -> PathBuf {
    let named = git(repo, &["rev-parse", "--git-path", "info/exclude"]);
    repo.join(named.trim_end())
}

fn excluded(repo: &Path) -> Vec<u8> {
    std::fs::read(exclude(repo)).unwrap_or_default()
}

fn lines(repo: &Path) -> usize {
    let text = String::from_utf8(excluded(repo)).unwrap();
    text.lines().filter(|line| *line == LINK).count()
}

fn leads_to(repo: &Path) -> Option<PathBuf> {
    std::fs::read_link(repo.join(LINK)).ok()
}

fn is_linked(repo: &Path, home: &Path) -> bool {
    leads_to(repo) == Some(home.join("CLAUDE.md")) && status(repo).is_empty()
}

fn is_clean(repo: &Path) -> bool {
    std::fs::symlink_metadata(repo.join(LINK)).is_err() && lines(repo) == 0
}

struct Project {
    id: i64,
    home: PathBuf,
}

async fn project(c: &mut Client, name: &str) -> Project {
    let made = c.ask("project.create", json!({"name": name})).await;
    let id = made["id"].as_i64().unwrap();
    c.ask("events.subscribe", json!({"project_id": id})).await;
    let home = made["home"].as_str().unwrap().into();
    Project { id, home }
}

async fn chat(c: &mut Client, project: &Project, repos: &[&Path]) -> i64 {
    let with = json!({"project_id": project.id, "repos": repos});
    c.ask("branch.create", with).await["id"].as_i64().unwrap()
}

async fn rules_go(c: &mut Client, project: &Project, to: &str) {
    let go = json!({"project_id": project.id, "rules_go": to});
    c.ask("project.update", go).await;
}

fn reason_in(chats: &Value, repo: &Path) -> Option<String> {
    let chats = chats.as_array().unwrap().iter();
    let repos = chats.flat_map(|chat| chat["repos"].as_array().unwrap());
    let its: Vec<_> = repos.filter(|of| of["path"] == json!(repo)).collect();
    assert!(!its.is_empty(), "no chat has {repo:?}");
    its[0]["not_linked"].as_str().map(Into::into)
}

async fn reason(c: &mut Client, project: &Project, repo: &Path) -> Option<String> {
    let all = c.ask("repo.list", json!({"project_id": project.id})).await;
    reason_in(&all, repo)
}

async fn told_reason(c: &mut Client, repo: &Path) -> Option<String> {
    let has = |event: &Event| {
        let event = json!(event);
        let repos = event["chat"]["repos"].as_array();
        event["event"] == "chat_repos_updated"
            && repos.is_some_and(|all| all.iter().any(|of| of["path"] == json!(repo)))
    };
    let event = json!(c.wait_event(has).await);
    reason_in(&json!([event["chat"]]), repo)
}

#[tokio::test]
async fn a_link_comes_and_goes_without_a_trace() {
    let env = Env::new("allow").await;
    let names = ["as git makes it", "no line end", "empty", "none", "a link"];
    let repos = names.map(|name| repo(&env, name));
    let [_, unended, empty, none, linked] = &repos;
    std::fs::write(exclude(unended), "*.tmp").unwrap();
    let private = std::fs::Permissions::from_mode(0o640);
    std::fs::set_permissions(exclude(unended), private).unwrap();
    std::fs::write(exclude(empty), "").unwrap();
    std::fs::remove_dir_all(exclude(none).parent().unwrap()).unwrap();
    let elsewhere = env.dir.path().join("my excludes");
    std::fs::write(&elsewhere, "*.o\n").unwrap();
    std::fs::remove_file(exclude(linked)).unwrap();
    symlink(&elsewhere, exclude(linked)).unwrap();
    let before = repos.each_ref().map(|repo| excluded(repo));

    let mut c = env.client().await;
    let own = project(&mut c, "own").await;
    let paths = repos.each_ref().map(PathBuf::as_path);
    let mut last = chat(&mut c, &own, &paths).await;
    rules_go(&mut c, &own, "linked").await;
    let once = repos.each_ref().map(|repo| excluded(repo));
    for again in ["at once", "set again", "after a message"] {
        for (repo, once) in repos.iter().zip(&once) {
            assert!(is_linked(repo, &own.home), "{again}: {repo:?}");
            assert_eq!(lines(repo), 1, "{again}: {repo:?}");
            assert_eq!(excluded(repo), *once, "{again}: {repo:?}");
            assert_eq!(reason(&mut c, &own, repo).await, None);
        }
        match again {
            "at once" => rules_go(&mut c, &own, "linked").await,
            _ => last = c.turn(last, "hi").await,
        }
    }
    rules_go(&mut c, &own, "clerse").await;
    for (repo, before) in repos.iter().zip(&before) {
        assert!(is_clean(repo), "{repo:?}");
        assert_eq!(excluded(repo), *before, "{repo:?}");
        let folder = exclude(repo);
        let names = std::fs::read_dir(folder.parent().unwrap()).unwrap();
        assert_eq!(names.count(), 1, "{repo:?}: nothing is left beside it");
    }
    let is = exclude(unended).metadata().unwrap().permissions().mode();
    assert_eq!(is & 0o777, 0o640);
    assert_eq!(std::fs::read_link(exclude(linked)).unwrap(), elsewhere);

    rules_go(&mut c, &own, "linked").await;
    for repo in [unended, empty] {
        let text = [&excluded(repo)[..], b"*.later\n"].concat();
        std::fs::write(exclude(repo), text).unwrap();
    }
    rules_go(&mut c, &own, "repo").await;
    assert_eq!(excluded(unended), b"*.tmp\n*.later\n");
    assert_eq!(excluded(empty), b"*.later\n");
}

#[tokio::test]
async fn what_is_not_ours_stays() {
    let env = Env::new("allow").await;
    let names = [
        "own", "tracked", "deleted", "else", "shown", "agents", "dangling",
    ];
    let repos = names.map(|name| repo(&env, name));
    let [
        written,
        tracked,
        deleted,
        elsewhere,
        shown,
        agents,
        dangling,
    ] = &repos;
    for repo in [written, tracked, deleted] {
        std::fs::write(repo.join(LINK), "mine").unwrap();
    }
    for repo in [tracked, deleted] {
        git(repo, &["add", LINK]);
        git(repo, &["commit", "-qm", "b"]);
    }
    std::fs::remove_file(deleted.join(LINK)).unwrap();
    symlink("README.md", elsewhere.join(LINK)).unwrap();
    std::fs::write(shown.join(".gitignore"), format!("!{LINK}\n")).unwrap();
    std::fs::write(agents.join("AGENTS.md"), "be kind").unwrap();
    std::fs::remove_file(exclude(dangling)).unwrap();
    symlink("nowhere", exclude(dangling)).unwrap();
    let plain = env.dir.path().canonicalize().unwrap().join("plain");
    std::fs::create_dir(&plain).unwrap();

    let state = |repo: &Path| {
        let (text, to) = (std::fs::read(repo.join(LINK)).ok(), leads_to(repo));
        let is_repo = repo.join(".git").exists();
        (text, to, is_repo.then(|| (excluded(repo), status(repo))))
    };
    let all: Vec<&Path> = (repos.iter().chain([&plain]))
        .map(PathBuf::as_path)
        .collect();
    let before: Vec<_> = all.iter().map(|repo| state(repo)).collect();
    let whys = [
        "already",
        "tracks",
        "tracks",
        "already",
        ".gitignore",
        "AGENTS.md",
        "exclude",
        "no repository",
    ];
    let mut c = env.client().await;
    let own = project(&mut c, "own").await;
    let last = chat(&mut c, &own, &all).await;
    rules_go(&mut c, &own, "linked").await;
    for ((repo, before), why) in all.iter().zip(&before).zip(whys) {
        assert_eq!(state(repo), *before, "{repo:?}");
        let says = reason(&mut c, &own, repo).await.unwrap_or_default();
        assert!(says.contains(why), "{repo:?}: {says:?}");
    }
    assert!(!dangling.join(".git/info/nowhere").exists());
    std::fs::create_dir(agents.join(".claude")).unwrap();
    std::fs::write(agents.join(".claude/CLAUDE.md"), "be kind").unwrap();
    git(agents, &["add", "."]);
    git(agents, &["commit", "-qm", "b"]);
    c.turn(last, "hi").await;
    assert!(is_linked(agents, &own.home));
    assert_eq!(reason(&mut c, &own, agents).await, None);

    rules_go(&mut c, &own, "clerse").await;
    for (repo, before) in all.iter().zip(&before).filter(|(repo, _)| *repo != agents) {
        assert_eq!(state(repo), *before, "{repo:?}");
        assert_eq!(reason(&mut c, &own, repo).await, None);
    }
}

#[tokio::test]
async fn a_file_that_takes_the_place_of_our_link_stays_and_claude_reads_it() {
    let env = Env::new("allow").await;
    let [a, b] = ["a", "b"].map(|name| repo(&env, name));
    let before = excluded(&a);
    let mut c = env.client().await;
    let own = project(&mut c, "own").await;
    let last = chat(&mut c, &own, &[&a, &b]).await;
    rules_go(&mut c, &own, "linked").await;
    let last = c.turn(last, "one").await;
    let is_left_out = |n: usize, repo: &Path| {
        let argv = env.argv(n);
        assert_eq!(argv.matches("--settings").count(), 1, "{argv}");
        assert!(argv.contains("claudeMdExcludes"), "{argv}");
        argv.contains(repo.join(LINK).to_str().unwrap())
    };
    assert!(is_left_out(0, &a) && is_left_out(0, &b));

    let swap = |repo: &Path| {
        std::fs::remove_file(repo.join(LINK)).unwrap();
        std::fs::write(repo.join(LINK), "mine").unwrap();
    };
    swap(&a);
    c.turn(last, "two").await;
    assert!(!is_left_out(1, &a) && is_left_out(1, &b));
    let says = reason(&mut c, &own, &a).await.unwrap();
    assert!(says.contains("already"), "{says}");
    assert_eq!(excluded(&a), before, "git shows the user's file again");
    swap(&b);
    rules_go(&mut c, &own, "clerse").await;
    for repo in [&a, &b] {
        assert_eq!(std::fs::read(repo.join(LINK)).unwrap(), b"mine");
        assert_eq!(lines(repo), 0);
    }
}

#[tokio::test]
async fn each_checkout_has_its_own_line() {
    let env = Env::new("allow").await;
    let main = repo(&env, "main");
    let (tree, sub) = (main.with_file_name("tree"), main.join("sub"));
    git(
        &main,
        &["worktree", "add", "-q", tree.to_str().unwrap(), "-b", "t"],
    );
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(exclude(&main), "*.tmp").unwrap();
    let mut c = env.client().await;
    let own = project(&mut c, "own").await;
    let all = [&main, &tree, &sub].map(PathBuf::as_path);
    let with = chat(&mut c, &own, &all).await;
    rules_go(&mut c, &own, "linked").await;
    assert_eq!(exclude(&tree).canonicalize().unwrap(), exclude(&main));
    for (gone, left) in [(0, 3), (1, 2), (2, 1)] {
        for repo in &all[gone..] {
            assert!(is_linked(repo, &own.home), "{repo:?}");
        }
        assert_eq!(lines(&main), left);
        c.ask("repo.remove", named(with, all[gone])).await;
        assert_eq!(leads_to(all[gone]), None);
    }
    assert_eq!(excluded(&main), b"*.tmp");
}

#[tokio::test]
async fn the_second_project_is_told() {
    let env = Env::new("allow").await;
    let shared = repo(&env, "shared");
    let mut c = env.client().await;
    let first = project(&mut c, "the first").await;
    let second = project(&mut c, "the second").await;
    chat(&mut c, &first, &[&shared]).await;
    let last = chat(&mut c, &second, &[&shared]).await;
    rules_go(&mut c, &first, "linked").await;
    let of_first = excluded(&shared);
    for _ in 0..2 {
        rules_go(&mut c, &second, "linked").await;
        let says = told_reason(&mut c, &shared).await.unwrap();
        assert!(says.contains("the first"), "{says}");
        assert_eq!(reason(&mut c, &second, &shared).await, Some(says));
        assert_eq!(reason(&mut c, &first, &shared).await, None);
        rules_go(&mut c, &second, "clerse").await;
        assert_eq!(told_reason(&mut c, &shared).await, None);
        assert!(is_linked(&shared, &first.home));
        assert_eq!(excluded(&shared), of_first);
    }
    rules_go(&mut c, &second, "linked").await;
    assert!(told_reason(&mut c, &shared).await.is_some());
    rules_go(&mut c, &first, "repo").await;
    assert!(is_clean(&shared));
    let mut window = env.client().await;
    window
        .ask("events.subscribe", json!({"project_id": second.id}))
        .await;
    c.turn(last, "hi").await;
    assert!(is_linked(&shared, &second.home));
    assert_eq!(told_reason(&mut window, &shared).await, None);
}

#[tokio::test]
async fn the_last_chat_takes_the_link_along() {
    let env = Env::new("allow").await;
    let [a, b] = ["a", "b"].map(|name| repo(&env, name));
    let mut c = env.client().await;
    let own = project(&mut c, "own").await;
    rules_go(&mut c, &own, "linked").await;
    let one = chat(&mut c, &own, &[]).await;
    c.ask("repo.add", named(one, &a)).await;
    assert!(is_linked(&a, &own.home), "once it is added");
    let two = chat(&mut c, &own, &[&a, &b]).await;
    c.turn(two, "hi").await;
    assert!(is_linked(&b, &own.home), "before its first message");
    c.ask("repo.remove", named(one, &a)).await;
    assert!(is_linked(&a, &own.home), "the other chat has it");
    c.ask("repo.remove", named(two, &a)).await;
    assert!(is_clean(&a));
    assert!(is_linked(&b, &own.home));

    std::fs::write(a.join(LINK), "mine").unwrap();
    let answer = c.ask("repo.add", named(one, &a)).await;
    let says = reason_in(&json!([answer]), &a).unwrap();
    assert!(says.contains("already"), "{says}");
}

#[tokio::test]
async fn a_restart_finishes_the_work() {
    let mut env = Env::new("allow").await;
    let [a, b, late] = ["a", "b", "late"].map(|name| repo(&env, name));
    let away = |repo: &Path| repo.with_extension("away");
    let mut c = env.client().await;
    let own = project(&mut c, "own").await;
    let last = chat(&mut c, &own, &[&a, &late]).await;
    std::fs::rename(&late, away(&late)).unwrap();
    rules_go(&mut c, &own, "linked").await;
    assert!(is_linked(&a, &own.home));
    assert!(!late.exists());
    assert_eq!(reason(&mut c, &own, &late).await, None, "it is not there");
    std::fs::rename(away(&late), &late).unwrap();
    c.turn(last, "hi").await;
    assert!(is_linked(&late, &own.home), "with the next message");

    std::fs::rename(&a, away(&a)).unwrap();
    rules_go(&mut c, &own, "clerse").await;
    assert!(is_clean(&late));
    std::fs::rename(away(&a), &a).unwrap();
    assert!(leads_to(&a).is_some());
    let other = project(&mut c, "other").await;
    chat(&mut c, &other, &[&b]).await;
    env.daemon.take().unwrap().shutdown().await;
    let linked = "UPDATE projects SET rules_go = 'linked' WHERE id = ?1";
    assert_eq!(env.db().change(linked, [other.id]), 1);
    env.start().await;
    until("the old link goes", || is_clean(&a)).await;
    until("the new one comes", || is_linked(&b, &other.home)).await;
}

#[tokio::test]
async fn a_repo_that_was_moved_leaves_no_line_behind() {
    let env = Env::new("allow").await;
    let old = repo(&env, "old");
    let new = old.with_file_name("new");
    let tree = old.with_file_name("tree");
    let mut c = env.client().await;
    let own = project(&mut c, "own").await;
    let with = chat(&mut c, &own, &[&old]).await;
    let before = excluded(&old);
    rules_go(&mut c, &own, "linked").await;
    std::fs::rename(&old, &new).unwrap();
    c.ask("repo.remove", named(with, &old)).await;
    c.ask("repo.add", named(with, &new)).await;
    git(&new, &["worktree", "add", "-q", tree.to_str().unwrap()]);
    c.ask("repo.add", named(with, &tree)).await;
    assert!(is_linked(&new, &own.home) && is_linked(&tree, &own.home));
    c.ask("repo.remove", named(with, &new)).await;
    assert!(
        is_linked(&tree, &own.home),
        "a repo that is there keeps its line"
    );
    assert_eq!(lines(&new), 1);
    rules_go(&mut c, &own, "clerse").await;
    assert!(is_clean(&new) && is_clean(&tree));
    assert_eq!(excluded(&new), before);
}

#[tokio::test]
async fn the_record_of_the_links_is_set_by_nobody_else() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let own = project(&mut c, "own").await;
    let set = json!({"scope": format!("project:{}", own.id), "key": "links", "value": {}});
    let refused = c.try_ask("settings.set", set).await.unwrap_err();
    assert_eq!(refused.0, "bad_request");
}
