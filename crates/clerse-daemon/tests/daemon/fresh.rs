//! Usage limits and context asked for when they are looked at (ADR 0033).

use crate::codex_chats::codex_bin;
use crate::harness::{Client, Env, assistant_text_line, init_line, result_line, setting, spawns};
use clerse_protocol::{AccountUsage, Event};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

const CONTEXT_SAMPLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../dev/fixtures/claude/context_usage.json"
);

/// How long a test waits for something: less than the harness, whose failure has no log.
pub const LIMIT: Duration = Duration::from_secs(8);

/// A daemon whose CLI says about its limits and its context what is in the files `usage.json` and
/// `context.json`, once they are there.
pub async fn env() -> Env {
    env_with("").await
}

/// The same with more for the CLI's environment.
pub async fn env_with(more: &str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name).display().to_string();
    let fixture = at("fixture.ndjson");
    let lines = [init_line(), assistant_text_line("ok"), result_line("ok")];
    std::fs::write(&fixture, lines.join("\n")).unwrap();
    let extra = format!(
        "FAKE_CLAUDE_USAGE='{}' FAKE_CLAUDE_CONTEXT='{}' {more}",
        at("usage.json"),
        at("context.json")
    );
    Env::build(dir, &fixture, &extra).await
}

/// Puts `text` in the CLI's file `name` in one step: a fake that reads half an answer dies of it.
fn says(env: &Env, name: &str, text: &str) {
    let new = env.dir.path().join(format!("{name}.new"));
    std::fs::write(&new, text).unwrap();
    std::fs::rename(new, env.dir.path().join(name)).unwrap();
}

pub fn says_usage(env: &Env, answer: Value) {
    says(env, "usage.json", &answer.to_string());
}

fn says_context(env: &Env) {
    let sample = std::fs::read_to_string(CONTEXT_SAMPLE).unwrap();
    says(env, "context.json", &sample);
}

/// A pause in a wait for `what` that began at `since`; fails with the CLI's log when that is too long.
async fn pause(env: &Env, since: Instant, what: &str) {
    assert!(since.elapsed() < LIMIT, "no {what}:\n{}", env.log());
    tokio::time::sleep(Duration::from_millis(5)).await;
}

pub fn percent(used: u32) -> Value {
    json!({"rate_limits_available": true, "rate_limits": {
        "five_hour": {"utilization": used, "resets_at": "2027-01-15T08:00:00Z"},
        "seven_day_opus": null}})
}

