use super::super::clear::window_of_session;
use super::super::{DbResult, FirstRepos, Store, done_on, now_ms, repos, save_node_on};
use super::{Line, up_to_the_last_uuid};
use crate::features::session_messages::SessionMessages;
use clerse_protocol::{AccountId, Author, NodeId, ProjectId, SessionNote};
use rusqlite::Connection;
use std::collections::HashSet;

const KNOWN: &str = "SELECT session FROM (
    SELECT claude_session_id AS session FROM nodes
    UNION ALL SELECT claude_session_id FROM asides
    UNION ALL SELECT session_id FROM replaced_sessions
    UNION ALL SELECT session_id FROM wiped_sessions)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Opened {
    New(NodeId),
    Known(NodeId),
    Hidden,
    Empty,
}

impl Store {
    pub(crate) fn known_sessions(&self) -> DbResult<HashSet<String>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!("{KNOWN} WHERE session IS NOT NULL"))?;
        stmt.query_map([], |r| r.get(0))?.collect()
    }

    pub(crate) fn known_session(&self, session: &str) -> DbResult<Option<Opened>> {
        known_on(&self.db(), session)
    }

    pub(crate) fn open_session(
        &self,
        project: ProjectId,
        account: AccountId,
        session: &str,
        repos: Option<Vec<String>>,
        read: SessionMessages,
    ) -> DbResult<Opened> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if let Some(known) = known_on(&tx, session)? {
            return Ok(known);
        }
        let messages = up_to_the_last_uuid(read.new);
        let line = Line {
            db: &tx,
            project,
            account,
            session,
            epoch: 0,
            tip: None,
            at: messages.iter().find_map(|m| m.at).unwrap_or_else(now_ms),
            repos: repos.clone(),
            written: vec![],
        };
        let written = line.write(messages)?;
        let [head, .., last_reply] = written[..] else {
            return Ok(Opened::Empty);
        };
        match repos {
            Some(its) => repos::begin_on(&tx, project, head, &FirstRepos::These(its))?,
            None => repos::projects_folder_on(&tx, project, head)?,
        }
        if read.name.is_some() {
            let mut node = self.node_on(&tx, head)?;
            node.content.title = read.name;
            node.content.title_by = Some(Author::Owner);
            save_node_on(&tx, &node)?;
        }
        if read.something_missing {
            let mut node = self.node_on(&tx, last_reply)?;
            node.content.session_note = Some(SessionNote::Unread);
            save_node_on(&tx, &node)?;
        }
        done_on(&tx, &["session.open"], &[head])?;
        tx.commit()?;
        Ok(Opened::New(head))
    }
}

fn known_on(db: &Connection, session: &str) -> DbResult<Option<Opened>> {
    if let Some(head) = window_of_session(db, session)? {
        return Ok(Some(Opened::Known(head)));
    }
    let is_known = format!("SELECT EXISTS ({KNOWN} WHERE session = ?1)");
    let is_known: bool = db.query_row(&is_known, [session], |r| r.get(0))?;
    Ok(is_known.then_some(Opened::Hidden))
}
