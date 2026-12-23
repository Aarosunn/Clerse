use super::{DbResult, Store, now_ms};
use clerse_protocol::NodeId;
use rusqlite::params;

impl Store {
    pub fn insert_event(&self, node_id: Option<NodeId>, kind: &str, payload: &str) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO events (node_id, kind, payload_json, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![node_id, kind, payload, now_ms()],
        )?;
        Ok(())
    }

    pub fn note_permission_asked(&self, request_id: &str, request_json: &str) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO permission_requests (request_id, request_json) VALUES (?1, ?2)",
            params![request_id, request_json],
        )?;
        Ok(())
    }

    pub fn note_permission_resolved(
        &self,
        request_id: &str,
        outcome: &str,
        reason: &str,
        resolved_at: i64,
    ) -> DbResult<()> {
        self.db().execute(
            "UPDATE permission_requests SET outcome = ?2, reason = ?3, resolved_at = ?4
             WHERE id = (SELECT MAX(id) FROM permission_requests WHERE request_id = ?1)",
            params![request_id, outcome, reason, resolved_at],
        )?;
        Ok(())
    }

    pub fn resolved_permissions(
        &self,
        since: i64,
        limit: usize,
    ) -> DbResult<Vec<(String, String, String, i64)>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT request_json, outcome, reason, resolved_at FROM permission_requests
             WHERE resolved_at >= ?1 ORDER BY resolved_at DESC, id DESC LIMIT ?2",
        )?;
        let row = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
        stmt.query_map(params![since, limit as i64], row)?.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upgrade_brings_the_decided_requests_of_the_event_log_along() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("e.db");
        let old = Store::open_with(&path, &super::super::MIGRATIONS[..1]).unwrap();
        let asked =
            |id: &str| format!(r#"{{"event":"control_request","request_id":"{id}","n":1}}"#);
        let resolved = |id: &str, outcome: &str, at: i64| {
            format!(
                r#"{{"event":"permission_resolved","request_id":"{id}","reason":"r{at}","outcome":"{outcome}","resolved_at":{at}}}"#
            )
        };
        for (kind, payload) in [
            ("control_request", asked("1:1")),
            ("permission_resolved", resolved("1:1", "denied", 10)),
            ("control_request", asked("1:2")),
            ("control_request", asked("1:1")),
            ("permission_resolved", resolved("1:1", "allowed", 30)),
            (
                "permission_resolved",
                r#"{"event":"permission_resolved","request_id":"1:2"}"#.into(),
            ),
        ] {
            old.insert_event(None, kind, &payload).unwrap();
        }
        drop(old);
        let new = Store::open(&path).unwrap();
        let rows = new.resolved_permissions(0, 10).unwrap();
        let rows: Vec<_> = rows
            .iter()
            .map(|(q, o, r, at)| (q.as_str(), o.as_str(), r.as_str(), *at))
            .collect();
        let request = r#"{"request_id":"1:1","n":1}"#;
        assert_eq!(
            rows,
            [
                (request, "allowed", "r30", 30),
                (request, "denied", "r10", 10)
            ]
        );
    }
}
