//! Context usage: asking the turn's own `claude` process what fills its window, keeping the
//! answer per assistant node, and normalising it for clients (ADR 0006).
//!
//! Recorded against the real CLI (`fixtures/claude/context_usage.json`, run 6): `claude -p` answers
//! a host `get_context_usage` request sent after `result`. Real answers include
//! `system_tools_deferred` (kind `deferred`, NOT part of `totalTokens`) and `autocompact_buffer`
//! (kind `buffer`). Still UNVERIFIED: the shape of `mcpTools` / `agents` / `memoryFiles` rows when
//! non-empty (the recording had none). Everything here is defensive: a missing field skips that
//! piece, an unknown value becomes `Other`, nothing is an error.

use clerse_protocol::{ContextCategory, ContextItem, ContextKind, ContextUsage, NodeId};
use serde_json::{Value, json};

/// How long a finished turn's process is kept open for the answer.
pub const ANSWER_WAIT_SECS: u64 = 3;
/// Largest raw answer stored per node; above it only the totals and category rows are kept.
const MAX_STORED_BYTES: usize = 256 * 1024;

pub const SETTING_KEY: &str = "context_usage";

pub fn setting_scope(node_id: NodeId) -> String {
    format!("node:{node_id}")
}

pub fn request_id(node_id: NodeId) -> String {
    format!("clerse-ctx-{node_id}")
}

/// The stdin line asking for the usage. `detail` is explicit: the CLI's default (`full`) makes
/// token-count API calls on every turn end; `summary` answers from the last response's usage.
pub fn request_line(node_id: NodeId) -> String {
    let v = json!({"type": "control_request", "request_id": request_id(node_id),
        "request": {"subtype": "get_context_usage", "detail": "summary"}});
    format!("{v}\n")
}

/// What to keep of the CLI's answer: no terminal drawing grid, and capped in size.
pub fn raw_to_store(mut raw: Value, captured_at: i64) -> Value {
    if let Some(o) = raw.as_object_mut() {
        o.remove("gridRows");
    }
    if raw.to_string().len() > MAX_STORED_BYTES {
        let keep = [
            "categories",
            "totalTokens",
            "maxTokens",
            "model",
            "autoCompactThreshold",
        ];
        raw = Value::Object(
            raw.as_object()
                .into_iter()
                .flatten()
                .filter(|(k, _)| keep.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
    }
    json!({"captured_at": captured_at, "raw": raw})
}

/// The stored value (`raw_to_store`) → the protocol record. `None` when it has no usable totals.
pub fn normalise(stored: &Value, node_id: NodeId) -> Option<ContextUsage> {
    let raw = &stored["raw"];
    let total_tokens = raw["totalTokens"].as_u64()?;
    let max_tokens = raw["maxTokens"].as_u64().filter(|&m| m > 0)?;
    let categories = raw["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| category(c, raw))
        .collect();
    Some(ContextUsage {
        node_id,
        captured_at: stored["captured_at"].as_i64().unwrap_or(0),
        model: raw["model"].as_str().unwrap_or_default().to_owned(),
        total_tokens,
        max_tokens,
        auto_compact_threshold: raw["autoCompactThreshold"].as_u64(),
        categories,
    })
}

fn category(c: &Value, raw: &Value) -> Option<ContextCategory> {
    let name = c["name"].as_str()?.to_owned();
    let tokens = c["tokens"].as_u64()?;
    let id = c["id"].as_str().map(str::to_owned);
    let kind = match c["kind"].as_str() {
        Some("used") => ContextKind::Used,
        Some("free") => ContextKind::Free,
        Some("buffer") => ContextKind::Buffer,
        Some("deferred") => ContextKind::Deferred,
        _ => ContextKind::Other,
    };
    let items = match id.as_deref() {
        Some("memory_files") => items(&raw["memoryFiles"], "path"),
        Some("skills") => items(&raw["skills"]["skillFrontmatter"], "name"),
        Some("custom_agents") => items(&raw["agents"], "agentType"),
        Some("mcp_tools") => items(&raw["mcpTools"], "name"),
        Some("system_tools") => items(&raw["systemTools"], "name"),
        // Recorded: an object of counters (plus arrays, which are skipped); zero rows are noise.
        Some("messages") => counters(&raw["messageBreakdown"]),
        _ => vec![],
    };
    Some(ContextCategory {
        id,
        name,
        tokens,
        kind,
        items,
    })
}

fn items(list: &Value, name_key: &str) -> Vec<ContextItem> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Some(ContextItem {
                name: i[name_key].as_str()?.to_owned(),
                tokens: i["tokens"].as_u64()?,
            })
        })
        .collect()
}

