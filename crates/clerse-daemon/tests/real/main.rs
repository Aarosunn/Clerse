//! Real tier: opt-in tests that drive the official `claude` through the daemon (CLAUDE.md "Hard
//! rules"). One test target, so the helpers and their unit tests compile once; new real tests and
//! captures are added here as functions or modules.
//! Run: `CLERSE_REAL=1 cargo test -p clerse-daemon --test real -- --ignored --nocapture`
//! (`CLERSE_REAL_MODEL=sonnet` to leave Haiku). The free tier runs the unit tests and
//! `a_turn_through_the_capped_wrapper_is_recorded_from_its_capture` (fake `claude`), and lists the
//! real tests as ignored; each real test also returns early unless `CLERSE_REAL=1`.
//!
//! Pattern (copy `real_one_turn_replies_ok`): `RealRun::start(test, max_processes)` first;
//! `run_daemon(&run)`; drive it with waits that return instead of panicking; stop the daemon;
//! `run.record()`; then assert. See `run.rs` for the budget rules.

mod client;
mod run;

use clerse_protocol::NodeStatus;
use client::run_daemon;
use run::RealRun;
use std::os::unix::fs::PermissionsExt;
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

/// Free tier: the same flow with `clerse-fake-claude` as the official binary and a scratch
/// ledger, so the run's wrapper, the daemon behind it and the capture-based cost are checked on
/// every commit without quota.
#[tokio::test]
async fn a_turn_through_the_capped_wrapper_is_recorded_from_its_capture() {
    let scratch = tempfile::tempdir().unwrap();
    let ledger = scratch.path().join("cost-ledger.csv");
    std::fs::write(&ledger, "date,test,model,total_cost_usd\n").unwrap();
    let log = scratch.path().join("fake.log");
    let fake = scratch.path().join("claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nFAKE_CLAUDE_LOG='{}' FAKE_CLAUDE_FIXTURE='{}/../../fixtures/claude/multiturn.ndjson' exec '{}' \"$@\"\n",
            log.display(),
            env!("CARGO_MANIFEST_DIR"),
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

    let reply = reply.expect("the turn ended");
    assert_eq!(reply.status, NodeStatus::Done, "{reply:?}");
    let argv = std::fs::read_to_string(&log).unwrap();
    let argv = argv.lines().find(|l| l.starts_with("argv ")).unwrap();
    assert!(
        argv.starts_with("argv --max-budget-usd 1.000000 -p "),
        "{argv}"
    );
    assert!(argv.contains(" --model haiku"), "{argv}");
    // multiturn.ndjson's first result: total_cost_usd 0.0052610700000000005.
    let text = std::fs::read_to_string(&ledger).unwrap();
    assert!(text.ends_with(",fake_turn,haiku,0.005261\n"), "{text}");
    assert_eq!(text.lines().count(), 2, "{text}");
}
