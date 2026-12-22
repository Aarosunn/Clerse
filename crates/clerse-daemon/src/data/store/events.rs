//! The event log.

use super::{DbResult, Store, now_ms};
use clerse_protocol::NodeId;
use rusqlite::params;

impl Store {
    // ---------- events & settings ----------

    pub fn insert_event(&self, node_id: Option<NodeId>, kind: &str, payload: &str) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO events (node_id, kind, payload_json, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![node_id, kind, payload, now_ms()],
        )?;
        Ok(())
    }

    /// (control_request payload, permission_resolved payload) pairs for requests resolved at or
    /// after `since`, newest first: what the permission bridge already logs, joined on
    /// `request_id`. Auto-allows have no control_request row, so they are not here.
    pub fn resolved_permissions(
        &self,
        since: i64,
        limit: usize,
    ) -> DbResult<Vec<(String, String)>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT MAX(q.id), q.payload_json, r.payload_json FROM events r
             JOIN events q ON q.kind = 'control_request' AND q.id < r.id
              AND json_extract(q.payload_json, '$.request_id') = json_extract(r.payload_json, '$.request_id')
             WHERE r.kind = 'permission_resolved' AND r.created_at >= ?1
             GROUP BY r.id ORDER BY r.id DESC LIMIT ?2",
        )?;
        stmt.query_map(params![since, limit as i64], |r| Ok((r.get(1)?, r.get(2)?)))?
            .collect()
    }
}
