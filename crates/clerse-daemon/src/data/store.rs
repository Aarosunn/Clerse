//! SQLite persistence: projects and their collections, the node DAG, the event log, settings,
//! always-allowed tools.

use clerse_protocol::{
    AccountId, Agent, AgentId, Aside, AsideId, Attachment, AttachmentId, AttachmentInput,
    AttachmentRef, CollectionId, FIRST_ACCOUNT, ItemState, Node, NodeContent, NodeId, NodeStatus,
    PermissionMode, PermissionOutcome, PlanTask, Project, ProjectId, ProjectPatch, Role, Thinking,
    ToolCall, View, ViewId, ViewItem, ViewState,
};
use rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

mod accounts;
mod agents;
mod allow_rules;
mod attempts;
mod backup;
mod clear;
mod collections;
mod cost;
mod shape;
mod shells;
pub use accounts::{AccountRow, ModelList, ModelsSaid};
pub use clear::ReplacedSession;
pub use collections::{Outcome, Refusal};
pub use shells::ShellEnd;

/// Applied in order; `PRAGMA user_version` records how many have run. Append only once released.
const MIGRATIONS: &[&str] = &[include_str!("../../migrations/0001_v0.2.0.sql")];

/// `PRAGMA application_id` of a Clerse database since v0.2.0 (set by migration 0001).
const APPLICATION_ID: i64 = 0x436C_7273;

/// Marks every user child that the window rule's rule 3 classifies as forked off (an older
/// candidate sibling existed when it was made) a window head of its own; idempotent, never changes
/// a mode already set. [`Store::purge_deleted`] runs it before it removes the deleted siblings
/// rule 3 reads: without them the fork would become its parent's continuation and inherit its
/// mode and `/clear` epoch.
///
/// The SELECT reads `settings`, the table it inserts into: SQLite evaluates it in full before the
/// first insert, so every fork is classified as the data stands now (marking one fork cannot turn
/// a later sibling into a continuation). An unsent draft ranks after every sent sibling.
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

/// Btw `a` owes the turn continuing from reply `?1` the deny note: `?1` hangs off `a`'s branch,
/// and the note is pending, or was taken by a user node that is deleted or gone.
const DENY_NOTE_OWED: &str = "a.branch_node_id = (SELECT parent_id FROM nodes WHERE id = ?1)
    AND (a.deny_note = 1
      OR (a.deny_note = 2 AND NOT EXISTS (
            SELECT 1 FROM nodes t WHERE t.id = a.deny_note_node AND t.deleted_at IS NULL)))";

/// [`Store::session_cost_base`]'s query, run on every turn: uses the `nodes(claude_session_id)`
/// index.
const SESSION_COST_BASE: &str = "SELECT MAX(json_extract(content_json, '$.session_cost_usd'))
     FROM nodes WHERE claude_session_id = ?1";

pub type DbResult<T> = rusqlite::Result<T>;

// ponytail: one connection behind a std Mutex, called straight from async code. Every query is
// tiny and local, so contention is not a concern for one user. Ceiling: a slow query (huge event
// log scan) would stall the tokio worker; upgrade to a pool + spawn_blocking if that ever shows up.
pub struct Store {
    conn: Mutex<Connection>,
    /// What of a node is newer than its row: the text of a streaming one (deltas since the last
    /// save; backend item 11), all of one whose save failed. Node reads overlay it, `save_node`
    /// drops it. Only touched while `conn` is held by
    /// readers and `save_node`, so a read never sees a row older than a dropped entry.
    live_text: Mutex<HashMap<NodeId, LiveText>>,
    /// As `live_text`, the text of a running btw since its last save; `save_aside` drops it.
    live_asides: Mutex<HashMap<AsideId, String>>,
    late: Mutex<Late>,
    /// See [`Store::put_aside`].
    put_aside: Mutex<Option<PathBuf>>,
}

/// Btws and agents whose last save failed, as they should have been: reads give these, and the next
/// save that works writes them. Touched like `live_text`: while `conn` is held.
#[derive(Default)]
struct Late {
    asides: HashMap<AsideId, Aside>,
    agents: HashMap<AgentId, Agent>,
}

/// What came since a node's last save: each part whole, not only the new piece.
#[derive(Default)]
struct LiveText {
    unsaved: Option<Unsaved>,
    text: Option<String>,
    /// The open stretch of thinking, and its index in `NodeContent::thinking`.
    thinking: Option<(usize, Thinking)>,
}

/// A node as it should have been saved (the disk is full, say), and why it was not, for the user.
struct Unsaved {
    node: Node,
    why: String,
}

