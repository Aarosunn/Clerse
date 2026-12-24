use super::{DbResult, Store};
use clerse_protocol::NodeId;
use rusqlite::{OptionalExtension, params};

impl Store {
    pub(crate) fn keep_output(&self, node: NodeId, call: &str, output: &str) -> DbResult<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO tool_outputs (node_id, tool_call_id, output)
             VALUES (?1, ?2, ?3)",
            params![node, call, output],
        )?;
        Ok(())
    }

    pub(crate) fn output(&self, node: NodeId, call: &str) -> DbResult<Option<String>> {
        self.db()
            .query_row(
                "SELECT output FROM tool_outputs WHERE node_id = ?1 AND tool_call_id = ?2",
                params![node, call],
                |r| r.get(0),
            )
            .optional()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MIGRATIONS, now_ms};
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, Role, ToolCall};

    fn cut_call(has_more: bool) -> NodeContent {
        let call = ToolCall {
            id: "t".into(),
            result: Some("short".into()),
            has_more,
            ..Default::default()
        };
        NodeContent {
            tools: vec![call],
            ..Default::default()
        }
    }

    #[test]
    fn a_purged_chat_takes_its_outputs_along() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        let node = |parent, role| {
            let made = s.insert_node(p.id, parent, role, NodeStatus::Done, cut_call(true));
            let id = made.unwrap().id;
            s.keep_output(id, "t", "whole").unwrap();
            id
        };
        let gone = node(None, Role::User);
        let reply = node(Some(gone), Role::Assistant);
        let stays = node(None, Role::User);
        s.soft_delete_node(gone).unwrap();
        assert_eq!(s.output(reply, "t").unwrap().as_deref(), Some("whole"));
        s.purge_deleted(now_ms() + 1).unwrap();
        assert_eq!(s.output(reply, "t").unwrap(), None);
        assert_eq!(s.output(stays, "t").unwrap().as_deref(), Some("whole"));
        let rows = "SELECT count(*) FROM tool_outputs";
        let rows: i64 = s.db().query_row(rows, [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn a_v020_database_upgrades_and_its_replies_stay_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let old = Store::open_with(&path, &MIGRATIONS[..2]).unwrap();
        let p = old.add_project("/x", "x").unwrap();
        let content = cut_call(false);
        let reply = old.insert_node(p.id, None, Role::Assistant, NodeStatus::Done, content);
        let reply = reply.unwrap();
        drop(old);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.put_aside(), None);
        assert_eq!(s.get_node(reply.id).unwrap(), Some(reply.clone()));
        assert_eq!(s.output(reply.id, "t").unwrap(), None);
        s.keep_output(reply.id, "t", "whole").unwrap();
        assert!(dir.path().join("t.db.v2.bak").exists());
    }
}
