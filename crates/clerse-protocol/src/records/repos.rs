use super::*;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ChatRepos {
    pub chat_id: NodeId,
    pub repos: Vec<Repo>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub path: String,
    pub there: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_linked: Option<String>,
}
