use super::{DbResult, Store};

const MARK_FORKED_OFF_HEADS: &str = r#"INSERT OR IGNORE INTO settings (scope, key, value_json)
    SELECT 'window:' || n.id, 'permission_mode', '"auto"'
    FROM nodes n
    WHERE n.parent_id IS NOT NULL
      AND n.role = 'user'
      AND n.resend_of IS NULL
      AND EXISTS (
          -- An older candidate sibling that still existed when `n` was made.
          SELECT 1 FROM nodes s
          WHERE s.parent_id = n.parent_id
            AND s.resend_of IS NULL
            AND NOT EXISTS (
                SELECT 1 FROM settings m
                WHERE m.scope = 'window:' || s.id AND m.key = 'permission_mode'
            )
            AND CASE WHEN s.deleted_seq IS NULL
                THEN (s.status = 'draft', s.id) < (n.status = 'draft', n.id)
                ELSE s.status != 'draft' AND s.id < n.id AND s.deleted_seq >= n.id END
      )"#;

impl Store {
    pub(crate) fn purge_deleted(&self, cutoff: i64) -> DbResult<usize> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute_batch(MARK_FORKED_OFF_HEADS)?;
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS purge(id INTEGER PRIMARY KEY); DELETE FROM purge;",
        )?;
        tx.execute(
            "WITH RECURSIVE sub(id) AS (
                 SELECT id FROM nodes WHERE deleted_at < ?1
                 UNION SELECT n.id FROM nodes n JOIN sub ON n.parent_id = sub.id
                 UNION SELECT n.id FROM sub JOIN agents a ON a.parent_node_id = sub.id
                                        JOIN nodes n ON n.agent_id = a.id)
             INSERT INTO purge SELECT id FROM sub",
            [cutoff],
        )?;
        tx.execute_batch(
            "DELETE FROM plans WHERE node_id IN purge;
             DELETE FROM tool_outputs WHERE node_id IN purge;
             DELETE FROM window_epochs WHERE window_head IN purge;
             DELETE FROM settings WHERE scope IN (
                 SELECT 'window:' || id FROM purge
                 UNION ALL
                 SELECT 'chat:' || id FROM purge
                 UNION ALL
                 SELECT 'node:' || id FROM purge
             );
             UPDATE asides SET branch_node_id = NULL WHERE branch_node_id IN purge;
             UPDATE deny_notes SET taken_by = NULL WHERE taken_by IN purge;
             UPDATE views SET node_id = NULL WHERE node_id IN purge;
             UPDATE views SET linked_id = NULL WHERE linked_id IN purge;
             UPDATE nodes SET made_from = NULL WHERE made_from IN purge;
             UPDATE nodes SET agent_id = NULL WHERE id IN purge;
             DELETE FROM agents WHERE parent_node_id IN purge OR chat_id IN purge;
             UPDATE agents SET child_node_id = NULL WHERE child_node_id IN purge;
             DELETE FROM shells WHERE parent_node_id IN purge OR chat_id IN purge;",
        )?;
        tx.execute("DELETE FROM views WHERE deleted_at < ?1", [cutoff])?;
        tx.execute(
            "DELETE FROM attachments WHERE id IN (
                 SELECT s.attachment_id FROM saved_prompt_attachments s
                 JOIN saved_prompts p ON p.id = s.saved_prompt_id
                 WHERE p.deleted_at < ?1 OR p.window_head IN purge)",
            [cutoff],
        )?;
        tx.execute(
            "DELETE FROM saved_prompts WHERE deleted_at < ?1 OR window_head IN purge",
            [cutoff],
        )?;
        tx.execute(
            "DELETE FROM deny_notes WHERE aside_id IN (
                 SELECT id FROM asides WHERE deleted_at < ?1 OR node_id IN purge)",
            [cutoff],
        )?;
        let asides = tx.execute(
            "DELETE FROM asides WHERE deleted_at < ?1 OR node_id IN purge",
            [cutoff],
        )?;
        let nodes = tx.execute("DELETE FROM nodes WHERE id IN purge", [])?;
        tx.commit()?;
        Ok(nodes + asides)
    }
}

#[cfg(test)]
mod erase_tests;

