use super::*;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasChat {
    pub chat_id: NodeId,
    /// The folder the chat works in, whichever canvas it stands on.
    pub folder_id: ProjectId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    pub used_at: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CanvasChats {
    pub project_id: ProjectId,
    pub chats: Vec<CanvasChat>,
}

/// Why nobody can leave a full canvas.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CanvasFull {
    pub looked_at: u32,
    pub busy: u32,
    pub pinned: u32,
}
