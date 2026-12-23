//! What memory holds that is newer than the rows: the text of a running reply or btw, and what
//! could not be saved.

use super::asides::{ASIDE_SELECT, aside_from_row};
use super::{
    DbResult, NODE_SELECT, Store, agents, node_from_row, reports, save_aside_on, save_node_on,
};
use clerse_protocol::{Agent, AgentId, Aside, AsideId, Node, NodeId, Thinking};
use rusqlite::{Connection, OptionalExtension};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::MutexGuard;
use tokio::sync::Notify;

/// Btws and agents whose last save failed, as they should have been: reads give these, and the next
/// save that works writes them. Touched like `live_text`: while `conn` is held.
#[derive(Default)]
pub(super) struct Late {
    pub(super) asides: HashMap<AsideId, Aside>,
    pub(super) agents: HashMap<AgentId, Agent>,
    /// See [`Store::owe_report`].
    pub(super) reports: HashSet<AgentId>,
}

/// What came since a node's last save: each part whole, not only the new piece.
#[derive(Default, Clone)]
pub(super) struct LiveText {
    pub(super) unsaved: Option<Unsaved>,
    pub(super) text: Option<String>,
    /// The open stretch of thinking, and its index in `NodeContent::thinking`.
    pub(super) thinking: Option<(usize, Thinking)>,
    /// `NodeContent::context_tokens`.
    pub(super) context_tokens: Option<u64>,
}

/// A node as it should have been saved (the disk is full, say), and why it was not, for the user.
#[derive(Clone)]
pub(super) struct Unsaved {
    pub(super) node: Node,
    pub(super) why: String,
}

impl LiveText {
    /// `older` could not be saved: what this has not of it.
    fn fill(&mut self, older: LiveText) {
        self.text = self.text.take().or(older.text);
        self.thinking = self.thinking.take().or(older.thinking);
        self.context_tokens = self.context_tokens.or(older.context_tokens);
    }

    /// Puts it into the node.
    fn add_to(&self, n: &mut Node) {
        if let Some(t) = &self.text {
            n.content.text.clone_from(t);
        }
        if self.context_tokens.is_some() {
            n.content.context_tokens = self.context_tokens;
        }
        if let Some((i, open)) = &self.thinking {
            n.content.thinking.truncate(*i);
            n.content.thinking.push(open.clone());
        }
    }
}

fn write_live(db: &Connection, id: NodeId, live: &LiveText) -> DbResult<()> {
    let row = format!("{NODE_SELECT} WHERE id = ?1");
    let Some(mut node) = db.query_row(&row, [id], node_from_row).optional()? else {
        return Ok(());
    };
    live.add_to(&mut node);
    save_node_on(db, &node)
}

fn write_live_aside(db: &Connection, id: AsideId, text: &str) -> DbResult<()> {
    let row = format!("{ASIDE_SELECT} WHERE id = ?1");
    let Some(mut a) = db.query_row(&row, [id], aside_from_row).optional()? else {
        return Ok(());
    };
    a.content.text = text.to_owned();
    save_aside_on(db, &a)
}

impl Store {
    pub(super) fn live(&self) -> MutexGuard<'_, HashMap<NodeId, LiveText>> {
        self.live_text.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn live_asides(&self) -> MutexGuard<'_, HashMap<AsideId, String>> {
        self.live_asides.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn late(&self) -> MutexGuard<'_, Late> {
        self.late.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A save worked: write what could not be written before. Call with `conn` held as `db`.
    pub(super) fn save_late(&self, db: &Connection) {
        self.live().retain(|_, l| match l {
            // Not one that goes on since: its own next save has more.
            LiveText {
                unsaved: Some(u),
                text: None,
                thinking: None,
                context_tokens: None,
            } => save_node_on(db, &u.node).is_err(),
            _ => true,
        });
        let mut late = self.late();
        late.asides.retain(|_, a| save_aside_on(db, a).is_err());
        late.agents
            .retain(|_, a| agents::write_late(db, a).is_err());
        let Late {
            agents, reports, ..
        } = &mut *late;
        reports.retain(|id| agents.contains_key(id) || reports::owe_on(db, *id).is_err());
    }

    /// What came of node `id` since its last save, to add to. Rings if nothing had.
    fn grow(&self, id: NodeId, add: impl FnOnce(&mut LiveText)) {
        let mut live = self.live();
        let entry = live.entry(id);
        if matches!(entry, Entry::Vacant(_)) {
            self.text_waits.notify_one();
        }
        add(entry.or_default());
    }

    /// Rings when memory has text that no row has: [`Self::save_live_text`] is due.
    pub fn text_waits(&self) -> &Notify {
        &self.text_waits
    }

