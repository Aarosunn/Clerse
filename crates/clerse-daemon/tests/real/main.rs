//! Real tier: opt-in tests that drive the official `claude` through the daemon (CLAUDE.md "Hard
//! rules"). One test target, so the helpers and their unit tests compile once; new real tests and
//! captures are added here as functions or modules.
//! Run: `CLERSE_REAL=1 cargo test -p clerse-daemon --test real -- --ignored --nocapture`
//! (`CLERSE_REAL_MODEL=sonnet` to leave Haiku). The free tier runs the unit tests, the fake-claude
//! twins below and the fixture scan (`committed_fixtures_hold_no_personal_data`), and lists the
//! real tests as ignored; each real test also returns early unless `CLERSE_REAL=1`.
//!
//! Pattern (copy `real_one_turn_replies_ok`): `RealRun::start(test, max_processes)` first;
//! `run_daemon(&run)`; drive it with waits that return instead of panicking; stop the daemon;
//! `run.record()`; then assert. See `run.rs` for the budget rules. Captures (`captures.rs`) follow
//! the same pattern and save each process's stdout as a fixture (`record.rs`), sanitized
//! (`fixture.rs`).

mod accounts;
mod captures;
mod client;
mod fixture;
mod record;
mod run;

use clerse_protocol::{Node, NodeStatus};
use client::run_daemon;
use fixture::{Personal, builtin_lists, findings, sanitize};
use run::RealRun;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

/// Bounds a hung turn. A one-line Haiku reply takes seconds, most of it `claude` starting up.
const TURN_WAIT: Duration = Duration::from_secs(180);

/// One turn through the daemon driver: the real CLI starts, streams a reply, and reports a cost.
#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_one_turn_replies_ok() {
    let Some(run) = RealRun::start("real_one_turn_replies_ok", 1) else {
        return;
    };
    let (daemon, mut c) = run_daemon(&run).await;
    let proj = run.dir().join("proj");
    std::fs::create_dir(&proj).unwrap();
    let (_, root) = c.new_chat(&proj).await;
    let reply = c
        .send(root, "Reply with exactly the word OK and nothing else.")
        .await;
    let reply = c.ended(reply, TURN_WAIT).await;
    daemon.shutdown().await; // kills `claude`: nothing more is spent after this
    run.record(); // before asserting, so a failed run is still on the ledger

    let reply = reply.unwrap_or_else(|| panic!("the turn did not end within {TURN_WAIT:?}"));
    assert_eq!(reply.status, NodeStatus::Done, "{reply:?}");
    assert!(
        reply.content.text.contains("OK"),
        "{:?}",
        reply.content.text
    );
}

/// What one turn through a run's capped wrapper left, with `clerse-fake-claude` as the official
/// binary (replaying `multiturn.ndjson`) and a scratch ledger.
struct FakeTurn {
    reply: Option<Node>,
    /// The `argv` line `clerse-fake-claude` logged: what the daemon spawned, through the wrapper.
    argv: String,
    ledger: String,
}

