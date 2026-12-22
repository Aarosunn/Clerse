//! `/clear` (ADR 0015) and a restore after it.

use crate::harness::{Client, Env, clerse_now, last_stdin, setting, sid_of, spawns};
use clerse_daemon::{Config, start};
use clerse_protocol::{Event, NodeStatus};
use serde_json::json;

#[tokio::test]
async fn chat_clear_evicts_live_process_starts_fresh_session_without_resume_and_records_new_id() {
    // Replay `session_fresh.ndjson`: a fresh CLI session answering "NONE" with no history.
    let env = Env::new("session_fresh").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;

    // Turn 1 in epoch 0; live process stays parked in pool (`max_live_processes` defaults to 3).
    let a1 = c.turn(root, "remember PINEAPPLE").await;
    let nodes_before = c.nodes(pid).await;
    let n1 = nodes_before.iter().find(|n| n.id == a1).unwrap();
    let s1 = n1.claude_session_id.clone().expect("turn 1 session id");
    assert_eq!(n1.content.session_epoch, 0);
    assert_eq!(
        nodes_before
            .iter()
            .find(|n| n.id == root)
            .unwrap()
            .content
            .window_session_epoch,
        None
    );

    // Clear the window by any node in it (`a1` resolves to window head `root`).
    c.events.clear();
    let cleared = c.call("chat.clear", json!({"node_id": a1})).await;
    assert_eq!(cleared, json!({"node_id": root, "session_epoch": 1}));
    // Wait for `ChatCleared` event.
    let ev = c
        .wait_event(|e| matches!(e, Event::ChatCleared { .. }))
        .await;
    assert_eq!(
        ev,
        Event::ChatCleared {
            node_id: root,
            session_epoch: 1
        }
    );

    // `node.list` immediately reflects the window's new epoch even before a post-clear turn.
    let nodes_after_clear = c.nodes(pid).await;
    let root_node = nodes_after_clear.iter().find(|n| n.id == root).unwrap();
    assert_eq!(root_node.content.session_epoch, 0);
    assert_eq!(root_node.content.window_session_epoch, Some(1));

    // Turn 2 after clear: must spawn a brand-new process (live process evicted), NO `--resume`,
    // NO pre-clear history replayed, new session_id recorded, epoch 1.
    let a2 = c.turn(a1, "what was the code word?").await;
    let nodes_after_t2 = c.nodes(pid).await;
    let n2 = nodes_after_t2.iter().find(|n| n.id == a2).unwrap();
    let u2 = nodes_after_t2
        .iter()
        .find(|n| n.id == n2.parent_id.unwrap())
        .unwrap();
    let s2 = n2.claude_session_id.clone().expect("turn 2 session id");
    assert_eq!(n2.status, NodeStatus::Done);
    assert_eq!(n2.content.text, "NONE");
    assert_eq!(u2.content.session_epoch, 1);
    assert_eq!(n2.content.session_epoch, 1);
    assert_ne!(s1, s2, "cleared window must start a fresh session id");
    assert!(!n2.content.resume_fallback);
    // Older pre-clear messages remain in the DAG above the clear boundary at epoch 0.
    assert_eq!(
        nodes_after_t2
            .iter()
            .find(|n| n.id == a1)
            .unwrap()
            .content
            .session_epoch,
        0
    );

    // Inspect fake-claude log: 2 spawns (turn 1 + turn 2), turn 2 has NO `--resume` / `--fork-session`
    // and stdin carries only the plain prompt (no replayed pre-clear text).
    let log = env.log();
    let argvs: Vec<&str> = log.lines().filter(|l| l.starts_with("argv ")).collect();
    assert_eq!(argvs.len(), 2, "live process must be evicted: {log}");
    assert!(
        !argvs[1].contains("--resume") && !argvs[1].contains("--fork-session"),
        "post-clear turn must not resume: {}",
        argvs[1]
    );
    let stdins: Vec<&str> = log.lines().filter(|l| l.starts_with("stdin ")).collect();
    let t2_stdin = stdins
        .iter()
        .find(|l| l.contains("what was the code word?"))
        .expect("turn 2 stdin");
    assert!(
        !t2_stdin.contains("PINEAPPLE") && !t2_stdin.contains("Earlier conversation"),
        "pre-clear messages must never be re-injected: {t2_stdin}"
    );

    // Replaced session S1 is recorded in `replaced_sessions` for the 7-day sweep.
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    let recorded: Vec<String> = db
        .prepare("SELECT session_id FROM replaced_sessions")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(recorded, vec![s1]);

    // Turn 3 in the same cleared window stays in epoch 1 and reuses the new live process (still 2 spawns).
    let a3 = c.turn(a2, "follow up").await;
    let n3 = c.nodes(pid).await.into_iter().find(|n| n.id == a3).unwrap();
    assert_eq!(n3.content.session_epoch, 1);
    assert_eq!(n3.claude_session_id.as_deref(), Some(s2.as_str()));
    assert_eq!(
        env.log().lines().filter(|l| l.starts_with("argv ")).count(),
        2,
        "post-clear continuation reuses the fresh live process"
    );
}

