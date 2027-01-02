use super::*;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasChat {
    pub chat_id: NodeId,
    pub folder_id: ProjectId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    pub used_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CanvasChats {
    pub project_id: ProjectId,
    pub chats: Vec<CanvasChat>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CanvasFull {
    pub looked_at: u32,
    pub busy: u32,
    pub pinned: u32,
}
