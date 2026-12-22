//! Side questions (btw, `aside.*`) and the branches made from them.

use crate::harness::{
    Client, Env, assistant_text_line, delta_line, init_line, last_stdin, setting, sid_of,
    text_start_line, tool_use_line,
};
use clerse_protocol::{Event, NodeStatus};
use serde_json::json;

/// ADR 0010's allowlist, spelled out here so a change to it shows up in review.
const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";

/// The same rule as for a reply: it ends with the reason, also for a client that reads it later.
#[tokio::test]
async fn an_aside_that_cannot_be_saved_ends_with_the_reason() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hello").await;
    let db = rusqlite::Connection::open(env.dir.path().join("data/clerse.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_room BEFORE UPDATE OF status ON asides
         BEGIN SELECT RAISE(ABORT, 'no room'); END",
    )
    .unwrap();
    let ask = json!({"node_id": reply, "prompt": "what is 2+2?"});
    let a = c.call("aside.ask", ask).await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(
        (&done["status"], &done["content"]["end"]),
        (&json!("error"), &json!("not_saved"))
    );
    let why = done["content"]["error"].as_str().unwrap();
    assert!(why.contains("could not be saved in"), "{why}");
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list, json!([done]));
}

#[tokio::test]
async fn an_aside_answers_while_a_turn_waits_on_a_permission() {
    // The main turn parks on a permission (recorded `deny`); the btw replays the recorded `aside_A`.
    let env = Env::with_aside("deny", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "write it"}))
        .await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    let req = c.control_request().await;
    let before = c.nodes(pid).await;

    let a = c
        .call(
            "aside.ask",
            json!({"node_id": aid, "prompt": "what is 2+2?"}),
        )
        .await;
    assert_eq!(a["status"], "streaming");
    assert_eq!(a["question"], "what is 2+2?");
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done");
    assert!(!done["content"]["text"].as_str().unwrap().is_empty());
    // The turn slot is still taken, the DAG did not change, and no permission card came from the btw.
    let busy = c
        .try_call("turn.send", json!({"node_id": aid, "prompt": "x"}))
        .await;
    assert_eq!(busy.unwrap_err().0, "busy");
    assert_eq!(c.nodes(pid).await, before);
    assert!(
        !c.events
            .iter()
            .any(|e| matches!(e, Event::ControlRequest(r) if r.request_id != req.request_id))
    );
    // The argv: no bridge (anything that would prompt is refused), a fresh session (the turn has
    // none yet). Tools that need no approval still run (ADR 0007; Task tools).
    let argv = env.argv(1);
    assert!(argv.contains("--permission-prompts none"), "{argv}");
    // ADR 0007 amendment: the btw's transcript is kept, so `aside.branch` can resume it.
    assert!(!argv.contains("--no-session-persistence"), "{argv}");
    assert!(
        !argv.contains("--permission-prompt-tool")
            && !argv.contains("--resume")
            && !argv.contains("--disallowedTools"),
        "{argv}"
    );
    // ADR 0010: the btw passes the chat's exact `--tools` list (same prompt prefix, warm cache).
    let tools = format!("--tools {TOOLS} ");
    assert!(env.argv(0).contains(&tools), "{}", env.argv(0));
    assert!(argv.contains(&tools), "{argv}");
    // ADR 0010: chat and btw share the chat's task list, so a btw's TaskUpdate is real.
    assert!(
        env.task_list(0).starts_with(&format!("clerse-{root}-")),
        "{}",
        env.log()
    );
    assert_eq!(env.task_list(1), env.task_list(0));
    // The main turn finishes as usual.
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
        .await;
}

