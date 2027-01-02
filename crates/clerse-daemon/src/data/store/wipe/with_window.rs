use super::super::clear::window_ids;
use super::super::nodes::{hide_on, restore_on};
use super::super::settings::set_setting_on;
use super::super::views::cards_showing;
use super::super::{DbResult, Store, done_on, is_hidden_db, to_json};
use super::{CUT_FROM, Leaves, Moved, Wipe, is_erased, remove_heir};
use clerse_protocol::{CanvasLayout, Card, NodeId, ProjectId, TerminalId};
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;
use std::collections::HashSet;

pub(crate) const CANVAS_LAYOUT: &str = "canvas_layout";
pub(crate) const MAX_SECTIONS: usize = 4096;

const NO_WINDOW: &str = "no_window";

const LAYOUTS: &str = "SELECT p.id, s.value_json
    FROM projects p JOIN settings s ON s.scope = 'project:' || p.id
    WHERE s.key = 'canvas_layout' ORDER BY p.id";

pub(in crate::data::store) const WIPED_WITH_WINDOW: &str = "SELECT w.chat_id
    FROM wipes w JOIN settings s ON s.scope = 'window:' || w.heir_id AND s.key = 'no_window'";

const HAS_A_CARD: &str = "SELECT EXISTS (SELECT 1 FROM views
    WHERE node_id IN (SELECT value FROM json_each(?1))
       OR linked_id IN (SELECT value FROM json_each(?1)))";

const ONE_IS_OPEN: &str = "SELECT EXISTS (SELECT 1 FROM terminals
    WHERE closed_at IS NULL AND id IN (SELECT value FROM json_each(?1)))";

pub(in crate::data::store) fn leaves_on(db: &Connection, heir: NodeId) -> DbResult<Leaves> {
    let marked = "SELECT 1 FROM settings WHERE scope = 'window:' || ?1 AND key = ?2";
    let marked = db.prepare_cached(marked)?.exists((heir, NO_WINDOW))?;
    Ok(if marked {
        Leaves::Nothing
    } else {
        Leaves::Heir
    })
}

pub(in crate::data::store) fn waits_without_window(
    db: &Connection,
    chat: NodeId,
) -> DbResult<bool> {
    let is_wiped = format!("SELECT ?1 IN ({WIPED_WITH_WINDOW})");
    let is_wiped: bool = (db.prepare_cached(&is_wiped)?).query_row([chat], |r| r.get(0))?;
    Ok(is_wiped && !is_erased(db, chat)?)
}

pub(super) fn needs_an_heir(
    db: &Connection,
    chat: NodeId,
    window: &[NodeId],
    branches: &[NodeId],
) -> DbResult<bool> {
    for &branch in branches {
        if !is_hidden_db(db, branch)? {
            return Ok(true);
        }
    }
    if db.prepare_cached(CUT_FROM)?.exists([chat])? {
        return Ok(true);
    }
    let has_a_view: bool = db.query_row(HAS_A_CARD, [to_json(&window)], |r| r.get(0))?;
    Ok(has_a_view || has_an_open_terminal(db, chat)?)
}

fn has_an_open_terminal(db: &Connection, chat: NodeId) -> DbResult<bool> {
    let sections = layouts(db)?.into_iter().flat_map(|(_, l)| l.sections);
    let windows = sections.filter(|s| s.root == chat).flat_map(|s| s.windows);
    let terminal = |card| match card {
        Card::Terminal { terminal } => Some(terminal),
        Card::View(_) => None,
    };
    let terminals = windows.flat_map(|w| w.cards).filter_map(terminal);
    let terminals: Vec<TerminalId> = terminals.collect();
    db.query_row(ONE_IS_OPEN, [to_json(&terminals)], |r| r.get(0))
}

pub(super) fn close_on(db: &Connection, wipe: Wipe) -> DbResult<Moved> {
    let scope = format!("window:{}", wipe.heir);
    set_setting_on(db, &scope, NO_WINDOW, &json!(true))?;
    hide_on(db, wipe.heir, wipe.wiped_at)?;
    hide_on(db, wipe.chat, wipe.wiped_at)?;
    only_the_window(db, wipe)
}

