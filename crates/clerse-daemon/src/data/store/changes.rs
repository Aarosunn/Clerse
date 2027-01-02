use super::{DbResult, Store};
use clerse_protocol::{ProjectId, RunId};
use rusqlite::{Connection, OptionalExtension, params};

const FLOOR: &str = "events_floor";

pub(crate) fn is_the_floor(key: &str) -> bool {
    key == FLOOR
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum Kind {
    Project,
    Collections,
    Accounts,
    ProjectActivity,
    Usage,
    AllowRules,
    FolderAnswered,
    Schedules,
    Node,
    ChatWiped,
    ChatCleared,
    Agent,
    Shell,
    Aside,
    View,
    Plan,
    ContextUsage,
    ChatMode,
    ChatCommands,
    ChatRemoteControl,
    ChatRepos,
    ChatInbox,
    SavedPrompts,
    CanvasChats,
    Layout,
    Item,
}

const NAMES: [(Kind, &str); 26] = [
    (Kind::Project, "project"),
    (Kind::Collections, "collections"),
    (Kind::Accounts, "accounts"),
    (Kind::ProjectActivity, "project_activity"),
    (Kind::Usage, "usage"),
    (Kind::AllowRules, "allow_rules"),
    (Kind::FolderAnswered, "folder_answered"),
    (Kind::Schedules, "schedules"),
    (Kind::Node, "node"),
    (Kind::ChatWiped, "chat_wiped"),
    (Kind::ChatCleared, "chat_cleared"),
    (Kind::Agent, "agent"),
    (Kind::Shell, "shell"),
    (Kind::Aside, "aside"),
    (Kind::View, "view"),
    (Kind::Plan, "plan"),
    (Kind::ContextUsage, "context_usage"),
    (Kind::ChatMode, "chat_mode"),
    (Kind::ChatCommands, "chat_commands"),
    (Kind::ChatRemoteControl, "chat_remote_control"),
    (Kind::ChatRepos, "chat_repos"),
    (Kind::ChatInbox, "chat_inbox"),
    (Kind::SavedPrompts, "saved_prompts"),
    (Kind::CanvasChats, "canvas_chats"),
    (Kind::Layout, "layout"),
    (Kind::Item, "item"),
];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) struct Thing {
    pub kind: Kind,
    pub id: i64,
    pub account: i64,
}

impl Thing {
    pub(crate) fn of(kind: Kind, id: i64) -> Self {
        let account = 0;
        Self { kind, id, account }
    }

    pub(crate) fn list(kind: Kind) -> Self {
        Self::of(kind, 0)
    }

    fn name(self) -> String {
        let (_, kind) = (NAMES.iter().find(|(kind, _)| *kind == self.kind)).expect("each has one");
        match self {
            Self { id: 0, .. } => (*kind).to_owned(),
            Self { id, account: 0, .. } => format!("{kind}:{id}"),
            Self { id, account, .. } => format!("{kind}:{id}:{account}"),
        }
    }

    fn named(name: &str) -> Option<Self> {
        let mut parts = name.split(':');
        let kind = parts.next()?;
        let (kind, _) = NAMES.iter().find(|(_, name)| *name == kind)?;
        let mut number = || parts.next().map_or(Some(0), |part| part.parse().ok());
        Some(Self {
            kind: *kind,
            id: number()?,
            account: number()?,
        })
    }
}

pub(crate) enum Change {
    Nothing,
    Running(Thing, ProjectId),
    Stored(Vec<(Thing, ProjectId)>),
}

pub(super) fn note_on(
    db: &Connection,
    (thing, project): (Thing, ProjectId),
    n: u64,
    at: i64,
) -> DbResult<()> {
    db.prepare_cached(
        "INSERT INTO event_changes (what, project_id, n, at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (what) DO UPDATE SET
             project_id = excluded.project_id, n = excluded.n, at = excluded.at",
    )?
    .execute(params![thing.name(), project, n as i64, at])?;
    Ok(())
}

