//! Records of what a turn used and cost, and of what fills the context.

use super::*;

/// Per-turn token counts persisted on an assistant node from Claude's `result.usage`.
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
    /// Extract token counts from a CLI `result.usage` JSON object. Returns `None` when the value
    /// is not an object or reports zero tokens across all fields (e.g. failed turns).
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

/// One local calendar day in a [`CostReport`] (`usage.cost`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CostDay {
    /// Local calendar date, `YYYY-MM-DD`.
    pub day: String,
    /// Sum of per-turn `cost_usd` for assistant turns created on this local day.
    pub usd: f64,
}

/// Token totals across turns with recorded [`TurnUsage`] in a [`CostReport`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct CostTokens {
    /// Non-cache-read input tokens (`input_tokens + cache_creation_input_tokens`).
    pub input_uncached: u64,
    /// Prompt-cache read tokens (`cache_read_input_tokens`).
    pub input_cached: u64,
    pub output: u64,
    /// Conservative estimate of USD saved by prompt caching (from per-turn cost and Claude's 10%
    /// cache-read / 5x output pricing ratios); absent when zero or not computable.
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

/// Per-canvas spend in a [`CostReport`] (archived canvases included).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CostCanvas {
    pub project_id: ProjectId,
    pub name: String,
    pub chats: u32,
    pub branches: u32,
    pub usd: f64,
    /// Sum of recorded tokens in this canvas; `None` when no turn in it recorded usage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
}

/// Per-chat ("Section") spend in a [`CostReport`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CostChat {
    pub root_node: NodeId,
    pub name: String,
    pub project_id: ProjectId,
    pub project_name: String,
    pub branches: u32,
    pub usd: f64,
    /// Sum of recorded tokens in this chat; `None` when no turn in it recorded usage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
}

/// Per-model spend in a [`CostReport`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CostModel {
    pub model: String,
    pub usd: f64,
    /// Sum of recorded tokens for this model; `None` when no turn for it recorded usage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
}

/// Aggregated API-equivalent spend returned by `usage.cost` over the requested local-day window.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct CostReport {
    /// What the turns with a known cost add up to.
    pub total_usd: f64,
    /// Turns and btws in the window whose cost is unknown (their `cost_usd` is absent): the CLI
    /// gives none, or the turn ended before it said. `total_usd` is short by them.
    #[serde(default)]
    pub turns_without_cost: u32,
    /// One entry per local day in the window, oldest first (`days.len() == requested days`).
    #[serde(default)]
    pub days: Vec<CostDay>,
    /// Token totals across turns with recorded usage; `None` when no turn in the window has usage.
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

/// What fills a thread's context window at the end of a turn, as the CLI reported it
/// (`get_context_usage`, asked of the turn's own process; see ADR 0006). The daemon normalises the
/// CLI's answer into this so a client never depends on CLI field names.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContextUsage {
    /// The assistant node whose turn end this describes.
    pub node_id: NodeId,
    /// Unix ms (daemon clock).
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
