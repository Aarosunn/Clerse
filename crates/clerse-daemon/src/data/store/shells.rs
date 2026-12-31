use super::messages::add_message_on;
use super::{DbResult, NewMessage, Store, agent_of, chat_of, enum_str};
use clerse_protocol::{AgentId, NodeId, Shell, ShellId, ShellStatus};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const COLUMNS: &str = "id, project_id, chat_id, parent_node_id, tool_call_id, command, title, \
                       status, exit_code, started_at, ended_at, waited, told";

fn from_row(r: &Row) -> DbResult<Shell> {
    let status: String = r.get(7)?;
    Ok(Shell {
        id: r.get(0)?,
        project_id: r.get(1)?,
        chat_id: r.get(2)?,
        parent_node_id: r.get(3)?,
        tool_call_id: r.get(4)?,
        command: r.get(5)?,
        title: r.get(6)?,
        status: serde_json::from_value(Value::String(status)).unwrap_or(ShellStatus::Unknown),
        exit_code: r.get(8)?,
        started_at: r.get(9)?,
        ended_at: r.get(10)?,
        waited: r.get(11)?,
        told: r.get(12)?,
        quiet_since: None,
    })
}

pub(crate) struct ShellEnd {
    pub status: ShellStatus,
    pub exit_code: Option<i32>,
    pub at: i64,
    pub tail: Option<String>,
    pub waited: bool,
}

impl Store {
    pub(crate) fn insert_shell(&self, s: &Shell, native_id: &str) -> DbResult<Shell> {
        let db = self.db();
        let chat = chat_of(&db, s.parent_node_id)?;
        db.query_row(
            &format!(
                "INSERT INTO shells (project_id, chat_id, parent_node_id, tool_call_id, native_id,
                                     command, title, status, started_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) RETURNING {COLUMNS}"
            ),
            params![
                s.project_id,
                chat,
                s.parent_node_id,
                s.tool_call_id,
                native_id,
                s.command,
                s.title,
                enum_str(&s.status),
                s.started_at
            ],
            from_row,
        )
    }

    pub(crate) fn shell(&self, id: ShellId) -> DbResult<Option<Shell>> {
        self.db()
            .query_row(
                &format!("SELECT {COLUMNS} FROM shells WHERE id = ?1"),
                [id],
                from_row,
            )
            .optional()
    }

    pub(crate) fn agent_of_shell(&self, s: &Shell) -> DbResult<Option<AgentId>> {
        agent_of(&self.db(), s.parent_node_id)
    }

    pub(crate) fn shells(&self, chat_id: NodeId) -> DbResult<Vec<Shell>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT {COLUMNS} FROM shells WHERE chat_id = ?1 ORDER BY id"
        ))?;
        stmt.query_map([chat_id], from_row)?.collect()
    }

    pub(crate) fn running_shells(&self) -> DbResult<Vec<Shell>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT {COLUMNS} FROM shells WHERE status = 'running' ORDER BY id"
        ))?;
        stmt.query_map([], from_row)?.collect()
    }

    pub(crate) fn set_shell_output(&self, id: ShellId, file: &Path) -> DbResult<()> {
        self.db().execute(
            "UPDATE shells SET output_file = ?2 WHERE id = ?1",
            params![id, file.as_os_str().as_bytes()],
        )?;
        Ok(())
    }

    pub(crate) fn shell_output(&self, id: ShellId) -> DbResult<(Option<PathBuf>, String)> {
        self.db().query_row(
            "SELECT CAST(output_file AS BLOB), tail FROM shells WHERE id = ?1",
            [id],
            |r| {
                let file: Option<Vec<u8>> = r.get(0)?;
                let file = file.map(|f| PathBuf::from(OsStr::from_bytes(&f)));
                Ok((file, r.get(1)?))
            },
        )
    }

    pub(crate) fn end_shell(
        &self,
        id: ShellId,
        end: &ShellEnd,
        note: Option<&NewMessage>,
    ) -> DbResult<Option<Shell>> {
        let mut db = self.db();
        if let Some(note) = note {
            match end_with_note_on(&mut db, id, end, note) {
                Ok(ended) => {
                    self.to_disk.notify_one();
                    return Ok(ended);
                }
                Err(e) => eprintln!(
                    "clerse-daemon: chat {} is not told that command {id} ended: {e}",
                    note.head
                ),
            }
        }
        end_on(&db, id, end)
    }

    pub(crate) fn shell_heard(&self, id: ShellId) -> DbResult<Option<Shell>> {
        self.set_told(id, "told = 1", "told = 0")
    }

    pub(crate) fn tell_shell(&self, id: ShellId) -> DbResult<Option<Shell>> {
        let may = "told = 0 AND status IN ('done', 'failed')";
        self.set_told(id, "told = 1, tell_waits = 1", may)
    }

    pub(crate) fn untell_shell(&self, id: ShellId) -> DbResult<Option<Shell>> {
        self.set_told(id, "told = 0, tell_waits = 0", "TRUE")
    }

    pub(crate) fn shells_to_tell(&self) -> DbResult<Vec<ShellId>> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT id FROM shells WHERE tell_waits = 1 ORDER BY id")?;
        stmt.query_map([], |r| r.get(0))?.collect()
    }

    pub(crate) fn untell_waiting(&self) -> DbResult<()> {
        let sql = "UPDATE shells SET told = 0, tell_waits = 0 WHERE tell_waits = 1";
        self.db().execute(sql, [])?;
        Ok(())
    }

    fn set_told(&self, id: ShellId, set: &str, may: &str) -> DbResult<Option<Shell>> {
        self.db()
            .query_row(
                &format!("UPDATE shells SET {set} WHERE id = ?1 AND {may} RETURNING {COLUMNS}"),
                [id],
                from_row,
            )
            .optional()
    }
}

fn end_on(db: &Connection, id: ShellId, end: &ShellEnd) -> DbResult<Option<Shell>> {
    db.query_row(
        &format!(
            "UPDATE shells SET status = ?2, exit_code = ?3, ended_at = MAX(?4, started_at),
                               tail = COALESCE(?5, ''), waited = ?6,
                               output_file = IIF(?5 IS NULL, NULL, output_file)
             WHERE id = ?1 AND status = 'running' RETURNING {COLUMNS}"
        ),
        params![
            id,
            enum_str(&end.status),
            end.exit_code,
            end.at,
            end.tail,
            end.waited
        ],
        from_row,
    )
    .optional()
}

fn end_with_note_on(
    db: &mut Connection,
    id: ShellId,
    end: &ShellEnd,
    note: &NewMessage,
) -> DbResult<Option<Shell>> {
    let tx = db.transaction()?;
    let ended = end_on(&tx, id, end)?;
    if ended.is_some() {
        add_message_on(&tx, note)?;
    }
    tx.commit()?;
    Ok(ended)
}

pub(super) fn told_on(db: &Connection, id: ShellId) -> DbResult<()> {
    let told = "UPDATE shells SET told = 1, tell_waits = 0 WHERE id = ?1";
    db.execute(told, [id])?;
    Ok(())
}
