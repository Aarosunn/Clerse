use super::*;
use crate::features::trash::{Trash, Trashed, TrashedSession, trash_session};
use clerse_protocol::{NodeContent, NodeStatus, Role};
use std::collections::BTreeMap;
use std::os::unix::fs::{PermissionsExt, symlink};

struct Transcripts(tempfile::TempDir);

impl Transcripts {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn root(&self) -> PathBuf {
        self.0.path().canonicalize().unwrap()
    }

    fn temp_path(&self) -> &Path {
        self.0.path()
    }
}

const UUID_A: &str = "517bc130-eb58-4bfa-9d11-feafcda18516";
const UUID_B: &str = "f656ea8c-2507-4500-b371-98df6017b6f2";

pub(in crate::features) fn test_store(dir: &Path) -> Store {
    Store::open(&dir.join("sweep.db")).unwrap()
}

fn write_transcript(root: &Path, cwd: &str, sid: &str) -> PathBuf {
    let pdir = root.join(cwd_key(cwd));
    std::fs::create_dir_all(&pdir).unwrap();
    let file = pdir.join(format!("{sid}.jsonl"));
    std::fs::write(&file, "{}\n").unwrap();
    file
}

fn write_session_folder(root: &Path, cwd: &str, sid: &str) {
    let folder = root.join(cwd_key(cwd)).join(sid);
    std::fs::create_dir_all(folder.join("tool-results")).unwrap();
    std::fs::write(folder.join("tool-results/b1.txt"), "long output").unwrap();
}

#[test]
fn the_transcripts_are_where_the_variable_says_unless_it_is_empty() {
    let ours = PathBuf::from("/tmp/clerse-transcripts");
    assert_eq!(transcripts_dir_from(Some(ours.clone().into())), ours);
    let claudes = Path::new(".claude").join("projects");
    assert!(transcripts_dir_from(Some("".into())).ends_with(&claudes));
    assert!(transcripts_dir_from(None).ends_with(&claudes));
}

#[test]
fn cwd_key_matches_recorded_fixture_rule() {
    // dev/fixtures/claude/session_clear.ndjson, line 1.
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
    let guard = Transcripts::new();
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
fn the_sweep_leaves_the_folder_beside_a_session_where_it_is() {
    let guard = Transcripts::new();
    let store_dir = tempfile::tempdir().unwrap();
    let store = test_store(store_dir.path());
    let cwd = "/tmp/clerse-fixture-proj";
    let file = write_transcript(&guard.root(), cwd, UUID_A);
    for session in [UUID_A, UUID_B] {
        write_session_folder(&guard.root(), cwd, session);
        (store.record_replaced_session(1, session, cwd, 1_000)).unwrap();
    }
    let mut expected = all_in(&guard.root());
    expected.remove(&file);

    let report = sweep_replaced_sessions(&store, &guard.root(), 1_000 + RETENTION_MS);
    assert_eq!((report.deleted, report.already_gone), (1, 1));
    assert_eq!(all_in(&guard.root()), expected);
    assert!(store.list_replaced_sessions().unwrap().is_empty());
}

#[test]
fn of_two_expired_sessions_the_one_in_use_again_keeps_its_transcript() {
    let guard = Transcripts::new();
    let store_dir = tempfile::tempdir().unwrap();
    let store = test_store(store_dir.path());
    let cwd = "/tmp/clerse-fixture-proj";
    let project = store.add_project(cwd, "demo").unwrap().id;
    let add = |parent, role| {
        let (done, content) = (NodeStatus::Done, NodeContent::default());
        (store.insert_node(project, parent, role, done, content)).unwrap()
    };
    let message = add(None, Role::User).id;
    let mut reply = add(Some(message), Role::Assistant);
    reply.claude_session_id = Some(UUID_A.into());
    store.save_node(&reply).unwrap();
    assert!(store.soft_delete_node(message).unwrap());
    let [again, over] = [UUID_A, UUID_B].map(|session| {
        store
            .record_replaced_session(1, session, cwd, 1_000)
            .unwrap();
        write_transcript(&guard.root(), cwd, session)
    });
    assert!(store.current_window_sessions().unwrap().is_empty());
    assert!(store.restore_node(message).unwrap());

    let report = sweep_replaced_sessions(&store, &guard.root(), 1_000 + RETENTION_MS);
    assert_eq!((report.protected_current, report.deleted), (1, 1));
    assert!(again.exists() && !over.exists());
    let left = store.list_replaced_sessions().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].session_id, UUID_A);
}

