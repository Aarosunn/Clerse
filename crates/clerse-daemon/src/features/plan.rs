//! The Plan card's data (ADR 0010): built from Claude's `TaskCreate` /
//! `TaskUpdate` calls in the stream, applied once the tool's result says it worked. The daemon
//! never reads the CLI's own task files. Subagent calls never get here (`parse_line` drops lines
//! with a `parent_tool_use_id`). A CLI that tells its whole list each time: [`replace`].

use crate::App;
use crate::data::store::Step;
use crate::drivers::event::PlanStep;
use crate::execution::history::other_agents_last;
use clerse_protocol::{AccountId, Event, NodeId, PlanTask, ProjectId, TaskStatus, ToolCall};
use serde_json::{Value, json};

/// Added to a btw's question when its chat has a plan (the old `PLAN_HINT`, new tool shape).
/// In the user message, not the system prompt: the cached prefix stays the chat's.
pub(crate) const BTW_HINT: &str = "\n\n[This chat's task list is shared with you. If the user says \
tasks are done or changed, use TaskUpdate to set their status. Never create or delete tasks.]";

/// Header of the note the chat's next turn carries after a btw changed its plan.
const NOTE_HEAD: &str = "While you worked, the user changed your task list from a side question \
(the shared task list already has these changes):";