    /// `delta` was added to streaming node `id`, whose text is now `whole`: kept in memory until
    /// the next [`Self::save_live_text`] or `save_node`. Reads of the node see it at once. Appends
    /// in place, so a long reply is not copied for every token.
    pub fn append_live_text(&self, id: NodeId, delta: &str, whole: &str) {
        self.grow(id, |live| match &mut live.text {
            Some(text) => text.push_str(delta),
            none => *none = Some(whole.to_owned()),
        });
    }

    /// [`Self::append_live_text`] for the node's `index`-th stretch of thinking, now `whole`.
    pub fn append_live_thinking(&self, id: NodeId, index: usize, delta: &str, whole: &Thinking) {
        self.grow(id, |live| match &mut live.thinking {
            Some((i, open)) if *i == index => open.text.push_str(delta),
            other => *other = Some((index, whole.clone())),
        });
    }

    /// [`Self::append_live_text`] for what fills the context window after node `id`'s last call.
    pub fn set_live_context(&self, id: NodeId, tokens: u64) {
        self.grow(id, |live| live.context_tokens = Some(tokens));
    }

    /// [`Self::append_live_text`] for running btw `id`.
    pub fn append_live_aside(&self, id: AsideId, delta: &str, whole: &str) {
        match self.live_asides().entry(id) {
            Entry::Occupied(mut text) => text.get_mut().push_str(delta),
            Entry::Vacant(none) => {
                none.insert(whole.to_owned());
                self.text_waits.notify_one();
            }
        }
    }

    /// Writes the text that runs into the rows, one write for each reply and btw that has some. What
    /// fails stays in memory; the first error, after trying all.
    pub fn save_live_text(&self) -> DbResult<()> {
        let db = self.db();
        let mut done = Ok(());
        // One that could not be saved whole waits for a save of all of it.
        let nodes: Vec<NodeId> = (self.live().iter())
            .filter(|(_, l)| l.unsaved.is_none())
            .map(|(id, _)| *id)
            .collect();
        for id in nodes {
            // Taken out first: what comes from here on is news again.
            let Some(live) = self.live().remove(&id) else {
                continue;
            };
            let saved = write_live(&db, id, &live);
            if saved.is_err() {
                self.live().entry(id).or_default().fill(live);
            }
            done = done.and(saved);
        }
        let asides: Vec<AsideId> = self.live_asides().keys().copied().collect();
        for id in asides {
            let Some(text) = self.live_asides().remove(&id) else {
                continue;
            };
            // One that could not be saved whole is, with the text since.
            let late = self.late().asides.get(&id).cloned();
            let saved = match late {
                Some(mut a) => {
                    a.content.text.clone_from(&text);
                    save_aside_on(&db, &a)
                }
                None => write_live_aside(&db, id, &text),
            };
            match saved {
                Ok(()) => drop(self.late().asides.remove(&id)),
                Err(_) => drop(self.live_asides().entry(id).or_insert(text)),
            }
            done = done.and(saved);
        }
        done
    }

    /// Clean shutdown: write everything in memory into its row. The first error, after trying all.
    pub fn flush_live_text(&self) -> DbResult<()> {
        let ids: Vec<NodeId> = self.live().keys().copied().collect();
        let mut done = Ok(());
        for id in ids {
            let saved = (self.get_node(id)).and_then(|n| n.map_or(Ok(()), |n| self.save_node(&n)));
            done = done.and(saved);
        }
        let db = self.db();
        let late = self.late();
        for a in late.asides.values() {
            done = done.and(save_aside_on(&db, a));
        }
        for a in late.agents.values() {
            done = done.and(agents::write_late(&db, a));
        }
        for id in &late.reports {
            done = done.and(reports::owe_on(&db, *id));
        }
        done
    }

    /// Why node `id` could not be saved, for the user; `None`: it was. Until it is, reads give the
    /// node as it should have been.
    pub fn unsaved(&self, id: NodeId) -> Option<String> {
        Some(self.live().get(&id)?.unsaved.as_ref()?.why.clone())
    }

    /// `e`, which kept an answer from being saved, in words for the user.
    pub fn why_unsaved(&self, e: &rusqlite::Error) -> String {
        why_unsaved(&self.db(), e)
    }

    /// The disk has no room for a row that grows, or has again.
    #[cfg(test)]
    pub(crate) fn fill_disk(&self, full: bool) {
        // SQLite takes the size the file has for a limit below that.
        let pages = if full { 1 } else { 1 << 30 };
        let set = format!("PRAGMA max_page_count = {pages}");
        self.db().query_row(&set, [], |_| Ok(())).unwrap();
    }

