use super::{DbResult, backup};
use rusqlite::Connection;
use std::path::Path;

pub(super) const MIGRATIONS: &[&str] = &[
    include_str!("../../../migrations/0001_v0.2.0.sql"),
    include_str!("../../../migrations/0002_deny_notes.sql"),
    include_str!("../../../migrations/0003_tool_outputs.sql"),
    include_str!("../../../migrations/0004_saved_prompts.sql"),
    include_str!("../../../migrations/0005_whole_edits.sql"),
    include_str!("../../../migrations/0006_figure_asides.sql"),
    include_str!("../../../migrations/0007_canvas_chats.sql"),
    include_str!("../../../migrations/0008_messages.sql"),
    include_str!("../../../migrations/0009_folder_answers.sql"),
    include_str!("../../../migrations/0010_project_home.sql"),
    include_str!("../../../migrations/0011_chat_repos.sql"),
    include_str!("../../../migrations/0012_ran_in.sql"),
    include_str!("../../../migrations/0013_wipes.sql"),
    include_str!("../../../migrations/0014_wiped_sessions.sql"),
    include_str!("../../../migrations/0015_given_up_sessions.sql"),
    include_str!("../../../migrations/0016_canvas_places.sql"),
    include_str!("../../../migrations/0017_schedules.sql"),
    include_str!("../../../migrations/0018_terminals.sql"),
    include_str!("../../../migrations/0019_event_runs.sql"),
    include_str!("../../../migrations/0020_requests.sql"),
    include_str!("../../../migrations/0021_event_changes.sql"),
];

const APPLICATION_ID: i64 = 0x436C_7273;

