//! The chat's task list: the plan built from the CLI's Task tools (ADR 0010).

use crate::harness::{Env, last_stdin};
use clerse_protocol::Event;
use serde_json::json;

fn all_completed(tasks: &[clerse_protocol::PlanTask]) -> bool {
    tasks.len() == 3
        && tasks
            .iter()
            .all(|t| t.status == clerse_protocol::TaskStatus::Completed)
}

#[tokio::test]
async fn a_turn_builds_its_branch_plan_from_the_recorded_task_tools() {
    // Recorded `plan_tasks.ndjson`: ToolSearch, 3x TaskCreate, then TaskUpdates to completed.
    let mut env = Env::new("plan_tasks").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    assert_eq!(
        c.call("plan.get", json!({"node_id": root})).await,
        json!([])
    );
    let started = c
        .call("turn.send", json!({"node_id": root, "prompt": "plan it"}))
        .await;
    let a1 = started["assistant_node"]["id"].as_i64().unwrap();
    c.wait_event(
        |e| matches!(e, Event::PlanUpdated { node_id, tasks } if *node_id == a1 && all_completed(tasks)),
    )
    .await;
    c.wait_event(|e| matches!(e, Event::Result { node_id, .. } if *node_id == a1))
        .await;
    let plan = c.call("plan.get", json!({"node_id": a1})).await;
    assert_eq!(plan[0]["id"], "1");
    assert_eq!(
        plan[0]["subject"],
        "Choose file name for hello-world script"
    );
    assert_eq!(plan[0]["active_form"], "Choosing file name");
    assert_eq!(plan[2]["id"], "3");
    assert_eq!(plan.as_array().unwrap().len(), 3);
    // Each point of a branch has the plan as it stood there: the user node above is still empty,
    // a draft below inherits it.
    let user = started["user_node"]["id"].as_i64().unwrap();
    assert_eq!(
        c.call("plan.get", json!({"node_id": user})).await,
        json!([])
    );
    let draft = c
        .call("branch.create", json!({"project_id": pid, "parent_id": a1}))
        .await;
    assert_eq!(
        c.call("plan.get", json!({"node_id": draft["id"]})).await,
        plan
    );
    let missing = c.try_call("plan.get", json!({"node_id": 9999})).await;
    assert_eq!(missing.unwrap_err().0, "not_found");
    // Stored, not derived from memory.
    env.restart().await;
    let mut c = env.client().await;
    assert_eq!(c.call("plan.get", json!({"node_id": a1})).await, plan);
}

#[tokio::test]
async fn a_btw_ticks_the_shared_plan_and_the_chat_hears_about_it_once() {
    // Recorded: the chat's `plan_tasks` (3 tasks, all completed), then `btw_tasks`: a btw on the
    // chat's task list sets task #3 back to pending ("Updated task #3 status").
    let env = Env::with_aside("plan_tasks", "btw_tasks", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "plan it").await;
    let a = c
        .call(
            "aside.ask",
            json!({"node_id": a1, "prompt": "set task 3 back to pending"}),
        )
        .await;
    // The btw is told the plan is shared and what it may do with it.
    let tasks = c
        .wait_event(|e| matches!(e, Event::PlanUpdated { node_id, .. } if *node_id == a1))
        .await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    assert!(
        last_stdin(&env).contains("TaskUpdate"),
        "{}",
        last_stdin(&env)
    );
    let Event::PlanUpdated { tasks, .. } = tasks else {
        unreachable!()
    };
    use clerse_protocol::TaskStatus::*;
    let statuses: Vec<_> = tasks.iter().map(|t| t.status).collect();
    assert_eq!(statuses, [Completed, Completed, Pending]);
    assert_eq!(
        c.call("plan.get", json!({"node_id": a1})).await[2]["status"],
        "pending"
    );
    // The chat's next turn carries one note (an attachment, so the user sees it too)...
    let (u2, a2) = c.turn_with(a1, "go on", json!({})).await;
    let stdin = last_stdin(&env);
    assert!(
        stdin.contains("Task #3") && stdin.contains("pending") && stdin.contains("side question"),
        "{stdin}"
    );
    let user = c.nodes(pid).await.into_iter().find(|n| n.id == u2).unwrap();
    assert_eq!(user.content.attachments.len(), 1, "{:?}", user.content);
    // ...and only that one.
    c.turn(a2, "and again").await;
    assert!(
        !last_stdin(&env).contains("side question"),
        "{}",
        last_stdin(&env)
    );
}