#[tokio::test]
async fn an_aside_forks_the_last_finished_session_and_is_saved() {
    let mut env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let sid = sid_of(&c.nodes(pid).await, a1);
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick one"}))
        .await;
    let id = a["id"].as_i64().unwrap();
    assert_eq!(a["node_id"], a1);
    c.aside_done(id).await;
    let argv = env.argv(1);
    assert!(
        argv.contains(&format!(
            "--resume {sid} --resume-session-at u-{sid}-1 --fork-session"
        )),
        "{argv}"
    );
    assert!(!argv.contains("--permission-prompt-tool"), "{argv}");
    // The question is the last thing on stdin, behind the framing.
    let line = last_stdin(&env);
    assert!(
        line.contains("quick one") && line.contains("Side question"),
        "{line}"
    );
    // Newest first; survives a restart; deletable once finished.
    let second = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "again"}))
        .await;
    c.aside_done(second["id"].as_i64().unwrap()).await;
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    let qs: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["question"].as_str().unwrap())
        .collect();
    assert_eq!(qs, ["again", "quick one"]);
    assert_eq!(list[0]["status"], "done");
    c.call("events.subscribe", json!({"project_id": pid})).await;
    c.call("aside.delete", json!({"aside_id": id})).await;
    c.wait_event(|e| matches!(e, Event::AsideDeleted { aside_id } if *aside_id == id))
        .await;
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let gone = c.try_call("aside.delete", json!({"aside_id": id})).await;
    assert_eq!(gone.unwrap_err().0, "not_found");
    // Nodes: only the turn's.
    assert_eq!(c.nodes(pid).await.len(), 2);
}

#[tokio::test]
async fn an_aside_runs_on_the_model_and_effort_the_chat_was_sent_with() {
    // The picker's choice rides `turn.send`, not `global/model`.
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let (_, a1) = c
        .turn_with(root, "hi", json!({"model": "opus", "effort": "high"}))
        .await;
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick"}))
        .await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    let argv = env.argv(1);
    assert!(argv.contains("--permission-prompts none"), "{argv}");
    // With no bridge these two flags are the whole guard: a user `defaultMode` of `auto` must not
    // reach a btw.
    assert!(argv.contains("--permission-mode manual"), "{argv}");
    for want in ["--model opus", "--effort high"] {
        assert!(argv.contains(want), "{want} missing in {argv}");
    }
}