#[test]
fn deletion_refuses_wrong_file_name() {
    let guard = Transcripts::new();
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
        let out = delete_transcript_in(&root, &key, bad_sid, &HashSet::new());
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
    let guard = Transcripts::new();
    let root = guard.root();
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
        let out = delete_transcript_in(&sub_root, bad_key, UUID_A, &HashSet::new());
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
    let guard = Transcripts::new();
    let root = guard.root();
    let key = cwd_key("/tmp/clerse-fixture-proj");
    let pdir = root.join(&key);
    std::fs::create_dir_all(&pdir).unwrap();

    let outside = tempfile::tempdir().unwrap();
    let real_target = outside.path().join("secret.jsonl");
    std::fs::write(&real_target, "do not delete").unwrap();

    let link = pdir.join(format!("{UUID_A}.jsonl"));
    std::os::unix::fs::symlink(&real_target, &link).unwrap();

    let out = delete_transcript_in(&root, &key, UUID_A, &HashSet::new());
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
    let guard = Transcripts::new();
    let root = guard.root();
    let key = cwd_key("/tmp/clerse-fixture-proj");

    let outside = tempfile::tempdir().unwrap();
    let victim = outside.path().join(format!("{UUID_A}.jsonl"));
    std::fs::write(&victim, "do not delete").unwrap();

    let link_dir = root.join(&key);
    std::os::unix::fs::symlink(outside.path(), &link_dir).unwrap();

    let out = delete_transcript_in(&root, &key, UUID_A, &HashSet::new());
    assert_eq!(out, DeleteOutcome::Refused("symlinked_parent"));
    assert!(victim.exists(), "file inside symlinked parent must be kept");
}

#[test]
fn deletion_refuses_directory_named_like_transcript() {
    let guard = Transcripts::new();
    let root = guard.root();
    let key = cwd_key("/tmp/clerse-fixture-proj");
    let dir_target = root.join(&key).join(format!("{UUID_A}.jsonl"));
    std::fs::create_dir_all(&dir_target).unwrap();

    let out = delete_transcript_in(&root, &key, UUID_A, &HashSet::new());
    assert_eq!(out, DeleteOutcome::Refused("not_regular_file"));
    assert!(dir_target.is_dir(), "directory must never be deleted");
}

#[test]
fn sweep_keeps_transcript_when_retention_not_elapsed() {
    let guard = Transcripts::new();
    let root = guard.root();
    let store = test_store(guard.temp_path());
    let cwd = "/tmp/clerse-fixture-proj";
    let file = write_transcript(&root, cwd, UUID_A);
    let replaced_at = 10_000_000;
    store
        .record_replaced_session(1, UUID_A, cwd, replaced_at)
        .unwrap();

    let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS - 1);
    assert_eq!(report.skipped_retention, 1);
    assert_eq!(report.deleted, 0);
    assert!(file.exists(), "transcript within 7-day retention must stay");
    assert_eq!(store.list_replaced_sessions().unwrap().len(), 1);
}

#[test]
fn sweep_protects_current_session_of_any_window() {
    let guard = Transcripts::new();
    let root = guard.root();
    let store = test_store(guard.temp_path());
    let cwd = "/tmp/clerse-fixture-proj";
    let p = store.add_project(cwd, "proj").unwrap();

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

    let report = sweep_replaced_sessions(&store, &root, replaced_at + RETENTION_MS + 1000);
    assert_eq!(report.protected_current, 1);
    assert_eq!(report.deleted, 0);
    assert!(
        file_a.exists(),
        "current window session must never be deleted"
    );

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
    let guard = Transcripts::new();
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
fn the_sweep_leaves_the_files_of_codex_sessions_and_forgets_their_rows() {
    let guard = Transcripts::new();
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
    assert!(store.list_replaced_sessions().unwrap().is_empty());
}

#[test]
fn sweep_removes_row_without_error_when_file_already_gone() {
    let guard = Transcripts::new();
    let root = guard.root();
    let store = test_store(guard.temp_path());
    let cwd = "/tmp/clerse-fixture-proj";
    let replaced_at = 1_000;
    std::fs::create_dir_all(root.join(cwd_key(cwd))).unwrap();
    store
        .record_replaced_session(1, UUID_A, cwd, replaced_at)
        .unwrap();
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

    assert_eq!(
        delete_transcript_in(
            root,
            "-tmp-shortened-hash-mismatch",
            UUID_A,
            &HashSet::new()
        ),
        DeleteOutcome::ParentMissing
    );

    std::fs::create_dir_all(root.join("-tmp-existing-dir")).unwrap();
    assert_eq!(
        delete_transcript_in(root, "-tmp-existing-dir", UUID_A, &HashSet::new()),
        DeleteOutcome::AlreadyGone
    );
}

const KEY: &str = "-tmp-clerse-fixture-proj";

pub(in crate::features) fn all_in(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let (path, kind) = (entry.path(), entry.file_type().unwrap());
        if kind.is_dir() {
            found.extend(all_in(&path));
        }
        let holds = if kind.is_file() {
            std::fs::read(&path).unwrap()
        } else {
            format!("{kind:?}").into()
        };
        found.insert(path, holds);
    }
    found
}