#[tokio::test]
async fn chat_clear_refused_with_busy_while_turn_runs() {
    // `deny` fixture raises a `control_request` and waits until answered, keeping the turn running.
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;

    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "run"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    let req = c.control_request().await;

    // While the turn is running in this window, `chat.clear` must refuse with typed `busy`.
    let err = c.try_call("chat.clear", json!({"node_id": root})).await;
    assert_eq!(err.unwrap_err().0, "busy");
    assert_eq!(
        c.nodes(pid)
            .await
            .into_iter()
            .find(|n| n.id == root)
            .unwrap()
            .content
            .window_session_epoch,
        None
    );

    // Finish the turn; afterwards `chat.clear` succeeds.
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
        .await;

    let ok = c.call("chat.clear", json!({"node_id": root})).await;
    assert_eq!(ok, json!({"node_id": root, "session_epoch": 1}));
}

/// `chat.clear` on a chat whose first message was retried clears that one window with every attempt
/// in it: the next turn starts fresh, and what was cleared is neither asked again nor restored.
#[tokio::test]
async fn chat_clear_clears_the_replaced_attempts_too() {
    // `deny` raises a `control_request` and waits for the answer, keeping each turn running.
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    // Every turn spawns, so each one's argv is in the log.
    setting(&mut c, "max_live_processes", json!(0)).await;
    /// Answer the running turn's request and wait for its reply `aid` to end.
    async fn finish(c: &mut Client, aid: i64) {
        let req = c.control_request().await;
        c.call(
            "permission.respond",
            json!({"request_id": req.request_id, "decision": "deny"}),
        )
        .await;
        c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
            .await;
    }

    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "run"}))
        .await;
    let first = started["assistant_node"]["id"].as_i64().unwrap();
    finish(&mut c, first).await;
    let resent = c.call("turn.resend", json!({"node_id": root})).await;
    let retry = resent["user_node"]["id"].as_i64().unwrap();
    let tip = resent["assistant_node"]["id"].as_i64().unwrap();
    // One window: while the retry's turn runs, a clear by any of its nodes waits.
    for node in [tip, first] {
        let err = c.try_call("chat.clear", json!({"node_id": node})).await;
        assert_eq!(err.unwrap_err().0, "busy", "{node}");
    }
    finish(&mut c, tip).await;

    let cleared = c.call("chat.clear", json!({"node_id": tip})).await;
    assert_eq!(cleared, json!({"node_id": root, "session_epoch": 1}));
    let nodes = c.nodes(pid).await;
    let head = nodes.iter().find(|n| n.id == root).unwrap();
    assert_eq!(head.content.window_session_epoch, Some(1));
    for (method, node) in [("turn.restore", root), ("turn.resend", retry)] {
        let err = c.try_call(method, json!({"node_id": node})).await;
        assert_eq!(err.unwrap_err().0, "bad_request", "{method} after /clear");
    }

    // The next turn starts a fresh session.
    let next = c
        .call("turn.send", json!({"node_id": tip, "prompt": "again"}))
        .await;
    finish(&mut c, next["assistant_node"]["id"].as_i64().unwrap()).await;
    assert!(
        !env.argv(2).contains("--resume"),
        "a cleared chat must not resume: {}",
        env.argv(2)
    );
}

