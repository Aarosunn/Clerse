//! The Plan card's data (ADR 0010): from the CLI's task calls, never from its own task files.

use crate::App;
use crate::data::store::{DbResult, Step};
use crate::drivers::event::PlanStep;
use crate::execution::history::other_agents_last;
use crate::features::views;
use clerse_protocol::{
    AccountId, Event, Node, NodeId, NodeStatus, PlanTask, ProjectId, TaskStatus, ToolCall,
};
use serde_json::{Value, json};
use std::collections::HashSet;

/// In the user message, not the system prompt: the cached prefix stays the chat's (ADR 0007).
pub(crate) const BTW_HINT: &str = "\n\n[This chat's task list is shared with you. If the user says \
tasks are done or changed, use TaskUpdate to set their status. Never create or delete tasks.]";

const NOTE_HEAD: &str = "While you worked, the user changed your task list from a side question \
(the shared task list already has these changes):";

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

pub(crate) fn on_result(app: &App, project_id: ProjectId, node: NodeId, tool: &ToolCall) {
    if !matches!(tool.name.as_str(), "TaskCreate" | "TaskUpdate") {
        return;
    }
    save(app, project_id, node, |tasks, _| apply(tasks, tool));
}

pub(crate) fn replace(app: &App, project_id: ProjectId, node: NodeId, steps: Vec<PlanStep>) {
    let steps = tasks(steps);
    save(app, project_id, node, |tasks, _| {
        let changed = *tasks != steps;
        *tasks = steps;
        changed
    });
}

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