/// One message on the way to another ([`Store::path`]), without what it says: a long chat has
/// thousands, and a turn asks of most of them only this.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub id: NodeId,
    /// The first attempt at the message; `id`, unless this is a retry or an edit.
    pub first: NodeId,
    pub role: Role,
    pub status: NodeStatus,
    pub account_id: AccountId,
    pub session_epoch: u32,
    /// The CLI's session of the turn is known.
    pub has_session: bool,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Store {
    pub fn open(path: &Path) -> DbResult<Store> {
        Self::open_with(path, MIGRATIONS)
    }

    fn open_with(path: &Path, migrations: &[&str]) -> DbResult<Store> {
        let conn = Connection::open(path)?;
        // A refused file keeps its bytes: closing it must not write a leftover `-wal` into it.
        conn.set_db_config(SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        refuse_foreign(&conn, path)?;
        let version = refuse_newer(&conn, path, migrations.len())?;
        conn.set_db_config(SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
        if version > 0 && !shape::fits(&conn, &migrations[..version])? {
            let kept = shape::put_aside(conn, path)?;
            eprintln!(
                "clerse-daemon: {} was made by a development version of Clerse 0.2.0, which this \
                 one can't read: kept as {}, starting with an empty one",
                path.display(),
                kept.display()
            );
            let store = Self::open_with(path, migrations)?;
            *store.put_aside.lock().unwrap_or_else(|e| e.into_inner()) = Some(kept);
            return Ok(store);
        }
        // WAL lets a second reader (sqlite3 CLI while debugging) look while the daemon writes.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?; // safe with WAL
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        if (1..migrations.len()).contains(&version) {
            crate::log::tell_starter("Copying your canvases before an upgrade");
            backup::before_migration(&conn, path, version)?;
            crate::log::tell_starter("Upgrading your canvases");
        }
        migrate(&conn, migrations)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Store {
            conn: Mutex::new(conn),
            live_text: Mutex::default(),
            live_asides: Mutex::default(),
            late: Mutex::default(),
            put_aside: Mutex::default(),
        })
    }

    /// Where the database went that a development build had made and [`Self::open`] found in its
    /// place, for the user; said once.
    pub fn put_aside(&self) -> Option<PathBuf> {
        (self.put_aside.lock())
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock leaves SQLite itself consistent; keep going.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn live(&self) -> MutexGuard<'_, HashMap<NodeId, LiveText>> {
        self.live_text.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn live_asides(&self) -> MutexGuard<'_, HashMap<AsideId, String>> {
        self.live_asides.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn late(&self) -> MutexGuard<'_, Late> {
        self.late.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A save worked: write what could not be written before. Call with `conn` held as `db`.
    fn save_late(&self, db: &Connection) {
        self.live().retain(|_, l| match l {
            // Not one that goes on since: its own next save has more.
            LiveText {
                unsaved: Some(u),
                text: None,
                thinking: None,
            } => save_node_on(db, &u.node).is_err(),
            _ => true,
        });
        let mut late = self.late();
        late.asides.retain(|_, a| save_aside_on(db, a).is_err());
        late.agents
            .retain(|_, a| agents::write_late(db, a).is_err());
    }

    /// `delta` was added to streaming node `id`, whose text is now `whole`: kept in memory until
    /// the node's next `save_node`. Reads of the node see it at once; a daemon crash before that
    /// save loses it (a clean shutdown saves it, see [`Self::flush_live_text`]). Appends in place,
    /// so a long reply is not copied for every token.
    pub fn append_live_text(&self, id: NodeId, delta: &str, whole: &str) {
        match &mut self.live().entry(id).or_default().text {
            Some(text) => text.push_str(delta),
            none => *none = Some(whole.to_owned()),
        }
    }

    /// [`Self::append_live_text`] for the node's `index`-th stretch of thinking, now `whole`.
    pub fn append_live_thinking(&self, id: NodeId, index: usize, delta: &str, whole: &Thinking) {
        match &mut self.live().entry(id).or_default().thinking {
            Some((i, open)) if *i == index => open.text.push_str(delta),
            other => *other = Some((index, whole.clone())),
        }
    }

    /// [`Self::append_live_text`] for running btw `id`.
    pub fn append_live_aside(&self, id: AsideId, delta: &str, whole: &str) {
        match self.live_asides().entry(id) {
            Entry::Occupied(mut text) => text.get_mut().push_str(delta),
            Entry::Vacant(none) => {
                none.insert(whole.to_owned());
            }
        }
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

    /// No branch can be cut loose any more.
    #[cfg(test)]
    pub(crate) fn refuse_detaching(&self) {
        let trigger = "CREATE TRIGGER no_detaching BEFORE UPDATE OF parent_id ON nodes
                       BEGIN SELECT RAISE(ABORT, 'no room'); END";
        self.db().execute_batch(trigger).unwrap();
    }

    /// `n` with what is in memory of it, if newer than the row. Call with `conn` held.
    fn overlay(&self, mut n: Node) -> Node {
        if let Some(live) = self.live().get(&n.id) {
            if let Some(Unsaved { node, .. }) = &live.unsaved {
                // What `save_node` writes.
                n.status = node.status;
                n.content.clone_from(&node.content);
                n.claude_session_id.clone_from(&node.claude_session_id);
                n.account_id = node.account_id;
            }
            if let Some(t) = &live.text {
                n.content.text.clone_from(t);
            }
            if let Some((i, open)) = &live.thinking {
                n.content.thinking.truncate(*i);
                n.content.thinking.push(open.clone());
            }
        }
        n
    }

    // ---------- plans ----------

    /// The plan at `node`: (tasks, note) of the nearest ancestor-or-self with a row.
    pub fn plan_at(&self, node: NodeId) -> DbResult<Option<(Vec<PlanTask>, Option<String>)>> {
        Ok(plan_at(&self.db(), node, None)?.map(|(_, tasks, note)| (tasks, note)))
    }

    /// [`Self::plan_at`], but only as far up as every reply is `account`'s: the plan that agent made
    /// itself since it last took over the chat.
    pub fn own_plan_at(
        &self,
        node: NodeId,
        account: AccountId,
    ) -> DbResult<Option<(Vec<PlanTask>, Option<String>)>> {
        let plan = plan_at(&self.db(), node, Some(account))?;
        Ok(plan.map(|(_, tasks, note)| (tasks, note)))
    }

    /// The note of `account`'s own plan at `node` ([`Self::own_plan_at`]) and the node that row is
    /// of; cleared as it is read.
    pub fn take_plan_note(
        &self,
        node: NodeId,
        account: AccountId,
    ) -> DbResult<Option<(NodeId, String)>> {
        let db = self.db();
        let Some((owner, _, Some(note))) = plan_at(&db, node, Some(account))? else {
            return Ok(None);
        };
        db.execute("UPDATE plans SET note = NULL WHERE node_id = ?1", [owner])?;
        Ok(Some((owner, note)))
    }

    /// Undoes [`Store::take_plan_note`]: `lines` go before any noted since.
    pub fn return_plan_note(&self, owner: NodeId, lines: &str) -> DbResult<()> {
        self.db().execute(
            "UPDATE plans SET note = ?2 || COALESCE(note, '') WHERE node_id = ?1",
            params![owner, lines],
        )?;
        Ok(())
    }

    /// Under one lock: read the plan at `node`, let `f` change it, and when `f` says it did,
    /// store it as `node`'s own row and return it. A node's first row starts from the plan it
    /// inherited, without the ancestor's note, and never from another agent's: task 1 of this one
    /// is not task 1 of that.
    pub fn update_plan(
        &self,
        node: NodeId,
        f: impl FnOnce(&mut Vec<PlanTask>, &mut Option<String>) -> bool,
    ) -> DbResult<Option<Vec<PlanTask>>> {
        let db = self.db();
        let own: Option<Option<String>> = db
            .query_row("SELECT note FROM plans WHERE node_id = ?1", [node], |r| {
                r.get(0)
            })
            .optional()?;
        let account = db.query_row("SELECT account_id FROM nodes WHERE id = ?1", [node], |r| {
            r.get(0)
        })?;
        let inherited = plan_at(&db, node, Some(account))?;
        let mut tasks = inherited.map(|p| p.1).unwrap_or_default();
        let mut note = own.flatten();
        if !f(&mut tasks, &mut note) {
            return Ok(None);
        }
        db.execute(
            "INSERT INTO plans (node_id, tasks_json, note, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(node_id) DO UPDATE SET tasks_json = ?2, note = ?3, updated_at = ?4",
            params![node, to_json(&tasks), note, now_ms()],
        )?;
        Ok(Some(tasks))
    }

    // ---------- projects ----------

    /// Every project, archived ones included.
    pub fn list_projects(&self) -> DbResult<Vec<Project>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!("SELECT {PROJECT_COLS} FROM projects ORDER BY id"))?;
        stmt.query_map([], project_from_row)?.collect()
    }

    pub fn get_project(&self, id: ProjectId) -> DbResult<Option<Project>> {
        self.db()
            .query_row(
                &format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"),
                [id],
                project_from_row,
            )
            .optional()
    }

    /// Idempotent: an existing path returns the existing row.
    pub fn add_project(&self, path: &str, name: &str) -> DbResult<Project> {
        let db = self.db();
        db.execute(
            "INSERT OR IGNORE INTO projects (path, name, created_at) VALUES (?1, ?2, ?3)",
            params![path, name, now_ms()],
        )?;
        db.query_row(
            &format!("SELECT {PROJECT_COLS} FROM projects WHERE path = ?1"),
            [path],
            project_from_row,
        )
    }

    /// The workspace of folder `path` (canonical), if it has one.
    pub fn project_at(&self, path: &str) -> DbResult<Option<Project>> {
        self.db()
            .query_row(
                &format!("SELECT {PROJECT_COLS} FROM projects WHERE path = ?1"),
                [path],
                project_from_row,
            )
            .optional()
    }

    // ---------- nodes ----------

    /// A new node on its parent's account (a root: [`FIRST_ACCOUNT`]).
    #[cfg(test)]
    pub fn insert_node(
        &self,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        role: Role,
        status: NodeStatus,
        content: NodeContent,
    ) -> DbResult<Node> {
        self.insert_node_as(None, project_id, parent_id, role, status, content)
    }

    /// A new node on `account`; `None` = its parent's. With `content.resend_of` (any attempt at
    /// the message) it is a new attempt, and stands in the message's place. What is added to an
    /// agent's own chat (a message, an attempt, a branch, one beside its first message too)
    /// belongs to that agent too.
    pub fn insert_node_as(
        &self,
        account: Option<AccountId>,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        role: Role,
        status: NodeStatus,
        content: NodeContent,
    ) -> DbResult<Node> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let node = insert_node_on(&tx, account, project_id, parent_id, role, status, content)?;
        tx.commit()?;
        Ok(node)
    }

    /// A new draft, and with `starts` the mark that it is the head of a window of its own, in that
    /// mode: both or none. Else as [`Self::insert_node_as`].
    pub fn insert_draft(
        &self,
        account: Option<AccountId>,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        content: NodeContent,
        starts: Option<PermissionMode>,
    ) -> DbResult<Node> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let (user, draft) = (Role::User, NodeStatus::Draft);
        let node = insert_node_on(&tx, account, project_id, parent_id, user, draft, content)?;
        if let Some(mode) = starts {
            mark_head_on(&tx, node.id, mode)?;
        }
        tx.commit()?;
        Ok(node)
    }

    /// Writes the mutable fields (status, content, account, session id) of `node`. If that fails it
    /// is kept in memory ([`Self::unsaved`]) and written with the next save that works.
    pub fn save_node(&self, node: &Node) -> DbResult<()> {
        let db = self.db();
        let saved = save_node_on(&db, node);
        match &saved {
            Ok(()) => {
                self.live().remove(&node.id);
                self.save_late(&db);
            }
            Err(e) => {
                let unsaved = Some(Unsaved {
                    node: node.clone(),
                    why: why_unsaved(&db, e),
                });
                let whole = LiveText {
                    unsaved,
                    ..Default::default()
                };
                self.live().insert(node.id, whole);
            }
        }
        saved
    }

    /// Read, change and write node `id` under ONE hold of the store lock, so two writers (the
    /// agent's title and an owner's edit, a draft being sent) cannot overwrite each other's field.
    /// `Ok(None)`: no such node. The closure's `Err` leaves the row untouched. A row is written
    /// only if the closure changed it.
    pub fn patch_node<E>(
        &self,
        id: NodeId,
        f: impl FnOnce(&mut Node) -> Result<(), E>,
    ) -> DbResult<Option<Result<Node, E>>> {
        self.patch_node_inner(id, false, f)
    }

    /// Like [`Self::patch_node`], but returns `Ok(None)` under the same lock when `id` or any of
    /// its ancestors has been soft-deleted.
    pub fn patch_visible_node<E>(
        &self,
        id: NodeId,
        f: impl FnOnce(&mut Node) -> Result<(), E>,
    ) -> DbResult<Option<Result<Node, E>>> {
        self.patch_node_inner(id, true, f)
    }

    fn patch_node_inner<E>(
        &self,
        id: NodeId,
        require_visible: bool,
        f: impl FnOnce(&mut Node) -> Result<(), E>,
    ) -> DbResult<Option<Result<Node, E>>> {
        let db = self.db();
        if require_visible && is_hidden_db(&db, id)? {
            return Ok(None);
        }
        let Some(mut node) = db
            .query_row(&format!("{NODE_SELECT} WHERE id = ?1"), [id], node_from_row)
            .optional()?
        else {
            return Ok(None);
        };
        node = self.overlay(node);
        let before = node.clone();
        if let Err(e) = f(&mut node) {
            return Ok(Some(Err(e)));
        }
        if before != node {
            save_node_on(&db, &node)?;
            self.live().remove(&id);
        }
        Ok(Some(Ok(node)))
    }

    /// Set what is given of a workspace's owner fields: the collection it is in, its state. The
    /// `bool` says something changed. One patch of [`Self::update_projects`].
    pub fn update_project(
        &self,
        id: ProjectId,
        collection_id: Option<CollectionId>,
        state: Option<ItemState>,
    ) -> Outcome<(Project, bool)> {
        let patch = ProjectPatch {
            project_id: id,
            collection_id,
            state,
        };
        Ok(self
            .update_projects(&[patch])?
            .map(|mut done| done.pop().expect("one patch, one answer")))
    }

    /// Apply each patch in order (`project.update_many`): every one is read, checked and written
    /// under ONE hold of the store lock and in one transaction, so a collection deleted meanwhile
    /// cannot be set, and a refusal anywhere leaves every workspace as it was. Returns each
    /// workspace as it is now, with whether it changed (its row is written only then).
    pub fn update_projects(&self, patches: &[ProjectPatch]) -> Outcome<Vec<(Project, bool)>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let mut done = Vec::with_capacity(patches.len());
        for patch in patches {
            let Some(mut p) = tx
                .query_row(
                    &format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"),
                    [patch.project_id],
                    project_from_row,
                )
                .optional()?
            else {
                // Dropping `tx` rolls back the patches before this one.
                return Ok(Err(Refusal::NoProject(patch.project_id)));
            };
            let before = p.clone();
            if let Some(c) = patch.collection_id {
                if !collections::is_live(&tx, c)? {
                    return Ok(Err(Refusal::NoCollection(c)));
                }
                p.collection_id = c;
            }
            if let Some(s) = patch.state {
                p.state = s;
            }
            let changed = p != before;
            if changed {
                tx.execute(
                    "UPDATE projects SET collection_id = ?2, state = ?3 WHERE id = ?1",
                    params![p.id, p.collection_id, enum_str(&p.state)],
                )?;
            }
            done.push((p, changed));
        }
        tx.commit()?;
        Ok(Ok(done))
    }

    /// Bring archived workspace `id` back (adding its folder again, or a send in it): active,
    /// with `restored_at` = now so the Hub's Recent shows it on top. An active one is returned
    /// as it is (`false`: nothing changed). Not the undo of an archive: that is
    /// [`Store::update_project`], which leaves `restored_at` alone. `None` for an unknown id.
    pub fn restore_project(&self, id: ProjectId) -> DbResult<Option<(Project, bool)>> {
        let db = self.db();
        let changed = db.execute(
            "UPDATE projects SET state = ?2, restored_at = ?3 WHERE id = ?1 AND state = ?4",
            params![
                id,
                enum_str(&ItemState::Active),
                now_ms(),
                enum_str(&ItemState::Archived)
            ],
        )? > 0;
        let p = db
            .query_row(
                &format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"),
                [id],
                project_from_row,
            )
            .optional()?;
        Ok(p.map(|p| (p, changed)))
    }

    /// Remember the uuid of the last assistant message of `id`'s turn (the `--resume-session-at` point).
    pub fn set_resume_point(&self, id: NodeId, uuid: &str) -> DbResult<()> {
        self.db().execute(
            "UPDATE nodes SET last_message_uuid = ?2 WHERE id = ?1",
            params![id, uuid],
        )?;
        Ok(())
    }

    pub fn resume_point(&self, id: NodeId) -> DbResult<Option<String>> {
        Ok(self
            .db()
            .query_row(
                "SELECT last_message_uuid FROM nodes WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Uses up the resume point of `id`: a session that is continued itself, not a copy of it, ends
    /// there no longer. True: there was one, and nobody else has it.
    pub fn take_resume_point(&self, id: NodeId) -> DbResult<bool> {
        let sql = "UPDATE nodes SET last_message_uuid = NULL
                   WHERE id = ?1 AND last_message_uuid IS NOT NULL";
        Ok(self.db().execute(sql, [id])? == 1)
    }

    /// The largest cumulative `total_cost_usd` any node of session `sid` recorded. A session
    /// continued by a live process, or forked from one, carries the whole session's total (spike:
    /// even past a `--resume-session-at` cut), so a turn's own cost is its total minus this.
    /// `None`: none recorded one.
    pub fn session_cost_base(&self, sid: &str) -> DbResult<Option<f64>> {
        self.db().query_row(SESSION_COST_BASE, [sid], |r| r.get(0))
    }

    pub fn get_node(&self, id: NodeId) -> DbResult<Option<Node>> {
        self.node_on(&self.db(), id).optional()
    }

    /// [`Self::get_node`] in the caller's transaction, of a node that is there.
    fn node_on(&self, db: &Connection, id: NodeId) -> DbResult<Node> {
        let n = db
            .prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?
            .query_row([id], node_from_row)?;
        Ok(self.overlay(n))
    }

    /// The project's nodes minus deleted branches (a stamped node and its whole subtree) and the
    /// chats of its agents.
    /// Unordered.
    pub fn list_visible_nodes(&self, project_id: ProjectId) -> DbResult<Vec<Node>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{GONE} {NODE_SELECT} WHERE project_id = ?1 AND agent_id IS NULL AND id NOT IN gone"
        ))?;
        stmt.query_map([project_id], node_from_row)?
            .map(|n| n.map(|n| self.overlay(n)))
            .collect()
    }

    /// [`Self::list_visible_nodes`] one at a time, in tree order: only one is in memory.
    pub fn each_visible_node(
        &self,
        project_id: ProjectId,
        mut f: impl FnMut(Node),
    ) -> DbResult<()> {
        let db = self.db(); // all of it: nothing changes on the way
        let ids: Vec<(NodeId, Option<NodeId>)> = db
            .prepare(&format!(
                "{GONE} SELECT id, parent_id FROM nodes
                 WHERE project_id = ?1 AND agent_id IS NULL AND id NOT IN gone"
            ))?
            .query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<DbResult<_>>()?;
        let mut read = db.prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?;
        for (i, _) in clerse_protocol::preorder_of(&ids) {
            f(self.overlay(read.query_row([ids[i].0], node_from_row)?));
        }
        Ok(())
    }

    /// Lets SQLite forget the pages it read. It reads them again from the system's cache.
    pub fn free_cache(&self) {
        let _ = self.db().release_memory(); // an error only says there was nothing to free
    }

    /// What SQLite holds of pages it read.
    #[cfg(test)]
    pub(crate) fn cached_bytes(&self) -> usize {
        let (mut now, mut most) = (0, 0);
        let used = rusqlite::ffi::SQLITE_DBSTATUS_CACHE_USED;
        // SAFETY: the handle is open for as long as the lock is held, and both numbers are ours.
        unsafe {
            rusqlite::ffi::sqlite3_db_status(self.db().handle(), used, &mut now, &mut most, 0)
        };
        now as usize
    }

    /// When the project's oldest `streaming` node outside deleted branches was made (what
    /// `project_activity` carries), or None when none streams.
    pub fn running_since(&self, project_id: ProjectId) -> DbResult<Option<i64>> {
        let db = self.db();
        // Those that ended while they could not be saved.
        let over: Vec<NodeId> = (self.live().values())
            .filter_map(|l| l.unsaved.as_ref())
            .filter(|u| u.node.status != NodeStatus::Streaming)
            .map(|u| u.node.id)
            .collect();
        let running: Vec<(NodeId, i64)> = db
            .prepare_cached(RUNNING)?
            .query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<DbResult<_>>()?;
        for (id, since) in running {
            if !over.contains(&id) && !is_hidden_db(&db, id)? {
                return Ok(Some(since));
            }
        }
        Ok(None)
    }

    /// `id` and everything under it, unordered.
    pub fn subtree(&self, id: NodeId) -> DbResult<Vec<Node>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "WITH RECURSIVE sub(id) AS (
                 SELECT ?1 UNION SELECT n.id FROM nodes n JOIN sub ON n.parent_id = sub.id)
             {NODE_SELECT} WHERE id IN sub"
        ))?;
        stmt.query_map([id], node_from_row)?
            .map(|n| n.map(|n| self.overlay(n)))
            .collect()
    }

    /// The newest reply of the window `id` belongs to, on its line: where a btw's plan tick shows
    /// (each branch its own plan, spec 10). `None` when there is none.
    pub fn line_tip(&self, id: NodeId) -> DbResult<Option<NodeId>> {
        let Some(head) = self.window_head(id)? else {
            return Ok(None);
        };
        for id in self.window_line_ids(head)?.into_iter().rev() {
            if (self.get_node(id)?).is_some_and(|n| n.role == Role::Assistant) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// True when `id` or one of its ancestors is deleted.
    pub fn is_hidden(&self, id: NodeId) -> DbResult<bool> {
        is_hidden_db(&self.db(), id)
    }

    /// Deletes message `id`, every attempt at it: stamps `deleted_at`, and `deleted_seq` with the
    /// highest node id so far (the window rule orders a deletion against node creation by it);
    /// false when it already was.
    pub fn soft_delete_node(&self, id: NodeId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE nodes SET deleted_at = ?2, deleted_seq = (SELECT MAX(id) FROM nodes)
             WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
               AND deleted_at IS NULL",
            params![id, now_ms()],
        )? > 0)
    }

    /// Undoes [`Self::soft_delete_node`]; false when message `id` was not deleted.
    pub fn restore_node(&self, id: NodeId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE nodes SET deleted_at = NULL, deleted_seq = NULL
             WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
               AND deleted_at IS NOT NULL",
            [id],
        )? > 0)
    }

    /// Hard-deletes what was soft-deleted before `cutoff` (unix ms): btws, Views, and branches with
    /// their subtree, their plans and the btws asked from them. A btw or View pointing at a purged
    /// branch loses the link (a View then renders that item as gone). Returns the rows removed (nodes + asides). Nothing calls it yet.
    // ponytail: no scheduler; call it from a startup sweep (e.g. 30 days) when soft-deleted rows grow.
    #[allow(dead_code)] // only the unit test calls it until then
    pub fn purge_deleted(&self, cutoff: i64) -> DbResult<usize> {
        let mut db = self.db();
        let tx = db.transaction()?;
        // A fork made before window marks is a window only while the older sibling it forked
        // beside is in `nodes`: mark it before that sibling's row goes (R-F3).
        tx.execute_batch(MARK_FORKED_OFF_HEADS)?;
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS purge(id INTEGER PRIMARY KEY); DELETE FROM purge;",
        )?;
        tx.execute(
            "WITH RECURSIVE sub(id) AS (
                 SELECT id FROM nodes WHERE deleted_at < ?1
                 UNION SELECT n.id FROM nodes n JOIN sub ON n.parent_id = sub.id
                 UNION SELECT n.id FROM sub JOIN agents a ON a.parent_node_id = sub.id
                                        JOIN nodes n ON n.agent_id = a.id)
             INSERT INTO purge SELECT id FROM sub",
            [cutoff],
        )?;
        tx.execute_batch(
            "DELETE FROM plans WHERE node_id IN purge;
             DELETE FROM window_epochs WHERE window_head IN purge;
             DELETE FROM settings WHERE scope IN (
                 SELECT 'window:' || id FROM purge
                 UNION ALL
                 SELECT 'chat:' || id FROM purge
                 UNION ALL
                 SELECT 'node:' || id FROM purge
             );
             UPDATE asides SET branch_node_id = NULL WHERE branch_node_id IN purge;
             UPDATE views SET node_id = NULL WHERE node_id IN purge;
             UPDATE views SET linked_id = NULL WHERE linked_id IN purge;
             UPDATE nodes SET made_from = NULL WHERE made_from IN purge;
             UPDATE nodes SET agent_id = NULL WHERE id IN purge;
             DELETE FROM agents WHERE parent_node_id IN purge OR chat_id IN purge;
             UPDATE agents SET child_node_id = NULL WHERE child_node_id IN purge;
             DELETE FROM shells WHERE parent_node_id IN purge OR chat_id IN purge;",
        )?;
        tx.execute("DELETE FROM views WHERE deleted_at < ?1", [cutoff])?;
        let asides = tx.execute(
            "DELETE FROM asides WHERE deleted_at < ?1 OR node_id IN purge",
            [cutoff],
        )?;
        let nodes = tx.execute("DELETE FROM nodes WHERE id IN purge", [])?;
        tx.commit()?;
        Ok(nodes + asides)
    }

    /// The head of the chat `id` is in ([`Node::toward_chat`]); `None` when there is no such node.
    pub fn chat_head(&self, id: NodeId) -> DbResult<Option<NodeId>> {
        Ok(chat_head(&self.db(), id).optional()?.map(|n| n.id))
    }

    /// The messages from the root of the tree down to `id`, itself included; none when there is no
    /// such node. No message is read.
    pub fn path(&self, id: NodeId) -> DbResult<Vec<Step>> {
        self.path_on(&self.db(), id)
    }

    /// What was said before `id` and with it: [`Self::path`], and for a chat that `/clear` made of
    /// a branch what that branch was made from. Only for what the CLI is told: the chat itself
    /// begins at its root.
    pub fn context(&self, id: NodeId) -> DbResult<Vec<Step>> {
        let db = self.db();
        let mut chain = self.path_on(&db, id)?;
        while let Some(root) = chain.first() {
            let above: Option<NodeId> = db
                .prepare_cached("SELECT made_from FROM nodes WHERE id = ?1")?
                .query_row([root.first], |r| r.get(0))?;
            let Some(above) = above else {
                break;
            };
            chain.splice(0..0, self.path_on(&db, above)?);
        }
        Ok(chain)
    }

    fn path_on(&self, db: &Connection, id: NodeId) -> DbResult<Vec<Step>> {
        let mut stmt = db.prepare_cached(PATH_STEP)?;
        let mut path = Vec::new();
        let mut next = Some(id);
        while let Some(at) = next {
            let step = stmt
                .query_row([at], |r| Ok((r.get(0)?, step_from_row(r)?)))
                .optional()?;
            let Some((parent, mut step)) = step else {
                break; // only `id` can be missing: a parent is a foreign key
            };
            if let Some(Unsaved { node, .. }) =
                (self.live().get(&at)).and_then(|l| l.unsaved.as_ref())
            {
                step.status = node.status;
                step.account_id = node.account_id;
                step.has_session = node.claude_session_id.is_some();
            }
            path.push(step);
            next = parent;
        }
        path.reverse();
        Ok(path)
    }

    /// Startup recovery: a node still `streaming` belongs to a turn whose process died with us.
    pub fn fail_streaming_nodes(&self) -> DbResult<usize> {
        let stuck: Vec<Node> = {
            let db = self.db();
            let mut stmt = db.prepare(&format!("{NODE_SELECT} WHERE status = 'streaming'"))?;
            stmt.query_map([], node_from_row)?
                .collect::<DbResult<_>>()?
        };
        for mut n in stuck.iter().cloned() {
            // It thought until the daemon died, some time after this: not until now.
            let last_saved =
                self.db()
                    .query_row("SELECT updated_at FROM nodes WHERE id = ?1", [n.id], |r| {
                        r.get(0)
                    })?;
            end_thinking(&mut n.content, last_saved);
            n.status = NodeStatus::Error;
            n.content.error = Some("daemon restarted mid-turn".into());
            n.content.end = Some(clerse_protocol::EndReason::DaemonRestarted);
            cancel_pending(&mut n.content); // whoever was being asked died with us

            self.save_node(&n)?;
        }
        Ok(stuck.len())
    }

    // ---------- attachments ----------

    /// Stores `a` as received; `size` is its decoded size (checked by the caller).
    pub fn insert_attachment(
        &self,
        project_id: ProjectId,
        a: &AttachmentInput,
        size: u64,
        view_id: Option<ViewId>,
    ) -> DbResult<AttachmentRef> {
        let db = self.db();
        db.execute(
            "INSERT INTO attachments (project_id, kind, name, media_type, size, data, created_at, view_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                project_id,
                enum_str(&a.kind),
                a.name,
                a.media_type,
                size as i64,
                a.data,
                now_ms(),
                view_id
            ],
        )?;
        Ok(AttachmentRef {
            id: db.last_insert_rowid(),
            kind: a.kind,
            name: a.name.clone(),
            media_type: a.media_type.clone(),
            size,
            view_id,
        })
    }

    /// The attachments among `ids` that a linked View added, in id order, with that View's id.
    pub fn view_attachments(
        &self,
        ids: &[AttachmentId],
    ) -> DbResult<Vec<(ViewId, AttachmentInput)>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT view_id, kind, name, media_type, data FROM attachments
             WHERE view_id IS NOT NULL AND id IN (SELECT value FROM json_each(?1)) ORDER BY id",
        )?;
        stmt.query_map([to_json(&ids)], |r| {
            let kind: String = r.get(1)?;
            let kind = serde_json::from_value(Value::String(kind)).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            Ok((
                r.get(0)?,
                AttachmentInput {
                    kind,
                    name: r.get(2)?,
                    media_type: r.get(3)?,
                    data: r.get(4)?,
                },
            ))
        })?
        .collect()
    }

    /// The first `chars` characters of the text attachments among `ids`, without pictures.
    pub fn attachment_texts(
        &self,
        ids: &[AttachmentId],
        chars: usize,
    ) -> DbResult<HashMap<AttachmentId, String>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, substr(data, 1, ?2) FROM attachments
             WHERE kind != 'image'
               AND id IN (SELECT value FROM json_each(?1))",
        )?;
        stmt.query_map(params![to_json(&ids), chars as i64], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect()
    }

    pub fn get_attachment(&self, id: AttachmentId) -> DbResult<Option<Attachment>> {
        self.db()
            .query_row(
                "SELECT id, kind, name, media_type, size, data, view_id FROM attachments WHERE id = ?1",
                [id],
                |r| {
                    let kind: String = r.get(1)?;
                    let kind = serde_json::from_value(Value::String(kind)).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            1,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    })?;
                    Ok(Attachment {
                        attachment: AttachmentRef {
                            id: r.get(0)?,
                            kind,
                            name: r.get(2)?,
                            media_type: r.get(3)?,
                            size: r.get::<_, i64>(4)? as u64,
                            view_id: r.get(6)?,
                        },
                        data: r.get(5)?,
                    })
                },
            )
            .optional()
    }

    // ---------- asides ----------

    /// Record cost and token usage of an internal one-shot aside (e.g. `chat.describe`, ADR 0014).
    /// Stored in `asides` with `status = 'internal'` so `usage.cost` counts it alongside btws
    /// while `list_asides` / `get_aside` / `aside.*` never expose it in btw history.
    pub fn record_internal_aside_cost(
        &self,
        project_id: ProjectId,
        node_id: NodeId,
        account_id: AccountId,
        fork_node_id: Option<NodeId>,
        content: &NodeContent,
    ) -> DbResult<AsideId> {
        let now = now_ms();
        let db = self.db();
        db.execute(
            "INSERT INTO asides (project_id, node_id, fork_node_id, status, question, content_json, created_at, updated_at, account_id)
             VALUES (?1, ?2, ?3, 'internal', '', ?4, ?5, ?5, ?6)",
            params![project_id, node_id, fork_node_id, to_json(content), now, account_id],
        )?;
        Ok(db.last_insert_rowid())
    }

    /// A new btw, on the account of `fork_node_id`, else of `node_id`.
    #[cfg(test)]
    pub fn insert_aside(
        &self,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        fork_node_id: Option<NodeId>,
        question: &str,
    ) -> DbResult<Aside> {
        self.insert_aside_as(None, project_id, node_id, fork_node_id, question)
    }

    /// The same on `account`. `fork_node_id`: the reply its branch will hang under.
    pub fn insert_aside_as(
        &self,
        account: Option<AccountId>,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        fork_node_id: Option<NodeId>,
        question: &str,
    ) -> DbResult<Aside> {
        let now = now_ms();
        let content = NodeContent::default();
        let db = self.db();
        let account_id = match (account, fork_node_id.or(node_id)) {
            (Some(a), _) => a,
            (None, Some(n)) => account_of(&db, n)?,
            (None, None) => FIRST_ACCOUNT,
        };
        db.execute(
            "INSERT INTO asides (project_id, node_id, fork_node_id, status, question, content_json, created_at, updated_at, account_id)
             VALUES (?1, ?2, ?3, 'streaming', ?4, ?5, ?6, ?6, ?7)",
            params![project_id, node_id, fork_node_id, question, to_json(&content), now, account_id],
        )?;
        Ok(Aside {
            id: db.last_insert_rowid(),
            project_id,
            node_id,
            question: question.into(),
            account_id,
            status: NodeStatus::Streaming,
            content,
            created_at: now,
            branch_node_id: None,
        })
    }

    pub fn set_aside_branch(&self, id: AsideId, node: NodeId) -> DbResult<()> {
        set_aside_branch_on(&self.db(), id, node)
    }

    /// The branch made of btw `a`, in `mode` under `parent`: its question as `message`, and as the
    /// answer `reply` with the btw's `session`. All of it or nothing, the btw's link to it too. A
    /// deny note that was already taken is owed again: the same transcript, denials included, is
    /// resumed afresh.
    pub fn insert_aside_branch(
        &self,
        a: &Aside,
        parent: NodeId,
        message: NodeContent,
        reply: NodeContent,
        session: String,
        mode: PermissionMode,
    ) -> DbResult<(Node, Node)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let insert = |parent, role, content| {
            let done = NodeStatus::Done;
            // Its session is that account's, whoever's the reply above it is.
            let account = Some(a.account_id);
            insert_node_on(
                &tx,
                account,
                a.project_id,
                Some(parent),
                role,
                done,
                content,
            )
        };
        let message = insert(parent, Role::User, message)?;
        mark_head_on(&tx, message.id, mode)?;
        let mut reply = insert(message.id, Role::Assistant, reply)?;
        reply.claude_session_id = Some(session);
        save_node_on(&tx, &reply)?;
        tx.execute(
            "UPDATE asides SET deny_note = 1 WHERE id = ?1 AND deny_note = 2",
            [a.id],
        )?;
        set_aside_branch_on(&tx, a.id, message.id)?;
        tx.commit()?;
        Ok((message, reply))
    }

    /// The btw's own session (from its init), for `aside.branch`.
    pub fn set_aside_session(&self, id: AsideId, sid: &str) -> DbResult<()> {
        self.db().execute(
            "UPDATE asides SET claude_session_id = ?2 WHERE id = ?1",
            params![id, sid],
        )?;
        Ok(())
    }

    /// Records whether the btw had tool calls denied (migration 0022's `deny_note`:
    /// 0 = no denials, 1 = its current branch owes the note, 2 = that branch's first turn took it).
    pub fn set_aside_deny_note(&self, id: AsideId, denied: bool) -> DbResult<()> {
        self.db().execute(
            "UPDATE asides SET deny_note = ?2 WHERE id = ?1",
            params![id, i64::from(denied)],
        )?;
        Ok(())
    }

    /// True when a turn continuing from `reply` owes the deny note: `reply` is the reply of a btw
    /// branch whose btw had tool calls denied, and no live turn has taken the note (never, or the
    /// user node that took it was deleted since: migration 0026). Reads only; the turn takes it
    /// with [`Store::take_deny_note`] once its user node exists.
    pub fn deny_note_owed(&self, reply: NodeId) -> DbResult<bool> {
        self.db().query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM asides a WHERE {DENY_NOTE_OWED})"),
            [reply],
            |r| r.get(0),
        )
    }

    /// The turn of user node `user`, continuing from `reply`, carried the deny note
    /// ([`Store::deny_note_owed`]): it is taken, by `user`. False when nothing was owed.
    pub fn take_deny_note(&self, reply: NodeId, user: NodeId) -> DbResult<bool> {
        let n = self.db().execute(
            &format!(
                "UPDATE asides AS a SET deny_note = 2, deny_note_node = ?2 WHERE {DENY_NOTE_OWED}"
            ),
            params![reply, user],
        )?;
        Ok(n > 0)
    }

    pub fn aside_session(&self, id: AsideId) -> DbResult<Option<String>> {
        Ok(self
            .db()
            .query_row(
                "SELECT claude_session_id FROM asides WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// The last finished reply when the btw was asked: `aside.branch` hangs there.
    pub fn aside_fork(&self, id: AsideId) -> DbResult<Option<NodeId>> {
        Ok(self
            .db()
            .query_row("SELECT fork_node_id FROM asides WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }

    /// True when the btw is soft-deleted (`get_aside` still returns it, for restore).
    pub fn aside_deleted(&self, id: AsideId) -> DbResult<bool> {
        Ok(self
            .db()
            .query_row(
                "SELECT deleted_at IS NOT NULL FROM asides WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// Writes the mutable fields (status, content) of `a`. If that fails it is kept in memory and
    /// written with the next save that works, like a node.
    pub fn save_aside(&self, a: &Aside) -> DbResult<()> {
        let db = self.db();
        let saved = save_aside_on(&db, a);
        self.live_asides().remove(&a.id);
        if saved.is_ok() {
            self.late().asides.remove(&a.id);
            self.save_late(&db);
        } else {
            self.late().asides.insert(a.id, a.clone());
        }
        saved
    }

    /// `a` as it should have been saved last, with the text since. Call with `conn` held.
    fn overlay_aside(&self, mut a: Aside) -> Aside {
        if let Some(late) = self.late().asides.get(&a.id) {
            a.status = late.status;
            a.content.clone_from(&late.content);
        }
        if let Some(text) = self.live_asides().get(&a.id) {
            a.content.text.clone_from(text);
        }
        a
    }

    pub fn get_aside(&self, id: AsideId) -> DbResult<Option<Aside>> {
        let db = self.db();
        let a = db
            .query_row(
                &format!("{ASIDE_SELECT} WHERE id = ?1 AND status != 'internal'"),
                [id],
                aside_from_row,
            )
            .optional()?;
        Ok(a.map(|a| self.overlay_aside(a)))
    }

    /// Newest first, deleted and internal ones left out.
    pub fn list_asides(&self, project_id: ProjectId) -> DbResult<Vec<Aside>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{ASIDE_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL AND status != 'internal' ORDER BY id DESC"
        ))?;
        stmt.query_map([project_id], aside_from_row)?
            .map(|a| a.map(|a| self.overlay_aside(a)))
            .collect()
    }

    /// Stamps `deleted_at`; false when it already was.
    pub fn soft_delete_aside(&self, id: AsideId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE asides SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL AND status != 'internal'",
            params![id, now_ms()],
        )? > 0)
    }

    pub fn restore_aside(&self, id: AsideId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE asides SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL AND status != 'internal'",
            [id],
        )? > 0)
    }

    /// Startup recovery, like nodes: an aside still `streaming` lost its process with the daemon.
    pub fn fail_streaming_asides(&self) -> DbResult<usize> {
        let stuck: Vec<Aside> = {
            let db = self.db();
            let mut stmt = db.prepare(&format!("{ASIDE_SELECT} WHERE status = 'streaming'"))?;
            stmt.query_map([], aside_from_row)?
                .collect::<DbResult<_>>()?
        };
        for mut a in stuck.iter().cloned() {
            a.status = NodeStatus::Error;
            a.content.error = Some("daemon restarted mid-answer".into());
            a.content.end = Some(clerse_protocol::EndReason::DaemonRestarted);
            self.save_aside(&a)?;
        }
        Ok(stuck.len())
    }

    // ---------- views ----------

    pub fn insert_view(
        &self,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        linked_id: Option<NodeId>,
        state: ViewState,
        item: ViewItem,
    ) -> DbResult<View> {
        let now = now_ms();
        let db = self.db();
        db.execute(
            "INSERT INTO views (project_id, node_id, linked_id, state, item_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![project_id, node_id, linked_id, enum_str(&state), to_json(&item), now],
        )?;
        Ok(View {
            id: db.last_insert_rowid(),
            project_id,
            node_id,
            linked_id,
            state,
            item,
            place: None,
            call: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// A View that is not deleted.
    pub fn get_view(&self, id: ViewId) -> DbResult<Option<View>> {
        let db = self.db();
        let mut view = db
            .query_row(
                &format!("{VIEW_SELECT} WHERE id = ?1 AND deleted_at IS NULL"),
                [id],
                view_from_row,
            )
            .optional()?;
        if let Some(v) = &mut view {
            v.call = hidden_call(&db, &v.item)?;
        }
        Ok(view)
    }

    /// Oldest first, deleted ones left out.
    pub fn list_views(&self, project_id: ProjectId) -> DbResult<Vec<View>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{VIEW_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL ORDER BY id"
        ))?;
        stmt.query_map([project_id], view_from_row)?
            .map(|v| {
                let mut v = v?;
                v.call = hidden_call(&db, &v.item)?;
                Ok(v)
            })
            .collect()
    }

    /// Writes the mutable fields (link, state, item, place) and stamps `updated_at` on `v`, and
    /// the `call` its item has now.
    pub fn save_view(&self, v: &mut View) -> DbResult<()> {
        v.updated_at = now_ms();
        let db = self.db();
        v.call = hidden_call(&db, &v.item)?;
        db.execute(
            "UPDATE views SET linked_id = ?2, state = ?3, item_json = ?4, place_json = ?5,
                    updated_at = ?6 WHERE id = ?1",
            params![
                v.id,
                v.linked_id,
                enum_str(&v.state),
                to_json(&v.item),
                v.place.as_ref().map(to_json),
                v.updated_at
            ],
        )?;
        Ok(())
    }

    /// Stamps `deleted_at`; false when unknown or already deleted.
    pub fn soft_delete_view(&self, id: ViewId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE views SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now_ms()],
        )? > 0)
    }

    pub fn restore_view(&self, id: ViewId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE views SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL",
            [id],
        )? > 0)
    }

    // ---------- events & settings ----------

    pub fn insert_event(&self, node_id: Option<NodeId>, kind: &str, payload: &str) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO events (node_id, kind, payload_json, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![node_id, kind, payload, now_ms()],
        )?;
        Ok(())
    }

    /// (control_request payload, permission_resolved payload) pairs for requests resolved at or
    /// after `since`, newest first: what the permission bridge already logs, joined on
    /// `request_id`. Auto-allows have no control_request row, so they are not here.
    pub fn resolved_permissions(
        &self,
        since: i64,
        limit: usize,
    ) -> DbResult<Vec<(String, String)>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT MAX(q.id), q.payload_json, r.payload_json FROM events r
             JOIN events q ON q.kind = 'control_request' AND q.id < r.id
              AND json_extract(q.payload_json, '$.request_id') = json_extract(r.payload_json, '$.request_id')
             WHERE r.kind = 'permission_resolved' AND r.created_at >= ?1
             GROUP BY r.id ORDER BY r.id DESC LIMIT ?2",
        )?;
        stmt.query_map(params![since, limit as i64], |r| Ok((r.get(1)?, r.get(2)?)))?
            .collect()
    }

    pub fn get_setting(&self, scope: &str, key: &str) -> DbResult<Option<Value>> {
        let raw: Option<String> = self
            .db()
            .prepare_cached("SELECT value_json FROM settings WHERE scope = ?1 AND key = ?2")?
            .query_row([scope, key], |r| r.get(0))
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    /// Puts what `scope` has as `key` out of the way, as `<key>_unread:<at>`: it does not read, and
    /// the next one stored would be written over it. False: there is none.
    pub fn set_setting_aside(&self, scope: &str, key: &str, at: i64) -> DbResult<bool> {
        let moved = self.db().execute(
            "UPDATE settings SET key = key || '_unread:' || ?3 WHERE scope = ?1 AND key = ?2",
            params![scope, key, at],
        )?;
        Ok(moved > 0)
    }

    /// `key` in every scope that has it: `(scope, value)`.
    pub fn settings_named(&self, key: &str) -> DbResult<Vec<(String, Value)>> {
        let db = self.db();
        let mut q = db.prepare("SELECT scope, value_json FROM settings WHERE key = ?1")?;
        let rows = q.query_map([key], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let read = |(scope, raw): (String, String)| Some((scope, serde_json::from_str(&raw).ok()?));
        Ok(rows
            .collect::<DbResult<Vec<_>>>()?
            .into_iter()
            .filter_map(read)
            .collect())
    }

    pub fn set_setting(&self, scope: &str, key: &str, value: &Value) -> DbResult<()> {
        set_setting_on(&self.db(), scope, key, value)
    }
}

const NODE_SELECT: &str = "SELECT id, project_id, parent_id, role, status, content_json,
    claude_session_id, x, y, created_at, session_epoch,
    (SELECT we.session_epoch FROM window_epochs we WHERE we.window_head = nodes.id), account_id,
    resend_of, replaced, agent_id FROM nodes";

/// The deleted branches of project `?1`, with all under them.
const GONE: &str = "WITH RECURSIVE gone(id) AS (
    SELECT id FROM nodes WHERE project_id = ?1 AND deleted_at IS NOT NULL
    UNION SELECT n.id FROM nodes n JOIN gone g ON n.parent_id = g.id)";

