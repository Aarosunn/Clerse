use super::*;
use clerse_protocol::{NodeContent, NodeStatus, Role};
use std::ffi::OsString;
use std::sync::{Mutex, MutexGuard};

/// Serializes tests in this module that mutate `CLERSE_TRANSCRIPTS_DIR`.
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// Verifies `CLERSE_TRANSCRIPTS_DIR` is set to a directory inside `std::env::temp_dir()` and
/// never points into `~/.claude`. Every `/clear` and sweep test refuses to run without this.
fn require_temp_transcripts_dir() -> Result<PathBuf, String> {
    let raw = std::env::var_os(TRANSCRIPTS_DIR_ENV)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            format!("refusing to run /clear or sweep test: {TRANSCRIPTS_DIR_ENV} is not set")
        })?;
    let path = PathBuf::from(raw);
    let canon_tmp = std::fs::canonicalize(std::env::temp_dir())
        .map_err(|e| format!("cannot canonicalize temp_dir: {e}"))?;
    let canon_path = std::fs::canonicalize(&path).map_err(|e| {
        format!(
            "refusing to run test: {TRANSCRIPTS_DIR_ENV} ({}) does not exist: {e}",
            path.display()
        )
    })?;
    if !canon_path.starts_with(&canon_tmp) {
        return Err(format!(
            "refusing to run test: {TRANSCRIPTS_DIR_ENV} ({}) is outside temp dir ({})",
            canon_path.display(),
            canon_tmp.display()
        ));
    }
    if canon_path
        .components()
        .any(|c| c == Component::Normal(OsStr::new(".claude")))
    {
        return Err(format!(
            "refusing to run test: {TRANSCRIPTS_DIR_ENV} ({}) points into .claude",
            canon_path.display()
        ));
    }
    Ok(canon_path)
}

struct TranscriptsEnvGuard {
    _lock: MutexGuard<'static, ()>,
    prev: Option<OsString>,
    dir: tempfile::TempDir,
}

impl TranscriptsEnvGuard {
    fn new() -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os(TRANSCRIPTS_DIR_ENV);
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: serialized by `ENV_LOCK` for the lifetime of this guard.
        unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, dir.path()) };
        require_temp_transcripts_dir().expect("guard must produce a verified temp dir");
        Self {
            _lock: lock,
            prev,
            dir,
        }
    }

    fn root(&self) -> PathBuf {
        require_temp_transcripts_dir().expect("CLERSE_TRANSCRIPTS_DIR must stay valid")
    }

    fn temp_path(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for TranscriptsEnvGuard {
    fn drop(&mut self) {
        // SAFETY: serialized by `ENV_LOCK`.
        unsafe {
            match &self.prev {
                Some(v) => std::env::set_var(TRANSCRIPTS_DIR_ENV, v),
                None => std::env::remove_var(TRANSCRIPTS_DIR_ENV),
            }
        }
    }
}

const UUID_A: &str = "517bc130-eb58-4bfa-9d11-feafcda18516";
const UUID_B: &str = "f656ea8c-2507-4500-b371-98df6017b6f2";

fn test_store(dir: &Path) -> Store {
    Store::open(&dir.join("sweep.db")).unwrap()
}

fn write_transcript(root: &Path, cwd: &str, sid: &str) -> PathBuf {
    let pdir = root.join(cwd_key(cwd));
    std::fs::create_dir_all(&pdir).unwrap();
    let file = pdir.join(format!("{sid}.jsonl"));
    std::fs::write(&file, "{}\n").unwrap();
    file
}

#[test]
fn test_helper_refuses_missing_or_non_temp_transcripts_dir() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prev = std::env::var_os(TRANSCRIPTS_DIR_ENV);

    // Unset -> refused.
    unsafe { std::env::remove_var(TRANSCRIPTS_DIR_ENV) };
    assert!(require_temp_transcripts_dir().is_err());

    // Empty -> refused.
    unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, "") };
    assert!(require_temp_transcripts_dir().is_err());

    // Outside temp dir (e.g. repo root) -> refused.
    unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, env!("CARGO_MANIFEST_DIR")) };
    assert!(require_temp_transcripts_dir().is_err());

    // Path containing `.claude` even inside temp dir -> refused.
    let tmp = tempfile::tempdir().unwrap();
    let dot_claude = tmp.path().join(".claude").join("projects");
    std::fs::create_dir_all(&dot_claude).unwrap();
    unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, &dot_claude) };
    assert!(require_temp_transcripts_dir().is_err());

    // Valid temp dir -> accepted and matches `transcripts_dir()`.
    let ok_dir = tmp.path().join("ok");
    std::fs::create_dir_all(&ok_dir).unwrap();
    unsafe { std::env::set_var(TRANSCRIPTS_DIR_ENV, &ok_dir) };
    assert!(require_temp_transcripts_dir().is_ok());
    assert_eq!(transcripts_dir(), ok_dir);

    unsafe {
        match prev {
            Some(v) => std::env::set_var(TRANSCRIPTS_DIR_ENV, v),
            None => std::env::remove_var(TRANSCRIPTS_DIR_ENV),
        }
    }
}