fn counters(o: &Value) -> Vec<ContextItem> {
    o.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            let tokens = v.as_u64().filter(|&t| t > 0)?;
            Some(ContextItem {
                name: k.clone(),
                tokens,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = include_str!("../../../fixtures/claude/context_usage.json");

    /// The inner `response.response` of the recorded answer.
    fn sample() -> Value {
        serde_json::from_str::<Value>(FAKE).unwrap()["response"]["response"].clone()
    }

    #[test]
    fn request_asks_for_the_summary_with_the_node_in_the_id() {
        let v: Value = serde_json::from_str(request_line(7).trim()).unwrap();
        assert_eq!(v["request_id"], "clerse-ctx-7");
        assert_eq!(v["request"]["subtype"], "get_context_usage");
        assert_eq!(v["request"]["detail"], "summary");
    }

    #[test]
    fn recording_normalises_to_kinds_and_attached_items() {
        let u = normalise(&raw_to_store(sample(), 5), 3).unwrap();
        assert_eq!((u.node_id, u.captured_at), (3, 5));
        assert_eq!((u.total_tokens, u.max_tokens), (19_538, 1_000_000));
        assert_eq!(u.auto_compact_threshold, Some(967_000));
        let by = |id: &str| u.categories.iter().find(|c| c.id.as_deref() == Some(id));
        assert_eq!(by("skills").unwrap().items.len(), 15);
        assert_eq!(by("skills").unwrap().items[0].name, "dataviz");
        // Zero counters and array fields of `messageBreakdown` are not rows.
        let m = &by("messages").unwrap().items;
        assert!(m.iter().all(|i| i.tokens > 0) && m.iter().any(|i| i.name == "attachmentTokens"));
        assert_eq!(
            by("system_tools_deferred").unwrap().kind,
            ContextKind::Deferred
        );
        assert_eq!(by("free_space").unwrap().kind, ContextKind::Free);
        assert_eq!(by("autocompact_buffer").unwrap().kind, ContextKind::Buffer);
        assert!(by("system_prompt").unwrap().items.is_empty());
        // Deferred tools are listed but not counted in the total.
        let used: u64 = u
            .categories
            .iter()
            .filter(|c| c.kind == ContextKind::Used)
            .map(|c| c.tokens)
            .sum();
        assert_eq!(used, u.total_tokens);
    }

    #[test]
    fn an_unknown_kind_is_other_not_an_error() {
        let v = json!({"raw": {"totalTokens": 5, "maxTokens": 9, "categories": [
            {"id": "x", "name": "New", "tokens": 1, "kind": "someday"}]}});
        assert_eq!(
            normalise(&v, 1).unwrap().categories[0].kind,
            ContextKind::Other
        );
    }

    #[test]
    fn grid_rows_are_dropped_and_huge_answers_keep_only_the_totals() {
        let mut raw = sample();
        raw["gridRows"] = json!([[1, 2, 3]]);
        assert!(
            raw_to_store(raw.clone(), 0)["raw"]
                .get("gridRows")
                .is_none()
        );
        raw["skills"]["skillFrontmatter"] =
            json!([{"name": "x".repeat(MAX_STORED_BYTES), "tokens": 1}]);
        let stored = raw_to_store(raw, 0);
        assert!(stored["raw"].get("skills").is_none());
        let u = normalise(&stored, 1).unwrap();
        assert_eq!(u.total_tokens, 19_538);
        assert!(u.categories.iter().all(|c| c.items.is_empty()));
    }

    #[test]
    fn junk_never_panics_and_gives_none_or_fewer_rows() {
        for junk in [json!({}), json!(null), json!([1]), json!({"raw": 5})] {
            assert_eq!(normalise(&junk, 1), None, "{junk}");
        }
        // No window size: refuse (the meter would divide by zero).
        let no_max = json!({"raw": {"totalTokens": 5, "maxTokens": 0, "categories": []}});
        assert_eq!(normalise(&no_max, 1), None);
        // A row missing its tokens is skipped, the rest stay.
        let v = json!({"raw": {"totalTokens": 5, "maxTokens": 9, "categories": [
            {"name": "a", "kind": "used"}, {"name": "b", "tokens": 2, "kind": "used"}]}});
        let u = normalise(&v, 1).unwrap();
        assert_eq!(u.categories.len(), 1);
        assert_eq!(u.categories[0].name, "b");
    }
}
