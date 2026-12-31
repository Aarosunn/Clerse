use super::{DbResult, Store};
use clerse_protocol::{
    CostCanvas, CostChat, CostDay, CostModel, CostReport, CostTokens, NodeId, ProjectId, TurnUsage,
};
use jiff::{ToSpan, Zoned};
use rusqlite::{Connection, OptionalExtension, Row, Statement, params};
use std::collections::{BTreeMap, HashMap};

const SPENT: &str = "
    SELECT node_id, project_id, created_at,
           priced AND json_extract(content_json, '$.cost_usd') IS NULL
                  AND COALESCE(json_extract(content_json, '$.end'), '') <> 'spawn_failed',
           CASE WHEN json_type(content_json, '$.cost_usd') IN ('real', 'integer')
                THEN MAX(CAST(json_extract(content_json, '$.cost_usd') AS REAL), 0.0) ELSE 0.0 END,
           COALESCE(NULLIF(json_extract(content_json, '$.model'), ''), 'unknown'),
           json_type(content_json, '$.usage') IS 'object',
           COALESCE(json_extract(content_json, '$.usage.input_tokens'), 0),
           COALESCE(json_extract(content_json, '$.usage.cache_creation_input_tokens'), 0),
           COALESCE(json_extract(content_json, '$.usage.cache_read_input_tokens'), 0),
           COALESCE(json_extract(content_json, '$.usage.output_tokens'), 0)
    FROM (
        SELECT id AS node_id, project_id, created_at, content_json,
               agent_id IS NULL AND status <> 'streaming' AS priced
        FROM nodes
        WHERE created_at >= ?1 AND created_at < ?2 AND role = 'assistant'
          AND NOT COALESCE(json_extract(content_json, '$.from_session_file'), 0)
        UNION ALL
        SELECT node_id, project_id, created_at, content_json, status <> 'streaming'
        FROM asides
        WHERE created_at >= ?1 AND created_at < ?2)";

/// [`clerse_protocol::Node::toward_chat`] of the row `n`. JSON is parsed only where it names a branch.
const TOWARD_CHAT: &str = "COALESCE(n.parent_id, n.resend_of,
    CASE WHEN instr(n.content_json, '\"branch_of\"') = 0 THEN NULL
         WHEN json_extract(n.content_json, '$.branch_head')
          AND json_extract(n.content_json, '$.detached_from') IS NULL
         THEN json_extract(n.content_json, '$.branch_of') END)";

const PARENT: &str = "SELECT parent_id FROM nodes WHERE id = ?1";

const BRANCHES_BELOW: &str = "WITH RECURSIVE below(id, parent_id, resend_of) AS (
        SELECT ?1, NULL, NULL
        UNION ALL SELECT n.id, n.parent_id, n.resend_of
                  FROM below JOIN nodes n ON n.parent_id = below.id WHERE n.deleted_at IS NULL)
    SELECT COUNT(*) - COUNT(DISTINCT parent_id) FROM below
    WHERE parent_id IS NOT NULL AND resend_of IS NULL";

const NAME: &str =
    "SELECT json_extract(content_json, '$.title'), json_extract(content_json, '$.text'),
           EXISTS (SELECT 1 FROM wipes WHERE chat_id = ?1)
    FROM nodes WHERE id = ?1";

const PROJECT_NAMES: &str = "SELECT id, name FROM projects";

fn heads_sql() -> String {
    format!(
        "SELECT n.id, {TOWARD_CHAT}, (SELECT chat_id FROM agents WHERE id = n.agent_id),
                n.deleted_at IS NOT NULL, n.resend_of IS NULL AND n.agent_id IS NULL
         FROM nodes n WHERE n.parent_id IS NULL"
    )
}

struct ReplyOrAside {
    node_id: Option<NodeId>,
    project_id: ProjectId,
    created_at: i64,
    lacks_cost: bool,
    usd: f64,
    model: String,
    usage: Option<TurnUsage>,
}

impl ReplyOrAside {
    fn from_row(r: &Row) -> DbResult<Self> {
        let count = |column| r.get::<_, i64>(column).map(|n| n.max(0) as u64);
        let usage = TurnUsage {
            input_tokens: count(7)?,
            cache_creation_input_tokens: count(8)?,
            cache_read_input_tokens: count(9)?,
            output_tokens: count(10)?,
        };
        Ok(Self {
            node_id: r.get(0)?,
            project_id: r.get(1)?,
            created_at: r.get(2)?,
            lacks_cost: r.get(3)?,
            usd: r.get(4)?,
            model: r.get(5)?,
            usage: r.get::<_, bool>(6)?.then_some(usage),
        })
    }