const ASIDE_SELECT: &str = "SELECT id, project_id, node_id, status, question, content_json,
    created_at, branch_node_id, account_id FROM asides";

const VIEW_SELECT: &str = "SELECT id, project_id, node_id, linked_id, state, item_json,
    created_at, updated_at, place_json FROM views";

/// [`View::call`]: the tool call `item` shows, when its reply is in a deleted branch.
fn hidden_call(db: &Connection, item: &ViewItem) -> DbResult<Option<ToolCall>> {
    let (Some(node), Some(call)) = (item.node_id, &item.tool_use_id) else {
        return Ok(None);
    };
    if !is_hidden_db(db, node)? {
        return Ok(None);
    }
    let node = db
        .query_row(
            &format!("{NODE_SELECT} WHERE id = ?1"),
            [node],
            node_from_row,
        )
        .optional()?;
    Ok(node.and_then(|n| n.content.tools.into_iter().find(|t| t.id == *call)))
}

fn view_from_row(r: &Row) -> DbResult<View> {
    let bad = |i: usize, e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    };
    let state: String = r.get(4)?;
    let item: String = r.get(5)?;
    let place: Option<String> = r.get(8)?;
    Ok(View {
        id: r.get(0)?,
        project_id: r.get(1)?,
        node_id: r.get(2)?,
        linked_id: r.get(3)?,
        state: serde_json::from_value(Value::String(state)).map_err(|e| bad(4, e))?,
        item: serde_json::from_str(&item).map_err(|e| bad(5, e))?,
        place: place
            .map(|p| serde_json::from_str(&p).map_err(|e| bad(8, e)))
            .transpose()?,
        call: None, // the caller's (`hidden_call`)
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

fn aside_from_row(r: &Row) -> DbResult<Aside> {
    let bad = |i: usize, e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    };
    let status: String = r.get(3)?;
    let content: String = r.get(5)?;
    Ok(Aside {
        id: r.get(0)?,
        project_id: r.get(1)?,
        node_id: r.get(2)?,
        status: serde_json::from_value(Value::String(status)).map_err(|e| bad(3, e))?,
        question: r.get(4)?,
        account_id: r.get(8)?,
        content: serde_json::from_str(&content).map_err(|e| bad(5, e))?,
        created_at: r.get(6)?,
        branch_node_id: r.get(7)?,
    })
}

/// (row's node, tasks, note) of the nearest ancestor-or-self of `node` with a plan row. Above a chat
/// that `/clear` made of a branch it goes on, as [`Store::context`]: the CLI has that task list still.
type PlanRow = (NodeId, Vec<PlanTask>, Option<String>);

fn plan_at(db: &Connection, node: NodeId, account: Option<AccountId>) -> DbResult<Option<PlanRow>> {
    db.query_row(
        "WITH RECURSIVE up(id, epoch, depth) AS (
             SELECT id, session_epoch, 0 FROM nodes
             WHERE id = ?1 AND (?2 IS NULL OR role = 'user' OR account_id = ?2)
             UNION ALL SELECT p.id, p.session_epoch, up.depth + 1
             FROM nodes c JOIN up ON c.id = up.id
             JOIN nodes p ON p.id = COALESCE(c.parent_id,
                 (SELECT made_from FROM nodes WHERE id = COALESCE(c.resend_of, c.id)))
             WHERE p.session_epoch = up.epoch
               AND (?2 IS NULL OR p.role = 'user' OR p.account_id = ?2))
         SELECT pl.node_id, pl.tasks_json, pl.note FROM plans pl JOIN up ON pl.node_id = up.id
         ORDER BY up.depth LIMIT 1",
        params![node, account],
        |r| {
            let json: String = r.get(1)?;
            let tasks = serde_json::from_str(&json).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, e.into())
            })?;
            Ok((r.get(0)?, tasks, r.get(2)?))
        },
    )
    .optional()
}

