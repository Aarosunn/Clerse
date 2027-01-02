use super::*;
use crate::data::store::{Replaced, Starts};
use crate::execution::pool::Pool;
use crate::features::transcripts::clean_up;
use crate::features::transcripts::tests::{all_in, lines, said_by, test_store, with};
use crate::features::trash::Trash;
use clerse_protocol::{ErasedNow, NodeContent, NodeStatus, PermissionMode, Role};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::task::{Context, Poll, Waker};

fn chat() -> (tempfile::TempDir, Arc<App>, [NodeId; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(test_store(dir.path()));
    let project = app.store.add_project("/tmp/wipes", "demo").unwrap().id;
    let node = |parent, role| {
        let content = NodeContent::default();
        let node = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
        node.unwrap().id
    };
    let head = node(None, Role::User);
    let reply = node(Some(head), Role::Assistant);
    (dir, app, [head, reply])
}

#[test]
fn undo_is_refused_while_a_reply_starts_in_the_new_chat() {
    let (_dir, app, [head, _]) = chat();
    let Wiped {
        wipe_id, heir_id, ..
    } = wipe(&app, head, true).unwrap();
    let slot = app.claim_turn(Some(heir_id), 1).unwrap();
    assert_eq!(unwipe(&app, wipe_id).unwrap_err().code, ErrorCode::Busy);
    assert_eq!(list(&app).unwrap().len(), 1);
    drop(slot);
    unwipe(&app, wipe_id).unwrap();
    assert_eq!(list(&app).unwrap(), []);
}

#[test]
fn a_wipe_waits_until_the_process_of_the_last_reply_is_at_rest() {
    let (_dir, app, [head, reply]) = chat();
    let settling = Pool::settling(&app, reply);
    let mut looks = Box::pin(look(app, head));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(matches!(looks.as_mut().poll(&mut cx), Poll::Pending));
    drop(settling);
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    runtime.unwrap().block_on(looks).unwrap();
}

const CWD: &str = "/tmp/wipes";
const FIRST: &str = "11111111-1111-4111-8111-111111111111";
const SECOND: &str = "22222222-2222-4222-8222-222222222222";
const RARE: &str = "zanzibar";
const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;
const FREE: [bool; 2] = [false, false];
const WHOLE: [bool; 2] = [true, true];

fn at(utc: &str) -> i64 {
    utc.parse::<Timestamp>().unwrap().as_millisecond()
}

fn wiped_at() -> i64 {
    at("2026-12-27T03:00:00Z")
}

struct Disk {
    _dir: tempfile::TempDir,
    login: PathBuf,
    app: Arc<App>,
    project: ProjectId,
}

impl Disk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let login = dir.path().canonicalize().unwrap();
        let store = test_store(&login);
        let project = store.add_project(CWD, "demo").unwrap().id;
        let app = Arc::new(App {
            transcripts_dir: login.join("projects"),
            trash: Some(Trash::Freedesktop(login.join("Trash"))),
            ..App::idle_for_test(store)
        });
        Self {
            _dir: dir,
            login,
            app,
            project,
        }
    }

    fn set_trash(&mut self, trash: Option<Trash>) {
        Arc::get_mut(&mut self.app).unwrap().trash = trash;
    }

    fn reply(&self, to: NodeId, status: NodeStatus, session: Option<&str>) -> NodeId {
        let store = &self.app.store;
        let content = NodeContent {
            text: RARE.into(),
            ..NodeContent::default()
        };
        let reply = store.insert_node(self.project, Some(to), Role::Assistant, status, content);
        let mut reply = reply.unwrap();
        reply.claude_session_id = session.map(Into::into);
        store.save_node(&reply).unwrap();
        reply.id
    }

    fn chat(&self, session: &str) -> [NodeId; 2] {
        let content = NodeContent {
            text: RARE.into(),
            title: Some(RARE.into()),
            ..NodeContent::default()
        };
        let (user, done) = (Role::User, NodeStatus::Done);
        let store = &self.app.store;
        let chat = store.insert_node(self.project, None, user, done, content);
        let chat = chat.unwrap().id;
        [chat, self.reply(chat, done, Some(session))]
    }

    fn branch(&self, from: NodeId) -> NodeId {
        let (empty, auto) = (NodeContent::default(), Starts::Branch(PermissionMode::Auto));
        let store = &self.app.store;
        let branch = store.insert_draft(None, self.project, Some(from), empty, auto);
        branch.unwrap().id
    }

    fn send(&self, draft: NodeId) {
        let mut sent = self.app.store.get_node(draft).unwrap().unwrap();
        sent.status = NodeStatus::Done;
        self.app.store.save_node(&sent).unwrap();
    }

    fn wiped_chat_and_a_branch_of_it(&self) -> [NodeId; 2] {
        let [chat, reply] = self.chat(FIRST);
        let branch = self.branch(reply);
        self.write(FIRST);
        self.wipe(chat, wiped_at());
        [chat, branch]
    }

    fn wipe(&self, chat: NodeId, at: i64) -> WipeId {
        self.app.store.wipe(chat, at).unwrap().unwrap().wipe.id
    }

    fn parts(&self, session: &str) -> [PathBuf; 2] {
        let folder = self.app.transcripts_dir.join(transcripts::cwd_key(CWD));
        [
            folder.join(format!("{session}.jsonl")),
            folder.join(session),
        ]
    }

    fn write(&self, session: &str) {
        self.write_rows(session, &[said_by("clerse", "user", RARE)]);
    }

    fn write_rows(&self, session: &str, rows: &[serde_json::Value]) {
        let [file, folder] = self.parts(session);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("b1.txt"), RARE).unwrap();
        fs::write(file, lines(rows)).unwrap();
    }

    fn left(&self, session: &str) -> [bool; 2] {
        (self.parts(session)).map(|part| part.symlink_metadata().is_ok())
    }

    fn in_the_trash(&self) -> Vec<String> {
        let Ok(files) = fs::read_dir(self.login.join("Trash/files")) else {
            return vec![];
        };
        let name = |file: std::io::Result<fs::DirEntry>| file.unwrap().file_name();
        let mut names: Vec<_> = files.map(|f| name(f).into_string().unwrap()).collect();
        names.sort();
        names
    }

    fn round(&self, now: i64) -> Vec<String> {
        crate::log::take_said();
        clean_up(&self.app, now);
        let said = crate::log::take_said();
        assert!(!said.iter().any(|line| line.contains(RARE)), "{said:?}");
        said
    }

    fn listed(&self) -> Vec<(String, bool)> {
        let db = rusqlite::Connection::open(self.login.join("sweep.db")).unwrap();
        let sql = "SELECT session_id, given_up FROM wiped_sessions ORDER BY session_id";
        let mut listed = db.prepare(sql).unwrap();
        let listed = listed.query_map([], |r| Ok((r.get(0)?, r.get(1)?)));
        listed.unwrap().map(Result::unwrap).collect()
    }

    fn waits(&self, session: &str) -> bool {
        self.listed().contains(&(session.to_owned(), false))
    }

    fn resume_hides(&self, session: &str) -> bool {
        self.app.store.known_sessions().unwrap().contains(session)
    }

    fn run(&self, sql: &str) {
        let db = rusqlite::Connection::open(self.login.join("sweep.db")).unwrap();
        db.execute_batch(sql).unwrap();
    }
}