/// v0.1.0 data is not read: ADR 0027.
pub(super) fn refuse_foreign(conn: &Connection, path: &Path) -> DbResult<()> {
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

pub(super) fn schema_version(conn: &Connection) -> DbResult<i64> {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
}

pub(super) fn refuse_newer(conn: &Connection, path: &Path, known: usize) -> DbResult<usize> {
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

pub(super) fn migrate(conn: &Connection, migrations: &[&str]) -> DbResult<()> {
    migrate_and(conn, migrations, |_| Ok(()))
}

pub(super) fn migrate_and(
    conn: &Connection,
    migrations: &[&str],
    before_commit: impl Fn(usize) -> DbResult<()>,
) -> DbResult<()> {
    type Dangling = std::collections::BTreeSet<(String, Option<i64>, String, i64)>;
    fn dangling(db: &Connection) -> DbResult<Dangling> {
        let mut stmt = db.prepare("PRAGMA foreign_key_check")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect()
    }
    // Foreign keys are off meanwhile: with them on SQLite refuses to add a `NOT NULL REFERENCES`
    // column with a default (https://sqlite.org/lang_altertable.html), and inside a transaction the
    // pragma does nothing (https://sqlite.org/pragma.html#pragma_foreign_keys).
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
        before_commit(i + 1)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{NewAside, Store};
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, Role};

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

        let s = Store::open(&path).unwrap();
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
            let files = ["", "-wal"].map(|end| dir.path().join(format!("canvas.db{end}")));
            std::fs::copy(&live, &files[0]).unwrap();
            std::fs::copy(dir.path().join("live.db-wal"), &files[1]).unwrap();
            let bytes = || files.each_ref().map(|f| std::fs::read(f).unwrap());
            let before = bytes();
            assert!(!before[1].is_empty(), "the upgrade is in the -wal");

            let Err(err) = Store::open(&files[0]) else {
                panic!("schema {version} must not open");
            };
            let known = MIGRATIONS.len();
            let said = format!("newer Clerse (schema {version}, this version knows {known})");
            assert!(err.to_string().contains(&said), "{err}");
            assert!(bytes() == before, "the files changed");
        }
    }

    #[test]
    fn a_migration_that_leaves_a_dangling_key_is_refused_and_not_recorded() {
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
        conn.execute_batch(bad).unwrap();
        migrate(&conn, &[MIGRATIONS[0], "SELECT 1;"]).unwrap();
        let swap = "DELETE FROM nodes WHERE project_id = 42;
             INSERT INTO nodes (id, project_id, role, status, content_json, created_at, updated_at)
                    VALUES (7, 43, 'user', 'done', '{}', 1, 1);";
        let err = migrate(&conn, &[MIGRATIONS[0], "SELECT 1;", swap]).unwrap_err();
        assert!(err.to_string().contains("nodes row 7 -> projects"), "{err}");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 2, "the swap rolled back");
        let s = Store::open(&dir.path().join("fresh.db")).unwrap();
        let fk: i64 = s
            .db()
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
    }

    #[test]
    fn the_deny_notes_of_the_first_schema_are_kept_owed_or_taken() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn, &MIGRATIONS[..1]).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 1);
             INSERT INTO nodes (id, project_id, role, status, content_json, created_at, updated_at)
                 VALUES (5, 1, 'user', 'done', '{}', 1, 1);
             INSERT INTO asides (id, project_id, status, question, content_json, created_at,
                                 updated_at, deny_note, deny_note_node)
                 VALUES (1, 1, 'done', 'q', '{}', 1, 1, 0, NULL),
                        (2, 1, 'done', 'q', '{}', 1, 1, 1, NULL),
                        (3, 1, 'done', 'q', '{}', 1, 1, 2, 5),
                        (4, 1, 'done', 'q', '{}', 1, 1, 0, 5);",
        )
        .unwrap();
        migrate(&conn, MIGRATIONS).unwrap();
        let mut stmt = conn
            .prepare("SELECT aside_id, taken_by FROM deny_notes ORDER BY aside_id")
            .unwrap();
        let rows: Vec<(i64, Option<i64>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows, [(2, None), (3, Some(5))]);
        let old = conn.prepare("SELECT deny_note FROM asides");
        assert!(old.is_err(), "the old columns are gone");
    }

    #[test]
    fn the_answers_about_a_folder_move_to_its_path_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..8]).unwrap();
        let object = r#"{"claude":"yes",  "seen":{".mcp.json":"ab"},"at":5,"later":[1.50]}"#;
        conn.execute_batch(
            "INSERT INTO projects (id, path, name, created_at)
                 VALUES (1, '/a', 'a', 1), (2, '/b', 'b', 1), (12, '/c', 'c', 1);
             INSERT INTO settings VALUES ('project:1', 'folder_antigravity', '\"yes\"'),
                 ('project:2', 'folder_claude', '\"no\"'), ('project:2', 'other', '\"no\"'),
                 ('project:99', 'folder_claude', '\"yes\"'), ('global', 'model', '\"m\"');",
        )
        .unwrap();
        let add = "INSERT INTO settings VALUES (?1, 'folder_claude', ?2)";
        for project in ["project:1", "project:12"] {
            conn.execute(add, [project, object]).unwrap();
        }
        drop(conn);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.put_aside(), None);
        let rows = |sql: &str| -> Vec<[String; 3]> {
            let db = store.db();
            let mut stmt = db.prepare(sql).unwrap();
            let row = |r: &rusqlite::Row| Ok([r.get(0)?, r.get(1)?, r.get(2)?]);
            let all = stmt.query_map([], row).unwrap();
            all.map(Result::unwrap).collect()
        };
        let answers = "SELECT path, driver, answer_json FROM folder_answers ORDER BY 1, 2";
        let want = [
            ["/a", "antigravity", r#""yes""#],
            ["/a", "claude", object],
            ["/b", "claude", r#""no""#],
            ["/c", "claude", object],
        ];
        assert_eq!(rows(answers), want);
        let kept = [
            ["global", "model", r#""m""#],
            ["global", "old_words_gone", "true"],
            ["project:2", "other", r#""no""#],
        ];
        assert_eq!(rows("SELECT * FROM settings ORDER BY 1, 2"), kept);
    }

    #[test]
    fn the_projects_of_before_keep_their_rules_in_the_repo_and_have_no_folder_of_clerse() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..9]).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, path, name, created_at, state)
                 VALUES (1, '/a', 'a', 1, 'active'), (2, '/b', 'b', 1, 'archived');",
        )
        .unwrap();
        drop(conn);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.put_aside(), None);
        let db = store.db();
        let mut stmt = db
            .prepare("SELECT path, home, rules_go FROM projects ORDER BY id")
            .unwrap();
        let rows: Vec<(String, Option<String>, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let row = |path: &str| (path.to_owned(), None, "repo".to_owned());
        assert_eq!(rows, [row("/a"), row("/b")]);
        for wrong in [
            "UPDATE projects SET rules_go = 'clerse' WHERE id = 1",
            "UPDATE projects SET home = '/h'",
        ] {
            assert!(db.execute(wrong, []).is_err(), "{wrong}");
        }
    }

    #[test]
    fn each_chat_of_before_has_its_projects_folder_and_no_other_node_has_a_repo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..10]).unwrap();
        conn.execute_batch(
            r#"INSERT INTO projects (id, path, name, created_at, home) VALUES (1, '/a', 'a', 1, NULL),
                   (2, '/b', 'b', 1, '/home/b'), (3, '/home/blank', 'blank', 1, '/home/blank');
             INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, created_at,
                                updated_at, deleted_at, deleted_seq)
                 VALUES (1, 1, NULL, 'user', 'done', '{"text":"a chat"}', 1, 1, NULL, NULL),
                        (2, 1, 1, 'assistant', 'done', '{"text":"a reply"}', 1, 1, NULL, NULL),
                        (3, 1, 2, 'user', 'done', '{"branch_head":true}', 1, 1, NULL, NULL),
                        (4, 1, NULL, 'user', 'done', '{"branch_head":true,"branch_of":1}', 1, 1,
                         NULL, NULL),
                        (5, 1, NULL, 'user', 'done', '{"branch_head":true,"detached_from":1}', 1, 1,
                         NULL, NULL),
                        (6, 2, NULL, 'user', 'draft', '{}', 1, 1, NULL, NULL),
                        (7, 2, NULL, 'user', 'done', '{"state":"archived"}', 1, 1, 9, 9),
                        (8, 3, NULL, 'user', 'done', '{"text":"in a blank project"}', 1, 1, NULL,
                         NULL);
             INSERT INTO agents (id, project_id, chat_id, parent_node_id, tool_call_id, status,
                                 info_json, started_at)
                 VALUES (1, 1, 1, 2, 't', 'done', '{}', 1);
             INSERT INTO nodes (id, project_id, resend_of, agent_id, role, status, content_json,
                                created_at, updated_at)
                 VALUES (9, 1, NULL, 1, 'user', 'done', '{"text":"a helper"}', 1, 1);
             UPDATE nodes SET replaced = 1 WHERE id = 1;
             INSERT INTO nodes (id, project_id, resend_of, role, status, content_json, created_at,
                                updated_at)
                 VALUES (10, 1, 1, 'user', 'done', '{"text":"a retry"}', 1, 1);"#,
        )
        .unwrap();
        drop(conn);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.put_aside(), None);
        let db = store.db();
        let all = "SELECT chat_id, path, position FROM chat_repos ORDER BY chat_id, position";
        let mut stmt = db.prepare(all).unwrap();
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
        let rows: Vec<(i64, String, i64)> = rows.unwrap().map(Result::unwrap).collect();
        let want = [(1, "/a"), (5, "/a"), (6, "/b"), (7, "/b")];
        assert_eq!(rows, want.map(|(chat, path)| (chat, path.to_owned(), 0)));
    }

    #[test]
    fn a_message_from_before_the_chats_ran_in_their_repos_names_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let old = Store::open_with(&path, &MIGRATIONS[..11]).unwrap();
        let project = old.add_project_to_old("/p").unwrap();
        let sent = |repos: Option<&[&str]>| {
            let content = NodeContent {
                text: "1.50 of it".into(),
                cost_usd: Some(1.5),
                repos: repos.map(|all| all.iter().map(|&repo| repo.into()).collect()),
                ..Default::default()
            };
            let node = old.insert_node(project, None, Role::User, NodeStatus::Done, content);
            node.unwrap()
        };
        let before = [Some(&["/a", "/b"][..]), Some(&[]), None].map(sent);
        old.add_repo(before[0].id, "/a").unwrap();
        drop(old);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.put_aside(), None);
        for mut node in before {
            node.content.repos = None;
            assert_eq!(store.get_node(node.id).unwrap(), Some(node));
        }
        assert_eq!(store.repos(1).unwrap().1, ["/a"], "the chat keeps its own");
    }

    #[test]
    fn a_database_from_before_figures_keeps_its_side_questions_and_takes_new_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..5]).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 1);
             INSERT INTO nodes VALUES
                 (5, 1, NULL, NULL, 'user', 'done', '{}', 1, NULL, NULL, 0, NULL, 1, NULL, 0.5, 2, 3,
                  4, NULL, NULL),
                 (7, 1, 5, 5, 'user', 'done', '{}', 1, 's', 'u', 6, 5, 0, 1, 0, 0, 7, 8, 9, 10);
             INSERT INTO agents (id, project_id, chat_id, parent_node_id, tool_call_id, status,
                                 info_json, started_at)
                 VALUES (1, 1, 5, 5, 't', 'done', '{}', 1);
             INSERT INTO asides VALUES
                 (3, 1, NULL, 'done', 'why?', '{\"text\":\"so\"}', 1, NULL, NULL, NULL, 1, 1, NULL),
                 (6, 1, 5, 'done', 'q', '{}', 1, 's', 5, 7, 2, 3, 4);
             INSERT INTO views VALUES
                 (4, 1, NULL, NULL, 'open', '{\"kind\":\"note\",\"title\":\"n\",\"text\":\"t\"}',
                  NULL, 1, 1, NULL),
                 (8, 1, 5, 7, 'closed', '{}', '{}', 2, 3, 4);",
        )
        .unwrap();
        let rows = |db: &Connection| -> Vec<Vec<rusqlite::types::Value>> {
            let mut all = vec![];
            for (table, columns) in [("nodes", 20), ("views", 10), ("asides", 13)] {
                let mut stmt = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
                let row = |r: &rusqlite::Row| (0..columns).map(|i| r.get(i)).collect();
                all.extend(stmt.query_map([], row).unwrap().map(Result::unwrap));
            }
            all
        };
        let texts = |db: &Connection, sql: &str| -> Vec<String> {
            let mut stmt = db.prepare(sql).unwrap();
            let all = stmt.query_map([], |r| r.get(0)).unwrap();
            all.map(Result::unwrap).collect()
        };
        let tables = "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name";
        let old_tables = texts(&conn, tables);
        let indexes = |db: &Connection| -> Vec<String> {
            let of = |table: &String| {
                let all = "SELECT sql FROM sqlite_schema WHERE type = 'index' AND sql NOT NULL";
                texts(db, &format!("{all} AND tbl_name = '{table}' ORDER BY name"))
            };
            let mut all: Vec<_> = old_tables.iter().flat_map(of).collect();
            all.sort();
            all
        };
        let mut before = (rows(&conn), indexes(&conn));
        assert_eq!(before.0.len(), 6);
        assert!(before.1.len() > 3, "{:?}", before.1);
        drop(conn);
        let new = "CREATE UNIQUE INDEX projects_by_home ON projects(home)";
        before.1.push(new.into());
        before.1.sort();
        let store = Store::open(&path).unwrap();
        assert_eq!(store.put_aside(), None);
        let after = |db: &Connection| (rows(db), indexes(db));
        assert!(after(&store.db()) == before);
        let old = store.get_aside(3).unwrap().unwrap();
        assert_eq!((old.question.as_str(), old.view_id), ("why?", None));
        assert_eq!(old.content.text, "so");
        let card = store.get_view(4).unwrap().unwrap();
        assert_eq!(card.item.text.as_deref(), Some("t"));
        assert!(card.item.versions.is_empty());
        let new = store.insert_aside_as(
            None,
            1,
            None,
            None,
            NewAside {
                question: "bluer",
                figure: Some((4, &[])),
                ..Default::default()
            },
        );
        let new = new.unwrap();
        assert_eq!(store.get_aside(new.id).unwrap().unwrap(), new);
        assert_eq!(new.view_id, Some(4));
    }

    #[test]
    fn no_id_of_a_purged_row_is_given_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("canvas.db")).unwrap();
        let db = store.db();
        let given_again = "SELECT t.name FROM sqlite_schema t, pragma_table_info(t.name) c
            WHERE t.type = 'table' AND c.name = 'id' AND c.pk
              AND t.sql NOT LIKE '%PRIMARY KEY AUTOINCREMENT%' ORDER BY t.name";
        let mut stmt = db.prepare(given_again).unwrap();
        let tables = stmt.query_map([], |r| r.get(0)).unwrap();
        let tables: Vec<String> = tables.map(Result::unwrap).collect();
        let (named_nowhere, never_deleted) = ("events", "projects");
        let given_by_the_client = "requests";
        assert_eq!(tables, [named_nowhere, never_deleted, given_by_the_client]);
    }

    #[test]
    fn a_database_from_before_saved_prompts_keeps_all_it_has_and_takes_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..3]).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 1);
             INSERT INTO nodes (id, project_id, role, status, content_json, created_at, updated_at)
                 VALUES (5, 1, 'user', 'done', '{\"text\":\"hi\"}', 1, 1);
             INSERT INTO attachments (id, project_id, kind, name, media_type, size, data,
                                      created_at, view_id)
                 VALUES (3, 1, 'file', 'f', NULL, 1, 'x', 11, NULL),
                        (7, 1, 'image', 'i', 'image/png', 8, 'iVBORw0KGgo=', 12, 4);",
        )
        .unwrap();
        let attachments = |db: &Connection| -> Vec<String> {
            let all = "SELECT json_array(id, project_id, kind, name, media_type, size, data,
                                         created_at, view_id) FROM attachments ORDER BY id";
            let mut stmt = db.prepare(all).unwrap();
            let rows = stmt.query_map([], |r| r.get(0)).unwrap();
            rows.map(Result::unwrap).collect()
        };
        let before = attachments(&conn);
        drop(conn);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.put_aside(), None);
        assert_eq!(store.get_node(5).unwrap().unwrap().content.text, "hi");
        assert_eq!(before.len(), 2);
        assert_eq!(attachments(&store.db()), before);
        let add =
            "INSERT INTO saved_prompts (window_head, sort_order, created_at, updated_at, text)
                   VALUES (5, 0, 1, 1, 'later')";
        assert_eq!(store.db().execute(add, []).unwrap(), 1);
    }

    #[test]
    fn a_chat_from_before_was_last_used_when_its_newest_message_was_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..6]).unwrap();
        conn.execute_batch(
            r#"INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 1);
             INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, created_at,
                                updated_at)
                 VALUES (1, 1, NULL, 'user', 'done', '{"text":""}', 10, 10),
                        (2, 1, 1, 'assistant', 'done', '{"text":""}', 20, 20),
                        (3, 1, NULL, 'user', 'done', '{"text":""}', 15, 15),
                        (4, 1, NULL, 'user', 'done',
                         '{"text":"","branch_head":true,"branch_of":1}', 30, 30),
                        (5, 1, 4, 'assistant', 'done', '{"text":""}', 31, 31);
             UPDATE nodes SET replaced = 1 WHERE id = 3;
             INSERT INTO nodes (id, project_id, resend_of, role, status, content_json, created_at,
                                updated_at)
                 VALUES (6, 1, 3, 'user', 'done', '{"text":""}', 40, 40);
             INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, created_at,
                                updated_at)
                 VALUES (7, 1, 6, 'assistant', 'done', '{"text":""}', 41, 41);"#,
        )
        .unwrap();
        drop(conn);
        let canvas = Store::open(&path).unwrap().canvas_chats(1).unwrap();
        let used: Vec<_> = (canvas.chats.iter())
            .map(|c| (c.chat_id, c.used_at))
            .collect();
        let all = "a branch and an edit belong to their chat";
        assert_eq!(used, [(3, 41), (1, 31)], "{all}");
    }

    #[test]
    fn an_answer_from_before_the_places_still_counts_as_the_last_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canvas.db");
        let conn = Connection::open(&path).unwrap();
        migrate(&conn, &MIGRATIONS[..15]).unwrap();
        conn.execute_batch(
            r#"INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 1);
             INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, created_at,
                                updated_at)
                 VALUES (1, 1, NULL, 'user', 'done', '{"text":""}', 10, 10),
                        (2, 1, 1, 'assistant', 'done', '{"text":""}', 20, 20),
                        (3, 1, NULL, 'user', 'done', '{"text":""}', 15, 15),
                        (4, 1, NULL, 'user', 'done',
                         '{"text":"","branch_head":true,"branch_of":1}', 30, 30),
                        (5, 1, 4, 'assistant', 'done', '{"text":""}', 31, 31),
                        (6, 1, NULL, 'user', 'done', '{"text":""}', 16, 16);
             UPDATE nodes SET replaced = 1 WHERE id = 3;
             INSERT INTO nodes (id, project_id, resend_of, role, status, content_json, created_at,
                                updated_at)
                 VALUES (7, 1, 3, 'user', 'done', '{"text":""}', 40, 40);
             INSERT INTO canvas_chats (chat_id, project_id, used_at, pinned)
                 VALUES (1, 1, 25, 0), (3, 1, 0, 1), (6, 1, 50, 0);"#,
        )
        .unwrap();
        drop(conn);
        let store = Store::open(&path).unwrap();
        let sql = "SELECT chat_id, used_at, pinned, number, place FROM canvas_chats";
        let db = store.db();
        let mut stmt = db.prepare(sql).unwrap();
        type Stored = (i64, i64, bool, Option<u8>, Option<u8>);
        let rows = stmt.query_map([], |r| Stored::try_from(r)).unwrap();
        let rows: Vec<_> = rows.map(Result::unwrap).collect();
        let want = [
            (1, 31, false, None, None),
            (3, 40, true, None, None),
            (6, 50, false, None, None),
        ];
        assert_eq!(rows, want);
    }

    #[test]
    fn a_number_never_stands_without_a_place_or_twice_on_a_canvas() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("canvas.db")).unwrap();
        let project = store.add_project("/a", "a").unwrap().id;
        let chats = [(); 2].map(|()| {
            let (role, draft) = (Role::User, NodeStatus::Draft);
            let node = store.insert_node(project, None, role, draft, NodeContent::default());
            store
                .use_on_canvas(node.as_ref().unwrap().id, project)
                .unwrap();
            node.unwrap().id
        });
        let put = |chat: i64, spot: [Option<i64>; 2]| {
            let sql = "UPDATE canvas_chats SET number = ?2, place = ?3 WHERE chat_id = ?1";
            store.db().execute(sql, (chat, spot[0], spot[1])).is_ok()
        };
        for wrong in [
            [Some(1), None],
            [None, Some(1)],
            [Some(0), Some(1)],
            [Some(6), Some(1)],
            [Some(1), Some(-1)],
            [Some(1), Some(5)],
        ] {
            assert!(!put(chats[0], wrong), "{wrong:?}");
        }
        assert!(put(chats[0], [Some(1), Some(0)]) && put(chats[1], [Some(5), Some(4)]));
        assert!(!put(chats[1], [Some(1), Some(4)]) && !put(chats[1], [Some(5), Some(0)]));
    }
}
