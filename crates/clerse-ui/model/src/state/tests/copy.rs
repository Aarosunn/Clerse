use crate::state::copy::{At, Canvas, Chat, Common, Kept, Lists, MachineCopy, Update};
use crate::test_support::{node, project};
use clerse_protocol::{
    CanvasChat, CanvasLayout, ChatNodes, Hex32, MachineId, NodeId, NodeStatus, Place, ProjectId,
    Role, RunId, View, ViewItem, ViewKind, ViewState,
};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const RELEASE: &str = "0.2.7";
const ROOMY: u64 = 1_000_000;
const WORD: &str = "marzipan";
const NO_CHAT: [NodeId; 0] = [];

fn hex(digit: char) -> Hex32 {
    Hex32::try_from(digit.to_string().repeat(32)).unwrap()
}

fn machine(digit: char) -> MachineId {
    MachineId(hex(digit))
}

fn run(digit: char) -> RunId {
    RunId(hex(digit))
}

fn at(n: u64) -> Place {
    of_run('a', n)
}

fn of_run(digit: char, n: u64) -> Place {
    Place { run: run(digit), n }
}

fn window(far: &TempDir) -> MachineCopy {
    with_limit(far, ROOMY)
}

fn with_limit(far: &TempDir, most_bytes: u64) -> MachineCopy {
    MachineCopy::open_in(far.path(), machine('1'), RELEASE, most_bytes).unwrap()
}

fn folder(far: &TempDir) -> PathBuf {
    far.path().join("1".repeat(32))
}

fn chat_file(far: &TempDir, id: NodeId) -> PathBuf {
    folder(far).join(format!("chat-{id}.json"))
}

fn names(dir: &Path) -> BTreeSet<String> {
    let all = std::fs::read_dir(dir).unwrap();
    all.map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.starts_with(".window-"))
        .collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(ToString::to_string).collect()
}

fn nodes(id: NodeId, text: &str) -> ChatNodes {
    let mut first = node(id, None, Role::User);
    first.content.text = text.into();
    let mut reply = node(id + 1, Some(id), Role::Assistant);
    reply.content.text = format!("You said: {text}");
    ChatNodes {
        chat_id: id,
        nodes: vec![first, reply],
    }
}

fn chat(id: NodeId, at: Place, text: &str) -> Chat {
    Chat {
        project_id: 1,
        nodes: At {
            at,
            is: nodes(id, text),
        },
    }
}

fn chats(all: impl IntoIterator<Item = Chat>) -> Update {
    Update {
        chats: all.into_iter().collect(),
        ..Update::default()
    }
}

fn open(ids: &[NodeId]) -> Update {
    Update {
        open: ids.iter().copied().collect(),
        ..Update::default()
    }
}

