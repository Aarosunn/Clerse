use super::wipe::WIPED_WITH_WINDOW;
use super::{DbResult, Store, done_on, now_ms};
use clerse_protocol::{CanvasChat, CanvasChats, NodeId, ProjectId};
use rusqlite::{Connection, OptionalExtension, params};

const INSIDE: &str = "
    WITH RECURSIVE
    branches(id, made_at) AS MATERIALIZED (
        SELECT id, content_json ->> '$.branch_of' FROM nodes
        WHERE parent_id IS NULL AND coalesce(content_json ->> '$.branch_head', 0)
          AND content_json ->> '$.detached_from' IS NULL),
    here(id, folder, pinned, stamp, number, place) AS (
        SELECT n.id, n.project_id, coalesce(c.pinned, 0), coalesce(c.used_at, 0), c.number, c.place
        FROM nodes n LEFT JOIN canvas_chats c ON c.chat_id = n.id
        WHERE coalesce(c.project_id, n.project_id) = ?1
          AND n.parent_id IS NULL AND n.resend_of IS NULL AND n.agent_id IS NULL
          AND n.deleted_at IS NULL AND n.id NOT IN (SELECT id FROM branches)
          AND NOT coalesce(n.content_json ->> '$.off_canvas', 0)
          AND coalesce(n.content_json ->> '$.state', 'active') != 'archived'),
    inside(chat, id) AS (
        SELECT id, id FROM here
        UNION SELECT i.chat, n.id FROM inside i JOIN nodes n ON n.parent_id = i.id
        UNION SELECT i.chat, n.id FROM inside i JOIN nodes n ON coalesce(n.resend_of, n.id) = +i.id
        UNION SELECT i.chat, b.id FROM inside i JOIN branches b ON b.made_at = i.id)";

const LAST_USED_FIRST: &str = ",
    newest(chat, id) AS (SELECT chat, max(id) FROM inside GROUP BY chat)
    SELECT h.id, h.folder, h.pinned, iif(h.stamp = 0, n.created_at, h.stamp) AS used_at,
           h.number, h.place
    FROM here h JOIN newest w ON w.chat = h.id JOIN nodes n ON n.id = w.id
    ORDER BY used_at DESC, h.stamp DESC, h.id DESC";

impl Store {
    pub(crate) fn canvas_chats(&self, project_id: ProjectId) -> DbResult<CanvasChats> {
        let chats = self
            .db()
            .prepare_cached(&format!("{INSIDE}{LAST_USED_FIRST}"))?
            .query_map([project_id], |r| {
                Ok(CanvasChat {
                    chat_id: r.get(0)?,
                    folder_id: r.get(1)?,
                    pinned: r.get(2)?,
                    used_at: r.get(3)?,
                    number: r.get(4)?,
                    place: r.get(5)?,
                })
            })?
            .collect::<DbResult<_>>()?;
        Ok(CanvasChats { project_id, chats })
    }

    pub(crate) fn canvas_of(&self, chat: NodeId) -> DbResult<ProjectId> {
        self.db().query_row(
            "SELECT coalesce(c.project_id, n.project_id)
             FROM nodes n LEFT JOIN canvas_chats c ON c.chat_id = n.id WHERE n.id = ?1",
            [chat],
            |r| r.get(0),
        )
    }

    pub(crate) fn use_on_canvas(&self, chat: NodeId, project: ProjectId) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO canvas_chats (chat_id, project_id, used_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (chat_id) DO UPDATE SET project_id = ?2, used_at = max(used_at, ?3),
                 number = iif(project_id = ?2, number, NULL),
                 place = iif(project_id = ?2, place, NULL)",
            params![chat, project, now_ms()],
        )?;
        Ok(())
    }

    pub(crate) fn set_places(&self, project: ProjectId, stand: &[CanvasChat]) -> DbResult<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let free = format!(
            "UPDATE canvas_chats SET number = NULL, place = NULL
             WHERE project_id = ?1 AND place IS NOT NULL AND chat_id NOT IN ({WIPED_WITH_WINDOW})"
        );
        tx.execute(&free, [project])?;
        for c in stand {
            tx.execute(
                "UPDATE canvas_chats SET number = NULL, place = NULL
                 WHERE project_id = ?1 AND (number = ?2 OR place = ?3)",
                params![project, c.number, c.place],
            )?;
            tx.execute(
                "INSERT INTO canvas_chats (chat_id, project_id, used_at, number, place)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (chat_id) DO UPDATE SET
                     used_at = excluded.used_at, number = excluded.number, place = excluded.place",
                params![c.chat_id, project, c.used_at, c.number, c.place],
            )?;
        }
        tx.commit()
    }

    pub(crate) fn give_up_place(&self, chat: NodeId) -> DbResult<()> {
        self.db().execute(
            "UPDATE canvas_chats SET number = NULL, place = NULL WHERE chat_id = ?1",
            [chat],
        )?;
        Ok(())
    }

    pub(crate) fn pin_on_canvas(&self, chat: NodeId, pinned: bool) -> DbResult<()> {
        self.in_one(|db| {
            db.execute(
                "INSERT INTO canvas_chats (chat_id, project_id, pinned)
                 SELECT id, project_id, ?2 FROM nodes WHERE id = ?1
                 ON CONFLICT (chat_id) DO UPDATE SET pinned = ?2",
                params![chat, pinned],
            )?;
            done_on(db, &["canvas.pin"], &[])
        })
    }
}

pub(super) fn sent_in_last(db: &Connection, canvas: ProjectId) -> DbResult<Option<NodeId>> {
    let last = "SELECT i.chat FROM inside i JOIN nodes message ON message.id = i.id
             JOIN nodes reply ON reply.parent_id = message.id
         WHERE message.role = 'user'
           AND message.content_json ->> '$.permission_mode' IS NOT NULL
           AND message.content_json ->> '$.written_by' IS NULL
           AND message.content_json ->> '$.shell_id' IS NULL
           AND NOT coalesce(message.content_json ->> '$.woken', 0)
         ORDER BY reply.id DESC LIMIT 1";
    db.prepare_cached(&format!("{INSIDE} {last}"))?
        .query_row([canvas], |r| r.get(0))
        .optional()
}

pub(super) fn stays_beside(db: &Connection, chat: NodeId, cut_from: NodeId) -> DbResult<()> {
    db.execute(
        "INSERT OR REPLACE INTO canvas_chats (chat_id, project_id)
         SELECT ?1, project_id FROM canvas_chats WHERE chat_id = ?2",
        [chat, cut_from],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_use_is_found_without_reading_every_message_for_each_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let db = store.db();
        let mut plan = db
            .prepare(&format!("EXPLAIN QUERY PLAN {INSIDE}{LAST_USED_FIRST}"))
            .unwrap();
        let steps = plan.query_map([1], |r| r.get::<_, String>(3)).unwrap();
        let steps: Vec<_> = steps.collect::<DbResult<_>>().unwrap();
        let of_nodes = |s: &&String| s.starts_with("SCAN n");
        assert_eq!(steps.iter().find(of_nodes), None, "{steps:#?}");
        let by_attempt = |s: &String| s.contains("nodes_by_first_attempt (");
        assert!(steps.iter().any(by_attempt), "{steps:#?}");
    }
}
