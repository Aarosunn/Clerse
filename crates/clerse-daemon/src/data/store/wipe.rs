use super::clear::{
    note_plan_at_first_wipe, refile_started_on, window_epoch, window_head, window_ids,
    window_line_ids,
};
use super::nodes::{hide_on, made_at_on, restore_on};
use super::plans::plan_shown_in;
use super::views::{bind_to_plan, cards_showing, cards_without_steps, count_new_items};
use super::{
    DbResult, Store, account_of, agent_of, chat_of, done_on, insert_node_on, is_hidden_db, to_json,
};
use clerse_protocol::{NodeContent, NodeId, NodeStatus, ProjectId, Role, ViewId, WipeId};
use rusqlite::{Connection, OptionalExtension, Params, params};
use std::collections::{BTreeSet, HashSet};
use std::fmt;

mod with_window;
pub(crate) use with_window::{CANVAS_LAYOUT, MAX_SECTIONS};
pub(super) use with_window::{WIPED_WITH_WINDOW, forget_place, leaves_on, waits_without_window};
use with_window::{close_on, layouts, needs_an_heir, reopen_on, set_layout_on};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Leaves {
    Heir,
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wipe {
    pub id: WipeId,
    pub chat: NodeId,
    pub heir: NodeId,
    pub leaves: Leaves,
    pub wiped_at: i64,
}

impl Wipe {
    pub(crate) fn in_the_window(&self) -> NodeId {
        match self.leaves {
            Leaves::Heir => self.heir,
            Leaves::Nothing => self.chat,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Moved {
    pub wipe: Wipe,
    pub layouts: Vec<ProjectId>,
    pub cards: BTreeSet<ViewId>,
    pub new_items: Vec<ViewId>,
    pub inboxes: Vec<NodeId>,
}

pub(super) struct Hidden {
    pub moved: Moved,
    pub rewritten_cards: Vec<ViewId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Used {
    Erased,
    WipedAgain,
    Message,
    WaitingMessage,
    Schedule,
    Cleared,
    Title,
    Description,
    SavedPrompt,
    Card,
    SideQuestion,
    InADeletedChat,
}

impl fmt::Display for Used {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let because = match self {
            Used::Erased => "it was erased for good",
            Used::WipedAgain => "the new chat in its window was wiped too",
            Used::Message => "the new chat in its window has a message",
            Used::WaitingMessage => "a message waits in the new chat in its window",
            Used::Schedule => "the new chat in its window has a message with a time",
            Used::Cleared => "the new chat in its window was cleared",
            Used::Title => "the new chat in its window has a title",
            Used::Description => "the new chat in its window has a description",
            Used::SavedPrompt => "the new chat in its window has a saved prompt",
            Used::Card => "the new chat in its window has a card of its own",
            Used::SideQuestion => "a side question was asked in the new chat in its window",
            Used::InADeletedChat => "the chat above it is deleted",
        };
        write!(f, "The wiped chat cannot come back: {because}.")
    }
}

const USES: [(Used, &str); 10] = [
    (Used::WipedAgain, "SELECT 1 FROM wipes WHERE chat_id = ?1"),
    (
        Used::Message,
        "SELECT 1 FROM nodes WHERE id = ?1 AND status <> 'draft'",
    ),
    (
        Used::WaitingMessage,
        "SELECT 1 FROM messages WHERE window_head = ?1 AND state = 'waiting'",
    ),
    (
        Used::Schedule,
        "SELECT 1 FROM schedules WHERE window_head = ?1",
    ),
    (
        Used::Cleared,
        "SELECT 1 FROM window_epochs WHERE window_head = ?1",
    ),
    (
        Used::Title,
        "SELECT 1 FROM nodes WHERE id = ?1 AND content_json ->> '$.title' IS NOT NULL",
    ),
    (
        Used::Description,
        "SELECT 1 FROM nodes WHERE id = ?1 AND content_json ->> '$.description' IS NOT NULL",
    ),
    (
        Used::SavedPrompt,
        "SELECT 1 FROM saved_prompts WHERE window_head = ?1",
    ),
    (
        Used::Card,
        "SELECT 1 FROM views WHERE node_id = ?1 AND id NOT IN (
             SELECT c.view_id FROM wipe_cards c JOIN wipes w ON w.id = c.wipe_id
             WHERE w.heir_id = ?1 AND c.node_id IS NOT NULL)",
    ),
    (
        Used::SideQuestion,
        "SELECT 1 FROM asides WHERE node_id = ?1",
    ),
];

const KEEP_BRANCH: &str = "INSERT INTO wipe_branches
    (wipe_id, branch_id, parent_id, made_from, detached_from, docked, off_canvas, on_a_canvas)
    SELECT ?1, id, parent_id, made_from, content_json ->> '$.detached_from',
           coalesce(content_json ->> '$.docked', 0), coalesce(content_json ->> '$.off_canvas', 0),
           EXISTS (SELECT 1 FROM canvas_chats WHERE chat_id = nodes.id)
    FROM nodes WHERE id = ?2";

const HANG_UNDER: &str = "UPDATE nodes SET parent_id = ?2 WHERE COALESCE(resend_of, id) = ?1";

const REJOIN: &str = "UPDATE nodes SET (made_from, content_json) = (
        SELECT b.made_from, json_patch(nodes.content_json, json_object(
            'detached_from', b.detached_from,
            'docked', json(iif(b.docked AND nodes.content_json ->> '$.off_canvas', 'true', NULL)),
            'off_canvas', json(iif(b.off_canvas, 'true', NULL))))
        FROM wipe_branches b WHERE b.wipe_id = ?1 AND b.branch_id = ?2)
    WHERE id = ?2";

const TAKE_WINDOW: [&str; 7] = [
    "UPDATE nodes SET parent_id = (SELECT parent_id FROM nodes WHERE id = ?1)
     WHERE COALESCE(resend_of, id) = ?2",
    "UPDATE nodes SET (made_from, content_json) = (
         SELECT f.made_from, json_patch(nodes.content_json, json_object(
             'branch_head', f.content_json -> '$.branch_head',
             'branch_of', f.content_json -> '$.branch_of',
             'docked', f.content_json -> '$.docked',
             'detached_from', f.content_json -> '$.detached_from',
             'off_canvas', f.content_json -> '$.off_canvas',
             'state', f.content_json -> '$.state',
             'collection', f.content_json -> '$.collection'))
         FROM nodes f WHERE f.id = ?1)
     WHERE id = ?2",
    "UPDATE nodes SET content_json = json_set(content_json, '$.detached_from', ?2)
     WHERE parent_id IS NULL AND content_json ->> '$.detached_from' = ?1",
    "UPDATE canvas_chats SET chat_id = ?2 WHERE chat_id = ?1",
    "UPDATE chat_repos SET chat_id = ?2 WHERE chat_id = ?1",
    "INSERT INTO inboxes (window_head, receives)
     SELECT ?2, receives FROM inboxes WHERE window_head = ?1
     ON CONFLICT (window_head) DO UPDATE SET receives = excluded.receives",
    "UPDATE wipe_branches SET branch_id = ?2 WHERE branch_id = ?1",
];

const COPY_SETTINGS: [&str; 3] = [
    "INSERT INTO settings (scope, key, value_json)
     SELECT 'window:' || ?2, key, value_json FROM settings WHERE scope = 'window:' || ?1",
    "INSERT OR IGNORE INTO settings (scope, key, value_json)
     SELECT 'window:' || ?2, 'permission_mode', '\"auto\"'
     FROM nodes WHERE id = ?1 AND parent_id IS NOT NULL",
    "INSERT OR IGNORE INTO settings (scope, key, value_json)
     SELECT 'window:' || ?2, 'bypass_cli', json_quote(a.driver)
     FROM nodes n JOIN accounts a ON a.id = n.account_id
     WHERE n.id = ?1 AND EXISTS (SELECT 1 FROM settings WHERE scope = 'window:' || ?1
                                   AND key = 'permission_mode' AND value_json = '\"bypass\"')",
];

const KEEP_CARDS: &str = "INSERT INTO wipe_cards (wipe_id, view_id, node_id, linked_id)
     SELECT w.id, v.id, iif(v.node_id IN (SELECT value FROM json_each(?2)), v.node_id, NULL),
            iif(v.linked_id IN (SELECT value FROM json_each(?2)), v.linked_id, NULL)
     FROM wipes w JOIN views v ON v.node_id IN (SELECT value FROM json_each(?2))
                               OR v.linked_id IN (SELECT value FROM json_each(?2))
     WHERE w.heir_id = ?1";

const TAKE_CARDS: [&str; 2] = [
    "UPDATE views SET node_id = ?1 WHERE node_id IN (SELECT value FROM json_each(?2))
     RETURNING id",
    "UPDATE views SET linked_id = ?1 WHERE linked_id IN (SELECT value FROM json_each(?2))
     RETURNING id",
];

const NOTE_PLAN: &str = "UPDATE wipe_cards SET pinned_to = ?2
     WHERE wipe_id = ?1 AND node_id IS NOT NULL AND view_id IN (
         SELECT id FROM views WHERE item_json ->> '$.kind' = 'progress'
                                AND item_json ->> '$.node_id' IS NULL)";

const PIN_PROGRESS: &str = "UPDATE views SET item_json = json_set(item_json, '$.node_id', ?2)
    WHERE id IN (SELECT view_id FROM wipe_cards WHERE wipe_id = ?1 AND pinned_to = ?2)
    RETURNING id";

const BIND_LOOSE: &str = "INSERT INTO wipe_cards (wipe_id, view_id, pinned_to) VALUES (?1, ?2, ?3)
    ON CONFLICT (wipe_id, view_id) DO UPDATE SET pinned_to = excluded.pinned_to";

const BOUND_CARDS: &str = "SELECT v.id, v.node_id, EXISTS (
        SELECT 1 FROM wipe_cards o
        WHERE o.view_id = v.id AND o.wipe_id <> c.wipe_id AND o.pinned_to = c.pinned_to)
    FROM wipe_cards c JOIN views v ON v.id = c.view_id
    WHERE c.wipe_id = ?1 AND v.item_json ->> '$.node_id' = c.pinned_to";

