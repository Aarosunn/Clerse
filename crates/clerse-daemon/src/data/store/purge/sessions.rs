use super::{Chats, messages_sql, unanswered_branches_of};
use crate::data::store::clear::window_epoch;
use crate::data::store::projects::{PROJECT_COLS, project_from_row};
use crate::data::store::repos::{asked_with, works_in};
use crate::data::store::{DbResult, Store};
use clerse_protocol::{AccountId, NodeId, ProjectId};
use rusqlite::types::Type;
use rusqlite::{Connection, Row, params};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const WAITING: Chats = Chats {
    heads: "id IN (SELECT chat_id FROM wipes WHERE NOT EXISTS (
        SELECT 1 FROM settings WHERE scope = 'node:' || chat_id AND key = 'erased'))",
    wiped_apart: "SELECT NULL WHERE FALSE",
};

const ERASED: Chats = Chats {
    heads: "id IN erased_chats",
    wiped_apart: "SELECT chat_id FROM wipes WHERE chat_id NOT IN erased_chats",
};

const OF_REPLIES: &str = "SELECT n.account_id, n.claude_session_id, n.project_id, min(n.id)
    FROM nodes n JOIN accounts a ON a.id = n.account_id
    WHERE n.id IN purge AND n.claude_session_id IS NOT NULL AND a.driver = 'claude'
    GROUP BY n.account_id, n.claude_session_id";

const OF_SIDE_QUESTIONS: &str =
    "SELECT s.account_id, s.claude_session_id, s.project_id, s.content_json -> '$.repos'
    FROM asides s JOIN accounts a ON a.id = s.account_id
    WHERE s.node_id IN purge AND s.claude_session_id IS NOT NULL AND a.driver = 'claude'";

const OF_OTHER_CLIS: &str = "SELECT count(*) FROM (
        SELECT account_id, claude_session_id AS session FROM nodes WHERE id IN purge
        UNION SELECT account_id, claude_session_id FROM asides WHERE node_id IN purge) s
    JOIN accounts a ON a.id = s.account_id
    WHERE s.session IS NOT NULL AND a.driver <> 'claude'";

const KEEP_THE_LATER: &str = "ON CONFLICT (account_id, session_id) DO UPDATE
    SET config_dir = excluded.config_dir, cwd = excluded.cwd, wiped_at = excluded.wiped_at,
        given_up = 0
    WHERE excluded.wiped_at > wiped_sessions.wiped_at";