fn card(id: i64, kind: ViewKind, text: &str) -> View {
    View {
        id,
        project_id: 1,
        node_id: Some(10),
        linked_id: None,
        state: ViewState::Open,
        item: ViewItem {
            kind,
            title: "Card".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some(text.into()),
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
        place: None,
        calls: vec![],
        plan: vec![],
        created_at: 1,
        updated_at: 2,
    }
}

fn canvas(text: &str) -> Canvas {
    let mut asked = super::aside(5, Some(11), NodeStatus::Done);
    asked.question = text.into();
    Canvas {
        chats: vec![CanvasChat {
            chat_id: 10,
            folder_id: 1,
            pinned: true,
            used_at: 7,
            number: Some(1),
            place: Some(0),
        }],
        layout: CanvasLayout {
            selected: Some(10),
            ..CanvasLayout::default()
        },
        cards: vec![card(3, ViewKind::Note, text)],
        asides: vec![asked],
    }
}

fn canvas_of(project: ProjectId, at: Place, text: &str) -> Update {
    Update {
        canvases: BTreeMap::from([(
            project,
            At {
                at,
                is: canvas(text),
            },
        )]),
        ..Update::default()
    }
}

fn common(at: Place, name: &str) -> Update {
    Update {
        common: Some(At {
            at,
            is: Common {
                projects: vec![project(1, name)],
                collections: vec![],
            },
        }),
        ..Update::default()
    }
}

fn place_of(copy: &MachineCopy, id: NodeId) -> Option<Place> {
    copy.chat(id).unwrap().map(|chat| chat.at)
}

fn is_empty(copy: &MachineCopy) -> bool {
    copy.lists().unwrap() == Lists::default()
}

fn files_below(dir: &Path) -> Vec<PathBuf> {
    let (mut found, mut dirs) = (vec![], vec![dir.to_owned()]);
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

fn files_with(dir: &Path, word: &str) -> Vec<PathBuf> {
    let mut found = files_below(dir);
    found.retain(|path| {
        let bytes = std::fs::read(path).unwrap();
        String::from_utf8_lossy(&bytes).contains(word)
    });
    found
}

#[test]
fn what_was_put_in_is_there_after_a_restart() {
    let far = tempfile::tempdir().unwrap();
    let update = Update {
        common: common(at(90), "héllo").common,
        canvases: canvas_of(1, at(80), "a note").canvases,
        chats: vec![chat(10, at(85), "grüße 🦀\nline two")],
        open: BTreeSet::from([10]),
    };
    let copy = window(&far);
    assert_eq!(copy.put(update.clone(), 1000).unwrap(), NO_CHAT);
    drop(copy);

    let copy = window(&far);
    let bytes = std::fs::metadata(chat_file(&far, 10)).unwrap().len();
    let kept = Kept {
        project_id: 1,
        at: at(85),
        bytes,
        read_at: 1000,
    };
    let expected = Lists {
        common: update.common,
        canvases: update.canvases,
        chats: BTreeMap::from([(10, kept)]),
    };
    assert_eq!(copy.lists().unwrap(), expected);
    let given = update.chats.into_iter().next().unwrap().nodes;
    assert_eq!(copy.chat(10).unwrap(), Some(given));
    assert_eq!(copy.chat(11).unwrap(), None);
    assert_eq!(names(&folder(&far)), set(&["chat-10.json", "index.json"]));
}

#[test]
fn the_first_line_of_a_file_says_what_it_is() {
    let far = tempfile::tempdir().unwrap();
    let copy = window(&far);
    copy.put(chats([chat(10, at(85), "hi")]), 1000).unwrap();
    let text = std::fs::read_to_string(chat_file(&far, 10)).unwrap();
    let (line, json) = text.split_once('\n').unwrap();
    let mut line: serde_json::Value = serde_json::from_str(line).unwrap();
    let sum = line.as_object_mut().unwrap().remove("crc32").unwrap();
    let mut expected = flate2::Crc::new();
    let without_sum = text.replacen(&format!("\"crc32\":{sum}"), "\"crc32\":0", 1);
    expected.update(without_sum.replacen('\n', "", 1).as_bytes());
    assert_eq!(sum, expected.sum());
    let expected = serde_json::json!({
        "clerse_copy": 1, "release": RELEASE, "machine": "1".repeat(32), "what": "chat", "id": 10,
        "at": {"run": "a".repeat(32), "n": 85}, "bytes": json.len(),
    });
    assert_eq!(line, expected);
}

#[test]
fn a_picture_is_left_out_and_its_size_stays() {
    let far = tempfile::tempdir().unwrap();
    let copy = window(&far);
    for (data, size) in [("TWFu", 3), ("TWE=", 2), ("TQ==", 1), ("", 0)] {
        let mut given = canvas_of(1, at(80), "x");
        let cards = &mut given.canvases.get_mut(&1).unwrap().is.cards;
        let mut picture = card(4, ViewKind::Image, "");
        picture.item.media_type = Some("image/png".into());
        let mut expected = picture.clone();
        picture.item.data = Some(data.into());
        expected.item.data_bytes = Some(size);
        *cards = vec![picture];
        copy.put(given, 1000).unwrap();
        assert_eq!(copy.lists().unwrap().canvases[&1].is.cards, [expected]);
    }
}

#[test]
fn a_picture_that_never_came_keeps_the_size_it_was_told_with() {
    let far = tempfile::tempdir().unwrap();
    let copy = window(&far);
    let mut given = canvas_of(1, at(80), "x");
    let card = &mut given.canvases.get_mut(&1).unwrap().is.cards[0];
    card.item.data_bytes = Some(4711);
    copy.put(given.clone(), 1000).unwrap();
    assert_eq!(copy.lists().unwrap().canvases, given.canvases);
}

fn size_of_all(far: &TempDir) -> u64 {
    let all = files_below(&folder(far)).into_iter();
    all.map(|path| std::fs::metadata(path).unwrap().len()).sum()
}

#[test]
fn above_the_limit_the_chat_unread_for_longest_goes() {
    let far = tempfile::tempdir().unwrap();
    let copy = window(&far);
    let long = "x".repeat(10_000);
    for (id, now) in [(10, 3000), (20, 1000), (30, 2000)] {
        copy.put(chats([chat(id, at(1), &long)]), now).unwrap();
    }
    let full = size_of_all(&far);
    drop(copy);

    let copy = with_limit(&far, full);
    copy.put(Update::default(), 4000).unwrap();
    assert_eq!(names(&folder(&far)).len(), 4, "the limit itself is allowed");
    drop(copy);

    let copy = with_limit(&far, full - 1);
    copy.put(chats([chat(10, at(2), &long)]), 4000).unwrap();
    assert!(size_of_all(&far) < full);
    let left = set(&["chat-10.json", "chat-30.json", "index.json"]);
    assert_eq!(names(&folder(&far)), left);
    assert_eq!(copy.lists().unwrap().chats[&10].read_at, 3000);
    assert_eq!(place_of(&copy, 20), None);
}

#[test]
fn reading_a_chat_again_makes_another_one_go_first() {
    let far = tempfile::tempdir().unwrap();
    let copy = window(&far);
    let long = "x".repeat(10_000);
    copy.put(chats([chat(10, at(1), &long)]), 1000).unwrap();
    copy.put(chats([chat(20, at(1), &long)]), 2000).unwrap();
    copy.put(open(&[10]), 3000).unwrap();
    drop(copy);
    with_limit(&far, 30_000).put(open(&[]), 4000).unwrap();
    assert_eq!(names(&folder(&far)), set(&["chat-10.json", "index.json"]));
}

#[test]
fn an_open_chat_stays_above_the_limit_whichever_window_has_it() {
    let far = tempfile::tempdir().unwrap();
    let (here, there) = (with_limit(&far, 1), with_limit(&far, 1));
    let mut mine = chats([chat(10, at(1), "mine"), chat(30, at(1), "nobody's")]);
    mine.open = BTreeSet::from([10]);
    let mut other = chats([chat(20, at(1), "the other's")]);
    other.open = BTreeSet::from([20]);
    here.put(mine, 1000).unwrap();
    assert_eq!(names(&folder(&far)), set(&["chat-10.json", "index.json"]));
    there.put(other, 2000).unwrap();
    let both = set(&["chat-10.json", "chat-20.json", "index.json"]);
    assert_eq!(names(&folder(&far)), both);

    drop(here);
    there.put(open(&[20]), 3000).unwrap();
    assert_eq!(names(&folder(&far)), set(&["chat-20.json", "index.json"]));

    there.put(open(&[]), 4000).unwrap();
    assert_eq!(names(&folder(&far)), set(&["index.json"]));
}

fn filled(far: &TempDir) -> MachineCopy {
    let copy = window(far);
    let mut update = canvas_of(1, at(4), "x");
    update.chats = vec![chat(10, at(4), "x"), chat(20, at(4), "y")];
    copy.put(update, 1000).unwrap();
    copy
}

fn damages(whole: &[u8]) -> Vec<Vec<u8>> {
    let cut = (0..whole.len()).map(|len| whole[..len].to_vec());
    let flipped = (0..whole.len()).map(|i| {
        let mut bytes = whole.to_vec();
        bytes[i] ^= 1;
        bytes
    });
    let longer = [whole, b"{}"].concat();
    cut.chain(flipped).chain([longer]).collect()
}

#[test]
fn a_damaged_chat_is_thrown_away_whichever_byte_it_is() {
    let far = tempfile::tempdir().unwrap();
    let copy = filled(&far);
    let index = std::fs::read(folder(&far).join("index.json")).unwrap();
    let whole = std::fs::read(chat_file(&far, 10)).unwrap();
    for damaged in damages(&whole) {
        std::fs::write(folder(&far).join("index.json"), &index).unwrap();
        std::fs::write(chat_file(&far, 10), &damaged).unwrap();
        let text = String::from_utf8_lossy(&damaged).into_owned();
        assert_eq!(copy.chat(10).unwrap(), None, "{text}");
        assert!(!chat_file(&far, 10).exists(), "{text}");
    }
    assert_eq!(place_of(&copy, 20), Some(at(4)));
}

#[test]
fn a_damaged_index_takes_the_whole_copy_with_it() {
    let far = tempfile::tempdir().unwrap();
    let copy = filled(&far);
    let whole = std::fs::read(folder(&far).join("index.json")).unwrap();
    let other = std::fs::read(chat_file(&far, 20)).unwrap();
    for damaged in damages(&whole) {
        std::fs::write(folder(&far).join("index.json"), &damaged).unwrap();
        std::fs::write(chat_file(&far, 20), &other).unwrap();
        let text = String::from_utf8_lossy(&damaged).into_owned();
        assert!(is_empty(&copy), "{text}");
        assert_eq!(names(&folder(&far)), set(&[]), "{text}");
    }
}

#[test]
fn a_copy_of_another_release_or_machine_is_thrown_away() {
    for (id, release) in [('1', "0.2.8"), ('2', RELEASE)] {
        let far = tempfile::tempdir().unwrap();
        drop(filled(&far));
        let its = far.path().join(id.to_string().repeat(32));
        if its != folder(&far) {
            std::fs::rename(folder(&far), &its).unwrap();
        }
        let copy = MachineCopy::open_in(far.path(), machine(id), release, ROOMY).unwrap();
        assert!(is_empty(&copy));
        assert_eq!(copy.chat(10).unwrap(), None);
        assert_eq!(names(&its), set(&[]));
    }
}

#[test]
fn a_chat_under_the_number_of_another_one_is_thrown_away() {
    let far = tempfile::tempdir().unwrap();
    let copy = filled(&far);
    std::fs::copy(chat_file(&far, 20), chat_file(&far, 10)).unwrap();
    assert_eq!(copy.chat(10).unwrap(), None);
    assert!(!chat_file(&far, 10).exists());
}

#[test]
fn a_chat_that_was_not_written_in_time_is_thrown_away_and_a_newer_one_is_not() {
    let far = tempfile::tempdir().unwrap();
    let copy = filled(&far);
    let index = folder(&far).join("index.json");
    let (old_index, old_chat) = (
        std::fs::read(&index).unwrap(),
        std::fs::read(chat_file(&far, 10)).unwrap(),
    );
    copy.put(chats([chat(10, at(5), "later")]), 1000).unwrap();
    let new_index = std::fs::read(&index).unwrap();

    std::fs::write(&index, &old_index).unwrap();
    assert_eq!(place_of(&copy, 10), Some(at(5)));

    std::fs::write(&index, &new_index).unwrap();
    std::fs::write(chat_file(&far, 10), &old_chat).unwrap();
    assert_eq!(place_of(&copy, 10), None);
    assert!(!chat_file(&far, 10).exists());
}

#[test]
fn what_a_killed_app_left_is_removed_and_nothing_else() {
    let far = tempfile::tempdir().unwrap();
    drop(filled(&far));
    let dir = folder(&far);
    std::fs::write(dir.join(".new-4711-0"), "{\"clerse_co").unwrap();
    std::fs::copy(dir.join("chat-10.json"), dir.join("chat-30.json")).unwrap();
    std::fs::write(dir.join("chat-+30.json"), "not ours").unwrap();
    std::fs::write(dir.join("notes.txt"), "not ours").unwrap();
    std::fs::create_dir(dir.join("unsent")).unwrap();
    std::fs::write(dir.join("unsent/unsent.json"), "[]").unwrap();
    std::fs::remove_file(dir.join("chat-20.json")).unwrap();

    let copy = window(&far);
    let left = [
        "chat-+30.json",
        "chat-10.json",
        "index.json",
        "notes.txt",
        "unsent",
    ];
    assert_eq!(names(&dir), set(&left));
    assert!(dir.join("unsent/unsent.json").exists());
    let listed: Vec<NodeId> = copy.lists().unwrap().chats.into_keys().collect();
    assert_eq!(listed, [10]);
}

#[test]
fn the_mark_of_a_window_goes_with_the_window() {
    let far = tempfile::tempdir().unwrap();
    let marks = || {
        let all = files_below(&folder(&far)).into_iter();
        all.filter(|path| path.to_string_lossy().contains(".window-"))
            .count()
    };
    let (here, there) = (window(&far), window(&far));
    assert_eq!(marks(), 2);
    drop(there);
    here.lists().unwrap();
    assert_eq!(marks(), 1);
}

#[test]
fn after_a_wipe_the_words_are_in_none_of_its_files() {
    let far = tempfile::tempdir().unwrap();
    let (copy, late) = (window(&far), window(&far));
    let mut update = canvas_of(1, at(50), WORD);
    update.chats = vec![chat(10, at(50), WORD), chat(20, at(50), "stays")];
    copy.put(update.clone(), 1000).unwrap();
    copy.put(canvas_of(2, at(50), "stays"), 1000).unwrap();
    assert_eq!(files_with(far.path(), WORD).len(), 2);

    copy.remove(1, &[10], &at(60)).unwrap();
    let nothing: Vec<PathBuf> = vec![];
    assert_eq!(files_with(far.path(), WORD), nothing);
    let lists = copy.lists().unwrap();
    assert_eq!(lists.canvases.into_keys().collect::<Vec<_>>(), [2]);
    assert_eq!(lists.chats.into_keys().collect::<Vec<_>>(), [20]);

    assert_eq!(late.put(update, 2000).unwrap(), [10, 20]);
    assert_eq!(files_with(far.path(), WORD), nothing);
}

#[test]
fn words_of_a_chat_that_is_not_in_the_copy_cannot_come_later() {
    let far = tempfile::tempdir().unwrap();
    let (copy, late) = (window(&far), window(&far));
    copy.remove(1, &[10], &at(60)).unwrap();
    let mut update = canvas_of(1, at(59), WORD);
    update.chats = vec![chat(10, at(60), WORD)];
    assert_eq!(late.put(update, 2000).unwrap(), [10]);
    let nothing: Vec<PathBuf> = vec![];
    assert_eq!(files_with(far.path(), WORD), nothing);
}

#[test]
fn a_removed_chat_empties_the_canvas_it_was_kept_under_too() {
    let far = tempfile::tempdir().unwrap();
    let copy = window(&far);
    let mut update = canvas_of(1, at(50), WORD);
    update.chats = vec![chat(10, at(50), "moved since")];
    copy.put(update, 1000).unwrap();
    copy.remove(2, &[10], &at(60)).unwrap();
    assert!(is_empty(&copy));
}

#[test]
fn a_removal_that_cannot_be_written_down_leaves_no_words() {
    let far = tempfile::tempdir().unwrap();
    let copy = window(&far);
    let mut update = canvas_of(1, at(50), WORD);
    update.chats = vec![chat(10, at(50), WORD)];
    copy.put(update, 1000).unwrap();
    for entry in std::fs::read_dir(folder(&far)).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if let Some(window) = name.strip_prefix(".window-") {
            std::fs::create_dir(folder(&far).join(format!(".new-{window}"))).unwrap();
        }
    }
    copy.remove(1, &[10], &at(60)).unwrap_err();
    let nothing: Vec<PathBuf> = vec![];
    assert_eq!(files_with(far.path(), WORD), nothing);
}

#[test]
fn after_undo_a_removed_chat_comes_back_and_a_late_removal_leaves_it() {
    let far = tempfile::tempdir().unwrap();
    let (copy, late) = (window(&far), window(&far));
    copy.remove(1, &[10], &at(60)).unwrap();
    let mut back = canvas_of(1, at(70), "back");
    back.chats = vec![chat(10, at(70), "back")];
    assert_eq!(copy.put(back.clone(), 1000).unwrap(), NO_CHAT);

    late.remove(1, &[10], &at(60)).unwrap();
    assert_eq!(place_of(&copy, 10), Some(at(70)));
    assert_eq!(copy.lists().unwrap().canvases, back.canvases);

    copy.remove(1, &[10], &at(80)).unwrap();
    late.remove(1, &[10], &at(60)).unwrap();
    assert_eq!(late.put(back, 1000).unwrap(), [10]);
    assert!(is_empty(&copy));
}

#[test]
fn a_late_removal_does_not_open_the_way_for_what_a_newer_one_keeps_out() {
    let far = tempfile::tempdir().unwrap();
    let (copy, late) = (window(&far), window(&far));
    copy.remove(1, &[10], &at(80)).unwrap();
    late.remove(1, &[10], &at(60)).unwrap();
    let mut moved = chat(10, at(70), WORD);
    moved.project_id = 2;
    assert_eq!(late.put(chats([moved]), 1000).unwrap(), [10]);
}

#[test]
fn a_write_that_fails_leaves_nothing_of_it() {
    let far = tempfile::tempdir().unwrap();
    let copy = window(&far);
    std::fs::create_dir(chat_file(&far, 10)).unwrap();
    copy.put(chats([chat(10, at(1), WORD)]), 1000).unwrap_err();
    assert_eq!(names(&folder(&far)), set(&["chat-10.json"]));
}

#[test]
fn an_older_place_never_replaces_a_newer_one_also_over_a_restart_of_the_daemon() {
    for older in [at(60), of_run('b', 60)] {
        let far = tempfile::tempdir().unwrap();
        let (copy, late) = (window(&far), window(&far));
        let all = |at: Place, text: &str| Update {
            common: common(at.clone(), text).common,
            canvases: canvas_of(1, at.clone(), text).canvases,
            chats: vec![chat(10, at, text)],
            open: BTreeSet::new(),
        };
        copy.put(all(at(70), "new"), 1000).unwrap();
        let before = copy.lists().unwrap();
        assert_eq!(late.put(all(older, "old"), 1000).unwrap(), [10]);
        assert_eq!(copy.lists().unwrap(), before);
        assert_eq!(copy.chat(10).unwrap().unwrap().is, nodes(10, "new"));

        let same = all(at(70), "changed");
        assert_eq!(late.put(same.clone(), 1000).unwrap(), NO_CHAT);
        let lists = copy.lists().unwrap();
        assert_eq!((lists.common, lists.canvases), (same.common, same.canvases));
        assert_eq!(copy.chat(10).unwrap().unwrap().is, nodes(10, "changed"));
    }
}

#[test]
fn a_chat_that_is_behind_its_canvas_is_not_taken() {
    let far = tempfile::tempdir().unwrap();
    let (copy, late) = (window(&far), window(&far));
    copy.put(canvas_of(1, at(70), "new"), 1000).unwrap();
    let behind = late.put(chats([chat(10, at(69), "old")]), 1000).unwrap();
    assert_eq!(behind, [10]);
    assert_eq!(names(&folder(&far)), set(&["index.json"]));
    let mut elsewhere = chat(10, at(69), "of a canvas without lists");
    elsewhere.project_id = 2;
    assert_eq!(late.put(chats([elsewhere]), 1000).unwrap(), NO_CHAT);
}

#[test]
fn two_windows_that_write_at_once_leave_the_newest_and_lose_nothing() {
    const ROUNDS: u64 = 50;
    let far = tempfile::tempdir().unwrap();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|threads| {
        for own in [100, 200] {
            let (copy, start) = (window(&far), &start);
            threads.spawn(move || {
                start.wait();
                for n in 1..=ROUNDS {
                    let both = [
                        chat(10, at(n), &format!("shared {n}")),
                        chat(own, at(n), &format!("own {n}")),
                    ];
                    copy.put(chats(both), n as i64).unwrap();
                    let read = copy.chat(10).unwrap().unwrap();
                    assert_eq!(read.is, nodes(10, &format!("shared {}", read.at.n)));
                    assert!(read.at.n >= n);
                }
            });
        }
    });
    let copy = window(&far);
    let expect = |id, text: String| {
        let whole = At {
            at: at(ROUNDS),
            is: nodes(id, &text),
        };
        assert_eq!(copy.chat(id).unwrap(), Some(whole));
    };
    expect(10, format!("shared {ROUNDS}"));
    expect(100, format!("own {ROUNDS}"));
    expect(200, format!("own {ROUNDS}"));
}