const RETURN_CARDS: [&str; 2] = [
    "UPDATE views SET node_id = c.node_id FROM wipe_cards c JOIN wipes w ON w.id = c.wipe_id
     WHERE w.heir_id = ?1 AND c.view_id = views.id AND views.node_id = ?1
     RETURNING id",
    "UPDATE views SET linked_id = c.linked_id FROM wipe_cards c JOIN wipes w ON w.id = c.wipe_id
     WHERE w.heir_id = ?1 AND c.view_id = views.id AND views.linked_id = ?1
       AND c.linked_id IS NOT NULL
     RETURNING id",
];

const CUT_FROM: &str = "SELECT id FROM nodes
    WHERE parent_id IS NULL AND resend_of IS NULL AND deleted_seq IS NULL
      AND content_json ->> '$.detached_from' = ?1";

const LINK_TO_THE_CHAT: &str = "UPDATE views SET linked_id = ?2 WHERE linked_id = ?1 RETURNING id";

impl Moved {
    pub(super) fn done_on(&self, db: &Connection) -> DbResult<()> {
        done_on(db, &["chat.wipe"], &[self.wipe.id, self.wipe.heir])
    }
}

impl Store {
    pub(crate) fn wipe(&self, node: NodeId, at: i64) -> DbResult<Option<Moved>> {
        self.wipe_and_leave(Leaves::Heir, node, at)
    }

