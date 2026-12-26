use super::*;

/// What a tool does, whatever its CLI calls it: a client groups, words and draws a call by this,
/// never by its name. A kind also promises where `ToolCall::input` holds what a client shows
/// (a driver whose CLI names them otherwise puts them there): PROTOCOL.md, "ToolCall".
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Command,
    Edit,
    Read,
    Search,
    Web,
    Agent,
    Question,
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
    /// `tool.output` gives more than `result` or `files` has.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_more: bool,
    #[serde(default)]
    pub is_error: bool,
    /// The CLI said that a Stop ended this call: `is_error` is true then, but nothing failed. To
    /// ask how a call was stopped use [`ToolCall::stop`]: one whose CLI died has no such word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<ToolStop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    /// `None` too if the turn ended first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<ToolPermission>,
    /// The files an edit changed, once it did. Empty for other tools, while it runs, for a failed
    /// edit, and when the CLI does not say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FilePatch>,
    /// Where the call falls in the reply: the length of `NodeContent.text` in UTF-8 bytes when it came.
    /// Never goes down along `NodeContent.tools`. `None`: not known, clients draw the text first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_offset: Option<u32>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FilePatch>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolStop {
    BeforeRun,
    /// It was cut off: what it had done by then stays done. Also a value this build does not know.
    #[serde(other)]
    DuringRun,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct FilePatch {
    /// As the CLI gives it: absolute, or relative to the workspace's folder.
    pub path: String,
    #[serde(default, skip_serializing_if = "FileChange::is_edited")]
    pub change: FileChange,
    /// Empty when the CLI gives none (Claude: a new file).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hunks: Vec<PatchHunk>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<PatchCut>,
}

impl FilePatch {
    pub fn whole_size(&self) -> PatchSize {
        if let Some(PatchCut::FirstPart { size, .. }) = self.cut {
            return size;
        }
        let count = |sign| {
            let lines = self.hunks.iter().flat_map(|h| &h.lines);
            lines.filter(|l| l.starts_with(sign)).count()
        };
        PatchSize {
            added: count('+'),
            removed: count('-'),
            places: self.hunks.len(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PatchCut {
    FirstPart {
        size: PatchSize,
        kept: bool,
    },
    #[serde(other)]
    Unreadable,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PatchSize {
    pub added: usize,
    pub removed: usize,
    pub places: usize,
}

impl std::iter::Sum for PatchSize {
    fn sum<I: Iterator<Item = Self>>(sizes: I) -> Self {
        sizes.fold(Self::default(), |a, b| PatchSize {
            added: a.added + b.added,
            removed: a.removed + b.removed,
            places: a.places + b.places,
        })
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    #[default]
    Edited,
    Added,
    Deleted,
    #[serde(other)]
    Unknown,
}

impl FileChange {
    fn is_edited(&self) -> bool {
        *self == FileChange::Edited
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PatchHunk {
    /// The hunk's first line in the old file, and in the new one (1-based).
    pub old_start: u32,
    pub new_start: u32,
    /// Unified-diff lines: ` ` (both sides), `-` or `+`, then the text.
    pub lines: Vec<String>,
}
