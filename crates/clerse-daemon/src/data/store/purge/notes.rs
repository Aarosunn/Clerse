use super::ids;
use crate::data::store::DbResult;
use crate::execution::start::{NOTE_OF_CLERSE, WHO_WROTE_IT, another_chat, not_the_user};
use crate::features::same_folder::without_the_chat;
use clerse_protocol::{AttachmentId, MessageId, NodeId};
use rusqlite::{Connection, params};
use std::collections::HashSet;

const NOTES: &str = "SELECT n.id, n.content_json ->> '$.written_by.chat', note.key, a.id
    FROM nodes n, json_each(n.content_json, '$.attachments') note
    JOIN attachments a ON a.id = note.value ->> '$.id'
    WHERE n.content_json ->> '$.written_by.chat' IN purge AND n.id NOT IN purge
      AND a.kind = 'note' AND a.name = ?1";

const FORGET_IN_NODES: [&str; 2] = [
    "UPDATE nodes SET content_json = json_remove(content_json, '$.written_by.chat')
     WHERE content_json ->> '$.written_by.chat' IN purge AND id NOT IN purge",
    "UPDATE nodes SET content_json = json_remove(content_json, '$.written_by.reply')
     WHERE content_json ->> '$.written_by.reply' IN purge AND id NOT IN purge",
];

const FORGET_IN_MESSAGES: [&str; 2] = [
    "UPDATE messages SET from_chat = NULL WHERE from_chat IN purge",
    "UPDATE messages SET from_reply = NULL WHERE from_reply IN purge",
];

pub(super) fn forget_who_wrote(tx: &Connection) -> DbResult<()> {
    let notes: Vec<(NodeId, NodeId, i64, AttachmentId)> = tx
        .prepare(NOTES)?
        .query_map([WHO_WROTE_IT], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<DbResult<_>>()?;
    let text = not_the_user(&another_chat(None));
    for (message, chat, at, note) in notes {
        let names_the_chat = "SELECT data = ?3 OR substr(data, 1, length(?2)) = ?2
            FROM attachments WHERE id = ?1";
        let is_ours: bool = tx.query_row(
            names_the_chat,
            params![note, another_chat(Some(chat)), text],
            |r| r.get(0),
        )?;
        if !is_ours {
            continue;
        }
        rewrite(tx, message, at, note, &text)?;
    }
    for sql in FORGET_IN_NODES.iter().chain(&FORGET_IN_MESSAGES) {
        tx.execute(sql, [])?;
    }
    Ok(())
}

fn rewrite(
    tx: &Connection,
    message: NodeId,
    at: i64,
    note: AttachmentId,
    text: &str,
) -> DbResult<()> {
    let size = text.len() as i64;
    tx.execute(
        "UPDATE attachments SET data = ?2, size = ?3 WHERE id = ?1",
        params![note, text, size],
    )?;
    tx.execute(
        "UPDATE nodes SET content_json =
             json_set(content_json, '$.attachments[' || ?2 || '].size', ?3) WHERE id = ?1",
        params![message, at, size],
    )?;
    Ok(())
}

const ABOUT_THE_ERASED: &str = "SELECT m.id FROM messages m
    JOIN purge gone ON m.about GLOB 'folder:' || gone.id || ':*' WHERE m.window_head NOT IN purge";

const NOTES_OF_CLERSE: &str = "SELECT n.id, note.key, a.id, a.data
    FROM nodes n, json_each(n.content_json, '$.attachments') note
    JOIN attachments a ON a.id = note.value ->> '$.id'
    WHERE n.id NOT IN purge AND a.kind = 'note' AND a.name = ?1";

pub(super) fn forget_folder_notes(tx: &Connection) -> DbResult<Vec<NodeId>> {
    tx.execute(
        &format!(
            "DELETE FROM events WHERE kind = 'chat_inbox_updated' AND EXISTS (
                 SELECT 1 FROM json_each(payload_json, '$.inbox.waiting') waits
                 WHERE waits.value ->> '$.id' IN ({ABOUT_THE_ERASED}))"
        ),
        [],
    )?;
    let waited_in = format!(
        "SELECT DISTINCT window_head FROM messages
         WHERE state = 'waiting' AND id IN ({ABOUT_THE_ERASED})"
    );
    let waited_in = ids(tx, &waited_in)?;
    let erased: HashSet<NodeId> = ids(tx, "SELECT id FROM purge")?.into_iter().collect();
    let is_erased = |chat| erased.contains(&chat);

    let sent = format!(
        "SELECT id, text FROM messages WHERE state = 'sent' AND id IN ({ABOUT_THE_ERASED})"
    );
    let sent: Vec<(MessageId, String)> = (tx.prepare(&sent)?)
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<DbResult<_>>()?;
    for (id, text) in sent {
        if let Some(text) = without_the_chat(&text, is_erased) {
            let forget = "UPDATE messages SET text = ?2, about = NULL WHERE id = ?1";
            tx.execute(forget, params![id, text])?;
        }
    }
    let rest = format!("DELETE FROM messages WHERE id IN ({ABOUT_THE_ERASED})");
    tx.execute(&rest, [])?;

    let beside: Vec<(NodeId, i64, AttachmentId, String)> = (tx.prepare(NOTES_OF_CLERSE)?)
        .query_map([NOTE_OF_CLERSE], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<DbResult<_>>()?;
    for (message, at, note, text) in beside {
        if let Some(text) = without_the_chat(&text, is_erased) {
            rewrite(tx, message, at, note, &text)?;
        }
    }
    Ok(waited_in)
}
