//! Cost aggregation (`usage.cost`): SQL over assistant nodes' and `btw` asides' per-turn
//! `cost_usd` (never `session_cost_usd`) and recorded `usage` token counts, bucketed by local
//! calendar day from the client's UTC offset. Archived canvases are included (money was spent).

use super::{DbResult, Store};
use clerse_protocol::{
    CostCanvas, CostChat, CostDay, CostModel, CostReport, CostTokens, ProjectId,
};
use rusqlite::params;
use std::collections::HashMap;

const DAY_MS: i64 = 86_400_000;

/// Priced turns in `[?1, ?2)`: assistant `nodes` and `btw` `asides` with positive per-turn
/// `cost_usd`.
const SPEND_CTE: &str = "WITH spend(created_at, content_json) AS (
  SELECT created_at, content_json
  FROM nodes
  WHERE role = 'assistant'
    AND created_at >= ?1 AND created_at < ?2
    AND json_type(content_json, '$.cost_usd') IN ('real', 'integer')
    AND CAST(json_extract(content_json, '$.cost_usd') AS REAL) > 0.0
  UNION ALL
  SELECT created_at, content_json
  FROM asides
  WHERE created_at >= ?1 AND created_at < ?2
    AND json_type(content_json, '$.cost_usd') IN ('real', 'integer')
    AND CAST(json_extract(content_json, '$.cost_usd') AS REAL) > 0.0
)";

/// Format a chat's fallback title from its root prompt's first non-empty line, matching the UI's
/// `derive::title_of` (40 chars max with trailing ellipsis).
fn chat_name(title: Option<String>, prompt: Option<String>) -> String {
    if let Some(t) = title.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) {
        return t;
    }
    let line = prompt
        .as_deref()
        .unwrap_or("")
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .trim();
    if line.is_empty() {
        return "New chat".into();
    }
    if line.chars().count() > 40 {
        let cut: String = line.chars().take(39).collect();
        format!("{}\u{2026}", cut.trim_end())
    } else {
        line.to_owned()
    }
}

/// Convert days since 1970-01-01 (proleptic Gregorian) to `YYYY-MM-DD` (Howard Hinnant's
/// `civil_from_days`).
fn format_epoch_day(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}

impl Store {
    /// Aggregate API-equivalent spend and recorded token counts over the last `days` local
    /// calendar days ending on the local day of `now_ms` (shifted by `tz_offset_min`).
    pub fn cost_report(&self, days: u32, tz_offset_min: i32, now_ms: i64) -> DbResult<CostReport> {
        let days = days.clamp(1, 365);
        let tz_ms = i64::from(tz_offset_min) * 60_000;
        let today_day = (now_ms + tz_ms).div_euclid(DAY_MS);
        let start_day = today_day - i64::from(days) + 1;
        // Local midnight of `start_day` (inclusive) and tomorrow (exclusive), in UTC ms.
        let start_ms = start_day * DAY_MS - tz_ms;
        let end_ms = (today_day + 1) * DAY_MS - tz_ms;

        let db = self.db();

        // 1. Daily totals: since created_at >= start_ms, (created_at - start_ms) / DAY_MS is the
        // exact 0-based local day bucket (always >= 0).
        let mut day_buckets: Vec<CostDay> = (0..i64::from(days))
            .map(|i| CostDay {
                day: format_epoch_day(start_day + i),
                usd: 0.0,
            })
            .collect();
        {
            let sql = format!(
                "{SPEND_CTE}
                 SELECT
                   CAST((created_at - ?1) / 86400000 AS INTEGER) AS bucket,
                   SUM(CAST(json_extract(content_json, '$.cost_usd') AS REAL)) AS usd
                 FROM spend
                 GROUP BY bucket"
            );
            let mut stmt = db.prepare(&sql)?;
            let rows = stmt.query_map(params![start_ms, end_ms], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
            })?;
            for row in rows {
                let (bucket, usd) = row?;
                if let Ok(idx) = usize::try_from(bucket)
                    && let Some(slot) = day_buckets.get_mut(idx)
                {
                    slot.usd = usd;
                }
            }
        }
        let total_usd: f64 = day_buckets.iter().map(|d| d.usd).sum();