#[test]
fn cwd_key_matches_recorded_fixture_rule() {
    // Matches dev/fixtures/claude/session_clear.ndjson & session_fresh.ndjson line 1:
    // cwd "/tmp/clerse-fixture-proj" -> memory_paths.auto ".../-tmp-clerse-fixture-proj/memory/".
    assert_eq!(
        cwd_key("/tmp/clerse-fixture-proj"),
        "-tmp-clerse-fixture-proj"
    );
    assert_eq!(
        cwd_key("/home/user/my_proj.v2/sub dir"),
        "-home-user-my-proj-v2-sub-dir"
    );
}

#[test]
fn sweep_deletes_expired_regular_transcript_and_removes_row() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    let store_dir = tempfile::tempdir().unwrap();
    let store = test_store(store_dir.path());
    let cwd = "/tmp/clerse-fixture-proj";
    let file = write_transcript(&root, cwd, UUID_A);
    let replaced_at = 1_000_000;
    store
        .record_replaced_session(1, UUID_A, cwd, replaced_at)
        .unwrap();

    let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS);
    assert_eq!(report.deleted, 1);
    assert!(!file.exists(), "expired transcript must be unlinked");
    assert!(
        store.list_replaced_sessions().unwrap().is_empty(),
        "handled row must be removed"
    );
}

#[test]
fn deletion_refuses_wrong_file_name() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    let key = cwd_key("/tmp/clerse-fixture-proj");
    let pdir = root.join(&key);
    std::fs::create_dir_all(&pdir).unwrap();
    let decoy = pdir.join(format!("{UUID_A}.jsonl"));
    std::fs::write(&decoy, "keep").unwrap();

    for bad_sid in [
        "not-a-uuid",
        "*",
        "*.jsonl",
        &format!("{UUID_A}.jsonl"),
        &UUID_A.to_ascii_uppercase(),
        &format!("../{UUID_A}"),
        &format!("{UUID_A}/extra"),
        "fake-123-456",
    ] {
        let decoy_named = pdir.join(format!("{bad_sid}.jsonl"));
        let _ = std::fs::write(&decoy_named, "keep");
        let out = delete_transcript_in(&root, &key, bad_sid);
        assert_eq!(
            out,
            DeleteOutcome::Refused("invalid_uuid"),
            "must refuse {bad_sid:?}"
        );
    }
    assert!(decoy.exists(), "valid file must remain untouched");
}

#[test]
fn deletion_refuses_wrong_parent_traversal() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    // Place a real target file outside `root` (sibling dir `escape`) so `../escape` would reach it!
    let outer = tempfile::tempdir().unwrap();
    let sub_root = outer.path().join("transcripts");
    let escape = outer.path().join("escape");
    std::fs::create_dir_all(&sub_root).unwrap();
    std::fs::create_dir_all(&escape).unwrap();
    let victim = escape.join(format!("{UUID_A}.jsonl"));
    std::fs::write(&victim, "precious").unwrap();

    for bad_key in [
        "../escape",
        "..",
        ".",
        "",
        "a/b",
        &format!("../{}", escape.file_name().unwrap().to_string_lossy()),
    ] {
        let out = delete_transcript_in(&sub_root, bad_key, UUID_A);
        assert_eq!(
            out,
            DeleteOutcome::Refused("invalid_cwd_key"),
            "must refuse traversal key {bad_key:?}"
        );
    }
    assert!(
        victim.exists(),
        "file outside transcripts root must survive"
    );
    let _ = root;
}

