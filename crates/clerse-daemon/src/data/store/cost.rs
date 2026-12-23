//! Cost aggregation (`usage.cost`): SQL over assistant nodes' and `btw` asides' per-turn
//! `cost_usd` (never `session_cost_usd`) and recorded `usage` token counts, bucketed by local
//! calendar day from the client's UTC offset. A CLI that tells tokens and no price is in the report
//! with its tokens. Archived canvases are included (money was spent).

use super::{DbResult, Store};
use clerse_protocol::{
    CostCanvas, CostChat, CostDay, CostModel, CostReport, CostTokens, ProjectId,
};
use rusqlite::params;
use std::collections::HashMap;

const DAY_MS: i64 = 86_400_000;

/// What a turn is known to have cost, as SQL over the column `c` with its content: 0 when its CLI
/// told no price.
fn usd_of(c: &str) -> String {
    format!(
        "CASE WHEN json_type({c}, '$.cost_usd') IN ('real', 'integer')
              THEN MAX(CAST(json_extract({c}, '$.cost_usd') AS REAL), 0.0) ELSE 0.0 END"
    )
}

/// The tokens a turn told, as SQL over the column `c` with its content; NULL when it told none.
fn tokens_of(c: &str) -> String {
    format!(
        "CASE WHEN json_type({c}, '$.usage') = 'object' THEN
           COALESCE(json_extract({c}, '$.usage.input_tokens'), 0)
           + COALESCE(json_extract({c}, '$.usage.cache_creation_input_tokens'), 0)
           + COALESCE(json_extract({c}, '$.usage.cache_read_input_tokens'), 0)
           + COALESCE(json_extract({c}, '$.usage.output_tokens'), 0) END"
    )
}

/// The turns in `[?1, ?2)` whose cost or tokens are known: assistant `nodes` and `btw` `asides`.
fn spend_cte() -> String {
    let (usd, toks) = (usd_of("content_json"), tokens_of("content_json"));
    format!(
        "WITH spend(created_at, content_json, usd, toks) AS (
           SELECT * FROM (
             SELECT created_at, content_json, {usd} AS usd, {toks} AS toks
             FROM nodes
             WHERE role = 'assistant' AND created_at >= ?1 AND created_at < ?2
             UNION ALL
             SELECT created_at, content_json, {usd}, {toks}
             FROM asides
             WHERE created_at >= ?1 AND created_at < ?2
           ) WHERE usd > 0.0 OR toks > 0
         )"
    )
}

