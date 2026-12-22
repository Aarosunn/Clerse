//! Records of a reply's tool calls and the files they changed.

use super::*;

/// What a tool does, whatever its CLI calls it: a client groups, words and draws a call by this,
/// never by its name. A kind also promises where `ToolCall::input` holds what a client shows
/// (a driver whose CLI names them otherwise puts them there): PROTOCOL.md, "ToolCall".
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    /// Runs a shell command.
    Command,
    /// Changes files.
    Edit,
    /// Reads a file.
    Read,
    /// Looks for files or text in them.
    Search,
    /// Reads or searches the web.
    Web,
    /// Starts an agent.
    Agent,
    /// Asks the user.
    Question,
    /// Anything else, a user's MCP tools included, and a kind this build does not know.
    #[default]
    #[serde(other)]
    Other,
}

impl ToolKind {
    pub(super) fn is_other(&self) -> bool {
        *self == ToolKind::Other
    }
}

/// Stands on a line of its own where the daemon left out a part of a text: the middle of a command's
/// output (`ToolCall.result`), the end of any other.
pub const CUT_MARK: &str = "[truncated by clerse]";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct ToolCall {
    pub id: String,
    /// The CLI's own name for the tool: to show, not to branch on.
    pub name: String,
    #[serde(default, skip_serializing_if = "ToolKind::is_other")]
    pub kind: ToolKind,
    pub input: Value,
    /// Tool output, cut by the daemon ([`CUT_MARK`]). `None` while running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default)]
    pub is_error: bool,
    /// The CLI said that a Stop ended this call: `is_error` is true then, but nothing failed. To
    /// ask how a call was stopped use [`ToolCall::stop`]: one whose CLI died has no such word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<ToolStop>,
    /// Unix ms (daemon clock): when the `tool_use` arrived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    /// Unix ms (daemon clock): when the `tool_result` arrived. `None` while running or if the
    /// turn ended first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// What the permission bridge did for this call. `None` if it never asked (the user's own
    /// Claude allow rules covered it), and for rows older than the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<ToolPermission>,
    /// The files an edit changed, once it did. Empty for other tools, while it runs, for a failed
    /// edit, and when the CLI does not say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FilePatch>,
    /// Where the call falls in the reply: the length of `NodeContent.text` in UTF-8 bytes when the
    /// `tool_use` arrived. The text before it was written before the call, the rest after. Calls
    /// are stored in the order they arrived, so it never goes down along `NodeContent.tools`.
    /// `None` on rows older than the field: the order is unknown and clients draw the text first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_offset: Option<u32>,
}

/// How far a call had come that did not end by itself.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolStop {
    /// It never ran: it changed nothing.
    BeforeRun,
    /// It was cut off: what it had done by then stays done. Also a value this build does not know.
    #[serde(other)]
    DuringRun,
}

/// What an edit did to one file.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct FilePatch {
    /// As the CLI gives it: absolute, or relative to the workspace's folder.
    pub path: String,
    #[serde(default, skip_serializing_if = "FileChange::is_edited")]
    pub change: FileChange,
    /// Empty when the CLI gives none (Claude: a new file) or they are too large to keep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hunks: Vec<PatchHunk>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    #[default]
    Edited,
    Added,
    Deleted,
    /// A value this build does not know (a newer daemon).
    #[serde(other)]
    Unknown,
}

impl FileChange {
    fn is_edited(&self) -> bool {
        *self == FileChange::Edited
    }
}

/// One hunk of an edit.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PatchHunk {
    /// The hunk's first line in the old file, and in the new one (1-based).
    pub old_start: u32,
    pub new_start: u32,
    /// Unified-diff lines: ` ` (both sides), `-` or `+`, then the text.
    pub lines: Vec<String>,
}
