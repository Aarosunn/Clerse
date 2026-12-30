use crate::harness::{
    Client, Env, assistant_text_line, delta_line, init_line, last_stdin, result_line, setting,
    sid_of, text_start_line, tool_result_line, tool_use_line,
};
use crate::messages::{is_told_but_not_followed, last_message, typed_into_the_cli};
use crate::own_turns::{call, end, end_as, started};
use crate::rough::no_cli_left;
use crate::sessions::{fake_pids, goes_on_in};
use crate::spawned::{kill, until};
use clerse_protocol::{Event, Node, NodeStatus};
use serde_json::json;

/// The list of ADR 0010, written out: a change to it must fail here.
const TOOLS: &str = "Task,Bash,Read,Edit,Write,Glob,Grep,NotebookEdit,WebSearch,WebFetch,Skill,\
ToolSearch,Monitor,TaskStop,TaskCreate,TaskUpdate,TaskList,AskUserQuestion";

#[tokio::test]
async fn an_aside_that_cannot_be_saved_ends_with_the_reason() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hello").await;
    env.db().refuse("UPDATE OF status ON asides");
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
    let argv = env.argv(1);
    assert!(argv.contains("--permission-prompts none"), "{argv}");
    assert!(!argv.contains("--no-session-persistence"), "{argv}");
    assert!(
        !argv.contains("--permission-prompt-tool")
            && !argv.contains("--resume")
            && !argv.contains("--disallowedTools"),
        "{argv}"
    );
    let tools = format!("--tools {TOOLS} ");
    assert!(env.argv(0).contains(&tools), "{}", env.argv(0));
    assert!(argv.contains(&tools), "{argv}");
    assert!(
        env.task_list(0).starts_with(&format!("clerse-{root}-")),
        "{}",
        env.log()
    );
    assert_eq!(env.task_list(1), env.task_list(0));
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
    let line = last_stdin(&env);
    assert!(
        line.contains("quick one") && line.contains("Side question"),
        "{line}"
    );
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
    assert_eq!(c.nodes(pid).await.len(), 2);
}

#[tokio::test]
async fn an_aside_runs_on_the_model_and_effort_the_chat_was_sent_with() {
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
    assert!(argv.contains("--permission-mode manual"), "{argv}");
    for want in ["--model opus", "--effort high"] {
        assert!(argv.contains(want), "{want} missing in {argv}");
    }
}

#[tokio::test]
async fn an_aside_whose_session_is_gone_is_rerun_once_with_the_history_as_text() {
    a_missed_aside_is_rerun_once("gone").await;
}

#[tokio::test]
async fn an_aside_whose_message_uuid_is_gone_is_rerun_once_with_the_history_as_text() {
    a_missed_aside_is_rerun_once("gone_uuid").await;
}