/// A turn ended with approvals nobody answered: they become `cancelled`. Resolved at the
/// time of the call (daemon clock), never before the request.
pub fn cancel_pending(c: &mut NodeContent) {
    let now = now_ms();
    for p in c
        .tools
        .iter_mut()
        .filter_map(|t| t.permission.as_mut())
        .filter(|p| p.outcome == PermissionOutcome::Pending)
    {
        p.outcome = PermissionOutcome::Cancelled;
        p.resolved_at = Some(now.max(p.requested_at));
    }
}

/// The chat of the project `node` is in, by its head ([`Node::toward_chat`]). In an agent's own chat:
/// the one that agent was started in, however many agents that goes through.
fn chat_of(db: &Connection, node: NodeId) -> DbResult<NodeId> {
    let mut at = node;
    loop {
        let head = chat_head(db, at)?;
        at = match head.content.agent_id {
            Some(agent) => db.query_row(
                "SELECT parent_node_id FROM agents WHERE id = ?1",
                [agent],
                |r| r.get(0),
            )?,
            None => return Ok(head.id),
        };
    }
}

/// The head of the chat `node` is in, by [`Node::toward_chat`]. Only a node with neither a parent
/// nor a first attempt is read whole: just that one's content can say where to go on.
fn chat_head(db: &Connection, node: NodeId) -> DbResult<Node> {
    let mut up =
        db.prepare_cached("SELECT COALESCE(parent_id, resend_of) FROM nodes WHERE id = ?1")?;
    let mut whole = db.prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?;
    let mut at = node;
    loop {
        if let Some(next) = up.query_row([at], |r| r.get(0))? {
            at = next;
            continue;
        }
        let n = whole.query_row([at], node_from_row)?;
        match n.toward_chat() {
            Some(next) => at = next,
            None => return Ok(n),
        }
    }
}