fn both_parts(session: &str) -> [String; 2] {
    [session.to_owned(), format!("{session}.jsonl")]
}

fn counted(moved: usize, gone: usize, the_users: usize) -> String {
    format!(
        "clerse-daemon: sessions of erased chats: {moved} went to the trash, {gone} were gone, \
         {the_users} stay because another program went on with them"
    )
}

fn first_waits_because(why: &str) -> String {
    format!("clerse-daemon: sessions of erased chats: 1 wait, the first because {why}")
}

#[test]
fn the_files_go_after_a_day_with_the_time_of_the_round_and_not_before() {
    let d = Disk::new();
    let [chat, _] = d.chat(FIRST);
    d.write(FIRST);
    d.wipe(chat, wiped_at());
    assert_eq!(d.round(wiped_at() + DAY - 1), [""; 0]);
    assert_eq!(d.left(FIRST), WHOLE);
    let before = d
        .parts(FIRST)
        .map(|part| part.is_dir().then(|| all_in(&part)));

    let now = wiped_at() + DAY;
    assert_eq!(d.round(now), [counted(1, 0, 0)]);
    assert_eq!(d.left(FIRST), FREE);
    assert_eq!(d.in_the_trash(), both_parts(FIRST));
    let moved = all_in(&d.login.join("Trash/files").join(FIRST)).into_values();
    assert!(moved.eq(before[1].clone().unwrap().into_values()));
    let info = d.login.join(format!("Trash/info/{FIRST}.trashinfo"));
    let local = Timestamp::from_millisecond(now).unwrap();
    let local = local.to_zoned(TimeZone::system());
    let date = local
        .strftime("DeletionDate=%Y-%m-%dT%H:%M:%S\n")
        .to_string();
    assert!(fs::read_to_string(info).unwrap().ends_with(&date));
    assert!(d.listed().is_empty());
    assert_eq!(d.round(now + HOUR), [""; 0]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_session_open_in_another_program_waits_until_that_has_ended() {
    let d = Disk::new();
    let [chat, _] = d.chat(FIRST);
    d.write(FIRST);
    d.wipe(chat, wiped_at());
    let mut program = crate::features::transcripts::tests::OtherProgram::start();
    program.opens(&d.login, FIRST);
    let waits = first_waits_because("another program has it open");
    assert_eq!(d.round(wiped_at() + DAY), [waits]);
    assert_eq!(d.left(FIRST), WHOLE);
    assert!(d.waits(FIRST) && d.resume_hides(FIRST));
    program.end();
    d.round(wiped_at() + DAY + HOUR);
    assert_eq!((d.left(FIRST), d.listed()), (FREE, vec![]));
}

#[test]
fn a_session_a_terminal_went_on_with_after_the_wipe_is_the_users_again() {
    let typed = |utc: &str| with(said_by("cli", "user", "u"), "timestamp", utc.into());
    let before = typed("2026-12-27T02:59:59.999Z");
    let after = typed("2026-12-27T03:00:00.001Z");
    for (row, stays) in [(before, false), (after, true)] {
        let d = Disk::new();
        let [chat, reply] = d.chat(FIRST);
        let branch = d.branch(reply);
        d.write_rows(FIRST, &[row]);
        d.wipe(chat, wiped_at());
        d.app.store.soft_delete_node(branch).unwrap();
        let count = if stays { [0, 0, 1] } else { [1, 0, 0] };
        let [moved, gone, the_users] = count;
        let said = d.round(wiped_at() + DAY);
        assert_eq!(said, [counted(moved, gone, the_users)]);
        assert_eq!(d.left(FIRST), if stays { WHOLE } else { FREE });
        assert!(d.listed().is_empty());
        assert!(!d.resume_hides(FIRST), "stays: {stays}");
    }
}

#[test]
fn without_a_trash_or_the_projects_folder_the_session_waits_until_it_is_there() {
    for missing in ["the trash", "projects", "the project's folder"] {
        let mut d = Disk::new();
        let [chat, _] = d.chat(FIRST);
        d.write(FIRST);
        d.wipe(chat, wiped_at());
        let aside = d.login.join("not mounted");
        let folder = match missing {
            "projects" => d.app.transcripts_dir.clone(),
            _ => d.parts(FIRST)[0].parent().unwrap().to_owned(),
        };
        let why = if missing == "the trash" {
            d.set_trash(None);
            "this system has no trash".to_owned()
        } else {
            fs::rename(&folder, &aside).unwrap();
            format!("{} is not there", folder.display())
        };
        for hour in 0..2 {
            let said = d.round(wiped_at() + DAY + hour * HOUR);
            assert_eq!(said, [first_waits_because(&why)]);
            assert!(d.waits(FIRST) && d.resume_hides(FIRST), "{missing}");
        }

        if missing == "the trash" {
            assert_eq!(d.left(FIRST), WHOLE);
            d.set_trash(Some(Trash::Freedesktop(d.login.join("Trash"))));
        } else {
            fs::rename(&aside, &folder).unwrap();
        }
        d.round(wiped_at() + DAY + 2 * HOUR);
        assert_eq!((d.left(FIRST), d.listed()), (FREE, vec![]), "{missing}");
        assert_eq!(d.in_the_trash(), both_parts(FIRST), "{missing}");
    }
}

#[test]
fn a_session_stays_until_the_branch_that_starts_from_it_has_a_finished_reply() {
    let d = Disk::new();
    let [_, branch] = d.wiped_chat_and_a_branch_of_it();
    let waits = first_waits_because("a chat or a branch still needs it");
    let mut now = wiped_at() + DAY;
    let mut stays = |case: &str| {
        assert_eq!(d.round(now), [&*waits], "{case}");
        assert_eq!(d.left(FIRST), WHOLE, "{case}");
        now += HOUR;
        now
    };
    stays("a draft");
    d.send(branch);
    let first = d.reply(branch, NodeStatus::Streaming, None);
    stays("its first reply runs");
    let mut failed = d.app.store.get_node(first).unwrap().unwrap();
    failed.status = NodeStatus::Error;
    failed.claude_session_id = Some(SECOND.into());
    d.app.store.save_node(&failed).unwrap();
    let now = stays("its first reply failed");
    d.write(SECOND);
    let answered = NodeStatus::Done;
    failed.status = answered;
    d.app.store.save_node(&failed).unwrap();
    assert_eq!(d.round(now), [counted(1, 0, 0)]);
    assert_eq!((d.left(FIRST), d.listed()), (FREE, vec![]));
    assert_eq!(d.left(SECOND), WHOLE);
    assert!(!d.resume_hides(FIRST));
}

#[test]
fn a_wiped_branch_holds_the_session_only_while_undo_can_bring_it_back() {
    for undoes in [true, false] {
        let d = Disk::new();
        let [_, branch] = d.wiped_chat_and_a_branch_of_it();
        d.send(branch);
        let wipe = d.wipe(branch, wiped_at() + HOUR);
        d.round(wiped_at() + DAY);
        assert_eq!((d.left(FIRST), d.waits(FIRST)), (WHOLE, true));
        if undoes {
            d.app.store.unwipe(wipe).unwrap().unwrap().unwrap();
        }
        d.round(wiped_at() + DAY + HOUR);
        assert_eq!(d.left(FIRST), if undoes { WHOLE } else { FREE });
        assert_eq!(d.waits(FIRST), undoes);
    }
}

#[test]
fn neither_a_deleted_nor_a_cleared_branch_holds_the_session() {
    for clears in [true, false] {
        let d = Disk::new();
        let [_, branch] = d.wiped_chat_and_a_branch_of_it();
        d.send(branch);
        let store = &d.app.store;
        if clears {
            store.clear_window(branch, 1, &[], &[], wiped_at()).unwrap();
        } else {
            store.soft_delete_node(branch).unwrap();
        }
        d.round(wiped_at() + DAY);
        assert_eq!(d.left(FIRST), FREE, "clears: {clears}");
    }
}

#[test]
fn what_can_never_move_is_given_up_once_and_the_others_go() {
    type Spoil = fn([PathBuf; 2]);
    fn link(part: &Path) {
        let real = part.with_extension("real");
        fs::rename(part, &real).unwrap();
        symlink(real, part).unwrap();
    }
    let cases: [(&str, Spoil, &str); 3] = [
        (FIRST, |[file, _]| link(&file), "refused symlinked file "),
        (
            FIRST,
            |[_, folder]| link(&folder),
            "refused symlinked folder ",
        ),
        ("no-uuid", |_| (), "refused: not a canonical UUID"),
    ];
    for (session, spoil, why) in cases {
        let d = Disk::new();
        for id in [session, SECOND] {
            let [chat, _] = d.chat(id);
            d.write(id);
            d.wipe(chat, wiped_at());
        }
        spoil(d.parts(session));
        let before = d.left(session);
        let said = d.round(wiped_at() + DAY);
        assert_eq!(said.len(), 2, "{said:?}");
        let stays = format!(
            "clerse-daemon: a session of an erased chat stays in {} and is not tried again: {why}",
            d.app.transcripts_dir.display()
        );
        assert!(said[0].starts_with(&stays), "{said:?}");
        assert_eq!(said[1], counted(1, 0, 0));
        let file_goes = why.contains("folder");
        assert_eq!(d.left(session), [before[0] && !file_goes, before[1]]);
        assert_eq!(d.left(SECOND), FREE, "{why}");
        assert_eq!(d.listed(), [(session.to_owned(), true)]);
        assert!(d.resume_hides(session));

        let as_it_was = all_in(&d.app.transcripts_dir);
        assert_eq!(d.round(wiped_at() + DAY + HOUR), [""; 0], "{why}");
        assert_eq!(all_in(&d.app.transcripts_dir), as_it_was, "{why}");
    }
}

#[test]
fn a_folder_that_did_not_follow_its_file_is_tried_again() {
    let d = Disk::new();
    let [chat, _] = d.chat(FIRST);
    d.write(FIRST);
    d.wipe(chat, wiped_at());
    let [_, folder] = d.parts(FIRST);
    let set_mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode));
    set_mode(0o500).unwrap();
    let said = d.round(wiped_at() + DAY);
    set_mode(0o700).unwrap();
    let why = format!(
        "could not move {} to the trash: Permission denied (os error 13)",
        folder.display()
    );
    assert_eq!(said, [first_waits_because(&why)]);
    assert_eq!((d.left(FIRST), d.waits(FIRST)), ([false, true], true));
    assert_eq!(d.round(wiped_at() + DAY + HOUR), [counted(1, 0, 0)]);
    assert_eq!((d.left(FIRST), d.listed()), (FREE, vec![]));
}

