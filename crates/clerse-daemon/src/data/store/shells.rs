//! Commands left running in the background (table `shells`, ADR 0026).

use super::{DbResult, Store, chat_of, enum_str};
use clerse_protocol::{NodeId, Shell, ShellId, ShellStatus};
use rusqlite::{OptionalExtension, Row, params};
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
    })
}

/// How a shell ended.
pub struct ShellEnd {
    pub status: ShellStatus,
    pub exit_code: Option<i32>,
    pub at: i64,
    /// The end of its output.
    pub tail: String,
    /// [`Shell::waited`].
    pub waited: bool,
}

impl Store {
    /// Stores a shell that has just started, and returns it with its `id` and `chat_id` (the
    /// caller's are ignored; as for [`Store::save_agent`]).
    pub fn insert_shell(&self, s: &Shell, native_id: &str) -> DbResult<Shell> {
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

    pub fn shell(&self, id: ShellId) -> DbResult<Option<Shell>> {
        self.shell_where("id = ?1", id)
    }

    /// Every shell of the chat `chat_id`, oldest first.
    pub fn shells(&self, chat_id: NodeId) -> DbResult<Vec<Shell>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT {COLUMNS} FROM shells WHERE chat_id = ?1 ORDER BY id"
        ))?;
        stmt.query_map([chat_id], from_row)?.collect()
    }

    /// Every shell that runs, oldest first.
    pub fn running_shells(&self) -> DbResult<Vec<Shell>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT {COLUMNS} FROM shells WHERE status = 'running' ORDER BY id"
        ))?;
        stmt.query_map([], from_row)?.collect()
    }

    pub fn set_shell_output(&self, id: ShellId, file: &Path) -> DbResult<()> {
        self.db().execute(
            "UPDATE shells SET output_file = ?2 WHERE id = ?1",
            params![id, file.as_os_str().as_bytes()],
        )?;
        Ok(())
    }

    /// Where the CLI writes the output of shell `id`, and the end of it that was kept.
    pub fn shell_output(&self, id: ShellId) -> DbResult<(Option<PathBuf>, String)> {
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

    /// Ends shell `id`; `None`: it had ended before.
    pub fn end_shell(&self, id: ShellId, end: &ShellEnd) -> DbResult<Option<Shell>> {
        self.db()
            .query_row(
                &format!(
                    "UPDATE shells SET status = ?2, exit_code = ?3, ended_at = MAX(?4, started_at),
                                       tail = ?5, waited = ?6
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

    /// The model heard of the end of shell `id` in its own turn; `None`: it was told before.
    pub fn shell_heard(&self, id: ShellId) -> DbResult<Option<Shell>> {
        self.shell_where("id = ?1 AND told = 0", id)?
            .map_or(Ok(None), |_| self.set_told(id, "told = 1"))
    }

    /// The user wants shell `id` told: only one that ended by itself, and only once. It waits
    /// ([`Self::shells_to_tell`]) until [`Self::shell_told`] or [`Self::untell_shell`].
    pub fn tell_shell(&self, id: ShellId) -> DbResult<Option<Shell>> {
        let may = "id = ?1 AND told = 0 AND status IN ('done', 'failed')";
        self.shell_where(may, id)?
            .map_or(Ok(None), |_| self.set_told(id, "told = 1, tell_waits = 1"))
    }

    /// The turn that tells it has started.
    pub fn shell_told(&self, id: ShellId) -> DbResult<Option<Shell>> {
        self.set_told(id, "tell_waits = 0")
    }

    /// It cannot be told.
    pub fn untell_shell(&self, id: ShellId) -> DbResult<Option<Shell>> {
        self.set_told(id, "told = 0, tell_waits = 0")
    }

    /// Those the user wants told, oldest first.
    pub fn shells_to_tell(&self) -> DbResult<Vec<ShellId>> {
        let db = self.db();
        let mut stmt = db.prepare("SELECT id FROM shells WHERE tell_waits = 1 ORDER BY id")?;
        stmt.query_map([], |r| r.get(0))?.collect()
    }

    /// At start-up: what ran died with the last daemon, and no turn is left to wait for.
    pub fn settle_shells(&self, now: i64) -> DbResult<()> {
        let db = self.db();
        db.execute(
            "UPDATE shells SET status = 'stopped', ended_at = MAX(?1, started_at)
             WHERE status = 'running'",
            [now],
        )?;
        db.execute(
            "UPDATE shells SET told = 0, tell_waits = 0 WHERE tell_waits = 1",
            [],
        )?;
        Ok(())
    }

    fn shell_where(&self, condition: &str, id: ShellId) -> DbResult<Option<Shell>> {
        self.db()
            .query_row(
                &format!("SELECT {COLUMNS} FROM shells WHERE {condition}"),
                [id],
                from_row,
            )
            .optional()
    }

    fn set_told(&self, id: ShellId, set: &str) -> DbResult<Option<Shell>> {
        self.db()
            .query_row(
                &format!("UPDATE shells SET {set} WHERE id = ?1 RETURNING {COLUMNS}"),
                [id],
                from_row,
            )
            .optional()
    }
}