#[tokio::test]
async fn an_aside_whose_session_is_gone_is_rerun_once_with_the_history_as_text() {
    // The CLI's transcript cache is disposable; a btw falls back like a turn does.
    let gone = format!(
        "{}/../../dev/fixtures/claude/gone.ndjson",
        env!("CARGO_MANIFEST_DIR")
    );
    let env = Env::with_aside(
        "allow",
        "aside_A",
        &format!("FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE='{gone}'"),
    )
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick"}))
        .await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert!(done["content"].get("error").is_none());
    let (first, second) = (env.argv(1), env.argv(2));
    assert!(first.contains("--resume"), "{first}");
    assert!(!second.contains("--resume"), "{second}");
    assert!(second.contains("--permission-prompts none"), "{second}");
    assert!(
        last_stdin(&env).contains("replayed as text by Clerse"),
        "{}",
        last_stdin(&env)
    );
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn an_aside_whose_message_uuid_is_gone_is_rerun_once_with_the_history_as_text() {
    // Review-7 #1 (gone_uuid.ndjson is not a recording, see the turn test). Review-5 #5: the CLI's transcript cache is disposable; a btw falls back like a turn does.
    let gone = format!(
        "{}/../../dev/fixtures/claude/gone_uuid.ndjson",
        env!("CARGO_MANIFEST_DIR")
    );
    let env = Env::with_aside(
        "allow",
        "aside_A",
        &format!("FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE='{gone}'"),
    )
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick"}))
        .await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert!(done["content"].get("error").is_none());
    let (first, second) = (env.argv(1), env.argv(2));
    assert!(first.contains("--resume"), "{first}");
    assert!(!second.contains("--resume"), "{second}");
    assert!(second.contains("--permission-prompts none"), "{second}");
    assert!(
        last_stdin(&env).contains("replayed as text by Clerse"),
        "{}",
        last_stdin(&env)
    );
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn aside_cancel_works_while_the_process_does_not_read_its_stdin() {
    // A text over the pipe buffer used to block the stdin write before the select.
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_NO_READ=1").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let big = "x".repeat(300_000);
    let a = c
        .call("aside.ask", json!({"node_id": root, "prompt": big}))
        .await;
    let id = a["id"].as_i64().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    c.call("aside.cancel", json!({"aside_id": id})).await;
    let done = tokio::time::timeout(std::time::Duration::from_secs(10), c.aside_done(id))
        .await
        .expect("cancel is honoured");
    assert_eq!(done["content"]["end"], "cancelled");
}

#[tokio::test]
async fn an_aside_denies_any_control_request_itself() {
    // The btw's recording asks to write (`deny`): the daemon answers deny, no card reaches clients.
    let env = Env::with_aside("allow", "deny", "").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a = c
        .call(
            "aside.ask",
            json!({"node_id": root, "prompt": "write a file"}),
        )
        .await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    assert!(env.log().contains(r#""behavior":"deny""#), "{}", env.log());
    assert!(
        !c.events
            .iter()
            .any(|e| matches!(e, Event::ControlRequest(_)))
    );
}

#[tokio::test]
async fn a_recorded_btw_that_tries_to_write_is_denied_by_the_cli_and_shows_it() {
    // Real recording (`aside_deny`): a btw with these flags asked to Write and run `touch`. The CLI
    // itself denied both (no approval surface); no control request exists, nothing reaches clients.
    let env = Env::with_aside("allow", "aside_deny", "").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let a = c
        .call(
            "aside.ask",
            json!({"node_id": root, "prompt": "write a file"}),
        )
        .await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done");
    let tools = done["content"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Write", "Bash"]);
    for t in tools {
        assert_eq!(t["is_error"], true);
        assert!(t["result"].as_str().unwrap().contains("denied"), "{t}");
    }
    assert!(
        !c.events
            .iter()
            .any(|e| matches!(e, Event::ControlRequest(_)))
    );
    assert!(!env.log().contains("control_response"), "{}", env.log());
}

/// ADR 0021 (review 7): a btw's streamed text and tool calls are in its row at block end and on
/// a clean shutdown, as a chat reply's are; the restart then marks it ended, text kept.
#[tokio::test]
async fn a_daemon_shutdown_mid_btw_keeps_its_streamed_text() {
    let dir = tempfile::tempdir().unwrap();
    let aside = dir.path().join("aside.ndjson");
    let lines = [
        init_line(),
        text_start_line(),
        delta_line("Let me look."),
        assistant_text_line("Let me look."),
        tool_use_line("t1"),
        text_start_line(),
        delta_line("Hel"),
        delta_line("lo"),
    ];
    std::fs::write(&aside, lines.join("\n")).unwrap();
    let main = format!(
        "{}/../../dev/fixtures/claude/allow.ndjson",
        env!("CARGO_MANIFEST_DIR")
    );
    let extra = format!(
        "FAKE_CLAUDE_ASIDE_FIXTURE='{}' FAKE_CLAUDE_HOLD=1",
        aside.display()
    );
    let mut env = Env::build(dir, &main, &extra).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a = c
        .call("aside.ask", json!({"node_id": root, "prompt": "what?"}))
        .await;
    let lo = |e: &Event| matches!(e, Event::AsideDelta { text, .. } if text == "lo");
    let Event::AsideDelta { offset, .. } = c.wait_event(lo).await else {
        unreachable!()
    };
    // A client that connects now sees as much, and can tell that the next piece follows on it.
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(
        list[0]["content"]["text"], "Let me look.\n\nHello",
        "{list}"
    );
    assert_eq!(offset, Some(17), "the text before it");
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    let got = &list.as_array().unwrap()[0];
    assert_eq!(got["id"], a["id"]);
    assert_eq!(got["content"]["text"], "Let me look.\n\nHello", "{got}");
    assert_eq!(got["content"]["tools"][0]["id"], "t1", "{got}");
    assert_eq!(
        (got["status"].as_str(), got["content"]["end"].as_str()),
        (Some("error"), Some("daemon_restarted"))
    );
}

#[tokio::test]
async fn aside_cancel_restart_and_the_running_limit() {
    let mut env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='2000'").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let ask = |q: &'static str| json!({"node_id": root, "prompt": q});
    let a = c.call("aside.ask", ask("one")).await;
    let b = c.call("aside.ask", ask("two")).await;
    let third = c.try_call("aside.ask", ask("three")).await;
    assert_eq!(third.unwrap_err().0, "busy");
    // Cancel kills only that aside.
    c.call("aside.cancel", json!({"aside_id": a["id"]})).await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(
        (done["status"].as_str(), done["content"]["end"].as_str()),
        (Some("error"), Some("cancelled"))
    );
    // Turning a running one into a branch is refused (review-p4 low: it re-asked the question
    // as a turn, and the btw's own end event then cleared the branch link in clients).
    let early = c
        .try_call("aside.branch", json!({"aside_id": b["id"]}))
        .await
        .unwrap_err();
    assert!(early.1.contains("still answering"), "{early:?}");
    // Deleting a running one is refused.
    let running = c
        .try_call("aside.delete", json!({"aside_id": b["id"]}))
        .await;
    assert_eq!(running.unwrap_err().0, "bad_request");
    // A slot is free again.
    c.call("aside.ask", ask("four")).await;
    // Restart mid-answer: what was streaming becomes an error.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    for a in list.as_array().unwrap() {
        assert_eq!(a["status"], "error", "{a}");
    }
    assert_eq!(list.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn an_aside_forks_at_its_node_while_a_live_process_holds_later_turns() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "one").await;
    c.turn(a1, "two").await;
    let sid = sid_of(&c.nodes(pid).await, a1);
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "btw"}))
        .await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    assert!(
        env.argv(1).contains(&format!(
            "--resume {sid} --resume-session-at u-{sid}-1 --fork-session"
        )),
        "{}",
        env.argv(1)
    );
}

#[tokio::test]
async fn an_aside_takes_the_model_of_the_turn_it_forks_not_an_older_one() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    setting(&mut c, "model", json!("sonnet")).await;
    let (_, a1) = c.turn_with(root, "one", json!({"model": "opus"})).await;
    // Turn 2 names no model, so it ran on the setting: that is what the btw must use.
    let (_, a2) = c.turn_with(a1, "two", json!({})).await;
    assert!(env.argv(1).contains("--model sonnet"), "{}", env.argv(1));
    let a = c
        .call("aside.ask", json!({"node_id": a2, "prompt": "quick"}))
        .await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    let argv = env.argv(2);
    assert!(argv.contains("--model sonnet"), "{argv}");
    assert!(!argv.contains("opus"), "{argv}");
}