    fn is_nothing(&self) -> bool {
        self.usd <= 0.0 && self.usage.as_ref().is_none_or(|u| u.total() == 0)
    }
}

#[derive(Default, Clone, Copy)]
struct ExactUsd(i128);

impl ExactUsd {
    const STEPS: f64 = (1_u128 << 64) as f64;

    fn add(&mut self, usd: f64) {
        self.0 = self.0.saturating_add((usd * Self::STEPS) as i128);
    }

    fn get(self) -> f64 {
        self.0 as f64 / Self::STEPS
    }
}

#[derive(Default)]
struct Sum {
    usd: ExactUsd,
    tokens: Option<u64>,
}

impl Sum {
    fn add(&mut self, spent: &ReplyOrAside) {
        self.usd.add(spent.usd);
        if let Some(usage) = &spent.usage {
            let before = self.tokens.unwrap_or(0);
            self.tokens = Some(before.saturating_add(usage.total()));
        }
    }
}

fn add_tokens(tokens: &mut Option<CostTokens>, usage: &TurnUsage, usd: f64) {
    let sum = tokens.get_or_insert_default();
    sum.input_uncached += usage.input_tokens + usage.cache_creation_input_tokens;
    sum.input_cached += usage.cache_read_input_tokens;
    sum.output += usage.output_tokens;
    // Prices as multiples of the input price: cache write 2, cache read 0.1, output 5.
    // https://platform.claude.com/docs/en/build-with-claude/prompt-caching#pricing
    let read = usage.cache_read_input_tokens as f64;
    let paid = usage.input_tokens as f64
        + 2.0 * usage.cache_creation_input_tokens as f64
        + 0.1 * read
        + 5.0 * usage.output_tokens as f64;
    let saved = usd * 0.9 * read / paid;
    if saved > 0.0 {
        *sum.cache_saved_usd.get_or_insert(0.0) += saved;
    }
}

struct Head {
    toward_chat: Option<NodeId>,
    agents_chat: Option<NodeId>,
    deleted: bool,
    begins_line: bool,
}

struct Chats<'a> {
    heads: HashMap<NodeId, Head>,
    head_of: HashMap<NodeId, NodeId>,
    parent: Statement<'a>,
    branches_below: Statement<'a>,
}

impl<'a> Chats<'a> {
    fn new(db: &'a Connection) -> DbResult<Self> {
        let heads: HashMap<_, _> = db
            .prepare(&heads_sql())?
            .query_map([], |r| {
                let head = Head {
                    toward_chat: r.get(1)?,
                    agents_chat: r.get(2)?,
                    deleted: r.get(3)?,
                    begins_line: r.get(4)?,
                };
                Ok((r.get(0)?, head))
            })?
            .collect::<DbResult<_>>()?;
        Ok(Self {
            head_of: heads.keys().map(|head| (*head, *head)).collect(),
            heads,
            parent: db.prepare(PARENT)?,
            branches_below: db.prepare(BRANCHES_BELOW)?,
        })
    }

    fn head_of(&mut self, node: NodeId) -> DbResult<Option<NodeId>> {
        let (mut at, mut way) = (node, vec![]);
        let head = loop {
            if let Some(head) = self.head_of.get(&at) {
                break *head;
            }
            let parent = self.parent.query_row([at], |r| r.get(0)).optional()?;
            let Some(parent) = parent else {
                return Ok(None);
            };
            way.push(at);
            at = parent;
        };
        self.head_of.extend(way.into_iter().map(|n| (n, head)));
        Ok(Some(head))
    }

    fn chat_of(&mut self, head: NodeId) -> DbResult<NodeId> {
        if let Some(chat) = self.heads[&head].agents_chat {
            return Ok(chat);
        }
        let mut at = head;
        while let Some(next) = self.heads[&at].toward_chat
            && let Some(above) = self.head_of(next)?
        {
            at = above;
        }
        Ok(at)
    }

    fn branches_in_whole_chats(&mut self, chats: &[NodeId]) -> DbResult<HashMap<NodeId, u32>> {
        let mut lines: HashMap<NodeId, u32> = HashMap::new();
        let mut branches: HashMap<NodeId, u32> = chats.iter().map(|chat| (*chat, 0)).collect();
        let heads: Vec<NodeId> = self.heads.keys().copied().collect();
        for head in heads {
            let chat = self.chat_of(head)?;
            let Some(branches) = branches
                .get_mut(&chat)
                .filter(|_| !self.heads[&head].deleted)
            else {
                continue;
            };
            *branches += self
                .branches_below
                .query_row([head], |r| r.get::<_, u32>(0))?;
            if self.heads[&head].begins_line {
                let lines = lines.entry(chat).or_default();
                *branches += u32::from(*lines > 0);
                *lines += 1;
            }
        }
        Ok(branches)
    }
}