pub(super) fn floor_on(db: &Connection) -> DbResult<u64> {
    let floor = "SELECT value_json FROM settings WHERE scope = 'global' AND key = ?1";
    let floor: Option<String> = db.query_row(floor, [FLOOR], |r| r.get(0)).optional()?;
    Ok(floor.and_then(|n| n.parse().ok()).unwrap_or(0))
}

pub(super) fn raise_floor_on(db: &Connection, to: u64) -> DbResult<()> {
    if to > floor_on(db)? {
        super::settings::set_setting_on(db, "global", FLOOR, &to.into())?;
    }
    Ok(())
}

pub(super) fn forget_all_places(db: &Connection) -> DbResult<()> {
    let has_runs = "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'event_runs')";
    if db.query_row(has_runs, [], |r| r.get(0))? {
        let last = "SELECT coalesce(max(coalesce(last_n, up_to)), 0) FROM event_runs";
        let last: i64 = db.query_row(last, [], |r| r.get(0))?;
        raise_floor_on(db, last as u64)?;
    }
    Ok(())
}

const LONG_GONE: &str = "DELETE FROM event_changes WHERE at < ?1 AND CASE
        substr(what, 1, instr(what || ':', ':') - 1)
    WHEN 'node' THEN NOT EXISTS (
        SELECT 1 FROM nodes WHERE id = substr(what, 6) + 0 AND deleted_at IS NULL)
    WHEN 'aside' THEN NOT EXISTS (
        SELECT 1 FROM asides WHERE id = substr(what, 7) + 0 AND deleted_at IS NULL)
    WHEN 'view' THEN NOT EXISTS (
        SELECT 1 FROM views WHERE id = substr(what, 6) + 0 AND deleted_at IS NULL)
    WHEN 'item' THEN NOT EXISTS (
        SELECT 1 FROM views WHERE id = substr(what, 6) + 0 AND deleted_at IS NULL)
    WHEN 'agent' THEN NOT EXISTS (SELECT 1 FROM agents WHERE id = substr(what, 7) + 0)
    WHEN 'shell' THEN NOT EXISTS (SELECT 1 FROM shells WHERE id = substr(what, 7) + 0)
    WHEN 'chat_wiped' THEN NOT EXISTS (SELECT 1 FROM wipes WHERE id = substr(what, 12) + 0)
    ELSE FALSE END
    RETURNING n";

const LEFT_OVER: &str = "
    SELECT 'node:' || id, project_id FROM nodes WHERE status = 'streaming'
    UNION SELECT 'project_activity:' || project_id, 0 FROM nodes WHERE status = 'streaming'
    UNION SELECT 'aside:' || id, project_id FROM asides WHERE status = 'streaming'
    UNION SELECT 'agent:' || id, project_id FROM agents WHERE status = 'running'
    UNION SELECT 'shell:' || id, project_id FROM shells WHERE status = 'running' OR tell_waits = 1
    UNION SELECT 'chat_inbox:' || n.id, n.project_id
        FROM messages m JOIN nodes n ON n.id = m.window_head WHERE m.state = 'waiting'
    UNION SELECT 'schedules', 0 FROM schedules WHERE next_at <= ?1
    UNION SELECT 'folder_answered', 0 FROM folder_answers WHERE unresolved";