// ---------- branches from a btw ----------

#[tokio::test]
async fn a_branch_from_a_btw_with_denials_tells_its_first_turn_once() {
    // Recorded `aside_deny`: the CLI denied the btw's Write and Bash. Its branch resumes that
    // transcript, so the branch's first turn is told once that tools now go through approval.
    let env = Env::with_aside("allow", "aside_deny", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let a = c
        .call(
            "aside.ask",
            json!({"node_id": a1, "prompt": "write a file"}),
        )
        .await;
    let id = a["id"].as_i64().unwrap();
    c.aside_done(id).await;
    let user = c.call("aside.branch", json!({"aside_id": id})).await["branch_node_id"]
        .as_i64()
        .unwrap();
    let reply = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.parent_id == Some(user))
        .unwrap();
    let (u3, a3) = c.turn_with(reply.id, "go on", json!({})).await;
    let stdin = last_stdin(&env);
    assert!(
        stdin.contains("Earlier tool denials came from side-question mode"),
        "{stdin}"
    );
    let u3 = c.nodes(pid).await.into_iter().find(|n| n.id == u3).unwrap();
    let names: Vec<_> = u3.content.attachments.iter().map(|r| &r.name).collect();
    assert_eq!(names, ["Side-question denials"]);
    // Only once.
    c.turn(a3, "and again").await;
    assert!(
        !last_stdin(&env).contains("side-question mode"),
        "{}",
        last_stdin(&env)
    );
    // A fork from the chat's own reply is a plain turn: no note.
    c.turn(a1, "a fork").await;
    assert!(
        !last_stdin(&env).contains("side-question mode"),
        "{}",
        last_stdin(&env)
    );
}