#[cfg(unix)]
#[test]
fn deletion_refuses_symlinked_file() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    let key = cwd_key("/tmp/clerse-fixture-proj");
    let pdir = root.join(&key);
    std::fs::create_dir_all(&pdir).unwrap();

    let outside = tempfile::tempdir().unwrap();
    let real_target = outside.path().join("secret.jsonl");
    std::fs::write(&real_target, "do not delete").unwrap();

    let link = pdir.join(format!("{UUID_A}.jsonl"));
    std::os::unix::fs::symlink(&real_target, &link).unwrap();

    let out = delete_transcript_in(&root, &key, UUID_A);
    assert_eq!(out, DeleteOutcome::Refused("symlinked_file"));
    assert!(
        std::fs::symlink_metadata(&link).is_ok(),
        "symlink itself must be kept"
    );
    assert!(real_target.exists(), "symlink target must be kept");
}

#[cfg(unix)]
#[test]
fn deletion_refuses_symlinked_parent_dir() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    let key = cwd_key("/tmp/clerse-fixture-proj");

    let outside = tempfile::tempdir().unwrap();
    let victim = outside.path().join(format!("{UUID_A}.jsonl"));
    std::fs::write(&victim, "do not delete").unwrap();

    let link_dir = root.join(&key);
    std::os::unix::fs::symlink(outside.path(), &link_dir).unwrap();

    let out = delete_transcript_in(&root, &key, UUID_A);
    assert_eq!(out, DeleteOutcome::Refused("symlinked_parent"));
    assert!(victim.exists(), "file inside symlinked parent must be kept");
}

#[test]
fn deletion_refuses_directory_named_like_transcript() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    let key = cwd_key("/tmp/clerse-fixture-proj");
    let dir_target = root.join(&key).join(format!("{UUID_A}.jsonl"));
    std::fs::create_dir_all(&dir_target).unwrap();

    let out = delete_transcript_in(&root, &key, UUID_A);
    assert_eq!(out, DeleteOutcome::Refused("not_regular_file"));
    assert!(dir_target.is_dir(), "directory must never be deleted");
}

#[test]
fn sweep_keeps_transcript_when_retention_not_elapsed() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    let store = test_store(guard.temp_path());
    let cwd = "/tmp/clerse-fixture-proj";
    let file = write_transcript(&root, cwd, UUID_A);
    let replaced_at = 10_000_000;
    store
        .record_replaced_session(1, UUID_A, cwd, replaced_at)
        .unwrap();

    // 1 millisecond before 7 days elapse -> must be kept.
    let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS - 1);
    assert_eq!(report.skipped_retention, 1);
    assert_eq!(report.deleted, 0);
    assert!(file.exists(), "transcript within 7-day retention must stay");
    assert_eq!(store.list_replaced_sessions().unwrap().len(), 1);
}

