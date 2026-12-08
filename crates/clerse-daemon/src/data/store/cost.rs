//! Cost aggregation (`usage.cost`): SQL over assistant nodes' per-turn `cost_usd` (never
//! `session_cost_usd`) and recorded `usage` token counts, bucketed by local calendar day from the
//! client's UTC offset. Archived canvases are included (money was spent).

use super::{DbResult, Store};
use clerse_protocol::{
    CostCanvas, CostChat, CostDay, CostModel, CostReport, CostTokens, ProjectId,
};
use rusqlite::params;
use std::collections::HashMap;

const DAY_MS: i64 = 86_400_000;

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
            let mut stmt = db.prepare(
                "SELECT
                   CAST((created_at - ?1) / 86400000 AS INTEGER) AS bucket,
                   SUM(CAST(json_extract(content_json, '$.cost_usd') AS REAL)) AS usd
                 FROM nodes
                 WHERE role = 'assistant'
                   AND created_at >= ?1 AND created_at < ?2
                   AND json_type(content_json, '$.cost_usd') IN ('real', 'integer')
                   AND CAST(json_extract(content_json, '$.cost_usd') AS REAL) > 0.0
                 GROUP BY bucket",
            )?;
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

        // 2. Token totals and conservative prompt-cache savings estimate over turns with usage.
        // Pricing ratios: input = 1x, 1h cache write = 2x (conservative vs 1.25x 5m), cache read =
        // 0.1x (saves 0.9x), output = 5x.
        let tokens = db.query_row(
            "SELECT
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
             FROM nodes
             WHERE role = 'assistant'
               AND created_at >= ?1 AND created_at < ?2
               AND json_type(content_json, '$.cost_usd') IN ('real', 'integer')
               AND CAST(json_extract(content_json, '$.cost_usd') AS REAL) > 0.0
               AND json_type(content_json, '$.usage') = 'object'",
            params![start_ms, end_ms],
            |r| {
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
            },
        )?;

        // 3. By model.
        let by_model = {
            let mut stmt = db.prepare(
                "SELECT
                   COALESCE(NULLIF(json_extract(content_json, '$.model'), ''), 'unknown') AS model,
                   SUM(CAST(json_extract(content_json, '$.cost_usd') AS REAL)) AS usd,
                   SUM(CASE WHEN json_type(content_json, '$.usage') = 'object' THEN 1 ELSE 0 END) AS n_usage,
                   SUM(CASE WHEN json_type(content_json, '$.usage') = 'object' THEN
                     COALESCE(json_extract(content_json, '$.usage.input_tokens'), 0)
                     + COALESCE(json_extract(content_json, '$.usage.cache_creation_input_tokens'), 0)
                     + COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0)
                     + COALESCE(json_extract(content_json, '$.usage.output_tokens'), 0)
                   ELSE 0 END) AS toks
                 FROM nodes
                 WHERE role = 'assistant'
                   AND created_at >= ?1 AND created_at < ?2
                   AND json_type(content_json, '$.cost_usd') IN ('real', 'integer')
                   AND CAST(json_extract(content_json, '$.cost_usd') AS REAL) > 0.0
                 GROUP BY model
                 ORDER BY usd DESC, model ASC",
            )?;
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

        // 4. By chat (root_id) and rolled up by canvas (project_id).
        let by_chat = {
            let mut stmt = db.prepare(
                "WITH RECURSIVE tree(id, project_id, root_id, parent_id, deleted_at) AS (
                   SELECT id, project_id, id, parent_id, deleted_at
                   FROM nodes WHERE parent_id IS NULL
                   UNION ALL
                   SELECT n.id, n.project_id, t.root_id, n.parent_id,
                          COALESCE(n.deleted_at, t.deleted_at)
                   FROM nodes n JOIN tree t ON n.parent_id = t.id
                 ),
                 chat_spend AS (
                   SELECT
                     t.root_id,
                     t.project_id,
                     SUM(CAST(json_extract(n.content_json, '$.cost_usd') AS REAL)) AS usd,
                     SUM(CASE WHEN json_type(n.content_json, '$.usage') = 'object' THEN 1 ELSE 0 END) AS n_usage,
                     SUM(CASE WHEN json_type(n.content_json, '$.usage') = 'object' THEN
                       COALESCE(json_extract(n.content_json, '$.usage.input_tokens'), 0)
                       + COALESCE(json_extract(n.content_json, '$.usage.cache_creation_input_tokens'), 0)
                       + COALESCE(json_extract(n.content_json, '$.usage.cache_read_input_tokens'), 0)
                       + COALESCE(json_extract(n.content_json, '$.usage.output_tokens'), 0)
                     ELSE 0 END) AS toks
                   FROM nodes n
                   JOIN tree t ON t.id = n.id
                   WHERE n.role = 'assistant'
                     AND n.created_at >= ?1 AND n.created_at < ?2
                     AND json_type(n.content_json, '$.cost_usd') IN ('real', 'integer')
                     AND CAST(json_extract(n.content_json, '$.cost_usd') AS REAL) > 0.0
                   GROUP BY t.root_id, t.project_id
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
        let mut by_canvas: Vec<CostCanvas> = canvases.into_values().collect();
        by_canvas.sort_by(|a, b| {
            b.usd
                .total_cmp(&a.usd)
                .then_with(|| a.project_id.cmp(&b.project_id))
        });

        Ok(CostReport {
            total_usd,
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
    use clerse_protocol::{ItemState, NodeContent, NodeStatus, Role, TurnUsage};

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
}
