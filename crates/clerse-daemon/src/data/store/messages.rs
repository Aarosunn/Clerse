use super::{
    DbResult, NewAttachment, Store, attachments, enum_from_row, enum_str, is_hidden_db, now_ms,
    to_json,
};
use clerse_protocol::{
    ChatInbox, ChatMessage, MessageId, MessageState, NodeId, Pause, TurnOptions, Writer, WrittenBy,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

pub(crate) struct NewMessage<'a> {
    pub head: NodeId,
    pub by: WrittenBy,
    pub text: &'a str,
    pub goes_along: bool,
    pub options: &'a TurnOptions,
    pub attach: &'a [NewAttachment],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Taken {
    pub head: NodeId,
    pub id: MessageId,
    pub along: Vec<MessageId>,
    pub counts: bool,
}

const MESSAGE: &str =
    "SELECT id, window_head, writer, from_chat, from_reply, state, text, goes_along,
                              created_at, node_id FROM messages";

impl Store {
    pub(crate) fn chat_inbox(&self, head: NodeId) -> DbResult<ChatInbox> {
        inbox_on(&self.db(), head)
    }

    pub(crate) fn windows_with_messages(&self) -> DbResult<Vec<NodeId>> {
        let db = self.db();
        let heads: Vec<NodeId> = db
            .prepare_cached(
                "SELECT DISTINCT window_head FROM messages WHERE state = 'waiting' ORDER BY 1",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        let mut visible = vec![];
        for head in heads {
            if !is_hidden_db(&db, head)? {
                visible.push(head);
            }
        }
        Ok(visible)
    }

    pub(crate) fn sent_messages(&self, head: NodeId) -> DbResult<Vec<ChatMessage>> {
        list_on(&self.db(), head, MessageState::Sent)
    }

    pub(crate) fn message(&self, id: MessageId) -> DbResult<Option<(ChatMessage, TurnOptions)>> {
        let db = self.db();
        let message = one_on(&db, id).optional()?;
        let Some(message) = message else {
            return Ok(None);
        };
        let options: String = db.query_row(
            "SELECT options_json FROM messages WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?;
        Ok(Some((
            message,
            serde_json::from_str(&options).unwrap_or_default(),
        )))
    }

    pub(crate) fn add_message(&self, new: &NewMessage) -> DbResult<MessageId> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let options = to_json(new.options);
        tx.execute(
            "INSERT INTO messages (window_head, writer, from_chat, from_reply, options_json, text,
                                   goes_along, created_at, changed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![
                new.head,
                enum_str(&new.by.writer),
                new.by.chat,
                new.by.reply,
                options,
                new.text,
                new.goes_along,
                now_ms()
            ],
        )?;
        let id = tx.last_insert_rowid();
        let project = tx.query_row(
            "SELECT project_id FROM nodes WHERE id = ?1",
            [new.head],
            |r| r.get(0),
        )?;
        for stored in attachments::insert_on(&tx, project, new.attach)? {
            tx.execute(
                "INSERT INTO message_attachments (attachment_id, message_id) VALUES (?1, ?2)",
                [stored.id, id],
            )?;
        }
        if let (Writer::Chat, Some(writer)) = (new.by.writer, new.by.chat) {
            tx.execute(
                "INSERT INTO inboxes (window_head, in_row) VALUES (?1, 1)
                 ON CONFLICT (window_head) DO UPDATE SET in_row = in_row + 1",
                [writer],
            )?;
        }
        tx.commit()?;
        self.to_disk.notify_one();
        Ok(id)
    }

    pub(crate) fn remove_message(&self, id: MessageId) -> DbResult<bool> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let removed = "UPDATE messages SET state = 'removed', changed_at = ?2
                       WHERE id = ?1 AND state = 'waiting'";
        let removed = tx.execute(removed, params![id, now_ms()])? > 0;
        if removed {
            drop_attachments_on(&tx, id)?;
        }
        tx.commit()?;
        Ok(removed)
    }

