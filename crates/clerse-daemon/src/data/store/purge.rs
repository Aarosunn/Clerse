use super::asides::without_words;
use super::attempts::stand_on;
use super::clear::line_tip;
use super::nodes::restore_on;
use super::plans::plan_at;
use super::views::calls_shown;
use super::{DbResult, Store, chat_of, is_hidden_db, save_node_on, to_json};
use clerse_protocol::{AsideId, NodeContent, NodeId, ToolCall, ViewId};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::collections::{BTreeSet, HashMap};

const MARK_FORKED_OFF_HEADS: &str = r#"INSERT OR IGNORE INTO settings (scope, key, value_json)
    SELECT 'window:' || n.id, 'permission_mode', '"auto"'
    FROM nodes n
    WHERE n.parent_id IS NOT NULL
      AND n.role = 'user'
      AND n.resend_of IS NULL
      AND EXISTS (
          -- An older candidate sibling that still existed when `n` was made.
          SELECT 1 FROM nodes s
          WHERE s.parent_id = n.parent_id
            AND s.resend_of IS NULL
            AND NOT EXISTS (
                SELECT 1 FROM settings m
                WHERE m.scope = 'window:' || s.id AND m.key = 'permission_mode'
            )
            AND CASE WHEN s.deleted_seq IS NULL
                THEN (s.status = 'draft', s.id) < (n.status = 'draft', n.id)
                ELSE s.status != 'draft' AND s.id < n.id AND s.deleted_seq >= n.id END
      )"#;

const GATHER: &str = "
    CREATE TEMP TABLE IF NOT EXISTS purge(id INTEGER PRIMARY KEY);
    CREATE TEMP TABLE IF NOT EXISTS shown_plans(node_id INTEGER PRIMARY KEY);
    CREATE TEMP TABLE IF NOT EXISTS shown_calls(node_id INTEGER, tool_call_id TEXT);
    CREATE TEMP TABLE IF NOT EXISTS figures(id INTEGER PRIMARY KEY);
    CREATE TEMP VIEW IF NOT EXISTS erased_chats(id) AS
        SELECT CAST(substr(scope, length('node:') + 1) AS INTEGER) FROM settings
        WHERE key = 'erased';
    DELETE FROM purge;
    DELETE FROM shown_plans;
    DELETE FROM shown_calls;
    DELETE FROM figures;";

const ROOT_BRANCHES: &str = "root_branches(id, made_at, deleted_at, replaced) AS MATERIALIZED (
    SELECT id, content_json ->> '$.branch_of', deleted_at, replaced FROM nodes
    WHERE parent_id IS NULL AND resend_of IS NULL AND content_json ->> '$.branch_head'
      AND content_json ->> '$.detached_from' IS NULL)";

fn gather(tx: &Connection, from: &str, value: i64) -> DbResult<()> {
    tx.execute_batch(GATHER)?;
    tx.execute(
        &format!(
            "WITH RECURSIVE {ROOT_BRANCHES},
             sub(id) AS (
                 SELECT id FROM nodes WHERE {from}
                 UNION SELECT n.id FROM nodes n JOIN sub ON n.parent_id = sub.id
                 UNION SELECT n.id FROM nodes n JOIN sub ON COALESCE(n.resend_of, n.id) = sub.id
                 UNION SELECT b.id FROM root_branches b JOIN sub ON b.made_at = sub.id
                                        AND b.deleted_at IS NOT NULL
                 UNION SELECT n.id FROM sub JOIN agents a ON a.parent_node_id = sub.id
                                        JOIN nodes n ON n.agent_id = a.id)
             INSERT INTO purge SELECT id FROM sub"
        ),
        [value],
    )?;
    Ok(())
}

