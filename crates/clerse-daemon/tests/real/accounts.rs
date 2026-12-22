//! Two logins in one daemon (ADR 0025): each account's turns run on its own. Only the folder's path
//! is handed on; nothing in either folder is read.

use crate::client::run_daemon;
use crate::record;
use crate::run::RealRun;
use clerse_protocol::{AccountUsage, Node, NodeStatus};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

const ASK: &str = "Reply with exactly the word OK and nothing else.";

/// What the run left.
struct TwoLogins {
    /// A turn on account 1, one on account 2, and account 2's next one in a new process.
    replies: [Option<Node>; 3],
    limits: Vec<AccountUsage>,
    /// The `permissionMode` each process started with, in the same order.
    modes: Vec<Option<String>>,
}

/// Account 1 on the CLI's default folder and account 2 on `second`, a chat each. Three processes:
/// the third turn names its model another way, so account 2's process is replaced and its session
/// resumed.
async fn two_logins(run: RealRun, second: &Path, again: &str, wait: Duration) -> TwoLogins {
    let (daemon, mut c) = run_daemon(&run).await;
    // `run_daemon` gave account 1 this shell's folder: here that one is account 2's.
    c.call("account.update", json!({"account_id": 1, "config_dir": ""}))
        .await;
    let added = json!({"driver": "claude", "name": "Second", "config_dir": second});
    let two = c.call("account.add", added).await["id"].clone();
    let (pid, first) = c.new_chat(&record::project(&run)).await;
    let chat = c.call("branch.create", json!({"project_id": pid})).await["id"].clone();
    let chat = chat.as_i64().unwrap();

    let id = c.send(first, ASK).await;
    let one = c.ended(id, wait).await;
    let id = c.send_with(chat, ASK, json!({"account_id": two})).await;
    let other = c.ended(id, wait).await;
    let options = json!({"account_id": two, "model": again});
    let id = c.send_with(id, ASK, options).await;
    let resumed = c.ended(id, wait).await;
    let limits = c.call("usage.limits", json!({})).await;
    daemon.shutdown().await;
    let mode = |n: u32| {
        let text = std::fs::read_to_string(run.dir().join(format!("claude-{n}.ndjson"))).ok()?;
        let mut lines = (text.lines()).filter_map(|l| serde_json::from_str::<Value>(l).ok());
        let init = lines.find(|v| v["type"] == "system" && v["subtype"] == "init")?;
        Some(init["permissionMode"].as_str()?.to_owned())
    };
    let modes = (1..=3).map(mode).collect();
    run.record();
    TwoLogins {
        replies: [one, other, resumed],
        limits: serde_json::from_value(limits).unwrap(),
        modes,
    }
}

fn all_answered(t: &TwoLogins) {
    for r in &t.replies {
        let r = r.as_ref().expect("the turn ended");
        assert_eq!(r.status, NodeStatus::Done, "{:?}", r.content.error);
        assert!(!r.content.resume_fallback, "its session was not found");
    }
}

/// Run it with the second login's folder: `CLAUDE_CONFIG_DIR=<folder> CLERSE_REAL=1 cargo test …`.
/// The daemon then has that variable too, and account 1 must still be on the default login.
#[tokio::test]
#[ignore = "real tier: spends quota, needs CLERSE_REAL=1"]
async fn real_two_logins_answer_each_on_its_own() {
    let Some(run) = RealRun::start("real_two_logins_answer_each_on_its_own", 3) else {
        return;
    };
    let second = std::env::var_os("CLAUDE_CONFIG_DIR").expect("CLAUDE_CONFIG_DIR = login 2");
    let wait = Duration::from_secs(180);
    let t = two_logins(run, Path::new(&second), "claude-haiku-5-5", wait).await;
    for (what, mode) in ["account 1", "account 2", "account 2 resumed"]
        .iter()
        .zip(&t.modes)
    {
        eprintln!("fact: {what}: permissionMode {mode:?}");
    }
    for u in &t.limits {
        let used = u.windows.iter().map(|w| (&w.id, w.used, w.resets_at));
        eprintln!(
            "fact: limits of account {}: {:?}",
            u.account_id,
            used.collect::<Vec<_>>()
        );
    }
    all_answered(&t);
    assert_eq!(t.modes, vec![Some("auto".to_owned()); 3]);
    let [a, b] = &t.limits[..] else {
        panic!("both accounts report limits: {:?}", t.limits);
    };
    assert_ne!(a.windows, b.windows, "one login answered for both");
}

/// Free tier: the same run with the fake: three processes, each with its account's folder, and the
/// last one resumes.
#[tokio::test]
async fn two_logins_run_in_their_own_folders() {
    let scratch = tempfile::tempdir().unwrap();
    let at = |name: &str| scratch.path().join(name);
    std::fs::write(at("ledger.csv"), "date,test,model,total_cost_usd\n").unwrap();
    let script = format!(
        "#!/bin/sh\necho \"${{CLAUDE_CONFIG_DIR-none}} $*\" >>'{}'\nFAKE_CLAUDE_FIXTURE='{}/multiturn.ndjson' exec '{}' \"$@\"\n",
        at("log").display(),
        record::fixtures_dir().display(),
        env!("CARGO_BIN_EXE_clerse-fake-claude"),
    );
    std::fs::write(at("claude"), script).unwrap();
    std::fs::set_permissions(at("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = RealRun::open("two_logins", 3, "haiku", &at("ledger.csv"), &at("claude")).unwrap();
    let t = two_logins(
        run,
        Path::new("/x/.claude-2"),
        "other",
        Duration::from_secs(10),
    )
    .await;
    all_answered(&t);
    let log = std::fs::read_to_string(at("log")).unwrap();
    let ran: Vec<(&str, bool)> = (log.lines())
        .map(|l| (l.split(' ').next().unwrap(), l.contains(" --resume ")))
        .collect();
    let second = "/x/.claude-2";
    assert_eq!(ran, [("none", false), (second, false), (second, true)]);
}