#[tokio::test]
async fn chat_clear_idempotent_on_empty_or_already_cleared_and_not_found_on_unknown() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (_pid, root) = c.setup(&env.proj()).await;

    // Unknown node -> not_found.
    assert_eq!(
        c.try_call("chat.clear", json!({"node_id": 99999}))
            .await
            .unwrap_err()
            .0,
        "not_found"
    );

    // Empty draft root -> idempotent no-op at epoch 0.
    let res0 = c.call("chat.clear", json!({"node_id": root})).await;
    assert_eq!(res0, json!({"node_id": root, "session_epoch": 0}));

    // After a turn, first clear advances to 1; immediate second clear is an idempotent no-op at 1.
    let a1 = c.turn(root, "hello").await;
    let res1 = c.call("chat.clear", json!({"node_id": a1})).await;
    assert_eq!(res1, json!({"node_id": root, "session_epoch": 1}));
    let res2 = c.call("chat.clear", json!({"node_id": a1})).await;
    assert_eq!(res2, json!({"node_id": root, "session_epoch": 1}));

    // Hidden (soft-deleted) branch -> not_found.
    let b = c
        .call(
            "branch.create",
            json!({"project_id": _pid, "parent_id": a1}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    c.call("node.delete", json!({"node_id": b})).await;
    assert_eq!(
        c.try_call("chat.clear", json!({"node_id": b}))
            .await
            .unwrap_err()
            .0,
        "not_found"
    );
}

#[tokio::test]
async fn chat_clear_btw_branch_and_resend_follow_epoch_boundary() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    // Force each turn to spawn so every `--resume` flag is visible in argv.
    setting(&mut c, "max_live_processes", json!(0)).await;

    // Epoch 0 turn -> S1.
    let a1 = c.turn(root, "secret PINEAPPLE").await;
    let s1 = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == a1)
        .unwrap()
        .claude_session_id
        .unwrap();

    // Clear -> epoch 1, then post-clear turn -> S2.
    c.call("chat.clear", json!({"node_id": a1})).await;
    let a2 = c.turn(a1, "post-clear work").await;
    let nodes = c.nodes(pid).await;
    let n2 = nodes.iter().find(|n| n.id == a2).unwrap();
    let u2 = n2.parent_id.unwrap();
    let s2 = n2.claude_session_id.clone().unwrap();
    assert_ne!(s1, s2);

    // 1. Post-clear btw from a2 resumes S2.
    let btw_post = c
        .call("aside.ask", json!({"node_id": a2, "prompt": "check post"}))
        .await["id"]
        .as_i64()
        .unwrap();
    c.aside_done(btw_post).await;
    assert!(
        env.argv(2).contains(&format!("--resume {s2}")),
        "post-clear btw must resume S2: {}",
        env.argv(2)
    );

    // 2. Post-clear branch from a2 resumes S2 and inherits epoch 1.
    let b_post = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a2}))
        .await["id"]
        .as_i64()
        .unwrap();
    let b_post_a = c.turn(b_post, "explore post").await;
    assert!(
        env.argv(3).contains(&format!("--resume {s2}")),
        "post-clear branch must resume S2: {}",
        env.argv(3)
    );
    assert_eq!(
        c.nodes(pid)
            .await
            .into_iter()
            .find(|n| n.id == b_post_a)
            .unwrap()
            .content
            .session_epoch,
        1
    );

    // 3. Pre-clear btw from a1 still resumes old session S1.
    let btw_pre = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "check pre"}))
        .await["id"]
        .as_i64()
        .unwrap();
    c.aside_done(btw_pre).await;
    assert!(
        env.argv(4).contains(&format!("--resume {s1}")),
        "pre-clear btw must resume old session S1: {}",
        env.argv(4)
    );

    // 4. Pre-clear branch from a1 still resumes old session S1 and stays in epoch 0.
    let b_pre = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    let b_pre_a = c.turn(b_pre, "explore pre").await;
    assert!(
        env.argv(5).contains(&format!("--resume {s1}")),
        "pre-clear branch must resume old session S1: {}",
        env.argv(5)
    );
    assert_eq!(
        c.nodes(pid)
            .await
            .into_iter()
            .find(|n| n.id == b_pre_a)
            .unwrap()
            .content
            .session_epoch,
        0
    );

    // 5. Retrying the first post-clear user node `u2` starts fresh (no `--resume`, no PINEAPPLE).
    let resent = c.call("turn.resend", json!({"node_id": u2})).await;
    let resent_a = resent["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == resent_a))
        .await;
    assert!(
        !env.argv(6).contains("--resume"),
        "resend of first post-clear turn must stay fresh: {}",
        env.argv(6)
    );
    let last_stdin = env
        .log()
        .lines()
        .rfind(|l| l.starts_with("stdin ") && l.contains("\"type\":\"user\""))
        .unwrap()
        .to_owned();
    assert!(
        !last_stdin.contains("PINEAPPLE"),
        "resend of post-clear turn must never replay pre-clear text: {last_stdin}"
    );
}

