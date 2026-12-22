//! Which tool uses of a reply one diff shows. The daemon (what a linked View sends) and the client
//! (what it draws) must agree on it, so it lives here. Pure.

use crate::{NodeContent, PermissionOutcome, ToolCall, ToolKind, ToolStop};

/// A tool that keeps the task list: it draws no line of its own, so it stands between nothing.
pub fn is_task_tool(name: &str) -> bool {
    matches!(name, "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet")
}

/// The one file `t` edits; `None` for any other tool, and for an edit of several files.
fn edited(t: &ToolCall) -> Option<&str> {
    match &t.files[..] {
        _ if t.kind != ToolKind::Edit => None,
        [] => t.input["file_path"].as_str(),
        [one] => Some(&one.path),
        _ => None,
    }
}

impl ToolCall {
    /// It ran and did what it says: it ended, without an error, and nobody refused it.
    pub fn applied(&self) -> bool {
        let outcome = self.permission.as_ref().map(|p| p.outcome);
        let refused = matches!(
            outcome,
            Some(
                PermissionOutcome::Denied
                    | PermissionOutcome::Deferred
                    | PermissionOutcome::TimedOut
            )
        );
        self.result.is_some() && !self.is_error && !refused
    }

    /// How far it had come when a Stop or the end of its CLI ended it. `None`: it ended by itself,
    /// or still may. `reply_over`: its reply is not being written any more.
    pub fn stop(&self, reply_over: bool) -> Option<ToolStop> {
        let unfinished = reply_over && self.result.is_none();
        match self.permission.as_ref().map(|p| p.outcome) {
            // The request it waited on went with its turn. What the CLI then gives as its result is
            // an error like any other.
            Some(PermissionOutcome::Cancelled) if unfinished || self.is_error => {
                Some(ToolStop::BeforeRun)
            }
            _ if !unfinished => self.stopped,
            Some(PermissionOutcome::Allowed) => Some(ToolStop::DuringRun),
            // A question of a CLI that ends its turn with one waits for the next message.
            None if self.kind != ToolKind::Question => Some(ToolStop::DuringRun),
            _ => Some(ToolStop::BeforeRun),
        }
    }
}

impl NodeContent {
    /// The edits `tools[t]` is one of, in the order made: those of its file in one run of edits,
    /// with no words and no other tool between (a run is one line in the chat). Just `t` for any
    /// other tool, and for an edit of several files.
    pub fn edits_with(&self, t: usize) -> Vec<usize> {
        let Some(path) = self.tools.get(t).and_then(edited) else {
            return vec![t];
        };
        let end = |i: usize| {
            let at = self.tools[i].text_offset;
            at.map_or(self.text.len(), |o| {
                self.text.floor_char_boundary(o as usize)
            })
        };
        // Tool use `i` carries on the run of the one before it.
        let joins = |i: usize| {
            let words = self.text.get(end(i - 1)..end(i)).unwrap_or("");
            words.trim().is_empty()
        };
        let stays =
            |i: usize| self.tools[i].kind == ToolKind::Edit || is_task_tool(&self.tools[i].name);
        let (mut from, mut to) = (t, t);
        while from > 0 && joins(from) && stays(from - 1) {
            from -= 1;
        }
        while to + 1 < self.tools.len() && joins(to + 1) && stays(to + 1) {
            to += 1;
        }
        (from..=to)
            .filter(|&i| edited(&self.tools[i]) == Some(path))
            .collect()
    }

    /// The tool uses the diff of edit `tools[t]` shows: the ones of [`Self::edits_with`] that
    /// applied. One that did not apply is shown alone, with why.
    pub fn diff_of(&self, t: usize) -> Vec<usize> {
        if !self.tools.get(t).is_some_and(ToolCall::applied) {
            return vec![t];
        }
        let mut edits = self.edits_with(t);
        edits.retain(|&i| self.tools[i].applied());
        edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolPermission;
    use serde_json::json;

    fn call(name: &str, path: &str) -> ToolCall {
        ToolCall {
            name: name.into(),
            kind: match name {
                "Edit" | "Write" | "MultiEdit" => ToolKind::Edit,
                _ => ToolKind::Other,
            },
            input: json!({ "file_path": path }),
            result: Some("ok".into()),
            text_offset: Some(0),
            ..Default::default()
        }
    }

    fn reply(text: &str, tools: Vec<ToolCall>) -> NodeContent {
        NodeContent {
            text: text.into(),
            tools,
            ..Default::default()
        }
    }

    #[test]
    fn the_edits_of_a_file_in_one_run_are_one_diff() {
        let c = reply(
            "",
            vec![
                call("Read", "a.rs"),
                call("Edit", "a.rs"),
                call("Write", "b.rs"),
                call("TaskUpdate", ""),
                call("MultiEdit", "a.rs"),
                call("Bash", ""),
                call("Edit", "a.rs"),
            ],
        );
        assert_eq!(
            c.edits_with(1),
            [1, 4],
            "a task update stands between nothing"
        );
        assert_eq!(c.edits_with(4), [1, 4]);
        assert_eq!(c.edits_with(2), [2]);
        assert_eq!(c.edits_with(6), [6], "a command does");
        assert_eq!(c.edits_with(0), [0], "a read is no edit");
        assert_eq!(c.edits_with(9), [9], "no such tool");
    }

    /// One patch of several files (Codex) is a diff of its own; it does not end the run.
    #[test]
    fn an_edit_of_several_files_stands_alone() {
        let file = |path: &str| crate::FilePatch {
            path: path.into(),
            ..Default::default()
        };
        let mut c = reply("", vec![call("Edit", "a.rs"); 3]);
        c.tools[0].files = vec![file("a.rs")];
        c.tools[1].files = vec![file("a.rs"), file("b.rs")];
        assert_eq!(c.diff_of(1), [1]);
        assert_eq!(c.diff_of(0), [0, 2]);
    }

    #[test]
    fn words_between_two_edits_part_them() {
        let mut later = call("Edit", "a.rs");
        later.text_offset = Some(8);
        let tools = vec![call("Edit", "a.rs"), later];
        assert_eq!(reply("Now this", tools.clone()).edits_with(0), [0]);
        assert_eq!(reply("\n\n  \n   ", tools).edits_with(0), [0, 1], "blank");
        // Rows older than the offset: every call comes after the text.
        let old = ToolCall {
            text_offset: None,
            ..call("Edit", "a.rs")
        };
        assert_eq!(reply("Words", vec![old.clone(), old]).edits_with(1), [0, 1]);
    }

    #[test]
    fn an_edit_that_did_not_apply_is_no_part_of_the_diff() {
        let with = |outcome| {
            Some(ToolPermission {
                outcome,
                requested_at: 0,
                resolved_at: None,
                message: None,
            })
        };
        let mut c = reply("", vec![call("Edit", "a.rs"); 6]);
        c.tools[0].permission = with(PermissionOutcome::Denied);
        c.tools[1].permission = with(PermissionOutcome::Allowed);
        c.tools[2].permission = with(PermissionOutcome::TimedOut);
        c.tools[3].is_error = true;
        c.tools[4].result = None;
        assert_eq!(c.edits_with(0).len(), 6);
        assert_eq!(c.diff_of(1), [1, 5]);
        assert_eq!(c.diff_of(5), [1, 5]);
        for alone in [0, 2, 3, 4] {
            assert_eq!(c.diff_of(alone), [alone]);
        }
    }
}
