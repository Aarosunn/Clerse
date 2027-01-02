use super::*;
use crate::features::trash::{
    Trash, Trashed, TrashedSession, WipedSession, look_at_session, trash_session,
};
use clerse_protocol::{NodeContent, NodeStatus, Role};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::unix::fs::{PermissionsExt, symlink};

fn delete_transcript_in(
    root: &Path,
    key: &str,
    session_id: &str,
    needed: &HashSet<String>,
) -> DeleteOutcome {
    only_our_transcript(root, key, session_id, needed).map_or_else(
        |outcome| outcome,
        |seen| delete_unchanged_transcript(root, key, session_id, needed, seen),
    )
}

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

fn long_path(length: usize, end: &str) -> String {
    let start = "/home/user/";
    let middle = length - start.len() - end.len();
    format!("{start}{}{end}", "x".repeat(middle))
}

fn long_key(length: usize) -> String {
    let start = "-home-user-";
    format!("{start}{}", "x".repeat(length - start.len()))
}

#[test]
fn a_path_of_200_characters_keeps_its_whole_name() {
    assert_eq!(cwd_key(&long_path(200, "")), long_key(200));
}

#[test]
fn a_longer_path_has_200_letters_of_its_name_and_the_hash_of_the_path() {
    for (length, end, hash) in [
        (201, "", "9wztfn"),
        (210, "", "3j2vpx"),
        (270, "", "3xjjx1"),
        (210, "a", "3j2vpa"),
        (210, "b", "3j2vpb"),
        (210, "aujhkzwa", "0"),
        (210, "awwhuzdc", "zik0zk"),
    ] {
        let path = long_path(length, end);
        assert_eq!(path.len(), length);
        assert_eq!(cwd_key(&path), format!("{}-{hash}", long_key(200)));
    }
}

#[test]
fn the_hash_of_a_long_path_counts_utf_16_units() {
    let start = long_path(209, "");
    for (end, hash) in [("é", "3j2vt2"), ("😀", "wloviy")] {
        let key = cwd_key(&format!("{start}{end}"));
        assert_eq!(key, format!("{}-{hash}", long_key(200)), "{end}");
    }
}

#[test]
fn the_hash_of_a_long_path_is_not_padded() {
    let path = format!("/home/user/work-123/{}", "x".repeat(190));
    let key = format!("-home-user-work-123-{}-adnbq", "x".repeat(180));
    assert_eq!(cwd_key(&path), key);
}

#[test]
fn the_sweep_deletes_the_session_of_a_long_path_and_leaves_the_one_beside_it() {
    let guard = Transcripts::new();
    let store = test_store(guard.temp_path());
    let write = |hash: &str| {
        let folder = guard.root().join(format!("{}-{hash}", long_key(200)));
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join(format!("{UUID_A}.jsonl"));
        std::fs::write(&file, "{}\n").unwrap();
        file
    };
    let (replaced, beside) = (write("3j2vpa"), write("3j2vpb"));
    (store.record_replaced_session(1, UUID_A, &long_path(210, "a"), 1_000)).unwrap();

    let sweep = |now| sweep_replaced_sessions(&store, &guard.root(), now);
    let early = sweep(1_000 + RETENTION_MS - 1);
    assert_eq!((early.skipped_retention, early.deleted), (1, 0));
    assert!(replaced.exists());

    let due = sweep(1_000 + RETENTION_MS);
    assert_eq!((due.deleted, due.already_gone), (1, 0));
    assert!(!replaced.exists());
    assert!(beside.exists());
    assert!(store.list_replaced_sessions().unwrap().is_empty());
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

    let ran = crate::data::store::Replaced {
        account: 1,
        session: UUID_A.into(),
        cwd: cwd.into(),
    };
    store
        .clear_window(r.id, 1, &[ran], &[], replaced_at)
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
    let swept = delete_transcript_in(&root, key, session, &needed);
    let wiped = WipedSession {
        transcripts_dir: &root,
        cwd_key: key,
        session_id: session,
        wiped_at: 0,
    };
    let seen = look_at_session(wiped, &needed);
    (swept, trash_session(seen, Some(&trash), &needed, &now))
}

fn assert_stays(trashed: &Trashed, reason: &str, case: &str) {
    assert!(
        matches!(trashed, Trashed::Stays(why) if why.contains(reason)),
        "{case}: {trashed:?}"
    );
}