#[tokio::test]
async fn a_turn_that_cannot_start_gives_the_plan_note_back() {
    let env = Env::with_aside("plan_tasks", "btw_tasks", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "plan it").await;
    let a = c
        .call(
            "aside.ask",
            json!({"node_id": a1, "prompt": "set task 3 back to pending"}),
        )
        .await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    let bin = |v: &str| json!({"scope": "global", "key": "claude_bin", "value": v});
    c.call("settings.set", bin("/no/such/claude")).await;
    let failed = c
        .call("turn.send", json!({"node_id": a1, "prompt": "go on"}))
        .await;
    c.wait_event(|e| matches!(e, Event::Error { .. })).await;
    c.call("settings.set", bin("")).await;

    // The failed message no longer has the note; the next one from its reply carries it, once.
    let notes = |nodes: Vec<clerse_protocol::Node>, id: i64| {
        let user = nodes.into_iter().find(|n| n.id == id).unwrap();
        user.content.attachments.len()
    };
    let u2 = failed["user_node"]["id"].as_i64().unwrap();
    let a2 = failed["assistant_node"]["id"].as_i64().unwrap();
    assert_eq!(notes(c.nodes(pid).await, u2), 0);
    let (u3, a3) = c.turn_with(a2, "again", json!({})).await;
    let stdin = last_stdin(&env);
    assert!(
        stdin.contains("Task #3") && stdin.contains("side question"),
        "{stdin}"
    );
    assert_eq!(notes(c.nodes(pid).await, u3), 1);
    let (u4, _) = c.turn_with(a3, "and again", json!({})).await;
    assert_eq!(notes(c.nodes(pid).await, u4), 0);
}

#[tokio::test]
async fn a_btw_asked_at_an_older_reply_ticks_the_plan_at_the_chat_tip() {
    // review-p2: the CLI task list is per chat, so a btw asked at reply 1 changes what the tip's
    // Plan card shows, and the next turn from the tip hears about it.
    let env = Env::with_aside("plan_tasks", "btw_tasks", "").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "plan it").await;
    let a2 = c.turn(a1, "plan again").await; // its own plan row (the replay re-creates the tasks)
    let a = c
        .call(
            "aside.ask",
            json!({"node_id": a1, "prompt": "set task 3 back to pending"}),
        )
        .await;
    c.wait_event(|e| matches!(e, Event::PlanUpdated { node_id, .. } if *node_id == a2))
        .await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(
        c.call("plan.get", json!({"node_id": a2})).await[2]["status"],
        "pending"
    );
    let (u3, _) = c.turn_with(a2, "go on", json!({})).await;
    assert!(
        last_stdin(&env).contains("side question"),
        "{}",
        last_stdin(&env)
    );
    let user = c.nodes(pid).await.into_iter().find(|n| n.id == u3).unwrap();
    assert_eq!(user.content.attachments.len(), 1, "{:?}", user.content);
}

#[tokio::test]
async fn a_btw_ticks_the_plan_of_its_own_branch_not_a_newer_sibling() {
    // review-p4: reply 2 is the main line's tip; a branch from reply 1 has the newer reply 3. A
    // btw asked at reply 2 ticks reply 2's plan (each branch its own plan, spec 10), not
    // the chat-wide newest reply.
    let env = Env::with_aside("plan_tasks", "btw_tasks", "").await;
    let mut c = env.client().await;
    let (_pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "plan it").await;
    let a2 = c.turn(a1, "plan again").await;
    let a3 = c.turn(a1, "a branch").await;
    assert!(a3 > a2);
    c.events.clear();
    let a = c
        .call(
            "aside.ask",
            json!({"node_id": a2, "prompt": "set task 3 back to pending"}),
        )
        .await;
    let ev = c
        .wait_event(|e| matches!(e, Event::PlanUpdated { .. }))
        .await;
    assert!(
        matches!(ev, Event::PlanUpdated { node_id, .. } if node_id == a2),
        "{ev:?}"
    );
    c.aside_done(a["id"].as_i64().unwrap()).await;
    assert_eq!(
        c.call("plan.get", json!({"node_id": a2})).await[2]["status"],
        "pending"
    );
    assert_eq!(
        c.call("plan.get", json!({"node_id": a3})).await[2]["status"],
        "completed"
    );
}

/// REV5 I5: `/clear` in the chat makes a chat of its own of each branch. Its task list stays
/// (`a_branch_cut_loose_by_clear_keeps_its_process_and_task_list`), so the plan made of it does too.
#[tokio::test]
async fn rev5_a_branch_cut_loose_by_clear_keeps_the_plan_it_had() {
    let env = Env::new("plan_tasks").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let a1 = c.turn(root, "plan it").await;
    let at_a1 = json!({"project_id": pid, "parent_id": a1});
    let branch = c.call("branch.create", at_a1).await["id"].as_i64().unwrap();
    c.turn(branch, "aside").await;
    let plan = c.call("plan.get", json!({"node_id": branch})).await;
    assert_eq!(plan.as_array().unwrap().len(), 3);

    c.call("chat.clear", json!({"node_id": root})).await;
    assert_eq!(c.call("plan.get", json!({"node_id": branch})).await, plan);
}