        // Turns that ran and never told what they cost. One that is still running, or that never
        // started, owes nothing.
        let turns_without_cost = db.query_row(
            "SELECT COUNT(*) FROM (
               SELECT content_json, status, created_at FROM nodes WHERE role = 'assistant'
               UNION ALL
               SELECT content_json, status, created_at FROM asides)
             WHERE created_at >= ?1 AND created_at < ?2
               AND status <> 'streaming'
               AND json_extract(content_json, '$.cost_usd') IS NULL
               AND COALESCE(json_extract(content_json, '$.end'), '') <> 'spawn_failed'",
            params![start_ms, end_ms],
            |r| r.get(0),
        )?;

        // 2. Token totals and conservative prompt-cache savings estimate over turns with usage.
        // Pricing ratios: input = 1x, 1h cache write = 2x (conservative vs 1.25x 5m), cache read =
        // 0.1x (saves 0.9x), output = 5x.
        let tokens_sql = format!(
            "{SPEND_CTE}
             SELECT
               COUNT(*) AS n_usage,
               COALESCE(SUM(COALESCE(json_extract(content_json, '$.usage.input_tokens'), 0)
                          + COALESCE(json_extract(content_json, '$.usage.cache_creation_input_tokens'), 0)), 0),
               COALESCE(SUM(COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0)), 0),
               COALESCE(SUM(COALESCE(json_extract(content_json, '$.usage.output_tokens'), 0)), 0),
               COALESCE(SUM(
                 CASE
                   WHEN COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0) > 0 THEN
                     CAST(json_extract(content_json, '$.cost_usd') AS REAL)
                     * (0.9 * COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0))
                     / NULLIF(
                         COALESCE(json_extract(content_json, '$.usage.input_tokens'), 0)
                         + 2.0 * COALESCE(json_extract(content_json, '$.usage.cache_creation_input_tokens'), 0)
                         + 0.1 * COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0)
                         + 5.0 * COALESCE(json_extract(content_json, '$.usage.output_tokens'), 0),
                         0.0
                       )
                   ELSE 0.0
                 END
               ), 0.0)
             FROM spend
             WHERE json_type(content_json, '$.usage') = 'object'"
        );
        let tokens = db.query_row(&tokens_sql, params![start_ms, end_ms], |r| {
            let n: i64 = r.get(0)?;
            if n == 0 {
                return Ok(None);
            }
            let uncached: i64 = r.get(1)?;
            let cached: i64 = r.get(2)?;
            let output: i64 = r.get(3)?;
            let saved: f64 = r.get(4)?;
            Ok(Some(CostTokens {
                input_uncached: uncached.max(0) as u64,
                input_cached: cached.max(0) as u64,
                output: output.max(0) as u64,
                cache_saved_usd: (saved > 0.0 && saved.is_finite()).then_some(saved),
            }))
        })?;

        // 3. By model.
        let by_model = {
            let sql = format!(
                "{SPEND_CTE}
                 SELECT
                   COALESCE(NULLIF(json_extract(content_json, '$.model'), ''), 'unknown') AS model,
                   SUM(CAST(json_extract(content_json, '$.cost_usd') AS REAL)) AS usd,
                   SUM(CASE WHEN json_type(content_json, '$.usage') = 'object' THEN 1 ELSE 0 END) AS n_usage,
                   SUM(CASE WHEN json_type(content_json, '$.usage') = 'object' THEN
                     COALESCE(json_extract(content_json, '$.usage.input_tokens'), 0)
                     + COALESCE(json_extract(content_json, '$.usage.cache_creation_input_tokens'), 0)
                     + COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0)
                     + COALESCE(json_extract(content_json, '$.usage.output_tokens'), 0)
                   ELSE 0 END) AS toks
                 FROM spend
                 GROUP BY model
                 ORDER BY usd DESC, model ASC"
            );
            let mut stmt = db.prepare(&sql)?;
            let rows = stmt.query_map(params![start_ms, end_ms], |r| {
                let n_usage: i64 = r.get(2)?;
                let toks: i64 = r.get(3)?;
                Ok(CostModel {
                    model: r.get(0)?,
                    usd: r.get(1)?,
                    tokens: (n_usage > 0).then_some(toks.max(0) as u64),
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        // 4. By chat (canonical root_id via `resend_of`, ADR 0005) and rolled up by canvas
        // (project_id). Anchored `btw` asides join their anchor chat's canonical root with the
        // aside's own `project_id`; unanchored asides (`node_id IS NULL`) still roll into their
        // canvas below.
        let by_chat = {
            let mut stmt = db.prepare(
                "WITH RECURSIVE root_map(id, canon_id) AS (
                   SELECT n.id, n.id
                   FROM nodes n
                   WHERE n.parent_id IS NULL
                     AND (
                       json_type(n.content_json, '$.resend_of') != 'integer'
                       OR NOT EXISTS (
                         SELECT 1 FROM nodes o
                         WHERE o.id = CAST(json_extract(n.content_json, '$.resend_of') AS INTEGER)
                           AND o.parent_id IS NULL
                       )
                     )
                   UNION
                   SELECT n.id, rm.canon_id
                   FROM nodes n
                   JOIN root_map rm ON n.parent_id IS NULL
                     AND json_type(n.content_json, '$.resend_of') = 'integer'
                     AND CAST(json_extract(n.content_json, '$.resend_of') AS INTEGER) = rm.id
                 ),
                 tree(id, project_id, root_id, parent_id, deleted_at) AS (
                   SELECT n.id, n.project_id, rm.canon_id, n.parent_id, n.deleted_at
                   FROM nodes n
                   JOIN root_map rm ON rm.id = n.id
                   UNION ALL
                   SELECT n.id, n.project_id, t.root_id, n.parent_id,
                          COALESCE(n.deleted_at, t.deleted_at)
                   FROM nodes n JOIN tree t ON n.parent_id = t.id
                 ),
                 chat_items(root_id, project_id, content_json) AS (
                   SELECT t.root_id, n.project_id, n.content_json
                   FROM nodes n
                   JOIN tree t ON t.id = n.id
                   WHERE n.role = 'assistant'
                     AND n.created_at >= ?1 AND n.created_at < ?2
                     AND json_type(n.content_json, '$.cost_usd') IN ('real', 'integer')
                     AND CAST(json_extract(n.content_json, '$.cost_usd') AS REAL) > 0.0
                   UNION ALL
                   SELECT t.root_id, a.project_id, a.content_json
                   FROM asides a
                   JOIN tree t ON t.id = a.node_id
                   WHERE a.created_at >= ?1 AND a.created_at < ?2
                     AND json_type(a.content_json, '$.cost_usd') IN ('real', 'integer')
                     AND CAST(json_extract(a.content_json, '$.cost_usd') AS REAL) > 0.0
                 ),
                 chat_spend AS (
                   SELECT
                     root_id,
                     project_id,
                     SUM(CAST(json_extract(content_json, '$.cost_usd') AS REAL)) AS usd,
                     SUM(CASE WHEN json_type(content_json, '$.usage') = 'object' THEN 1 ELSE 0 END) AS n_usage,
                     SUM(CASE WHEN json_type(content_json, '$.usage') = 'object' THEN
                       COALESCE(json_extract(content_json, '$.usage.input_tokens'), 0)
                       + COALESCE(json_extract(content_json, '$.usage.cache_creation_input_tokens'), 0)
                       + COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0)
                       + COALESCE(json_extract(content_json, '$.usage.output_tokens'), 0)
                     ELSE 0 END) AS toks
                   FROM chat_items
                   GROUP BY root_id, project_id
                 ),
                 chat_branches AS (
                   SELECT root_id, SUM(child_cnt - 1) AS branches
                   FROM (
                     SELECT root_id, parent_id, COUNT(*) AS child_cnt
                     FROM tree
                     WHERE parent_id IS NOT NULL AND deleted_at IS NULL
                     GROUP BY root_id, parent_id
                     HAVING COUNT(*) > 1
                   )
                   GROUP BY root_id
                 )
                 SELECT
                   cs.root_id,
                   cs.project_id,
                   p.name,
                   json_extract(r.content_json, '$.title'),
                   json_extract(r.content_json, '$.text'),
                   COALESCE(cb.branches, 0),
                   cs.usd,
                   cs.n_usage,
                   cs.toks
                 FROM chat_spend cs
                 JOIN projects p ON p.id = cs.project_id
                 JOIN nodes r ON r.id = cs.root_id
                 LEFT JOIN chat_branches cb ON cb.root_id = cs.root_id
                 ORDER BY cs.usd DESC, cs.root_id ASC",
            )?;
            let rows = stmt.query_map(params![start_ms, end_ms], |r| {
                let title: Option<String> = r.get(3)?;
                let text: Option<String> = r.get(4)?;
                let branches: i64 = r.get(5)?;
                let n_usage: i64 = r.get(7)?;
                let toks: i64 = r.get(8)?;
                Ok(CostChat {
                    root_node: r.get(0)?,
                    project_id: r.get(1)?,
                    project_name: r.get(2)?,
                    name: chat_name(title, text),
                    branches: branches.max(0) as u32,
                    usd: r.get(6)?,
                    tokens: (n_usage > 0).then_some(toks.max(0) as u64),
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut canvases: HashMap<ProjectId, CostCanvas> = HashMap::new();
        for c in &by_chat {
            let entry = canvases.entry(c.project_id).or_insert_with(|| CostCanvas {
                project_id: c.project_id,
                name: c.project_name.clone(),
                chats: 0,
                branches: 0,
                usd: 0.0,
                tokens: None,
            });
            entry.chats += 1;
            entry.branches += c.branches;
            entry.usd += c.usd;
            if let Some(t) = c.tokens {
                entry.tokens = Some(entry.tokens.unwrap_or(0).saturating_add(t));
            }
        }
        // Unanchored asides (`node_id IS NULL`) belong to their canvas without a chat section.
        {
            let mut stmt = db.prepare(
                "SELECT
                   a.project_id,
                   p.name,
                   SUM(CAST(json_extract(a.content_json, '$.cost_usd') AS REAL)) AS usd,
                   SUM(CASE WHEN json_type(a.content_json, '$.usage') = 'object' THEN 1 ELSE 0 END) AS n_usage,
                   SUM(CASE WHEN json_type(a.content_json, '$.usage') = 'object' THEN
                     COALESCE(json_extract(a.content_json, '$.usage.input_tokens'), 0)
                     + COALESCE(json_extract(a.content_json, '$.usage.cache_creation_input_tokens'), 0)
                     + COALESCE(json_extract(a.content_json, '$.usage.cache_read_input_tokens'), 0)
                     + COALESCE(json_extract(a.content_json, '$.usage.output_tokens'), 0)
                   ELSE 0 END) AS toks
                 FROM asides a
                 JOIN projects p ON p.id = a.project_id
                 WHERE a.node_id IS NULL
                   AND a.created_at >= ?1 AND a.created_at < ?2
                   AND json_type(a.content_json, '$.cost_usd') IN ('real', 'integer')
                   AND CAST(json_extract(a.content_json, '$.cost_usd') AS REAL) > 0.0
                 GROUP BY a.project_id",
            )?;
            let rows = stmt.query_map(params![start_ms, end_ms], |r| {
                let n_usage: i64 = r.get(3)?;
                let toks: i64 = r.get(4)?;
                Ok((
                    r.get::<_, ProjectId>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                    (n_usage > 0).then_some(toks.max(0) as u64),
                ))
            })?;
            for row in rows {
                let (project_id, name, usd, tokens) = row?;
                let entry = canvases.entry(project_id).or_insert_with(|| CostCanvas {
                    project_id,
                    name,
                    chats: 0,
                    branches: 0,
                    usd: 0.0,
                    tokens: None,
                });
                entry.usd += usd;
                if let Some(t) = tokens {
                    entry.tokens = Some(entry.tokens.unwrap_or(0).saturating_add(t));
                }
            }
        }
        let mut by_canvas: Vec<CostCanvas> = canvases.into_values().collect();
        by_canvas.sort_by(|a, b| {
            b.usd
                .total_cmp(&a.usd)
                .then_with(|| a.project_id.cmp(&b.project_id))
        });

        Ok(CostReport {
            total_usd,
            turns_without_cost,
            days: day_buckets,
            tokens,
            by_canvas,
            by_chat,
            by_model,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{EndReason, ItemState, NodeContent, NodeStatus, Role, TurnUsage};

    fn open_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("cost.db")).unwrap();
        (dir, store)
    }

    struct TurnSpec<'a> {
        parent: Option<i64>,
        prompt: &'a str,
        title: Option<&'a str>,
        cost_usd: Option<f64>,
        session_cost_usd: Option<f64>,
        model: Option<&'a str>,
        usage: Option<TurnUsage>,
        created_at: i64,
    }

    fn insert_turn(store: &Store, project_id: ProjectId, spec: TurnSpec<'_>) -> i64 {
        let user = store
            .insert_node(
                project_id,
                spec.parent,
                Role::User,
                NodeStatus::Done,
                NodeContent {
                    text: spec.prompt.into(),
                    title: spec.title.map(str::to_owned),
                    ..Default::default()
                },
            )
            .unwrap();
        let asst = store
            .insert_node(
                project_id,
                Some(user.id),
                Role::Assistant,
                NodeStatus::Done,
                NodeContent {
                    text: "ok".into(),
                    cost_usd: spec.cost_usd,
                    session_cost_usd: spec.session_cost_usd,
                    model: spec.model.map(str::to_owned),
                    usage: spec.usage,
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .db()
            .execute(
                "UPDATE nodes SET created_at = ?2, updated_at = ?2 WHERE id IN (?1, ?3)",
                params![user.id, spec.created_at, asst.id],
            )
            .unwrap();
        asst.id
    }

    #[test]
    fn civil_date_handles_epoch_leap_days_and_year_rollover() {
        assert_eq!(format_epoch_day(0), "1970-01-01");
        assert_eq!(format_epoch_day(11_016), "2000-02-29");
        assert_eq!(format_epoch_day(19_782), "2024-02-29");
        assert_eq!(format_epoch_day(19_783), "2024-03-01");
        assert_eq!(format_epoch_day(20_795), "2026-12-08");
    }

    #[test]
    fn empty_store_returns_zeroed_day_buckets_and_no_tokens() {
        let (_dir, store) = open_store();
        // 2026-12-08 15:00:00 UTC = day 20795 * DAY_MS + 15h
        let now = 20_795 * DAY_MS + 15 * 3_600_000;
        let r = store.cost_report(30, 0, now).unwrap();
        assert_eq!(r.total_usd, 0.0);
        assert_eq!(r.days.len(), 30);
        assert_eq!(r.days[0].day, "2026-11-09");
        assert_eq!(r.days[29].day, "2026-12-08");
        assert!(r.days.iter().all(|d| d.usd == 0.0));
        assert!(r.tokens.is_none());
        assert!(r.by_canvas.is_empty());
        assert!(r.by_chat.is_empty());
        assert!(r.by_model.is_empty());
    }

    #[test]
    fn turns_whose_cost_is_unknown_are_counted_and_never_priced() {
        let (_dir, store) = open_store();
        let p = store.add_project("/p/c", "c").unwrap().id;
        let now = 20_795 * DAY_MS;
        for cost_usd in [Some(1.0), Some(0.0), None, None] {
            insert_turn(
                &store,
                p,
                TurnSpec {
                    parent: None,
                    prompt: "q",
                    title: None,
                    cost_usd,
                    session_cost_usd: None,
                    model: None,
                    usage: None,
                    created_at: now,
                },
            );
        }
        // One that never ran, and one that still does.
        let odd = |status, end| {
            let c = NodeContent {
                end,
                ..Default::default()
            };
            let n = (store.insert_node(p, None, Role::Assistant, status, c)).unwrap();
            store
                .db()
                .execute(
                    "UPDATE nodes SET created_at = ?2 WHERE id = ?1",
                    params![n.id, now],
                )
                .unwrap();
        };
        odd(NodeStatus::Error, Some(EndReason::SpawnFailed));
        odd(NodeStatus::Streaming, None);
        let r = store.cost_report(1, 0, now).unwrap();
        assert_eq!((r.turns_without_cost, r.total_usd), (2, 1.0));
    }

    /// Aggregates per-turn `cost_usd` (never `session_cost_usd`), respects local-day timezone
    /// boundaries, includes archived canvases, counts branches, and mixes turns with/without usage.
    #[test]
    fn cost_report_aggregates_per_turn_cost_tz_buckets_archived_canvases_and_tokens() {
        let (_dir, store) = open_store();
        let active = store.add_project("/p/clerse", "clerse").unwrap();
        let archived = store.add_project("/p/old", "old-lab").unwrap();
        store
            .update_project(archived.id, None, Some(ItemState::Archived))
            .unwrap()
            .unwrap();

        // Now = 2026-12-08 02:00 UTC. At UTC-5 (-300 min), local time is 2026-12-07 21:00!
        // Window of 3 days: 2026-12-05, 2026-12-06, 2026-12-07.
        // Local midnight of 2026-12-05 = 2026-12-05 05:00 UTC.
        let dec5_utc0 = 20_792 * DAY_MS;
        let dec7_utc0 = 20_794 * DAY_MS;
        let dec8_utc0 = 20_795 * DAY_MS;
        let now = dec8_utc0 + 2 * 3_600_000; // 2026-12-08 02:00 UTC -> local 2026-12-07 21:00

        // Turn 0: 2026-12-05 04:59 UTC (= local 2026-12-04 23:59) -> OUTSIDE 3-day window!
        insert_turn(
            &store,
            active.id,
            TurnSpec {
                parent: None,
                prompt: "too old",
                title: None,
                cost_usd: Some(99.0),
                session_cost_usd: Some(99.0),
                model: Some("claude-opus-5-5"),
                usage: None,
                created_at: dec5_utc0 + 4 * 3_600_000 + 59 * 60_000,
            },
        );

        // Turn 1: 2026-12-07 04:30 UTC (= local 2026-12-06 23:30) -> bucket 2026-12-06!
        // Has usage; session_cost_usd is huge (50.0) and MUST be ignored in favor of cost_usd (2.5).
        let a1 = insert_turn(
            &store,
            active.id,
            TurnSpec {
                parent: None,
                prompt: "fix bridge",
                title: Some("Permission bridge"),
                cost_usd: Some(2.5),
                session_cost_usd: Some(50.0),
                model: Some("claude-opus-5-5"),
                usage: Some(TurnUsage {
                    input_tokens: 100,
                    cache_creation_input_tokens: 900,
                    cache_read_input_tokens: 9_000,
                    output_tokens: 500,
                }),
                created_at: dec7_utc0 + 4 * 3_600_000 + 30 * 60_000,
            },
        );

        // Turn 2: continuation + a branch off a1 on 2026-12-07 05:30 UTC (= local 2026-12-07 00:30).
        // Has NO usage (old row) -> contributes $1.50, not tokens.
        insert_turn(
            &store,
            active.id,
            TurnSpec {
                parent: Some(a1),
                prompt: "follow up",
                title: None,
                cost_usd: Some(1.0),
                session_cost_usd: Some(51.0),
                model: Some("claude-opus-5-5"),
                usage: None,
                created_at: dec7_utc0 + 5 * 3_600_000 + 30 * 60_000,
            },
        );
        insert_turn(
            &store,
            active.id,
            TurnSpec {
                parent: Some(a1),
                prompt: "fork idea",
                title: None,
                cost_usd: Some(0.5),
                session_cost_usd: Some(51.5),
                model: Some("claude-haiku-5-5"),
                usage: None,
                created_at: dec7_utc0 + 6 * 3_600_000,
            },
        );

        // Turn 3: archived canvas on 2026-12-05 05:00 UTC (= local 2026-12-05 00:00, exact start).
        // No usage -> row tokens = None.
        insert_turn(
            &store,
            archived.id,
            TurnSpec {
                parent: None,
                prompt: "archived experiment prompt",
                title: None,
                cost_usd: Some(3.0),
                session_cost_usd: Some(3.0),
                model: Some("claude-sonnet-5-5"),
                usage: None,
                created_at: dec5_utc0 + 5 * 3_600_000,
            },
        );

        let r = store.cost_report(3, -300, now).unwrap();
        assert!((r.total_usd - 7.0).abs() < 1e-9, "total: {}", r.total_usd);
        assert_eq!(r.days.len(), 3);
        assert_eq!(r.days[0].day, "2026-12-05");
        assert!((r.days[0].usd - 3.0).abs() < 1e-9);
        assert_eq!(r.days[1].day, "2026-12-06");
        assert!((r.days[1].usd - 2.5).abs() < 1e-9);
        assert_eq!(r.days[2].day, "2026-12-07");
        assert!((r.days[2].usd - 1.5).abs() < 1e-9);

        let toks = r.tokens.expect("one turn had usage");
        assert_eq!(toks.input_uncached, 1_000);
        assert_eq!(toks.input_cached, 9_000);
        assert_eq!(toks.output, 500);
        assert!(toks.cache_saved_usd.unwrap() > 0.0);

        // Canvases sorted by usd desc: clerse ($4.00, 1 chat, 1 branch, 10500 tok), old-lab ($3.00, 1 chat, 0 branches, None).
        assert_eq!(r.by_canvas.len(), 2);
        assert_eq!(r.by_canvas[0].name, "clerse");
        assert!((r.by_canvas[0].usd - 4.0).abs() < 1e-9);
        assert_eq!(r.by_canvas[0].chats, 1);
        assert_eq!(r.by_canvas[0].branches, 1);
        assert_eq!(r.by_canvas[0].tokens, Some(10_500));
        assert_eq!(r.by_canvas[1].name, "old-lab");
        assert!((r.by_canvas[1].usd - 3.0).abs() < 1e-9);
        assert_eq!(r.by_canvas[1].chats, 1);
        assert_eq!(r.by_canvas[1].branches, 0);
        assert_eq!(r.by_canvas[1].tokens, None);

        // Chats sorted by usd desc.
        assert_eq!(r.by_chat.len(), 2);
        assert_eq!(r.by_chat[0].name, "Permission bridge");
        assert_eq!(r.by_chat[0].branches, 1);
        assert_eq!(r.by_chat[0].tokens, Some(10_500));
        assert_eq!(r.by_chat[1].name, "archived experiment prompt");
        assert_eq!(r.by_chat[1].project_name, "old-lab");
        assert_eq!(r.by_chat[1].tokens, None);

        // Models sorted by usd desc: opus ($3.50, Some(10500)), sonnet ($3.00, None), haiku ($0.50, None).
        assert_eq!(r.by_model.len(), 3);
        assert_eq!(r.by_model[0].model, "claude-opus-5-5");
        assert!((r.by_model[0].usd - 3.5).abs() < 1e-9);
        assert_eq!(r.by_model[0].tokens, Some(10_500));
        assert_eq!(r.by_model[1].model, "claude-sonnet-5-5");
        assert_eq!(r.by_model[1].tokens, None);
        assert_eq!(r.by_model[2].model, "claude-haiku-5-5");
        assert_eq!(r.by_model[2].tokens, None);
    }

    #[test]
    fn turns_without_any_usage_return_none_tokens_everywhere() {
        let (_dir, store) = open_store();
        let p = store.add_project("/p/a", "a").unwrap();
        let now = 20_795 * DAY_MS + 3_600_000;
        insert_turn(
            &store,
            p.id,
            TurnSpec {
                parent: None,
                prompt: "legacy turn",
                title: None,
                cost_usd: Some(4.25),
                session_cost_usd: None,
                model: Some("claude-sonnet-5-5"),
                usage: None,
                created_at: now - 1_000,
            },
        );
        let r = store.cost_report(7, 0, now).unwrap();
        assert!((r.total_usd - 4.25).abs() < 1e-9);
        assert!(r.tokens.is_none());
        assert_eq!(r.by_canvas[0].tokens, None);
        assert_eq!(r.by_chat[0].tokens, None);
        assert_eq!(r.by_model[0].tokens, None);
    }

    struct AsideSpec<'a> {
        node_id: Option<i64>,
        cost_usd: Option<f64>,
        session_cost_usd: Option<f64>,
        model: Option<&'a str>,
        usage: Option<TurnUsage>,
        created_at: i64,
    }

    fn insert_aside_with_cost(store: &Store, project_id: ProjectId, spec: AsideSpec<'_>) -> i64 {
        let mut a = store
            .insert_aside(project_id, spec.node_id, spec.node_id, "quick btw")
            .unwrap();
        a.status = NodeStatus::Done;
        a.content = clerse_protocol::NodeContent {
            text: "answer".into(),
            cost_usd: spec.cost_usd,
            session_cost_usd: spec.session_cost_usd,
            model: spec.model.map(str::to_owned),
            usage: spec.usage,
            ..Default::default()
        };
        store.save_aside(&a).unwrap();
        store
            .db()
            .execute(
                "UPDATE asides SET created_at = ?2, updated_at = ?2 WHERE id = ?1",
                params![a.id, spec.created_at],
            )
            .unwrap();
        a.id
    }

    #[test]
    fn cost_report_includes_btw_asides_in_every_total() {
        let (_dir, store) = open_store();
        let p1 = store.add_project("/p/clerse", "clerse").unwrap();
        let p2 = store.add_project("/p/notes", "notes").unwrap();

        let day0 = 20_794 * DAY_MS; // 2026-12-07 UTC
        let day1 = 20_795 * DAY_MS; // 2026-12-08 UTC
        let now = day1 + 12 * 3_600_000;

        // Chat 1: assistant turn on day 0 ($1.00, opus) + btw aside on day 1 ($0.50, haiku).
        let a1 = insert_turn(
            &store,
            p1.id,
            TurnSpec {
                parent: None,
                prompt: "build feature",
                title: Some("Feature chat"),
                cost_usd: Some(1.0),
                session_cost_usd: Some(1.0),
                model: Some("claude-opus-5-5"),
                usage: Some(TurnUsage {
                    input_tokens: 100,
                    cache_creation_input_tokens: 0,
                    cache_read_input_tokens: 0,
                    output_tokens: 50,
                }),
                created_at: day0 + 3_600_000,
            },
        );
        insert_aside_with_cost(
            &store,
            p1.id,
            AsideSpec {
                node_id: Some(a1),
                cost_usd: Some(0.5),
                session_cost_usd: Some(99.0), // session_cost_usd must be ignored
                model: Some("claude-haiku-5-5"),
                usage: Some(TurnUsage {
                    input_tokens: 200,
                    cache_creation_input_tokens: 300,
                    cache_read_input_tokens: 4_000,
                    output_tokens: 100,
                }),
                created_at: day1 + 3_600_000,
            },
        );

        // Chat 2: assistant turn BEFORE window, but an in-window btw aside anchored on it ($0.75).
        let old_a = insert_turn(
            &store,
            p1.id,
            TurnSpec {
                parent: None,
                prompt: "old chat prompt",
                title: Some("Old chat"),
                cost_usd: Some(5.0),
                session_cost_usd: Some(5.0),
                model: Some("claude-opus-5-5"),
                usage: None,
                created_at: day0 - 5 * DAY_MS,
            },
        );
        insert_aside_with_cost(
            &store,
            p1.id,
            AsideSpec {
                node_id: Some(old_a),
                cost_usd: Some(0.75),
                session_cost_usd: Some(5.75),
                model: Some("claude-opus-5-5"),
                usage: None,
                created_at: day1 + 2 * 3_600_000,
            },
        );

        // Out-of-window aside must be excluded.
        insert_aside_with_cost(
            &store,
            p1.id,
            AsideSpec {
                node_id: Some(a1),
                cost_usd: Some(42.0),
                session_cost_usd: Some(42.0),
                model: Some("claude-opus-5-5"),
                usage: None,
                created_at: day0 - 2 * DAY_MS,
            },
        );

        // Unanchored aside in p2 (node_id = None): still counts in total, days, tokens, model, canvas.
        insert_aside_with_cost(
            &store,
            p2.id,
            AsideSpec {
                node_id: None,
                cost_usd: Some(0.25),
                session_cost_usd: Some(0.25),
                model: Some("claude-sonnet-5-5"),
                usage: Some(TurnUsage {
                    input_tokens: 50,
                    cache_creation_input_tokens: 0,
                    cache_read_input_tokens: 0,
                    output_tokens: 50,
                }),
                created_at: day1 + 4 * 3_600_000,
            },
        );

        let r = store.cost_report(2, 0, now).unwrap();
        assert!((r.total_usd - 2.5).abs() < 1e-9, "total: {}", r.total_usd);
        assert!((r.days[0].usd - 1.0).abs() < 1e-9);
        assert!((r.days[1].usd - 1.5).abs() < 1e-9);

        let toks = r.tokens.expect("tokens recorded");
        assert_eq!(toks.input_uncached, 100 + 200 + 300 + 50);
        assert_eq!(toks.input_cached, 4_000);
        assert_eq!(toks.output, 50 + 100 + 50);
        assert!(toks.cache_saved_usd.unwrap() > 0.0);

        // by_model: opus $1.75 (150 tok from a1), haiku $0.50 (4600 tok), sonnet $0.25 (100 tok).
        assert_eq!(r.by_model.len(), 3);
        assert_eq!(r.by_model[0].model, "claude-opus-5-5");
        assert!((r.by_model[0].usd - 1.75).abs() < 1e-9);
        assert_eq!(r.by_model[0].tokens, Some(150));
        assert_eq!(r.by_model[1].model, "claude-haiku-5-5");
        assert!((r.by_model[1].usd - 0.5).abs() < 1e-9);
        assert_eq!(r.by_model[1].tokens, Some(4_600));
        assert_eq!(r.by_model[2].model, "claude-sonnet-5-5");
        assert!((r.by_model[2].usd - 0.25).abs() < 1e-9);
        assert_eq!(r.by_model[2].tokens, Some(100));

        // by_chat: Feature chat ($1.50, 4750 tok) and Old chat ($0.75, None tok).
        assert_eq!(r.by_chat.len(), 2);
        assert_eq!(r.by_chat[0].name, "Feature chat");
        assert!((r.by_chat[0].usd - 1.5).abs() < 1e-9);
        assert_eq!(r.by_chat[0].tokens, Some(4_750));
        assert_eq!(r.by_chat[1].name, "Old chat");
        assert!((r.by_chat[1].usd - 0.75).abs() < 1e-9);
        assert_eq!(r.by_chat[1].tokens, None);

        // by_canvas: clerse ($2.25, 2 chats, 4750 tok), notes ($0.25, 0 chats, 100 tok).
        assert_eq!(r.by_canvas.len(), 2);
        assert_eq!(r.by_canvas[0].name, "clerse");
        assert!((r.by_canvas[0].usd - 2.25).abs() < 1e-9);
        assert_eq!(r.by_canvas[0].chats, 2);
        assert_eq!(r.by_canvas[0].tokens, Some(4_750));
        assert_eq!(r.by_canvas[1].name, "notes");
        assert!((r.by_canvas[1].usd - 0.25).abs() < 1e-9);
        assert_eq!(r.by_canvas[1].chats, 0);
        assert_eq!(r.by_canvas[1].tokens, Some(100));
    }

    #[test]
    fn cost_report_merges_resent_root_chain_into_one_section() {
        let (_dir, store) = open_store();
        let p = store.add_project("/p/clerse", "clerse").unwrap();
        let now = 20_795 * DAY_MS + 12 * 3_600_000;

        let insert_root_attempt = |prompt: &str,
                                   title: Option<&str>,
                                   resend_of: Option<i64>,
                                   cost_usd: f64,
                                   in_tok: u64|
         -> (i64, i64) {
            let u = store
                .insert_node(
                    p.id,
                    None,
                    Role::User,
                    NodeStatus::Done,
                    NodeContent {
                        text: prompt.into(),
                        title: title.map(str::to_owned),
                        resend_of,
                        ..Default::default()
                    },
                )
                .unwrap();
            let a = store
                .insert_node(
                    p.id,
                    Some(u.id),
                    Role::Assistant,
                    NodeStatus::Done,
                    NodeContent {
                        text: "ok".into(),
                        cost_usd: Some(cost_usd),
                        model: Some("claude-opus-5-5".into()),
                        usage: Some(TurnUsage {
                            input_tokens: in_tok,
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                )
                .unwrap();
            store
                .db()
                .execute(
                    "UPDATE nodes SET created_at = ?2, updated_at = ?2 WHERE id IN (?1, ?3)",
                    params![u.id, now - 1_000, a.id],
                )
                .unwrap();
            (u.id, a.id)
        };

        let (u1, _a1) = insert_root_attempt("first try", Some("One section"), None, 1.0, 1_000);
        let (u2, a2) = insert_root_attempt("second try", None, Some(u1), 2.0, 2_000);
        let (_u3, _a3) = insert_root_attempt("third try", None, Some(u2), 0.5, 500);
        // An aside anchored on a re-asked attempt rolls into the same canonical root.
        insert_aside_with_cost(
            &store,
            p.id,
            AsideSpec {
                node_id: Some(a2),
                cost_usd: Some(0.25),
                session_cost_usd: None,
                model: Some("claude-opus-5-5"),
                usage: Some(TurnUsage {
                    input_tokens: 250,
                    ..Default::default()
                }),
                created_at: now - 500,
            },
        );

        let r = store.cost_report(7, 0, now).unwrap();
        assert!((r.total_usd - 3.75).abs() < 1e-9);
        assert_eq!(
            r.by_chat.len(),
            1,
            "re-asked roots stay one section: {:?}",
            r.by_chat
        );
        assert_eq!(r.by_chat[0].root_node, u1);
        assert_eq!(r.by_chat[0].name, "One section");
        assert!((r.by_chat[0].usd - 3.75).abs() < 1e-9);
        assert_eq!(r.by_chat[0].tokens, Some(3_750));
        assert_eq!(r.by_canvas.len(), 1);
        assert_eq!(r.by_canvas[0].chats, 1);
        assert!((r.by_canvas[0].usd - 3.75).abs() < 1e-9);
    }

    #[test]
    fn internal_aside_cost_is_counted_and_hidden_from_aside_history() {
        let (_dir, store) = open_store();
        let p = store.add_project("/tmp/desc-cost", "desc-cost").unwrap();
        let u = store
            .insert_node(
                p.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent {
                    text: "hello".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let a = store
            .insert_node(
                p.id,
                Some(u.id),
                Role::Assistant,
                NodeStatus::Done,
                NodeContent {
                    text: "world".into(),
                    cost_usd: Some(0.50),
                    model: Some("claude-haiku-5-5".into()),
                    usage: Some(TurnUsage {
                        input_tokens: 100,
                        output_tokens: 50,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        let describe_content = NodeContent {
            cost_usd: Some(0.15),
            model: Some("claude-haiku-5-5".into()),
            usage: Some(TurnUsage {
                input_tokens: 20,
                cache_read_input_tokens: 500,
                output_tokens: 15,
                ..Default::default()
            }),
            ..Default::default()
        };
        let internal_id = store
            .record_internal_aside_cost(p.id, u.id, Some(a.id), &describe_content)
            .unwrap();

        // Hidden from btw history and direct aside lookups.
        assert!(store.list_asides(p.id).unwrap().is_empty());
        assert!(store.get_aside(internal_id).unwrap().is_none());
        assert!(!store.soft_delete_aside(internal_id).unwrap());

        // Included in every cost breakdown for the chat and canvas.
        let r = store.cost_report(7, 0, super::super::now_ms()).unwrap();
        assert!((r.total_usd - 0.65).abs() < 1e-9, "{r:?}");
        assert_eq!(r.by_chat.len(), 1);
        assert_eq!(r.by_chat[0].root_node, u.id);
        assert!((r.by_chat[0].usd - 0.65).abs() < 1e-9);
        assert_eq!(r.by_chat[0].tokens, Some(685));
        assert_eq!(r.by_canvas.len(), 1);
        assert!((r.by_canvas[0].usd - 0.65).abs() < 1e-9);
    }
}
