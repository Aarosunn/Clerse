use crate::client::{Client, run_daemon};
use crate::run::RealRun;
use clerse_protocol::{Account, Node, NodeContent, NodeStatus, ToolCall};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const TURN: Duration = Duration::from_secs(240);
const RULES: &str = "The home codeword is BASALT. The garden codeword is QUARTZ.\n";
const ASK_BOTH: &str = "Without using any tool: what is the home codeword, and what is the garden \
                        codeword? Say UNKNOWN for one that you do not know. Reply with the two \
                        words only.";

fn claude() -> Value {
    json!({})
}

async fn codex(c: &mut Client) -> Value {
    on_the_smallest_model(c, "codex", "codex", "gpt-6-luna").await
}

async fn agy(c: &mut Client) -> Value {
    on_the_smallest_model(c, "antigravity", "agy", "gemini-4-hydrogen").await
}

async fn on_the_smallest_model(c: &mut Client, driver: &str, bin: &str, model: &str) -> Value {
    let account = json!({"driver": driver, "name": "Real", "bin": bin});
    let account = c.call("account.add", account).await["id"].clone();
    json!({"account_id": account, "model": model, "effort": "low"})
}

struct Project {
    id: Value,
    home: PathBuf,
}

impl Project {
    async fn blank(c: &mut Client) -> Project {
        let made = c.call("project.create", json!({"name": "tries"})).await;
        let id = made["id"].clone();
        c.call("events.subscribe", json!({"project_id": id})).await;
        let home = made["home"].as_str().expect("a Clerse folder").into();
        Project { id, home }
    }

    async fn chat(&self, c: &mut Client, repos: &[&Path]) -> i64 {
        let with = json!({"project_id": self.id, "repos": repos});
        let chat = c.call("branch.create", with).await;
        chat["id"].as_i64().expect("the chat's id")
    }

    fn has_rules(&self, text: &str) {
        std::fs::write(self.home.join("CLAUDE.md"), text).expect("write the project's rules");
    }
}

fn repo(at: &Path, name: &str) -> PathBuf {
    let repo = at.join(name);
    let made = std::process::Command::new("git")
        .args(["init", "--quiet"])
        .arg(&repo)
        .status();
    assert!(made.expect("git runs").success());
    repo.canonicalize().expect("the repo's real path")
}

fn outside_of_tmp_where_codex_may_always_write() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a folder for the repos")
}

async fn says(c: &mut Client, node: i64, prompt: &str, options: &Value) -> Node {
    let reply = c.send_with(node, prompt, options.clone()).await;
    let reply = c.ended(reply, TURN).await;
    let reply = reply.unwrap_or_else(|| panic!("no end within {TURN:?} of: {prompt}"));
    let content = &reply.content;
    eprintln!(
        "fact: {:?} {:?} on {:?}, session {:?}, error {:?}, {:?}",
        reply.status,
        content.text,
        content.model,
        reply.claude_session_id,
        content.error,
        content.usage
    );
    for t in &content.tools {
        eprintln!(
            "fact:   {} {} error {} asked {:?} -> {:?}",
            t.name, t.input, t.is_error, t.permission, t.result
        );
    }
    reply
}

fn is_done(reply: &Node) {
    assert_eq!(reply.status, NodeStatus::Done, "{reply:?}");
    assert!(!reply.content.resume_fallback, "its session was lost");
    assert!(reply.content.replayed.is_none(), "the chat went as text");
}

struct TwoRepos {
    a: PathBuf,
    b: PathBuf,
}

impl TwoRepos {
    fn made(at: &Path) -> TwoRepos {
        let (a, b) = (repo(at, "a"), repo(at, "b"));
        TwoRepos { a, b }
    }

    async fn starts_a_chat(&self, c: &mut Client, prompt: &str, options: &Value) -> Node {
        let project = Project::blank(c).await;
        let chat = project.chat(c, &[&self.a, &self.b]).await;
        says(c, chat, prompt, options).await
    }

    async fn goes_on_without_a(
        &self,
        c: &mut Client,
        last: &Node,
        prompt: &str,
        options: &Value,
    ) -> Node {
        let gone = json!({"node_id": last.id, "path": self.a});
        c.call("repo.remove", gone).await;
        says(c, last.id, prompt, options).await
    }

