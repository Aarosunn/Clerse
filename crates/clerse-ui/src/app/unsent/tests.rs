use super::*;
use crate::chat::queue::Message;
use crate::state::unsent::{Made, What};
use clerse_protocol::{AttachmentInput, AttachmentKind};

fn draft(text: &str, files: &[&str]) -> Unsent {
    let file = |data: &&str| AttachmentInput {
        kind: AttachmentKind::File,
        name: "notes.txt".into(),
        media_type: None,
        data: data.to_string(),
    };
    Unsent {
        project: Some(Made { id: 1, at: 10 }),
        node: Some(Made { id: 2, at: 20 }),
        what: What::Draft {
            message: Message {
                text: text.into(),
                files: files.iter().map(file).collect(),
            },
            options: Default::default(),
            newest: None,
        },
    }
}

fn keep(store: &mut Store, all: &[Unsent], taken: usize) {
    store.keep(&Texts::of(all.to_vec()), taken).unwrap();
}

fn folders(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return vec![];
    };
    let mut dirs: Vec<_> = entries.map(|e| e.unwrap().path()).collect();
    dirs.retain(|p| p.is_dir());
    dirs
}

#[test]
fn the_next_app_gets_what_was_written_last_with_its_attachments() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let mut app = Store::new(root.clone());
    keep(&mut app, &[], 0);
    assert!(!root.exists(), "nothing is written while there is nothing");
    let texts = [draft("one", &["long text", "other"]), draft("two", &[])];
    keep(&mut app, &[draft("on", &["gone"])], 0);
    keep(&mut app, &texts, 0);
    let own = folders(&root).remove(0);
    let json = std::fs::read_to_string(own.join(TEXTS)).unwrap();
    assert!(!json.contains("long text"), "beside it: {json}");
    let files = std::fs::read_dir(&own).unwrap().count();
    assert_eq!(files, 4, "the texts, the lock and two attachments");
    drop(app);
    assert_eq!(Store::new(root).look(), [texts]);
}

#[test]
fn what_a_running_app_has_is_its_own_and_goes_to_one_app_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let new = || Store::new(dir.path().to_path_buf());
    let (mut a, mut b, mut c) = (new(), new(), new());
    keep(&mut a, &[draft("a", &[])], 0);
    keep(&mut b, &[draft("b", &[])], 0);
    assert!(c.look().is_empty() && a.look().is_empty());
    drop(a);
    assert_eq!(c.look(), [[draft("a", &[])]]);
    assert!(c.look().is_empty() && b.look().is_empty(), "only once");
}

#[test]
fn what_was_found_stays_until_it_is_written_again() {
    let dir = tempfile::tempdir().unwrap();
    let new = || Store::new(dir.path().to_path_buf());
    let old = [draft("old", &["file"])];
    keep(&mut new(), &old, 0);
    let mut b = new();
    assert_eq!(b.look(), std::slice::from_ref(&old));
    keep(&mut b, &[draft("typed before it came", &[])], 0);
    assert_eq!(folders(dir.path()).len(), 2);
    drop(b);
    let mut c = new();
    assert_eq!(c.look().len(), 2);
    keep(&mut c, &old, 2);
    assert_eq!(folders(dir.path()).len(), 1);
    drop(c);
    assert_eq!(new().look(), [old]);
}

#[test]
fn an_app_with_nothing_unsent_leaves_no_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = Store::new(dir.path().to_path_buf());
    keep(&mut a, &[draft("a", &[])], 0);
    a.done();
    assert_eq!(folders(dir.path()).len(), 1);
    keep(&mut a, &[], 0);
    a.done();
    assert!(folders(dir.path()).is_empty());
}

#[test]
fn a_file_that_cannot_be_read_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let later = dir.path().join("0-later");
    std::fs::create_dir(&later).unwrap();
    std::fs::write(
        later.join(TEXTS),
        r#"[{"is":"something of a later version"}]"#,
    )
    .unwrap();
    let mut a = Store::new(dir.path().to_path_buf());
    assert!(a.look().is_empty());
    assert!(a.unread[0].contains(&later.display().to_string()));
    keep(&mut a, &[], 1);
    assert!(later.join(TEXTS).exists());
}

#[test]
fn a_failed_write_is_made_good() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    std::fs::write(&root, "in the way").unwrap();
    let mut a = Store::new(root.clone());
    let texts = Texts::of(vec![draft("a", &["file"])]);
    assert!(a.keep(&texts, 0).is_err());
    std::fs::remove_file(&root).unwrap();
    a.keep(&texts, 0).unwrap();
    drop(a);
    assert_eq!(Store::new(root).look(), [[draft("a", &["file"])]]);
}

