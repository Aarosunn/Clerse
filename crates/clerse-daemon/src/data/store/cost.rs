use super::{DbResult, Store};
use clerse_protocol::{
    CostCanvas, CostChat, CostDay, CostModel, CostReport, CostTokens, ProjectId,
};
use jiff::{ToSpan, Zoned};
use rusqlite::params;
use std::collections::HashMap;

/// [`clerse_protocol::Node::toward_chat`] of the row `n`.
const TOWARD_CHAT: &str = "COALESCE(n.parent_id, n.resend_of,
    CASE WHEN json_extract(n.content_json, '$.branch_head')
          AND json_extract(n.content_json, '$.detached_from') IS NULL
         THEN json_extract(n.content_json, '$.branch_of') END)";

fn usd_of(c: &str) -> String {
    format!(
        "CASE WHEN json_type({c}, '$.cost_usd') IN ('real', 'integer')
              THEN MAX(CAST(json_extract({c}, '$.cost_usd') AS REAL), 0.0) ELSE 0.0 END"
    )
}

fn tokens_of(c: &str) -> String {
    format!(
        "CASE WHEN json_type({c}, '$.usage') = 'object' THEN
           COALESCE(json_extract({c}, '$.usage.input_tokens'), 0)
           + COALESCE(json_extract({c}, '$.usage.cache_creation_input_tokens'), 0)
           + COALESCE(json_extract({c}, '$.usage.cache_read_input_tokens'), 0)
           + COALESCE(json_extract({c}, '$.usage.output_tokens'), 0) END"
    )
}

fn ran_through_clerse(c: &str) -> String {
    format!("NOT COALESCE(json_extract({c}, '$.from_session_file'), 0)")
}

fn spend_cte() -> String {
    let (usd, toks) = (usd_of("content_json"), tokens_of("content_json"));
    let ran_through_clerse = ran_through_clerse("content_json");
    format!(
        "WITH spend(created_at, content_json, usd, toks) AS (
           SELECT * FROM (
             SELECT created_at, content_json, {usd} AS usd, {toks} AS toks
             FROM nodes
             WHERE role = 'assistant' AND {ran_through_clerse}
               AND created_at >= ?1 AND created_at < ?2
             UNION ALL
             SELECT created_at, content_json, {usd}, {toks}
             FROM asides
             WHERE created_at >= ?1 AND created_at < ?2
           ) WHERE usd > 0.0 OR toks > 0
         )"
    )
}

fn count(toks: Option<i64>) -> Option<u64> {
    toks.map(|t| t.max(0) as u64)
}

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

impl Store {
    pub(crate) fn cost_report(&self, days: u32, now: &Zoned) -> DbResult<CostReport> {
        let day = |ahead: i64| -> DbResult<(i64, CostDay)> {
            let start = (now.date().checked_add(ahead.days()))
                .and_then(|date| date.to_zoned(now.time_zone().clone()))
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
            let day = CostDay {
                day: start.date().to_string(),
                usd: 0.0,
            };
            Ok((start.timestamp().as_millisecond(), day))
        };
        let first = 1 - i64::from(days.clamp(1, 365));
        let (starts, mut day_buckets): (Vec<_>, Vec<_>) =
            (first..=0).map(day).collect::<DbResult<_>>()?;
        let (start_ms, end_ms) = (starts[0], day(1)?.0);

        let db = self.snapshot()?.db;
        let spend = spend_cte();

        {
            let mut stmt = db.prepare(&format!("{spend} SELECT created_at, usd FROM spend"))?;
            let mut rows = stmt.query(params![start_ms, end_ms])?;
            while let Some(r) = rows.next()? {
                let sent: i64 = r.get(0)?;
                let day = starts.partition_point(|start| *start <= sent) - 1;
                day_buckets[day].usd += r.get::<_, f64>(1)?;
            }
        }
        let total_usd: f64 = day_buckets.iter().map(|d| d.usd).sum();

        let turns_without_cost = db.query_row(
            &format!(
                "SELECT COUNT(*) FROM (
                   SELECT content_json, status, created_at FROM nodes
                   WHERE role = 'assistant' AND agent_id IS NULL AND {}
                   UNION ALL
                   SELECT content_json, status, created_at FROM asides)
                 WHERE created_at >= ?1 AND created_at < ?2
                   AND status <> 'streaming'
                   AND json_extract(content_json, '$.cost_usd') IS NULL
                   AND COALESCE(json_extract(content_json, '$.end'), '') <> 'spawn_failed'",
                ran_through_clerse("content_json")
            ),
            params![start_ms, end_ms],
            |r| r.get(0),
        )?;

        // Prices as multiples of the input price: cache write 2, cache read 0.1, output 5.
        // https://platform.claude.com/docs/en/build-with-claude/prompt-caching#pricing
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

        let by_chat = {
            let (usd, toks) = (usd_of("n.content_json"), tokens_of("n.content_json"));
            let (aside_usd, aside_toks) = (usd_of("a.content_json"), tokens_of("a.content_json"));
            let ran_through_clerse = ran_through_clerse("n.content_json");
            let mut stmt = db.prepare(&format!(
                "WITH RECURSIVE up(id, at, next) AS (
                   SELECT n.id, n.id, {TOWARD_CHAT} FROM nodes n WHERE n.parent_id IS NULL
                   UNION ALL
                   SELECT up.id, n.id, {TOWARD_CHAT} FROM up JOIN nodes n ON n.id = up.next
                 ),
                 tree(id, project_id, root_id, parent_id, resend_of, deleted_at) AS (
                   SELECT n.id, n.project_id,
                          COALESCE((SELECT chat_id FROM agents a WHERE a.id = n.agent_id), up.at),
                          n.parent_id, n.resend_of, n.deleted_at
                   FROM up JOIN nodes n ON n.id = up.id
                   WHERE NOT EXISTS (SELECT 1 FROM nodes WHERE id = up.next)
                   UNION ALL
                   SELECT n.id, n.project_id, t.root_id, n.parent_id, n.resend_of,
                          COALESCE(n.deleted_at, t.deleted_at)
                   FROM nodes n JOIN tree t ON n.parent_id = t.id
                 ),
                 chat_items(root_id, project_id, usd, toks) AS (
                   SELECT t.root_id, n.project_id, {usd}, {toks}
                   FROM nodes n
                   JOIN tree t ON t.id = n.id
                   WHERE n.role = 'assistant' AND {ran_through_clerse}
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
                     WHERE deleted_at IS NULL AND resend_of IS NULL
                       AND (parent_id IS NOT NULL OR id IN (SELECT id FROM nodes WHERE agent_id IS NULL))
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
                   cs.toks,
                   EXISTS (SELECT 1 FROM wipes WHERE chat_id = cs.root_id)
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
                let is_wiped: bool = r.get(8)?;
                Ok(CostChat {
                    root_node: r.get(0)?,
                    project_id: r.get(1)?,
                    project_name: r.get(2)?,
                    name: if is_wiped {
                        "Wiped chat".into()
                    } else {
                        chat_name(title, text)
                    },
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