#[test]
fn a_session_whose_files_are_gone_leaves_the_list() {
    let d = Disk::new();
    let [chat, _] = d.chat(FIRST);
    d.write(SECOND);
    d.wipe(chat, wiped_at());
    assert_eq!(d.round(wiped_at() + DAY), [counted(0, 1, 0)]);
    assert!(d.listed().is_empty());
    assert_eq!(d.left(SECOND), WHOLE);
}

#[test]
fn a_session_that_cannot_be_taken_off_the_list_stops_no_other_and_leaves_it_later() {
    let d = Disk::new();
    for session in [FIRST, SECOND] {
        let [chat, _] = d.chat(session);
        d.write(session);
        d.wipe(chat, wiped_at());
    }
    d.run(&format!(
        "CREATE TRIGGER fails BEFORE DELETE ON wiped_sessions WHEN OLD.session_id = '{FIRST}'
         BEGIN SELECT RAISE(ABORT, '{RARE}'); END"
    ));
    let said = d.round(wiped_at() + DAY);
    let fails = "clerse-daemon: a session of an erased chat stays on the list (SQLite code 1811)";
    assert_eq!(said, [fails.to_owned(), counted(2, 0, 0)]);
    assert_eq!([FIRST, SECOND].map(|session| d.left(session)), [FREE; 2]);
    assert_eq!(d.listed(), [(FIRST.to_owned(), false)]);
    d.run("DROP TRIGGER fails");
    assert_eq!(d.round(wiped_at() + DAY + HOUR), [counted(0, 1, 0)]);
    assert!(d.listed().is_empty());
}

