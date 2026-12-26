//! What fills a chat's context window, as its CLI says after a turn (ADR 0006), asked again when a
//! client looks at it (ADR 0033).

use crate::App;
use crate::data::store::now_ms;
use crate::drivers::event::ContextNow;
use crate::drivers::{self, Origin, Purpose, Question, Setup};
use crate::errors::{internal, not_found};
use crate::features::usage::{IDLE_LIMIT, START_LIMIT};
use crate::features::{accounts, btw, figures, folder};
use clerse_protocol::{
    ContextCategory, ContextItem, ContextKind, ContextUsage, Driver, Event, Node, NodeId,
    NodeStatus, ProjectId, Role, RpcError,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::timeout;

const FRESH_MS: i64 = 30_000;
/// `false`: a chat without a process is not asked about (ADR 0033).
const BY_RESUME: &str = "context_by_resume";
const MAX_STORED_BYTES: usize = 256 * 1024;

pub(crate) const SETTING_KEY: &str = "context_usage";
const RESUMED: &str = "resumed";
const FAILED_KEY: &str = "context_failed";
const MINUTE_MS: i64 = 60_000;

fn failed_again(before: &Value, now: i64) -> Value {
    let times = before["times"].as_u64().unwrap_or(0).saturating_add(1);
    json!({"at": now, "times": times})
}

fn may_try(failed: &Value, now: i64) -> bool {
    let minutes = match failed["times"].as_u64() {
        None | Some(0) => return true,
        Some(1) => 1,
        Some(2) => 5,
        Some(_) => 60,
    };
    let at = failed["at"].as_i64();
    at.is_none_or(|at| !(0..minutes * MINUTE_MS).contains(&(now - at)))
}

pub(crate) fn setting_scope(node_id: NodeId) -> String {
    format!("node:{node_id}")
}

pub(crate) fn raw_to_store(mut raw: Value, captured_at: i64) -> Value {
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

pub(crate) fn normalise(stored: &Value, node_id: NodeId) -> Option<ContextUsage> {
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

pub(crate) fn answer_wait(completed: bool) -> Duration {
    Duration::from_secs(if completed { 3 } else { 1 })
}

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

pub(crate) fn stored(app: &App, node_id: NodeId) -> Result<Option<ContextUsage>, RpcError> {
    let node = node(app, node_id)?;
    let stored = (app.store)
        .get_setting(&setting_scope(node.id), SETTING_KEY)
        .map_err(internal)?;
    Ok(stored.and_then(|v| normalise(&v, node.id)))
}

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

struct Asking(Arc<App>, NodeId);
impl Asking {
    fn begin(app: &App, node_id: NodeId) -> bool {
        !app.live.is_settling(node_id)
            && (app
                .contexts_asked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner))
            .insert(node_id)
    }
}
impl Drop for Asking {
    fn drop(&mut self) {
        let mut asked =
            (self.0.contexts_asked.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        asked.remove(&self.1);
    }
}

async fn ask(app: &Arc<App>, node: &Node) -> Option<(ContextNow, Option<Value>)> {
    let cli = accounts::cli(app, node.account_id).ok()?;
    if cli.driver != Driver::Claude {
        return None;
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
    let failed = known(FAILED_KEY)?.unwrap_or_default();
    if !may_try(&failed, now_ms()) {
        return None;
    }
    let asked = drivers::ask_once(app, &setup, &origin, Question::Context);
    let now = timeout(START_LIMIT, asked).await.ok().flatten();
    let failed_now = match now {
        Some(_) => Value::Null,
        None => failed_again(&failed, now_ms()),
    };
    if failed_now != failed {
        let kept = app.store.set_setting(&scope, FAILED_KEY, &failed_now);
        kept.unwrap_or_else(|e| unread(&e));
    }
    Some((now?, Some(resumed)))
}

fn resumed_as(setup: &Setup, origin: &Origin) -> Value {
    let (session, at) = match origin {
        Origin::New => (None, None),
        Origin::Fork { session_id, at } => (Some(session_id), at.as_ref()),
    };
    json!({"account": setup.cli.account, "model": setup.model, "session": session, "at": at})
}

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
        figures: figures::wanted(app)?,
        own_settings,
    };
    Ok(Some((setup, Origin::from(fork.resume, fork.resume_at))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = include_str!("../../../../dev/fixtures/claude/context_usage.json");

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
        assert!(by("messages").unwrap().items.is_empty());
        assert_eq!(
            by("system_tools_deferred").unwrap().kind,
            ContextKind::Deferred
        );
        assert_eq!(by("free_space").unwrap().kind, ContextKind::Free);
        assert_eq!(by("autocompact_buffer").unwrap().kind, ContextKind::Buffer);
        assert!(by("system_prompt").unwrap().items.is_empty());
        let used: u64 = categories
            .iter()
            .filter(|c| c.kind == ContextKind::Used)
            .map(|c| c.tokens)
            .sum();
        assert_eq!(used, u.total_tokens);
    }

    #[test]
    fn after_failures_in_a_row_it_waits_1_then_5_then_always_60_minutes() {
        let (mut failed, mut now) = (Value::Null, 1_766_000_000_000);
        assert!(may_try(&failed, now), "it never failed");
        for minutes in [1, 5, 60, 60] {
            failed = failed_again(&failed, now);
            let over = now + minutes * 60_000;
            assert!(!may_try(&failed, over - 1), "before {minutes} minutes");
            assert!(may_try(&failed, over), "after {minutes} minutes");
            now = over;
        }
    }

    #[test]
    fn an_unknown_kind_is_other_not_an_error() {
        let v = json!({"raw": {"totalTokens": 5, "maxTokens": 9, "categories": [
            {"id": "x", "name": "New", "tokens": 1, "kind": "someday"}]}});
        let categories = normalise(&v, 1).unwrap().categories.unwrap();
        assert_eq!(categories[0].kind, ContextKind::Other);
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
        let no_max = json!({"raw": {"totalTokens": 5, "maxTokens": 0, "categories": []}});
        assert_eq!(normalise(&no_max, 1), None);
        let v = json!({"raw": {"totalTokens": 5, "maxTokens": 9, "categories": [
            {"name": "a", "kind": "used"}, {"name": "b", "tokens": 2, "kind": "used"}]}});
        let categories = normalise(&v, 1).unwrap().categories.unwrap();
        assert_eq!(categories.len(), 1);
        assert_eq!(categories[0].name, "b");
    }
}
