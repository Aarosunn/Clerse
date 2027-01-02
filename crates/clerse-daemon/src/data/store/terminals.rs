use super::{DbResult, Store, now_ms};
use clerse_protocol::{ProjectId, ShellName, TerminalId};
use rusqlite::{OptionalExtension, Params, Row, params};

const COLUMNS: &str = "id, project_id, folder, name, shell, opened_at, closed_at";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Card {
    pub id: TerminalId,
    pub project_id: ProjectId,
    pub folder: String,
    pub name: Option<String>,
    pub shell: ShellName,
    pub opened_at: i64,
    pub closed_at: Option<i64>,
}

fn from_row(r: &Row) -> DbResult<Card> {
    Ok(Card {
        id: r.get(0)?,
        project_id: r.get(1)?,
        folder: r.get(2)?,
        name: r.get(3)?,
        shell: ShellName(r.get(4)?),
        opened_at: r.get(5)?,
        closed_at: r.get(6)?,
    })
}

impl Store {
    fn a_terminal(&self, sql: &str, values: impl Params) -> DbResult<Option<Card>> {
        self.db().query_row(sql, values, from_row).optional()
    }

    fn some_terminals(&self, which: &str, values: impl Params) -> DbResult<Vec<Card>> {
        let db = self.db();
        let sql =
            format!("SELECT {COLUMNS} FROM terminals WHERE closed_at IS NULL {which} ORDER BY id");
        let mut stmt = db.prepare(&sql)?;
        stmt.query_map(values, from_row)?.collect()
    }

    pub(crate) fn add_terminal(
        &self,
        project: ProjectId,
        folder: &str,
        shell: &ShellName,
    ) -> DbResult<Card> {
        let sql = format!(
            "INSERT INTO terminals (project_id, folder, shell, opened_at) VALUES (?1, ?2, ?3, ?4)
             RETURNING {COLUMNS}"
        );
        let values = params![project, folder, shell.0, now_ms()];
        self.db().query_row(&sql, values, from_row)
    }

    pub(crate) fn remove_terminal(&self, id: TerminalId) -> DbResult<()> {
        let sql = "DELETE FROM terminals WHERE id = ?1";
        self.db().execute(sql, [id]).map(drop)
    }

    pub(crate) fn remove_closed_terminals(&self) -> DbResult<()> {
        let sql = "DELETE FROM terminals WHERE closed_at IS NOT NULL";
        self.db().execute(sql, []).map(drop)
    }

    pub(crate) fn terminal(&self, id: TerminalId) -> DbResult<Option<Card>> {
        let sql = format!("SELECT {COLUMNS} FROM terminals WHERE id = ?1");
        self.a_terminal(&sql, [id])
    }

    pub(crate) fn terminal_of(&self, shell: &ShellName) -> DbResult<Option<Card>> {
        let sql = format!("SELECT {COLUMNS} FROM terminals WHERE shell = ?1 AND closed_at IS NULL");
        self.a_terminal(&sql, [&shell.0])
    }

    pub(crate) fn terminals(&self, project: ProjectId) -> DbResult<Vec<Card>> {
        self.some_terminals("AND project_id = ?1", [project])
    }

    pub(crate) fn all_terminals(&self) -> DbResult<Vec<Card>> {
        self.some_terminals("", [])
    }

    pub(crate) fn rename_terminal(
        &self,
        id: TerminalId,
        name: Option<&str>,
    ) -> DbResult<Option<Card>> {
        let sql = format!(
            "UPDATE terminals SET name = ?2 WHERE id = ?1 AND closed_at IS NULL RETURNING {COLUMNS}"
        );
        self.a_terminal(&sql, params![id, name])
    }

    pub(crate) fn take_shell(&self, as_read: &Card, new: &ShellName) -> DbResult<Option<Card>> {
        let sql = format!(
            "UPDATE terminals SET shell = ?3, closed_at = NULL
             WHERE shell = ?1 AND closed_at IS ?2 RETURNING {COLUMNS}"
        );
        self.a_terminal(&sql, params![as_read.shell.0, as_read.closed_at, new.0])
    }