#[test]
fn only_the_user_can_read_it() {
    let far = tempfile::tempdir().unwrap();
    let rights = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let copies = far.path().join("far");
    let id = "1".repeat(32);
    std::fs::create_dir_all(copies.join(&id)).unwrap();
    let wide = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(copies.join(&id), wide).unwrap();
    let copy = MachineCopy::open_in(&copies, machine('1'), RELEASE, ROOMY).unwrap();
    copy.put(chats([chat(10, at(1), "x")]), 1000).unwrap();
    assert_eq!(rights(&copies.join(&id)), 0o700);
    let files = files_below(&copies);
    assert_eq!(files.len(), 4, "{files:?}");
    for file in files {
        assert_eq!(rights(&file), 0o600, "{}", file.display());
    }

    let fresh = far.path().join("fresh");
    drop(MachineCopy::open_in(&fresh, machine('1'), RELEASE, ROOMY).unwrap());
    assert_eq!(rights(&fresh), 0o700);
    assert_eq!(rights(&fresh.join(&id)), 0o700);
}

#[test]
fn a_link_in_the_place_of_the_folder_is_not_followed() {
    let far = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("chat-10.json"), "not ours").unwrap();
    let wide = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(elsewhere.path(), wide).unwrap();
    symlink(elsewhere.path(), folder(&far)).unwrap();
    assert!(MachineCopy::open_in(far.path(), machine('1'), RELEASE, ROOMY).is_err());
    assert_eq!(files_below(elsewhere.path()).len(), 1);
    let rights = std::fs::metadata(elsewhere.path()).unwrap().permissions();
    assert_eq!(rights.mode() & 0o777, 0o755);
}