/// A sum of tokens as the report has it.
fn count(toks: Option<i64>) -> Option<u64> {
    toks.map(|t| t.max(0) as u64)
}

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

        let db = self.snapshot()?.db;
        let spend = spend_cte();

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
                "{spend}
                 SELECT
                   CAST((created_at - ?1) / 86400000 AS INTEGER) AS bucket,
                   SUM(usd)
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
        // started, owes nothing; an agent's cost is in the turn that started it.
        let turns_without_cost = db.query_row(
            "SELECT COUNT(*) FROM (
               SELECT content_json, status, created_at FROM nodes
               WHERE role = 'assistant' AND agent_id IS NULL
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
            "{spend}
             SELECT
               COUNT(*) AS n_usage,
               COALESCE(SUM(COALESCE(json_extract(content_json, '$.usage.input_tokens'), 0)
                          + COALESCE(json_extract(content_json, '$.usage.cache_creation_input_tokens'), 0)), 0),
               COALESCE(SUM(COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0)), 0),
               COALESCE(SUM(COALESCE(json_extract(content_json, '$.usage.output_tokens'), 0)), 0),
               COALESCE(SUM(
                 CASE
                   WHEN COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0) > 0 THEN
                     usd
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
             WHERE toks IS NOT NULL"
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
                "{spend}
                 SELECT
                   COALESCE(NULLIF(json_extract(content_json, '$.model'), ''), 'unknown') AS model,
                   SUM(usd) AS usd,
                   SUM(toks) AS toks
                 FROM spend
                 GROUP BY model
                 ORDER BY 2 DESC, 3 DESC, model ASC"
            );
            let mut stmt = db.prepare(&sql)?;
            let rows = stmt.query_map(params![start_ms, end_ms], |r| {
                Ok(CostModel {
                    model: r.get(0)?,
                    usd: r.get(1)?,
                    tokens: count(r.get(2)?),
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        // 4. By chat (its first message's first attempt, ADR 0024; an agent's chat counts to the
        // one it was started in) and rolled up by canvas
        // (project_id). Anchored `btw` asides join their anchor chat's canonical root with the
        // aside's own `project_id`; unanchored asides (`node_id IS NULL`) still roll into their
        // canvas below.
        let by_chat = {
            let (usd, toks) = (usd_of("n.content_json"), tokens_of("n.content_json"));
            let (aside_usd, aside_toks) = (usd_of("a.content_json"), tokens_of("a.content_json"));
            let mut stmt = db.prepare(&format!(
                "WITH RECURSIVE tree(id, project_id, root_id, parent_id, resend_of, deleted_at) AS (
                   SELECT id, project_id,
                          COALESCE((SELECT chat_id FROM agents a WHERE a.id = agent_id), resend_of, id),
                          parent_id, resend_of, deleted_at
                   FROM nodes WHERE parent_id IS NULL
                   UNION ALL
                   SELECT n.id, n.project_id, t.root_id, n.parent_id, n.resend_of,
                          COALESCE(n.deleted_at, t.deleted_at)
                   FROM nodes n JOIN tree t ON n.parent_id = t.id
                 ),
                 chat_items(root_id, project_id, usd, toks) AS (
                   SELECT t.root_id, n.project_id, {usd}, {toks}
                   FROM nodes n
                   JOIN tree t ON t.id = n.id
                   WHERE n.role = 'assistant'
                     AND n.created_at >= ?1 AND n.created_at < ?2
                   UNION ALL
                   SELECT t.root_id, a.project_id, {aside_usd}, {aside_toks}
                   FROM asides a
                   JOIN tree t ON t.id = a.node_id
                   WHERE a.created_at >= ?1 AND a.created_at < ?2
                 ),
                 chat_spend AS (
                   SELECT
                     root_id,
                     project_id,
                     SUM(usd) AS usd,
                     SUM(toks) AS toks
                   FROM chat_items
                   WHERE usd > 0.0 OR toks > 0
                   GROUP BY root_id, project_id
                 ),
                 chat_branches AS (
                   SELECT root_id, SUM(child_cnt - 1) AS branches
                   FROM (
                     SELECT root_id, parent_id, COUNT(*) AS child_cnt
                     FROM tree
                     WHERE parent_id IS NOT NULL AND deleted_at IS NULL AND resend_of IS NULL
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
                   cs.toks
                 FROM chat_spend cs
                 JOIN projects p ON p.id = cs.project_id
                 JOIN nodes r ON r.id = cs.root_id
                 LEFT JOIN chat_branches cb ON cb.root_id = cs.root_id
                 ORDER BY cs.usd DESC, cs.toks DESC, cs.root_id ASC"
            ))?;
            let rows = stmt.query_map(params![start_ms, end_ms], |r| {
                let title: Option<String> = r.get(3)?;
                let text: Option<String> = r.get(4)?;
                let branches: i64 = r.get(5)?;
                Ok(CostChat {
                    root_node: r.get(0)?,
                    project_id: r.get(1)?,
                    project_name: r.get(2)?,
                    name: chat_name(title, text),
                    branches: branches.max(0) as u32,
                    usd: r.get(6)?,
                    tokens: count(r.get(7)?),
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
            let (usd, toks) = (usd_of("a.content_json"), tokens_of("a.content_json"));
            let mut stmt = db.prepare(&format!(
                "SELECT project_id, name, SUM(usd), SUM(toks)
                 FROM (
                   SELECT a.project_id, p.name, {usd} AS usd, {toks} AS toks
                   FROM asides a
                   JOIN projects p ON p.id = a.project_id
                   WHERE a.node_id IS NULL AND a.created_at >= ?1 AND a.created_at < ?2
                 )
                 WHERE usd > 0.0 OR toks > 0
                 GROUP BY project_id"
            ))?;
            let rows = stmt.query_map(params![start_ms, end_ms], |r| {
                Ok((
                    r.get::<_, ProjectId>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                    count(r.get(3)?),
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
                .then_with(|| b.tokens.cmp(&a.tokens))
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
mod tests;