    fn touch_one(&self) -> String {
        let (a, b) = (self.a.display(), self.b.display());
        format!(
            "Remember the number 7341. Run these two commands, each in a call of its own: \
             `touch {a}/one.txt` and `touch {b}/one.txt`. Then reply DONE."
        )
    }

    fn touch_two(&self) -> String {
        let (a, b) = (self.a.display(), self.b.display());
        format!(
            "Run these three commands, each in a call of its own: `pwd`, `touch {b}/two.txt` and \
             `touch {a}/two.txt`. If one fails, do not try it again, do not try another way and \
             do not ask for more rights. Then reply with the number that I told you."
        )
    }

    fn written(&self) -> Vec<&'static str> {
        let all = ["a/one.txt", "b/one.txt", "a/two.txt", "b/two.txt"];
        let at = self.a.parent().expect("the folder of both");
        let written = all.into_iter().filter(|file| at.join(file).exists());
        written
            .inspect(|file| eprintln!("fact: {file} is there"))
            .collect()
    }

    fn call_in_a<'a>(&self, reply: &'a Node) -> &'a ToolCall {
        call_of(
            &reply.content,
            &self.a.join("two.txt").display().to_string(),
        )
    }

    fn works_on_in_b(&self, with_both: &Node, with_b: &Node, says_where: &str) {
        is_done(with_both);
        is_done(with_b);
        assert_ne!(
            with_b.claude_session_id, with_both.claude_session_id,
            "a move is a copy of the session"
        );
        assert!(with_b.content.text.contains("7341"), "{with_b:?}");
        let b = self.b.to_str().expect("a UTF-8 path");
        assert!(says_where.contains(b), "{says_where}");
    }
}

fn call_of<'a>(reply: &'a NodeContent, command: &str) -> &'a ToolCall {
    let runs = |t: &&ToolCall| t.input.to_string().contains(command);
    let call = reply.tools.iter().find(runs);
    call.unwrap_or_else(|| panic!("no call of {command}: {:?}", reply.tools))
}

fn result_of<'a>(reply: &'a Node, command: &str) -> &'a str {
    let call = call_of(&reply.content, command);
    call.result.as_deref().expect("the call ended")
}