/// [`Store::insert_node_as`] in the caller's transaction.
fn insert_node_on(
    db: &Connection,
    account: Option<AccountId>,
    project_id: ProjectId,
    parent_id: Option<NodeId>,
    role: Role,
    status: NodeStatus,
    mut content: NodeContent,
) -> DbResult<Node> {
    let now = now_ms();
    let account_id = match (account, parent_id) {
        (Some(a), _) => a,
        (None, Some(p)) => account_of(db, p)?,
        (None, None) => FIRST_ACCOUNT,
    };
    if let Some(of) = content.resend_of {
        let first = attempts::first_attempt(db, of)?;
        attempts::replace_all(db, first)?;
        content.resend_of = Some(first);
    }
    if let (None, Some(beside)) = (
        content.agent_id,
        parent_id.or(content.resend_of).or(content.branch_of),
    ) {
        content.agent_id = db
            .query_row("SELECT agent_id FROM nodes WHERE id = ?1", [beside], |r| {
                r.get(0)
            })
            .optional()?
            .flatten();
    }
    db.execute(
        "INSERT INTO nodes (project_id, parent_id, role, status, content_json, created_at, updated_at, session_epoch, account_id, resend_of, agent_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, ?9, ?10)",
        params![
            project_id,
            parent_id,
            enum_str(&role),
            enum_str(&status),
            to_json(&content),
            now,
            content.session_epoch as i64,
            account_id,
            content.resend_of,
            content.agent_id
        ],
    )?;
    Ok(Node {
        id: db.last_insert_rowid(),
        project_id,
        parent_id,
        role,
        status,
        content,
        account_id,
        claude_session_id: None,
        x: 0.0,
        y: 0.0,
        created_at: now,
    })
}