#[test]
fn after_a_restored_database_the_copy_begins_anew_once() {
    let far = tempfile::tempdir().unwrap();
    let (copy, late) = (window(&far), window(&far));
    let old = || {
        let mut update = canvas_of(1, at(90), WORD);
        update.common = common(at(90), WORD).common;
        update.chats = vec![chat(10, at(90), WORD)];
        update
    };
    copy.put(old(), 1000).unwrap();
    copy.remove(1, &[20], &at(90)).unwrap();
    std::fs::create_dir(folder(&far).join("unsent")).unwrap();
    copy.throw_away(&run('a')).unwrap();
    assert!(is_empty(&copy));
    assert_eq!(names(&folder(&far)), set(&["index.json", "unsent"]));

    let now = |n| of_run('b', n);
    let fresh = chats([chat(10, now(5), "new"), chat(20, now(5), "new")]);
    assert_eq!(copy.put(fresh, 1000).unwrap(), NO_CHAT);
    late.throw_away(&run('a')).unwrap();
    assert_eq!(late.put(old(), 1000).unwrap(), [10]);
    late.remove(1, &[20], &at(99)).unwrap();
    assert_eq!(place_of(&copy, 10), Some(now(5)));
    assert_eq!(place_of(&copy, 20), Some(now(5)));
    let nothing: Vec<PathBuf> = vec![];
    assert_eq!(files_with(far.path(), WORD), nothing);
}

#[test]
fn a_forgotten_machine_is_gone_and_no_other_window_brings_it_back() {
    let far = tempfile::tempdir().unwrap();
    let other = MachineCopy::open_in(far.path(), machine('2'), RELEASE, ROOMY).unwrap();
    other.put(chats([chat(10, at(1), "stays")]), 1000).unwrap();
    let (copy, late, later) = (filled(&far), window(&far), window(&far));
    std::fs::create_dir(folder(&far).join("unsent")).unwrap();
    copy.forget().unwrap();
    assert!(!folder(&far).exists());

    let again = || chats([chat(10, at(9), WORD)]);
    let why = late.put(again(), 1000).unwrap_err();
    assert_eq!(why.kind(), std::io::ErrorKind::NotFound);
    assert!(!folder(&far).exists());

    let added = filled(&far);
    late.put(again(), 1000).unwrap_err();
    later.forget().unwrap();
    assert_eq!(place_of(&added, 10), Some(at(4)));
    assert_eq!(place_of(&other, 10), Some(at(1)));
}