    pub(crate) fn pause_inbox(
        &self,
        head: NodeId,
        pause: Pause,
        error: Option<&str>,
    ) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO inboxes (window_head, paused, error) VALUES (?1, ?2, ?3)
             ON CONFLICT (window_head) DO UPDATE SET paused = ?2, error = ?3",
            params![head, enum_str(&pause), error],
        )?;
        Ok(())
    }

    pub(crate) fn stop_inbox(&self, head: NodeId) -> DbResult<bool> {
        let paused = self.db().execute(
            "INSERT INTO inboxes (window_head, paused) VALUES (?1, 'stopped')
             ON CONFLICT (window_head) DO UPDATE SET paused = 'stopped' WHERE paused IS NULL",
            [head],
        )?;
        Ok(paused > 0)
    }

    pub(crate) fn pause_waiting_inboxes(&self) -> DbResult<usize> {
        self.db().execute(
            "INSERT INTO inboxes (window_head, paused)
             SELECT DISTINCT window_head, 'restart' FROM messages
             WHERE state = 'waiting' AND NOT goes_along
             ON CONFLICT (window_head) DO UPDATE SET paused = coalesce(paused, 'restart')",
            [],
        )
    }

    pub(crate) fn open_inbox(&self, head: NodeId, after: Option<NodeId>) -> DbResult<bool> {
        let db = self.db();
        if let Some(after) = after {
            db.execute(
                "INSERT INTO inboxes (window_head, opened_after) VALUES (?1, ?2)
                 ON CONFLICT (window_head) DO UPDATE SET opened_after = ?2",
                [head, after],
            )?;
        }
        let opened = db.execute(
            "UPDATE inboxes SET paused = NULL, error = NULL, in_row = 0
             WHERE window_head = ?1 AND (paused IS NOT NULL OR in_row > 0)",
            [head],
        )?;
        Ok(opened > 0)
    }

    pub(crate) fn inbox_opened_after(&self, head: NodeId) -> DbResult<Option<NodeId>> {
        let after = "SELECT opened_after FROM inboxes WHERE window_head = ?1";
        let after = self.db().query_row(after, [head], |r| r.get(0));
        Ok(after.optional()?.flatten())
    }

    pub(crate) fn set_inbox_receives(&self, head: NodeId, on: bool) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO inboxes (window_head, receives) VALUES (?1, ?2)
             ON CONFLICT (window_head) DO UPDATE SET receives = ?2",
            params![head, on],
        )?;
        Ok(())
    }
}

pub(super) fn take_on(db: &Connection, taken: &Taken, sent_as: NodeId) -> DbResult<()> {
    for id in std::iter::once(&taken.id).chain(&taken.along) {
        let left = db.execute(
            "UPDATE messages SET state = 'sent', node_id = ?2, changed_at = ?3
             WHERE id = ?1 AND state = 'waiting'",
            params![id, sent_as, now_ms()],
        )?;
        if left != 1 {
            return Err(rusqlite::Error::StatementChangedRows(left));
        }
        drop_attachments_on(db, *id)?;
    }
    db.execute(
        "INSERT INTO inboxes (window_head, in_row) VALUES (?1, ?2)
         ON CONFLICT (window_head) DO UPDATE SET in_row = CASE WHEN ?2 THEN in_row + 1 ELSE 0 END",
        params![taken.head, taken.counts],
    )?;
    Ok(())
}

fn drop_attachments_on(db: &Connection, id: MessageId) -> DbResult<()> {
    db.execute(
        "DELETE FROM attachments WHERE id IN (
             SELECT attachment_id FROM message_attachments WHERE message_id = ?1)",
        [id],
    )?;
    Ok(())
}

fn inbox_on(db: &Connection, head: NodeId) -> DbResult<ChatInbox> {
    let waiting = list_on(db, head, MessageState::Waiting)?;
    db.query_row(
        "SELECT n.project_id, coalesce(i.receives, 1), i.paused IS NOT NULL, i.paused, i.error,
                coalesce(i.in_row, 0)
         FROM nodes n LEFT JOIN inboxes i ON i.window_head = n.id WHERE n.id = ?1",
        [head],
        |r| {
            let paused: bool = r.get(2)?;
            Ok(ChatInbox {
                node_id: head,
                project_id: r.get(0)?,
                receives: r.get(1)?,
                paused: paused.then(|| enum_from_row(r, 3)).transpose()?,
                error: r.get(4)?,
                in_row: r.get(5)?,
                waiting,
            })
        },
    )
}

fn list_on(db: &Connection, head: NodeId, state: MessageState) -> DbResult<Vec<ChatMessage>> {
    let mut messages: Vec<ChatMessage> = db
        .prepare_cached(&format!(
            "{MESSAGE} WHERE window_head = ?1 AND state = ?2 ORDER BY id"
        ))?
        .query_map(params![head, enum_str(&state)], from_row)?
        .collect::<DbResult<_>>()?;
    for m in &mut messages {
        m.attachments = attachments_on(db, m.id)?;
    }
    Ok(messages)
}

fn one_on(db: &Connection, id: MessageId) -> DbResult<ChatMessage> {
    let mut message = db.query_row(&format!("{MESSAGE} WHERE id = ?1"), [id], from_row)?;
    message.attachments = attachments_on(db, id)?;
    Ok(message)
}

fn from_row(r: &Row) -> DbResult<ChatMessage> {
    Ok(ChatMessage {
        id: r.get(0)?,
        node_id: r.get(1)?,
        by: WrittenBy {
            writer: enum_from_row(r, 2)?,
            chat: r.get(3)?,
            reply: r.get(4)?,
        },
        state: enum_from_row(r, 5)?,
        text: r.get(6)?,
        attachments: vec![],
        goes_along: r.get(7)?,
        created_at: r.get(8)?,
        sent_as: r.get(9)?,
    })
}

fn attachments_on(db: &Connection, id: MessageId) -> DbResult<Vec<clerse_protocol::AttachmentRef>> {
    attachments::linked_on(
        db,
        "SELECT a.id, a.kind, a.name, a.media_type, a.size
         FROM message_attachments s JOIN attachments a ON a.id = s.attachment_id
         WHERE s.message_id = ?1 ORDER BY a.id",
        id,
    )
}