#[tokio::test]
async fn chat_clear_fork_from_pre_clear_node_after_deletion_uses_resume_miss_fallback() {
    for miss_fixture in ["gone", "gone_uuid"] {
        let env = Env::with_resumed("allow", miss_fixture).await;
        let mut c = env.client().await;
        let (pid, root) = c.setup(&env.proj()).await;
        setting(&mut c, "max_live_processes", json!(0)).await;

        // Pre-clear turn -> S1, clear -> epoch 1, post-clear turn -> S2.
        let a1 = c.turn(root, "remember PINEAPPLE").await;
        c.call("chat.clear", json!({"node_id": a1})).await;
        let _a2 = c.turn(a1, "post-clear SECRET_TWO").await;

        // Fork/branch from pre-clear `a1` after its transcript has been deleted: `--resume S1`
        // hits `gone` / `gone_uuid`, and the daemon retries once without `--resume`, replaying
        // ONLY the pre-clear history (never the post-clear branch).
        let b = c
            .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
            .await["id"]
            .as_i64()
            .unwrap();
        let ba = c.turn(b, "what was remembered?").await;

        let node = c.nodes(pid).await.into_iter().find(|n| n.id == ba).unwrap();
        assert_eq!(node.status, NodeStatus::Done, "{miss_fixture}: {node:?}");
        assert!(
            node.content.resume_fallback,
            "{miss_fixture}: must mark resume_fallback"
        );
        assert_eq!(node.content.session_epoch, 0);

        // Fallback stdin replayed pre-clear prompt and did not include post-clear prompt.
        let fallback_stdin = env
            .log()
            .lines()
            .rfind(|l| l.starts_with("stdin ") && l.contains("\"type\":\"user\""))
            .unwrap()
            .to_owned();
        assert!(
            fallback_stdin.contains("remember PINEAPPLE")
                && fallback_stdin.contains("what was remembered?"),
            "{miss_fixture}: fallback must replay pre-clear history: {fallback_stdin}"
        );
        assert!(
            !fallback_stdin.contains("SECRET_TWO"),
            "{miss_fixture}: must not leak post-clear turns: {fallback_stdin}"
        );
    }
}