/// Asks the recorded `aside_deny` btw on a first reply, branches it, and returns
/// `(project, btw id, the branch's user node, the branch's reply)`.
async fn denied_btw_branch(c: &mut Client, env: &Env) -> (i64, i64, i64, i64) {
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let a = c
        .call(
            "aside.ask",
            json!({"node_id": a1, "prompt": "write a file"}),
        )
        .await;
    let id = a["id"].as_i64().unwrap();
    c.aside_done(id).await;
    let user = c.call("aside.branch", json!({"aside_id": id})).await["branch_node_id"]
        .as_i64()
        .unwrap();
    let reply = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.parent_id == Some(user))
        .unwrap();
    (pid, id, user, reply.id)
}

const DENY_NOTE_TEXT: &str = "Earlier tool denials came from side-question mode";

#[tokio::test]
async fn a_plain_branch_or_retry_off_the_btw_reply_leaves_the_deny_note_to_the_btw_branch() {
    // R-C5 major: the note belongs to the btw branch's own window. A plain branch made off its
    // reply (draft + send) and a retry of that branch both continue from the btw's reply, but
    // start windows of their own: they must not take (and so lose) the note.
    let env = Env::with_aside("allow", "aside_deny", "").await;
    let mut c = env.client().await;
    let (pid, _, _, reply) = denied_btw_branch(&mut c, &env).await;
    let draft = c
        .call(
            "branch.create",
            json!({"project_id": pid, "parent_id": reply}),
        )
        .await["id"]
        .as_i64()
        .unwrap();
    c.turn(draft, "a plain branch").await;
    assert!(
        !last_stdin(&env).contains(DENY_NOTE_TEXT),
        "{}",
        last_stdin(&env)
    );
    let started = c.call("turn.resend", json!({"node_id": draft})).await;
    let aid = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == aid))
        .await;
    assert!(
        !last_stdin(&env).contains(DENY_NOTE_TEXT),
        "{}",
        last_stdin(&env)
    );
    // The btw branch's own first turn still gets it.
    c.turn(reply, "go on").await;
    assert!(
        last_stdin(&env).contains(DENY_NOTE_TEXT),
        "{}",
        last_stdin(&env)
    );
}

#[tokio::test]
async fn a_new_branch_from_the_btw_after_the_first_was_deleted_owes_the_deny_note_again() {
    // R-C5 minor: branch 2 resumes the same btw transcript, denials included.
    let env = Env::with_aside("allow", "aside_deny", "").await;
    let mut c = env.client().await;
    let (pid, id, user, reply) = denied_btw_branch(&mut c, &env).await;
    c.turn(reply, "go on").await;
    assert!(
        last_stdin(&env).contains(DENY_NOTE_TEXT),
        "{}",
        last_stdin(&env)
    );
    c.call("node.delete", json!({"node_id": user})).await;
    let user2 = c.call("aside.branch", json!({"aside_id": id})).await["branch_node_id"]
        .as_i64()
        .unwrap();
    assert_ne!(user2, user);
    let reply2 = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.parent_id == Some(user2))
        .unwrap();
    c.turn(reply2.id, "go on again").await;
    assert!(
        last_stdin(&env).contains(DENY_NOTE_TEXT),
        "{}",
        last_stdin(&env)
    );
}

#[tokio::test]
async fn a_btw_asked_mid_turn_branches_under_the_reply_its_session_forked() {
    // review-p2: the btw forks reply 1's session while turn 2 runs; after turn 2 finishes, its
    // branch must still hang under reply 1 (what the resumed session has seen), not reply 2.
    let env = Env::with_aside("deny", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let finish = async |c: &mut Client, from: i64| {
        let started = c
            .call("turn.send", json!({"node_id": from, "prompt": "write it"}))
            .await;
        let aid = started["assistant_node"]["id"].as_i64().unwrap();
        (aid, c.control_request().await)
    };
    let (a1, req) = finish(&mut c, root).await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a1))
        .await;
    let (a2, req) = finish(&mut c, a1).await;
    let a = c
        .call("aside.ask", json!({"node_id": a2, "prompt": "quick one"}))
        .await;
    let id = a["id"].as_i64().unwrap();
    c.aside_done(id).await;
    c.call(
        "permission.respond",
        json!({"request_id": req.request_id, "decision": "deny"}),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a2))
        .await;
    let user = c.call("aside.branch", json!({"aside_id": id})).await["branch_node_id"]
        .as_i64()
        .unwrap();
    let u = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.id == user)
        .unwrap();
    assert_eq!(u.parent_id, Some(a1));
}