    /// No reply can be stored any more.
    #[cfg(test)]
    pub(crate) fn refuse_replies(&self) {
        let trigger = "CREATE TRIGGER no_replies BEFORE INSERT ON nodes WHEN NEW.role = 'assistant'
                       BEGIN SELECT RAISE(ABORT, 'no room'); END";
        self.db().execute_batch(trigger).unwrap();
    }

    /// Replies can be stored again.
    #[cfg(test)]
    pub(crate) fn take_replies(&self) {
        self.db().execute_batch("DROP TRIGGER no_replies").unwrap();
    }

    /// `table` can be neither read nor written, or again.
    #[cfg(test)]
    pub(crate) fn hide_table(&self, table: &str, hidden: bool) {
        let (from, to) = match hidden {
            true => (table.to_owned(), format!("hidden_{table}")),
            false => (format!("hidden_{table}"), table.to_owned()),
        };
        let rename = format!("ALTER TABLE {from} RENAME TO {to}");
        self.db().execute_batch(&rename).unwrap();
    }

    /// No attachment can be stored any more.
    #[cfg(test)]
    pub(crate) fn refuse_attachments(&self) {
        let trigger = "CREATE TRIGGER no_attachments BEFORE INSERT ON attachments
                       BEGIN SELECT RAISE(ABORT, 'no room'); END";
        self.db().execute_batch(trigger).unwrap();
    }

    /// No branch can be cut loose any more.
    #[cfg(test)]
    pub(crate) fn refuse_detaching(&self) {
        let trigger = "CREATE TRIGGER no_detaching BEFORE UPDATE OF parent_id ON nodes
                       BEGIN SELECT RAISE(ABORT, 'no room'); END";
        self.db().execute_batch(trigger).unwrap();
    }

    /// [`overlaid`] with what is in memory now. Call with `conn` held.
    pub(super) fn overlay(&self, n: Node) -> Node {
        overlaid(&self.live(), n)
    }
}

/// `n` with what `live` has of it, if newer than the row.
pub(super) fn overlaid(live: &HashMap<NodeId, LiveText>, mut n: Node) -> Node {
    let Some(live) = live.get(&n.id) else {
        return n;
    };
    if let Some(Unsaved { node, .. }) = &live.unsaved {
        // What `save_node` writes.
        n.status = node.status;
        n.content.clone_from(&node.content);
        n.claude_session_id.clone_from(&node.claude_session_id);
        n.account_id = node.account_id;
    }
    live.add_to(&mut n);
    n
}