#[test]
fn the_sweep_after_a_clear_never_meets_a_session_that_waits_for_the_trash() {
    let mut d = Disk::new();
    let trash = Arc::get_mut(&mut d.app).unwrap().trash.take();
    let [_, branch] = d.wiped_chat_and_a_branch_of_it();
    d.send(branch);
    d.round(wiped_at() + DAY);
    d.reply(branch, NodeStatus::Done, Some(FIRST));
    let cleared = Replaced {
        account: clerse_protocol::FIRST_ACCOUNT,
        session: FIRST.into(),
        cwd: CWD.into(),
    };
    let cleared_at = wiped_at() + 2 * DAY;
    let store = &d.app.store;
    store
        .clear_window(branch, 1, &[cleared], &[], cleared_at)
        .unwrap();
    d.round(cleared_at + 8 * DAY);
    assert_eq!((d.left(FIRST), d.waits(FIRST)), (WHOLE, true));

    d.set_trash(trash);
    d.round(cleared_at + 8 * DAY + HOUR);
    assert_eq!(d.in_the_trash(), both_parts(FIRST));
    let back = |name: String| {
        let folder = d.parts(FIRST)[0].parent().unwrap().to_owned();
        fs::rename(d.login.join("Trash/files").join(&name), folder.join(name)).unwrap();
    };
    both_parts(FIRST).into_iter().for_each(back);
    d.round(cleared_at + 30 * DAY);
    assert_eq!(d.left(FIRST), WHOLE, "put back, it is the user's");
}