/// The open stretch of thinking, if there is one, is over since `at`.
pub fn end_thinking(c: &mut NodeContent, at: i64) {
    if let Some(open) = (c.thinking.last_mut()).filter(|t| t.finished_at.is_none()) {
        open.finished_at = Some(at.max(open.started_at));
    }
}

/// Refuse, untouched, a file that holds a database Clerse v0.2.0 did not make: a v0.1.0 one (its
/// data is not read, ADR 0027) or another program's. A new, empty file is fine.
fn refuse_foreign(conn: &Connection, path: &Path) -> DbResult<()> {
    let id: i64 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let empty: bool =
        conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM sqlite_schema)", [], |r| {
            r.get(0)
        })?;
    if empty || id == APPLICATION_ID {
        return Ok(());
    }
    Err(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_NOTADB),
        Some(format!(
            "{} is not a Clerse v0.2.0 database (v0.1.0 data is not read); it was left as it is",
            path.display()
        )),
    ))
}

fn schema_version(conn: &Connection) -> DbResult<i64> {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
}

/// Refuse, untouched, a database that has run migrations this build does not have: its queries
/// could fail on the newer schema or write rows the newer version misreads. Else its version.
fn refuse_newer(conn: &Connection, path: &Path, known: usize) -> DbResult<usize> {
    let version = schema_version(conn)?;
    if let Ok(v) = usize::try_from(version)
        && v <= known
    {
        return Ok(v);
    }
    let part = |p: &Path| p.file_name().unwrap_or_default().display().to_string();
    let back = backup::newest(path, known).map_or_else(String::new, |copy| {
        format!(
            " Or go back to the copy made before the upgrade: move {db}, {db}-wal and {db}-shm out \
             of {}, then copy {} to {db}.",
            path.parent().unwrap_or(path).display(),
            part(&copy),
            db = part(path),
        )
    });
    Err(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_SCHEMA),
        Some(format!(
            "{} was upgraded by a newer Clerse (schema {version}, this version knows {known}). \
             Install that version again.{back}",
            path.display()
        )),
    ))
}

/// Run the migrations `user_version` says are pending, each in its own transaction. The caller
/// has refused a version newer than `migrations` ([`refuse_newer`]).
///
/// Foreign keys are OFF while they run (the pragma is a no-op inside a transaction, so the caller
/// turns them on again after the loop): SQLite refuses some schema changes while they are on, such
/// as adding a `NOT NULL REFERENCES` column with a default. So each migration checks the
/// keys itself before it commits, and is refused if it left a dangling key that was not there
/// before it ran (one already there, from before foreign keys were checked, is not its doing).
/// "Not there" compares the dangling rows themselves (table, rowid, parent, key), not their
/// number: a migration that mends one and breaks another is refused too. A migration that gave
/// an old dangling row a new rowid would be refused as well, which errs on the safe side.
fn migrate(conn: &Connection, migrations: &[&str]) -> DbResult<()> {
    /// One `PRAGMA foreign_key_check` row: table, rowid (none for a WITHOUT ROWID table), parent
    /// table, foreign key index.
    type Dangling = std::collections::BTreeSet<(String, Option<i64>, String, i64)>;
    fn dangling(db: &Connection) -> DbResult<Dangling> {
        let mut stmt = db.prepare("PRAGMA foreign_key_check")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect()
    }
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let version = schema_version(conn)?;
    for (i, sql) in migrations.iter().enumerate().skip(version as usize) {
        let tx = conn.unchecked_transaction()?;
        let before = dangling(&tx)?;
        tx.execute_batch(sql)?;
        let after = dangling(&tx)?;
        if let Some((table, rowid, parent, _)) = after.difference(&before).next() {
            let row = rowid.map_or_else(|| "?".to_owned(), |r| r.to_string());
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY),
                Some(format!(
                    "migration {} left a dangling foreign key: {table} row {row} -> {parent}",
                    i + 1
                )),
            ));
        }
        tx.pragma_update(None, "user_version", i as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

const PROJECT_COLS: &str = "id, path, name, created_at, collection_id, state, restored_at";

fn save_aside_on(db: &Connection, a: &Aside) -> DbResult<()> {
    db.execute(
        "UPDATE asides SET status = ?2, content_json = ?3, updated_at = ?4 WHERE id = ?1",
        params![a.id, enum_str(&a.status), to_json(&a.content), now_ms()],
    )?;
    Ok(())
}

fn why_unsaved(db: &Connection, e: &rusqlite::Error) -> String {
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

fn set_setting_on(db: &Connection, scope: &str, key: &str, value: &Value) -> DbResult<()> {
    db.execute(
        "INSERT INTO settings (scope, key, value_json) VALUES (?1, ?2, ?3)
         ON CONFLICT (scope, key) DO UPDATE SET value_json = excluded.value_json",
        params![scope, key, value.to_string()],
    )?;
    Ok(())
}

/// Marks `head` as the head of its own window, in `mode` ([`Store::is_marked_window_head`]).
fn mark_head_on(db: &Connection, head: NodeId, mode: PermissionMode) -> DbResult<()> {
    let (scope, mode) = (format!("window:{head}"), serde_json::json!(mode));
    set_setting_on(db, &scope, "permission_mode", &mode)
}

fn set_aside_branch_on(db: &Connection, id: AsideId, node: NodeId) -> DbResult<()> {
    db.execute(
        "UPDATE asides SET branch_node_id = ?2 WHERE id = ?1",
        params![id, node],
    )?;
    Ok(())
}

fn save_node_on(db: &Connection, node: &Node) -> DbResult<()> {
    db.execute(
        "UPDATE nodes SET status = ?2, content_json = ?3, claude_session_id = ?4, updated_at = ?5,
             account_id = ?6
         WHERE id = ?1",
        params![
            node.id,
            enum_str(&node.status),
            to_json(&node.content),
            node.claude_session_id,
            now_ms(),
            node.account_id
        ],
    )?;
    Ok(())
}

fn project_from_row(r: &Row) -> DbResult<Project> {
    let state: String = r.get(5)?;
    Ok(Project {
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        created_at: r.get(3)?,
        collection_id: r.get(4)?,
        state: serde_json::from_value(Value::String(state)).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
        })?,
        restored_at: r.get(6)?,
    })
}

/// The account of node `id`; [`FIRST_ACCOUNT`] when there is no such node.
fn account_of(db: &Connection, id: NodeId) -> DbResult<AccountId> {
    let a = db
        .query_row("SELECT account_id FROM nodes WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(a.unwrap_or(FIRST_ACCOUNT))
}

/// The replies of project `?1` that run, oldest first. They are few: whether one is deleted is looked up
/// from it, not by a walk down from every deleted message.
const RUNNING: &str = "SELECT id, created_at FROM nodes
     WHERE project_id = ?1 AND status = 'streaming' ORDER BY created_at";

/// True when `id` or one of its ancestors is soft-deleted.
fn is_hidden_db(db: &Connection, id: NodeId) -> DbResult<bool> {
    db.query_row(
        "WITH RECURSIVE up(id) AS (
             SELECT ?1 UNION ALL SELECT n.parent_id FROM nodes n JOIN up ON n.id = up.id
             WHERE n.parent_id IS NOT NULL)
         SELECT EXISTS(SELECT 1 FROM nodes WHERE id IN up AND deleted_at IS NOT NULL)",
        [id],
        |r| r.get(0),
    )
}

/// Column `i`, the wire name of a unit enum ([`enum_str`]).
fn enum_from_row<T: serde::de::DeserializeOwned>(r: &Row, i: usize) -> DbResult<T> {
    use serde::de::IntoDeserializer;
    let name: serde::de::value::StrDeserializer<'_, serde::de::value::Error> =
        r.get_ref(i)?.as_str()?.into_deserializer();
    T::deserialize(name).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    })
}

/// [`Store::path`]'s query, run once per message.
const PATH_STEP: &str = "SELECT parent_id, id, COALESCE(resend_of, id), role, status, account_id,
    session_epoch, claude_session_id IS NOT NULL FROM nodes WHERE id = ?1";

fn step_from_row(r: &Row) -> DbResult<Step> {
    Ok(Step {
        id: r.get(1)?,
        first: r.get(2)?,
        role: enum_from_row(r, 3)?,
        status: enum_from_row(r, 4)?,
        account_id: r.get(5)?,
        session_epoch: r.get(6)?,
        has_session: r.get(7)?,
    })
}

fn node_from_row(r: &Row) -> DbResult<Node> {
    // Parsed where SQLite has it: a copy of each message is what reading a chat would cost most.
    let mut content: NodeContent = serde_json::from_str(r.get_ref(5)?.as_str()?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    content.session_epoch = r.get::<_, i64>(10)? as u32;
    content.window_session_epoch = r.get::<_, Option<i64>>(11)?.map(|v| v as u32);
    content.resend_of = r.get(13)?;
    content.replaced = r.get(14)?;
    content.agent_id = r.get(15)?;
    Ok(Node {
        id: r.get(0)?,
        project_id: r.get(1)?,
        parent_id: r.get(2)?,
        role: enum_from_row(r, 3)?,
        status: enum_from_row(r, 4)?,
        content,
        account_id: r.get(12)?,
        claude_session_id: r.get(6)?,
        x: r.get(7)?,
        y: r.get(8)?,
        created_at: r.get(9)?,
    })
}

/// The snake_case wire name of a unit enum (`Role`, `NodeStatus`), so DB text == protocol text.
fn enum_str<T: serde::Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => s,
        _ => unreachable!("unit enums serialize to strings"),
    }
}