pub fn times_asked(env: &Env, subtype: &str) -> usize {
    env.log()
        .matches(&format!(r#""subtype":"{subtype}""#))
        .count()
}

pub async fn updated(c: &mut Client) -> AccountUsage {
    let ev = c.wait_event(|e| matches!(e, Event::UsageUpdated { .. }));
    let Event::UsageUpdated { usage } = ev.await else {
        unreachable!()
    };
    usage
}

#[tokio::test]
async fn two_that_look_at_once_ask_once_in_a_process_that_ends() {
    let env = env().await;
    says_usage(&env, percent(34));
    let (mut a, mut b) = (env.client().await, env.client().await);
    for c in [&mut a, &mut b] {
        assert_eq!(c.call("usage.refresh", json!({})).await, json!([]));
    }
    let usage = updated(&mut a).await;
    assert_eq!(updated(&mut b).await, usage);
    let [five] = &usage.windows[..] else {
        panic!("{usage:?}")
    };
    assert_eq!((five.used, five.resets_at), (0.34, Some(1_800_000_000_000)));
    // The number is new: it is not asked for again.
    let again = a.call("usage.refresh", json!({"account_id": 1})).await;
    assert_eq!(again, json!([usage]));
    assert_eq!((times_asked(&env, "get_usage"), spawns(&env)), (1, 1));
    let argv = env.argv(0);
    for flag in [
        "--no-session-persistence",
        "--permission-prompts none",
        "--setting-sources user",
    ] {
        assert!(argv.contains(flag), "{argv}");
    }
    assert!(!env.log().contains(r#""type":"user""#), "it got no message");
    let log = env.log();
    let pid = log.lines().find_map(|l| l.strip_prefix("pid ")).unwrap();
    for _ in 0..200 {
        if !Path::new(&format!("/proc/{pid}")).exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!Path::new(&format!("/proc/{pid}")).exists(), "it has ended");
    let unknown = a.try_call("usage.refresh", json!({"account_id": 9})).await;
    assert_eq!(unknown.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn the_process_of_a_reply_that_just_ended_is_asked_and_goes_on() {
    let env = env().await;
    says_usage(&env, percent(12));
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let one = c.turn(root, "one").await;
    c.call("usage.refresh", json!({})).await;
    assert_eq!(updated(&mut c).await.windows[0].used, 0.12);
    c.turn(one, "two").await;
    let done = (times_asked(&env, "get_usage"), spawns(&env));
    assert_eq!(done, (1, 1), "{}", env.log());
}

#[tokio::test]
async fn no_answer_and_one_in_an_unknown_shape_keep_the_old_numbers_and_say_so() {
    let mut env = env().await;
    // `null`: the CLI says that it knows no such request.
    for bad in [json!({"rate_limits": {"five_hour": "34 %"}}), Value::Null] {
        says_usage(&env, percent(34));
        let mut c = env.client().await;
        c.call("usage.refresh", json!({})).await;
        let good = updated(&mut c).await;
        assert!(!good.refresh_failed);
        drop(c);
        env.restart().await; // it forgets when it asked

        match &bad {
            Value::Null => std::fs::remove_file(env.dir.path().join("usage.json")).unwrap(),
            bad => says_usage(&env, bad.clone()),
        }
        let mut c = env.client().await;
        assert_eq!(c.call("usage.refresh", json!({})).await, json!([good]));
        let failed = AccountUsage {
            refresh_failed: true,
            ..good
        };
        assert_eq!(updated(&mut c).await, failed);
        drop(c);
        env.restart().await;
    }
}

#[tokio::test]
async fn codex_is_asked_for_its_limits_without_a_chat() {
    let env = env().await;
    let recorded = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/codex/models-limits.jsonl"
    );
    let recorded = std::fs::read_to_string(recorded).unwrap();
    let script: Vec<Value> = (recorded.lines())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let bin = codex_bin(&env, &script, "");
    let mut c = env.client().await;
    let account = json!({"driver": "codex", "name": "Codex", "bin": bin});
    let id = c.call("account.add", account).await["id"].clone();
    c.call("usage.refresh", json!({"account_id": id})).await;
    let usage = updated(&mut c).await;
    assert_eq!(json!(usage.account_id), id);
    let windows: Vec<_> = (usage.windows.iter())
        .map(|w| (w.id.as_str(), w.label.as_str(), w.group.as_deref()))
        .collect();
    assert_eq!(
        windows,
        [
            ("codex-300", "Current session", None),
            ("codex-10080", "This week", None)
        ]
    );
    assert_eq!(spawns(&env), 0, "no other account is asked");
}

#[tokio::test]
async fn an_idle_chat_says_its_context_now() {
    let env = env().await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let id = c.turn(root, "one").await;
    let node = json!({"node_id": id});
    // It could not say it at the turn's end. While that question is open no second one is asked; it
    // ends without an answer, and then one is.
    let since = Instant::now();
    while times_asked(&env, "get_context_usage") < 2 {
        assert_eq!(c.call("context.refresh", node.clone()).await, Value::Null);
        pause(&env, since, "second question").await;
    }
    // Only now: the turn's own question must not find it, or there would be nothing left to ask.
    says_context(&env);
    let since = Instant::now();
    while c.call("context.refresh", node.clone()).await == Value::Null {
        pause(&env, since, "answer").await;
    }
    let told = c.wait_event(|e| matches!(e, Event::ContextUsage { .. }));
    let told = tokio::time::timeout(LIMIT, told).await;
    let Ok(Event::ContextUsage { node_id, .. }) = told else {
        panic!("no event:\n{}", env.log())
    };
    assert_eq!(node_id, id);
    // It is from just now, so it is not asked for again.
    let asked = times_asked(&env, "get_context_usage");
    let now = c.call("context.refresh", node).await;
    assert_eq!(now["total_tokens"], 19_538);
    c.call("project.list", json!({})).await;
    assert_eq!(times_asked(&env, "get_context_usage"), asked);
    assert_eq!(spawns(&env), 1);
}

/// Its session is resumed only for the question, if the setting allows it.
#[tokio::test]
async fn a_chat_without_a_process_is_asked_by_resuming_it_only_if_that_is_on() {
    let mut env = env().await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let id = c.turn(root, "one").await;
    drop(c);
    env.restart().await;
    says_context(&env);
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": 1})).await;
    let node = json!({"node_id": id});
    c.call("context.refresh", node.clone()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(spawns(&env), 1);

    setting(&mut c, "context_by_resume", json!(true)).await;
    c.call("context.refresh", node).await;
    c.wait_event(|e| matches!(e, Event::ContextUsage { node_id, .. } if *node_id == id))
        .await;
    let argv = env.argv(1);
    for flag in [
        "--resume ",
        "--fork-session",
        "--no-session-persistence",
        "--tools Task,",
    ] {
        assert!(argv.contains(flag), "{argv}");
    }
    assert_eq!(
        env.log().matches(r#""type":"user""#).count(),
        1,
        "no message"
    );
}