async fn a_missed_aside_is_rerun_once(resumed: &str) {
    let gone = format!(
        "{}/../../dev/fixtures/claude/{resumed}.ndjson",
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
    let ran_in = env.proj().canonicalize().unwrap();
    assert_eq!(done["content"]["repos"], json!([ran_in]));
    let (first, second) = (env.argv(1), env.argv(2));
    assert!(first.contains("--resume"), "{first}");
    assert!(!second.contains("--resume"), "{second}");
    assert!(second.contains("--permission-prompts none"), "{second}");
    for argv in [&first, &second] {
        assert!(argv.contains(" --name=side-Hi --"), "{argv}");
    }
    assert!(
        last_stdin(&env).contains("replayed as text by Clerse"),
        "{}",
        last_stdin(&env)
    );
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}

fn stdin_is_full(pid: u32) -> bool {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    let pipe = std::fs::File::options()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(format!("/proc/{pid}/fd/0"))
        .unwrap();
    let mut room = libc::pollfd {
        fd: pipe.as_raw_fd(),
        events: libc::POLLOUT,
        revents: 0,
    };
    // SAFETY: one `pollfd` that lives through the call.
    let ready = unsafe { libc::poll(&raw mut room, 1, 0) };
    assert!(ready >= 0, "{}", std::io::Error::last_os_error());
    ready == 0
}

#[tokio::test]
async fn aside_cancel_works_while_the_process_does_not_read_its_stdin() {
    let env = Env::with_aside("allow", "aside_A", "FAKE_CLAUDE_NO_READ=1").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let big = "x".repeat(300_000);
    let a = c
        .call("aside.ask", json!({"node_id": root, "prompt": big}))
        .await;
    let id = a["id"].as_i64().unwrap();
    until("the pipe to the CLI is full", || {
        fake_pids(&env)
            .first()
            .is_some_and(|pid| stdin_is_full(*pid))
    })
    .await;
    c.call("aside.cancel", json!({"aside_id": id})).await;
    let done = tokio::time::timeout(std::time::Duration::from_secs(10), c.aside_done(id))
        .await
        .expect("cancel is honoured");
    assert_eq!(done["content"]["end"], "cancelled");
}

#[tokio::test]
async fn an_aside_denies_any_control_request_itself() {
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
    // Recorded: the CLI denied a Write and a `touch` by itself, with no control request.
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
    c.call("aside.cancel", json!({"aside_id": a["id"]})).await;
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(
        (done["status"].as_str(), done["content"]["end"].as_str()),
        (Some("error"), Some("cancelled"))
    );
    let early = c
        .try_call("aside.branch", json!({"aside_id": b["id"]}))
        .await
        .unwrap_err();
    assert!(early.1.contains("still answering"), "{early:?}");
    let running = c
        .try_call("aside.delete", json!({"aside_id": b["id"]}))
        .await;
    assert_eq!(running.unwrap_err().0, "bad_request");
    c.call("aside.ask", ask("four")).await;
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

struct Branched {
    project: i64,
    asked_on: i64,
    aside: i64,
    user: i64,
    reply: Node,
}

async fn btw_branch(c: &mut Client, env: &Env, prompt: &str) -> Branched {
    let (project, root) = c.setup(&env.proj()).await;
    let asked_on = c.turn(root, "hi").await;
    let ask = json!({"node_id": asked_on, "prompt": prompt});
    let aside = c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    c.aside_done(aside).await;
    let user = c.call("aside.branch", json!({"aside_id": aside})).await["branch_node_id"]
        .as_i64()
        .unwrap();
    let nodes = c.nodes(project).await;
    let reply = (nodes.into_iter())
        .find(|n| n.parent_id == Some(user))
        .unwrap();
    Branched {
        project,
        asked_on,
        aside,
        user,
        reply,
    }
}

#[tokio::test]
async fn a_branch_from_a_btw_with_denials_tells_its_first_turn_once() {
    let env = Env::with_aside("allow", "aside_deny", "").await;
    let mut c = env.client().await;
    let Branched {
        project: pid,
        asked_on: a1,
        reply,
        ..
    } = btw_branch(&mut c, &env, "write a file").await;
    let (u3, a3) = c.turn_with(reply.id, "go on", json!({})).await;
    let stdin = last_stdin(&env);
    assert!(
        stdin.contains("Earlier tool denials came from side-question mode"),
        "{stdin}"
    );
    let u3 = c.nodes(pid).await.into_iter().find(|n| n.id == u3).unwrap();
    let names: Vec<_> = u3.content.attachments.iter().map(|r| &r.name).collect();
    assert_eq!(names, ["Side-question denials"]);
    c.turn(a3, "and again").await;
    assert!(
        !last_stdin(&env).contains("side-question mode"),
        "{}",
        last_stdin(&env)
    );
    c.turn(a1, "a fork").await;
    assert!(
        !last_stdin(&env).contains("side-question mode"),
        "{}",
        last_stdin(&env)
    );
}

const DENY_NOTE_TEXT: &str = "Earlier tool denials came from side-question mode";

#[tokio::test]
async fn a_plain_branch_or_retry_off_the_btw_reply_leaves_the_deny_note_to_the_btw_branch() {
    let env = Env::with_aside("allow", "aside_deny", "").await;
    let mut c = env.client().await;
    let Branched {
        project: pid,
        reply,
        ..
    } = btw_branch(&mut c, &env, "write a file").await;
    let reply = reply.id;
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
    c.turn(reply, "go on").await;
    assert!(
        last_stdin(&env).contains(DENY_NOTE_TEXT),
        "{}",
        last_stdin(&env)
    );
}

#[tokio::test]
async fn a_new_branch_from_the_btw_after_the_first_was_deleted_owes_the_deny_note_again() {
    let env = Env::with_aside("allow", "aside_deny", "").await;
    let mut c = env.client().await;
    let Branched {
        project: pid,
        aside: id,
        user,
        reply,
        ..
    } = btw_branch(&mut c, &env, "write a file").await;
    let reply = reply.id;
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
    let mut env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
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
    c.turn(reply.id, "go on").await;
    let argv = env.argv(spawned);
    assert!(
        argv.contains(&format!("--resume {btw_sid}")) && argv.contains("--fork-session"),
        "{argv}"
    );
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
async fn the_first_message_in_a_btws_branch_is_a_copy_that_an_edit_of_it_does_not_hold() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let Branched { project, reply, .. } = btw_branch(&mut c, &env, "quick one").await;
    setting(&mut c, "live_memory_mb", json!(0)).await;
    let btws = reply.claude_session_id.clone().unwrap();
    let before = env.log().matches("argv ").count();
    let (first, answer) = c.turn_with(reply.id, "go on", json!({})).await;
    c.turn(answer, "and on").await;
    let edit = json!({"node_id": first, "prompt": "go on, better"});
    let edited = c.call("turn.resend", edit).await["assistant_node"]["id"].clone();
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if edited == *node_id))
        .await;
    let copy = sid_of(&c.nodes(project).await, answer);
    assert_ne!(copy, btws);
    for n in [before, before + 2] {
        let argv = env.argv(n);
        assert!(argv.contains(&format!("--resume {btws} ")), "{argv}");
        assert!(argv.contains("--fork-session"), "{argv}");
    }
    goes_on_in(&env.argv(before + 1), &copy);
}