#[test]
fn the_files_go_from_the_login_folder_the_session_ran_with() {
    let d = Disk::new();
    let [chat, _] = d.chat(FIRST);
    d.write(FIRST);
    let second = d.login.join("second");
    let (there, key) = (second.join("projects"), transcripts::cwd_key(CWD));
    fs::create_dir_all(there.join(&key)).unwrap();
    let file = there.join(&key).join(format!("{FIRST}.jsonl"));
    fs::write(&file, lines(&[said_by("clerse", "user", "u")])).unwrap();
    let login = second.display();
    d.run(&format!("UPDATE accounts SET config_dir = '{login}'"));
    d.wipe(chat, wiped_at());
    erase_due(&d.app, wiped_at() + DAY);
    d.run("UPDATE accounts SET config_dir = NULL; UPDATE projects SET path = '/tmp/elsewhere'");
    d.round(wiped_at() + DAY + HOUR);
    assert!(!file.exists());
    assert_eq!(d.left(FIRST), WHOLE, "of another login");
    assert_eq!(d.in_the_trash(), [format!("{FIRST}.jsonl")]);
}

fn is_told_to_stop(slot: &crate::TurnSlot) -> bool {
    crate::execution::turn::stop_pending(&slot.cancel)
}

#[tokio::test]
async fn wipe_now_stops_helpers_not_a_new_reply() {
    let (_dir, app, [head, reply]) = chat();
    let auto = Starts::Branch(PermissionMode::Auto);
    let project = app.store.get_node(head).unwrap().unwrap().project_id;
    let branch = (app.store).insert_draft(None, project, Some(reply), Default::default(), auto);
    let branch = branch.unwrap().id;
    let helper = |of| app.add_turn(&mut app.turns(), None, Some(of));
    let [ours, the_branchs] = [reply, branch].map(helper);
    let asked = app.store.insert_aside(project, Some(reply), None, "q");
    let (asked, stops) = (asked.unwrap().id, Arc::new(tokio::sync::Notify::new()));
    app.asides.lock().unwrap().insert(asked, stops.clone());

    let mut waits = Box::pin(quiet(app.clone(), head));
    let stopped = async {
        while !is_told_to_stop(&ours) {
            tokio::select! {
                biased;
                _ = &mut waits => panic!("a helper still works"),
                () = tokio::task::yield_now() => {}
            }
        }
    };
    tokio::time::timeout(crate::STOP_WAIT, stopped)
        .await
        .unwrap();
    assert!(crate::execution::turn::stop_pending(&stops));
    drop(ours);
    app.asides.lock().unwrap().remove(&asked);
    app.turn_ended.notify_waiters();
    let is_quiet = waits.await.unwrap();
    assert!(!is_told_to_stop(&the_branchs));

    let new_reply = app.claim_turn(Some(head), 9).unwrap();
    let no = wipe_now(&app, head, true, is_quiet).err().unwrap();
    assert_eq!(no.code, ErrorCode::Busy);
    assert!(!is_told_to_stop(&new_reply));
    assert!(quiet(app.clone(), head).await.is_err(), "it still runs");
    assert!(!is_told_to_stop(&new_reply));
    drop(new_reply);

    let is_quiet = quiet(app.clone(), head).await.unwrap();
    let late = helper(reply);
    let no = wipe_now(&app, head, true, is_quiet).err().unwrap();
    assert_eq!(no.code, ErrorCode::Busy);
    assert!(!app.store.is_hidden(head).unwrap());
    drop(late);
    let is_quiet = quiet(app.clone(), head).await.unwrap();
    wipe_now(&app, head, true, is_quiet).unwrap();
    assert!(app.store.is_hidden(head).unwrap());
}