#[tokio::test]
async fn a_btw_turns_into_one_branch_that_resumes_its_own_session() {
    // ADR 0007 amendment: the btw keeps its session on disk; the branch's first
    // turn is the btw's question + answer (no model call), and the next message resumes the
    // btw's own session with --fork-session.
    let mut env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    // Before any reply there is nothing to fork from.
    let early = c
        .call("aside.ask", json!({"node_id": root, "prompt": "too soon"}))
        .await;
    c.aside_done(early["id"].as_i64().unwrap()).await;
    let a1 = c.turn(root, "hi").await;
    let err = c
        .try_call("aside.branch", json!({"aside_id": early["id"]}))
        .await
        .unwrap_err();
    assert_eq!(err.0, "bad_request", "{err:?}");
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick one"}))
        .await;
    let id = a["id"].as_i64().unwrap();
    let done = c.aside_done(id).await;
    let answer = done["content"]["text"].as_str().unwrap().to_owned();
    assert!(!answer.is_empty());
    assert!(
        !env.argv(2).contains("--no-session-persistence"),
        "{}",
        env.argv(2)
    );
    let spawned = env.log().matches("argv ").count();
    let b = c.call("aside.branch", json!({"aside_id": id})).await;
    let user = b["branch_node_id"].as_i64().expect("linked");
    c.wait_event(
        |e| matches!(e, Event::AsideUpdated { aside } if aside.branch_node_id == Some(user)),
    )
    .await;
    assert_eq!(env.log().matches("argv ").count(), spawned, "no model call");
    let nodes = c.nodes(pid).await;
    let u = nodes.iter().find(|n| n.id == user).unwrap();
    assert_eq!(u.parent_id, Some(a1));
    assert_eq!(u.content.text, "quick one");
    let reply = nodes.iter().find(|n| n.parent_id == Some(user)).unwrap();
    assert_eq!(reply.status, NodeStatus::Done);
    assert_eq!(reply.content.text, answer);
    let btw_sid = reply.claude_session_id.clone().expect("the btw's session");
    assert_ne!(btw_sid, sid_of(&nodes, a1));
    // The next message on the branch resumes the btw's session (a fork, like every spawn).
    c.turn(reply.id, "go on").await;
    let argv = env.argv(spawned);
    assert!(
        argv.contains(&format!("--resume {btw_sid}")) && argv.contains("--fork-session"),
        "{argv}"
    );
    // Again (also after a restart): the same branch, no second one.
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let again = c.call("aside.branch", json!({"aside_id": id})).await;
    assert_eq!(again["branch_node_id"], user);
    assert_eq!(c.nodes(pid).await.len(), 6);
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list[0]["branch_node_id"], user);
    let gone = c.try_call("aside.branch", json!({"aside_id": 999})).await;
    assert_eq!(gone.unwrap_err().0, "not_found");
}

#[tokio::test]
async fn a_btw_branch_whose_session_is_gone_replays_the_question_and_answer_as_text() {
    // Recorded `gone`: the CLI no longer has the btw's transcript. The branch's next message
    // reruns once with the chain (incl. the btw's question and answer) as text.
    let env = Env::with_aside(
        "allow",
        "aside_A",
        &format!(
            "FAKE_CLAUDE_RESUMED_FIXTURE='{}/../../dev/fixtures/claude/gone.ndjson'",
            env!("CARGO_MANIFEST_DIR")
        ),
    )
    .await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick one"}))
        .await;
    let id = a["id"].as_i64().unwrap();
    c.aside_done(id).await;
    let user = c.call("aside.branch", json!({"aside_id": id})).await["branch_node_id"]
        .as_i64()
        .unwrap();
    let reply = c
        .nodes(pid)
        .await
        .into_iter()
        .find(|n| n.parent_id == Some(user))
        .unwrap();
    let a3 = c.turn(reply.id, "go on").await;
    let n = c.nodes(pid).await.into_iter().find(|n| n.id == a3).unwrap();
    assert_eq!(n.status, NodeStatus::Done, "{:?}", n.content.error);
    let line = last_stdin(&env);
    assert!(
        line.contains("User: quick one")
            && line.contains(&format!(
                "Assistant: {}",
                reply.content.text.split('"').next().unwrap()
            )),
        "{line}"
    );
}

