use super::super::clear::window_of_session;
use super::super::{DbResult, Store, now_ms, repos, save_node_on};
use super::{Line, up_to_the_last_uuid};
use crate::SessionMessage;
use clerse_protocol::{AccountId, Author, NodeId, ProjectId};
use rusqlite::Connection;

const IS_KNOWN: &str = "SELECT
    EXISTS (SELECT 1 FROM nodes WHERE claude_session_id = ?1)
    OR EXISTS (SELECT 1 FROM asides WHERE claude_session_id = ?1)
    OR EXISTS (SELECT 1 FROM replaced_sessions WHERE session_id = ?1)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Opened {
    New(NodeId),
    Known(NodeId),
    Hidden,
    Empty,
}

impl Store {
    pub(crate) fn open_session(
        &self,
        project: ProjectId,
        account: AccountId,
        session: &str,
        title: Option<String>,
        messages: Vec<SessionMessage>,
    ) -> DbResult<Opened> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if let Some(known) = known_on(&tx, session)? {
            return Ok(known);
        }
        let messages = up_to_the_last_uuid(messages);
        let line = Line {
            db: &tx,
            project,
            account,
            session,
            epoch: 0,
            tip: None,
            at: messages.iter().find_map(|m| m.at).unwrap_or_else(now_ms),
            repos: None,
            written: vec![],
        };
        let Some(&head) = line.write(messages)?.first() else {
            return Ok(Opened::Empty);
        };
        repos::projects_folder_on(&tx, project, head)?;
        if title.is_some() {
            let mut node = self.node_on(&tx, head)?;
            node.content.title = title;
            node.content.title_by = Some(Author::Owner);
            save_node_on(&tx, &node)?;
        }
        tx.commit()?;
        Ok(Opened::New(head))
    }
}

fn known_on(db: &Connection, session: &str) -> DbResult<Option<Opened>> {
    if let Some(head) = window_of_session(db, session)? {
        return Ok(Some(Opened::Known(head)));
    }
    let is_known: bool = db.query_row(IS_KNOWN, [session], |r| r.get(0))?;
    Ok(is_known.then_some(Opened::Hidden))
}