fn to_json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("protocol types always serialize")
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::AgentStatus;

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
        }
    }

    #[test]
    fn patch_node_edits_on_the_row_as_it_is_so_two_writers_keep_both_fields() {
        // Each writer used to save its own stale copy of the whole row.
        let dir = tempfile::tempdir().unwrap();
        let s = std::sync::Arc::new(Store::open(&dir.path().join("t.db")).unwrap());
        let p = s.add_project("/x", "x").unwrap();
        let n = s
            .insert_node(
                p.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        let (a, b) = (s.clone(), s.clone());
        let id = n.id;
        let t1 = std::thread::spawn(move || {
            for i in 0..200 {
                let _ = a.patch_node(id, |n| {
                    n.content.title = Some(format!("t{i}"));
                    Ok::<(), ()>(())
                });
            }
        });
        let t2 = std::thread::spawn(move || {
            for i in 0..200 {
                let _ = b.patch_node(id, |n| {
                    n.content.collection = Some(format!("c{i}"));
                    Ok::<(), ()>(())
                });
            }
        });
        t1.join().unwrap();
        t2.join().unwrap();
        let got = s.get_node(id).unwrap().unwrap();
        assert_eq!(got.content.title.as_deref(), Some("t199"));
        assert_eq!(got.content.collection.as_deref(), Some("c199"));
        // A closure error writes nothing; a missing row is None.
        let r = s
            .patch_node(id, |n| {
                n.content.title = Some("never".into());
                Err("no")
            })
            .unwrap();
        assert_eq!(r.unwrap().unwrap_err(), "no");
        assert_eq!(
            s.get_node(id).unwrap().unwrap().content.title.as_deref(),
            Some("t199")
        );
        assert!(s.patch_node(999, |_| Ok::<(), ()>(())).unwrap().is_none());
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
        assert_eq!(s.agents(reply.id).unwrap(), [agent]);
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
        // Deleted after the cutoff: kept.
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
        // A View pointing at a purged branch stays, unlinked; a deleted View is gone.
        let v = s.get_view(view_on_a2.id).unwrap().unwrap();
        assert_eq!((v.node_id, v.linked_id), (None, None));
        assert!(!s.restore_view(old_view.id).unwrap());
        assert!(s.get_view(old_view.id).unwrap().is_none());
    }

    /// A turn asks these of its chat several times. They go by columns: reading every message whole
    /// each time made each send slower than the one before.
    #[test]
    fn a_turns_walks_do_not_read_the_messages_on_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        let mut ids: Vec<NodeId> = vec![];
        for role in [Role::User, Role::Assistant].repeat(3) {
            let content = NodeContent::default();
            let n = s.insert_node(p.id, ids.last().copied(), role, NodeStatus::Done, content);
            ids.push(n.unwrap().id);
        }
        let (head, middle, tip) = (ids[0], ids[2], ids[5]);
        (s.db())
            .execute(
                "UPDATE nodes SET content_json = '1' WHERE id = ?1",
                [middle],
            )
            .unwrap();
        assert!(s.get_node(middle).is_err(), "cannot be read");

        assert_eq!(s.chat_head(tip).unwrap(), Some(head));
        assert_eq!(s.agents_chat(tip).unwrap(), head);
        assert_eq!(s.window_head(tip).unwrap(), Some(head));
        assert!(s.window_path(tip).unwrap().unwrap().stands);
        assert_eq!(s.window_line_ids(head).unwrap(), ids);
        assert_eq!(s.window_epoch(head).unwrap(), 0);
        assert_eq!(s.line_tip(head).unwrap(), Some(tip));
        let path = s.path(tip).unwrap();
        assert_eq!(path.iter().map(|s| s.id).collect::<Vec<_>>(), ids);
        assert_eq!(s.chat_head(99).unwrap(), None);
        assert_eq!(s.window_head(99).unwrap(), None);
    }

    #[test]
    fn nodes_one_at_a_time_are_the_visible_ones_in_tree_order() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap().id;
        let add = |parent, role| {
            let content = NodeContent::default();
            let n = s.insert_node(p, parent, role, NodeStatus::Streaming, content);
            n.unwrap().id
        };
        let first = add(None, Role::User);
        let other = add(None, Role::User);
        let reply = add(Some(first), Role::Assistant);
        let gone = add(Some(reply), Role::User);
        add(Some(gone), Role::Assistant);
        assert!(s.soft_delete_node(gone).unwrap());
        s.append_live_text(reply, "so far", "so far");

        let mut got = vec![];
        s.each_visible_node(p, |n| got.push(n)).unwrap();
        let ids: Vec<_> = got.iter().map(|n| n.id).collect();
        assert_eq!(ids, [first, reply, other]);
        assert_eq!(got[1].content.text, "so far", "what is not saved yet too");
    }

    #[test]
    fn migrations_run_once_and_nodes_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let s = Store::open(&path).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        assert_eq!(s.add_project("/x", "x").unwrap(), p);
        let root = s
            .insert_node(
                p.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        let mut a = s
            .insert_node(
                p.id,
                Some(root.id),
                Role::Assistant,
                NodeStatus::Streaming,
                NodeContent::default(),
            )
            .unwrap();
        a.content.text = "hi".into();
        s.save_node(&a).unwrap();
        drop(s);

        let s = Store::open(&path).unwrap(); // re-open: migrations must not re-run
        assert_eq!(s.fail_streaming_nodes().unwrap(), 1);
        let a2 = s.get_node(a.id).unwrap().unwrap();
        assert_eq!(a2.status, NodeStatus::Error);
        assert_eq!(a2.content.text, "hi");
        let path = s.path(a.id).unwrap();
        assert_eq!(
            path.iter().map(|s| s.id).collect::<Vec<_>>(),
            [root.id, a.id]
        );
        assert_eq!(path[1].status, NodeStatus::Error);
        assert!(s.path(99).unwrap().is_empty());
    }

    /// H8a fix: a restore (adding the folder again, a send) stamps `restored_at`; an active
    /// workspace is left alone, and an archive's undo (`update_project`) keeps the stamp it had,
    /// so `u` puts a canvas back where it was in Recent.
    #[test]
    fn restore_project_stamps_only_an_archived_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        assert_eq!(p.restored_at, None);
        assert_eq!(s.restore_project(p.id).unwrap(), Some((p.clone(), false)));
        assert_eq!(s.restore_project(99).unwrap(), None);

        s.update_project(p.id, None, Some(ItemState::Archived))
            .unwrap()
            .unwrap();
        let t0 = now_ms();
        let (back, changed) = s.restore_project(p.id).unwrap().unwrap();
        assert!(changed);
        assert_eq!(back.state, ItemState::Active);
        let stamp = back.restored_at.expect("stamped");
        assert!(stamp >= t0, "{stamp} < {t0}");
        assert_eq!(s.get_project(p.id).unwrap().unwrap(), back);

        // Archive and undo it: still the first restore's stamp.
        s.update_project(p.id, None, Some(ItemState::Archived))
            .unwrap()
            .unwrap();
        let (undone, _) = s
            .update_project(p.id, None, Some(ItemState::Active))
            .unwrap()
            .unwrap();
        assert_eq!(undone.restored_at, Some(stamp));
    }

    #[test]
    fn every_migration_file_is_applied() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let files = std::fs::read_dir(dir).unwrap().count();
        assert_eq!(files, MIGRATIONS.len());
    }

    #[test]
    fn a_v010_database_is_refused_and_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clerse.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE projects (id INTEGER PRIMARY KEY); INSERT INTO projects VALUES (7);
             PRAGMA user_version = 28;",
        )
        .unwrap();
        drop(conn);
        let before = std::fs::read(&path).unwrap();
        let Err(err) = Store::open(&path) else {
            panic!("a v0.1.0 database must not open");
        };
        assert!(err.to_string().contains("v0.1.0 data is not read"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    /// A database whose schema a newer Clerse upgraded, with that upgrade still in the `-wal` (its
    /// daemon was killed): refused, and neither file changes.
    #[test]
    fn a_newer_database_is_refused_and_left_as_it_is() {
        for version in [MIGRATIONS.len() as i64 + 1, -1] {
            let dir = tempfile::tempdir().unwrap();
            let live = dir.path().join("live.db");
            let newer = Store::open(&live).unwrap();
            newer
                .db()
                .pragma_update(None, "user_version", version)
                .unwrap();
            // Copied while open: closing it would empty the `-wal`.
            let files = ["", "-wal"].map(|end| dir.path().join(format!("canvas.db{end}")));
            std::fs::copy(&live, &files[0]).unwrap();
            std::fs::copy(dir.path().join("live.db-wal"), &files[1]).unwrap();
            let bytes = || files.each_ref().map(|f| std::fs::read(f).unwrap());
            let before = bytes();
            assert!(!before[1].is_empty(), "the upgrade is in the -wal");

            let Err(err) = Store::open(&files[0]) else {
                panic!("schema {version} must not open");
            };
            let said = format!("newer Clerse (schema {version}, this version knows 1)");
            assert!(err.to_string().contains(&said), "{err}");
            assert!(bytes() == before, "the files changed");
        }
    }

    /// The `EXPLAIN QUERY PLAN` detail lines of `sql`, with `arg` bound to `?1`.
    fn query_plan(db: &Connection, sql: &str, arg: &dyn rusqlite::ToSql) -> Vec<String> {
        db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map([arg], |r| r.get(3))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap()
    }

    #[test]
    fn the_tree_walks_and_the_session_lookup_use_an_index() {
        // One chat: question, reply in session "s", next question.
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("walks.db")).unwrap();
        s.db()
            .execute_batch(
                r#"INSERT INTO projects (id, path, name, created_at) VALUES (1, '/x', 'x', 0);
               INSERT INTO nodes (id, project_id, parent_id, role, status, content_json,
                                  claude_session_id, created_at, updated_at)
               VALUES (1, 1, NULL, 'user', 'done', '{"text":"q"}', NULL, 1, 1),
                      (2, 1, 1, 'assistant', 'done', '{"session_cost_usd":0.5}', 's', 2, 2),
                      (3, 1, 2, 'user', 'done', '{"text":"u"}', NULL, 3, 3);"#,
            )
            .unwrap();
        let line: Vec<NodeId> = s.window_line(1).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(line, [1, 2, 3]);
        assert_eq!(s.line_tip(3).unwrap(), Some(2));
        assert_eq!(s.session_cost_base("s").unwrap(), Some(0.5));
        assert_eq!(s.session_cost_base("other").unwrap(), None);

        // The SQL the store runs searches `nodes` by index; none of it scans the whole table.
        // Without the index each step of a walk is a full scan (BR1: 19 s for `window_head` on
        // a 2000-node chat in a 32k-node database).
        let db = s.db();
        for (sql, arg, index) in [
            (
                clear::WINDOW_CHILDREN,
                &1 as &dyn rusqlite::ToSql,
                "nodes_by_parent",
            ),
            (attempts::ATTEMPTS, &1, "nodes_by_first_attempt"),
            (attempts::STANDING, &1, "nodes_standing"),
            (SESSION_COST_BASE, &"s", "nodes_by_session"),
        ] {
            let plan = query_plan(&db, sql, arg);
            assert!(
                plan.iter().any(|l| l.contains(&format!("INDEX {index} "))),
                "{index} unused: {plan:?}\n{sql}"
            );
            assert!(
                plan.iter().all(|l| !l.starts_with("SCAN ")),
                "unexpected scan: {plan:?}\n{sql}"
            );
        }
    }

    #[test]
    fn a_project_runs_since_its_oldest_reply_that_is_not_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("runs.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        let running_reply = |at: i64| {
            let content = NodeContent::default;
            let (user, done, runs) = (Role::User, NodeStatus::Done, NodeStatus::Streaming);
            let root = s.insert_node(p, None, user, done, content()).unwrap().id;
            let reply = (s.insert_node(p, Some(root), Role::Assistant, runs, content())).unwrap();
            let sql = "UPDATE nodes SET created_at = ?2 WHERE id = ?1";
            s.db().execute(sql, [reply.id, at]).unwrap();
            (root, reply.id)
        };
        assert_eq!(s.running_since(p).unwrap(), None);
        let (_, newer) = running_reply(20);
        let (root, _) = running_reply(10);
        assert_eq!(s.running_since(p).unwrap(), Some(10));
        assert_eq!(s.running_since(p + 1).unwrap(), None, "another project");
        s.soft_delete_node(root).unwrap();
        assert_eq!(s.running_since(p).unwrap(), Some(20), "under a deleted one");
        s.soft_delete_node(newer).unwrap();
        assert_eq!(s.running_since(p).unwrap(), None);
    }

    #[test]
    fn a_btw_branch_owes_the_deny_note_once() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("fresh.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap();
        let node = |parent, role| {
            s.insert_node(p.id, parent, role, NodeStatus::Done, NodeContent::default())
                .unwrap()
                .id
        };
        let root = node(None, Role::User);
        let reply = node(Some(root), Role::Assistant);
        let branch = node(Some(reply), Role::User);
        let branch_reply = node(Some(branch), Role::Assistant);
        let aside = s.insert_aside(p.id, Some(reply), None, "q").unwrap();
        s.set_aside_branch(aside.id, branch).unwrap();
        let next = node(Some(branch_reply), Role::User);
        assert!(
            !s.take_deny_note(branch_reply, next).unwrap(),
            "no denials: no note"
        );
        s.set_aside_deny_note(aside.id, true).unwrap();
        assert!(
            !s.take_deny_note(reply, next).unwrap(),
            "only the branch's own reply takes it"
        );
        assert!(s.deny_note_owed(branch_reply).unwrap());
        assert!(
            s.deny_note_owed(branch_reply).unwrap(),
            "reading takes nothing"
        );
        assert!(s.take_deny_note(branch_reply, next).unwrap());
        assert!(!s.take_deny_note(branch_reply, next).unwrap(), "sent once");
        // A restarted btw with no denials, or `aside.branch` re-asking instead of resuming,
        // clears a pending note.
        s.set_aside_deny_note(aside.id, true).unwrap();
        s.set_aside_deny_note(aside.id, false).unwrap();
        assert!(
            !s.take_deny_note(branch_reply, next).unwrap(),
            "cleared: nothing owed"
        );
    }

    /// R-F2d: the note is owed again while the user node that took it is deleted, and taken again
    /// by a restore.
    #[test]
    fn a_deny_note_whose_turn_is_deleted_is_owed_again() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("c.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap();
        let node = |parent, role| {
            s.insert_node(p.id, parent, role, NodeStatus::Done, NodeContent::default())
                .unwrap()
                .id
        };
        let root = node(None, Role::User);
        let reply = node(Some(root), Role::Assistant);
        let branch = node(Some(reply), Role::User);
        let branch_reply = node(Some(branch), Role::Assistant);
        let aside = s.insert_aside(p.id, Some(reply), None, "q").unwrap();
        s.set_aside_branch(aside.id, branch).unwrap();
        s.set_aside_deny_note(aside.id, true).unwrap();
        let first = node(Some(branch_reply), Role::User);
        assert!(s.take_deny_note(branch_reply, first).unwrap());
        assert!(!s.deny_note_owed(branch_reply).unwrap());
        s.soft_delete_node(first).unwrap();
        assert!(
            s.deny_note_owed(branch_reply).unwrap(),
            "its turn was deleted"
        );
        s.restore_node(first).unwrap();
        assert!(!s.deny_note_owed(branch_reply).unwrap(), "restored: taken");
    }

    #[test]
    fn a_migration_that_leaves_a_dangling_key_is_refused_and_not_recorded() {
        // Migrations run with foreign keys off; each checks them before it commits.
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("m.db")).unwrap();
        let bad =
            "INSERT INTO nodes (project_id, role, status, content_json, created_at, updated_at)
                   VALUES (42, 'user', 'done', '{}', 1, 1);";
        let err = migrate(&conn, &[MIGRATIONS[0], bad]).unwrap_err();
        assert!(err.to_string().contains("nodes"), "{err}");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 1, "the bad migration rolled back");
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        // A dangling key that was there before a migration is not that migration's fault.
        conn.execute_batch(bad).unwrap();
        migrate(&conn, &[MIGRATIONS[0], "SELECT 1;"]).unwrap();
        // Review fix 6+7: the same number of dangling keys, but not the same ones (one mended,
        // one made) is still refused, and the error names the new one.
        let swap = "DELETE FROM nodes WHERE project_id = 42;
             INSERT INTO nodes (id, project_id, role, status, content_json, created_at, updated_at)
                    VALUES (7, 43, 'user', 'done', '{}', 1, 1);";
        let err = migrate(&conn, &[MIGRATIONS[0], "SELECT 1;", swap]).unwrap_err();
        assert!(err.to_string().contains("nodes row 7 -> projects"), "{err}");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 2, "the swap rolled back");
        // `Store::open` turns foreign keys back on once the migrations ran.
        let s = Store::open(&dir.path().join("fresh.db")).unwrap();
        let fk: i64 = s
            .db()
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
    }

    #[test]
    fn the_store_tracks_window_epochs_replaced_sessions_and_current_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clear.db")).unwrap();
        let p = s.add_project("/tmp/demo", "demo").unwrap();

        // Turn 1 in epoch 0: R -> A1 (session S1).
        let r = s
            .insert_node(
                p.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent {
                    text: "u1".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let mut a1 = s
            .insert_node(
                p.id,
                Some(r.id),
                Role::Assistant,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        a1.claude_session_id = Some("11111111-1111-1111-1111-111111111111".into());
        s.save_node(&a1).unwrap();

        assert_eq!(s.window_epoch(r.id).unwrap(), 0);
        assert_eq!(
            s.get_node(r.id)
                .unwrap()
                .unwrap()
                .content
                .window_session_epoch,
            None
        );
        assert!(
            s.current_window_sessions()
                .unwrap()
                .contains("11111111-1111-1111-1111-111111111111")
        );

        // Plan recorded on A1 in epoch 0.
        s.update_plan(a1.id, |tasks, _| {
            tasks.push(PlanTask {
                id: "1".into(),
                subject: "old step".into(),
                description: String::new(),
                active_form: None,
                status: clerse_protocol::TaskStatus::Pending,
            });
            true
        })
        .unwrap();
        assert!(s.plan_at(a1.id).unwrap().is_some());

        // Clear window R: epoch 0 -> 1, S1 queued for retention cleanup.
        s.clear_window(
            r.id,
            1,
            "/tmp/demo",
            &[(1, "11111111-1111-1111-1111-111111111111".into())],
            &[],
            1_000,
        )
        .unwrap();
        assert_eq!(s.window_epoch(r.id).unwrap(), 1);
        assert_eq!(
            s.get_node(r.id)
                .unwrap()
                .unwrap()
                .content
                .window_session_epoch,
            Some(1)
        );
        // S1 is no longer the current session of R.
        assert!(s.current_window_sessions().unwrap().is_empty());

        let replaced = s.list_replaced_sessions().unwrap();
        assert_eq!(replaced.len(), 1);
        assert_eq!(
            replaced[0].session_id,
            "11111111-1111-1111-1111-111111111111"
        );
        assert_eq!(replaced[0].cwd, "/tmp/demo");
        assert_eq!(replaced[0].replaced_at, 1_000);

        // Draft branch B from pre-clear A1 protects S1 while unsent!
        let b = s
            .insert_node(
                p.id,
                Some(a1.id),
                Role::User,
                NodeStatus::Draft,
                NodeContent {
                    session_epoch: 0,
                    ..Default::default()
                },
            )
            .unwrap();
        s.set_setting(
            &format!("window:{}", b.id),
            "permission_mode",
            &serde_json::json!("auto"),
        )
        .unwrap();
        assert!(
            s.current_window_sessions()
                .unwrap()
                .contains("11111111-1111-1111-1111-111111111111"),
            "unsent draft branch from A1 must protect A1's session"
        );

        // Turn 2 in window R (epoch 1): u2 -> a2 (session S2).
        let u2 = s
            .insert_node(
                p.id,
                Some(a1.id),
                Role::User,
                NodeStatus::Done,
                NodeContent {
                    text: "u2".into(),
                    session_epoch: 1,
                    ..Default::default()
                },
            )
            .unwrap();
        let mut a2 = s
            .insert_node(
                p.id,
                Some(u2.id),
                Role::Assistant,
                NodeStatus::Done,
                NodeContent {
                    session_epoch: 1,
                    ..Default::default()
                },
            )
            .unwrap();
        a2.claude_session_id = Some("22222222-2222-2222-2222-222222222222".into());
        s.save_node(&a2).unwrap();

        // Post-clear node does NOT inherit pre-clear plan; pre-clear node keeps its plan.
        assert!(s.plan_at(a2.id).unwrap().is_none());
        assert!(s.plan_at(a1.id).unwrap().is_some());

        // S2 is protected as R's current session.
        let current = s.current_window_sessions().unwrap();
        assert!(current.contains("22222222-2222-2222-2222-222222222222"));

        // Soft-deleting branch B releases S1 from current_window_sessions; purging B cleans
        // window_epochs without violating foreign keys.
        s.clear_window(b.id, 1, "/tmp/demo", &[], &[], 2_000)
            .unwrap();
        s.soft_delete_node(b.id).unwrap();
        assert!(
            !s.current_window_sessions()
                .unwrap()
                .contains("11111111-1111-1111-1111-111111111111")
        );
        s.purge_deleted(now_ms() + 10_000).unwrap();

        // Removing a replaced session row works cleanly, and direct upsert extends replaced_at.
        assert!(s.remove_replaced_session(replaced[0].id).unwrap());
        assert!(s.list_replaced_sessions().unwrap().is_empty());
        let rid = s
            .record_replaced_session(
                1,
                "33333333-3333-3333-3333-333333333333",
                "/tmp/demo",
                5_000,
            )
            .unwrap();
        let rows: Vec<ReplacedSession> = s.list_replaced_sessions().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, rid);
        assert_eq!(rows[0].replaced_at, 5_000);
        // Upserting with an older timestamp keeps the newer replaced_at (never shortens retention).
        s.record_replaced_session(
            1,
            "33333333-3333-3333-3333-333333333333",
            "/tmp/demo",
            1_000,
        )
        .unwrap();
        assert_eq!(s.list_replaced_sessions().unwrap()[0].replaced_at, 5_000);
        assert!(s.remove_replaced_session(rid).unwrap());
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

        // Purged node's settings rows are gone so a reused max node id cannot inherit Bypass.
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
        // Surviving node's settings stay intact.
        assert_eq!(
            s.get_setting(&root_win, "permission_mode").unwrap(),
            Some(serde_json::json!("auto"))
        );

        let reused = s
            .insert_node(
                p.id,
                Some(root.id),
                Role::User,
                NodeStatus::Done,
                Default::default(),
            )
            .unwrap();
        assert_eq!(reused.id, branch.id, "SQLite reuses purged max node id");
        assert!(
            s.get_setting(&format!("window:{}", reused.id), "permission_mode")
                .unwrap()
                .is_none()
        );
    }
}