#[tokio::test]
async fn a_btw_without_an_answer_turns_into_a_branch_that_reasks_its_question() {
    // Fallback (no stored session or no finished answer, e.g. a cancelled btw or one from before
    // the ADR 0007 amendment): the question is asked again as a plain turn from the fork point.
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_DELAY_MS='50'").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick one"}))
        .await;
    let id = a["id"].as_i64().unwrap();
    c.call("aside.cancel", json!({"aside_id": id})).await;
    let done = c.aside_done(id).await;
    assert_eq!(done["status"], "error");
    let user = c.call("aside.branch", json!({"aside_id": id})).await["branch_node_id"]
        .as_i64()
        .unwrap();
    let reply = c
        .nodes(pid)
        .await
        .iter()
        .find(|n| n.parent_id == Some(user))
        .unwrap()
        .id;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == reply))
        .await;
    // A plain turn: the question without the btw framing.
    let line = last_stdin(&env);
    assert!(
        line.contains("quick one") && !line.contains("Side question"),
        "{line}"
    );
}

#[tokio::test]
async fn a_deleted_btw_hides_until_restored_and_a_deleted_branch_lets_it_branch_again() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let a = c
        .call("aside.ask", json!({"node_id": a1, "prompt": "quick one"}))
        .await;
    let id = a["id"].as_i64().unwrap();
    c.aside_done(id).await;
    c.call("aside.delete", json!({"aside_id": id})).await;
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list, json!([]));
    let r = c.call("aside.restore", json!({"aside_id": id})).await;
    assert_eq!(r["id"], id);
    c.wait_event(|e| matches!(e, Event::AsideUpdated { aside } if aside.id == id))
        .await;
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list[0]["id"], id);
    let missing = c.try_call("aside.restore", json!({"aside_id": 999})).await;
    assert_eq!(missing.unwrap_err().0, "not_found");
    // Its branch deleted: "Turn into branch" makes a new one rather than jump to a hidden one.
    let b = c.call("aside.branch", json!({"aside_id": id})).await;
    let first = b["branch_node_id"].as_i64().unwrap();
    c.call("node.delete", json!({"node_id": first})).await;
    let b = c.call("aside.branch", json!({"aside_id": id})).await;
    assert_ne!(b["branch_node_id"].as_i64().unwrap(), first);
}

#[tokio::test]
async fn a_deleted_btw_or_one_in_a_deleted_branch_does_not_branch() {
    // review-p2 low: neither a soft-deleted btw nor one asked in a deleted branch may make
    // (hidden) nodes or re-announce itself.
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "hi").await;
    let (u2, a2) = c.turn_with(a1, "more", json!({})).await;
    let ask = async |c: &mut Client, at: i64| {
        let a = c
            .call("aside.ask", json!({"node_id": at, "prompt": "quick one"}))
            .await;
        let id = a["id"].as_i64().unwrap();
        c.aside_done(id).await;
        id
    };
    let gone = ask(&mut c, a1).await;
    c.call("aside.delete", json!({"aside_id": gone})).await;
    let e = c.try_call("aside.branch", json!({"aside_id": gone})).await;
    assert_eq!(e.unwrap_err().0, "not_found");
    let hidden = ask(&mut c, a2).await;
    c.call("node.delete", json!({"node_id": u2})).await;
    let e = c
        .try_call("aside.branch", json!({"aside_id": hidden}))
        .await;
    assert_eq!(e.unwrap_err().0, "not_found");
    assert_eq!(c.nodes(pid).await.len(), 2, "nothing made (root + a1)");
}
