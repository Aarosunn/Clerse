use super::asides::without_words;
use super::erased_plans::{ROOT_BRANCHES, empty_log, forget_plans_no_card_shows};
use super::views::{calls_shown, count_new_items};
use super::wipe::{forget_place, is_erased, wipe_on};
use super::{DbResult, Store, save_node_on, to_json};
use clerse_protocol::{AsideId, NodeContent, NodeId, ToolCall, ViewId, WipeId};
use rusqlite::{Connection, params};
use std::collections::HashMap;

mod notes;
mod now;
mod sessions;
use notes::{forget_folder_notes, forget_who_wrote};
use sessions::list_sessions;
pub(crate) use sessions::{ListedSession, SessionsOfTheChat};
pub(super) use sessions::{sessions_of_unanswered_branches, sessions_of_waiting_wipes};

#[cfg(test)]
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
    CREATE TEMP TABLE IF NOT EXISTS shown_calls(node_id INTEGER, tool_call_id TEXT);
    CREATE TEMP TABLE IF NOT EXISTS figures(id INTEGER PRIMARY KEY);
    CREATE TEMP TABLE IF NOT EXISTS wiped_cards(id INTEGER PRIMARY KEY, node_id INTEGER);
    DELETE FROM purge;
    DELETE FROM shown_calls;
    DELETE FROM figures;
    DELETE FROM wiped_cards;";

const ERASED_CHATS: &str = "erased_chats(id) AS (
    SELECT CAST(substr(scope, length('node:') + 1) AS INTEGER) FROM settings
    WHERE key = 'erased')";

#[derive(Clone, Copy)]
struct Chats {
    heads: &'static str,
    wiped_apart: &'static str,
}

const THE_CHAT: Chats = Chats {
    heads: "id = ?1",
    wiped_apart: "SELECT chat_id FROM wipes WHERE chat_id <> ?1",
};
#[cfg(test)]
const DELETED_BEFORE: Chats = Chats {
    heads: "deleted_at < ?1",
    wiped_apart: "SELECT NULL WHERE FALSE",
};

fn messages_sql(chats: Chats) -> String {
    let Chats { heads, wiped_apart } = chats;
    format!(
        "WITH RECURSIVE {ROOT_BRANCHES}, {ERASED_CHATS},
         wiped_apart(id) AS ({wiped_apart}),
         sub(id) AS (
             SELECT id FROM nodes WHERE {heads}
             UNION SELECT n.id FROM nodes n JOIN sub ON n.parent_id = sub.id
                                    AND COALESCE(n.resend_of, n.id) NOT IN wiped_apart
             UNION SELECT n.id FROM nodes n JOIN sub ON COALESCE(n.resend_of, n.id) = +sub.id
             UNION SELECT b.id FROM root_branches b JOIN sub ON b.made_at = sub.id
                                    AND b.deleted_at IS NOT NULL
                                    AND b.id NOT IN wiped_apart
             UNION SELECT n.id FROM sub JOIN agents a ON a.parent_node_id = sub.id
                                    JOIN nodes n ON n.agent_id = a.id)"
    )
}

fn gather_sql(chats: Chats) -> String {
    format!(
        "{} INSERT INTO purge SELECT id FROM sub",
        messages_sql(chats)
    )
}

fn gather(tx: &Connection, chats: Chats, value: i64) -> DbResult<()> {
    tx.execute_batch(GATHER)?;
    tx.execute(&gather_sql(chats), [value])?;
    Ok(())
}

fn delete_beside_messages(tx: &Connection, prompts_deleted_before: Option<i64>) -> DbResult<()> {
    tx.execute_batch(
        "DELETE FROM tool_outputs WHERE node_id IN purge AND (node_id, tool_call_id) NOT IN (
             SELECT node_id, tool_call_id FROM shown_calls);
         DELETE FROM settings WHERE scope IN (
             SELECT 'window:' || id FROM purge
             UNION ALL
             SELECT 'chat:' || id FROM purge
             UNION ALL
             SELECT 'node:' || id FROM purge
         );
         DELETE FROM shells WHERE parent_node_id IN purge;",
    )?;
    tx.execute_batch(
        "DELETE FROM attachments WHERE id IN (
             SELECT s.attachment_id FROM message_attachments s
             JOIN messages m ON m.id = s.message_id WHERE m.window_head IN purge);
         DELETE FROM messages WHERE window_head IN purge;
         DELETE FROM inboxes WHERE window_head IN purge;
         DELETE FROM schedules WHERE window_head IN purge;",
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