struct Session {
    account: AccountId,
    id: String,
    project: ProjectId,
    repos: Option<Vec<String>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct SessionsOfTheChat {
    pub listed: Vec<ListedSession>,
    pub needed: u32,
    pub of_other_clis: u32,
}

pub(super) fn list_sessions(tx: &Connection, wiped_at: i64) -> DbResult<SessionsOfTheChat> {
    let needed = named_by_others(tx)?;
    let of_other_clis = tx.query_row(OF_OTHER_CLIS, [], |r| r.get(0))?;
    let (mut listed, mut kept) = (BTreeMap::new(), BTreeSet::new());
    for session in sessions_of_the_chat(tx)? {
        let key = (session.account, session.id.clone());
        if needed.contains(&session.id) {
            kept.insert(key);
            continue;
        }
        move_replaced(tx, &session, wiped_at)?;
        listed.insert(key, list(tx, &session, wiped_at)?);
    }
    Ok(SessionsOfTheChat {
        listed: listed.into_values().collect(),
        needed: kept.len() as u32,
        of_other_clis,
    })
}

fn sessions_of_the_chat(tx: &Connection) -> DbResult<Vec<Session>> {
    let mut replies = tx.prepare(OF_REPLIES)?;
    let replies = replies.query_map([], |r| {
        Ok(Session {
            account: r.get(0)?,
            id: r.get(1)?,
            project: r.get(2)?,
            repos: asked_with(tx, r.get(3)?)?,
        })
    })?;
    let mut asides = tx.prepare(OF_SIDE_QUESTIONS)?;
    let asides = asides.query_map([], |r| {
        let repos: Option<String> = r.get(3)?;
        let repos = repos.map(|repos| serde_json::from_str(&repos)).transpose();
        let bad = |e| rusqlite::Error::FromSqlConversionFailure(3, Type::Text, Box::new(e));
        Ok(Session {
            account: r.get(0)?,
            id: r.get(1)?,
            project: r.get(2)?,
            repos: repos.map_err(bad)?,
        })
    })?;
    replies.chain(asides).collect()
}

fn named_by_others(tx: &Connection) -> DbResult<HashSet<String>> {
    let others = format!(
        "{} SELECT claude_session_id FROM nodes
             WHERE claude_session_id IS NOT NULL AND id NOT IN purge AND id NOT IN sub
         UNION SELECT claude_session_id FROM asides
             WHERE claude_session_id IS NOT NULL AND (node_id IS NULL OR node_id NOT IN purge)",
        messages_sql(ERASED)
    );
    tx.prepare(&others)?.query_map([], |r| r.get(0))?.collect()
}

fn move_replaced(tx: &Connection, session: &Session, wiped_at: i64) -> DbResult<()> {
    let list = format!(
        "INSERT INTO wiped_sessions (account_id, config_dir, session_id, cwd, wiped_at)
         SELECT account_id, config_dir, session_id, cwd, ?3 FROM replaced_sessions
         WHERE account_id = ?1 AND session_id = ?2 {KEEP_THE_LATER}"
    );
    tx.execute(&list, params![session.account, session.id, wiped_at])?;
    tx.execute(
        "DELETE FROM replaced_sessions WHERE account_id = ?1 AND session_id = ?2",
        params![session.account, session.id],
    )?;
    Ok(())
}

fn list(tx: &Connection, session: &Session, wiped_at: i64) -> DbResult<ListedSession> {
    let project = format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1");
    let project = tx.query_row(&project, [session.project], project_from_row)?;
    let cwd = works_in(&project, session.repos.as_deref());
    let list = format!(
        "INSERT INTO wiped_sessions (account_id, config_dir, session_id, cwd, wiped_at)
         SELECT id, config_dir, ?2, ?3, ?4 FROM accounts WHERE id = ?1 {KEEP_THE_LATER}"
    );
    tx.execute(
        &list,
        params![
            session.account,
            session.id,
            cwd.display().to_string(),
            wiped_at
        ],
    )?;
    let listed = format!("{LISTED} WHERE account_id = ?1 AND session_id = ?2");
    tx.query_row(&listed, params![session.account, session.id], from_row)
}

pub(in crate::data::store) fn sessions_of_waiting_wipes(
    db: &Connection,
) -> DbResult<HashSet<String>> {
    let sessions = format!(
        "{} SELECT claude_session_id FROM nodes
             WHERE claude_session_id IS NOT NULL AND id IN sub
         UNION SELECT claude_session_id FROM asides
             WHERE claude_session_id IS NOT NULL AND node_id IN sub",
        messages_sql(WAITING)
    );
    db.prepare(&sessions)?
        .query_map([], |r| r.get(0))?
        .collect()
}

pub(in crate::data::store) fn sessions_of_unanswered_branches(
    db: &Connection,
) -> DbResult<HashSet<String>> {
    let start_from = format!(
        "{}, {}
         SELECT branch.id, message.session_epoch, message.claude_session_id
         FROM unanswered branch JOIN nodes message ON message.id = branch.made_from
         WHERE message.claude_session_id IS NOT NULL
           AND (branch.deleted_at IS NULL OR branch.id IN (SELECT chat_id FROM wipes))",
        messages_sql(ERASED),
        unanswered_branches_of("sub")
    );
    let mut start_from = db.prepare(&start_from)?;
    let mut rows = start_from.query([])?;
    let mut sessions = HashSet::new();
    while let Some(r) = rows.next()? {
        let (branch, epoch): (NodeId, u32) = (r.get(0)?, r.get(1)?);
        if window_epoch(db, branch)? == epoch {
            sessions.insert(r.get(2)?);
        }
    }
    Ok(sessions)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListedSession {
    pub account: AccountId,
    pub config_dir: Option<String>,
    pub session_id: String,
    pub cwd: String,
    pub wiped_at: i64,
}

const LISTED: &str = "SELECT account_id, config_dir, session_id, cwd, wiped_at FROM wiped_sessions";

fn from_row(r: &Row) -> DbResult<ListedSession> {
    Ok(ListedSession {
        account: r.get(0)?,
        config_dir: r.get(1)?,
        session_id: r.get(2)?,
        cwd: r.get(3)?,
        wiped_at: r.get(4)?,
    })
}

impl Store {
    pub(crate) fn sessions_to_trash(&self) -> DbResult<Vec<ListedSession>> {
        let listed =
            format!("{LISTED} WHERE NOT given_up ORDER BY wiped_at, account_id, session_id");
        let db = self.db();
        db.prepare(&listed)?.query_map([], from_row)?.collect()
    }

    pub(crate) fn give_up_session(&self, session: &ListedSession) -> DbResult<()> {
        self.db().execute(
            "UPDATE wiped_sessions SET given_up = 1
             WHERE account_id = ?1 AND session_id = ?2 AND wiped_at = ?3",
            params![session.account, session.session_id, session.wiped_at],
        )?;
        Ok(())
    }

    pub(crate) fn unlist_session(&self, session: &ListedSession) -> DbResult<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let gone = tx.execute(
            "DELETE FROM wiped_sessions
             WHERE account_id = ?1 AND session_id = ?2 AND wiped_at = ?3",
            params![session.account, session.session_id, session.wiped_at],
        )?;
        if gone > 0 {
            let forget = format!(
                "{} UPDATE nodes SET claude_session_id = NULL, last_message_uuid = NULL
                 WHERE account_id = ?1 AND claude_session_id = ?2 AND id IN sub",
                messages_sql(ERASED)
            );
            tx.execute(&forget, params![session.account, session.session_id])?;
        }
        tx.commit()
    }
}