fn delete_beside_messages(tx: &Connection, prompts_deleted_before: Option<i64>) -> DbResult<()> {
    tx.execute_batch(
        "DELETE FROM plans WHERE node_id IN purge AND node_id NOT IN shown_plans;
         DELETE FROM tool_outputs WHERE node_id IN purge AND (node_id, tool_call_id) NOT IN (
             SELECT node_id, tool_call_id FROM shown_calls);
         DELETE FROM settings WHERE scope IN (
             SELECT 'window:' || id FROM purge
             UNION ALL
             SELECT 'chat:' || id FROM purge
             UNION ALL
             SELECT 'node:' || id FROM purge
         );
         DELETE FROM shells WHERE parent_node_id IN purge OR chat_id IN purge;",
    )?;
    tx.execute_batch(
        "DELETE FROM attachments WHERE id IN (
             SELECT s.attachment_id FROM message_attachments s
             JOIN messages m ON m.id = s.message_id WHERE m.window_head IN purge);
         DELETE FROM messages WHERE window_head IN purge;
         DELETE FROM inboxes WHERE window_head IN purge;",
    )?;
    tx.execute(
        "DELETE FROM attachments WHERE id IN (
             SELECT s.attachment_id FROM saved_prompt_attachments s
             JOIN saved_prompts p ON p.id = s.saved_prompt_id
             WHERE p.deleted_at < ?1 OR p.window_head IN purge)",
        [prompts_deleted_before],
    )?;
    tx.execute(
        "DELETE FROM saved_prompts WHERE deleted_at < ?1 OR window_head IN purge",
        [prompts_deleted_before],
    )?;
    Ok(())
}

fn delete_figures_asked_about(tx: &Connection, asides_deleted_before: Option<i64>) -> DbResult<()> {
    tx.execute(DELETE_FIGURES_ASKED_ABOUT, [asides_deleted_before])?;
    tx.execute(FORGET_FIGURES_ASKED_ABOUT, [])?;
    Ok(())
}

const GATHER_FIGURES: &str = "INSERT INTO figures SELECT id FROM views
    WHERE item_json ->> '$.kind' = 'figure'
      AND coalesce(item_json ->> '$.node_id', node_id, linked_id) IN purge";

const FORGET_REPLIES_OF_FIGURES: &str =
    "UPDATE views SET item_json = json_remove(item_json, '$.node_id')
    WHERE item_json ->> '$.kind' = 'figure' AND item_json ->> '$.node_id' IN purge RETURNING id";

const FORGET_VERSIONS: &str =
    "UPDATE views SET item_json = json_remove(item_json, '$.versions') WHERE id IN figures";

const DELETE_EVENTS: &str = "DELETE FROM events
    WHERE node_id IN purge
       OR payload_json ->> '$.node.id' IN purge
       OR payload_json ->> '$.aside.node_id' IN purge
       OR payload_json ->> '$.agent.parent_node_id' IN purge
       OR payload_json ->> '$.shell.parent_node_id' IN purge
       OR payload_json ->> '$.view.node_id' IN purge
       OR payload_json ->> '$.inbox.node_id' IN purge
       OR CAST(payload_json ->> '$.request_id' AS INTEGER) IN purge
       OR EXISTS (SELECT 1 FROM json_each(payload_json, '$.view.calls') shown
                  WHERE shown.value ->> '$.id' IN (
                      SELECT call.value ->> '$.id'
                      FROM nodes n, json_each(n.content_json, '$.tools') call
                      WHERE n.id IN purge))";

const DELETE_ATTACHMENTS: &str = "DELETE FROM attachments
    WHERE id IN (SELECT a.value ->> '$.id'
                 FROM nodes n, json_each(n.content_json, '$.attachments') a WHERE n.id IN purge)
      AND id NOT IN (SELECT a.value ->> '$.id'
                     FROM nodes n, json_each(n.content_json, '$.attachments') a
                     WHERE n.id NOT IN purge)
      AND id NOT IN (SELECT attachment_id FROM saved_prompt_attachments)
      AND id NOT IN (SELECT attachment_id FROM message_attachments)";

const DELETE_FIGURES_ASKED_ABOUT: &str = "DELETE FROM attachments
    WHERE id IN (SELECT a.value ->> '$.id'
                 FROM asides s, json_each(s.content_json, '$.attachments') a
                 WHERE s.node_id IN purge OR s.view_id IN figures OR s.deleted_at < ?1)";

const FORGET_FIGURES_ASKED_ABOUT: &str =
    "UPDATE asides SET content_json = json_remove(content_json, '$.attachments')
    WHERE view_id IN figures";

const DELETE_DELETED_CARDS: &str = "DELETE FROM views
    WHERE deleted_at IS NOT NULL
      AND CASE item_json ->> '$.kind' WHEN 'figure' THEN id IN figures
          ELSE node_id IN purge OR linked_id IN purge OR item_json ->> '$.node_id' IN purge END";

const ERASE_AGENTS: &str = "UPDATE agents
    SET native_id = NULL,
        info_json = json_object('model', info_json ->> '$.model',
                                'account_id', info_json ->> '$.account_id',
                                'tool_call_count', COALESCE(info_json ->> '$.tool_call_count', 0))
    WHERE parent_node_id IN purge";