pub(super) fn why_unsaved(db: &Connection, e: &rusqlite::Error) -> String {
    let file = db.path().unwrap_or_default();
    let dir = Path::new(file)
        .parent()
        .unwrap_or(Path::new(file))
        .display();
    if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) {
        return format!(
            "This answer could not be saved: the disk with {dir} is full. Free some space, then \
             try again."
        );
    }
    format!(
        "This answer could not be saved in {dir}: {e}. Check that this folder can be written to, \
         then try again."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{AgentStatus, NodeStatus, Role};

    /// Text that cannot be saved while it runs stays, with what comes after it, for the next time.
    #[test]
    fn running_text_that_could_not_be_saved_is_saved_the_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let s = Store::open(&path).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        let running = NodeStatus::Streaming;
        let reply = s.insert_node(p, None, Role::Assistant, running, Default::default());
        let reply = reply.unwrap().id;
        let btw = s.insert_aside(p, Some(reply), None, "why?").unwrap().id;
        let thought = Thinking {
            text: "hm".into(),
            ..Default::default()
        };
        s.append_live_thinking(reply, 0, "hm", &thought);
        s.append_live_text(reply, "one", "one");
        s.append_live_aside(btw, "be", "be");
        for table in ["nodes", "asides"] {
            s.hide_table(table, true);
        }
        assert!(s.save_live_text().is_err());
        assert_eq!(s.unsaved(reply), None, "the turn goes on");
        s.append_live_text(reply, " two", "one two");
        s.append_live_aside(btw, "cause", "because");
        for table in ["nodes", "asides"] {
            s.hide_table(table, false);
        }
        s.save_live_text().unwrap();
        assert!(s.live().is_empty() && s.live_asides().is_empty());
        drop(s);
        let s = Store::open(&path).unwrap();
        let read = s.get_node(reply).unwrap().unwrap().content;
        assert_eq!(
            (read.text.as_str(), read.thinking),
            ("one two", vec![thought])
        );
        assert_eq!(s.get_aside(btw).unwrap().unwrap().content.text, "because");
    }

    /// A btw whose save at a block's end failed is saved while it runs on, with what that save had.
    #[test]
    fn a_btw_that_could_not_be_saved_whole_is_saved_with_the_text_since() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let s = Store::open(&path).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        let reply = s.insert_node(
            p,
            None,
            Role::Assistant,
            NodeStatus::Done,
            Default::default(),
        );
        let mut btw = (s.insert_aside(p, Some(reply.unwrap().id), None, "why?")).unwrap();
        btw.content.text = "be".into();
        btw.content.model = Some("m".into());
        s.hide_table("asides", true);
        assert!(s.save_aside(&btw).is_err());
        s.append_live_aside(btw.id, "cause", "because");
        assert!(s.save_live_text().is_err());
        s.hide_table("asides", false);
        s.save_live_text().unwrap();
        assert!(s.late().asides.is_empty() && s.live_asides().is_empty());
        drop(s);
        let s = Store::open(&path).unwrap();
        let read = s.get_aside(btw.id).unwrap().unwrap().content;
        assert_eq!(
            (read.text.as_str(), read.model.as_deref()),
            ("because", Some("m"))
        );
    }

    /// A btw and an agent that end while nothing can be written: read as over, and written later.
    #[test]
    fn what_could_not_be_saved_is_read_as_it_should_be_and_saved_later() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let s = Store::open(&path).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        let reply = s
            .insert_node(
                p,
                None,
                Role::Assistant,
                NodeStatus::Done,
                Default::default(),
            )
            .unwrap();
        let mut btw = s.insert_aside(p, Some(reply.id), None, "why?").unwrap();
        let mut agent = Agent {
            id: 0,
            project_id: p,
            chat_id: 0,
            parent_node_id: reply.id,
            parent_agent_id: None,
            tool_call_id: "a".into(),
            child_node_id: None,
            description: "x".into(),
            agent_type: None,
            model: None,
            account_id: None,
            effort: None,
            status: AgentStatus::Running,
            stuck: None,
            asks_folder: false,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at: 1,
            ended_at: None,
        };
        agent = s.save_agent(&agent, None).unwrap();
        let raw = rusqlite::Connection::open(&path).unwrap();
        for table in ["asides", "agents"] {
            let full = format!(
                "CREATE TRIGGER {table}_full BEFORE UPDATE ON {table}
                 BEGIN SELECT RAISE(ABORT, 'full'); END"
            );
            raw.execute_batch(&full).unwrap();
        }
        btw.status = NodeStatus::Done;
        btw.content.text = "because".into();
        assert!(s.save_aside(&btw).is_err());
        (agent.status, agent.ended_at) = (AgentStatus::Done, Some(2));
        agent.answer = Some("because".into());
        // A turn's own copy does not know where the store filed it.
        let copy = Agent {
            chat_id: 0,
            parent_agent_id: Some(99),
            ..agent.clone()
        };
        assert_eq!(s.save_agent(&copy, None).unwrap(), agent);
        assert_eq!(s.get_aside(btw.id).unwrap().unwrap(), btw);
        assert_eq!(s.list_asides(p).unwrap(), [btw.clone()]);
        assert_eq!(s.agents(reply.id).unwrap(), [agent.clone()]);

        raw.execute_batch("DROP TRIGGER asides_full; DROP TRIGGER agents_full")
            .unwrap();
        s.save_node(&reply).unwrap();
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get_aside(btw.id).unwrap().unwrap(), btw);
        assert_eq!(s.agents(reply.id).unwrap(), [agent.clone()]);

        // What was said of a running one before its end is not written over that.
        agent.status = AgentStatus::Running;
        for full_at_the_end in [false, true] {
            s.save_agent(&agent, None).unwrap();
            let full = "CREATE TEMP TRIGGER full BEFORE UPDATE ON agents
                        BEGIN SELECT RAISE(ABORT, 'full'); END";
            s.db().execute_batch(full).unwrap();
            agent.tool_call_count += 1;
            s.save_agent(&agent, None).unwrap();
            let room = || s.db().execute_batch("DROP TRIGGER full").unwrap();
            if !full_at_the_end {
                room();
            }
            let ended = (s.end_agents(Some(reply.id), AgentStatus::Stopped, 5)).unwrap();
            let over = Agent {
                status: AgentStatus::Stopped,
                ended_at: Some(5),
                ..agent.clone()
            };
            assert_eq!(ended, std::slice::from_ref(&over));
            assert_eq!(s.agents(reply.id).unwrap(), ended);
            if full_at_the_end {
                room();
            }
            s.save_node(&reply).unwrap();
            assert!(s.late().agents.is_empty());
            assert_eq!(s.agents(reply.id).unwrap(), [over]);
        }
    }
}
