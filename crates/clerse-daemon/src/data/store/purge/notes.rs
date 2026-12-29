use crate::data::store::DbResult;
use crate::execution::start::{WHO_WROTE_IT, another_chat, not_the_user};
use clerse_protocol::{AttachmentId, NodeId};
use rusqlite::{Connection, params};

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
    let size = text.len() as i64;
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
        tx.execute(
            "UPDATE attachments SET data = ?2, size = ?3 WHERE id = ?1",
            params![note, text, size],
        )?;
        tx.execute(
            "UPDATE nodes SET content_json =
                 json_set(content_json, '$.attachments[' || ?2 || '].size', ?3) WHERE id = ?1",
            params![message, at, size],
        )?;
    }
    for sql in FORGET_IN_NODES.iter().chain(&FORGET_IN_MESSAGES) {
        tx.execute(sql, [])?;
    }
    Ok(())
}