/// Applies one finished Task tool call to `tasks`; true when something changed.
/// Recorded results (`plan_tasks.ndjson`): "Task #1 created successfully: <subject>",
/// "Updated task #1 status"; a failed update says "Task not found" (not `is_error`).
pub(crate) fn apply(tasks: &mut Vec<PlanTask>, tool: &ToolCall) -> bool {
    let (Some(result), false) = (tool.result.as_deref(), tool.is_error) else {
        return false;
    };
    let input = &tool.input;
    let text = |k: &str| input[k].as_str().map(str::to_owned);
    match tool.name.as_str() {
        "TaskCreate" => {
            let Some(id) = result
                .strip_prefix("Task #")
                .and_then(|r| r.split_once(' '))
                .map(|(id, _)| id.to_owned())
                .filter(|_| result.contains(" created successfully"))
            else {
                return false;
            };
            let task = PlanTask {
                id,
                subject: text("subject").unwrap_or_default(),
                description: text("description").unwrap_or_default(),
                active_form: text("activeForm"),
                status: TaskStatus::Pending,
            };
            match tasks.iter_mut().find(|t| t.id == task.id) {
                Some(t) => *t = task,
                None => tasks.push(task),
            }
            true
        }
        "TaskUpdate" if result.starts_with("Updated task #") => {
            let id = match &input["taskId"] {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let Some(i) = tasks.iter().position(|t| t.id == id) else {
                return false;
            };
            if input["status"] == "deleted" {
                tasks.remove(i);
                return true;
            }
            let t = &mut tasks[i];
            if let Ok(s) = serde_json::from_value::<TaskStatus>(input["status"].clone())
                && s != TaskStatus::Unknown
            {
                t.status = s;
            }
            if let Some(s) = text("subject") {
                t.subject = s;
            }
            if let Some(d) = text("description") {
                t.description = d;
            }
            if let Some(a) = text("activeForm") {
                t.active_form = Some(a);
            }
            true
        }
        _ => false,
    }
}

/// A Task tool of `node`'s turn finished: update the plan stored at `node` and tell clients.
pub(crate) fn on_result(app: &App, project_id: ProjectId, node: NodeId, tool: &ToolCall) {
    if !matches!(tool.name.as_str(), "TaskCreate" | "TaskUpdate") {
        return;
    }
    save(app, project_id, node, |tasks, _| apply(tasks, tool));
}

/// A CLI told its list of steps in `node`'s turn: that is the plan now. A step has no id of the
/// CLI's own, so it is known by its place. Only Codex, and no real one has sent a list yet:
/// gpt-6-luna and gpt-6.1-terra say they have no plan tool. Tested with hand-written data.
pub(crate) fn replace(app: &App, project_id: ProjectId, node: NodeId, steps: Vec<PlanStep>) {
    let steps = tasks(steps);
    save(app, project_id, node, |tasks, _| {
        let changed = *tasks != steps;
        *tasks = steps;
        changed
    });
}

/// A CLI's steps as a plan has them.
pub(crate) fn tasks(steps: Vec<PlanStep>) -> Vec<PlanTask> {
    let task = |(n, step): (u32, PlanStep)| PlanTask {
        id: n.to_string(),
        subject: step.text,
        description: String::new(),
        active_form: None,
        status: step.status,
    };
    (1..).zip(steps).map(task).collect()
}

/// The part of a btw's finished tool call the daemon applies to the plan: a `TaskUpdate`'s
/// status, nothing else. A create, delete or rename the CLI already ran on the
/// shared list is not mirrored, only logged (docs/status/UNSETTLED.md: no bridge can stop it).
fn btw_tick(tool: &ToolCall) -> Option<ToolCall> {
    let ignored = match tool.name.as_str() {
        "TaskCreate" => true,
        "TaskUpdate" => {
            tool.input["status"] == "deleted"
                || ["subject", "description", "activeForm"]
                    .iter()
                    .any(|k| tool.input.get(k).is_some())
        }
        _ => false,
    };
    if ignored && tool.result.is_some() && !tool.is_error {
        eprintln!(
            "clerse-daemon: warn: a btw ran {} {} on the chat's task list; only status ticks are applied",
            tool.name, tool.input
        );
    }
    if tool.name != "TaskUpdate" || tool.input["status"] == "deleted" {
        return None;
    }
    tool.input.get("status")?;
    Some(ToolCall {
        input: json!({"taskId": tool.input["taskId"], "status": tool.input["status"]}),
        ..tool.clone()
    })
}

/// A btw's tool finished. Its `TaskUpdate` already changed the chat's real (shared, per chat)
/// task list, so its status tick goes to the plan at the tip of the branch it was asked in
/// (newest reply on that line, looked up now: the tip may have moved while the btw ran), and is
/// remembered there for the next turn from it.
/// ponytail: the tip only. Ceiling: a next turn sent from an older reply gets no note.
///
/// `forked`: the reply whose session answers. When another agent went on after it, the tip's plan is
/// that agent's, with tasks of the same numbers: the tick stays at `forked`. After a `/clear` too the
/// tip has another list: the tick goes to the last reply before that.
pub(crate) fn on_btw_result(
    app: &App,
    project_id: ProjectId,
    node: NodeId,
    forked: Option<NodeId>,
    tool: &ToolCall,
) {
    let Some(status_only) = btw_tick(tool) else {
        return;
    };
    let tip = app.store.line_tip(node).ok().flatten().unwrap_or(node);
    let asked = app.store.get_node(node).ok().flatten();
    let epoch = asked.map_or(0, |n| n.content.session_epoch);
    let mut path = app.store.context(tip).unwrap_or_default();
    let last = path.iter().rposition(|s| s.session_epoch == epoch);
    path.truncate(last.map_or(0, |i| i + 1));
    let at = match forked {
        Some(forked) if another_went_on(&path, forked) => forked,
        _ => path.last().map_or(node, |s| s.id),
    };
    save(app, project_id, at, |tasks, note| {
        let before = tasks.clone();
        if !apply(tasks, &status_only) {
            return false;
        }
        for t in tasks.iter().filter(|t| !before.contains(t)) {
            let status = serde_json::to_value(t.status).unwrap_or_default();
            let line = format!(
                "- Task #{} \"{}\" -> {}\n",
                t.id,
                t.subject,
                status.as_str().unwrap_or("?")
            );
            note.get_or_insert_default().push_str(&line);
        }
        true
    });
}

/// A reply after `from` on `path` is by another account than `from`.
fn another_went_on(path: &[Step], from: NodeId) -> bool {
    let Some(at) = path.iter().position(|s| s.id == from) else {
        return false;
    };
    other_agents_last(&path[at..], path[at].account_id).is_some()
}

/// The note on a plan that one turn carries.
pub(crate) struct PlanNote {
    /// The node whose plan it was on.
    owner: NodeId,
    lines: String,
}

impl PlanNote {
    /// What Claude is told.
    pub(crate) fn text(&self) -> String {
        format!("{NOTE_HEAD}\n{}", self.lines)
    }
}

/// Puts back a note whose turn never reached Claude: the next turn carries it.
pub(crate) fn return_note(app: &App, note: &PlanNote) {
    if let Err(e) = app.store.return_plan_note(note.owner, &note.lines) {
        eprintln!(
            "clerse-daemon: could not give the plan note back to node {}: {e}",
            note.owner
        );
    }
}

/// `note` is in a stored message: the next turn does not carry it again.
pub(crate) fn take_note(app: &App, note: &PlanNote) {
    if let Err(e) = app.store.take_plan_note(note.owner, &note.lines) {
        eprintln!(
            "clerse-daemon: the plan note of node {} will be told once more: {e}",
            note.owner
        );
    }
}

/// The note (if any) the next turn from `node`, on `account`, must carry; it is sent once
/// ([`take_note`]). It is about that account's task list: another agent hears the plan with the
/// history.
pub(crate) fn note_owed(app: &App, node: NodeId, account: AccountId) -> Option<PlanNote> {
    match app.store.plan_note(node, account) {
        Ok(n) => n.map(|(owner, lines)| PlanNote { owner, lines }),
        Err(e) => {
            eprintln!("clerse-daemon: could not read the plan note at node {node}: {e}");
            None
        }
    }
}

/// True when `account` has a plan of its own at `node` (a btw then gets [`BTW_HINT`]).
pub(crate) fn has_plan(app: &App, node: NodeId, account: AccountId) -> bool {
    app.store
        .own_plan_at(node, account)
        .is_ok_and(|p| p.is_some_and(|(tasks, _)| !tasks.is_empty()))
}

fn save(
    app: &App,
    project_id: ProjectId,
    node: NodeId,
    f: impl FnOnce(&mut Vec<PlanTask>, &mut Option<String>) -> bool,
) {
    match app.store.update_plan(node, f) {
        Ok(Some(tasks)) => app.emit(
            project_id,
            Event::PlanUpdated {
                node_id: node,
                tasks,
            },
        ),
        Ok(None) => {}
        Err(e) => eprintln!("clerse-daemon: could not save the plan of node {node}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, input: Value, result: &str) -> ToolCall {
        ToolCall {
            name: name.into(),
            input,
            result: Some(result.into()),
            ..Default::default()
        }
    }

    #[test]
    fn a_plan_replaces_the_last_one() {
        use clerse_protocol::{NodeContent, NodeStatus, Role};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("p.db")).unwrap();
        let project = store.add_project("/p/demo", "demo").unwrap().id;
        let node = |parent, role| {
            let (status, content) = (NodeStatus::Done, NodeContent::default());
            let node = store.insert_node(project, parent, role, status, content);
            node.unwrap().id
        };
        let first = node(Some(node(None, Role::User)), Role::Assistant);
        let second = node(Some(node(Some(first), Role::User)), Role::Assistant);
        let app = App::for_test(store);
        let mut events = app.events.subscribe();
        let mut told = || {
            let events = std::iter::from_fn(|| events.try_recv().ok());
            events.count()
        };
        let steps = |steps: &[(&str, TaskStatus)]| {
            let steps = steps.iter().map(|(text, status)| PlanStep {
                text: (*text).into(),
                status: *status,
            });
            steps.collect::<Vec<_>>()
        };
        let plan = |node| {
            let (tasks, _) = app.store.plan_at(node).unwrap().unwrap_or_default();
            let tasks = tasks.into_iter().map(|t| (t.id, t.subject, t.status));
            tasks.collect::<Vec<_>>()
        };
        use TaskStatus::{Completed, InProgress, Pending};
        let old = [("look", InProgress), ("write", Pending), ("test", Pending)];
        replace(&app, project, first, steps(&old));
        assert_eq!(told(), 1);
        let new = [("look", Completed), ("ship", InProgress)];
        replace(&app, project, second, steps(&new));
        assert_eq!(told(), 1);
        let want = [
            ("1".into(), "look".into(), Completed),
            ("2".into(), "ship".into(), InProgress),
        ];
        assert_eq!(plan(second), want);
        assert_eq!(plan(first).len(), 3, "an older reply keeps its own");
        replace(&app, project, second, steps(&new));
        assert_eq!(told(), 0, "nothing new");
        replace(&app, project, second, vec![]);
        assert_eq!((told(), plan(second).len()), (1, 0));
        assert!(!has_plan(&app, second, 1) && has_plan(&app, first, 1));
    }

    /// Claude answers a side question from its own session while Codex has gone on in the chat: the
    /// tick is of Claude's task 1, not of Codex's.
    #[tokio::test]
    async fn a_tick_of_the_old_agent_stays_off_the_new_ones_plan() {
        use clerse_protocol::{Driver, NodeContent, NodeStatus, Role};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("p.db")).unwrap();
        let app = App::for_test(store);
        let codex = "Codex".to_owned();
        let codex = crate::features::accounts::add(&app, Driver::Codex, codex, None, None);
        let codex = codex.unwrap().id;
        let project = app.store.add_project("/p/demo", "demo").unwrap().id;
        let turn = |after, account| {
            let mut last = after;
            for role in [Role::User, Role::Assistant] {
                let (done, content) = (NodeStatus::Done, NodeContent::default());
                let n =
                    (app.store).insert_node_as(Some(account), project, last, role, done, content);
                last = Some(n.unwrap().id);
            }
            last.unwrap()
        };
        let plan = |node, text: &str| {
            let step = PlanStep {
                text: text.into(),
                status: TaskStatus::Pending,
            };
            replace(&app, project, node, vec![step]);
        };
        let status = |node| app.store.plan_at(node).unwrap().unwrap().0[0].status;
        let tick = call(
            "TaskUpdate",
            json!({"taskId": "1", "status": "completed"}),
            "Updated task #1 status",
        );
        let (old, same) = {
            let first = turn(None, 1);
            plan(first, "of Claude");
            (first, turn(Some(first), 1))
        };
        // Nobody else went on: the plan at the tip.
        on_btw_result(&app, project, old, Some(old), &tick);
        assert_eq!(status(same), TaskStatus::Completed);
        assert_eq!(status(old), TaskStatus::Pending);

        let new = turn(Some(same), codex);
        plan(new, "of Codex");
        plan(same, "of Claude again");
        on_btw_result(&app, project, new, Some(same), &tick);
        assert_eq!(status(new), TaskStatus::Pending);
        assert_eq!(status(same), TaskStatus::Completed);
        // The note is for Claude, and the hint for a side question too.
        assert!(note_owed(&app, new, codex).is_none());
        assert!(note_owed(&app, same, codex).is_none());
        assert!(has_plan(&app, same, 1) && !has_plan(&app, same, codex));
        assert!(note_owed(&app, same, 1).is_some());
    }

    /// The task list of the chat after the clear is another one, with a task 1 of its own.
    #[test]
    fn a_tick_of_a_btw_from_before_a_clear_stays_there() {
        use clerse_protocol::{NodeContent, NodeStatus, Role};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("p.db")).unwrap();
        let app = App::for_test(store);
        let project = app.store.add_project("/p/demo", "demo").unwrap().id;
        let turn = |mut last, session_epoch| {
            for role in [Role::User, Role::Assistant] {
                let content = NodeContent {
                    session_epoch,
                    ..Default::default()
                };
                let n = app
                    .store
                    .insert_node(project, last, role, NodeStatus::Done, content);
                last = Some(n.unwrap().id);
            }
            last.unwrap()
        };
        let plan = |node, text: &str| {
            let step = PlanStep {
                text: text.into(),
                status: TaskStatus::Pending,
            };
            replace(&app, project, node, vec![step]);
        };
        let status = |node| app.store.plan_at(node).unwrap().unwrap().0[0].status;
        let first = turn(None, 0);
        plan(first, "old");
        let last = turn(Some(first), 0);
        crate::features::clear::clear_window(&app, last).unwrap();
        let new = turn(Some(last), 1);
        plan(new, "new");

        let tick = call(
            "TaskUpdate",
            json!({"taskId": "1", "status": "completed"}),
            "Updated task #1 status",
        );
        for forked in [Some(first), None] {
            on_btw_result(&app, project, first, forked, &tick);
            assert_eq!(status(new), TaskStatus::Pending);
            assert!(note_owed(&app, new, 1).is_none());
        }
        assert_eq!(status(last), TaskStatus::Completed);
        assert!(
            note_owed(&app, last, 1).is_some(),
            "for a branch from there"
        );
    }

    #[test]
    fn a_btw_only_ticks_statuses() {
        let upd = |input: Value| call("TaskUpdate", input, "Updated task #1 status");
        let t = btw_tick(&upd(
            json!({"taskId": "1", "status": "completed", "subject": "x"}),
        ));
        assert_eq!(
            t.unwrap().input,
            json!({"taskId": "1", "status": "completed"})
        );
        assert!(btw_tick(&upd(json!({"taskId": "1", "status": "deleted"}))).is_none());
        assert!(btw_tick(&upd(json!({"taskId": "1", "subject": "renamed"}))).is_none());
        let create = call(
            "TaskCreate",
            json!({"subject": "new"}),
            "Task #4 created successfully: new",
        );
        assert!(btw_tick(&create).is_none());
        assert!(btw_tick(&call("Read", json!({}), "x")).is_none());
    }

    #[test]
    fn creates_updates_deletes_and_ignores_failures() {
        let mut p = vec![];
        let create = |s: &str| json!({"subject": s, "description": "d", "activeForm": "Doing"});
        assert!(apply(
            &mut p,
            &call("TaskCreate", create("a"), "Task #1 created successfully: a")
        ));
        assert!(apply(
            &mut p,
            &call("TaskCreate", create("b"), "Task #2 created successfully: b")
        ));
        assert_eq!((p[0].id.as_str(), p[0].status), ("1", TaskStatus::Pending));
        let upd = |id: Value, st: &str| json!({"taskId": id, "status": st});
        assert!(apply(
            &mut p,
            &call(
                "TaskUpdate",
                upd(json!("1"), "in_progress"),
                "Updated task #1 status"
            )
        ));
        assert_eq!(p[0].status, TaskStatus::InProgress);
        // A failed update (recorded: "Task not found", not is_error) and an error change nothing.
        assert!(!apply(
            &mut p,
            &call("TaskUpdate", upd(json!("1"), "completed"), "Task not found")
        ));
        let mut err = call(
            "TaskUpdate",
            upd(json!("1"), "completed"),
            "Updated task #1 status",
        );
        err.is_error = true;
        assert!(!apply(&mut p, &err));
        // Unknown status: the task stays as it was; a numeric id works; deleted removes it.
        apply(
            &mut p,
            &call(
                "TaskUpdate",
                upd(json!(2), "someday"),
                "Updated task #2 status",
            ),
        );
        assert_eq!(p[1].status, TaskStatus::Pending);
        assert!(apply(
            &mut p,
            &call(
                "TaskUpdate",
                upd(json!(2), "deleted"),
                "Updated task #2 deleted"
            )
        ));
        assert_eq!(p.len(), 1);
        // Unknown task, still unanswered call: nothing.
        assert!(!apply(
            &mut p,
            &call(
                "TaskUpdate",
                upd(json!("9"), "completed"),
                "Updated task #9 status"
            )
        ));
        let mut open = call("TaskCreate", create("c"), "");
        open.result = None;
        assert!(!apply(&mut p, &open));
    }
}