const FORGET_SESSIONS: &str = "WITH RECURSIVE loose(head, id) AS (
        SELECT head.id, attempt.id
        FROM nodes head JOIN nodes attempt ON COALESCE(attempt.resend_of, attempt.id) = head.id
        WHERE head.made_from IN purge AND head.id NOT IN purge AND head.id NOT IN erased_chats
        UNION SELECT loose.head, n.id FROM loose JOIN nodes n ON n.parent_id = loose.id),
    goes_on_by_itself(head) AS (
        SELECT loose.head FROM loose JOIN nodes n ON n.id = loose.id
        WHERE n.status = 'done' AND n.claude_session_id IS NOT NULL)
    UPDATE nodes SET claude_session_id = NULL, last_message_uuid = NULL
    WHERE id IN purge
      AND id NOT IN (SELECT n.made_from FROM loose JOIN nodes n ON n.id = loose.head
                     WHERE loose.head NOT IN goes_on_by_itself)";

const MARK_ERASED: &str = "INSERT INTO settings (scope, key, value_json)
    VALUES ('node:' || ?1, 'erased', 'true')";

fn ids(tx: &Connection, sql: &str) -> DbResult<Vec<i64>> {
    tx.prepare(sql)?.query_map([], |r| r.get(0))?.collect()
}

struct Message {
    id: NodeId,
    hidden: bool,
    undos_that_show_it: Vec<NodeId>,
}

