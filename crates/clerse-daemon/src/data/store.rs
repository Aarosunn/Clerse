//! SQLite persistence: projects and their collections, the node DAG, the event log, settings,
//! always-allowed tools.

use clerse_protocol::{
    Aside, AsideId, Attachment, AttachmentId, AttachmentInput, AttachmentRef, CollectionId,
    ItemState, Node, NodeContent, NodeId, NodeStatus, PermissionOutcome, PlanTask, Project,
    ProjectId, ProjectPatch, Role, View, ViewId, ViewItem, ViewState,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

mod allow_rules;
mod clear;
mod collections;
mod cost;
pub use clear::ReplacedSession;
pub use collections::{Outcome, Refusal};

/// Applied in order; `PRAGMA user_version` records how many have run. Append only.
const MIGRATIONS: &[&str] = &[
    include_str!("../../migrations/0001_init.sql"),
    include_str!("../../migrations/0002_finished_at.sql"),
    include_str!("../../migrations/0003_end_reason.sql"),
    include_str!("../../migrations/0004_attachments.sql"),
    include_str!("../../migrations/0005_asides.sql"),
    include_str!("../../migrations/0006_project_flags.sql"),
    include_str!("../../migrations/0007_resume_point.sql"),
    include_str!("../../migrations/0008_drop_plan_base.sql"),
    include_str!("../../migrations/0009_plans.sql"),
    include_str!("../../migrations/0010_aside_branch.sql"),
    include_str!("../../migrations/0011_soft_delete.sql"),
    include_str!("../../migrations/0012_aside_session.sql"),
    include_str!("../../migrations/0013_views.sql"),
    include_str!("../../migrations/0014_attachment_view.sql"),
    include_str!("../../migrations/0015_events_by_kind.sql"),
    include_str!("../../migrations/0016_aside_fork.sql"),
    include_str!("../../migrations/0017_trash_to_archive.sql"),
    include_str!("../../migrations/0018_collections.sql"),
    include_str!("../../migrations/0019_allow_rules.sql"),
    include_str!("../../migrations/0020_project_restored_at.sql"),
    include_str!("../../migrations/0021_session_clear.sql"),
    include_str!("../../migrations/0022_aside_deny_note.sql"),
    include_str!("../../migrations/0023_old_window_heads.sql"),
    include_str!("../../migrations/0024_deleted_seq.sql"),
    MARK_FORKED_OFF_HEADS,
    include_str!("../../migrations/0026_deny_note_node.sql"),
    include_str!("../../migrations/0027_tree_walk_indexes.sql"),
    include_str!("../../migrations/0028_view_items.sql"),
];

/// Marks every user child that the window rule's rule 4 classifies as forked off (an older
/// candidate sibling existed when it was made) a window head in Ask; idempotent, never loosens a
/// mode. Migration 0025 for old data; [`Store::purge_deleted`] runs it again before it removes
/// the deleted siblings rule 4 reads.
const MARK_FORKED_OFF_HEADS: &str = include_str!("../../migrations/0025_old_fork_heads.sql");

/// Btw `a` owes the turn continuing from reply `?1` the deny note: `?1` hangs off `a`'s branch,
/// and the note is pending, or was taken by a user node that is deleted or gone.
const DENY_NOTE_OWED: &str = "a.branch_node_id = (SELECT parent_id FROM nodes WHERE id = ?1)
    AND (a.deny_note = 1
      OR (a.deny_note = 2 AND a.deny_note_node IS NOT NULL AND NOT EXISTS (
            SELECT 1 FROM nodes t WHERE t.id = a.deny_note_node AND t.deleted_at IS NULL)))";

/// [`Store::session_cost_base`]'s query, run on every turn: uses the `nodes(claude_session_id)`
/// index (migration 0027).
const SESSION_COST_BASE: &str =
    "SELECT MAX(COALESCE(json_extract(content_json, '$.session_cost_usd'),
                         json_extract(content_json, '$.cost_usd')))
     FROM nodes WHERE claude_session_id = ?1";

/// [`Store::line_tip`]'s walk down `?1`'s first live, sent, non-btw children: one `nodes(parent_id)`
/// index search per step (migration 0027).
const LINE_TIP: &str = "WITH RECURSIVE line(id) AS (
         SELECT ?1
         UNION ALL
         SELECT (SELECT MIN(c.id) FROM nodes c
                 WHERE c.parent_id = line.id AND c.deleted_at IS NULL AND c.status != 'draft'
                   AND c.id NOT IN (SELECT branch_node_id FROM asides
                                    WHERE branch_node_id IS NOT NULL))
         FROM line WHERE line.id IS NOT NULL)
     SELECT MAX(n.id) FROM nodes n JOIN line ON n.id = line.id WHERE n.role = 'assistant'";

pub type DbResult<T> = rusqlite::Result<T>;