pub(super) fn reopen_on(db: &Connection, wipe: Wipe) -> DbResult<Moved> {
    restore_on(db, wipe.chat)?;
    remove_heir(db, wipe.heir)?;
    only_the_window(db, wipe)
}

fn only_the_window(db: &Connection, wipe: Wipe) -> DbResult<Moved> {
    let shown_on = cards_showing(db, &window_ids(db, wipe.chat)?)?;
    let mut layouts = layouts(db)?;
    layouts.retain(|(_, layout)| without(layout, &[wipe.chat].into()) != *layout);
    Ok(Moved {
        layouts: layouts.into_iter().map(|(project, _)| project).collect(),
        cards: shown_on.into_iter().collect(),
        new_items: vec![],
        inboxes: vec![],
        wipe,
    })
}

fn wiped_with_window(db: &Connection) -> DbResult<HashSet<NodeId>> {
    db.prepare_cached(WIPED_WITH_WINDOW)?
        .query_map([], |r| r.get(0))?
        .collect()
}

fn without(layout: &CanvasLayout, chats: &HashSet<NodeId>) -> CanvasLayout {
    let mut left = layout.clone();
    left.sections.retain(|s| !chats.contains(&s.root));
    left.selected = left.selected.filter(|chat| !chats.contains(chat));
    left
}

pub(super) fn layouts(db: &Connection) -> DbResult<Vec<(ProjectId, CanvasLayout)>> {
    let stored: Vec<(ProjectId, String)> = db
        .prepare(LAYOUTS)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<DbResult<_>>()?;
    let read =
        |(project, layout): (_, String)| Some((project, serde_json::from_str(&layout).ok()?));
    Ok(stored.into_iter().filter_map(read).collect())
}

fn layout_on(db: &Connection, project: ProjectId) -> DbResult<Option<CanvasLayout>> {
    let stored = "SELECT value_json FROM settings WHERE scope = 'project:' || ?1 AND key = ?2";
    let stored: Option<String> = db
        .query_row(stored, (project, CANVAS_LAYOUT), |r| r.get(0))
        .optional()?;
    Ok(stored.and_then(|layout| serde_json::from_str(&layout).ok()))
}

pub(super) fn set_layout_on(
    db: &Connection,
    project: ProjectId,
    layout: &CanvasLayout,
) -> DbResult<()> {
    set_setting_on(
        db,
        &format!("project:{project}"),
        CANVAS_LAYOUT,
        &json!(layout),
    )
}

pub(in crate::data::store) fn forget_place(db: &Connection, chat: NodeId) -> DbResult<()> {
    db.execute("DELETE FROM canvas_chats WHERE chat_id = ?1", [chat])?;
    for (project, layout) in layouts(db)? {
        let left = without(&layout, &[chat].into());
        if left != layout {
            set_layout_on(db, project, &left)?;
        }
    }
    Ok(())
}

impl Store {
    pub(crate) fn waits_without_window(&self, chat: NodeId) -> DbResult<bool> {
        waits_without_window(&self.db(), chat)
    }

    pub(crate) fn canvas_layout(&self, project: ProjectId) -> DbResult<Option<CanvasLayout>> {
        let db = self.db();
        let gone = wiped_with_window(&db)?;
        let stored = layout_on(&db, project)?;
        Ok(stored.map(|layout| without(&layout, &gone)))
    }

    pub(crate) fn set_canvas_layout(
        &self,
        project: ProjectId,
        mut layout: CanvasLayout,
    ) -> DbResult<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let gone = wiped_with_window(&tx)?;
        if !gone.is_empty() {
            layout.sections.retain(|s| !gone.contains(&s.root));
            let stored = layout_on(&tx, project)?.unwrap_or_default();
            let waiting = stored.sections.into_iter();
            let waiting = waiting.filter(|s| gone.contains(&s.root));
            layout.sections.extend(waiting);
            layout.sections.truncate(MAX_SECTIONS);
            layout.one_place(&[]);
        }
        set_layout_on(&tx, project, &layout)?;
        done_on(&tx, &["canvas.set"], &[])?;
        tx.commit()
    }
}
