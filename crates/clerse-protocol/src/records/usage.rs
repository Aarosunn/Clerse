use super::*;

/// From the CLI's `result.usage`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TurnUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

impl TurnUsage {
    /// `None`: not an object, or all zero (a failed turn).
    pub fn from_cli_usage(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let get = |k: &str| obj.get(k).and_then(Value::as_u64).unwrap_or(0);
        let u = Self {
            input_tokens: get("input_tokens"),
            cache_creation_input_tokens: get("cache_creation_input_tokens"),
            cache_read_input_tokens: get("cache_read_input_tokens"),
            output_tokens: get("output_tokens"),
        };
        (u.total() > 0).then_some(u)
    }

    pub fn total(self) -> u64 {
        self.input_tokens
            .saturating_add(self.cache_creation_input_tokens)
            .saturating_add(self.cache_read_input_tokens)
            .saturating_add(self.output_tokens)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CostDay {
    /// `YYYY-MM-DD`, local.
    pub day: String,
    pub usd: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct CostTokens {
    /// Those written to the cache included.
    pub input_uncached: u64,
    pub input_cached: u64,
    pub output: u64,
    /// What the cache saved, estimated from Claude's price ratios (a cache read 10 %, output 5 times the
    /// input); absent when it cannot be computed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_saved_usd: Option<f64>,
}

impl CostTokens {
    pub fn total(&self) -> u64 {
        self.input_uncached
            .saturating_add(self.input_cached)
            .saturating_add(self.output)
    }
}

/// Archived ones too.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CostCanvas {
    pub project_id: ProjectId,
    pub name: String,
    pub chats: u32,
    pub branches: u32,
    pub usd: f64,
    /// `None`: no turn in it recorded any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CostChat {
    pub root_node: NodeId,
    pub name: String,
    pub project_id: ProjectId,
    pub project_name: String,
    pub branches: u32,
    pub usd: f64,
    /// `None`: no turn in it recorded any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CostModel {
    pub model: String,
    pub usd: f64,
    /// `None`: no turn for it recorded any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct CostReport {
    /// What the turns with a known cost add up to.
    pub total_usd: f64,
    /// Turns and btws in the window whose cost is unknown (their `cost_usd` is absent): the CLI
    /// gives none, or the turn ended before it said. `total_usd` is short by them.
    #[serde(default)]
    pub turns_without_cost: u32,
    /// One per local day of the window, oldest first.
    #[serde(default)]
    pub days: Vec<CostDay>,
    /// Of the turns that recorded any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<CostTokens>,
    /// Canvases with spend or recorded tokens, sorted by `usd`, then `tokens`, descending. `usd` is
    /// 0 where no turn had a known cost.
    #[serde(default)]
    pub by_canvas: Vec<CostCanvas>,
    /// Chats, chosen and sorted like `by_canvas`.
    #[serde(default)]
    pub by_chat: Vec<CostChat>,
    /// Models, chosen and sorted like `by_canvas`.
    #[serde(default)]
    pub by_model: Vec<CostModel>,
}

/// What fills the context window at the end of a turn, as the CLI reported it (ADR 0006). A client never
/// depends on the CLI's field names.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContextUsage {
    pub node_id: NodeId,
    pub captured_at: i64,
    pub model: String,
    pub total_tokens: u64,
    pub max_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_threshold: Option<u64>,
    /// In the CLI's order; a client sorts. `None`: the CLI gives totals only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<ContextCategory>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContextCategory {
    /// The CLI's row id, passed through ("memory_files", "skills", ...). Classify on `kind` and `id`,
    /// never on `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The CLI's English label, for display only.
    pub name: String,
    pub tokens: u64,
    pub kind: ContextKind,
    /// The rows under this category (files, skills, tools), when the CLI listed them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ContextItem>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContextKind {
    Used,
    Free,
    /// Reserved for auto-compact.
    Buffer,
    Deferred,
    /// A kind a newer CLI added.
    #[serde(other)]
    Other,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContextItem {
    pub name: String,
    pub tokens: u64,
}
