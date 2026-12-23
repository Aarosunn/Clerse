//! The `plans` table: each node's task list and the note on it.

use super::{DbResult, Store, now_ms, to_json};
use clerse_protocol::{AccountId, NodeId, PlanTask};
use rusqlite::{Connection, OptionalExtension, params};

impl Store {
    // ---------- plans ----------

    /// The plan at `node`: (tasks, note) of the nearest ancestor-or-self with a row.
    pub fn plan_at(&self, node: NodeId) -> DbResult<Option<(Vec<PlanTask>, Option<String>)>> {
        Ok(plan_at(&self.db(), node, None)?.map(|(_, tasks, note)| (tasks, note)))
    }

    /// [`Self::plan_at`], but only as far up as every reply is `account`'s: the plan that agent made
    /// itself since it last took over the chat.
    pub fn own_plan_at(
        &self,
        node: NodeId,
        account: AccountId,
    ) -> DbResult<Option<(Vec<PlanTask>, Option<String>)>> {
        let plan = plan_at(&self.db(), node, Some(account))?;
        Ok(plan.map(|(_, tasks, note)| (tasks, note)))
    }

    /// The note of `account`'s own plan at `node` ([`Self::own_plan_at`]) and the node that row is
    /// of. The message that carries it takes it ([`Self::take_plan_note`]).
    pub fn plan_note(
        &self,
        node: NodeId,
        account: AccountId,
    ) -> DbResult<Option<(NodeId, String)>> {
        Ok(match plan_at(&self.db(), node, Some(account))? {
            Some((owner, _, Some(note))) => Some((owner, note)),
            _ => None,
        })
    }

    /// `lines`, read by [`Self::plan_note`], are told: only what was noted since stays.
    pub fn take_plan_note(&self, owner: NodeId, lines: &str) -> DbResult<()> {
        self.db().execute(
            "UPDATE plans SET note = NULLIF(substr(note, length(?2) + 1), '')
             WHERE node_id = ?1 AND substr(note, 1, length(?2)) = ?2",
            params![owner, lines],
        )?;
        Ok(())
    }

    /// Undoes [`Store::take_plan_note`]: `lines` go before any noted since.
    pub fn return_plan_note(&self, owner: NodeId, lines: &str) -> DbResult<()> {
        self.db().execute(
            "UPDATE plans SET note = ?2 || COALESCE(note, '') WHERE node_id = ?1",
            params![owner, lines],
        )?;
        Ok(())
    }

    /// Under one lock: read the plan at `node`, let `f` change it, and when `f` says it did,
    /// store it as `node`'s own row and return it. A node's first row starts from the plan it
    /// inherited, without the ancestor's note, and never from another agent's: task 1 of this one
    /// is not task 1 of that.
    pub fn update_plan(
        &self,
        node: NodeId,
        f: impl FnOnce(&mut Vec<PlanTask>, &mut Option<String>) -> bool,
    ) -> DbResult<Option<Vec<PlanTask>>> {
        let db = self.db();
        let own: Option<Option<String>> = db
            .query_row("SELECT note FROM plans WHERE node_id = ?1", [node], |r| {
                r.get(0)
            })
            .optional()?;
        let account = db.query_row("SELECT account_id FROM nodes WHERE id = ?1", [node], |r| {
            r.get(0)
        })?;
        let inherited = plan_at(&db, node, Some(account))?;
        let mut tasks = inherited.map(|p| p.1).unwrap_or_default();
        let mut note = own.flatten();
        if !f(&mut tasks, &mut note) {
            return Ok(None);
        }
        db.execute(
            "INSERT INTO plans (node_id, tasks_json, note, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(node_id) DO UPDATE SET tasks_json = ?2, note = ?3, updated_at = ?4",
            params![node, to_json(&tasks), note, now_ms()],
        )?;
        Ok(Some(tasks))
    }
}

/// (row's node, tasks, note) of the nearest ancestor-or-self of `node` with a plan row. Above a chat
/// that `/clear` made of a branch it goes on, as [`Store::context`]: the CLI has that task list still.
type PlanRow = (NodeId, Vec<PlanTask>, Option<String>);

pub(super) fn plan_at(
    db: &Connection,
    node: NodeId,
    account: Option<AccountId>,
) -> DbResult<Option<PlanRow>> {
    db.query_row(
        "WITH RECURSIVE up(id, epoch, depth) AS (
             SELECT id, session_epoch, 0 FROM nodes
             WHERE id = ?1 AND (?2 IS NULL OR role = 'user' OR account_id = ?2)
             UNION ALL SELECT p.id, p.session_epoch, up.depth + 1
             FROM nodes c JOIN up ON c.id = up.id
             JOIN nodes p ON p.id = COALESCE(c.parent_id,
                 (SELECT made_from FROM nodes WHERE id = COALESCE(c.resend_of, c.id)))
             WHERE p.session_epoch = up.epoch
               AND (?2 IS NULL OR p.role = 'user' OR p.account_id = ?2))
         SELECT pl.node_id, pl.tasks_json, pl.note FROM plans pl JOIN up ON pl.node_id = up.id
         ORDER BY up.depth LIMIT 1",
        params![node, account],
        |r| {
            let json: String = r.get(1)?;
            let tasks = serde_json::from_str(&json).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, e.into())
            })?;
            Ok((r.get(0)?, tasks, r.get(2)?))
        },
    )
    .optional()
}