async fn fake_turn() -> FakeTurn {
    let scratch = tempfile::tempdir().unwrap();
    let ledger = scratch.path().join("cost-ledger.csv");
    std::fs::write(&ledger, "date,test,model,total_cost_usd\n").unwrap();
    let log = scratch.path().join("fake.log");
    let fake = scratch.path().join("claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nFAKE_CLAUDE_LOG='{}' FAKE_CLAUDE_FIXTURE='{}/multiturn.ndjson' exec '{}' \"$@\"\n",
            log.display(),
            record::fixtures_dir().display(),
            env!("CARGO_BIN_EXE_clerse-fake-claude"),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let run = RealRun::open("fake_turn", 1, "haiku", &ledger, &fake).unwrap();
    let (daemon, mut c) = run_daemon(&run).await;
    let proj = run.dir().join("proj");
    std::fs::create_dir(&proj).unwrap();
    let (_, root) = c.new_chat(&proj).await;
    let reply = c.send(root, "hello").await;
    let reply = c.ended(reply, Duration::from_secs(10)).await;
    daemon.shutdown().await;
    run.record();

    let argv = std::fs::read_to_string(&log).unwrap();
    FakeTurn {
        reply,
        argv: argv
            .lines()
            .find(|l| l.starts_with("argv "))
            .unwrap()
            .to_owned(),
        ledger: std::fs::read_to_string(&ledger).unwrap(),
    }
}

/// Free tier: the same flow as `real_one_turn_replies_ok` with the fake, so the run's wrapper,
/// the daemon behind it and the capture-based cost are checked on every commit without quota.
#[tokio::test]
async fn a_turn_through_the_capped_wrapper_is_recorded_from_its_capture() {
    let FakeTurn {
        reply,
        argv,
        ledger,
    } = fake_turn().await;
    let reply = reply.expect("the turn ended");
    assert_eq!(reply.status, NodeStatus::Done, "{reply:?}");
    assert!(
        argv.starts_with("argv --max-budget-usd 1.000000 -p "),
        "{argv}"
    );
    assert!(argv.contains(" --model haiku"), "{argv}");
    // multiturn.ndjson's first result: total_cost_usd 0.0052610700000000005.
    assert!(ledger.ends_with(",fake_turn,haiku,0.005261\n"), "{ledger}");
    assert_eq!(ledger.lines().count(), 2, "{ledger}");
}

/// Free tier: what `record::Direct` runs (`chat_args`) is exactly the daemon's own chat argv,
/// so a direct capture differs from a daemon one only in the permission mode it names.
#[tokio::test]
async fn the_recorders_argv_is_the_daemons() {
    let FakeTurn { argv, .. } = fake_turn().await;
    let mirror = record::chat_args("auto", "haiku").join(" ");
    assert_eq!(argv, format!("argv --max-budget-usd 1.000000 {mirror}"));
}

/// Free tier: no committed fixture holds this machine's home dir or user name, another
/// `/home/<name>`, an MCP name, the user's own plugin/skill names, an email or a token-looking
/// string (`fixture.rs` has the rules), and each one is already sanitized (a fixed point of
/// `sanitize`), so nothing was committed around the sanitizer.
#[test]
fn committed_fixtures_hold_no_personal_data() {
    let me = Personal::of_this_machine();
    let mut paths: Vec<_> = std::fs::read_dir(record::fixtures_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    let mut bad = Vec::new();
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let Ok(text) = std::fs::read_to_string(path) else {
            bad.push(format!("{name}: not UTF-8 text"));
            continue;
        };
        bad.extend(
            findings(&text, &me)
                .into_iter()
                .map(|f| format!("{name}: {f}")),
        );
        let clean = sanitize(&text, &me, None);
        if let Some((n, was, now)) = text
            .lines()
            .zip(clean.lines())
            .enumerate()
            .find(|(_, (a, b))| a != b)
            .map(|(i, (a, b))| (i + 1, a, b))
        {
            bad.push(format!(
                "{name}: not sanitized (re-record it, or see `sanitize_committed_fixtures`); \
                 line {n} was\n{was}\nand sanitizes to\n{now}"
            ));
        }
    }
    assert!(paths.len() >= 18, "{paths:?}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Free tier: each committed built-in list (`fixture::BUILTIN_LISTS`) is exactly the names and
/// aliases its CLI version's fixtures mark `builtin: true` (`commands_changed`), and every
/// version with such marks has its own list. So a capture on a new CLI version fails here until
/// its list is committed (then re-sanitize it from its raw capture), and no list holds a guess.
#[test]
fn the_builtin_lists_are_the_recorded_marks() {
    let mut marks: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for entry in std::fs::read_dir(record::fixtures_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("ndjson") {
            continue;
        }
        let lines: Vec<Value> = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let Some(version) = lines
            .iter()
            .find(|v| v["type"] == "system" && v["subtype"] == "init")
            .and_then(|v| v["claude_code_version"].as_str())
        else {
            continue;
        };
        let commands = lines
            .iter()
            .filter(|v| v["type"] == "system" && v["subtype"] == "commands_changed")
            .flat_map(|v| v["commands"].as_array().cloned().unwrap_or_default())
            .filter(|c| c["builtin"] == true);
        for c in commands {
            let aliases = c["aliases"].as_array().cloned().unwrap_or_default();
            let names = std::iter::once(c["name"].clone()).chain(aliases);
            marks
                .entry(version.to_owned())
                .or_default()
                .extend(names.filter_map(|n| n.as_str().map(str::to_owned)));
        }
    }
    let lists: BTreeMap<String, BTreeSet<String>> = builtin_lists()
        .into_iter()
        .map(|l| {
            let names = l.commands.iter().map(|n| n.to_string()).collect();
            (l.version.to_owned(), names)
        })
        .collect();
    assert!(!marks.is_empty());
    for (version, recorded) in &marks {
        assert_eq!(
            lists.get(version),
            Some(recorded),
            "CLI {version}: commit crates/clerse-daemon/tests/real/claude-commands-{version}.txt with \
             exactly these [commands] and add it to fixture::BUILTIN_LISTS"
        );
    }
}

/// A tool, not a check, and free: re-sanitizes with the committed sanitizer, after a rule was
/// added. First every raw capture kept in `record::raw_dir()` becomes its fixture again (from the
/// raw text, with its project path); then every committed fixture is sanitized in place (a no-op
/// for one that is already clean). Run:
/// `CLERSE_SANITIZE=1 cargo test -p clerse-daemon --test real sanitize_committed_fixtures -- --ignored`
#[test]
#[ignore = "tool: rewrites dev/fixtures/claude/ in place, needs CLERSE_SANITIZE=1"]
fn sanitize_committed_fixtures() {
    if std::env::var("CLERSE_SANITIZE").as_deref() != Ok("1") {
        eprintln!("skipped sanitize_committed_fixtures: set CLERSE_SANITIZE=1 to run it");
        return;
    }
    let mut errors = Vec::new();
    for entry in std::fs::read_dir(record::raw_dir()).into_iter().flatten() {
        let raw = entry.unwrap().path();
        let (Some(name), Some("ndjson")) = (
            raw.file_stem().and_then(|s| s.to_str()),
            raw.extension().and_then(|s| s.to_str()),
        ) else {
            continue;
        };
        let project = std::fs::read_to_string(raw.with_extension("cwd")).unwrap();
        let text = std::fs::read_to_string(&raw).unwrap();
        if let Err(e) = record::write_fixture(name, &text, Path::new(&project)) {
            errors.push(e);
        }
    }
    let me = Personal::of_this_machine();
    for entry in std::fs::read_dir(record::fixtures_dir()).unwrap() {
        let path = entry.unwrap().path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let clean = sanitize(&text, &me, None);
        if clean != text {
            std::fs::write(&path, &clean).unwrap();
            eprintln!("sanitized {}", path.display());
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
