//! The models of a Claude account, as its CLI says them (ADR 0025).

use crate::fresh::{LIMIT, env, env_with, percent, says_usage, times_asked, updated};
use crate::harness::{Client, Env, spawns};
use clerse_protocol::{Account, Event};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

const ALIASES: [&str; 4] = ["Fable", "Opus", "Sonnet", "Haiku"];
/// What the fake CLI says, in the aliases' order: only the names change (it says Opus first).
const SAID: [&str; 4] = ["Fable 5.2", "Opus 5.6", "Sonnet 5.6", "Haiku 5.5"];

fn names(a: &Account) -> Vec<&str> {
    a.models.iter().map(|m| m.name.as_str()).collect()
}

async fn first(c: &mut Client) -> Account {
    let all = c.call("account.list", json!({})).await;
    serde_json::from_value(all[0].clone()).unwrap()
}

/// As a client does when a picker opens.
async fn look(c: &mut Client) {
    let id = json!({"account_id": 1});
    assert_eq!(c.call("account.models", id).await, Value::Null);
}

async fn told(c: &mut Client) -> Account {
    let ev = c.wait_event(|e| matches!(e, Event::AccountsUpdated { .. }));
    let Ok(Event::AccountsUpdated { accounts }) = tokio::time::timeout(LIMIT, ev).await else {
        panic!("no accounts")
    };
    accounts[0].clone()
}

/// Every file below `dir` that has one of `words` in it.
fn files_with(dir: &Path, words: &[&str], found: &mut Vec<String>) {
    for file in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap()) {
        let kind = file.file_type().unwrap();
        if kind.is_dir() {
            files_with(&file.path(), words, found);
        } else if kind.is_file() {
            let text = std::fs::read(file.path()).unwrap();
            let text = String::from_utf8_lossy(&text);
            if words.iter().any(|w| text.contains(w)) {
                found.push(file.path().display().to_string());
            }
        }
    }
}

#[tokio::test]
async fn a_look_brings_the_models_of_the_cli_and_nothing_else_it_says() {
    let mut env = env().await;
    let mut c = env.client().await;
    assert_eq!(names(&first(&mut c).await), ALIASES);
    assert_eq!(spawns(&env), 0, "nothing starts by itself");

    look(&mut c).await;
    let account = told(&mut c).await;
    assert_eq!(names(&account), SAID);
    let ids: Vec<_> = account.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["fable", "opus", "sonnet", "haiku"]);
    let levels = ["low", "medium", "high", "xhigh", "max"];
    assert_eq!(account.models[0].efforts, levels);
    let older: Vec<_> = (account.older_models.iter())
        .map(|m| (m.name.as_str(), m.efforts.len()))
        .collect();
    assert_eq!(older, [("Opus 4.6", 4), ("Haiku 4.5", 0)]);
    assert!(!env.log().contains(r#""type":"user""#), "it got no message");
    assert!(env.argv(0).contains("--no-session-persistence"));

    // Known: not asked for again, not after a restart either.
    look(&mut c).await;
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    look(&mut c).await;
    assert_eq!(first(&mut c).await, account);
    assert_eq!((times_asked(&env, "initialize"), spawns(&env)), (1, 1));

    // The same answer names the user.
    let answer = include_str!("../../src/bin/fake/initialize.json");
    let words = ["someone@example.com", "Example Org"];
    assert!(words.iter().all(|w| answer.contains(w)));
    env.restart().await; // all is written
    let mut found = vec![];
    files_with(env.dir.path(), &words, &mut found);
    assert_eq!(found, [""; 0]);
}

#[tokio::test]
async fn another_build_of_the_cli_is_asked_again() {
    let env = env().await;
    let mut c = env.client().await;
    look(&mut c).await;
    told(&mut c).await;
    // An update writes the program anew. This one says nothing: what the old one said may be wrong.
    let bin = env.dir.path().join("claude.sh");
    let text = std::fs::read_to_string(&bin).unwrap();
    let text = text.replacen(
        "FAKE_CLAUDE_LOG",
        "FAKE_CLAUDE_MODELS=none FAKE_CLAUDE_LOG",
        1,
    );
    std::fs::write(&bin, text).unwrap();
    let since = Instant::now();
    while times_asked(&env, "initialize") < 2 {
        assert!(since.elapsed() < LIMIT, "not asked:\n{}", env.log());
        look(&mut c).await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let account = told(&mut c).await;
    assert_eq!(
        (names(&account), account.older_models.len()),
        (ALIASES.into(), 0)
    );
    assert_eq!(times_asked(&env, "initialize"), 2);
}

#[tokio::test]
async fn the_process_that_is_asked_for_the_limits_is_asked_for_the_models_too() {
    let env = env().await;
    says_usage(&env, percent(34));
    let mut c = env.client().await;
    c.call("usage.refresh", json!({})).await;
    assert_eq!(names(&told(&mut c).await), SAID);
    assert_eq!(updated(&mut c).await.windows[0].used, 0.34);
    let asked = |env: &Env| {
        (
            times_asked(env, "initialize"),
            times_asked(env, "get_usage"),
        )
    };
    assert_eq!((asked(&env), spawns(&env)), ((1, 1), 1));
}

/// An older CLI: the limits come all the same, and it is left alone about its models for a while.
#[tokio::test]
async fn a_cli_that_does_not_say_its_models_keeps_the_aliases() {
    let env = env_with("FAKE_CLAUDE_MODELS=none").await;
    says_usage(&env, percent(34));
    let mut c = env.client().await;
    c.call("usage.refresh", json!({})).await;
    assert_eq!(updated(&mut c).await.windows[0].used, 0.34);
    look(&mut c).await;
    assert_eq!(names(&first(&mut c).await), ALIASES);
    assert_eq!((times_asked(&env, "initialize"), spawns(&env)), (1, 1));
}
