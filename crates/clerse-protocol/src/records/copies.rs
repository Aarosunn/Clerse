use super::*;

/// The copies (git worktrees) that chats worked in, of a project's folder and its chats' repos
/// (ADR 0044). Of two, the one with the higher `read_at` holds.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ProjectCopies {
    pub project_id: ProjectId,
    pub read_at: i64,
    pub copies: Vec<FolderCopy>,
}

/// `None` is not known, never "none" or 0.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FolderCopy {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    pub chats: Vec<CopyChat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncommitted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<CopyFiles>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<CopyDoing>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CopyChat {
    pub node_id: NodeId,
    pub project_id: ProjectId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub works_now: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CopyFiles {
    pub count: u32,
    pub listed: Vec<CopyFile>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CopyFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_in: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CopyDoing {
    Merge,
    Rebase,
    #[serde(other)]
    Unknown,
}