#[test]
fn sweep_protects_current_session_of_any_window() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    let store = test_store(guard.temp_path());
    let cwd = "/tmp/clerse-fixture-proj";
    let p = store.add_project(cwd, "proj").unwrap();

    // Active window R currently at session UUID_A.
    let r = store
        .insert_node(
            p.id,
            None,
            Role::User,
            NodeStatus::Done,
            NodeContent::default(),
        )
        .unwrap();
    let mut a1 = store
        .insert_node(
            p.id,
            Some(r.id),
            Role::Assistant,
            NodeStatus::Done,
            NodeContent::default(),
        )
        .unwrap();
    a1.claude_session_id = Some(UUID_A.into());
    store.save_node(&a1).unwrap();

    let file_a = write_transcript(&root, cwd, UUID_A);
    let replaced_at = 1_000;
    store
        .record_replaced_session(1, UUID_A, cwd, replaced_at)
        .unwrap();

    // Even past 7 days, UUID_A is still the current session of R -> must NOT be deleted.
    let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS + 1000);
    assert_eq!(report.protected_current, 1);
    assert_eq!(report.deleted, 0);
    assert!(
        file_a.exists(),
        "current window session must never be deleted"
    );

    // Now clear R, AND create an unsent draft branch from A1 -> UUID_A is STILL protected by
    // the draft branch; meanwhile another replaced session UUID_B (not current anywhere) IS deleted.
    store
        .clear_window(r.id, 1, cwd, &[(1, UUID_A.into())], &[], replaced_at)
        .unwrap();
    let draft = store
        .insert_node(
            p.id,
            Some(a1.id),
            Role::User,
            NodeStatus::Draft,
            NodeContent::default(),
        )
        .unwrap();
    store
        .set_setting(
            &format!("window:{}", draft.id),
            "permission_mode",
            &serde_json::json!("auto"),
        )
        .unwrap();
    let file_b = write_transcript(&root, cwd, UUID_B);
    store
        .record_replaced_session(1, UUID_B, cwd, replaced_at)
        .unwrap();

    let report2 = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS + 1000);
    assert_eq!(report2.protected_current, 1);
    assert_eq!(report2.deleted, 1);
    assert!(
        file_a.exists(),
        "draft branch's pending resume session must stay"
    );
    assert!(
        !file_b.exists(),
        "unprotected expired session must be deleted"
    );
}

#[test]
fn sweep_looks_in_the_folder_the_account_had_when_the_session_was_replaced() {
    let guard = TranscriptsEnvGuard::new();
    let store = test_store(guard.temp_path());
    let own = guard.temp_path().join("second");
    let second = store
        .add_account(&crate::data::store::AccountRow {
            id: 0,
            driver: clerse_protocol::Driver::Claude,
            name: "Second".into(),
            bin: None,
            config_dir: Some(own.to_string_lossy().into_owned()),
        })
        .unwrap();
    let cwd = "/tmp/proj";
    let first_file = write_transcript(&guard.root(), cwd, UUID_A);
    let second_file = write_transcript(&own.join("projects"), cwd, UUID_A);
    store
        .record_replaced_session(second, UUID_A, cwd, 1_000)
        .unwrap();
    // The account has another folder since then: the transcript is still in the first one.
    let moved = guard.temp_path().join("moved");
    std::fs::create_dir_all(moved.join("projects").join(cwd_key(cwd))).unwrap();
    let mut account = store.account(second).unwrap().unwrap();
    account.config_dir = Some(moved.to_string_lossy().into_owned());
    store.save_account(&account).unwrap();
    let report = sweep_replaced_sessions(&store, &guard.root(), 1_000 + RETENTION_MS);
    assert_eq!(report.deleted, 1);
    assert!(!second_file.exists(), "the second account's transcript");
    assert!(first_file.exists(), "not the first account's");
}

#[test]
fn the_sweep_ignores_codex_sessions() {
    let guard = TranscriptsEnvGuard::new();
    let store = test_store(guard.temp_path());
    let own = guard.temp_path().join("codex");
    let add = |config_dir| {
        let row = crate::data::store::AccountRow {
            id: 0,
            driver: Driver::Codex,
            name: "Codex".into(),
            bin: None,
            config_dir,
        };
        store.add_account(&row).unwrap()
    };
    let cwd = "/tmp/proj";
    // The same ids as files where a Claude session would be.
    let files = [
        write_transcript(&guard.root(), cwd, UUID_A),
        write_transcript(&own.join("projects"), cwd, UUID_B),
    ];
    let with_folder = Some(own.to_string_lossy().into_owned());
    for (account, id) in [(add(None), UUID_A), (add(with_folder), UUID_B)] {
        (store.record_replaced_session(account, id, cwd, 1_000)).unwrap();
    }
    let report = sweep_replaced_sessions(&store, &guard.root(), 1_000 + RETENTION_MS);
    assert_eq!((report.deleted, report.already_gone), (0, 0));
    assert!(files.iter().all(|f| f.exists()));
    assert_eq!(store.list_replaced_sessions().unwrap().len(), 2);
}