// ponytail: one connection behind a std Mutex, called straight from async code. Every query is
// tiny and local, so contention is not a concern for one user. Ceiling: a slow query (huge event
// log scan) would stall the tokio worker; upgrade to a pool + spawn_blocking if that ever shows up.
pub struct Store {
    conn: Mutex<Connection>,
    /// Text of streaming nodes newer than their row (deltas since the last save; backend item
    /// 11). Node reads overlay it, `save_node` drops it. Only touched while `conn` is held by
    /// readers and `save_node`, so a read never sees a row older than a dropped entry.
    live_text: Mutex<HashMap<NodeId, String>>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Store {
    pub fn open(path: &Path) -> DbResult<Store> {
        let conn = Connection::open(path)?;
        // WAL lets a second reader (sqlite3 CLI while debugging) look while the daemon writes.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?; // safe with WAL
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&conn, MIGRATIONS)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Store {
            conn: Mutex::new(conn),
            live_text: Mutex::default(),
        })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock leaves SQLite itself consistent; keep going.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn live(&self) -> MutexGuard<'_, HashMap<NodeId, String>> {
        self.live_text.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `delta` was added to streaming node `id`, whose text is now `whole`: kept in memory until
    /// the node's next `save_node`. Reads of the node see it at once; a daemon crash before that
    /// save loses it (a clean shutdown saves it, see [`Self::flush_live_text`]). Appends in place,
    /// so a long reply is not copied for every token.
    pub fn append_live_text(&self, id: NodeId, delta: &str, whole: &str) {
        match self.live().entry(id) {
            Entry::Occupied(mut e) => e.get_mut().push_str(delta),
            Entry::Vacant(e) => {
                e.insert(whole.to_owned());
            }
        }
    }

    /// Clean shutdown: write every in-memory text into its row.
    pub fn flush_live_text(&self) -> DbResult<()> {
        let ids: Vec<NodeId> = self.live().keys().copied().collect();
        for id in ids {
            if let Some(n) = self.get_node(id)? {
                self.save_node(&n)?;
            }
        }
        Ok(())
    }

    /// `n` with its in-memory text, if newer than the row. Call with `conn` held.
    fn overlay(&self, mut n: Node) -> Node {
        if let Some(t) = self.live().get(&n.id) {
            n.content.text.clone_from(t);
        }
        n
    }

    // ---------- plans ----------

    /// The plan at `node`: (tasks, note) of the nearest ancestor-or-self with a row.
    pub fn plan_at(&self, node: NodeId) -> DbResult<Option<(Vec<PlanTask>, Option<String>)>> {
        Ok(plan_at(&self.db(), node)?.map(|(_, tasks, note)| (tasks, note)))
    }

    /// The note of the plan at `node` (nearest ancestor-or-self row) and the node that row is of;
    /// cleared as it is read.
    pub fn take_plan_note(&self, node: NodeId) -> DbResult<Option<(NodeId, String)>> {
        let db = self.db();
        let Some((owner, _, Some(note))) = plan_at(&db, node)? else {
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
    /// inherited, without the ancestor's note.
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
        let mut tasks = plan_at(&db, node)?.map(|p| p.1).unwrap_or_default();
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

    pub fn insert_node(
        &self,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        role: Role,
        status: NodeStatus,
        content: NodeContent,
    ) -> DbResult<Node> {
        let now = now_ms();
        let db = self.db();
        db.execute(
            "INSERT INTO nodes (project_id, parent_id, role, status, content_json, created_at, updated_at, session_epoch)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
            params![
                project_id,
                parent_id,
                enum_str(&role),
                enum_str(&status),
                to_json(&content),
                now,
                content.session_epoch as i64
            ],
        )?;
        Ok(Node {
            id: db.last_insert_rowid(),
            project_id,
            parent_id,
            role,
            status,
            content,
            claude_session_id: None,
            x: 0.0,
            y: 0.0,
            created_at: now,
        })
    }

    /// Writes the mutable fields (status, content, session id) of `node`.
    pub fn save_node(&self, node: &Node) -> DbResult<()> {
        let db = self.db();
        save_node_on(&db, node)?;
        self.live().remove(&node.id);
        Ok(())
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
        let before = (
            node.status,
            node.content.clone(),
            node.claude_session_id.clone(),
        );
        if let Err(e) = f(&mut node) {
            return Ok(Some(Err(e)));
        }
        if before
            != (
                node.status,
                node.content.clone(),
                node.claude_session_id.clone(),
            )
        {
            save_node_on(&db, &node)?;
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

    /// The largest cumulative `total_cost_usd` any node of session `sid` recorded. A session
    /// continued by a live process, or forked from one, carries the whole session's total (spike:
    /// even past a `--resume-session-at` cut), so a turn's own cost is its total minus this.
    pub fn session_cost_base(&self, sid: &str) -> DbResult<f64> {
        Ok(self
            .db()
            .query_row(SESSION_COST_BASE, [sid], |r| r.get::<_, Option<f64>>(0))?
            .unwrap_or(0.0))
    }

    pub fn get_node(&self, id: NodeId) -> DbResult<Option<Node>> {
        let db = self.db();
        let n = db
            .query_row(&format!("{NODE_SELECT} WHERE id = ?1"), [id], node_from_row)
            .optional()?;
        Ok(n.map(|n| self.overlay(n)))
    }

    /// The project's nodes minus deleted branches (a stamped node and its whole subtree).
    /// Unordered; callers order with `clerse_protocol::preorder`.
    pub fn list_visible_nodes(&self, project_id: ProjectId) -> DbResult<Vec<Node>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "WITH RECURSIVE gone(id) AS (
                 SELECT id FROM nodes WHERE project_id = ?1 AND deleted_at IS NOT NULL
                 UNION SELECT n.id FROM nodes n JOIN gone g ON n.parent_id = g.id)
             {NODE_SELECT} WHERE project_id = ?1 AND id NOT IN gone"
        ))?;
        stmt.query_map([project_id], node_from_row)?
            .map(|n| n.map(|n| self.overlay(n)))
            .collect()
    }