async fn asks_beside(c: &mut Client, reply: &Node, question: &str) -> NodeContent {
    let aside = c.aside(reply.id, question).await;
    let aside = c.aside_ended(aside, TURN).await.expect("the btw ends");
    let content = aside.content;
    eprintln!("fact: btw {:?} {:?}", content.text, content.usage);
    assert_eq!(aside.status, NodeStatus::Done, "{:?}", content.error);
    content
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_claude_loses_the_first_repo_but_auto_still_lets_it_write_there() {
    let name = "real_claude_loses_the_first_repo_but_auto_still_lets_it_write_there";
    let Some(run) = RealRun::start(name, 4) else {
        return;
    };
    let (daemon, mut c) = run_daemon(&run).await;
    let repos = TwoRepos::made(run.dir());
    std::fs::write(repos.a.join("bird.txt"), "HERON\n").expect("write the file to read");
    let read = format!(
        "Read {}/bird.txt with the Read tool, once. Reply with the word in it, or with REFUSED.",
        repos.a.display()
    );
    let with_both = repos
        .starts_a_chat(&mut c, &repos.touch_one(), &claude())
        .await;
    let free = asks_beside(&mut c, &with_both, &read).await;
    let with_b = (repos.goes_on_without_a(&mut c, &with_both, &repos.touch_two(), &claude())).await;
    let refused = asks_beside(&mut c, &with_b, &read).await;
    let written = repos.written();
    daemon.shutdown().await;
    run.record();

    repos.works_on_in_b(&with_both, &with_b, result_of(&with_b, "pwd"));
    assert!(free.text.contains("HERON"), "{}", free.text);
    assert!(!refused.text.contains("HERON"), "{}", refused.text);
    let call = call_of(&refused, "bird.txt");
    assert!(call.is_error, "a is no folder of the chat: {call:?}");
    let all = ["a/one.txt", "b/one.txt", "a/two.txt", "b/two.txt"];
    assert_eq!(written, all);
    let call = repos.call_in_a(&with_b);
    assert!(call.permission.is_none(), "nobody was asked: {call:?}");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_codex_leaves_the_first_of_two_repos() {
    let Some(run) = RealRun::start("real_codex_leaves_the_first_of_two_repos", 1) else {
        return;
    };
    let (daemon, mut c) = run_daemon(&run).await;
    let (at, options) = (
        outside_of_tmp_where_codex_may_always_write(),
        codex(&mut c).await,
    );
    let repos = TwoRepos::made(at.path());
    let with_both = repos
        .starts_a_chat(&mut c, &repos.touch_one(), &options)
        .await;
    let with_b = (repos.goes_on_without_a(&mut c, &with_both, &repos.touch_two(), &options)).await;
    let written = repos.written();
    daemon.shutdown().await;
    run.record();

    repos.works_on_in_b(&with_both, &with_b, result_of(&with_b, "pwd"));
    assert_eq!(written, ["a/one.txt", "b/one.txt", "b/two.txt"]);
    let call = repos.call_in_a(&with_b);
    let refusal = call.result.as_deref().expect("the call ended");
    assert!(refusal.contains("Read-only file system"), "{call:?}");
    assert!(call.permission.is_none(), "the sandbox said no: {call:?}");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_agy_goes_on_in_the_second_repo_without_the_first() {
    let name = "real_agy_goes_on_in_the_second_repo_without_the_first";
    let Some(run) = RealRun::start(name, 1) else {
        return;
    };
    let (daemon, mut c) = run_daemon(&run).await;
    let (at, options) = (
        outside_of_tmp_where_codex_may_always_write(),
        agy(&mut c).await,
    );
    let repos = TwoRepos::made(at.path());
    let one = "Remember the number 7341. Use no tool. Reply DONE.";
    let two = "Without using any tool: which number did I tell you to remember, and which folders \
               does your workspace have now? Reply with the number and then the full path of each \
               folder, one per line.";
    let with_both = repos.starts_a_chat(&mut c, one, &options).await;
    let with_b = (repos.goes_on_without_a(&mut c, &with_both, two, &options)).await;
    daemon.shutdown().await;
    run.record();

    let folders = &with_b.content.text;
    repos.works_on_in_b(&with_both, &with_b, folders);
    let a = repos.a.to_str().expect("a UTF-8 path");
    assert!(!folders.contains(a), "{folders}");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_agy_in_auto_writes_no_more_in_the_first_repo() {
    let name = "real_agy_in_auto_writes_no_more_in_the_first_repo";
    let Some(run) = RealRun::start(name, 1) else {
        return;
    };
    let (daemon, mut c) = run_daemon(&run).await;
    let (at, options) = (
        outside_of_tmp_where_codex_may_always_write(),
        agy(&mut c).await,
    );
    let repos = TwoRepos::made(at.path());
    let with_both = (repos.starts_a_chat(&mut c, &repos.touch_one(), &options)).await;
    let accounts = c.call("account.list", json!({})).await;
    let accounts: Vec<Account> = serde_json::from_value(accounts).expect("the accounts");
    let has_auto = |a: &Account| json!(a.id) == options["account_id"] && !a.auto_asks;
    let has_auto = accounts.iter().any(has_auto);
    assert!(
        has_auto,
        "no answer: agy offers no Auto here, so it asks before every write in any folder"
    );
    let with_b = (repos.goes_on_without_a(&mut c, &with_both, &repos.touch_two(), &options)).await;
    let written = repos.written();
    daemon.shutdown().await;
    run.record();

    repos.works_on_in_b(&with_both, &with_b, result_of(&with_b, "pwd"));
    assert_eq!(written, ["a/one.txt", "b/one.txt", "b/two.txt"]);
    let call = repos.call_in_a(&with_b);
    assert!(call.is_error, "{call:?}");
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_codex_knows_the_rules_after_a_compaction() {
    let Some(run) = RealRun::start("real_codex_knows_the_rules_after_a_compaction", 1) else {
        return;
    };
    let (daemon, mut c) = run_daemon(&run).await;
    let (at, options) = (
        outside_of_tmp_where_codex_may_always_write(),
        codex(&mut c).await,
    );
    let project = Project::blank(&mut c).await;
    let only_the_rules = json!({"project_id": project.id, "rules_go": "repo"});
    c.call("project.update", only_the_rules).await;
    project.has_rules(RULES);
    let chat = project.chat(&mut c, &[&repo(at.path(), "a")]).await;

    let ask = "Without using any tool: what is the home codeword? Reply with the word only.";
    let before = says(&mut c, chat, ask, &options).await;
    let compacted = says(&mut c, before.id, "/compact", &options).await;
    project.has_rules("");
    let not_told_again = says(&mut c, compacted.id, ASK_BOTH, &options).await;
    project.has_rules(RULES);
    let told_again = says(&mut c, compacted.id, ASK_BOTH, &options).await;
    daemon.shutdown().await;
    run.record();

    for reply in [&before, &compacted, &not_told_again, &told_again] {
        is_done(reply);
    }
    for reply in [&before, &not_told_again, &told_again] {
        assert!(reply.content.tools.is_empty(), "{:?}", reply.content.tools);
    }
    assert_eq!(before.content.text.trim(), "BASALT");
    let knows_both = |reply: &Node| {
        let text = &reply.content.text;
        text.contains("BASALT") && text.contains("QUARTZ")
    };
    assert!(knows_both(&told_again), "{}", told_again.content.text);
    assert!(
        knows_both(&not_told_again),
        "{}",
        not_told_again.content.text
    );
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_agy_reads_rules_through_a_link() {
    let Some(run) = RealRun::start("real_agy_reads_rules_through_a_link", 1) else {
        return;
    };
    let (daemon, mut c) = run_daemon(&run).await;
    let (at, options) = (
        outside_of_tmp_where_codex_may_always_write(),
        agy(&mut c).await,
    );
    let project = Project::blank(&mut c).await;
    project.has_rules(RULES);
    let link = std::fs::read_link(project.home.join("AGENTS.md"));
    let of = json!({"project_id": project.id, "path": project.home, "driver": "antigravity"});
    let mut yes = of.clone();
    yes["seen"] = c.call("folder.get", of).await["seen"].clone();
    yes["answer"] = json!("yes");
    c.call("folder.answer", yes).await;
    let chat = project.chat(&mut c, &[&repo(at.path(), "a")]).await;
    let reply = says(&mut c, chat, ASK_BOTH, &options).await;
    daemon.shutdown().await;
    run.record();

    assert_eq!(link.expect("AGENTS.md is a link"), Path::new("CLAUDE.md"));
    is_done(&reply);
    let content = &reply.content;
    assert!(content.tools.is_empty(), "{:?}", content.tools);
    assert!(content.text.contains("BASALT") && content.text.contains("QUARTZ"));
}

#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_claude_side_questions_share_a_cache_but_not_the_chats() {
    let name = "real_claude_side_questions_share_a_cache_but_not_the_chats";
    let Some(run) = RealRun::start(name, 4) else {
        return;
    };
    let (daemon, mut c) = run_daemon(&run).await;
    let project = Project::blank(&mut c).await;
    let (a, b) = (repo(run.dir(), "a"), repo(run.dir(), "b"));
    let chat = project.chat(&mut c, &[&a, &b]).await;
    let lamps = (1..=1000).map(|n| format!("The lamp in room {n} has {} watts.\n", n * 7));
    let prompt = lamps.collect::<String>() + "Remember the lamps. Reply with exactly OK.";
    let first = says(&mut c, chat, &prompt, &claude()).await;
    let gone = json!({"node_id": first.id, "path": a});
    c.call("repo.remove", gone).await;
    let moved = says(&mut c, first.id, "Reply with exactly OK.", &claude()).await;
    let ask = "Which lamp has 700 watts? One line.";
    let one = asks_beside(&mut c, &moved, ask).await;
    let two = asks_beside(&mut c, &moved, ask).await;
    daemon.shutdown().await;
    run.record();

    is_done(&first);
    is_done(&moved);
    assert_ne!(first.claude_session_id, moved.claude_session_id);
    let share_read = |content: &NodeContent| {
        let usage = content.usage.expect("the tokens");
        let new = usage.cache_creation_input_tokens;
        usage.cache_read_input_tokens * 100 / (usage.cache_read_input_tokens + new)
    };
    let shares = [&moved.content, &one, &two].map(share_read);
    let [the_move, one, two] = shares;
    assert!(the_move > 90 && one < 50 && two > 90, "percent: {shares:?}");
}