#[tokio::test]
async fn daemon_startup_sweep_deletes_expired_replaced_transcript() {
    let transcripts = tempfile::tempdir().unwrap();
    let root = transcripts.path().to_path_buf();
    let dir = tempfile::tempdir().unwrap();
    let proj = dir.path().join("proj");
    std::fs::create_dir(&proj).unwrap();
    let proj_str = std::fs::canonicalize(&proj)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let key: String = proj_str
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let sid = "517bc130-eb58-4bfa-9d11-feafcda18516";
    let tdir = root.join(&key);
    std::fs::create_dir_all(&tdir).unwrap();
    let tfile = tdir.join(format!("{sid}.jsonl"));
    std::fs::write(&tfile, "{}\n").unwrap();

    // First daemon boot makes the database.
    let cfg = || Config {
        socket: dir.path().join("run/clerse.sock"),
        db_path: dir.path().join("data/clerse.db"),
        claude_bin: "x".into(),
        codex_bin: None,
        agy_bin: None,
        transcripts_dir: root.clone(),
        agent_tools: None,
    };
    let h1 = start(cfg()).await.unwrap();
    h1.shutdown().await;

    // Seed an expired replaced session (> 7 days old) in the store, then boot daemon again.
    let eight_days_ms = 8 * 24 * 60 * 60 * 1000;
    let old_ts = clerse_now() - eight_days_ms;
    {
        let db = rusqlite::Connection::open(dir.path().join("data/clerse.db")).unwrap();
        db.execute(
            "INSERT INTO replaced_sessions (session_id, cwd, replaced_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![sid, proj_str, old_ts],
        )
        .unwrap();
    }

    let h2 = start(cfg()).await.unwrap();
    assert!(
        !tfile.exists(),
        "startup sweep must delete expired replaced transcript"
    );
    let remaining: i64 = rusqlite::Connection::open(dir.path().join("data/clerse.db"))
        .unwrap()
        .query_row("SELECT COUNT(*) FROM replaced_sessions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(remaining, 0, "startup sweep must remove handled row");
    h2.shutdown().await;
}

#[tokio::test]
async fn chat_clear_detaches_branches_as_own_roots_resets_title_and_keeps_views() {
    let mut env = Env::new("resume").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "initial message").await;

    // Give the chat an owner title and description.
    c.call(
        "chat.update",
        json!({
            "node_id": root,
            "title": "My custom title",
            "description": "My custom description",
            "by": "owner"
        }),
    )
    .await;

    // Create a View attached to the chat root.
    let view_id = c
        .call(
            "view.create",
            json!({
                "project_id": pid,
                "node_id": root,
                "item": {"kind": "note", "title": "Scratch", "text": "keep me"}
            }),
        )
        .await["id"]
        .as_i64()
        .unwrap();

    // Create a branch under a1, dock it, run a turn in it, and add a sub-branch under it.
    let b1 = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    let b1_a = c.turn(b1, "branch question").await;
    c.call("branch.dock", json!({"node_id": b1, "docked": true}))
        .await;
    let sub_b = c
        .call(
            "branch.create",
            json!({"project_id": pid, "parent_id": b1_a}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    let _sub_b_a = c.turn(sub_b, "sub branch question").await;
    // And one that stays open.
    let open = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await["id"]
        .as_i64()
        .unwrap();
    c.turn(open, "open branch question").await;

    // Clear the main chat.
    let cleared = c.call("chat.clear", json!({"node_id": a1})).await;
    assert_eq!(cleared["node_id"], root);
    assert_eq!(cleared["session_epoch"], 1);

    // Wait for node_updated on the detached branch and on the reset root, then chat_cleared.
    c.wait_event(|e| {
        matches!(e, Event::NodeUpdated { node } if node.id == b1 && node.parent_id.is_none() && node.content.detached_from == Some(root) && !node.content.docked && node.content.off_canvas)
    })
    .await;
    c.wait_event(|e| {
        matches!(e, Event::NodeUpdated { node } if node.id == open && node.content.detached_from == Some(root) && !node.content.off_canvas)
    })
    .await;
    c.wait_event(|e| {
        matches!(e, Event::NodeUpdated { node } if node.id == root && node.content.title.is_none() && node.content.description.is_none())
    })
    .await;
    c.wait_event(
        |e| matches!(e, Event::ChatCleared { node_id, session_epoch: 1 } if *node_id == root),
    )
    .await;

    // Verify state persists across restart: b1 is its own root with sub_b still under b1_a,
    // root's title/description are reset, and the View is still present.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let nodes = c.nodes(pid).await;
    let find = |id: i64| nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(find(b1).parent_id, None);
    assert_eq!(find(b1).content.detached_from, Some(root));
    // It had no window, so it gets none: a closed chat, not a new window on the canvas.
    assert!(!find(b1).content.docked && find(b1).content.off_canvas);
    assert_eq!(find(open).parent_id, None);
    assert_eq!(find(open).content.detached_from, Some(root));
    assert!(!find(open).content.off_canvas);
    assert_eq!(find(sub_b).parent_id, Some(b1_a));
    assert_eq!(find(sub_b).content.detached_from, None);
    assert_eq!(find(root).content.title, None);
    assert_eq!(find(root).content.title_by, None);
    assert_eq!(find(root).content.description, None);
    assert_eq!(find(root).content.described_by, None);

    let views = c.call("view.list", json!({"project_id": pid})).await;
    let views = views.as_array().unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0]["id"], view_id);

    // Clearing a branch cuts its own branches loose, and they name that branch, not the chat.
    c.call("chat.clear", json!({"node_id": b1_a})).await;
    let nodes = c.nodes(pid).await;
    let sub = nodes.iter().find(|n| n.id == sub_b).unwrap();
    assert!(sub.is_chat() && !sub.content.off_canvas, "{sub:?}");
    assert_eq!(sub.content.detached_from, Some(b1));
}