#[test]
fn sweep_removes_row_without_error_when_file_already_gone() {
    let guard = TranscriptsEnvGuard::new();
    let root = guard.root();
    let store = test_store(guard.temp_path());
    let cwd = "/tmp/clerse-fixture-proj";
    let replaced_at = 1_000;
    // Case 1: project dir exists, file missing.
    std::fs::create_dir_all(root.join(cwd_key(cwd))).unwrap();
    store
        .record_replaced_session(1, UUID_A, cwd, replaced_at)
        .unwrap();
    // Case 2: project dir itself missing.
    store
        .record_replaced_session(1, UUID_B, "/tmp/never-created", replaced_at)
        .unwrap();

    let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS);
    assert_eq!(report.already_gone, 2);
    assert_eq!(report.deleted, 0);
    assert_eq!(report.refused, 0);
    assert!(
        store.list_replaced_sessions().unwrap().is_empty(),
        "already-gone rows must be cleaned up with no error"
    );
}

#[test]
fn delete_transcript_distinguishes_missing_parent_dir_from_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Parent dir missing (e.g. shortened hash-suffix cwd_key mismatch) -> ParentMissing.
    assert_eq!(
        delete_transcript_in(root, "-tmp-shortened-hash-mismatch", UUID_A),
        DeleteOutcome::ParentMissing
    );

    // Parent dir exists, transcript file missing -> AlreadyGone.
    std::fs::create_dir_all(root.join("-tmp-existing-dir")).unwrap();
    assert_eq!(
        delete_transcript_in(root, "-tmp-existing-dir", UUID_A),
        DeleteOutcome::AlreadyGone
    );
}

/// `/clear` is whole or not at all: else the next message starts afresh in a chat that looks as
/// before, and a second `/clear` finds nothing to do.
#[test]
fn a_clear_that_cannot_be_stored_whole_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(test_store(dir.path()));
    let p = app.store.add_project("/tmp/whole", "demo").unwrap().id;
    let node = |parent, role, branch_head| {
        let content = NodeContent {
            branch_head,
            title: Some("a title".into()),
            ..Default::default()
        };
        (app.store
            .insert_node(p, parent, role, NodeStatus::Done, content))
        .unwrap()
        .id
    };
    let root = node(None, Role::User, false);
    let reply = node(Some(root), Role::Assistant, false);
    let branch = node(Some(reply), Role::User, true);
    mode::mark_window_head(&app.store, branch, Default::default()).unwrap();
    let before = app.store.list_visible_nodes(p).unwrap();
    app.store.refuse_detaching();
    let mut events = app.events.subscribe();
    assert!(clear_window(&app, root).is_err());
    assert_eq!(app.store.window_epoch(root).unwrap(), 0);
    assert_eq!(app.store.list_visible_nodes(p).unwrap(), before);
    assert!(events.try_recv().is_err(), "nothing has happened");
}

#[test]
fn epoch_suffix_drops_everything_at_or_before_the_last_clear_boundary() {
    let mk = |id: NodeId, session_epoch: u32| Step {
        id,
        first: id,
        role: if id % 2 == 1 {
            Role::User
        } else {
            Role::Assistant
        },
        status: NodeStatus::Done,
        account_id: 1,
        session_epoch,
        has_session: false,
    };
    let chain = vec![mk(1, 0), mk(2, 0), mk(3, 1), mk(4, 1)];
    let ids = |v: &[Step]| v.iter().map(|n| n.id).collect::<Vec<_>>();
    assert_eq!(ids(epoch_suffix(&chain[..2], 0)), vec![1, 2]);
    assert_eq!(ids(epoch_suffix(&chain[..2], 1)), Vec::<NodeId>::new());
    assert_eq!(ids(epoch_suffix(&chain, 1)), vec![3, 4]);
    assert_eq!(ids(epoch_suffix(&chain, 2)), Vec::<NodeId>::new());
}