    /// When the project's oldest `streaming` node outside deleted branches was made (what
    /// `project_activity` carries), or None when none streams.
    pub fn running_since(&self, project_id: ProjectId) -> DbResult<Option<i64>> {
        self.db().query_row(
            "WITH RECURSIVE gone(id) AS (
                 SELECT id FROM nodes WHERE project_id = ?1 AND deleted_at IS NOT NULL
                 UNION SELECT n.id FROM nodes n JOIN gone g ON n.parent_id = g.id)
             SELECT MIN(created_at) FROM nodes
             WHERE project_id = ?1 AND status = 'streaming' AND id NOT IN gone",
            [project_id],
            |r| r.get(0),
        )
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

    /// The newest assistant node on `id`'s own line: from `id` down through each node's
    /// lowest-id live child that is not a btw's branch (the chain its window draws), drafts and
    /// deleted branches left out. Where a btw's plan tick shows (each branch its own plan, spec 10).
    /// `None` when there is none.
    /// ponytail: follows the first child; a retry (`resend_of`, drawn in its original's place)
    /// or a `b` fork that happens to be the first child is followed like a continuation.
    /// Upgrade: mirror the UI's `threads` (resends, `ui.fork_heads`) if ticks land on them.
    pub fn line_tip(&self, id: NodeId) -> DbResult<Option<NodeId>> {
        self.db().query_row(LINE_TIP, [id], |r| r.get(0))
    }

    /// True when `id` or one of its ancestors is deleted.
    pub fn is_hidden(&self, id: NodeId) -> DbResult<bool> {
        is_hidden_db(&self.db(), id)
    }

    /// Stamps `deleted_at`, and `deleted_seq` with the highest node id so far (the window rule
    /// orders a deletion against node creation by it, migration 0024); false when it already was.
    pub fn soft_delete_node(&self, id: NodeId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE nodes SET deleted_at = ?2, deleted_seq = (SELECT MAX(id) FROM nodes)
             WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now_ms()],
        )? > 0)
    }

    /// Clears `deleted_at` and `deleted_seq`; false when it was not set.
    pub fn restore_node(&self, id: NodeId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE nodes SET deleted_at = NULL, deleted_seq = NULL
             WHERE id = ?1 AND deleted_at IS NOT NULL",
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
                 UNION SELECT n.id FROM nodes n JOIN sub ON n.parent_id = sub.id)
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
             UPDATE views SET linked_id = NULL WHERE linked_id IN purge;",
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

    /// Ancestors of `id`, root first, excluding `id` itself.
    pub fn ancestors(&self, id: NodeId) -> DbResult<Vec<Node>> {
        let mut chain = Vec::new();
        let mut cur = self.get_node(id)?.and_then(|n| n.parent_id);
        while let Some(pid) = cur {
            let Some(n) = self.get_node(pid)? else { break };
            cur = n.parent_id;
            chain.push(n);
        }
        chain.reverse();
        Ok(chain)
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

    pub fn get_attachment(&self, id: AttachmentId) -> DbResult<Option<Attachment>> {
        self.db()
            .query_row(
                "SELECT id, kind, name, media_type, size, data FROM attachments WHERE id = ?1",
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
        fork_node_id: Option<NodeId>,
        content: &NodeContent,
    ) -> DbResult<AsideId> {
        let now = now_ms();
        let db = self.db();
        db.execute(
            "INSERT INTO asides (project_id, node_id, fork_node_id, status, question, content_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, 'internal', '', ?4, ?5, ?5)",
            params![project_id, node_id, fork_node_id, to_json(content), now],
        )?;
        Ok(db.last_insert_rowid())
    }

    pub fn insert_aside(
        &self,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        fork_node_id: Option<NodeId>,
        question: &str,
    ) -> DbResult<Aside> {
        let now = now_ms();
        let content = NodeContent::default();
        let db = self.db();
        db.execute(
            "INSERT INTO asides (project_id, node_id, fork_node_id, status, question, content_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, 'streaming', ?4, ?5, ?6, ?6)",
            params![project_id, node_id, fork_node_id, question, to_json(&content), now],
        )?;
        Ok(Aside {
            id: db.last_insert_rowid(),
            project_id,
            node_id,
            question: question.into(),
            status: NodeStatus::Streaming,
            content,
            created_at: now,
            branch_node_id: None,
        })
    }

    pub fn set_aside_branch(&self, id: AsideId, node: NodeId) -> DbResult<()> {
        self.db().execute(
            "UPDATE asides SET branch_node_id = ?2 WHERE id = ?1",
            params![id, node],
        )?;
        Ok(())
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

    /// A new branch resumed from a btw whose note was already taken owes it again: the same
    /// transcript, denials included, is resumed afresh.
    pub fn rearm_deny_note(&self, id: AsideId) -> DbResult<()> {
        self.db().execute(
            "UPDATE asides SET deny_note = 1 WHERE id = ?1 AND deny_note = 2",
            [id],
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

    /// The reply whose session the btw forked when it was asked (`aside.branch` hangs there).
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

    /// Writes the mutable fields (status, content) of `a`.
    pub fn save_aside(&self, a: &Aside) -> DbResult<()> {
        self.db().execute(
            "UPDATE asides SET status = ?2, content_json = ?3, updated_at = ?4 WHERE id = ?1",
            params![a.id, enum_str(&a.status), to_json(&a.content), now_ms()],
        )?;
        Ok(())
    }

    pub fn get_aside(&self, id: AsideId) -> DbResult<Option<Aside>> {
        self.db()
            .query_row(
                &format!("{ASIDE_SELECT} WHERE id = ?1 AND status != 'internal'"),
                [id],
                aside_from_row,
            )
            .optional()
    }

    /// Newest first, deleted and internal ones left out.
    pub fn list_asides(&self, project_id: ProjectId) -> DbResult<Vec<Aside>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{ASIDE_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL AND status != 'internal' ORDER BY id DESC"
        ))?;
        stmt.query_map([project_id], aside_from_row)?.collect()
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
            created_at: now,
            updated_at: now,
        })
    }

    /// A View that is not deleted.
    pub fn get_view(&self, id: ViewId) -> DbResult<Option<View>> {
        self.db()
            .query_row(
                &format!("{VIEW_SELECT} WHERE id = ?1 AND deleted_at IS NULL"),
                [id],
                view_from_row,
            )
            .optional()
    }

    /// Oldest first, deleted ones left out.
    pub fn list_views(&self, project_id: ProjectId) -> DbResult<Vec<View>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{VIEW_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL ORDER BY id"
        ))?;
        stmt.query_map([project_id], view_from_row)?.collect()
    }

    /// Writes the mutable fields (link, state, item, place) and stamps `updated_at` on `v`.
    pub fn save_view(&self, v: &mut View) -> DbResult<()> {
        v.updated_at = now_ms();
        self.db().execute(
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
            .query_row(
                "SELECT value_json FROM settings WHERE scope = ?1 AND key = ?2",
                [scope, key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn set_setting(&self, scope: &str, key: &str, value: &Value) -> DbResult<()> {
        self.db().execute(
            "INSERT INTO settings (scope, key, value_json) VALUES (?1, ?2, ?3)
             ON CONFLICT (scope, key) DO UPDATE SET value_json = excluded.value_json",
            params![scope, key, value.to_string()],
        )?;
        Ok(())
    }

    pub fn delete_setting(&self, scope: &str, key: &str) -> DbResult<()> {
        self.db().execute(
            "DELETE FROM settings WHERE scope = ?1 AND key = ?2",
            params![scope, key],
        )?;
        Ok(())
    }
}

const NODE_SELECT: &str = "SELECT id, project_id, parent_id, role, status, content_json,
    claude_session_id, x, y, created_at, session_epoch,
    (SELECT we.session_epoch FROM window_epochs we WHERE we.window_head = nodes.id)
    FROM nodes";

const ASIDE_SELECT: &str = "SELECT id, project_id, node_id, status, question, content_json,
    created_at, branch_node_id FROM asides";

const VIEW_SELECT: &str = "SELECT id, project_id, node_id, linked_id, state, item_json,
    created_at, updated_at, place_json FROM views";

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
        content: serde_json::from_str(&content).map_err(|e| bad(5, e))?,
        created_at: r.get(6)?,
        branch_node_id: r.get(7)?,
    })
}

