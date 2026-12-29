use super::nodes::restore_on;
use super::path::newest_reply_in_chat;
use super::plans::plan_at;
use super::views::{progress_cards, unlisted_plan};
use super::{DbResult, chat_of};
use clerse_protocol::NodeId;
use rusqlite::{Connection, Transaction};
use std::collections::BTreeSet;

pub(super) const ROOT_BRANCHES: &str = "root_branches(id, made_at, deleted_at) AS MATERIALIZED (
    SELECT id, content_json ->> '$.branch_of', deleted_at FROM nodes
    WHERE parent_id IS NULL AND resend_of IS NULL AND content_json ->> '$.branch_head'
      AND content_json ->> '$.detached_from' IS NULL)";

fn marked(tx: &Connection, key: &str) -> DbResult<BTreeSet<NodeId>> {
    tx.prepare_cached(
        "SELECT CAST(substr(scope, length('node:') + 1) AS INTEGER) FROM settings
         WHERE key = ?1 AND scope LIKE 'node:%'",
    )?
    .query_map([key], |r| r.get(0))?
    .collect()
}

pub(super) fn forget_plans_no_card_shows(tx: &mut Transaction) -> DbResult<bool> {
    let erased_plans = marked(tx, "erased_plan")?;
    if erased_plans.is_empty() {
        return Ok(false);
    }
    let shown = plans_on_cards(tx, &erased_plans)?;
    let mut forgot = false;
    for plan in erased_plans.difference(&shown) {
        tx.execute("DELETE FROM plans WHERE node_id = ?1", [plan])?;
        let mark = "DELETE FROM settings WHERE scope = 'node:' || ?1 AND key = 'erased_plan'";
        tx.execute(mark, [plan])?;
        forgot = true;
    }
    Ok(forgot)
}

fn plans_on_cards(
    tx: &mut Transaction,
    erased_plans: &BTreeSet<NodeId>,
) -> DbResult<BTreeSet<NodeId>> {
    let mut projects = BTreeSet::new();
    for plan in erased_plans {
        let project = "SELECT project_id FROM nodes WHERE id = ?1";
        projects.insert(tx.query_row(project, [plan], |r| r.get(0))?);
    }
    let mut cards = vec![];
    for project in projects {
        cards.extend(progress_cards(tx, project)?);
    }
    let erased_chats = marked(tx, "erased")?;
    let mut shown = BTreeSet::new();
    for card in cards {
        shown.extend(unlisted_plan(tx, &card)?.map(|(owner, ..)| owner));
        let Some(made_at) = card.made_at.filter(|_| card.pinned_to.is_none()) else {
            continue;
        };
        let head = chat_of(tx, made_at)?;
        if erased_chats.contains(&head) {
            continue;
        }
        if let Some((from_above, ..)) = plan_at(tx, head, None)?
            && erased_plans.contains(&from_above)
            && card_needs_plan(tx, made_at, head, from_above)?
        {
            shown.insert(from_above);
        }
    }
    Ok(shown)
}

pub(super) struct Message {
    pub(super) id: NodeId,
    undos_that_show_it: Vec<NodeId>,
}

pub(super) fn messages_of_chat_sql() -> String {
    format!(
        "WITH RECURSIVE {ROOT_BRANCHES},
         chat(id, undos) AS (
             SELECT id, IIF(deleted_at IS NOT NULL, id || '/', '') FROM nodes WHERE id = ?1
             UNION SELECT n.id, chat.undos || IIF(n.deleted_at IS NOT NULL, n.id || '/', '')
             FROM chat JOIN nodes n ON n.parent_id = chat.id
             UNION SELECT n.id, chat.undos
             FROM chat JOIN nodes n ON COALESCE(n.resend_of, n.id) = +chat.id
                                          AND n.id <> chat.id AND +n.parent_id IS NULL
             UNION SELECT b.id, chat.undos || IIF(b.deleted_at IS NOT NULL, b.id || '/', '')
             FROM chat JOIN root_branches b ON b.made_at = chat.id)
         SELECT id, undos FROM chat"
    )
}

pub(super) fn messages_of_chat(tx: &Connection, head: NodeId) -> DbResult<Vec<Message>> {
    let mut stmt = tx.prepare_cached(&messages_of_chat_sql())?;
    stmt.query_map([head], |r| {
        let undos = r.get_ref(1)?.as_str()?.split_terminator('/');
        Ok(Message {
            id: r.get(0)?,
            undos_that_show_it: undos.map(|id| id.parse().expect("an id")).collect(),
        })
    })?
    .collect()
}

fn card_needs_plan(
    tx: &mut Transaction,
    card: NodeId,
    head: NodeId,
    plan: NodeId,
) -> DbResult<bool> {
    let chat = messages_of_chat(tx, head)?;
    let Some(card_at) = chat.iter().find(|m| m.id == card) else {
        return Ok(false);
    };
    let undos: BTreeSet<_> = chat.iter().map(|m| &m.undos_that_show_it).collect();
    for undone in undos {
        let after_undo = tx.savepoint()?;
        for &id in card_at.undos_that_show_it.iter().chain(undone) {
            restore_on(&after_undo, id)?;
        }
        let newest = newest_reply_in_chat(&after_undo, card)?;
        let shown = plan_at(&after_undo, newest, None)?;
        after_undo.finish()?;
        if shown.is_some_and(|(owner, ..)| owner == plan) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn empty_log(db: &Connection) -> DbResult<()> {
    let busy: bool = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    if !busy {
        return Ok(());
    }
    Err(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
        Some(
            "the chat is erased, but its words are still in the database's log file: another \
             program is reading the database. Erase the chat again."
                .into(),
        ),
    ))
}
