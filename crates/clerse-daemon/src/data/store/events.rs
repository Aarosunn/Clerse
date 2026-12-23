use super::{DbResult, Store, now_ms};
use clerse_protocol::NodeId;
use rusqlite::params;

impl Store {
    pub(crate) fn insert_event(
        &self,
        node_id: Option<NodeId>,
        kind: &str,
        payload: &str,
    ) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO events (node_id, kind, payload_json, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![node_id, kind, payload, now_ms()],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn logged(&self, kind: &str) -> DbResult<Vec<String>> {
        let db = self.db();
        let mut stmt =
            db.prepare("SELECT payload_json FROM events WHERE kind = ?1 ORDER BY id DESC")?;
        stmt.query_map([kind], |r| r.get(0))?.collect()
    }
}