impl Store {
    pub(crate) fn left_over(&self, now: i64) -> DbResult<Vec<(Thing, ProjectId)>> {
        let db = self.db();
        let mut things = db.prepare(LEFT_OVER)?;
        let things = things.query_map([now], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
        let things: Vec<(String, ProjectId)> = things.collect::<DbResult<_>>()?;
        let things = things.into_iter();
        Ok(things
            .filter_map(|(name, project)| Some((Thing::named(&name)?, project)))
            .collect())
    }

    pub(super) fn drop_long_gone(&self, before: i64) -> DbResult<Option<u64>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let dropped: Vec<i64> = tx
            .prepare(LONG_GONE)?
            .query_map([before], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        let highest = dropped.into_iter().max().map(|n| n as u64);
        if let Some(n) = highest {
            raise_floor_on(&tx, n)?;
        }
        tx.commit()?;
        Ok(highest)
    }

    pub(crate) fn changed_since(
        &self,
        project: ProjectId,
        after: u64,
        most: usize,
    ) -> DbResult<Vec<(Thing, u64)>> {
        let db = self.db();
        let mut rows = db.prepare_cached(
            "SELECT what, n FROM event_changes WHERE project_id = ?1 AND n > ?2
               AND what NOT LIKE 'layout:%' AND what NOT LIKE 'item:%'
             ORDER BY n LIMIT ?3",
        )?;
        let rows = rows.query_map(params![project, after as i64, most as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
        })?;
        let known = |row: DbResult<(String, u64)>| match row {
            Ok((name, n)) => Thing::named(&name).map(|thing| Ok((thing, n))),
            Err(e) => Some(Err(e)),
        };
        rows.filter_map(known).collect()
    }

    pub(crate) fn changed_at(&self, thing: Thing) -> DbResult<Option<u64>> {
        let n = "SELECT n FROM event_changes WHERE what = ?1";
        let db = self.db();
        let n = db.query_row(n, [thing.name()], |r| r.get::<_, i64>(0));
        Ok(n.optional()?.map(|n| n as u64))
    }

    pub(super) fn numbers_of_run(&self, run: &RunId) -> DbResult<Option<(u64, u64)>> {
        let of_run = "SELECT first_n, coalesce(last_n, up_to) FROM event_runs WHERE run = ?1";
        let run = String::from(run.0.clone());
        let n = |r: &rusqlite::Row, i| r.get::<_, i64>(i).map(|n| n as u64);
        let db = self.db();
        (db.query_row(of_run, [run], |r| Ok((n(r, 0)?, n(r, 1)?)))).optional()
    }

    pub(crate) fn last_wiped_event(&self, wipe: i64) -> DbResult<Option<String>> {
        let last = "SELECT payload_json FROM events
                    WHERE kind = 'chat_wiped' AND payload_json ->> '$.wipe_id' = ?1
                    ORDER BY id DESC LIMIT 1";
        self.db().query_row(last, [wipe], |r| r.get(0)).optional()
    }

    pub(crate) fn project_of(&self, node: i64) -> DbResult<Option<ProjectId>> {
        let of = "SELECT project_id FROM nodes WHERE id = ?1";
        self.db().query_row(of, [node], |r| r.get(0)).optional()
    }

    pub(crate) fn is_wiped(&self, node: i64) -> DbResult<bool> {
        let wiped = "WITH RECURSIVE up(id) AS (
                 SELECT coalesce(resend_of, id) FROM nodes WHERE id = ?1
                 UNION SELECT coalesce(p.resend_of, p.id)
                 FROM up JOIN nodes n ON n.id = up.id JOIN nodes p ON p.id = n.parent_id)
             SELECT EXISTS (SELECT 1 FROM up JOIN wipes ON wipes.chat_id = up.id)";
        self.db().query_row(wiped, [node], |r| r.get(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_one_name_and_each_thing_is_found_by_its_own() {
        for (at, (kind, _)) in NAMES.iter().enumerate() {
            assert_eq!(*kind as usize, at);
            for (id, account) in [(0, 0), (412, 0), (412, 7)] {
                let thing = Thing {
                    kind: *kind,
                    id,
                    account,
                };
                assert_eq!(Thing::named(&thing.name()), Some(thing));
            }
        }
        for unknown in ["", "nodes:1", "node:x", "node:1:x"] {
            assert_eq!(Thing::named(unknown), None, "{unknown}");
        }
    }
}