fn why_they_stay(erased: &ErasedNow) -> Value {
    let told = json!(erased);
    let stays = told.get("stays").cloned().unwrap_or(json!([]));
    assert_eq!(told["sessions_left"], stays.as_array().unwrap().len());
    stays
}

fn stays(why: &str, tried_again: bool) -> Value {
    json!([{"why": why, "tried_again": tried_again}])
}

#[tokio::test]
async fn a_side_question_stopped_before_its_session_has_a_name_counts_as_left() {
    for (session, left) in [(None, stays("other", false)), (Some("s"), json!([]))] {
        let d = Disk::new();
        let [head, reply] = d.chat(FIRST);
        d.write(FIRST);
        let asked = d.app.store.insert_aside(d.project, Some(reply), None, "q");
        let asked = asked.unwrap().id;
        if let Some(session) = session {
            d.app.store.set_aside_session(asked, session).unwrap();
        }
        let stops = Arc::new(tokio::sync::Notify::new());
        d.app.asides.lock().unwrap().insert(asked, stops.clone());
        let ends = async {
            stops.notified().await;
            d.app.asides.lock().unwrap().remove(&asked);
            d.app.turn_ended.notify_waiters();
        };
        let (is_quiet, ()) = tokio::join!(quiet(d.app.clone(), head), ends);
        d.run("UPDATE asides SET claude_session_id = NULL");
        let rest = wipe_now(&d.app, head, true, is_quiet.unwrap()).unwrap();
        let erased = finish_now(d.app.clone(), rest).await.erased.unwrap();
        assert_eq!(erased.sessions_trashed, 1);
        assert_eq!(why_they_stay(&erased), left);
    }
}