/// (row's node, tasks, note) of the nearest ancestor-or-self of `node` with a plan row.
type PlanRow = (NodeId, Vec<PlanTask>, Option<String>);

fn plan_at(db: &Connection, node: NodeId) -> DbResult<Option<PlanRow>> {
    db.query_row(
        "WITH RECURSIVE up(id, epoch, depth) AS (
             SELECT id, session_epoch, 0 FROM nodes WHERE id = ?1
             UNION ALL SELECT p.id, p.session_epoch, up.depth + 1
             FROM nodes c JOIN up ON c.id = up.id
             JOIN nodes p ON p.id = c.parent_id
             WHERE p.session_epoch = up.epoch)
         SELECT pl.node_id, pl.tasks_json, pl.note FROM plans pl JOIN up ON pl.node_id = up.id
         ORDER BY up.depth LIMIT 1",
        [node],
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

/// Run the migrations `user_version` says are pending, each in its own transaction.
///
/// Foreign keys are OFF while they run (the pragma is a no-op inside a transaction, so the caller
/// turns them on again after the loop): SQLite refuses some schema changes while they are on, such
/// as adding a `NOT NULL REFERENCES` column with a default (0018). So each migration checks the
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
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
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

fn save_node_on(db: &Connection, node: &Node) -> DbResult<()> {
    db.execute(
        "UPDATE nodes SET status = ?2, content_json = ?3, claude_session_id = ?4, updated_at = ?5
         WHERE id = ?1",
        params![
            node.id,
            enum_str(&node.status),
            to_json(&node.content),
            node.claude_session_id,
            now_ms()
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

fn node_from_row(r: &Row) -> DbResult<Node> {
    let bad = |i: usize, e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    };
    let role: String = r.get(3)?;
    let status: String = r.get(4)?;
    let content_str: String = r.get(5)?;
    let mut content: NodeContent = serde_json::from_str(&content_str).map_err(|e| bad(5, e))?;
    content.session_epoch = r.get::<_, i64>(10)? as u32;
    content.window_session_epoch = r.get::<_, Option<i64>>(11)?.map(|v| v as u32);
    Ok(Node {
        id: r.get(0)?,
        project_id: r.get(1)?,
        parent_id: r.get(2)?,
        role: serde_json::from_value(Value::String(role)).map_err(|e| bad(3, e))?,
        status: serde_json::from_value(Value::String(status)).map_err(|e| bad(4, e))?,
        content,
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
    fn migration_28_splits_a_tabbed_view_into_one_view_per_tab() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tabs.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..27]).unwrap();
        conn.execute_batch(
            r#"INSERT INTO projects (id, path, name, created_at) VALUES (1, '/x', 'x', 0);
               INSERT INTO views (id, project_id, state, tabs_json, created_at, updated_at, deleted_at)
               VALUES
                 (3, 1, 'open', '[{"kind":"note","title":"a","text":"1"},{"kind":"note","title":"b","text":"2"}]', 1, 2, NULL),
                 (4, 1, 'open', '[]', 1, 1, NULL),
                 (5, 1, 'closed', '[{"kind":"note","title":"c"}]', 1, 1, 9);
               INSERT INTO attachments (project_id, kind, name, media_type, size, data, created_at, view_id)
               VALUES (1, 'note', 'a', NULL, 1, x'31', 0, 3), (1, 'note', 'b', NULL, 1, x'32', 0, 3);"#,
        )
        .unwrap();
        drop(conn);
        let s = Store::open(&path).unwrap();
        let views = s.list_views(1).unwrap();
        let got: Vec<_> = views
            .iter()
            .map(|v| (v.id, v.item.title.as_str()))
            .collect();
        assert_eq!(
            got,
            [(3, "a"), (6, "b")],
            "the empty one goes, the deleted one stays deleted"
        );
        assert!(views.iter().all(|v| v.place.is_none()));
        assert!(s.restore_view(5).unwrap());
        assert_eq!(s.get_view(5).unwrap().unwrap().item.title, "c");
        let sent: Vec<(i64, String)> = s
            .db()
            .prepare("SELECT view_id, name FROM attachments ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap();
        assert_eq!(sent, [(3, "a".into()), (6, "b".into())]);
    }

    #[test]
    fn pre_overnight_run_database_upgrades_cleanly() {
        // Build a v27 database (the exact schema at tag `pre-overnight-run`), seed it with
        // pre-overnight-run nodes, a tabbed View with node_id/linked_id, and a legacy
        // canvas_layout (no `sections`), then open it with the current Store.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pre-overnight.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..27]).unwrap();
        conn.execute_batch(
            r#"INSERT INTO projects (id, path, name, created_at) VALUES (1, '/repo', 'repo', 100);
               INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, claude_session_id, x, y, created_at, updated_at)
               VALUES
                 (10, 1, NULL, 'user', 'done', '{"text":"hello","title":"Chat 1","title_by":"owner"}', NULL, 0, 0, 101, 101),
                 (11, 1, 10, 'assistant', 'done', '{"text":"world"}', 'sess-1', 0, 0, 102, 102),
                 (12, 1, 11, 'user', 'done', '{"text":"side branch"}', NULL, 0, 0, 103, 103);
               INSERT INTO views (id, project_id, node_id, linked_id, state, tabs_json, created_at, updated_at, deleted_at)
               VALUES (
                 20, 1, 11, 10, 'open',
                 '[{"kind":"note","title":"scratch","text":"keep"},{"kind":"diff","title":"a.rs","node_id":11,"tool_use_id":"t1","path":"a.rs"}]',
                 200, 201, NULL
               );
               INSERT INTO settings (scope, key, value_json)
               VALUES (
                 'project:1', 'canvas_layout',
                 '{"camera":{"x":10,"y":20,"zoom":1.25},"windows":[{"kind":"chat","id":10,"x":0,"y":0,"w":400,"h":600}]}'
               );"#,
        )
        .unwrap();
        drop(conn);

        let s = Store::open(&path).unwrap();
        let ver: i64 = s
            .db()
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(ver, MIGRATIONS.len() as i64);

        // Pre-overnight-run nodes load with default values for the new NodeContent fields.
        let nodes = s.list_visible_nodes(1).unwrap();
        assert_eq!(nodes.len(), 3);
        for n in &nodes {
            assert!(!n.content.hidden);
            assert!(n.content.display_text.is_none());
            assert!(!n.content.docked);
            assert!(!n.content.detached_from_clear);
        }

        // The tabbed View split into two one-item Views preserving node_id, linked_id, and state.
        let views = s.list_views(1).unwrap();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].id, 20);
        assert_eq!(views[0].item.kind, clerse_protocol::ViewKind::Note);
        assert_eq!(views[0].item.title, "scratch");
        assert_eq!(views[0].item.text.as_deref(), Some("keep"));
        assert_eq!(views[0].node_id, Some(11));
        assert_eq!(views[0].linked_id, Some(10));
        assert_eq!(views[0].state, ViewState::Open);
        assert!(views[0].place.is_none());

        assert_eq!(views[1].item.kind, clerse_protocol::ViewKind::Diff);
        assert_eq!(views[1].item.title, "a.rs");
        assert_eq!(views[1].item.node_id, Some(11));
        assert_eq!(views[1].item.tool_use_id.as_deref(), Some("t1"));
        assert_eq!(views[1].node_id, Some(11));
        assert_eq!(views[1].linked_id, Some(10));
        assert!(views[1].place.is_none());

        // Legacy canvas_layout without `sections` reads cleanly.
        let raw = s
            .get_setting("project:1", "canvas_layout")
            .unwrap()
            .unwrap();
        let layout: clerse_protocol::CanvasLayout = serde_json::from_value(raw).unwrap();
        assert!(layout.sections.is_empty());
        assert_eq!(layout.windows.len(), 1);
        assert_eq!(layout.camera.unwrap().zoom, 1.25);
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
        assert_eq!(s.ancestors(a.id).unwrap(), vec![root]);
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
        // 0008 once sat in migrations/ without being listed, so it never ran.
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let files = std::fs::read_dir(dir).unwrap().count();
        assert_eq!(files, MIGRATIONS.len());
        let tmp = tempfile::tempdir().unwrap();
        let s = Store::open(&tmp.path().join("m.db")).unwrap();
        let cols: Vec<String> = s
            .db()
            .prepare("SELECT name FROM pragma_table_info('asides')")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap();
        assert!(!cols.iter().any(|c| c == "plan_base"), "{cols:?}");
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
    fn migration_27_indexes_the_tree_walks_and_the_session_lookup() {
        // A version-26 database with one chat: question, reply in session "s", next question.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v26.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..26]).unwrap();
        conn.execute_batch(
            r#"INSERT INTO projects (id, path, name, created_at) VALUES (1, '/x', 'x', 0);
               INSERT INTO nodes (id, project_id, parent_id, role, status, content_json,
                                  claude_session_id, created_at, updated_at)
               VALUES (1, 1, NULL, 'user', 'done', '{"text":"q"}', NULL, 1, 1),
                      (2, 1, 1, 'assistant', 'done', '{"cost_usd":0.5}', 's', 2, 2),
                      (3, 1, 2, 'user', 'done', '{"text":"u"}', NULL, 3, 3);"#,
        )
        .unwrap();
        drop(conn);

        // The migration keeps every row, and the walks read them as before.
        let s = Store::open(&path).unwrap();
        let rows: Vec<(NodeId, Option<NodeId>, Option<String>)> = s
            .db()
            .prepare("SELECT id, parent_id, claude_session_id FROM nodes ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                (1, None, None),
                (2, Some(1), Some("s".into())),
                (3, Some(2), None)
            ]
        );
        let line: Vec<NodeId> = s.window_line(1).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(line, [1, 2, 3]);
        assert_eq!(s.line_tip(1).unwrap(), Some(2));
        assert_eq!(s.session_cost_base("s").unwrap(), 0.5);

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
            (LINE_TIP, &1, "nodes_by_parent"),
            (SESSION_COST_BASE, &"s", "nodes_by_session"),
        ] {
            let plan = query_plan(&db, sql, arg);
            assert!(
                plan.iter()
                    .any(|l| l.contains(&format!("USING INDEX {index} "))),
                "{index} unused: {plan:?}\n{sql}"
            );
            // Only the walk's own row, its CTE and `line_tip`'s once-per-query list of btw
            // branches are scanned. (Unindexed, `line_tip` shows `SEARCH c`, a rowid walk, so
            // the index check above is the one that catches it.)
            let scans = ["SCAN CONSTANT ROW", "SCAN line", "SCAN asides"];
            assert!(
                (plan.iter()).all(|l| !l.starts_with("SCAN ") || scans.contains(&l.as_str())),
                "unexpected scan: {plan:?}\n{sql}"
            );
        }
    }

    #[test]
    fn migration_17_turns_trash_into_archive_and_drops_the_star() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v16.db");
        // A version-16 database, built by hand: migrations 0001-0016 have run.
        let conn = Connection::open(&path).unwrap();
        for sql in &MIGRATIONS[..16] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 16).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, path, name, created_at, starred, collection, state, trashed_at)
             VALUES (1, '/a', 'a', 1, 1, 'Work', 'trashed', 50),
                    (2, '/b', 'b', 2, 1, NULL, 'active', NULL),
                    (3, '/c', 'c', 3, 0, NULL, 'archived', NULL);",
        )
        .unwrap();
        let node = |id: i64, parent: Option<i64>, content: &str| {
            conn.execute(
                "INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, created_at, updated_at)
                 VALUES (?1, 1, ?2, 'user', 'done', ?3, 1, 1)",
                params![id, parent, content],
            )
            .unwrap();
        };
        // Chat flags live in the root node's content_json.
        node(
            1,
            None,
            r#"{"text":"t","title":"T","starred":true,"state":"trashed","trashed_at":60,"collection":"Work"}"#,
        );
        node(2, None, r#"{"text":"s","starred":true}"#);
        node(3, None, r#"{"text":"a","state":"archived"}"#);
        node(4, Some(1), r#"{"text":"reply"}"#);
        // A non-root node carrying a stale trashed state is rewritten too (no "trashed" survives),
        // and a row that is not JSON at all is left alone instead of failing the migration.
        node(
            5,
            Some(4),
            r#"{"text":"odd","state":"trashed","starred":false}"#,
        );
        node(6, Some(4), "not json");

        // Only 0017 runs: 0018 replaces the `collection` column checked here.
        migrate(&conn, &MIGRATIONS[..17]).unwrap();
        let db = &conn;
        let projects: Vec<(i64, String, Option<String>)> = db
            .prepare("SELECT id, state, collection FROM projects ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap();
        assert_eq!(
            projects,
            [
                (1, "archived".into(), Some("Work".into())),
                (2, "active".into(), None),
                (3, "archived".into(), None),
            ]
        );
        let cols: Vec<String> = db
            .prepare("SELECT name FROM pragma_table_info('projects')")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap();
        assert_eq!(
            cols,
            ["id", "path", "name", "created_at", "collection", "state"]
        );
        let content = |id: i64| -> Value {
            let raw: String = db
                .query_row("SELECT content_json FROM nodes WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .unwrap();
            serde_json::from_str(&raw).unwrap()
        };
        use serde_json::json;
        assert_eq!(
            content(1),
            json!({"text": "t", "title": "T", "state": "archived", "collection": "Work"})
        );
        assert_eq!(content(2), json!({"text": "s"}));
        assert_eq!(content(3), json!({"text": "a", "state": "archived"}));
        assert_eq!(content(4), json!({"text": "reply"}));
        assert_eq!(content(5), json!({"text": "odd", "state": "archived"}));
        let raw: String = db
            .query_row("SELECT content_json FROM nodes WHERE id = 6", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(raw, "not json");
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 17);
    }

    #[test]
    fn migration_18_turns_free_text_collections_into_ordered_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v17.db");
        // A version-17 database, built by hand: migrations 0001-0017 have run.
        let conn = Connection::open(&path).unwrap();
        for sql in &MIGRATIONS[..17] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 17).unwrap();
        // Mixed free text: repeats, empty and NULL, untrimmed, a case variant, the name "Inbox",
        // and an archived workspace (it keeps its collection).
        conn.execute_batch(
            "INSERT INTO projects (id, path, name, created_at, collection, state)
             VALUES (1, '/a', 'a', 1, 'Work', 'active'),
                    (2, '/b', 'b', 2, NULL, 'active'),
                    (3, '/c', 'c', 3, '', 'active'),
                    (4, '/d', 'd', 4, 'School', 'archived'),
                    (5, '/e', 'e', 5, 'Work', 'active'),
                    (6, '/f', 'f', 6, 'Inbox', 'active'),
                    (7, '/g', 'g', 7, '  Desk ', 'active'),
                    (8, '/h', 'h', 8, 'Desk', 'active'),
                    (9, '/i', 'i', 9, 'work', 'active');
             INSERT INTO nodes (id, project_id, role, status, content_json, created_at, updated_at)
             VALUES (1, 4, 'user', 'done', '{\"text\":\"t\"}', 1, 1);",
        )
        .unwrap();
        drop(conn);

        let s = Store::open(&path).unwrap();
        let db = s.db();
        // Inbox first, then each distinct name in the order its first workspace (by id) has it.
        let rows: Vec<(i64, String, i64)> = db
            .prepare("SELECT id, name, sort_order FROM collections ORDER BY sort_order")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap();
        let want = [
            (1, "Inbox", 0),
            (2, "Work", 1),
            (3, "School", 2),
            (4, "Desk", 3),
            (5, "work", 4),
        ];
        assert_eq!(rows, want.map(|(i, n, p)| (i, n.to_owned(), p)));
        let projects: Vec<(i64, i64, String)> = db
            .prepare("SELECT id, collection_id, state FROM projects ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap();
        let ids: Vec<(i64, i64)> = projects.iter().map(|p| (p.0, p.1)).collect();
        assert_eq!(
            ids,
            [
                (1, 2),
                (2, 1),
                (3, 1),
                (4, 3),
                (5, 2),
                (6, 1),
                (7, 4),
                (8, 4),
                (9, 5)
            ]
        );
        assert_eq!(projects[3].2, "archived", "state untouched");
        // The text column is gone; the node of project 4 is untouched.
        let cols: Vec<String> = db
            .prepare("SELECT name FROM pragma_table_info('projects')")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap();
        assert_eq!(
            cols,
            [
                "id",
                "path",
                "name",
                "created_at",
                "state",
                "collection_id",
                "restored_at"
            ]
        );
        let nodes: i64 = db
            .query_row("SELECT COUNT(*) FROM nodes WHERE project_id = 4", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(nodes, 1);
        // Every migration after 17 ran: 0019 (allow rules) and 0020 (`restored_at`) came after
        // this test.
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
        // Foreign keys are on again after the migrations: a missing collection is refused, and
        // a workspace added without one lands in the Inbox.
        let fk: i64 = db
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
        assert!(
            db.execute(
                "INSERT INTO projects (path, name, created_at, collection_id) VALUES ('/z', 'z', 1, 99)",
                [],
            )
            .is_err()
        );
        drop(db);
        assert_eq!(
            s.add_project("/new", "new").unwrap().collection_id,
            clerse_protocol::INBOX
        );
        // The next collection gets a fresh id, after the migrated ones.
        assert_eq!(s.add_collection("Next").unwrap().unwrap().id, 6);
    }

    #[test]
    fn migration_22_adds_the_deny_note_flag_off_and_it_is_taken_once() {
        // An existing database (migrations 0001-0021) with a btw: the new column starts at 0.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v21.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..21]).unwrap();
        conn.execute(
            "INSERT INTO projects (id, path, name, created_at) VALUES (1, '/x', 'x', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO asides (id, project_id, status, question, content_json, created_at, updated_at)
             VALUES (1, 1, 'done', 'q', '{}', 1, 1)",
            [],
        )
        .unwrap();
        drop(conn);
        let s = Store::open(&path).unwrap();
        let flag = |id| -> i64 {
            s.db()
                .query_row("SELECT deny_note FROM asides WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .unwrap()
        };
        assert_eq!(flag(1), 0, "an old btw owes no note");
        drop(s);
        // On a fresh database (every migration from 0001): a btw branch owes the note once, to
        // its first turn only.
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

    /// R-F2d (migration 0026): the note is owed again while the user node that took it is
    /// deleted, and taken again by a restore; one taken before 0026 (no taker) stays taken.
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
        s.db()
            .execute("UPDATE asides SET deny_note_node = NULL", [])
            .unwrap();
        assert!(
            !s.deny_note_owed(branch_reply).unwrap(),
            "taken before 0026"
        );
    }

    #[test]
    fn migration_23_marks_old_branches_window_heads_in_ask() {
        // A database from before window marks (migrations 0001-0022): two projects, each a chat
        // root 1/10 with a reply 2/11 and old branches under it.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v22.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..22]).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 0), (2, '/b', 'b', 0);
             INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, created_at, updated_at) VALUES
                 (1, 1, NULL, 'user', 'done', '{}', 1, 1),
                 (2, 1, 1, 'assistant', 'done', '{}', 2, 2),
                 (3, 1, 2, 'user', 'done', '{}', 3, 3),      -- sent branch in ui.fork_heads
                 (4, 1, 2, 'user', 'draft', '{}', 4, 4),     -- unsent branch
                 (5, 1, 2, 'user', 'done', '{}', 5, 5),      -- btw branch
                 (6, 1, 2, 'user', 'done', '{}', 6, 6),      -- branch the user set to Bypass
                 (7, 1, NULL, 'user', 'draft', '{}', 7, 7),  -- new chat: a root, no mark
                 (8, 1, 1, 'assistant', 'done', '{}', 8, 8), -- named by the other project only
                 (10, 2, NULL, 'user', 'done', '{}', 10, 10),
                 (11, 2, 10, 'assistant', 'done', '{}', 11, 11),
                 (12, 2, 11, 'user', 'done', '{}', 12, 12);  -- a continuation: no mark
             INSERT INTO asides (id, project_id, status, question, content_json, created_at, updated_at, branch_node_id)
                 VALUES (1, 1, 'done', 'q', '{}', 1, 1, 5);
             INSERT INTO settings (scope, key, value_json) VALUES
                 ('project:1', 'ui.fork_heads', '[3, 6]'),
                 ('project:2', 'ui.fork_heads', '[8, \"x\"]'),
                 ('project:3', 'ui.fork_heads', 'not json'),
                 ('window:1', 'permission_mode', '\"bypass\"'),
                 ('window:6', 'permission_mode', '\"bypass\"');",
        )
        .unwrap();
        drop(conn);
        let s = Store::open(&path).unwrap();
        let mode = |id: NodeId| {
            s.get_setting(&format!("window:{id}"), "permission_mode")
                .unwrap()
        };
        for id in [3, 4, 5] {
            assert_eq!(mode(id), Some(serde_json::json!("ask")), "node {id}");
        }
        assert_eq!(
            mode(6),
            Some(serde_json::json!("bypass")),
            "a picked mode is kept"
        );
        assert_eq!(
            mode(1),
            Some(serde_json::json!("bypass")),
            "the root keeps its own"
        );
        for id in [7, 8, 12] {
            assert_eq!(mode(id), None, "node {id} is not an old branch head");
        }
        assert_eq!(s.window_head(3).unwrap(), Some(3));
        assert_eq!(s.window_head(12).unwrap(), Some(10));
    }

    #[test]
    fn a_migration_that_leaves_a_dangling_key_is_refused_and_not_recorded() {
        // Migrations run with foreign keys off (0018 needs it); each checks them before it commits.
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
    fn migration_2_backfills_finished_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v1.db");
        // A version-1 database, built by hand: only migration 0001 has run.
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute("INSERT INTO projects VALUES (1, '/x', 'x', 0)", [])
            .unwrap();
        let row = |id: i64, status: &str, content: &str, updated: i64| {
            conn.execute(
                "INSERT INTO nodes (id, project_id, role, status, content_json, created_at, updated_at)
                 VALUES (?1, 1, 'assistant', ?2, ?3, 1, ?4)",
                params![id, status, content, updated],
            )
            .unwrap();
        };
        row(1, "done", r#"{"text":"a"}"#, 500);
        row(2, "error", r#"{"error":"cancelled"}"#, 600);
        row(3, "error", r#"{"error":"daemon restarted mid-turn"}"#, 700);
        row(4, "streaming", r#"{}"#, 800);
        row(5, "error", r#"{"error":"failed to start /x: nope"}"#, 900);
        row(
            6,
            "error",
            r#"{"error":"claude exited without a result (1)"}"#,
            900,
        );
        row(7, "error", r#"{"error":"turn task failed: panic"}"#, 900);
        row(8, "error", r#"{"error":"max turns reached"}"#, 900);
        drop(conn);

        let finished = |s: &Store, id| s.get_node(id).unwrap().unwrap().content.finished_at;
        let s = Store::open(&path).unwrap();
        assert_eq!(finished(&s, 1), Some(500));
        assert_eq!(finished(&s, 2), Some(600));
        assert_eq!(finished(&s, 3), None, "restart: end time unknown");
        assert_eq!(finished(&s, 4), None, "still running");
        // Migration 0003: old error text becomes a typed reason once.
        let end = |id| s.get_node(id).unwrap().unwrap().content.end;
        use clerse_protocol::EndReason::*;
        let want = [Completed, Cancelled, DaemonRestarted];
        for (i, w) in want.into_iter().enumerate() {
            assert_eq!(end(i as i64 + 1), Some(w));
        }
        assert_eq!(end(4), None, "still running");
        let want = [SpawnFailed, Crashed, Internal, CliError];
        for (i, w) in want.into_iter().enumerate() {
            assert_eq!(end(i as i64 + 5), Some(w));
        }
        drop(s);
        let s = Store::open(&path).unwrap(); // a second open changes nothing
        assert_eq!(finished(&s, 1), Some(500));
    }

    #[test]
    fn migration_21_tracks_window_epochs_replaced_sessions_and_current_sessions() {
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
            &["11111111-1111-1111-1111-111111111111".into()],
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
            &serde_json::json!("ask"),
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
        s.clear_window(b.id, 1, "/tmp/demo", &[], 2_000).unwrap();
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
            .record_replaced_session("33333333-3333-3333-3333-333333333333", "/tmp/demo", 5_000)
            .unwrap();
        let rows: Vec<ReplacedSession> = s.list_replaced_sessions().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, rid);
        assert_eq!(rows[0].replaced_at, 5_000);
        // Upserting with an older timestamp keeps the newer replaced_at (never shortens retention).
        s.record_replaced_session("33333333-3333-3333-3333-333333333333", "/tmp/demo", 1_000)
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
        s.set_setting(&root_win, "permission_mode", &serde_json::json!("plan"))
            .unwrap();
        s.set_setting(&branch_win, "permission_mode", &serde_json::json!("bypass"))
            .unwrap();
        s.set_setting(&branch_chat, "slash_commands", &serde_json::json!([]))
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
            s.get_setting(&branch_chat, "slash_commands")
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
            Some(serde_json::json!("plan"))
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