// ---------- a restore after /clear (ADR 0015 amendment) ----------

/// BR5 end to end. The user sets the chat to Bypass, sends "old" from a1, deletes it, sends "c"
/// from a1 instead, clears, sends u2, then restores "old". Line c forks off into its own window
/// (Ask); its next message must resume the post-clear session (`--resume`, task list `-e1`), not
/// go out bare. The restored old line keeps the chat's Bypass and starts fresh (the clear covers
/// it). No window gets Auto or Bypass at any step except the chat the user set.
#[tokio::test]
async fn a_restore_after_clear_resumes_the_newer_lines_post_clear_session() {
    async fn mode(c: &mut Client, id: i64) -> String {
        let got = c.call("chat.get_mode", json!({"node_id": id})).await;
        got["mode"].as_str().unwrap().to_owned()
    }
    async fn check_modes(c: &mut Client, step: &str, want: &[(i64, &str)]) {
        for &(id, m) in want {
            assert_eq!(mode(c, id).await, m, "{step}: node {id}");
        }
    }
    /// Restart (no parked process, so the send spawns), send, return (user, reply, its argv,
    /// its task list).
    async fn send_spawned(
        env: &mut Env,
        pid: i64,
        from: i64,
        prompt: &str,
    ) -> (Client, i64, i64, String, String) {
        env.restart().await;
        let mut c = env.client().await;
        c.call("events.subscribe", json!({"project_id": pid})).await;
        let n = env.log().lines().filter(|l| l.starts_with("argv ")).count();
        let (u, a) = c.turn_with(from, prompt, json!({})).await;
        (c, u, a, env.argv(n), env.task_list(n))
    }

    let mut env = Env::new("session_fresh").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.call("chat.set_mode", json!({"node_id": root, "mode": "bypass"}))
        .await;
    let a1 = c.turn(root, "q1").await;
    let (old, old_a) = c.turn_with(a1, "old", json!({})).await;
    check_modes(&mut c, "old sent", &[(a1, "bypass"), (old_a, "bypass")]).await;
    c.call("node.delete", json!({"node_id": old})).await;
    let (cu, c_a) = c.turn_with(a1, "c", json!({})).await;
    check_modes(&mut c, "c sent", &[(cu, "bypass"), (c_a, "bypass")]).await;
    c.call("chat.clear", json!({"node_id": c_a})).await;
    let (u2, a2) = c.turn_with(c_a, "u2", json!({})).await;
    check_modes(&mut c, "u2 sent", &[(u2, "bypass"), (a2, "bypass")]).await;
    let nodes = c.nodes(pid).await;
    let epoch = |id: i64| {
        nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .content
            .session_epoch
    };
    assert_eq!((epoch(c_a), epoch(u2), epoch(a2)), (0, 1, 1));
    c.call("node.restore", json!({"node_id": old})).await;
    check_modes(
        &mut c,
        "old restored",
        &[(old_a, "bypass"), (cu, "auto"), (a2, "auto")],
    )
    .await;
    drop(c);

    // Line c: resumes the post-clear session in Auto, and u3 is stored at epoch 1.
    let (mut c, u3, a3, argv, tasks) = send_spawned(&mut env, pid, a2, "u3").await;
    assert!(argv.contains("--resume"), "line c lost its context: {argv}");
    assert!(argv.contains("--permission-mode auto"), "{argv}");
    assert!(
        tasks.ends_with("-e1"),
        "line c keeps its post-clear task list: {tasks}"
    );
    let nodes = c.nodes(pid).await;
    let epoch = |id: i64| {
        nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .content
            .session_epoch
    };
    assert_eq!((epoch(u3), epoch(a3)), (1, 1));
    check_modes(&mut c, "u3 sent", &[(a3, "auto"), (old_a, "bypass")]).await;
    drop(c);

    // The old line: the chat's Bypass (set by the user), starting fresh after the clear.
    let (mut c, _, old_b, argv, tasks) = send_spawned(&mut env, pid, old_a, "old again").await;
    assert!(
        !argv.contains("--resume"),
        "the cleared old line starts fresh: {argv}"
    );
    assert!(
        argv.contains("--permission-mode bypassPermissions"),
        "{argv}"
    );
    assert!(tasks.ends_with("-e1"), "{tasks}");
    check_modes(&mut c, "old line sent", &[(old_b, "bypass"), (a3, "auto")]).await;
}