    pub(crate) fn wipe_with_window(&self, node: NodeId, at: i64) -> DbResult<Option<Moved>> {
        self.wipe_and_leave(Leaves::Nothing, node, at)
    }

    fn wipe_and_leave(&self, asked: Leaves, node: NodeId, at: i64) -> DbResult<Option<Moved>> {
        let mut written = self.view_changes();
        let mut db = self.db();
        self.save_late(&db);
        let tx = db.transaction()?;
        let Some(hidden) = self.wipe_in(&tx, asked, node, at)? else {
            return Ok(None);
        };
        hidden.moved.done_on(&tx)?;
        tx.commit()?;
        count_new_items(&mut written, &hidden.rewritten_cards);
        Ok(Some(hidden.moved))
    }

    pub(super) fn wipe_in(
        &self,
        tx: &Connection,
        asked: Leaves,
        node: NodeId,
        at: i64,
    ) -> DbResult<Option<Hidden>> {
        let Some(chat) = window_head(tx, node)? else {
            return Ok(None);
        };
        if agent_of(tx, chat)?.is_some() || is_hidden_db(tx, node)? {
            return Ok(None);
        }
        let window = window_ids(tx, chat)?;
        let branches = branches_of(tx, &window)?;
        let leaves = match asked {
            Leaves::Nothing if !needs_an_heir(tx, chat, &window, &branches)? => Leaves::Nothing,
            _ => Leaves::Heir,
        };
        let heir = insert_heir(tx, chat)?;
        tx.execute(
            "INSERT INTO wipes (chat_id, heir_id, wiped_at) VALUES (?1, ?2, ?3)",
            params![chat, heir, at],
        )?;
        let id = tx.last_insert_rowid();
        let wipe = Wipe {
            id,
            chat,
            heir,
            leaves,
            wiped_at: at,
        };
        if leaves == Leaves::Nothing {
            return Ok(Some(Hidden {
                moved: close_on(tx, wipe)?,
                rewritten_cards: vec![],
            }));
        }
        let plan = plan_shown_in(tx, chat)?;
        for &branch in &branches {
            tx.execute(KEEP_BRANCH, [id, branch])?;
            self.detach_on(tx, branch, heir)?;
        }
        let mut cards = BTreeSet::from_iter(cards_showing(tx, &window)?);
        tx.execute(KEEP_CARDS, params![heir, to_json(&window)])?;
        for sql in TAKE_CARDS {
            cards.extend(changed_cards(tx, sql, params![heir, to_json(&window)])?);
        }
        for sql in COPY_SETTINGS {
            tx.execute(sql, [chat, heir])?;
        }
        let layouts = take_window(tx, chat, heir)?;
        hide_on(tx, chat, at)?;
        let mut bound = vec![];
        if let Some(plan) = plan {
            if plan_shown_in(tx, heir)? != Some(plan) {
                tx.execute(NOTE_PLAN, [id, plan])?;
                bound = changed_cards(tx, PIN_PROGRESS, [id, plan])?;
            }
            for branch in branches {
                for card in cards_without_steps(tx, branch)? {
                    tx.execute(BIND_LOOSE, [id, card, plan])?;
                    note_plan_at_first_wipe(tx, card, plan)?;
                    bind_to_plan(tx, card, plan)?;
                    bound.push(card);
                }
            }
        }
        cards.extend(&bound);
        Ok(Some(Hidden {
            moved: Moved {
                wipe,
                layouts,
                cards,
                new_items: bound.clone(),
                inboxes: vec![],
            },
            rewritten_cards: bound,
        }))
    }