fn assert_refused(trashed: &Trashed, reason: &str, case: &str) {
    assert!(
        matches!(trashed, Trashed::Refused(why) if why.contains(reason)),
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
    if let DeleteOutcome::Refused(_) = sweep {
        assert_refused(&trashed.file, file_reason, &case);
        assert_refused(&trashed.folder, folder_reason, &case);
    } else {
        let (file, folder) = (Trashed::StillNeeded, Trashed::StillNeeded);
        assert_eq!(trashed, TrashedSession { file, folder }, "{case}");
    }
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
            ["symlinked file"; 2],
        ),
        (
            |dir| {
                std::fs::remove_file(file(dir)).unwrap();
                std::fs::create_dir(file(dir)).unwrap();
                turn_into_a_file(&beside(dir));
            },
            "not_regular_file",
            ["non-regular file"; 2],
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
        let trashed = match gone {
            "projects" => Trashed::ProjectsNotFound(dir.path().join(gone)),
            _ if sweep == DeleteOutcome::ParentMissing => Trashed::ProjectFolderNotFound(folder),
            _ => Trashed::WasGone,
        };
        let (file, folder) = (trashed.clone(), trashed);
        assert_eq!(both, (sweep, TrashedSession { file, folder }), "{gone}");
        assert!(!dir.path().join("Trash").exists(), "{gone}");
    }
}

const CWD: &str = "/tmp/clerse-fixture-proj";
const EIGHT_DAYS_LATER: i64 = 1_000 + 8 * 24 * 60 * 60 * 1000;

pub(in crate::features) fn said_by(program: &str, kind: &str, text: &str) -> Value {
    json!({
        "type": kind,
        "uuid": text,
        "isSidechain": false,
        "message": {"role": kind, "content": text},
        "entrypoint": program,
    })
}

pub(in crate::features) fn with(mut row: Value, key: &str, value: Value) -> Value {
    row[key] = value;
    row
}

fn without_program(mut row: Value) -> Value {
    row.as_object_mut().unwrap().remove("entrypoint").unwrap();
    row
}