/// What hung off the cleared messages is a chat from then on: also a branch made at the chat's
/// first message, which has no parent among them. A branch beside the first message after the
/// clear starts without context, as that message did.
#[tokio::test]
async fn a_branch_detached_by_clear_is_a_chat() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;
    let mut heads = vec![];
    for at in [json!({"message_id": root}), json!({"parent_id": a1})] {
        let mut p = at;
        p["project_id"] = json!(pid);
        let b = c.call("branch.create", p).await["id"].as_i64().unwrap();
        c.turn(b, "aside").await;
        heads.push(b);
    }
    c.call("chat.clear", json!({"node_id": root})).await;
    let nodes = c.nodes(pid).await;
    for &b in &heads {
        let n = nodes.iter().find(|n| n.id == b).unwrap();
        assert!(n.is_chat(), "{n:?}");
        assert_eq!(n.content.detached_from, Some(root));
        // So it takes what only a chat has.
        c.call(
            "chat.update",
            json!({"node_id": b, "state": "archived", "by": "owner"}),
        )
        .await;
    }

    let (fresh, _) = c.turn_with(a1, "after the clear", json!({})).await;
    let beside = c
        .call(
            "branch.create",
            json!({"project_id": pid, "message_id": fresh}),
        )
        .await;
    assert_eq!(beside["content"]["session_epoch"], 1, "{beside}");
}

/// A branch that `/clear` cut loose is a chat, and still knows what it was made from: its first
/// message (sent now, or asked again) goes on in that session, as before the clear.
#[tokio::test]
async fn a_branch_cut_loose_by_clear_goes_on_with_what_it_was_made_from() {
    async fn again(c: &mut Client, message: i64) -> (i64, serde_json::Value) {
        let started = c.call("turn.resend", json!({"node_id": message})).await;
        c.finished(started["assistant_node"]["id"].as_i64().unwrap())
            .await;
        let user = started["user_node"].clone();
        (user["id"].as_i64().unwrap(), user)
    }
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;
    let at_a1 = json!({"project_id": pid, "parent_id": a1});
    let sent = c.call("branch.create", at_a1.clone()).await["id"]
        .as_i64()
        .unwrap();
    c.turn(sent, "aside").await;
    let unsent = c.call("branch.create", at_a1).await["id"].as_i64().unwrap();
    let resume = format!("--resume {} ", sid_of(&c.nodes(pid).await, a1));
    c.call("chat.clear", json!({"node_id": root})).await;
    // What the cleared chat has from now on is not theirs.
    c.call(
        "view.create",
        json!({"project_id": pid, "linked_id": root,
            "item": {"kind": "note", "title": "n", "text": "of the old chat"}}),
    )
    .await;
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;

    let (second, node) = again(&mut c, sent).await;
    assert!(last_argv(&env).contains(&resume), "{}", last_argv(&env));
    assert_eq!(node["parent_id"], json!(null), "still a chat: {node}");
    again(&mut c, second).await;
    assert!(last_argv(&env).contains(&resume), "{}", last_argv(&env));
    c.turn(unsent, "sent late").await;
    assert!(last_argv(&env).contains(&resume), "{}", last_argv(&env));
    assert!(!last_stdin(&env).contains("of the old chat"));

    // Its own `/clear` ends that too.
    let own = c
        .nodes(pid)
        .await
        .into_iter()
        .rfind(|n| n.parent_id == Some(unsent));
    let own = own.unwrap().id;
    c.call("chat.clear", json!({"node_id": unsent})).await;
    c.turn(own, "afresh").await;
    assert!(!last_argv(&env).contains("--resume"), "{}", last_argv(&env));
}