#[cfg(test)]
mod tests {
    use super::super::now_ms;
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, Role, ViewItem, ViewState};

    fn note_item() -> ViewItem {
        ViewItem {
            kind: clerse_protocol::ViewKind::Note,
            title: "note".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
        }
    }

    #[test]
    fn purge_removes_what_was_deleted_before_the_cutoff_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        let node = |parent| {
            s.insert_node(
                p.id,
                parent,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap()
            .id
        };
        let (root, a, b) = (node(None), node(None), node(None));
        let (a1, a2) = (node(Some(a)), node(Some(a)));
        let _ = root;
        let a2x = node(Some(a2));
        let b1 = node(Some(b));
        s.update_plan(a2x, |_, _| true).unwrap();
        let on_a1 = s.insert_aside(p.id, Some(a1), None, "q").unwrap();
        let linked = s.insert_aside(p.id, Some(root), None, "q2").unwrap();
        s.set_aside_branch(linked.id, a).unwrap();
        let gone = s.insert_aside(p.id, Some(root), None, "q3").unwrap();
        let view_on_a2 = s
            .insert_view(p.id, Some(a2), Some(a), ViewState::Open, note_item())
            .unwrap();
        let old_view = s
            .insert_view(p.id, None, None, ViewState::Open, note_item())
            .unwrap();
        assert!(s.soft_delete_view(old_view.id).unwrap());
        assert!(s.soft_delete_node(a).unwrap());
        assert!(s.soft_delete_aside(gone.id).unwrap());
        assert!(!s.soft_delete_aside(gone.id).unwrap(), "already deleted");
        assert!(s.is_hidden(a2x).unwrap() && !s.is_hidden(root).unwrap());
        let visible: Vec<_> = s
            .list_visible_nodes(p.id)
            .unwrap()
            .iter()
            .map(|n| n.id)
            .collect();
        assert_eq!(visible.len(), 3, "{visible:?}");
        assert_eq!(s.purge_deleted(0).unwrap(), 0);
        s.soft_delete_node(b1).unwrap();
        let n = s.purge_deleted(now_ms() + 1).unwrap();
        assert_eq!(
            n,
            4 + 1 + 1 + 1,
            "a-subtree, b1, aside on a1, deleted aside"
        );
        assert!(s.get_node(a2x).unwrap().is_none() && s.get_node(b).unwrap().is_some());
        assert!(s.get_aside(on_a1.id).unwrap().is_none());
        assert!(s.get_aside(gone.id).unwrap().is_none());
        assert_eq!(
            s.get_aside(linked.id).unwrap().unwrap().branch_node_id,
            None
        );
        assert_eq!(s.list_visible_nodes(p.id).unwrap().len(), 2);
        let v = s.get_view(view_on_a2.id).unwrap().unwrap();
        assert_eq!((v.node_id, v.linked_id), (None, None));
        assert!(!s.restore_view(old_view.id).unwrap());
        assert!(s.get_view(old_view.id).unwrap().is_none());
    }

    #[test]
    fn purge_deleted_cleans_window_and_chat_settings_rows() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/purge-settings", "demo").unwrap();
        let root = s
            .insert_node(p.id, None, Role::User, NodeStatus::Done, Default::default())
            .unwrap();
        let branch = s
            .insert_node(
                p.id,
                Some(root.id),
                Role::User,
                NodeStatus::Done,
                Default::default(),
            )
            .unwrap();

        let root_win = format!("window:{}", root.id);
        let branch_win = format!("window:{}", branch.id);
        let branch_chat = format!("chat:{}", branch.id);
        let branch_node = format!("node:{}", branch.id);
        s.set_setting(&root_win, "permission_mode", &serde_json::json!("auto"))
            .unwrap();
        s.set_setting(&branch_win, "permission_mode", &serde_json::json!("bypass"))
            .unwrap();
        s.set_setting(&branch_chat, "slash_commands:1", &serde_json::json!([]))
            .unwrap();
        s.set_setting(
            &branch_node,
            "context_usage",
            &serde_json::json!({"total_tokens": 42}),
        )
        .unwrap();

        s.soft_delete_node(branch.id).unwrap();
        s.purge_deleted(now_ms() + 10_000).unwrap();

        assert!(
            s.get_setting(&branch_win, "permission_mode")
                .unwrap()
                .is_none()
        );
        assert!(
            s.get_setting(&branch_chat, "slash_commands:1")
                .unwrap()
                .is_none()
        );
        assert!(
            s.get_setting(&branch_node, "context_usage")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            s.get_setting(&root_win, "permission_mode").unwrap(),
            Some(serde_json::json!("auto"))
        );

        let reused = s
            .insert_node(
                p.id,
                Some(root.id),
                Role::User,
                NodeStatus::Done,
                Default::default(),
            )
            .unwrap();
        assert_eq!(reused.id, branch.id, "SQLite reuses purged max node id");
        assert!(
            s.get_setting(&format!("window:{}", reused.id), "permission_mode")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_saved_prompt_is_purged_with_its_attachments_when_it_or_its_chat_was_deleted_long_ago() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("canvas.db")).unwrap();
        s.db()
            .execute_batch(
                "INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 1);
                 INSERT INTO nodes (id, project_id, role, status, content_json, created_at,
                                    updated_at, deleted_at, deleted_seq)
                     VALUES (1, 1, 'user', 'done', '{}', 1, 1, NULL, NULL),
                            (2, 1, 'user', 'done', '{}', 1, 1, 50, 2);
                 INSERT INTO saved_prompts (id, window_head, sort_order, created_at, updated_at,
                                            deleted_at, text)
                     VALUES (1, 1, 0, 1, 1, NULL, 'kept'),
                            (2, 1, 1, 1, 1, 50, 'removed long ago'),
                            (3, 1, 2, 1, 1, 150, 'removed lately'),
                            (4, 2, 0, 1, 1, NULL, 'of a deleted chat');
                 INSERT INTO attachments (id, project_id, kind, name, size, data, created_at)
                     VALUES (1, 1, 'file', 'f', 1, 'x', 1), (2, 1, 'file', 'f', 1, 'x', 1),
                            (3, 1, 'file', 'f', 1, 'x', 1), (4, 1, 'file', 'f', 1, 'x', 1),
                            (5, 1, 'file', 'of a message', 1, 'x', 1);
                 INSERT INTO saved_prompt_attachments (attachment_id, saved_prompt_id)
                     VALUES (1, 1), (2, 2), (3, 3), (4, 4);",
            )
            .unwrap();
        s.purge_deleted(100).unwrap();
        let ids = |table: &str| -> Vec<i64> {
            let db = s.db();
            let mut stmt = (db.prepare(&format!("SELECT id FROM {table} ORDER BY id"))).unwrap();
            let ids = stmt.query_map([], |r| r.get(0)).unwrap();
            ids.map(Result::unwrap).collect()
        };
        assert_eq!(ids("saved_prompts"), [1, 3]);
        assert_eq!(ids("attachments"), [1, 3, 5]);
    }
}