fn btw_tick(node: NodeId, tool: &ToolCall) -> Option<ToolCall> {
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
            "clerse-daemon: warn: a btw at node {node} ran {} on the chat's task list; only status \
             ticks are applied",
            tool.name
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

pub(crate) fn on_btw_result(
    app: &App,
    project_id: ProjectId,
    node: NodeId,
    forked: Option<NodeId>,
    tool: &ToolCall,
) {
    let Some(status_only) = btw_tick(node, tool) else {
        return;
    };
    let (epoch, mut path) = match line_of(app, node) {
        Ok(line) => line,
        Err(e) => {
            eprintln!(
                "clerse-daemon: a side question's tick has no plan, its line could not be read: {e}"
            );
            return;
        }
    };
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

fn line_of(app: &App, node: NodeId) -> DbResult<(u32, Vec<Step>)> {
    let tip = app.store.line_tip(node)?.unwrap_or(node);
    let epoch = app
        .store
        .get_node(node)?
        .map_or(0, |n| n.content.session_epoch);
    Ok((epoch, app.store.context(tip)?))
}

fn another_went_on(path: &[Step], from: NodeId) -> bool {
    let Some(at) = path.iter().position(|s| s.id == from) else {
        return false;
    };
    other_agents_last(&path[at..], path[at].account_id).is_some()
}

pub(crate) struct PlanNote {
    owner: NodeId,
    lines: String,
}

impl PlanNote {
    pub(crate) fn text(&self) -> String {
        format!("{NOTE_HEAD}\n{}", self.lines)
    }
}

pub(crate) fn return_note(app: &App, note: &PlanNote) {
    if let Err(e) = app.store.return_plan_note(note.owner, &note.lines) {
        eprintln!(
            "clerse-daemon: could not give the plan note back to node {}: {e}",
            note.owner
        );
    }
}

pub(crate) fn take_note(app: &App, note: &PlanNote) {
    if let Err(e) = app.store.take_plan_note(note.owner, &note.lines) {
        eprintln!(
            "clerse-daemon: the plan note of node {} will be told once more: {e}",
            note.owner
        );
    }
}

pub(crate) fn note_owed(app: &App, node: NodeId, account: AccountId) -> Option<PlanNote> {
    match app.store.plan_note(node, account) {
        Ok(n) => n.map(|(owner, lines)| PlanNote { owner, lines }),
        Err(e) => {
            eprintln!("clerse-daemon: could not read the plan note at node {node}: {e}");
            None
        }
    }
}

pub(crate) fn has_plan(app: &App, node: NodeId, account: AccountId) -> bool {
    app.store
        .own_plan_at(node, account)
        .is_ok_and(|p| p.is_some_and(|(tasks, _)| !tasks.is_empty()))
}

pub(crate) fn announce_restored(app: &App, back: &[Node]) {
    let sent = back.iter().filter(|n| n.status != NodeStatus::Draft);
    let goes_on: HashSet<NodeId> = sent.filter_map(|n| n.parent_id).collect();
    let plan_told_at = |node: NodeId| -> DbResult<Option<Vec<PlanTask>>> {
        if goes_on.contains(&node) && !app.store.plan_changed_at(node)? {
            return Ok(None);
        }
        Ok(app.store.plan_at(node)?.map(|(tasks, _)| tasks))
    };
    for n in back {
        let node_id = n.id;
        match plan_told_at(node_id) {
            Ok(Some(tasks)) => app.emit(n.project_id, Event::PlanUpdated { node_id, tasks }),
            Ok(None) => {}
            Err(e) => eprintln!("clerse-daemon: could not read the plan of node {node_id}: {e}"),
        }
    }
}

fn save(
    app: &App,
    project_id: ProjectId,
    node: NodeId,
    f: impl FnOnce(&mut Vec<PlanTask>, &mut Option<String>) -> bool,
) {
    match app.store.update_plan(node, f) {
        Ok(Some(tasks)) => {
            let node_id = node;
            app.emit(project_id, Event::PlanUpdated { node_id, tasks });
            views::announce_plan(app, project_id, node);
        }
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
        use clerse_protocol::{NodeContent, Role};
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
        on_btw_result(&app, project, old, Some(old), &tick);
        assert_eq!(status(same), TaskStatus::Completed);
        assert_eq!(status(old), TaskStatus::Pending);

        let new = turn(Some(same), codex);
        plan(new, "of Codex");
        plan(same, "of Claude again");
        on_btw_result(&app, project, new, Some(same), &tick);
        assert_eq!(status(new), TaskStatus::Pending);
        assert_eq!(status(same), TaskStatus::Completed);
        assert!(note_owed(&app, new, codex).is_none());
        assert!(note_owed(&app, same, codex).is_none());
        assert!(has_plan(&app, same, 1) && !has_plan(&app, same, codex));
        assert!(note_owed(&app, same, 1).is_some());
    }

    #[test]
    fn a_tick_of_a_btw_from_before_a_clear_stays_there() {
        use clerse_protocol::{NodeContent, Role};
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
        let t = btw_tick(
            7,
            &upd(json!({"taskId": "1", "status": "completed", "subject": "x"})),
        );
        assert_eq!(
            t.unwrap().input,
            json!({"taskId": "1", "status": "completed"})
        );
        assert!(btw_tick(7, &upd(json!({"taskId": "1", "status": "deleted"}))).is_none());
        assert!(btw_tick(7, &upd(json!({"taskId": "1", "subject": "renamed"}))).is_none());
        let create = call(
            "TaskCreate",
            json!({"subject": "new"}),
            "Task #4 created successfully: new",
        );
        assert!(btw_tick(7, &create).is_none());
        assert!(btw_tick(7, &call("Read", json!({}), "x")).is_none());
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

    #[test]
    fn what_a_btw_may_not_do_to_the_plan_is_logged_without_its_words() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("p.db")).unwrap();
        let app = App::for_test(store);
        for (tool, input) in [
            ("TaskCreate", json!({"subject": "Quittenbaum"})),
            (
                "TaskUpdate",
                json!({"taskId": "1", "subject": "Quittenbaum"}),
            ),
        ] {
            crate::log::take_said();
            on_btw_result(&app, 1, 7, None, &call(tool, input, "ok"));
            let line = format!(
                "clerse-daemon: warn: a btw at node 7 ran {tool} on the chat's task list; only \
                 status ticks are applied"
            );
            assert_eq!(crate::log::take_said(), [line]);
        }
    }

    #[test]
    fn a_tick_whose_line_cannot_be_read_is_left_out_and_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::data::store::Store::open(&dir.path().join("p.db")).unwrap();
        let project = store.add_project("/p/demo", "demo").unwrap().id;
        let app = App::for_test(store);
        app.store.hide_table("nodes", true);
        let tick = call(
            "TaskUpdate",
            json!({"taskId": "1", "status": "completed"}),
            "ok",
        );
        crate::log::take_said();
        on_btw_result(&app, project, 7, None, &tick);
        let said = crate::log::take_said();
        let [line] = &said[..] else {
            panic!("{said:?}")
        };
        assert!(line.contains("its line could not be read"), "{line}");
    }
}
