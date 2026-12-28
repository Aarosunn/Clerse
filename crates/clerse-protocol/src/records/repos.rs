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
}
