//! Always-allowed tools (ADR 0012): one live row per (workspace, CLI, tool).
//!
//! Removal is soft: a removed row keeps its id and `created_at`, so [`Store::restore_allow_rule`]
//! (the Hub's `u`) brings it back at its old place in the newest-first list, and an undo entry
//! that names the id stays valid however often it is undone and redone. Only live rows are
//! unique, so a tool can be always-allowed again while an older removed row exists; restoring
//! that older one is then a no-op.

use super::{DbResult, Store, enum_str};
use clerse_protocol::{AllowRule, AllowRuleId, Driver, ProjectId, ToolKind};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

impl Store {
    /// Every live rule, newest first (the id breaks a tie in the same millisecond).
    pub fn allow_rules(&self) -> DbResult<Vec<AllowRule>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, project_id, driver, tool, created_at, kind FROM allow_rules
             WHERE deleted_at IS NULL ORDER BY created_at DESC, id DESC",
        )?;
        stmt.query_map([], |r| {
            Ok(AllowRule {
                id: r.get(0)?,
                project_id: r.get(1)?,
                driver: serde_json::from_value(Value::String(r.get(2)?)).unwrap_or(Driver::Unknown),
                tool: r.get(3)?,
                created_at: r.get(4)?,
                kind: serde_json::from_value(Value::String(r.get(5)?)).unwrap_or_default(),
            })
        })?
        .collect()
    }

    /// Whether a live rule allows `driver`'s `tool` in `project`. The same name in another CLI is
    /// another tool.
    pub fn is_always_allowed(
        &self,
        project: ProjectId,
        driver: Driver,
        tool: &str,
    ) -> DbResult<bool> {
        self.db().query_row(
            "SELECT EXISTS (SELECT 1 FROM allow_rules
             WHERE project_id = ?1 AND driver = ?2 AND tool = ?3 AND deleted_at IS NULL)",
            params![project, enum_str(&driver), tool],
            |r| r.get(0),
        )
    }

    /// Always allow `driver`'s `tool` in `project` from `at` (unix ms). False when a live rule already
    /// does (that one keeps its time).
    pub fn add_allow_rule(
        &self,
        project: ProjectId,
        driver: Driver,
        tool: &str,
        kind: ToolKind,
        at: i64,
    ) -> DbResult<bool> {
        let n = self.db().execute(
            "INSERT OR IGNORE INTO allow_rules (project_id, driver, tool, created_at, kind)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![project, enum_str(&driver), tool, at, enum_str(&kind)],
        )?;
        Ok(n == 1)
    }

    /// Remove a live rule (soft). False when it is unknown or already removed.
    pub fn delete_allow_rule(&self, id: AllowRuleId, at: i64) -> DbResult<bool> {
        let n = self.db().execute(
            "UPDATE allow_rules SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, at],
        )?;
        Ok(n == 1)
    }

    /// Undo [`Self::delete_allow_rule`]. `None` for an unknown rule; `Some(true)` when it came
    /// back; `Some(false)` when it was not removed, or when a newer live rule allows the same
    /// tool in the same workspace (it stays removed: one live rule per pair).
    pub fn restore_allow_rule(&self, id: AllowRuleId) -> DbResult<Option<bool>> {
        let db = self.db();
        let known: Option<i64> = db
            .query_row("SELECT id FROM allow_rules WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        if known.is_none() {
            return Ok(None);
        }
        let n = db.execute(
            "UPDATE allow_rules SET deleted_at = NULL
             WHERE id = ?1 AND deleted_at IS NOT NULL AND NOT EXISTS (
                 SELECT 1 FROM allow_rules l
                 WHERE l.project_id = allow_rules.project_id
                   AND l.driver = allow_rules.driver AND l.tool = allow_rules.tool
                   AND l.deleted_at IS NULL)",
            [id],
        )?;
        Ok(Some(n == 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store, ProjectId, ProjectId) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("r.db")).unwrap();
        let a = s.add_project("/a", "a").unwrap().id;
        let b = s.add_project("/b", "b").unwrap().id;
        (dir, s, a, b)
    }

    /// (project, tool) of the live rules, in list order.
    fn live(s: &Store) -> Vec<(ProjectId, String)> {
        let rules = s.allow_rules().unwrap();
        rules.into_iter().map(|r| (r.project_id, r.tool)).collect()
    }

    #[test]
    fn a_rule_is_per_workspace_and_tool_and_the_list_is_newest_first() {
        let (_d, s, a, b) = store();
        assert!(
            s.add_allow_rule(a, Driver::Claude, "Bash", ToolKind::Command, 10)
                .unwrap()
        );
        assert!(
            s.add_allow_rule(b, Driver::Claude, "Bash", ToolKind::Command, 20)
                .unwrap()
        );
        assert!(
            s.add_allow_rule(a, Driver::Claude, "Edit", ToolKind::Command, 30)
                .unwrap()
        );
        // The same pair again changes nothing: the first answer keeps its time.
        assert!(
            !s.add_allow_rule(a, Driver::Claude, "Bash", ToolKind::Command, 40)
                .unwrap()
        );
        assert_eq!(
            live(&s),
            [(a, "Edit".into()), (b, "Bash".into()), (a, "Bash".into())]
        );
        assert!(s.is_always_allowed(a, Driver::Claude, "Bash").unwrap());
        assert!(!s.is_always_allowed(b, Driver::Claude, "Edit").unwrap());
        assert!(
            !s.is_always_allowed(a, Driver::Claude, "bash").unwrap(),
            "tool names are exact"
        );
        assert_eq!(s.allow_rules().unwrap()[2].created_at, 10);
    }

    #[test]
    fn a_rule_is_for_one_cli() {
        let (_d, s, a, _) = store();
        s.add_allow_rule(a, Driver::Claude, "Bash", ToolKind::Command, 10)
            .unwrap();
        assert!(!s.is_always_allowed(a, Driver::Unknown, "Bash").unwrap());
        let rule = &s.allow_rules().unwrap()[0];
        assert_eq!(
            (rule.driver, rule.kind),
            (Driver::Claude, ToolKind::Command)
        );
    }

    #[test]
    fn a_removed_rule_asks_again_and_comes_back_with_its_id_and_time() {
        let (_d, s, a, _) = store();
        s.add_allow_rule(a, Driver::Claude, "Bash", ToolKind::Command, 10)
            .unwrap();
        s.add_allow_rule(a, Driver::Claude, "Edit", ToolKind::Command, 20)
            .unwrap();
        let bash = s.allow_rules().unwrap()[1].clone();
        assert!(s.delete_allow_rule(bash.id, 50).unwrap());
        assert!(!s.is_always_allowed(a, Driver::Claude, "Bash").unwrap());
        assert_eq!(live(&s), [(a, "Edit".into())]);
        // Twice, or an unknown id: nothing to remove.
        assert!(!s.delete_allow_rule(bash.id, 60).unwrap());
        assert!(!s.delete_allow_rule(999, 60).unwrap());
        // Back at its old place, as it was.
        assert_eq!(s.restore_allow_rule(bash.id).unwrap(), Some(true));
        assert_eq!(s.allow_rules().unwrap()[1], bash);
        assert!(s.is_always_allowed(a, Driver::Claude, "Bash").unwrap());
        // Restoring a live rule is a no-op; an unknown one is not found.
        assert_eq!(s.restore_allow_rule(bash.id).unwrap(), Some(false));
        assert_eq!(s.restore_allow_rule(999).unwrap(), None);
    }

    #[test]
    fn allowed_again_after_a_removal_the_old_rule_stays_removed() {
        let (_d, s, a, _) = store();
        s.add_allow_rule(a, Driver::Claude, "Bash", ToolKind::Command, 10)
            .unwrap();
        let old = s.allow_rules().unwrap()[0].id;
        s.delete_allow_rule(old, 20).unwrap();
        assert!(
            s.add_allow_rule(a, Driver::Claude, "Bash", ToolKind::Command, 30)
                .unwrap()
        );
        assert_eq!(s.restore_allow_rule(old).unwrap(), Some(false));
        let rules = s.allow_rules().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!((rules[0].created_at, rules[0].id != old), (30, true));
    }
}