    pub(crate) fn unwipe(&self, id: WipeId) -> DbResult<Option<Result<Moved, Used>>> {
        let mut written = self.view_changes();
        let mut db = self.db();
        self.save_late(&db);
        let tx = db.transaction()?;
        let Some(wipe) = wipe_on(&tx, id)? else {
            return Ok(None);
        };
        let Wipe { chat, heir, .. } = wipe;
        if is_erased(&tx, chat)? {
            return Ok(Some(Err(Used::Erased)));
        }
        if let Some(used) = self.used_on(&tx, &wipe)? {
            return Ok(Some(Err(used)));
        }
        if wipe.leaves == Leaves::Nothing {
            let moved = reopen_on(&tx, wipe)?;
            done_on(&tx, &["chat.unwipe"], &[])?;
            tx.commit()?;
            return Ok(Some(Ok(moved)));
        }
        let mut started_in = vec![chat_of(&tx, chat)?];
        let branches: Vec<(NodeId, Option<NodeId>)> = tx
            .prepare("SELECT branch_id, parent_id FROM wipe_branches WHERE wipe_id = ?1")?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<DbResult<_>>()?;
        for (branch, parent) in branches {
            tx.execute(HANG_UNDER, params![branch, parent])?;
            tx.execute(REJOIN, [id, branch])?;
            tx.execute("DELETE FROM chat_repos WHERE chat_id = ?1", [branch])?;
            tx.execute(
                "DELETE FROM canvas_chats WHERE chat_id = ?2 AND NOT (
                     SELECT on_a_canvas FROM wipe_branches WHERE wipe_id = ?1 AND branch_id = ?2)",
                [id, branch],
            )?;
            started_in.push(branch);
        }
        let mut cards = BTreeSet::new();
        for sql in RETURN_CARDS {
            cards.extend(changed_cards(&tx, sql, [heir])?);
        }
        cards.extend(changed_cards(&tx, LINK_TO_THE_CHAT, [heir, chat])?);
        let layouts = take_window(&tx, heir, chat)?;
        restore_on(&tx, chat)?;
        for before in started_in {
            refile_started_on(&tx, before)?;
        }
        let unbound = unbind_cards(&tx, id)?;
        remove_heir(&tx, heir)?;
        cards.extend(cards_showing(&tx, &window_ids(&tx, chat)?)?);
        done_on(&tx, &["chat.unwipe"], &[])?;
        tx.commit()?;
        count_new_items(&mut written, &unbound);
        cards.extend(&unbound);
        Ok(Some(Ok(Moved {
            wipe,
            layouts,
            cards,
            new_items: unbound,
            inboxes: vec![],
        })))
    }

    pub(crate) fn wipe_of(&self, id: WipeId) -> DbResult<Option<Wipe>> {
        wipe_on(&self.db(), id)
    }

    pub(crate) fn wipes(&self) -> DbResult<Vec<Wipe>> {
        let db = self.db();
        let ids: Vec<WipeId> = db
            .prepare("SELECT id FROM wipes ORDER BY id")?
            .query_map([], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        let mut waiting = vec![];
        for id in ids {
            if let Some(wipe) = wipe_on(&db, id)?
                && !is_erased(&db, wipe.chat)?
            {
                waiting.push(wipe);
            }
        }
        Ok(waiting)
    }

    pub(crate) fn chats_around(&self, head: NodeId) -> DbResult<BTreeSet<NodeId>> {
        let db = self.db();
        let mut chats: BTreeSet<NodeId> = db
            .prepare_cached(CUT_FROM)?
            .query_map([head], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        chats.insert(chat_of(&db, head)?);
        Ok(chats)
    }

    pub(crate) fn window_whose_cli_runs(&self, node: NodeId) -> DbResult<Option<NodeId>> {
        let mut at = node;
        loop {
            let agent = agent_of(&self.db(), at)?;
            let Some(agent) = agent else {
                return self.window_head(at);
            };
            let in_its_cli = self.agent(agent)?.filter(|a| a.account_id.is_none());
            let Some(agent) = in_its_cli else {
                return Ok(None);
            };
            at = agent.parent_node_id;
        }
    }

    fn used_on(&self, db: &Connection, wipe: &Wipe) -> DbResult<Option<Used>> {
        if wipe.leaves == Leaves::Heir {
            for (used, sql) in USES {
                let is_used = format!("SELECT EXISTS ({sql})");
                if db.query_row(&is_used, [wipe.heir], |r| r.get(0))? {
                    return Ok(Some(used));
                }
            }
        }
        let above = self.node_on(db, wipe.in_the_window())?.toward_chat();
        let in_a_deleted_chat = above.map_or(Ok(false), |above| is_hidden_db(db, above))?;
        Ok(in_a_deleted_chat.then_some(Used::InADeletedChat))
    }
}

pub(super) fn branches_of(db: &Connection, window: &[NodeId]) -> DbResult<Vec<NodeId>> {
    let inside: HashSet<NodeId> = window.iter().copied().collect();
    let mut branches = vec![];
    for id in made_at_on(db, window)? {
        if inside.contains(&id) {
            continue;
        }
        if !is_hidden_db(db, id)? || waits_without_window(db, id)? {
            branches.push(id);
        }
    }
    Ok(branches)
}

fn changed_cards(db: &Connection, sql: &str, params: impl Params) -> DbResult<Vec<ViewId>> {
    db.prepare(sql)?.query_map(params, |r| r.get(0))?.collect()
}

fn unbind_cards(db: &Connection, wipe: WipeId) -> DbResult<Vec<ViewId>> {
    let bound: Vec<(ViewId, Option<NodeId>, bool)> = db
        .prepare(BOUND_CARDS)?
        .query_map([wipe], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<DbResult<_>>()?;
    let mut unbound = vec![];
    for (card, owner, bound_by_another) in bound {
        if let Some(owner) = owner
            && bound_by_another
            && plan_shown_in(db, owner)?.is_none()
        {
            continue;
        }
        db.execute(
            "UPDATE views SET item_json = json_remove(item_json, '$.node_id') WHERE id = ?1",
            [card],
        )?;
        unbound.push(card);
    }
    Ok(unbound)
}

fn insert_heir(db: &Connection, chat: NodeId) -> DbResult<NodeId> {
    let line = window_line_ids(db, chat)?;
    let last = line.last().copied().unwrap_or(chat);
    let project = "SELECT project_id FROM nodes WHERE id = ?1";
    let content = NodeContent {
        session_epoch: window_epoch(db, chat)?.max(epoch_beside(db, chat)?) + 1,
        ..Default::default()
    };
    let heir = insert_node_on(
        db,
        Some(account_of(db, last)?),
        db.query_row(project, [chat], |r| r.get(0))?,
        None,
        Role::User,
        NodeStatus::Draft,
        content,
    )?;
    Ok(heir.id)
}

fn epoch_beside(db: &Connection, branch: NodeId) -> DbResult<u32> {
    let beside = "SELECT m.session_epoch FROM nodes b
        JOIN nodes m ON m.id = b.content_json ->> '$.branch_of' WHERE b.id = ?1";
    let epoch = db.query_row(beside, [branch], |r| r.get(0)).optional()?;
    Ok(epoch.unwrap_or(0))
}

fn take_window(db: &Connection, from: NodeId, to: NodeId) -> DbResult<Vec<ProjectId>> {
    for sql in TAKE_WINDOW {
        db.execute(sql, [from, to])?;
    }
    let mut changed = vec![];
    for (project, before) in layouts(db)? {
        let mut layout = before.clone();
        layout.swap(from, to);
        if layout != before {
            set_layout_on(db, project, &layout)?;
            changed.push(project);
        }
    }
    Ok(changed)
}

fn remove_heir(db: &Connection, heir: NodeId) -> DbResult<()> {
    db.execute("DELETE FROM settings WHERE scope = 'window:' || ?1", [heir])?;
    db.execute("DELETE FROM nodes WHERE id = ?1", [heir])?;
    Ok(())
}

pub(super) fn is_erased(db: &Connection, chat: NodeId) -> DbResult<bool> {
    let marked = "SELECT EXISTS (
        SELECT 1 FROM settings WHERE scope = 'node:' || ?1 AND key = 'erased')";
    db.query_row(marked, [chat], |r| r.get(0))
}

pub(super) fn wipe_on(db: &Connection, id: WipeId) -> DbResult<Option<Wipe>> {
    let wipe = db
        .prepare_cached("SELECT chat_id, heir_id, wiped_at FROM wipes WHERE id = ?1")?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((chat, heir, wiped_at)) = wipe else {
        return Ok(None);
    };
    let leaves = leaves_on(db, heir)?;
    Ok(Some(Wipe {
        id,
        chat,
        heir,
        leaves,
        wiped_at,
    }))
}

#[cfg(test)]
mod tests;