pub(in crate::features) fn lines(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

fn write_session(root: &Path, session: &str, text: &str) -> PathBuf {
    let file = write_transcript(root, CWD, session);
    std::fs::write(&file, text).unwrap();
    file
}

fn waiting(store: &Store) -> Vec<String> {
    let rows = store.list_replaced_sessions().unwrap();
    rows.into_iter().map(|row| row.session_id).collect()
}

fn account_in(store: &Store, folder: &Path) -> clerse_protocol::AccountId {
    let row = crate::data::store::AccountRow {
        id: 0,
        driver: Driver::Claude,
        name: "Second".into(),
        bin: None,
        config_dir: Some(folder.to_string_lossy().into_owned()),
    };
    store.add_account(&row).unwrap()
}

#[test]
fn the_sweep_keeps_a_session_that_another_program_wrote_a_message_to() {
    let ours = || said_by("clerse", "user", "u1");
    let our_reply = || said_by("clerse", "assistant", "a1");
    let after = |row, parent: &str| with(row, "parentUuid", json!(parent));
    let queued = json!({"type": "queued_command", "commandMode": "prompt", "prompt": "And this"});
    let listed = json!({"type": "skill_listing", "content": "review"});
    let attachment = |what| with(said_by("cli", "attachment", "x1"), "attachment", what);
    let cut = |text: &str, at: &str| text.split_once(at).unwrap().0.to_owned();
    let broken = cut(&our_reply().to_string(), "\"uuid\"");
    let cut_after_its_program =
        r#"{"type":"user","message":{"content":"Typed"},"entrypoint":"cli","cwd":"/tm"#;
    let attached = |cut: &str| {
        let row = r#"{"type":"attachment","entrypoint":"cli","attachment":"#;
        format!("{}{row}{cut}", lines(&[ours()]))
    };
    let damaged = r#"{"uuid":"u2","type":"user","entrypoint":"cli","message":{"content":"Typed"#;
    let written_again = without_program(said_by("clerse", "user", "u2"));
    let of_a_subagent = r#"{"isSidechain":true,"type":"user","entrypoint":"cli","cwd":"/tm"#;
    let of_no_message = r#"{"type":"system","entrypoint":"cli","cwd":"/tm"#;
    let of_no_kind = r#"{"entrypoint":"cli","cwd":"/tm"#;
    let old_line = [
        ours(),
        after(said_by("cli", "user", "u2"), "u1"),
        after(said_by("clerse", "user", "u3"), "u1"),
        after(our_reply(), "u3"),
    ];
    for (case, text, stays) in [
        ("only ours", lines(&[ours(), our_reply()]), false),
        (
            "no row names its program",
            lines(&[ours(), our_reply()].map(without_program)),
            false,
        ),
        ("an empty file", String::new(), false),
        (
            "one message of the terminal",
            lines(&[ours(), our_reply(), said_by("cli", "user", "u2")]),
            true,
        ),
        (
            "one reply of a script",
            lines(&[ours(), said_by("sdk-cli", "assistant", "a1")]),
            true,
        ),
        (
            "the first row is the terminal's",
            lines(&[said_by("cli", "user", "u1"), our_reply()]),
            true,
        ),
        ("on an old line, before a rewind", lines(&old_line), true),
        (
            "typed in the terminal into a running reply",
            lines(&[ours(), attachment(queued)]),
            true,
        ),
        (
            "an attachment nobody typed",
            lines(&[ours(), attachment(listed)]),
            false,
        ),
        (
            "a subagent of the terminal",
            lines(&[
                ours(),
                with(said_by("cli", "user", "s1"), "isSidechain", json!(true)),
            ]),
            false,
        ),
        (
            "another kind of row",
            lines(&[ours(), said_by("cli", "system", "x1")]),
            false,
        ),
        (
            "a broken line of ours",
            format!("{}{broken}\n{}", lines(&[ours()]), lines(&[our_reply()])),
            false,
        ),
        (
            "a broken line, then the terminal",
            format!(
                "{}{broken}\n{}",
                lines(&[ours()]),
                lines(&[said_by("cli", "user", "u2")])
            ),
            true,
        ),
        (
            "a line of the terminal, cut after its program",
            format!("{}{cut_after_its_program}", lines(&[ours()])),
            true,
        ),
        (
            "a cut line of the terminal, written again without its program",
            format!("{}{damaged}\n{}", lines(&[ours()]), lines(&[written_again])),
            true,
        ),
        (
            "a cut line of a subagent of the terminal",
            format!("{}{of_a_subagent}", lines(&[ours()])),
            false,
        ),
        (
            "a cut line of another kind",
            format!("{}{of_no_message}", lines(&[ours()])),
            false,
        ),
        (
            "a cut line of the terminal that lost its kind",
            format!("{}{of_no_kind}", lines(&[ours()])),
            true,
        ),
        (
            "a cut attachment nobody typed",
            attached(r#"{"type":"skill_listing"},"cwd":"/tm"#),
            false,
        ),
        (
            "a cut attachment that lost what it is",
            attached(r#"{"type":"queued_command","prompt":"And th"#),
            true,
        ),
    ] {
        let guard = Transcripts::new();
        let store = test_store(guard.temp_path());
        let file = write_session(&guard.root(), UUID_A, &text);
        (store.record_replaced_session(1, UUID_A, CWD, 1_000)).unwrap();
        sweep_replaced_sessions(&store, &guard.root(), EIGHT_DAYS_LATER);
        let left = std::fs::read_to_string(&file).ok();
        assert_eq!(left, stays.then_some(text), "{case}");
        assert!(waiting(&store).is_empty(), "{case}");
    }
}

#[test]
fn the_sweep_reads_the_session_in_the_folder_of_its_account() {
    let guard = Transcripts::new();
    let store = test_store(guard.temp_path());
    let own = guard.temp_path().join("second");
    let second = account_in(&store, &own);
    let ours = lines(&[said_by("clerse", "user", "u1")]);
    let foreign = lines(&[said_by("cli", "user", "u1")]);
    let projects = own.join("projects");
    let kept = write_session(&projects, UUID_A, &foreign);
    let deleted = write_session(&projects, UUID_B, &ours);
    write_session(&guard.root(), UUID_A, &ours);
    write_session(&guard.root(), UUID_B, &foreign);
    for session in [UUID_A, UUID_B] {
        (store.record_replaced_session(second, session, CWD, 1_000)).unwrap();
    }
    sweep_replaced_sessions(&store, &guard.root(), EIGHT_DAYS_LATER);
    assert!(kept.exists() && !deleted.exists());
    assert!(waiting(&store).is_empty());
}

#[test]
fn the_sweep_leaves_a_session_it_cannot_read_for_a_later_round() {
    fn transcript(login: &Path) -> PathBuf {
        let project = login.join("projects").join(cwd_key(CWD));
        project.join(format!("{UUID_A}.jsonl"))
    }
    fn mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    fn entry(login: &Path) -> PathBuf {
        login.join(format!("sessions/{}.json", std::process::id()))
    }
    type Change = fn(&Path);
    let cases: [(&str, Change, Change); 4] = [
        (
            "the transcript",
            |login| mode(&transcript(login), 0o200),
            |login| mode(&transcript(login), 0o600),
        ),
        (
            "the list of open sessions",
            |login| mode(&login.join("sessions"), 0o000),
            |login| mode(&login.join("sessions"), 0o700),
        ),
        (
            "an open session",
            |login| mode(&entry(login), 0o200),
            |login| mode(&entry(login), 0o600),
        ),
        (
            "an open session that is half written",
            |login| std::fs::write(entry(login), "{\"pid\": 7, \"sess").unwrap(),
            |login| std::fs::remove_file(entry(login)).unwrap(),
        ),
    ];
    for (case, spoil, mend) in cases {
        let dir = tempfile::tempdir().unwrap();
        let (login, store) = (dir.path(), test_store(dir.path()));
        let projects = login.join("projects");
        let text = lines(&[said_by("clerse", "user", "u1")]);
        let file = write_session(&projects, UUID_A, &text);
        assert_eq!(file, transcript(login));
        std::fs::create_dir(login.join("sessions")).unwrap();
        std::fs::write(entry(login), "{}").unwrap();
        (store.record_replaced_session(1, UUID_A, CWD, 1_000)).unwrap();

        spoil(login);
        sweep_replaced_sessions(&store, &projects, EIGHT_DAYS_LATER);
        assert!(file.exists(), "{case}");
        assert_eq!(waiting(&store), [UUID_A], "{case}");

        mend(login);
        sweep_replaced_sessions(&store, &projects, EIGHT_DAYS_LATER);
        assert!(!file.exists(), "{case}");
        assert!(waiting(&store).is_empty(), "{case}");
    }
}

#[cfg(target_os = "linux")]
pub(in crate::features) struct OtherProgram(std::process::Child);

#[cfg(target_os = "linux")]
impl OtherProgram {
    pub(in crate::features) fn start() -> Self {
        let mut program = std::process::Command::new("sleep");
        Self(program.arg("600").spawn().unwrap())
    }

    pub(in crate::features) fn opens(&self, login_folder: &Path, session: &str) {
        let pid = self.0.id();
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let (_, after_name) = stat.rsplit_once(')').unwrap();
        let namespace = std::fs::read_link("/proc/self/ns/pid").unwrap();
        let row = json!({
            "pid": pid,
            "sessionId": session,
            "procStart": after_name.split_whitespace().nth(19).unwrap(),
            "pidDomain": format!("linux:0123456789abcdef:{}", namespace.display()),
        });
        let sessions = login_folder.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        std::fs::write(sessions.join(format!("{pid}.json")), row.to_string()).unwrap();
    }

    pub(in crate::features) fn end(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

#[cfg(target_os = "linux")]
impl Drop for OtherProgram {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_half_written_entry_holds_up_the_sweep_and_the_trash_only_while_its_process_runs() {
    let dir = tempfile::tempdir().unwrap();
    write_transcript(&dir.path().join("projects"), KEY, UUID_A);
    write_session_folder(&dir.path().join("projects"), KEY, UUID_A);
    let mut program = OtherProgram::start();
    std::fs::create_dir(dir.path().join("sessions")).unwrap();
    let entry = format!("sessions/{}.json", program.0.id());
    std::fs::write(dir.path().join(entry), "{\"pid\": 7, \"sess").unwrap();
    let before = all_in(dir.path());

    let (swept, trashed) = by_the_sweep_and_the_trash(dir.path(), KEY, UUID_A, &[]);
    assert_eq!(swept, DeleteOutcome::Refused("open_check_failed"));
    let stays = Trashed::Stays(
        "could not see whether it is open: an open session's file is not whole".into(),
    );
    let (file, folder) = (stays.clone(), stays);
    assert_eq!(trashed, TrashedSession { file, folder });
    assert_eq!(all_in(dir.path()), before);

    program.end();
    let (swept, trashed) = by_the_sweep_and_the_trash(dir.path(), KEY, UUID_A, &[]);
    assert_eq!(swept, DeleteOutcome::Deleted);
    let (file, folder) = (Trashed::WasGone, Trashed::Moved);
    assert_eq!(trashed, TrashedSession { file, folder });
}

#[cfg(target_os = "linux")]
#[test]
fn the_sweep_waits_until_no_other_program_has_the_session_open() {
    let dir = tempfile::tempdir().unwrap();
    let store = test_store(dir.path());
    let [first, second] = ["first", "second"].map(|name| dir.path().join(name));
    let second_account = account_in(&store, &second);
    for (account, login, other_login) in [(1, &first, &second), (second_account, &second, &first)] {
        let ours = lines(&[said_by("clerse", "user", "u1")]);
        let foreign = lines(&[said_by("cli", "user", "u1")]);
        let projects = login.join("projects");
        let files = [(UUID_A, &ours), (UUID_B, &foreign)]
            .map(|(session, text)| write_session(&projects, session, text));
        let mut programs = [UUID_A, UUID_B].map(|session| {
            (store.record_replaced_session(account, session, CWD, 1_000)).unwrap();
            let program = OtherProgram::start();
            program.opens(login, session);
            program
        });
        let sweep = || {
            sweep_replaced_sessions(&store, &first.join("projects"), EIGHT_DAYS_LATER);
            (files.each_ref().map(|file| file.exists()), waiting(&store))
        };
        let both = vec![UUID_A.to_owned(), UUID_B.to_owned()];
        assert_eq!(sweep(), ([true, true], both), "account {account}");

        programs.iter_mut().for_each(OtherProgram::end);
        let elsewhere = OtherProgram::start();
        elsewhere.opens(other_login, UUID_A);
        assert_eq!(sweep(), ([false, true], vec![]), "account {account}");
    }
}

#[cfg(target_os = "linux")]
fn sweep_and_meanwhile<T>(
    store: &Store,
    root: &Path,
    file: &Path,
    after_it_read: impl FnOnce() -> T,
) -> T {
    use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
    use std::io::Read;

    let watch = |what| {
        let events = inotify::init(CreateFlags::CLOEXEC).unwrap();
        inotify::add_watch(&events, file, what).unwrap();
        std::fs::File::from(events)
    };
    let (mut opened, mut closed) = (watch(WatchFlags::OPEN), watch(WatchFlags::CLOSE_NOWRITE));
    std::thread::scope(|scope| {
        scope.spawn(|| sweep_replaced_sessions(store, root, EIGHT_DAYS_LATER));
        assert!(opened.read(&mut [0; 4096]).unwrap() > 0);
        let nobody_deletes = store.while_current_sessions_stay(|_| {
            assert!(closed.read(&mut [0; 4096]).unwrap() > 0);
            after_it_read()
        });
        nobody_deletes.unwrap()
    })
}

#[cfg(target_os = "linux")]
#[test]
fn the_sweep_keeps_a_message_that_is_written_after_it_read_the_session() {
    use std::io::Write;

    let guard = Transcripts::new();
    let store = test_store(guard.temp_path());
    let ours = lines(&[said_by("clerse", "user", "u1")]).repeat(40_000);
    let file = write_session(&guard.root(), UUID_A, &ours);
    (store.record_replaced_session(1, UUID_A, CWD, 1_000)).unwrap();
    let foreign = lines(&[said_by("cli", "user", "u2")]);
    let written = sweep_and_meanwhile(&store, &guard.root(), &file, || {
        let terminal = std::fs::OpenOptions::new().append(true).open(&file);
        terminal.and_then(|mut file| file.write_all(foreign.as_bytes()))
    });
    written.expect("the file is still there");
    let kept = BTreeMap::from([(file.clone(), (ours + &foreign).into_bytes())]);
    let in_its_folder = || all_in(file.parent().unwrap());
    assert!(in_its_folder() == kept, "the message is lost");
    assert_eq!(waiting(&store), [UUID_A]);

    sweep_replaced_sessions(&store, &guard.root(), EIGHT_DAYS_LATER);
    assert!(in_its_folder() == kept, "the message is lost later");
    assert!(waiting(&store).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn the_sweep_leaves_a_session_that_is_taken_up_after_it_read_it() {
    fn by_a_chat(login: &Path) {
        let store = test_store(login);
        let project = store.add_project(CWD, "demo").unwrap().id;
        let add = |parent, role| {
            let (done, content) = (NodeStatus::Done, NodeContent::default());
            (store.insert_node(project, parent, role, done, content)).unwrap()
        };
        let mut reply = add(Some(add(None, Role::User).id), Role::Assistant);
        reply.claude_session_id = Some(UUID_A.into());
        store.save_node(&reply).unwrap();
    }
    let program = OtherProgram::start();
    for by in ["the terminal", "a chat"] {
        let dir = tempfile::tempdir().unwrap();
        let store = test_store(dir.path());
        let projects = dir.path().join("projects");
        let ours = lines(&[said_by("clerse", "user", "u1")]).repeat(40_000);
        let file = write_session(&projects, UUID_A, &ours);
        (store.record_replaced_session(1, UUID_A, CWD, 1_000)).unwrap();
        let take_up = || match by {
            "a chat" => by_a_chat(dir.path()),
            _ => program.opens(dir.path(), UUID_A),
        };
        sweep_and_meanwhile(&store, &projects, &file, || {
            std::thread::scope(|scope| scope.spawn(take_up).join().unwrap());
        });
        assert!(file.exists(), "{by}");
        assert_eq!(waiting(&store), [UUID_A], "{by}");
    }
}

#[test]
fn a_changed_file_goes_back_to_its_name_but_never_over_a_new_file() {
    let dir = tempfile::tempdir().unwrap();
    let [path, aside] = ["session.jsonl", "session.jsonl.swept"].map(|name| dir.path().join(name));
    std::fs::write(&aside, "changed").unwrap();
    put_back(&aside, &path).unwrap();
    let back = BTreeMap::from([(path.clone(), b"changed".to_vec())]);
    assert_eq!(all_in(dir.path()), back);

    std::fs::write(&aside, "changed again").unwrap();
    assert!(put_back(&aside, &path).is_err());
    let both = BTreeMap::from([
        (path, b"changed".to_vec()),
        (aside, b"changed again".to_vec()),
    ]);
    assert_eq!(all_in(dir.path()), both);
}

#[test]
fn the_sweep_spares_a_waiting_wipe() {
    use crate::data::store::Replaced;
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(test_store(dir.path()));
    let store = &app.store;
    let account = account_in(store, dir.path());
    let project = store.add_project(CWD, "proj").unwrap().id;
    let cleared_at = 1_000;
    let [chat, _] = [UUID_A, UUID_B].map(|session| {
        let add = |parent, role| {
            let empty = NodeContent::default();
            store.insert_node_as(
                Some(account),
                project,
                parent,
                role,
                NodeStatus::Done,
                empty,
            )
        };
        let chat = add(None, Role::User).unwrap().id;
        let mut reply = add(Some(chat), Role::Assistant).unwrap();
        reply.claude_session_id = Some(session.into());
        store.save_node(&reply).unwrap();
        let replaced = Replaced {
            account,
            session: session.into(),
            cwd: CWD.into(),
        };
        (store.clear_window(chat, 1, &[replaced], &[], cleared_at)).unwrap();
        chat
    });
    let projects = dir.path().join("projects");
    let files = [UUID_A, UUID_B].map(|session| write_transcript(&projects, CWD, session));
    let hour = 60 * 60 * 1000;
    let wiped_at = cleared_at + RETENTION_MS - 12 * hour;
    store.wipe(chat, wiped_at).unwrap().unwrap();
    clean_up(&app, cleared_at + RETENTION_MS);
    assert_eq!(files.each_ref().map(|file| file.exists()), [true, false]);
    assert_eq!(waiting(store), [UUID_A]);
    for days in [1, 30] {
        clean_up(&app, wiped_at + days * 24 * hour);
        assert!(files[0].exists(), "{days}");
        assert_eq!(waiting(store), Vec::<String>::new());
    }
}
