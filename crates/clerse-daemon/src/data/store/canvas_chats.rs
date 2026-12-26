use super::{DbResult, Store, now_ms};
use clerse_protocol::{CanvasChat, CanvasChats, NodeId, ProjectId};
use rusqlite::params;

const ON_CANVAS: &str = "
    SELECT n.id, n.project_id, coalesce(c.pinned, 0), coalesce(c.used_at, n.created_at) AS used_at
    FROM nodes n LEFT JOIN canvas_chats c ON c.chat_id = n.id
    WHERE coalesce(c.project_id, n.project_id) = ?1
      AND n.parent_id IS NULL AND n.resend_of IS NULL AND n.agent_id IS NULL
      AND n.deleted_at IS NULL
      AND NOT (coalesce(n.content_json ->> '$.branch_head', 0)
               AND n.content_json ->> '$.detached_from' IS NULL)
      AND NOT coalesce(n.content_json ->> '$.off_canvas', 0)
      AND coalesce(n.content_json ->> '$.state', 'active') != 'archived'
    ORDER BY used_at DESC, n.id DESC";

impl Store {
    pub(crate) fn canvas_chats(&self, project_id: ProjectId) -> DbResult<CanvasChats> {
        let chats = self
            .db()
            .prepare_cached(ON_CANVAS)?
            .query_map([project_id], |r| {
                Ok(CanvasChat {
                    chat_id: r.get(0)?,
                    folder_id: r.get(1)?,
                    pinned: r.get(2)?,
                    used_at: r.get(3)?,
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
             ON CONFLICT (chat_id) DO UPDATE SET project_id = ?2, used_at = max(used_at, ?3)",
            params![chat, project, now_ms()],
        )?;
        Ok(())
    }

    pub(crate) fn pin_on_canvas(&self, chat: NodeId, pinned: bool) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO canvas_chats (chat_id, project_id, pinned, used_at)
             SELECT id, project_id, ?2, ?3 FROM nodes WHERE id = ?1
             ON CONFLICT (chat_id) DO UPDATE SET pinned = ?2",
            params![chat, pinned, now_ms()],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn used_on_canvas_at(&self, chat: NodeId, used_at: i64) {
        self.pin_on_canvas(chat, false).unwrap();
        let set = "UPDATE canvas_chats SET used_at = ?2 WHERE chat_id = ?1";
        self.db().execute(set, [chat, used_at]).unwrap();
    }
}