fn dearest_first_else_as_before<T>(rows: &mut [T], cost: impl Fn(&T) -> (f64, Option<u64>)) {
    rows.sort_by(|a, b| {
        let ((a_usd, a_tokens), (b_usd, b_tokens)) = (cost(a), cost(b));
        (b_usd.total_cmp(&a_usd)).then_with(|| b_tokens.cmp(&a_tokens))
    });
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
        let (starts, mut days): (Vec<_>, Vec<_>) = (first..=0).map(day).collect::<DbResult<_>>()?;
        let (start_ms, end_ms) = (starts[0], day(1)?.0);

        let db = self.snapshot()?.db;
        let mut chats = Chats::new(&db)?;
        let (mut total, mut day_sums) =
            (ExactUsd::default(), vec![ExactUsd::default(); days.len()]);
        let (mut turns_without_cost, mut tokens) = (0, None);
        let mut models: BTreeMap<String, Sum> = BTreeMap::new();
        let mut canvas_sums: BTreeMap<ProjectId, Sum> = BTreeMap::new();
        let mut chat_sums: BTreeMap<(NodeId, ProjectId), Sum> = BTreeMap::new();

        let mut all_spent = db.prepare(SPENT)?;
        for spent in all_spent.query_map(params![start_ms, end_ms], ReplyOrAside::from_row)? {
            let spent = spent?;
            turns_without_cost += u32::from(spent.lacks_cost);
            if spent.is_nothing() {
                continue;
            }
            total.add(spent.usd);
            let day = starts.partition_point(|start| *start <= spent.created_at) - 1;
            day_sums[day].add(spent.usd);
            if let Some(usage) = &spent.usage {
                add_tokens(&mut tokens, usage, spent.usd);
            }
            canvas_sums.entry(spent.project_id).or_default().add(&spent);
            if let Some(node) = spent.node_id
                && let Some(head) = chats.head_of(node)?
            {
                let chat = (chats.chat_of(head)?, spent.project_id);
                chat_sums.entry(chat).or_default().add(&spent);
            }
            models.entry(spent.model.clone()).or_default().add(&spent);
        }
        for (day, sum) in days.iter_mut().zip(day_sums) {
            day.usd = sum.get();
        }

        let mut by_model: Vec<_> = (models.into_iter())
            .map(|(model, sum)| CostModel {
                model,
                usd: sum.usd.get(),
                tokens: sum.tokens,
            })
            .collect();
        dearest_first_else_as_before(&mut by_model, |m| (m.usd, m.tokens));

        let project_names: HashMap<ProjectId, String> = db
            .prepare(PROJECT_NAMES)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<DbResult<_>>()?;
        let costly: Vec<_> = chat_sums.keys().map(|(chat, _)| *chat).collect();
        let branches = chats.branches_in_whole_chats(&costly)?;
        let mut name = db.prepare(NAME)?;
        let mut by_chat = vec![];
        for ((chat, project_id), sum) in chat_sums {
            let name = name.query_row([chat], |r| {
                let is_wiped: bool = r.get(2)?;
                Ok(if is_wiped {
                    "Wiped chat".into()
                } else {
                    chat_name(r.get(0)?, r.get(1)?)
                })
            })?;
            by_chat.push(CostChat {
                root_node: chat,
                project_id,
                project_name: project_names[&project_id].clone(),
                name,
                branches: branches[&chat],
                usd: sum.usd.get(),
                tokens: sum.tokens,
            });
        }
        dearest_first_else_as_before(&mut by_chat, |c| (c.usd, c.tokens));

        let mut by_canvas: Vec<_> = (canvas_sums.into_iter())
            .map(|(project_id, sum)| {
                let chats = || by_chat.iter().filter(|c| c.project_id == project_id);
                CostCanvas {
                    project_id,
                    name: project_names[&project_id].clone(),
                    chats: chats().count() as u32,
                    branches: chats().map(|c| c.branches).sum(),
                    usd: sum.usd.get(),
                    tokens: sum.tokens,
                }
            })
            .collect();
        dearest_first_else_as_before(&mut by_canvas, |c| (c.usd, c.tokens));

        Ok(CostReport {
            total_usd: total.get(),
            turns_without_cost,
            days,
            tokens,
            by_canvas,
            by_chat,
            by_model,
        })
    }
}

#[cfg(test)]
mod tests;