#[tokio::test]
async fn a_session_the_round_took_is_counted_by_the_disk() {
    type Case = (&'static str, fn(&mut Disk), (u32, Value), [bool; 2]);
    let cases: [Case; 5] = [
        (
            "a terminal that went on with it",
            |d| {
                let typed = said_by("cli", "user", "u");
                let after = "2099-01-01T00:00:00Z".into();
                d.write_rows(FIRST, &[with(typed, "timestamp", after)]);
            },
            (0, stays("other", false)),
            WHOLE,
        ),
        ("nothing", |_| (), (1, json!([])), FREE),
        (
            "the round",
            |d| drop(d.round(now_ms())),
            (0, json!([])),
            FREE,
        ),
        (
            "a round that found no trash",
            |d| {
                let trash = Arc::get_mut(&mut d.app).unwrap().trash.take();
                d.round(now_ms());
                d.set_trash(trash);
            },
            (1, json!([])),
            FREE,
        ),
        (
            "a round that gave up",
            |d| {
                let [file, _] = d.parts(FIRST);
                let real = file.with_extension("real");
                fs::rename(&file, &real).unwrap();
                symlink(real, file).unwrap();
                d.round(now_ms());
            },
            (0, stays("other", false)),
            WHOLE,
        ),
    ];
    for (what, meanwhile, counts, left) in cases {
        let mut d = Disk::new();
        let [head, _] = d.chat(FIRST);
        d.write(FIRST);
        let [other, _] = d.chat(SECOND);
        d.write(SECOND);
        d.wipe(other, now_ms());
        let is_quiet = quiet(d.app.clone(), head).await.unwrap();
        let rest = wipe_now(&d.app, head, true, is_quiet).unwrap();
        meanwhile(&mut d);
        let erased = finish_now(d.app.clone(), rest).await.erased.unwrap();
        let counted = (erased.sessions_trashed, why_they_stay(&erased));
        assert_eq!(counted, counts, "{what}");
        assert_eq!(d.left(FIRST), left, "{what}");
        assert_eq!(d.left(SECOND), WHOLE, "{what}: it waits for its day");
    }
}

#[tokio::test]
async fn a_session_of_another_cli_counts_as_left() {
    let d = Disk::new();
    let [head, _] = d.chat(FIRST);
    d.run("UPDATE accounts SET driver = 'codex'");
    let is_quiet = quiet(d.app.clone(), head).await.unwrap();
    let rest = wipe_now(&d.app, head, true, is_quiet).unwrap();
    let erased = finish_now(d.app.clone(), rest).await.erased.unwrap();
    assert_eq!(erased.sessions_trashed, 0);
    assert_eq!(why_they_stay(&erased), stays("other_cli", false));
    assert_eq!(d.listed(), vec![]);
}

impl Disk {
    async fn erased_now(&self, head: NodeId, meanwhile: impl FnOnce()) -> ErasedNow {
        let is_quiet = quiet(self.app.clone(), head).await.unwrap();
        let rest = wipe_now(&self.app, head, true, is_quiet).unwrap();
        meanwhile();
        finish_now(self.app.clone(), rest).await.erased.unwrap()
    }
}

#[tokio::test]
async fn a_session_a_branch_went_on_in_stays_and_is_not_tried_again() {
    let d = Disk::new();
    let [head, reply] = d.chat(FIRST);
    d.write(FIRST);
    let branch = d.branch(reply);
    d.send(branch);
    d.reply(branch, NodeStatus::Done, Some(FIRST));
    let erased = d.erased_now(head, || ()).await;
    assert_eq!(erased.sessions_trashed, 0);
    assert_eq!(why_they_stay(&erased), stays("needed", false));
    assert_eq!((d.left(FIRST), d.listed()), (WHOLE, vec![]));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_session_opened_while_the_chat_is_erased_is_in_use_and_tried_again() {
    let d = Disk::new();
    let [head, _] = d.chat(FIRST);
    d.write(FIRST);
    let program = crate::features::transcripts::tests::OtherProgram::start();
    let erased = d.erased_now(head, || program.opens(&d.login, FIRST)).await;
    assert_eq!(erased.sessions_trashed, 0);
    assert_eq!(why_they_stay(&erased), stays("in_use", true));
    assert_eq!((d.left(FIRST), d.waits(FIRST)), (WHOLE, true));
}

#[tokio::test]
async fn a_session_our_own_process_still_writes_is_in_use_and_tried_again() {
    let d = Disk::new();
    let [head, _] = d.chat(FIRST);
    d.write(FIRST);
    d.app.live.writes(FIRST, &Arc::default());
    let erased = d.erased_now(head, || ()).await;
    assert_eq!(erased.sessions_trashed, 0);
    assert_eq!(why_they_stay(&erased), stays("in_use", true));
    assert_eq!((d.left(FIRST), d.waits(FIRST)), (WHOLE, true));
}

#[tokio::test]
async fn no_session_is_left_out_when_the_move_fails_as_a_whole() {
    let d = Disk::new();
    let [head, _] = d.chat(FIRST);
    d.write(FIRST);
    let unreadable = || d.run("ALTER TABLE asides RENAME TO of_a_newer_version");
    let erased = d.erased_now(head, unreadable).await;
    assert_eq!(erased.sessions_trashed, 0);
    assert_eq!(why_they_stay(&erased), stays("other", true));
    assert_eq!((d.left(FIRST), d.waits(FIRST)), (WHOLE, true));
}

#[tokio::test]
async fn no_retry_is_promised_when_the_list_cannot_be_read() {
    let d = Disk::new();
    let [head, _] = d.chat(FIRST);
    let unreadable = || d.run("ALTER TABLE wiped_sessions RENAME TO of_a_newer_version");
    let erased = d.erased_now(head, unreadable).await;
    assert_eq!(why_they_stay(&erased), stays("other", false));
}

#[test]
fn a_trash_on_another_disk_is_named_only_when_the_file_itself_stays() {
    let other_disk = || Trashed::OnAnotherDisk("why".into());
    for (file, why) in [
        (other_disk(), WhyStays::TrashOnOtherDisk),
        (Trashed::Moved, WhyStays::Other),
    ] {
        let folder = other_disk();
        let outcome = Outcome::from(TrashedSession { file, folder });
        assert!(matches!(outcome, Outcome::GivenUp(stays, _) if stays == why));
    }
}