const GATHER_WIPED_CARDS: &str = "INSERT INTO wiped_cards
    SELECT c.view_id, c.node_id FROM wipes w JOIN wipe_cards c ON c.wipe_id = w.id
    WHERE w.chat_id = ?1 AND (c.node_id IS NOT NULL OR c.linked_id IS NOT NULL)";

const GATHER_FIGURES: &str = "INSERT INTO figures
    SELECT v.id FROM views v LEFT JOIN wiped_cards wiped ON wiped.id = v.id
    WHERE v.item_json ->> '$.kind' = 'figure'
      AND (coalesce(v.item_json ->> '$.node_id', v.node_id, v.linked_id) IN purge
           OR (v.item_json ->> '$.node_id' IS NULL AND wiped.id IS NOT NULL
               AND (wiped.node_id IS NOT NULL OR v.node_id IS NULL)))";

#[cfg(test)]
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
       OR payload_json ->> '$.view.id' IN (SELECT id FROM wiped_cards)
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
          ELSE id IN (SELECT id FROM wiped_cards) OR node_id IN purge OR linked_id IN purge
            OR (item_json ->> '$.node_id' IN purge
                AND id NOT IN (SELECT view_id FROM wipe_cards WHERE pinned_to IN purge)) END";

const ERASE_AGENTS: &str = "UPDATE agents
    SET native_id = NULL,
        info_json = json_object('model', info_json ->> '$.model',
                                'account_id', info_json ->> '$.account_id',
                                'tool_call_count', COALESCE(info_json ->> '$.tool_call_count', 0))
    WHERE parent_node_id IN purge";

fn unanswered_branches_of(erased: &str) -> String {
    format!(
        "loose(head, id) AS (
             SELECT head.id, attempt.id
             FROM nodes head JOIN nodes attempt ON COALESCE(attempt.resend_of, attempt.id) = head.id
             WHERE head.made_from IN {erased} AND head.id NOT IN {erased}
               AND head.id NOT IN erased_chats
             UNION SELECT loose.head, n.id FROM loose JOIN nodes n ON n.parent_id = loose.id),
         goes_on_by_itself(head) AS (
             SELECT loose.head FROM loose JOIN nodes n ON n.id = loose.id
             WHERE n.status = 'done' AND n.claude_session_id IS NOT NULL),
         unanswered(id, made_from, deleted_at) AS (
             SELECT id, made_from, deleted_at FROM nodes
             WHERE id IN (SELECT head FROM loose) AND id NOT IN goes_on_by_itself)"
    )
}

fn forget_sessions(tx: &Connection) -> DbResult<()> {
    let unanswered = unanswered_branches_of("purge");
    let forget = format!(
        "WITH RECURSIVE {ERASED_CHATS}, {unanswered}
         UPDATE nodes SET claude_session_id = NULL, last_message_uuid = NULL
         WHERE id IN purge AND id NOT IN (SELECT made_from FROM unanswered)"
    );
    tx.execute(&forget, [])?;
    Ok(())
}

const LIVING_BRANCH: &str = "SELECT EXISTS (
    SELECT 1 FROM root_branches WHERE made_at IN purge AND id NOT IN purge)";

fn forget_repos(tx: &Connection, chat: NodeId) -> DbResult<()> {
    let needs_them = format!("WITH {ROOT_BRANCHES} {LIVING_BRANCH}");
    let needs_them: bool = tx.query_row(&needs_them, [], |r| r.get(0))?;
    if !needs_them {
        tx.execute("DELETE FROM chat_repos WHERE chat_id = ?1", [chat])?;
    }
    Ok(())
}

