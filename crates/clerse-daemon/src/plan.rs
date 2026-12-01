//! The Plan card's data (ADR 0010, V010-SPEC section 10): built from Claude's `TaskCreate` /
//! `TaskUpdate` calls in the stream, applied once the tool's result says it worked. The daemon
//! never reads the CLI's own task files. Subagent calls never get here (`parse_line` drops lines
//! with a `parent_tool_use_id`).

use crate::App;
use clerse_protocol::{Event, NodeId, PlanTask, ProjectId, TaskStatus, ToolCall};
use serde_json::Value;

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
    match app.store.update_plan(node, |tasks, _| apply(tasks, tool)) {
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