/// What was linked to the chat it was made from is not linked to it any more, but was said.
#[tokio::test]
async fn a_branch_cut_loose_by_clear_is_told_the_views_it_knew() {
    let mut env = Env::with_resumed("allow", "gone").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let note = json!({"kind": "note", "title": "idea", "text": "try x"});
    let note = json!({"project_id": pid, "linked_id": root, "item": note});
    c.call("view.create", note).await;
    let a1 = c.turn(root, "first").await;
    let at_a1 = json!({"project_id": pid, "parent_id": a1});
    let branch = c.call("branch.create", at_a1).await["id"].as_i64().unwrap();
    let reply = c.turn(branch, "aside").await;
    c.call("chat.clear", json!({"node_id": root})).await;
    drop(c);
    env.restart().await; // no process that still knows it
    let mut c = env.client().await;
    c.call("events.subscribe", json!({"project_id": pid})).await;
    c.turn(reply, "go on").await;
    let line = last_stdin(&env);
    assert!(line.contains("Earlier conversation"), "{line}");
    assert_eq!(line.matches("try x").count(), 1, "{line}");
}

/// Nobody did anything to the branch: its process, with all that runs in it, and its task list stay.
#[tokio::test]
async fn a_branch_cut_loose_by_clear_keeps_its_process_and_task_list() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;
    let at_a1 = json!({"project_id": pid, "parent_id": a1});
    let branch = c.call("branch.create", at_a1).await["id"].as_i64().unwrap();
    let reply = c.turn(branch, "aside").await;
    let (before, list) = (spawns(&env), env.task_list(0));
    assert_eq!(env.task_list(before - 1), list);
    c.call("chat.clear", json!({"node_id": root})).await;

    c.turn(reply, "go on").await;
    assert_eq!(spawns(&env), before, "the same process");
    // A process of its own is told the same list.
    let retry = c.call("turn.resend", json!({"node_id": branch})).await;
    let retried = retry["assistant_node"]["id"].as_i64().unwrap();
    c.finished(retried).await;
    assert_eq!(spawns(&env), before + 1);
    assert_eq!(env.task_list(before), list);

    // The cleared chat begins another one, and so does the branch with its own `/clear`.
    c.turn(a1, "afresh").await;
    let cleared = env.task_list(before + 1);
    assert_ne!(cleared, list);
    c.call("chat.clear", json!({"node_id": retried})).await;
    c.turn(retried, "afresh too").await;
    let own = env.task_list(before + 2);
    assert!(own != list && own != cleared, "{own}");
}

/// The same for a branch that had a `/clear` of its own before, while it was a branch still.
#[tokio::test]
async fn a_cleared_branch_cut_loose_by_clear_keeps_its_process_and_task_list() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "first").await;
    let at_a1 = json!({"project_id": pid, "parent_id": a1});
    let branch = c.call("branch.create", at_a1).await["id"].as_i64().unwrap();
    let reply = c.turn(branch, "aside").await;
    c.call("chat.clear", json!({"node_id": branch})).await;
    let reply = c.turn(reply, "afresh").await;
    let before = spawns(&env);
    let list = env.task_list(before - 1);
    c.call("chat.clear", json!({"node_id": root})).await;

    c.turn(reply, "go on").await;
    assert_eq!(spawns(&env), before, "the same process");
    // The chat's own new list is another one.
    c.turn(a1, "afresh too").await;
    assert_eq!(spawns(&env), before + 1);
    assert_ne!(env.task_list(before), list);
}

/// The same for one made at the chat's first message, with nothing above it.
#[tokio::test]
async fn a_branch_at_the_first_message_cut_loose_by_clear_keeps_its_process() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, "first").await;
    let beside = json!({"project_id": pid, "message_id": root});
    let branch = c.call("branch.create", beside).await["id"]
        .as_i64()
        .unwrap();
    let reply = c.turn(branch, "another way").await;
    let before = spawns(&env);
    c.call("chat.clear", json!({"node_id": root})).await;
    let nodes = c.nodes(pid).await;
    assert!(nodes.iter().any(|n| n.id == branch && n.is_chat()));
    c.turn(reply, "go on").await;
    assert_eq!(spawns(&env), before, "the same process");
}

fn last_argv(env: &Env) -> String {
    let log = env.log();
    let argv = log.lines().rfind(|l| l.starts_with("argv "));
    argv.unwrap().to_owned()
}