const MARK_ERASED: &str = "INSERT INTO settings (scope, key, value_json)
    VALUES ('node:' || ?1, 'erased', 'true')";

const MARK_ERASED_PLANS: &str = "INSERT INTO settings (scope, key, value_json)
    SELECT 'node:' || node_id, 'erased_plan', 'true' FROM plans WHERE node_id IN purge";

fn ids(tx: &Connection, sql: &str) -> DbResult<Vec<i64>> {
    tx.prepare(sql)?.query_map([], |r| r.get(0))?.collect()
}

fn forget_settings_of_gone_cards(db: &Connection) -> DbResult<()> {
    db.execute(
        "DELETE FROM settings WHERE scope LIKE 'view:%'
           AND CAST(substr(scope, length('view:') + 1) AS INTEGER) NOT IN (SELECT id FROM views)",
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

#[derive(Debug)]
pub(crate) struct Erased {
    pub rewritten_cards: Vec<ViewId>,
    pub inboxes: Vec<NodeId>,
}

struct Gone {
    nodes: Vec<NodeId>,
    asides: Vec<AsideId>,
    rewritten_cards: Vec<ViewId>,
    inboxes: Vec<NodeId>,
    sessions: SessionsOfTheChat,
}

struct ToErase {
    chat: NodeId,
    lists_sessions_at: Option<i64>,
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Purged {
    pub rows: usize,
    pub rewritten_cards: Vec<ViewId>,
}

impl Store {
    pub(crate) fn erase_wipe(&self, id: WipeId, wiped_by: i64) -> DbResult<Option<Erased>> {
        self.erase(|tx| {
            let due = wipe_on(tx, id)?.filter(|wipe| wipe.wiped_at <= wiped_by);
            match due {
                Some(wipe) if !is_erased(tx, wipe.chat)? => Ok(Some(ToErase {
                    chat: wipe.chat,
                    lists_sessions_at: Some(wipe.wiped_at),
                })),
                _ => Ok(None),
            }
        })
    }

    pub(crate) fn tidy_erased(&self) -> DbResult<()> {
        let mut db = self.db();
        let mut tx = db.transaction()?;
        forget_plans_no_card_shows(&mut tx)?;
        tx.commit()?;
        empty_log(&db)
    }

    #[cfg(test)]
    pub(crate) fn erase_chat(&self, head: NodeId) -> DbResult<Option<Erased>> {
        let erased = self.erase(|tx| {
            Ok(self.can_be_erased(tx, head)?.then_some(ToErase {
                chat: head,
                lists_sessions_at: None,
            }))
        })?;
        if erased.is_some() {
            self.tidy_erased()?;
        }
        Ok(erased)
    }

    fn erase(
        &self,
        choose: impl FnOnce(&Connection) -> DbResult<Option<ToErase>>,
    ) -> DbResult<Option<Erased>> {
        let mut view_changes = self.view_changes();
        let mut wiped = self.wiped_asides();
        let mut db = self.db();
        self.save_late(&db);
        let tx = db.transaction()?;
        let Some(to_erase) = choose(&tx)? else {
            return Ok(None);
        };
        let gone = self.erase_in(&tx, to_erase)?;
        tx.commit()?;
        self.forget_unsaved(&gone.nodes, &gone.asides);
        count_new_items(&mut view_changes, &gone.rewritten_cards);
        wiped.extend(gone.asides);
        Ok(Some(Erased {
            rewritten_cards: gone.rewritten_cards,
            inboxes: gone.inboxes,
        }))
    }

    fn erase_in(&self, tx: &Connection, to_erase: ToErase) -> DbResult<Gone> {
        let ToErase {
            chat: head,
            lists_sessions_at,
        } = to_erase;
        gather(tx, THE_CHAT, head)?;
        let sessions = match lists_sessions_at {
            Some(wiped_at) => list_sessions(tx, wiped_at)?,
            None => SessionsOfTheChat::default(),
        };
        forget_who_wrote(tx)?;
        let inboxes = forget_folder_notes(tx)?;
        tx.execute(GATHER_WIPED_CARDS, [head])?;
        tx.execute(GATHER_FIGURES, [])?;
        tx.execute(DELETE_EVENTS, [])?;
        tx.execute(FORGET_VERSIONS, [])?;
        delete_figures_asked_about(tx, None)?;
        tx.execute(DELETE_ATTACHMENTS, [])?;
        tx.execute(DELETE_DELETED_CARDS, [])?;
        forget_settings_of_gone_cards(tx)?;
        let left = "SELECT id FROM figures WHERE id IN (SELECT id FROM views)";
        let rewritten_cards: Vec<ViewId> = ids(tx, left)?;
        let on_cards = calls_on_cards(tx)?;
        let nodes: Vec<NodeId> = ids(tx, "SELECT id FROM purge")?;
        for &id in &nodes {
            let mut node = self.node_on(tx, id)?;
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
            save_node_on(tx, &node)?;
        }
        let asides = erase_asides(tx)?;
        tx.execute(ERASE_AGENTS, [])?;
        forget_sessions(tx)?;
        forget_repos(tx, head)?;
        forget_place(tx, head)?;
        delete_beside_messages(tx, None)?;
        tx.execute(MARK_ERASED, [head])?;
        tx.execute("UPDATE plans SET note = NULL WHERE node_id IN purge", [])?;
        tx.execute(MARK_ERASED_PLANS, [])?;
        Ok(Gone {
            nodes,
            asides,
            rewritten_cards,
            inboxes,
            sessions,
        })
    }

    #[cfg(test)]
    fn can_be_erased(&self, tx: &Connection, id: NodeId) -> DbResult<bool> {
        let node = rusqlite::OptionalExtension::optional(self.node_on(tx, id))?;
        let heads_a_chat = node.is_some_and(|n| {
            n.is_chat() && n.content.resend_of.is_none() && n.content.agent_id.is_none()
        });
        let is_wiped = "SELECT EXISTS (SELECT 1 FROM wipes WHERE chat_id = ?1)";
        let is_wiped: bool = tx.query_row(is_wiped, [id], |r| r.get(0))?;
        Ok((heads_a_chat || is_wiped) && super::is_hidden_db(tx, id)?)
    }

    fn forget_unsaved(&self, nodes: &[NodeId], asides: &[AsideId]) {
        self.erased_nodes().extend(nodes);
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

    #[cfg(test)]
    pub(crate) fn purge_deleted(&self, cutoff: i64) -> DbResult<Purged> {
        let mut view_changes = self.view_changes();
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute_batch(MARK_FORKED_OFF_HEADS)?;
        gather(&tx, DELETED_BEFORE, cutoff)?;
        delete_beside_messages(&tx, Some(cutoff))?;
        tx.execute_batch(
            "DELETE FROM shells WHERE chat_id IN purge;
             DELETE FROM plans WHERE node_id IN purge;
             DELETE FROM window_epochs WHERE window_head IN purge;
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
        forget_settings_of_gone_cards(&tx)?;
        let rewritten_cards: Vec<ViewId> = ids(&tx, FORGET_REPLIES_OF_FIGURES)?;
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
        count_new_items(&mut view_changes, &rewritten_cards);
        Ok(Purged {
            rows: nodes + asides,
            rewritten_cards,
        })
    }
}

#[cfg(test)]
mod erase_tests;

#[cfg(test)]
mod tests {
    use super::super::{NewAside, NewAttachment, now_ms};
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
            data_bytes: None,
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
        assert_eq!(s.purge_deleted(0).unwrap().rows, 0);
        s.soft_delete_node(b1).unwrap();
        let n = s.purge_deleted(now_ms() + 1).unwrap().rows;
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
            s.insert_aside_as(
                None,
                p,
                None,
                None,
                NewAside {
                    question: "q",
                    figure: Some((view_id, &[told])),
                    ..Default::default()
                },
            )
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