fn by_the_sweep_and_the_trash(
    dir: &Path,
    key: &str,
    session: &str,
    needed: &[&str],
) -> (DeleteOutcome, TrashedSession) {
    let root = dir.join("projects");
    let needed = needed.iter().map(|&id| id.to_owned()).collect();
    let trash = Trash::Freedesktop(dir.join("Trash"));
    let now = jiff::Timestamp::UNIX_EPOCH.to_zoned(jiff::tz::TimeZone::UTC);
    (
        delete_transcript_in(&root, key, session, &needed),
        trash_session(Some(&trash), &root, key, session, &needed, &now),
    )
}

fn assert_stays(trashed: &Trashed, reason: &str, case: &str) {
    assert!(
        matches!(trashed, Trashed::Stays(why) if why.contains(reason)),
        "{case}: {trashed:?}"
    );
}

fn both_keep(
    change: fn(&Path),
    [key, session]: [&str; 2],
    needed: &[&str],
    sweep: &DeleteOutcome,
    [file_reason, folder_reason]: [&str; 2],
) {
    let dir = tempfile::tempdir().unwrap();
    write_transcript(&dir.path().join("projects"), KEY, UUID_A);
    write_session_folder(&dir.path().join("projects"), KEY, UUID_A);
    change(dir.path());
    let before = all_in(dir.path());
    let (swept, trashed) = by_the_sweep_and_the_trash(dir.path(), key, session, needed);
    let case = format!("{key:?} {session:?}: {file_reason}");
    assert_eq!(&swept, sweep, "{case}");
    assert_stays(&trashed.file, file_reason, &case);
    assert_stays(&trashed.folder, folder_reason, &case);
    assert_eq!(all_in(dir.path()), before, "{case}");
}

#[test]
fn the_sweep_and_the_trash_keep_what_has_a_wrong_name_or_is_still_needed() {
    let upper = UUID_A.to_ascii_uppercase();
    let outside = format!("../projects/{KEY}");
    let no_uuid = (
        DeleteOutcome::Refused("invalid_uuid"),
        "not a canonical UUID",
    );
    let no_key = DeleteOutcome::Refused("invalid_cwd_key");
    let needed = (DeleteOutcome::Needed, "a chat or a branch still needs it");
    for (key, session, needed, (sweep, reason)) in [
        (KEY, upper.as_str(), &[][..], no_uuid.clone()),
        (KEY, "../projects", &[], no_uuid),
        ("", UUID_A, &[], (no_key.clone(), "invalid cwd key")),
        (&outside, UUID_A, &[], (no_key.clone(), "invalid cwd key")),
        ("..", UUID_A, &[], (no_key, "non-normal cwd key")),
        (KEY, UUID_A, &[UUID_B, UUID_A], needed.clone()),
        (KEY, "not-a-uuid", &["not-a-uuid"], needed),
    ] {
        let also_in_capitals = |dir: &Path| {
            let name = format!("{}.jsonl", UUID_A.to_ascii_uppercase());
            std::fs::write(dir.join("projects").join(KEY).join(name), "keep").unwrap();
            write_session_folder(&dir.join("projects"), KEY, &UUID_A.to_ascii_uppercase());
        };
        let reasons = [reason, reason];
        both_keep(also_in_capitals, [key, session], needed, &sweep, reasons);
    }
}

