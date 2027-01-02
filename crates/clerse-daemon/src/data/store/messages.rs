use super::{
    DbResult, NewAttachment, Store, attachments, done_on, enum_from_row, enum_str, is_hidden_db,
    now_ms, to_json,
};
use clerse_protocol::{
    AgentId, ChatInbox, ChatMessage, MessageId, MessageState, NodeId, Pause, Schedule, ScheduleId,
    ShellId, TurnOptions, Writer, WrittenBy,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum About {
    HelperDone(AgentId),
    CommandDone(ShellId),
    Quiet(Runs, Silence),
    SameFolder(NodeId, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Runs {
    Helper(AgentId),
    Command(ShellId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Silence {
    FiveMinutes,
    FifteenMinutes,
}

impl Silence {
    pub(crate) const ALL: [Self; 2] = [Self::FiveMinutes, Self::FifteenMinutes];

    pub(crate) fn minutes(self) -> u64 {
        match self {
            Self::FiveMinutes => 5,
            Self::FifteenMinutes => 15,
        }
    }

    pub(crate) fn time(self) -> Duration {
        Duration::from_secs(self.minutes() * 60)
    }
}

impl About {
    fn key(&self) -> String {
        match *self {
            Self::HelperDone(helper) => format!("helper:{helper}:done"),
            Self::CommandDone(shell) => format!("shell:{shell}:done"),
            Self::Quiet(Runs::Helper(id), silence) => {
                format!("helper:{id}:quiet:{}", silence.time().as_secs())
            }
            Self::Quiet(Runs::Command(id), silence) => {
                format!("shell:{id}:quiet:{}", silence.time().as_secs())
            }
            Self::SameFolder(other, ref folder) => format!("folder:{other}:{folder}"),
        }
    }

    fn of(key: &str) -> Option<Self> {
        let id = key.split(':').nth(1)?;
        let Ok(id) = id.parse() else {
            return None;
        };
        if let Some(folder) = key.strip_prefix(&format!("folder:{id}:")) {
            return Some(Self::SameFolder(id, folder.to_owned()));
        }
        let quiet = |runs| Silence::ALL.map(|silence| Self::Quiet(runs, silence));
        [Self::HelperDone(id), Self::CommandDone(id)]
            .into_iter()
            .chain(quiet(Runs::Helper(id)))
            .chain(quiet(Runs::Command(id)))
            .find(|about| about.key() == key)
    }

    pub(crate) fn goes_along(&self) -> bool {
        matches!(
            self,
            Self::Quiet(Runs::Command(_), _) | Self::SameFolder(..)
        )
    }
}

pub(crate) struct NewMessage<'a> {
    pub head: NodeId,
    pub by: WrittenBy,
    pub about: Option<About>,
    pub text: &'a str,
    pub goes_along: bool,
    pub options: &'a TurnOptions,
    pub attach: &'a [NewAttachment],
    pub schedule: Option<ScheduleId>,
}

static NO_PICKS: TurnOptions = TurnOptions {
    account_id: None,
    model: None,
    effort: None,
};

impl<'a> NewMessage<'a> {
    pub(crate) fn note(head: NodeId, about: About, text: &'a str) -> Self {
        Self {
            head,
            by: WrittenBy {
                writer: Writer::Clerse,
                chat: None,
                reply: None,
            },
            goes_along: about.goes_along(),
            about: Some(about),
            text,
            options: &NO_PICKS,
            attach: &[],
            schedule: None,
        }
    }

    pub(crate) fn of_schedule(schedule: &'a Schedule) -> Self {
        Self {
            head: schedule.node_id,
            by: WrittenBy {
                writer: Writer::Owner,
                chat: None,
                reply: None,
            },
            about: None,
            text: &schedule.text,
            goes_along: false,
            options: &NO_PICKS,
            attach: &[],
            schedule: Some(schedule.id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Count {
    Anew,
    OneMore,
    Stays,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Taken {
    pub head: NodeId,
    pub id: MessageId,
    pub along: Vec<MessageId>,
    pub counts: Count,
}

const MESSAGE: &str =
    "SELECT id, window_head, writer, from_chat, from_reply, state, text, goes_along,
                              created_at, node_id, schedule_id FROM messages";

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

    pub(crate) fn waiting_notes(&self, head: NodeId) -> DbResult<Vec<(MessageId, About)>> {
        let db = self.db();
        let mut notes = db.prepare_cached(
            "SELECT id, about FROM messages
             WHERE window_head = ?1 AND state = 'waiting' AND about IS NOT NULL ORDER BY id",
        )?;
        let notes = notes.query_map([head], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let known = |(id, key): (MessageId, String)| Some((id, About::of(&key)?));
        (notes.filter_map(|note| note.map(known).transpose())).collect()
    }

    pub(crate) fn add_message(&self, new: &NewMessage) -> DbResult<MessageId> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let id = add_message_on(&tx, new)?;
        done_on(&tx, &["message.post"], &[id])?;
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
            done_on(&tx, &["message.delete"], &[])?;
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

    pub(crate) fn remove_quiet_notes(&self) -> DbResult<usize> {
        self.db().execute(
            "UPDATE messages SET state = 'removed', changed_at = ?1
             WHERE state = 'waiting' AND about GLOB '*:quiet:*'",
            [now_ms()],
        )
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
        self.in_one(|db| {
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
            done_on(db, &["message.go_on"], &[])?;
            Ok(opened > 0)
        })
    }

    pub(crate) fn inbox_opened_after(&self, head: NodeId) -> DbResult<Option<NodeId>> {
        let after = "SELECT opened_after FROM inboxes WHERE window_head = ?1";
        let after = self.db().query_row(after, [head], |r| r.get(0));
        Ok(after.optional()?.flatten())
    }

    pub(crate) fn set_inbox_receives(&self, head: NodeId, on: bool) -> DbResult<()> {
        self.in_one(|db| {
            db.execute(
                "INSERT INTO inboxes (window_head, receives) VALUES (?1, ?2)
                 ON CONFLICT (window_head) DO UPDATE SET receives = ?2",
                params![head, on],
            )?;
            done_on(db, &["message.receive"], &[])
        })
    }
}

pub(super) fn add_message_on(db: &Connection, new: &NewMessage) -> DbResult<MessageId> {
    let about = new.about.as_ref().map(About::key);
    let added = db.execute(
        "INSERT INTO messages (window_head, writer, from_chat, from_reply, about, options_json,
                               text, goes_along, created_at, changed_at, schedule_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10)
         ON CONFLICT (window_head, about) WHERE about IS NOT NULL DO NOTHING",
        params![
            new.head,
            enum_str(&new.by.writer),
            new.by.chat,
            new.by.reply,
            about,
            to_json(new.options),
            new.text,
            new.goes_along,
            now_ms(),
            new.schedule
        ],
    )?;
    if added == 0 {
        let same = "SELECT id FROM messages WHERE window_head = ?1 AND about = ?2";
        return db.query_row(same, params![new.head, about], |r| r.get(0));
    }
    let id = db.last_insert_rowid();
    let project = db.query_row(
        "SELECT project_id FROM nodes WHERE id = ?1",
        [new.head],
        |r| r.get(0),
    )?;
    for stored in attachments::insert_on(db, project, new.attach)? {
        db.execute(
            "INSERT INTO message_attachments (attachment_id, message_id) VALUES (?1, ?2)",
            [stored.id, id],
        )?;
    }
    if let (Writer::Chat, Some(writer)) = (new.by.writer, new.by.chat) {
        db.execute(
            "INSERT INTO inboxes (window_head, in_row) VALUES (?1, 1)
             ON CONFLICT (window_head) DO UPDATE SET in_row = in_row + 1",
            [writer],
        )?;
    }
    Ok(id)
}

pub(super) fn pass_over_on(db: &Connection, head: NodeId, reply: NodeId) -> DbResult<()> {
    db.execute(
        "INSERT INTO inboxes (window_head, opened_after) VALUES (?1, ?2)
         ON CONFLICT (window_head) DO UPDATE SET opened_after = ?2, paused = NULL, error = NULL
         WHERE paused IS NULL OR paused = 'failed'",
        [head, reply],
    )?;
    Ok(())
}

pub(super) fn take_on(db: &Connection, taken: &Taken, sent_as: NodeId) -> DbResult<()> {
    send_on(db, taken.id, sent_as)?;
    for &id in &taken.along {
        send_on(db, id, sent_as)?;
    }
    let set = match taken.counts {
        Count::Stays => return Ok(()),
        Count::Anew => {
            "INSERT INTO inboxes (window_head) VALUES (?1)
             ON CONFLICT (window_head) DO UPDATE SET in_row = 0"
        }
        Count::OneMore => {
            "INSERT INTO inboxes (window_head, in_row) VALUES (?1, 1)
             ON CONFLICT (window_head) DO UPDATE SET in_row = in_row + 1"
        }
    };
    db.execute(set, [taken.head])?;
    Ok(())
}

pub(super) fn send_on(db: &Connection, id: MessageId, sent_as: NodeId) -> DbResult<()> {
    let left = db.execute(
        "UPDATE messages SET state = 'sent', node_id = ?2, changed_at = ?3
         WHERE id = ?1 AND state = 'waiting'",
        params![id, sent_as, now_ms()],
    )?;
    if left != 1 {
        return Err(rusqlite::Error::StatementChangedRows(left));
    }
    drop_attachments_on(db, id)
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
                asks_about: None,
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
        schedule_id: r.get(10)?,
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