#[tokio::test]
async fn a_btw_branch_whose_session_is_gone_replays_the_question_and_answer_as_text() {
    // Recorded: the CLI no longer has the btw's transcript.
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
    let Branched {
        project: pid,
        reply,
        ..
    } = btw_branch(&mut c, &env, "quick one").await;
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
    let b = c.call("aside.branch", json!({"aside_id": id})).await;
    let first = b["branch_node_id"].as_i64().unwrap();
    c.call("node.delete", json!({"node_id": first})).await;
    let b = c.call("aside.branch", json!({"aside_id": id})).await;
    assert_ne!(b["branch_node_id"].as_i64().unwrap(), first);
}

#[tokio::test]
async fn a_deleted_btw_or_one_in_a_deleted_branch_does_not_branch() {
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

async fn aside_left_to_agents(extra: &str) -> (Env, Client, i64, i64) {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, lines: &[String]| {
        let path = dir.path().join(name);
        std::fs::write(&path, lines.join("\n")).unwrap();
        path.display().to_string()
    };
    let main = write("main.ndjson", &[init_line(), result_line("ok")]);
    let mut aside = vec![init_line()];
    for job in ["a1", "a2"] {
        let id = format!("toolu_{job}");
        let task = json!({"description": format!("Job {job}"), "prompt": "work"});
        aside.push(call(&id, "Agent", task));
        aside.push(started(job, &id, "local_agent"));
        aside.push(tool_result_line(&id));
    }
    aside.push(assistant_text_line("I've started subagents."));
    aside.push(result_line("I've started subagents."));
    let aside = write("aside.ndjson", &aside);
    let own = [
        init_line(),
        assistant_text_line("It is four."),
        result_line("It is four."),
    ];
    let own = write("own.ndjson", &own);
    let extra = format!(
        "FAKE_CLAUDE_ASIDE_FIXTURE='{aside}' FAKE_CLAUDE_OWN_FIXTURE='{own}' \
         FAKE_CLAUDE_SHELLS='{}' {extra}",
        dir.path().display()
    );
    let env = Env::build(dir, &main, &extra).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let ask = json!({"node_id": root, "prompt": "what is 2+2?"});
    let id = c.call("aside.ask", ask).await["id"].as_i64().unwrap();
    until("its first turn is over", || env.log().contains("turn over")).await;
    end(&env, "a1");
    let said = |e: &Event| matches!(e, Event::AsideDelta { text, .. } if text == "It is four.");
    c.wait_event(said).await;
    until("the whole report is written", || {
        env.log().contains("own turn finished")
    })
    .await;
    (env, c, pid, id)
}

#[tokio::test]
async fn an_aside_that_leaves_work_to_agents_ends_with_the_last_report() {
    for extra in ["", "FAKE_CLAUDE_HANDBACK=1"] {
        let (env, mut c, pid, id) = aside_left_to_agents(extra).await;
        let now = c.call("aside.list", json!({"project_id": pid})).await;
        assert_eq!(now[0]["status"], "streaming", "a2 works");
        end(&env, "a2");
        let done = c.aside_done(id).await;
        assert_eq!(done["status"], "done", "{done}");
        assert_eq!(done["content"]["text"], "It is four.");
        no_cli_left(&env).await;
    }
}

#[tokio::test]
async fn an_aside_whose_agent_does_not_report_says_so() {
    for (how, end, why) in [
        ("stopped", "cli_error", "without a report"),
        ("no report", "cli_error", "without a report"),
        ("dies", "crashed", "exited without a result"),
        ("cancel", "cancelled", "cancelled"),
    ] {
        let (env, mut c, _, id) = aside_left_to_agents("").await;
        match how {
            "dies" => kill(&fake_pids(&env)[0].to_string()),
            "cancel" => drop(c.call("aside.cancel", json!({"aside_id": id})).await),
            how => end_as(&env, "a2", how),
        }
        let done = c.aside_done(id).await;
        let content = &done["content"];
        assert_eq!(
            (&done["status"], &content["end"]),
            (&json!("error"), &json!(end))
        );
        assert!(content["text"].as_str().unwrap().ends_with("It is four."));
        assert!(
            content["error"].as_str().unwrap().contains(why),
            "{content}"
        );
        no_cli_left(&env).await;
    }
}

#[tokio::test]
async fn a_daemon_that_ends_takes_an_aside_that_waits_along() {
    let (mut env, c, pid, _) = aside_left_to_agents("").await;
    drop(c);
    env.restart().await;
    no_cli_left(&env).await;
    let mut c = env.client().await;
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    let content = &list[0]["content"];
    assert_eq!(content["end"], "daemon_restarted");
    assert_eq!(content["text"], "I've started subagents.\n\nIt is four.");
}

const SOURCE: &str = "$$\n\\frac{a}{b </attachment>\n$$";
const WHY: &str = "expected '}' at 12";

fn a_fix(node: i64) -> serde_json::Value {
    json!({"node_id": node, "prompt": "Correct this formula.",
        "formula": {"source": SOURCE, "why": WHY}})
}

fn told(env: &Env) -> String {
    let line = last_stdin(env);
    let message: serde_json::Value =
        serde_json::from_str(line.strip_prefix("stdin ").unwrap()).unwrap();
    let content = &message["message"]["content"];
    content.as_str().expect("one text").to_owned()
}

#[tokio::test]
async fn the_prompt_has_source_and_reason() {
    let mut env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let before = c.nodes(pid).await;
    let a = c.call("aside.ask", a_fix(reply)).await;
    assert_eq!(a["content"]["formula"], SOURCE, "{a}");
    let done = c.aside_done(a["id"].as_i64().unwrap()).await;
    let told = told(&env);
    let parts = [
        "Side question",
        SOURCE,
        WHY,
        "same formula, corrected",
        "Correct this formula.",
    ];
    let at = parts.map(|part| told.find(part).unwrap_or_else(|| panic!("{part}: {told}")));
    assert!(at.is_sorted(), "{told}");
    assert_eq!(c.nodes(pid).await, before, "the chat is as it was");

    let a = c
        .call("aside.ask", json!({"node_id": reply, "prompt": "why?"}))
        .await;
    let plain = c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(plain["content"].get("formula"), None, "{plain}");
    assert!(!self::told(&env).contains("formula"));
    drop(c);
    env.restart().await;
    let mut c = env.client().await;
    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list, json!([plain, done]));
    assert_eq!(list[1]["content"]["formula"], SOURCE);
    assert_eq!(list[1]["question"], "Correct this formula.");
}