#[test]
fn the_sweep_and_the_trash_keep_what_is_a_link_or_of_another_kind() {
    fn turn_into_a_link(path: &Path) {
        let name = path.file_name().unwrap().to_str().unwrap();
        let real = path.with_file_name(format!("{name}.real"));
        std::fs::rename(path, &real).unwrap();
        symlink(real, path).unwrap();
    }
    fn turn_into_a_file(folder: &Path) {
        std::fs::remove_dir_all(folder).unwrap();
        std::fs::write(folder, "keep").unwrap();
    }
    fn folder(dir: &Path) -> PathBuf {
        dir.join("projects").join(KEY)
    }
    fn file(dir: &Path) -> PathBuf {
        folder(dir).join(format!("{UUID_A}.jsonl"))
    }
    fn beside(dir: &Path) -> PathBuf {
        folder(dir).join(UUID_A)
    }
    let cases: [(fn(&Path), _, _); 6] = [
        (
            |dir| turn_into_a_link(&dir.join("projects")),
            "root_not_dir",
            ["not a regular directory"; 2],
        ),
        (
            |dir| turn_into_a_file(&dir.join("projects")),
            "root_not_dir",
            ["not a regular directory"; 2],
        ),
        (
            |dir| turn_into_a_link(&folder(dir)),
            "symlinked_parent",
            ["symlinked parent dir"; 2],
        ),
        (
            |dir| turn_into_a_file(&folder(dir)),
            "parent_not_dir",
            ["non-directory parent"; 2],
        ),
        (
            |dir| {
                turn_into_a_link(&file(dir));
                turn_into_a_link(&beside(dir));
            },
            "symlinked_file",
            ["symlinked file", "symlinked folder"],
        ),
        (
            |dir| {
                std::fs::remove_file(file(dir)).unwrap();
                std::fs::create_dir(file(dir)).unwrap();
                turn_into_a_file(&beside(dir));
            },
            "not_regular_file",
            ["non-regular file", "non-folder"],
        ),
    ];
    for (change, code, reasons) in cases {
        both_keep(
            change,
            [KEY, UUID_A],
            &[],
            &DeleteOutcome::Refused(code),
            reasons,
        );
    }
}

#[test]
fn the_sweep_and_the_trash_keep_what_they_cannot_look_at() {
    for (shut, mode, code, reason) in [
        ("", 0o000, "root_stat_failed", "could not stat root"),
        (
            "projects",
            0o000,
            "parent_stat_failed",
            "could not stat parent",
        ),
        (
            "projects/-tmp-clerse-fixture-proj",
            0o600,
            "file_stat_failed",
            "could not stat ",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_transcript(&dir.path().join("projects"), KEY, UUID_A);
        write_session_folder(&dir.path().join("projects"), KEY, UUID_A);
        let before = all_in(dir.path());
        let set = |mode| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(dir.path().join(shut), mode).unwrap();
        };
        set(mode);
        let (swept, trashed) = by_the_sweep_and_the_trash(dir.path(), KEY, UUID_A, &[]);
        set(0o700);
        assert_eq!(swept, DeleteOutcome::Refused(code));
        assert_stays(&trashed.file, reason, code);
        assert_stays(&trashed.folder, reason, code);
        assert_eq!(all_in(dir.path()), before, "{code}");
    }
}

#[test]
fn the_sweep_and_the_trash_find_nothing_where_the_file_its_folder_or_the_root_is_gone() {
    for (gone, sweep) in [
        ("projects", DeleteOutcome::AlreadyGone),
        (
            "projects/-tmp-clerse-fixture-proj",
            DeleteOutcome::ParentMissing,
        ),
        (
            "projects/-tmp-clerse-fixture-proj/517bc130-eb58-4bfa-9d11-feafcda18516.jsonl",
            DeleteOutcome::AlreadyGone,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("projects").join(KEY);
        std::fs::create_dir_all(&folder).unwrap();
        if folder.starts_with(dir.path().join(gone)) {
            std::fs::remove_dir_all(dir.path().join(gone)).unwrap();
        }
        let both = by_the_sweep_and_the_trash(dir.path(), KEY, UUID_A, &[]);
        let (file, folder) = (Trashed::WasGone, Trashed::WasGone);
        assert_eq!(both, (sweep, TrashedSession { file, folder }), "{gone}");
        assert!(!dir.path().join("Trash").exists(), "{gone}");
    }
}