    pub(crate) fn give_shell_back(
        &self,
        new: &ShellName,
        as_before: &Card,
    ) -> DbResult<Option<Card>> {
        let sql = format!(
            "UPDATE terminals SET shell = ?2, closed_at = COALESCE(closed_at, ?3)
             WHERE shell = ?1 RETURNING {COLUMNS}"
        );
        self.a_terminal(&sql, params![new.0, as_before.shell.0, as_before.closed_at])
    }

    pub(crate) fn close_terminal(&self, shell: &ShellName) -> DbResult<Option<Card>> {
        let sql = format!(
            "UPDATE terminals SET closed_at = ?2 WHERE shell = ?1 AND closed_at IS NULL
             RETURNING {COLUMNS}"
        );
        self.a_terminal(&sql, params![shell.0, now_ms()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_card_comes_back_until_the_next_start_and_its_number_never_does() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("canvas.db")).unwrap();
        let project = s.add_project("/p", "p").unwrap().id;
        let [one, two, three] = ["1", "2", "3"].map(|name| ShellName(name.into()));
        let card = s.add_terminal(project, "/p", &one).unwrap();
        assert_eq!(s.terminals(project).unwrap(), std::slice::from_ref(&card));
        let closed = s.close_terminal(&one).unwrap().unwrap();
        assert!(closed.closed_at.is_some());
        assert_eq!(s.close_terminal(&one).unwrap(), None, "once");
        assert_eq!(s.terminal_of(&one).unwrap(), None);
        assert_eq!(s.rename_terminal(card.id, Some("a")).unwrap(), None);
        let back = s.take_shell(&closed, &two).unwrap().unwrap();
        assert_eq!((back.id, back.closed_at), (card.id, None));
        assert_eq!(s.take_shell(&closed, &three).unwrap(), None);
        assert_eq!(s.all_terminals().unwrap(), [back]);
        s.close_terminal(&two).unwrap();
        s.remove_closed_terminals().unwrap();
        assert_eq!(s.terminal(card.id).unwrap(), None);
        assert_ne!(s.add_terminal(project, "/p", &three).unwrap().id, card.id);
    }

    #[test]
    fn a_start_takes_a_card_only_as_it_was_read_and_gives_it_back_closed_if_it_was_closed() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("canvas.db")).unwrap();
        let project = s.add_project("/p", "p").unwrap().id;
        let [old, new] = ["old", "new"].map(|name| ShellName(name.into()));
        let open = s.add_terminal(project, "/p", &old).unwrap();

        s.take_shell(&open, &new).unwrap().unwrap();
        let back = s.give_shell_back(&new, &open).unwrap();
        assert_eq!(back.as_ref(), Some(&open), "an open card is open again");

        s.take_shell(&open, &new).unwrap().unwrap();
        let closed_at = s.close_terminal(&new).unwrap().unwrap().closed_at;
        assert!(closed_at.is_some());
        let back = s.give_shell_back(&new, &open).unwrap().unwrap();
        let closed = Card {
            closed_at,
            ..open.clone()
        };
        assert_eq!(back, closed, "closed meanwhile, it stays closed");
        assert_eq!(s.take_shell(&open, &new).unwrap(), None, "closed since");

        let long_ago = Card {
            closed_at: Some(1),
            ..open
        };
        s.take_shell(&closed, &new).unwrap().unwrap();
        let back = s.give_shell_back(&new, &long_ago).unwrap();
        assert_eq!(back, Some(long_ago.clone()), "its old time comes back");
        s.take_shell(&long_ago, &new).unwrap().unwrap();
        s.close_terminal(&new).unwrap().unwrap();
        let back = s.give_shell_back(&new, &long_ago).unwrap().unwrap();
        assert!(back.closed_at > Some(1), "the newer time stays");
    }
}
