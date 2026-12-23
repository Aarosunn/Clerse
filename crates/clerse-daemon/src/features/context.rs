//! Context usage: asking the turn's own `claude` process what fills its window, keeping the
//! answer per assistant node, and normalising it for clients (ADR 0006); asking again when a client
//! looks at it (ADR 0033).
//!
//! Recorded against the real CLI (`dev/fixtures/claude/context_usage.json`): `claude -p` answers
//! a host `get_context_usage` request sent after `result`. Real answers include
//! `system_tools_deferred` (kind `deferred`, NOT part of `totalTokens`) and `autocompact_buffer`
//! (kind `buffer`). Still UNVERIFIED: the shape of `mcpTools` / `agents` / `memoryFiles` rows when
//! non-empty (the recording had none). Everything here is defensive: a missing field skips that
//! piece, an unknown value becomes `Other`, nothing is an error.

use crate::App;
use crate::data::store::now_ms;
use crate::drivers::event::ContextNow;
use crate::drivers::{self, Origin, Purpose, Question, Setup};
use crate::errors::{internal, not_found};
use crate::features::usage::{IDLE_LIMIT, START_LIMIT};
use crate::features::{accounts, btw, folder};
use clerse_protocol::{
    ContextCategory, ContextItem, ContextKind, ContextUsage, Driver, Event, Node, NodeId,
    NodeStatus, ProjectId, Role, RpcError,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::timeout;

/// A snapshot younger than this is not asked for again.
const FRESH_MS: i64 = 30_000;
/// `global/context_by_resume` (false or absent): `false` asks nothing about a chat without a process.
/// Else a new one resumes its session only for the question. Seen with the real CLI (2.1.355): no
/// cost, the transcript as it was, no new file, an answer after 0.4 s (ADR 0033).
const BY_RESUME: &str = "context_by_resume";
/// Largest raw answer stored per node; above it only the totals and category rows are kept.
const MAX_STORED_BYTES: usize = 256 * 1024;

pub const SETTING_KEY: &str = "context_usage";
/// In the stored value: see [`resumed_as`]. Not there: the chat's own process has said it.
const RESUMED: &str = "resumed";
/// Beside it: when a process started for the question gave no answer (unix ms).
const FAILED_KEY: &str = "context_failed";
/// How long no other process is started for that reply then.
const TRY_AGAIN_MS: i64 = 60 * 60_000;

pub fn setting_scope(node_id: NodeId) -> String {
    format!("node:{node_id}")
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
    let categories = (raw["categories"].as_array())
        .map(|list| list.iter().filter_map(|c| category(c, raw)).collect());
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
        // No `messages` items: the recorded `messageBreakdown` counters (attachments 21k under a
        // 5k Messages row) are not parts of that row. `systemTools` is absent in `summary`.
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

/// How long a finished turn's process is kept open for the answer. The next message waits as long,
/// so after a Stop or an error, where people are quick to go on, it is less.
pub(crate) fn answer_wait(completed: bool) -> Duration {
    Duration::from_secs(if completed { 3 } else { 1 })
}

/// Keeps what the CLI said about the window after `node_id` and tells the clients. `resumed`: what a
/// process started for the question had resumed ([`resumed_as`]).
pub(crate) fn keep(
    app: &App,
    project_id: ProjectId,
    node_id: NodeId,
    now: ContextNow,
    resumed: Option<Value>,
) {
    let mut stored = raw_to_store(now.raw, now_ms());
    if let Some(resumed) = resumed {
        stored[RESUMED] = resumed;
    }
    if let Err(e) = (app.store).set_setting(&setting_scope(node_id), SETTING_KEY, &stored) {
        eprintln!("clerse-daemon: could not save context usage for node {node_id}: {e}");
        return;
    }
    let event = Event::ContextUsage {
        node_id,
        total_tokens: now.used,
        max_tokens: now.max,
    };
    app.emit(project_id, event);
}

fn node(app: &App, id: NodeId) -> Result<Node, RpcError> {
    (app.store.get_node(id).map_err(internal)?).ok_or_else(|| not_found(format!("no node {id}")))
}

/// `context.usage`.
pub(crate) fn stored(app: &App, node_id: NodeId) -> Result<Option<ContextUsage>, RpcError> {
    let node = node(app, node_id)?;
    let stored = (app.store)
        .get_setting(&setting_scope(node.id), SETTING_KEY)
        .map_err(internal)?;
    Ok(stored.and_then(|v| normalise(&v, node.id)))
}

/// `context.refresh`: what is stored, and asks again if the snapshot is not from just now.
pub(crate) fn refresh(app: &Arc<App>, node_id: NodeId) -> Result<Option<ContextUsage>, RpcError> {
    let stored = stored(app, node_id)?;
    let node = node(app, node_id)?;
    let fresh =
        (stored.as_ref()).is_some_and(|u| (0..FRESH_MS).contains(&(now_ms() - u.captured_at)));
    let over = node.role == Role::Assistant && node.status != NodeStatus::Streaming;
    if fresh || !over || app.not_stopping().is_err() || !Asking::begin(app, node_id) {
        return Ok(stored);
    }
    let asking = Asking(app.clone(), node_id);
    app.spawn(async move {
        if let Some((now, resumed)) = ask(&asking.0, &node).await {
            keep(&asking.0, node.project_id, node.id, now, resumed);
        }
    });
    Ok(stored)
}

/// A reply whose context is being asked for, until this is dropped.
struct Asking(Arc<App>, NodeId);
impl Asking {
    /// False: it is already.
    fn begin(app: &App, node_id: NodeId) -> bool {
        // Its turn has just ended and asks by itself.
        !app.live.is_settling(node_id)
            && (app.contexts_asked.lock().unwrap_or_else(|e| e.into_inner())).insert(node_id)
    }
}
impl Drop for Asking {
    fn drop(&mut self) {
        let mut asked = (self.0.contexts_asked.lock()).unwrap_or_else(|e| e.into_inner());
        asked.remove(&self.1);
    }
}

/// The answer and, from a process started for it, what that resumed. `None`: the last snapshot stays
/// the newest.
async fn ask(app: &Arc<App>, node: &Node) -> Option<(ContextNow, Option<Value>)> {
    let cli = accounts::cli(app, node.account_id).ok()?;
    if cli.driver != Driver::Claude {
        return None; // Codex says it with each reply
    }
    let (tell, answer) = oneshot::channel();
    if app.live.ask(&cli, Some(node.id), Question::Context(tell)) {
        return Some((timeout(IDLE_LIMIT, answer).await.ok()?.ok()?, None));
    }
    let unread = |e: &dyn std::fmt::Display| eprintln!("clerse-daemon: node {}: {e}", node.id);
    let by_resume = app.store.global(BY_RESUME).inspect_err(|e| unread(e));
    if by_resume.ok()? == Some(false) {
        return None;
    }
    let (setup, origin) = resumed(app, node)
        .inspect_err(|e| eprintln!("clerse-daemon: node {}: {}", node.id, e.message))
        .ok()??;
    // Without a process nothing changes what fills the window: one answer holds, first of all that
    // of the chat's own process, which has all that the chat has.
    let resumed = resumed_as(&setup, &origin);
    let scope = setting_scope(node.id);
    let known = |key| {
        let stored = app.store.get_setting(&scope, key);
        stored.inspect_err(|e| unread(e)).ok()
    };
    let number = known(SETTING_KEY)?.filter(|s| normalise(s, node.id).is_some());
    if number.is_some_and(|s| s[RESUMED].is_null() || s[RESUMED] == resumed) {
        return None;
    }
    let failed = known(FAILED_KEY)?.and_then(|at| at.as_i64());
    if failed.is_some_and(|at| (0..TRY_AGAIN_MS).contains(&(now_ms() - at))) {
        return None;
    }
    let asked = drivers::ask_once(app, &setup, &origin, Question::Context);
    let Some(now) = timeout(START_LIMIT, asked).await.ok().flatten() else {
        let kept = (app.store).set_setting(&scope, FAILED_KEY, &now_ms().into());
        kept.unwrap_or_else(|e| eprintln!("clerse-daemon: node {}: {e}", node.id));
        return None;
    };
    Some((now, Some(resumed)))
}

/// What the answer of a process started for the question holds for: this account and model, and the
/// session up to this message. A new reply, a compaction or a changed message has another.
fn resumed_as(setup: &Setup, origin: &Origin) -> Value {
    let (session, at) = match origin {
        Origin::New => (None, None),
        Origin::Fork { session_id, at } => (Some(session_id), at.as_ref()),
    };
    json!({"account": setup.cli.account, "model": setup.model, "session": session, "at": at})
}

/// A process that has the conversation up to `node`, for questions only. `None`: that has no session
/// of its own to resume.
fn resumed(app: &Arc<App>, node: &Node) -> Result<Option<(Setup, Origin)>, RpcError> {
    let chain = app.store.context(node.id).map_err(internal)?;
    let fork = btw::resolve_fork(app, &chain)?;
    if fork.resume_node != Some(node.id) {
        return Ok(None);
    }
    let project = (app.store.get_project(node.project_id).map_err(internal)?)
        .ok_or_else(|| internal("the chat's project is missing"))?;
    let cli = accounts::cli(app, fork.account)?;
    let own_settings = folder::for_side_run(app, &project, cli.driver)?;
    let setup = Setup {
        cli,
        cwd: project.path.into(),
        model: fork.model,
        effort: fork.effort,
        purpose: Purpose::Question,
        chat_key: String::new(),
        agent_tools: false,
        own_settings,
    };
    Ok(Some((setup, Origin::from(fork.resume, fork.resume_at))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = include_str!("../../../../dev/fixtures/claude/context_usage.json");

    /// The inner `response.response` of the recorded answer.
    fn sample() -> Value {
        serde_json::from_str::<Value>(FAKE).unwrap()["response"]["response"].clone()
    }

    #[test]
    fn recording_normalises_to_kinds_and_attached_items() {
        let u = normalise(&raw_to_store(sample(), 5), 3).unwrap();
        assert_eq!((u.node_id, u.captured_at), (3, 5));
        assert_eq!((u.total_tokens, u.max_tokens), (19_538, 1_000_000));
        assert_eq!(u.auto_compact_threshold, Some(967_000));
        let categories = u.categories.as_deref().unwrap();
        let by = |id: &str| categories.iter().find(|c| c.id.as_deref() == Some(id));
        assert_eq!(by("skills").unwrap().items.len(), 15);
        assert_eq!(by("skills").unwrap().items[0].name, "dataviz");
        // The recorded `messageBreakdown` is not parts of the Messages row: no items.
        assert!(by("messages").unwrap().items.is_empty());
        assert_eq!(
            by("system_tools_deferred").unwrap().kind,
            ContextKind::Deferred
        );
        assert_eq!(by("free_space").unwrap().kind, ContextKind::Free);
        assert_eq!(by("autocompact_buffer").unwrap().kind, ContextKind::Buffer);
        assert!(by("system_prompt").unwrap().items.is_empty());
        // Deferred tools are listed but not counted in the total.
        let used: u64 = categories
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
        let categories = normalise(&v, 1).unwrap().categories.unwrap();
        assert_eq!(categories[0].kind, ContextKind::Other);
        // Totals and nothing about what fills them: said, not an empty list.
        let v = json!({"raw": {"totalTokens": 5, "maxTokens": 9}});
        assert_eq!(normalise(&v, 1).unwrap().categories, None);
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
        assert!(u.categories.unwrap().iter().all(|c| c.items.is_empty()));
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
        let categories = normalise(&v, 1).unwrap().categories.unwrap();
        assert_eq!(categories.len(), 1);
        assert_eq!(categories[0].name, "b");
    }
}