fn messages_of_chat(tx: &Connection, head: NodeId) -> DbResult<Vec<Message>> {
    let mut stmt = tx.prepare_cached(&format!(
        "WITH RECURSIVE {ROOT_BRANCHES},
         chat(id, hidden, undos) AS (
             SELECT id, deleted_at IS NOT NULL,
                    IIF(deleted_at IS NOT NULL OR replaced, id || '/', '') FROM nodes
             WHERE id = ?1 AND id NOT IN purge
             UNION SELECT n.id, chat.hidden OR n.deleted_at IS NOT NULL,
                    chat.undos || IIF(n.deleted_at IS NOT NULL OR n.replaced, n.id || '/', '')
             FROM chat JOIN nodes n ON n.parent_id = chat.id
             UNION SELECT n.id, chat.hidden, chat.undos || n.id || '/'
             FROM chat JOIN nodes n ON COALESCE(n.resend_of, n.id) = chat.id
                                          AND n.id <> chat.id AND n.parent_id IS NULL
             UNION SELECT b.id, chat.hidden OR b.deleted_at IS NOT NULL,
                    chat.undos || IIF(b.deleted_at IS NOT NULL OR b.replaced, b.id || '/', '')
             FROM chat JOIN root_branches b ON b.made_at = chat.id)
         SELECT id, hidden, undos FROM chat"
    ))?;
    stmt.query_map([head], |r| {
        let undos = r.get_ref(2)?.as_str()?.split_terminator('/');
        Ok(Message {
            id: r.get(0)?,
            hidden: r.get(1)?,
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
        for &id in &card_at.undos_that_show_it {
            restore_on(&after_undo, id)?;
        }
        for &id in undone {
            restore_on(&after_undo, id)?;
            stand_on(&after_undo, id)?;
        }
        let seen = messages_of_chat(&after_undo, head)?;
        let shown_at = seen.iter().filter(|m| !m.hidden).map(|m| m.id).max();
        let sent_at = line_tip(&after_undo, card)?.unwrap_or(card);
        let mut needed = false;
        for at in shown_at.into_iter().chain([sent_at]) {
            needed |= plan_at(&after_undo, at, None)?.is_some_and(|(owner, ..)| owner == plan);
        }
        after_undo.finish()?;
        if needed {
            return Ok(true);
        }
    }
    Ok(false)
}

fn keep_plans_of_cards(tx: &mut Transaction) -> DbResult<()> {
    let plans = ids(tx, "SELECT node_id FROM plans WHERE node_id IN purge")?;
    if plans.is_empty() {
        return Ok(());
    }
    let progress_cards = "SELECT n.id FROM views v
        JOIN nodes n ON n.id = COALESCE(v.item_json ->> '$.node_id', v.node_id)
        WHERE v.deleted_at IS NULL AND v.item_json ->> '$.kind' = 'progress' AND n.id NOT IN purge
          AND v.project_id IN (SELECT project_id FROM nodes WHERE id IN purge)";
    let erased = ids(tx, "SELECT id FROM erased_chats")?;
    for card in ids(tx, progress_cards)? {
        let head = chat_of(tx, card)?;
        if erased.contains(&head) {
            continue;
        }
        if let Some((from_above, ..)) = plan_at(tx, head, None)?
            && plans.contains(&from_above)
            && card_needs_plan(tx, card, head, from_above)?
        {
            tx.execute(
                "INSERT OR IGNORE INTO shown_plans VALUES (?1)",
                [from_above],
            )?;
        }
    }
    tx.execute(
        "UPDATE plans SET note = NULL WHERE node_id IN purge AND node_id IN shown_plans",
        [],
    )?;
    Ok(())
}

fn calls_on_cards(tx: &Connection) -> DbResult<HashMap<NodeId, Vec<String>>> {
    let mut stmt = tx.prepare(
        "SELECT item_json ->> '$.node_id', item_json ->> '$.tool_use_id' FROM views
         WHERE deleted_at IS NULL AND item_json ->> '$.node_id' IN purge
           AND item_json ->> '$.tool_use_id' IS NOT NULL",
    )?;
    let mut on_cards: HashMap<NodeId, Vec<String>> = HashMap::new();
    for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (node, call) = row?;
        on_cards.entry(node).or_default().push(call);
    }
    Ok(on_cards)
}

fn only_shown(tools: Vec<ToolCall>, diffs: &[Vec<usize>]) -> Vec<ToolCall> {
    let mut kept = vec![];
    let mut before = None;
    for (at, call) in tools.into_iter().enumerate() {
        if !diffs.iter().flatten().any(|shown| *shown == at) {
            continue;
        }
        let one_diff_has_both = |before: usize| {
            (diffs.iter()).any(|d| d.first() <= Some(&before) && Some(&at) <= d.last())
        };
        if before.is_some_and(|before| !one_diff_has_both(before)) {
            let keeps_diffs_apart = ToolCall::default();
            kept.push(keeps_diffs_apart);
        }
        kept.push(call);
        before = Some(at);
    }
    kept
}

fn erase_asides(tx: &Connection) -> DbResult<Vec<AsideId>> {
    let asides = ids(tx, "SELECT id FROM asides WHERE node_id IN purge")?;
    for id in &asides {
        let content = "SELECT content_json FROM asides WHERE id = ?1";
        let content: NodeContent = tx.query_row(content, [id], |r| {
            serde_json::from_str(r.get_ref(0)?.as_str()?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
            })
        })?;
        tx.execute(
            "UPDATE asides SET question = '', content_json = ?2, claude_session_id = NULL
             WHERE id = ?1",
            params![id, to_json(&without_words(&content))],
        )?;
    }
    Ok(asides)
}

fn empty_log(db: &Connection) -> DbResult<()> {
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

impl Store {
    pub(crate) fn erase_chat(&self, head: NodeId) -> DbResult<bool> {
        let mut view_changes = self.view_changes();
        let mut wiped = self.wiped_asides();
        let mut db = self.db();
        self.save_late(&db);
        let mut tx = db.transaction()?;
        if !self.is_hidden_chat(&tx, head)? {
            return Ok(false);
        }
        gather(&tx, "id = ?1", head)?;
        tx.execute(GATHER_FIGURES, [])?;
        tx.execute(DELETE_EVENTS, [])?;
        tx.execute(FORGET_VERSIONS, [])?;
        delete_figures_asked_about(&tx, None)?;
        tx.execute(DELETE_ATTACHMENTS, [])?;
        tx.execute(DELETE_DELETED_CARDS, [])?;
        let left = "SELECT id FROM figures WHERE id IN (SELECT id FROM views)";
        let figures: Vec<ViewId> = ids(&tx, left)?;
        keep_plans_of_cards(&mut tx)?;
        let on_cards = calls_on_cards(&tx)?;
        let nodes: Vec<NodeId> = ids(&tx, "SELECT id FROM purge")?;
        for &id in &nodes {
            let mut node = self.node_on(&tx, id)?;
            let calls = on_cards.get(&id).into_iter().flatten();
            let diffs: Vec<_> = calls.map(|call| calls_shown(&node.content, call)).collect();
            for &shown in diffs.iter().flatten() {
                let call = &node.content.tools[shown].id;
                tx.execute("INSERT INTO shown_calls VALUES (?1, ?2)", params![id, call])?;
            }
            node.content = NodeContent {
                tools: only_shown(std::mem::take(&mut node.content.tools), &diffs),
                ..without_words(&node.content)
            };
            save_node_on(&tx, &node)?;
        }
        let asides = erase_asides(&tx)?;
        tx.execute(ERASE_AGENTS, [])?;
        tx.execute(FORGET_SESSIONS, [])?;
        delete_beside_messages(&tx, None)?;
        tx.execute(MARK_ERASED, [head])?;
        tx.commit()?;
        self.forget_unsaved(&nodes, &asides);
        for id in figures {
            *view_changes.entry(id).or_default() += 1;
        }
        wiped.extend(asides);
        empty_log(&db)?;
        Ok(true)
    }

    fn is_hidden_chat(&self, tx: &Connection, id: NodeId) -> DbResult<bool> {
        let node = self.node_on(tx, id).optional()?;
        let heads_a_chat = node.is_some_and(|n| {
            n.is_chat() && n.content.resend_of.is_none() && n.content.agent_id.is_none()
        });
        Ok(heads_a_chat && is_hidden_db(tx, id)?)
    }

    fn forget_unsaved(&self, nodes: &[NodeId], asides: &[AsideId]) {
        for id in nodes {
            self.live().remove(id);
            self.coming().remove(id);
        }
        let mut late = self.late();
        for id in asides {
            self.live_asides().remove(id);
            late.asides.remove(id);
        }
        (late.agents).retain(|_, agent| !nodes.contains(&agent.parent_node_id));
    }

    pub(crate) fn purge_deleted(&self, cutoff: i64) -> DbResult<usize> {
        let mut view_changes = self.view_changes();
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute_batch(MARK_FORKED_OFF_HEADS)?;
        gather(&tx, "deleted_at < ?1", cutoff)?;
        delete_beside_messages(&tx, Some(cutoff))?;
        tx.execute_batch(
            "DELETE FROM window_epochs WHERE window_head IN purge;
             UPDATE asides SET branch_node_id = NULL WHERE branch_node_id IN purge;
             UPDATE deny_notes SET taken_by = NULL WHERE taken_by IN purge;
             UPDATE views SET node_id = NULL WHERE node_id IN purge;
             UPDATE views SET linked_id = NULL WHERE linked_id IN purge;
             UPDATE nodes SET made_from = NULL WHERE made_from IN purge;
             UPDATE nodes SET agent_id = NULL WHERE id IN purge;
             DELETE FROM agents WHERE parent_node_id IN purge OR chat_id IN purge;
             UPDATE agents SET child_node_id = NULL WHERE child_node_id IN purge;",
        )?;
        let cards = "INSERT INTO figures SELECT id FROM views WHERE deleted_at < ?1";
        tx.execute(cards, [cutoff])?;
        delete_figures_asked_about(&tx, Some(cutoff))?;
        tx.execute("DELETE FROM views WHERE id IN figures", [])?;
        let figures: Vec<ViewId> = ids(&tx, FORGET_REPLIES_OF_FIGURES)?;
        tx.execute(
            "DELETE FROM deny_notes WHERE aside_id IN (
                 SELECT id FROM asides WHERE deleted_at < ?1 OR node_id IN purge)",
            [cutoff],
        )?;
        let asides = tx.execute(
            "DELETE FROM asides WHERE deleted_at < ?1 OR node_id IN purge",
            [cutoff],
        )?;
        let nodes = tx.execute("DELETE FROM nodes WHERE id IN purge", [])?;
        tx.commit()?;
        for id in figures {
            *view_changes.entry(id).or_default() += 1;
        }
        Ok(nodes + asides)
    }
}

#[cfg(test)]
mod erase_tests;

#[cfg(test)]
mod tests {
    use super::super::{NewAttachment, now_ms};
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, Role, ViewItem, ViewState};

    fn note_item() -> ViewItem {
        ViewItem {
            kind: clerse_protocol::ViewKind::Note,
            title: "note".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
            versions: vec![],
        }
    }

    #[test]
    fn purge_removes_what_was_deleted_before_the_cutoff_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        let node = |parent| {
            s.insert_node(
                p.id,
                parent,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap()
            .id
        };
        let (root, a, b) = (node(None), node(None), node(None));
        let (a1, a2) = (node(Some(a)), node(Some(a)));
        let _ = root;
        let a2x = node(Some(a2));
        let b1 = node(Some(b));
        s.update_plan(a2x, |_, _| true).unwrap();
        let on_a1 = s.insert_aside(p.id, Some(a1), None, "q").unwrap();
        let linked = s.insert_aside(p.id, Some(root), None, "q2").unwrap();
        s.set_aside_branch(linked.id, a).unwrap();
        let gone = s.insert_aside(p.id, Some(root), None, "q3").unwrap();
        let view_on_a2 = s
            .insert_view(p.id, Some(a2), Some(a), ViewState::Open, note_item())
            .unwrap();
        let old_view = s
            .insert_view(p.id, None, None, ViewState::Open, note_item())
            .unwrap();
        assert!(s.soft_delete_view(old_view.id).unwrap());
        assert!(s.soft_delete_node(a).unwrap());
        assert!(s.soft_delete_aside(gone.id).unwrap());
        assert!(!s.soft_delete_aside(gone.id).unwrap(), "already deleted");
        assert!(s.is_hidden(a2x).unwrap() && !s.is_hidden(root).unwrap());
        let visible: Vec<_> = s
            .list_visible_nodes(p.id)
            .unwrap()
            .iter()
            .map(|n| n.id)
            .collect();
        assert_eq!(visible.len(), 3, "{visible:?}");
        assert_eq!(s.purge_deleted(0).unwrap(), 0);
        s.soft_delete_node(b1).unwrap();
        let n = s.purge_deleted(now_ms() + 1).unwrap();
        assert_eq!(
            n,
            4 + 1 + 1 + 1,
            "a-subtree, b1, aside on a1, deleted aside"
        );
        assert!(s.get_node(a2x).unwrap().is_none() && s.get_node(b).unwrap().is_some());
        assert!(s.get_aside(on_a1.id).unwrap().is_none());
        assert!(s.get_aside(gone.id).unwrap().is_none());
        assert_eq!(
            s.get_aside(linked.id).unwrap().unwrap().branch_node_id,
            None
        );
        assert_eq!(s.list_visible_nodes(p.id).unwrap().len(), 2);
        let v = s.get_view(view_on_a2.id).unwrap().unwrap();
        assert_eq!((v.node_id, v.linked_id), (None, None));
        assert!(!s.restore_view(old_view.id).unwrap());
        assert!(s.get_view(old_view.id).unwrap().is_none());
    }

    #[test]
    fn a_side_question_outlives_the_figure_it_was_about() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap().id;
        let card = || {
            s.insert_view(p, None, None, ViewState::Open, note_item())
                .unwrap()
                .id
        };
        let ask = |view_id| {
            let told = NewAttachment {
                input: serde_json::from_str(r#"{"kind": "note", "name": "f", "data": "a"}"#)
                    .unwrap(),
                size: 1,
                view: Some(view_id),
            };
            s.insert_aside_as(None, p, None, None, "q", Some((view_id, &[told])))
                .unwrap()
        };
        let (gone, stays) = (card(), card());
        let (about_gone, about_stays) = (ask(gone), ask(stays));
        assert_eq!(about_gone.view_id, Some(gone));
        s.soft_delete_view(gone).unwrap();
        s.purge_deleted(now_ms() + 1).unwrap();
        let about = |id| s.get_aside(id).unwrap().unwrap().view_id;
        assert_eq!(about(about_gone.id), None);
        assert_eq!(about(about_stays.id), Some(stays));
        let told = |a: &clerse_protocol::Aside| {
            let id = a.content.attachments[0].id;
            s.get_attachment(id).unwrap().map(|told| told.data)
        };
        assert_eq!(told(&about_gone), None);
        assert_eq!(told(&about_stays).as_deref(), Some("a"));
        s.soft_delete_aside(about_stays.id).unwrap();
        s.purge_deleted(now_ms() + 1).unwrap();
        assert_eq!(told(&about_stays), None);
    }

    #[test]
    fn purge_deleted_cleans_window_and_chat_settings_rows() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/purge-settings", "demo").unwrap();
        let root = s
            .insert_node(p.id, None, Role::User, NodeStatus::Done, Default::default())
            .unwrap();
        let branch = s
            .insert_node(
                p.id,
                Some(root.id),
                Role::User,
                NodeStatus::Done,
                Default::default(),
            )
            .unwrap();

        let root_win = format!("window:{}", root.id);
        let branch_win = format!("window:{}", branch.id);
        let branch_chat = format!("chat:{}", branch.id);
        let branch_node = format!("node:{}", branch.id);
        s.set_setting(&root_win, "permission_mode", &serde_json::json!("auto"))
            .unwrap();
        s.set_setting(&branch_win, "permission_mode", &serde_json::json!("bypass"))
            .unwrap();
        s.set_setting(&branch_chat, "slash_commands:1", &serde_json::json!([]))
            .unwrap();
        s.set_setting(
            &branch_node,
            "context_usage",
            &serde_json::json!({"total_tokens": 42}),
        )
        .unwrap();

        s.soft_delete_node(branch.id).unwrap();
        s.purge_deleted(now_ms() + 10_000).unwrap();

        assert!(
            s.get_setting(&branch_win, "permission_mode")
                .unwrap()
                .is_none()
        );
        assert!(
            s.get_setting(&branch_chat, "slash_commands:1")
                .unwrap()
                .is_none()
        );
        assert!(
            s.get_setting(&branch_node, "context_usage")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            s.get_setting(&root_win, "permission_mode").unwrap(),
            Some(serde_json::json!("auto"))
        );

        let next = s
            .insert_node(
                p.id,
                Some(root.id),
                Role::User,
                NodeStatus::Done,
                Default::default(),
            )
            .unwrap();
        assert_ne!(next.id, branch.id, "a purged id is not given again");
        assert!(
            s.get_setting(&format!("window:{}", next.id), "permission_mode")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_purged_chat_stands_on_no_canvas() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("canvas.db")).unwrap();
        let project = s.add_project("/a", "a").unwrap().id;
        let chats = [(); 2].map(|()| {
            let (role, status) = (Role::User, NodeStatus::Done);
            (s.insert_node(project, None, role, status, Default::default()))
                .unwrap()
                .id
        });
        for chat in chats {
            s.use_on_canvas(chat, project).unwrap();
        }
        s.soft_delete_node(chats[1]).unwrap();
        s.purge_deleted(now_ms() + 1).unwrap();
        let left = "SELECT group_concat(chat_id) FROM canvas_chats";
        let left: String = s.db().query_row(left, [], |r| r.get(0)).unwrap();
        assert_eq!(left, chats[0].to_string());
    }

    #[test]
    fn a_saved_prompt_is_purged_with_its_attachments_when_it_or_its_chat_was_deleted_long_ago() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("canvas.db")).unwrap();
        s.db()
            .execute_batch(
                "INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 1);
                 INSERT INTO nodes (id, project_id, role, status, content_json, created_at,
                                    updated_at, deleted_at, deleted_seq)
                     VALUES (1, 1, 'user', 'done', '{}', 1, 1, NULL, NULL),
                            (2, 1, 'user', 'done', '{}', 1, 1, 50, 2);
                 INSERT INTO saved_prompts (id, window_head, sort_order, created_at, updated_at,
                                            deleted_at, text)
                     VALUES (1, 1, 0, 1, 1, NULL, 'kept'),
                            (2, 1, 1, 1, 1, 50, 'removed long ago'),
                            (3, 1, 2, 1, 1, 150, 'removed lately'),
                            (4, 2, 0, 1, 1, NULL, 'of a deleted chat');
                 INSERT INTO attachments (id, project_id, kind, name, size, data, created_at)
                     VALUES (1, 1, 'file', 'f', 1, 'x', 1), (2, 1, 'file', 'f', 1, 'x', 1),
                            (3, 1, 'file', 'f', 1, 'x', 1), (4, 1, 'file', 'f', 1, 'x', 1),
                            (5, 1, 'file', 'of a message', 1, 'x', 1);
                 INSERT INTO saved_prompt_attachments (attachment_id, saved_prompt_id)
                     VALUES (1, 1), (2, 2), (3, 3), (4, 4);",
            )
            .unwrap();
        s.purge_deleted(100).unwrap();
        let ids = |table: &str| -> Vec<i64> {
            let db = s.db();
            let mut stmt = (db.prepare(&format!("SELECT id FROM {table} ORDER BY id"))).unwrap();
            let ids = stmt.query_map([], |r| r.get(0)).unwrap();
            ids.map(Result::unwrap).collect()
        };
        assert_eq!(ids("saved_prompts"), [1, 3]);
        assert_eq!(ids("attachments"), [1, 3, 5]);
    }
}