#[test]
fn a_folder_that_cannot_be_opened_hides_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let new = || Store::new(dir.path().to_path_buf());
    keep(&mut new(), &[draft("a", &[])], 0);
    std::fs::create_dir_all(dir.path().join("9-later").join(LOCK)).unwrap();
    let mut b = new();
    assert_eq!(b.look(), [[draft("a", &[])]]);
    assert!(b.look().is_empty());
}

#[test]
fn a_folder_that_could_not_be_removed_is_tried_again_and_not_handed_out() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let new = || Store::new(dir.path().to_path_buf());
    let old = [draft("old", &[])];
    keep(&mut new(), &old, 0);
    let stuck = folders(dir.path()).remove(0).join("stuck");
    std::fs::create_dir(&stuck).unwrap();
    std::fs::write(stuck.join("file"), "").unwrap();
    let rights = |mode| std::fs::set_permissions(&stuck, PermissionsExt::from_mode(mode)).unwrap();
    rights(0o500);
    let mut b = new();
    assert_eq!(b.look().len(), 1);
    assert!(b.keep(&Texts::of(old.to_vec()), 1).is_err());
    let mut c = new();
    assert!(c.look().is_empty(), "it is b's");
    rights(0o700);
    keep(&mut b, &old, 1);
    assert_eq!(folders(dir.path()).len(), 1, "only its own");
    drop(b);
    assert_eq!(c.look(), [old]);
}

/// The disk is full and then not: it is said both times. At the end it is tried once more, at once.
#[test]
fn a_write_that_fails_is_said_and_tried_again_at_the_end() {
    use futures::StreamExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    std::fs::write(&root, "in the way").unwrap();
    let (keeper, mut said) = Keeper::start(root.clone());
    keeper.keep(vec![draft("a", &[])], 0);
    let mut next = || futures::executor::block_on(said.next()).unwrap();
    let why = |said| match said {
        Said::NotSaved(why) => why,
        other => panic!("{other:?}"),
    };
    let first = why(next());
    assert!(first.contains(&root.display().to_string()), "{first}");
    let last = keeper.done().unwrap_err();
    assert_eq!(why(next()), last);
    std::fs::remove_file(&root).unwrap();
    assert_eq!(keeper.done(), Ok(()));
    assert_eq!(next(), Said::Saved);
    assert_eq!(keeper.done(), Ok(()), "nothing is left to write");
    drop(keeper);
    let mut left = Store::new(root);
    let until = Instant::now() + Duration::from_secs(10);
    let all = loop {
        // Its thread lets go of the lock a moment after the app.
        let all = left.look();
        if !all.is_empty() || Instant::now() > until {
            break all;
        }
        std::thread::yield_now();
    };
    assert_eq!(all, [[draft("a", &[])]]);
}

#[test]
fn an_attachment_whose_file_is_gone_is_said_and_its_text_stays() {
    let dir = tempfile::tempdir().unwrap();
    let new = || Store::new(dir.path().to_path_buf());
    keep(&mut new(), &[draft("a", &["file"])], 0);
    let own = folders(dir.path()).remove(0);
    std::fs::remove_file(own.join(file_name("file"))).unwrap();
    let mut b = new();
    assert_eq!(b.look(), [[draft("a", &[])]]);
    let [why] = &b.unread[..] else {
        panic!("{:?}", b.unread)
    };
    assert!(why.starts_with("notes.txt is no longer attached"), "{why}");
}

/// One that is there and cannot be read stays with its text: letting go of the folder would delete it.
#[test]
fn an_attachment_that_cannot_be_read_now_is_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let new = || Store::new(dir.path().to_path_buf());
    keep(&mut new(), &[draft("a", &["file"])], 0);
    let own = folders(dir.path()).remove(0);
    let file = own.join(file_name("file"));
    std::fs::write(&file, [0xff]).unwrap();
    let mut b = new();
    assert!(b.look().is_empty() && b.look().is_empty());
    keep(&mut b, &[], 1);
    assert!(file.exists());
    assert_eq!(b.unread.len(), 1, "said once");
    assert!(b.unread[0].contains(&own.display().to_string()));
}

#[test]
fn a_text_that_nothing_writes_any_more_is_not_saved_and_that_is_said_at_once() {
    let (jobs, todo) = mpsc::channel();
    let (say, mut said) = unbounded();
    let keeper = Keeper { jobs, say };
    drop(todo);
    keeper.keep(vec![draft("one", &[])], 0);
    let not_saved = Said::NotSaved(ENDED.into());
    assert_eq!(said.try_recv().ok(), Some(not_saved));
    assert_eq!(keeper.done(), Err(ENDED.into()));
}