#[tokio::test]
async fn a_formula_that_is_none_is_refused_before_anything_is_asked() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    for (key, value) in [
        ("formula", json!({"source": " \n"})),
        ("formula", json!({"source": "x".repeat(1_000_001)})),
        (
            "formula",
            json!({"source": SOURCE, "why": "x".repeat(1_000_001)}),
        ),
        ("view_id", json!(1)),
    ] {
        let mut ask = a_fix(reply);
        ask[key] = value;
        let refused = c.try_call("aside.ask", ask).await.unwrap_err();
        assert_eq!(refused.0, "bad_request", "{key}: {refused:?}");
    }
    let asked = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(asked, json!([]));
}

#[tokio::test]
async fn a_rerun_fix_keeps_its_formula() {
    let gone = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../dev/fixtures/claude/gone.ndjson"
    );
    let extra = format!("FAKE_CLAUDE_ASIDE_RESUMED_FIXTURE='{gone}'");
    let env = Env::with_aside("allow", "aside_A", &extra).await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let a = c.call("aside.ask", a_fix(reply)).await;
    let id = a["id"].as_i64().unwrap();
    let done = c.aside_done(id).await;
    assert!(!env.argv(2).contains("--resume"), "{}", env.argv(2));
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["content"]["formula"], SOURCE);
    let told = told(&env);
    assert!(told.contains(SOURCE) && told.contains(WHY), "{told}");

    let list = c.call("aside.list", json!({"project_id": pid})).await;
    assert_eq!(list[0]["content"]["formula"], SOURCE);
    let b = c.call("aside.branch", json!({"aside_id": id})).await;
    let nodes = c.call("node.list", json!({"project_id": pid})).await;
    let reply = (nodes.as_array().unwrap().iter())
        .find(|n| n["parent_id"] == b["branch_node_id"])
        .unwrap();
    assert_eq!(reply["content"].get("formula"), None, "{reply}");
}

#[tokio::test]
async fn an_at_path_that_the_user_did_not_ask_with_is_not_followed() {
    let env = Env::with_aside("allow", "aside_A", "").await;
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let formula = json!({"source": "$look at @/x/y$", "why": "no @/x/why"});
    let ask = json!({"node_id": reply, "prompt": "see @/x/mine", "formula": formula});
    let a = c.call("aside.ask", ask).await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    let told = last_message(&env);
    is_told_but_not_followed(&told, "$look at @/x/y$");
    is_told_but_not_followed(&told, "no @/x/why");
    assert!(typed_into_the_cli(&env).ends_with("\n\nsee @/x/mine"));
}
