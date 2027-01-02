use super::clear::{later, tell};
use super::slash_wipe::{GET, answer, enter, on_model, reply_is, status};
use super::unsent::{Heard, left, opens_with, select};
use super::*;
use crate::app::unsent::Keeper;
use clerse_protocol::{
    AttachmentInput, AttachmentKind, ErrorCode, Node, NodeStatus, RpcError, WaitingWipe,
};
use serde_json::Value;
use std::path::Path;

const LIST: Call = Call::WipeList {};
const LOOK: Call = Call::ChatNodes { node_id: 20 };
const NEVER: i64 = i64::MAX;
const OVER: i64 = 1;
const TEN_MINUTES: u64 = 10 * 60 * 1000;
const WORDS: [&str; 5] = [
    "left in its box",
    "what stands in box.txt",
    "waits in the queue",
    "what stands in queue.txt",
    "changes a message with a time",
];

#[derive(Debug, Clone, PartialEq)]
enum Says {
    Is(Value),
    Fails(ErrorCode),
}

impl Says {
    fn result(&self) -> Result<Value, RpcError> {
        match self {
            Says::Is(value) => Ok(value.clone()),
            Says::Fails(code) => Err(RpcError::new(*code, "no")),
        }
    }
}

fn chat(first: NodeId, at: i64) -> Vec<Node> {
    let mut nodes = vec![
        said(first, None, Role::User, "asks"),
        said(first + 1, Some(first), Role::Assistant, "answers"),
    ];
    nodes.iter_mut().for_each(|n| n.created_at = at);
    nodes
}

fn both() -> Vec<Node> {
    [chat(1, 5), chat(20, 7)].concat()
}

fn starts(
    cx: &mut TestAppContext,
    nodes: Vec<Node>,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(2300.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    draw(cx);
    (wb, cx)
}

fn keeps(wb: &Entity<Workbench>, cx: &mut VisualTestContext, root: &Path) -> Heard {
    let mut heard = Heard::keeping(wb, cx, root);
    assert!(cx.simulate_close(), "it has read what is on the disk");
    heard.pass_on(cx);
    draw(cx);
    wb.update_in(cx, |t, w, cx| {
        t._tasks.push(crate::chat::connection::run_ticker(w, cx));
    });
    heard
}

fn ends(wb: Entity<Workbench>, cx: &mut VisualTestContext) {
    assert!(cx.simulate_close());
    drop(wb);
    cx.update(|w, _| w.remove_window());
    cx.run_until_parked();
}

fn attaches(wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &str) {
    let file = AttachmentInput {
        kind: AttachmentKind::File,
        name: name.into(),
        media_type: None,
        data: format!("what stands in {name}"),
        upload: None,
    };
    on_model(wb, cx, |m| m.attach(file));
}

fn changes_a_message_with_a_time(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let at = 4_102_444_800_000;
    let set = clerse_protocol::Schedule {
        id: 5,
        node_id: 20,
        project_id: 1,
        text: "set".into(),
        when: clerse_protocol::When::Once { at },
        zone: None,
        next_at: Some(at),
        missed_at: None,
        created_at: 0,
    };
    let schedules = vec![set];
    tell(wb, cx, Event::SchedulesUpdated { schedules });
    for name in ["later-clock", "set-edit-5"] {
        click_on(cx, name);
        draw(cx);
    }
    cx.simulate_keystrokes("ctrl-a delete");
    cx.simulate_input(WORDS[4]);
    click_on(cx, "later-clock");
    draw(cx);
}

fn types_in_both(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    tell(wb, cx, reply_is(21, NodeStatus::Streaming));
    select(wb, cx, 21);
    attaches(wb, cx, "queue.txt");
    enter(cx, "waits in the queue");
    cx.simulate_input("left in its box");
    attaches(wb, cx, "box.txt");
    select(wb, cx, 2);
    cx.simulate_input("of the other chat");
    select(wb, cx, 21);
    changes_a_message_with_a_time(wb, cx);
    select(wb, cx, 2);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(reply_is(21, NodeStatus::Done));
        l.dirty = true;
    });
    draw(cx);
}

fn wiped(undone: bool) -> Event {
    Event::ChatWiped {
        wipe_id: 3,
        project_id: 1,
        node_id: 20,
        heir_id: 1001,
        undone,
        chats: if undone { vec![20] } else { vec![] },
        canvases: vec![1],
    }
}

fn waits(erase_at: i64) -> Says {
    Says::Is(json!([WaitingWipe {
        wipe_id: 3,
        node_id: 20,
        heir_id: 1001,
        project_id: 1,
        title: None,
        wiped_at: 0,
        erase_at,
    }]))
}

fn none_waits() -> Says {
    Says::Is(json!([]))
}

fn is_there(at: i64) -> Says {
    Says::Is(json!({"chat_id": 20, "nodes": chat(20, at)}))
}

fn serves(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    list: &Says,
    look: &Says,
) -> Vec<Call> {
    let mut asked = vec![];
    for _ in 0..10 {
        let mut calls = sent_all(wb, cx);
        calls.retain(|c| *c == LIST || *c == LOOK || *c == GET);
        if calls.is_empty() {
            return asked;
        }
        for call in calls {
            let says = match &call {
                c if *c == LIST => list.result(),
                c if *c == LOOK => look.result(),
                _ => Ok(json!(clerse_protocol::CanvasLayout::default())),
            };
            answer(wb, cx, &call, says);
            asked.push(call);
        }
    }
    panic!("it asks without an end: {asked:?}");
}

fn in_ten_minutes(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    list: &Says,
    look: &Says,
) -> Vec<Call> {
    later(cx, TEN_MINUTES + 2000);
    let mut asked = serves(wb, cx, list, look);
    asked.retain(|c| *c != GET);
    asked
}

fn on_disk(root: &Path) -> String {
    let mut all = String::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => dirs.push(path),
                false => all += &std::fs::read_to_string(&path).unwrap_or_default(),
            }
        }
    }
    all
}

fn on_disk_when_written(wb: &Entity<Workbench>, cx: &mut VisualTestContext, root: &Path) -> String {
    wb.read_with(cx, |t, _| {
        t.kept.keeper.as_ref().map_or(Ok(()), Keeper::done)
    })
    .expect("written");
    on_disk(root)
}

fn all_is_kept(wb: &Entity<Workbench>, cx: &mut VisualTestContext, root: &Path) {
    later(cx, 2000);
    let whole = |text: &str| WORDS.iter().all(|w| text.contains(w));
    let disk = on_disk_when_written(wb, cx, root);
    assert!(whole(&disk), "{disk}");
    let kept = format!("{:?}", left(wb, cx));
    assert!(whole(&kept), "{kept}");
}

fn only_the_other_chats_text_is_left(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    root: &Path,
) {
    later(cx, 2000);
    let none = |text: &str| WORDS.iter().all(|w| !text.contains(w));
    let disk = on_disk_when_written(wb, cx, root);
    assert!(none(&disk), "{disk}");
    assert!(disk.contains("of the other chat"), "{disk}");
    let kept = format!("{:?}", left(wb, cx));
    assert!(none(&kept), "{kept}");
    assert!(kept.contains("of the other chat"), "{kept}");
}

fn wiped_with_text<'a>(
    cx: &'a mut TestAppContext,
    root: &Path,
) -> (Entity<Workbench>, &'a mut VisualTestContext, Heard) {
    let (wb, cx) = starts(cx, both());
    let heard = keeps(&wb, cx, root);
    serves(&wb, cx, &none_waits(), &is_there(7));
    types_in_both(&wb, cx);
    all_is_kept(&wb, cx, root);
    tell(&wb, cx, wiped(false));
    serves(&wb, cx, &waits(OVER), &Says::Fails(ErrorCode::NotFound));
    all_is_kept(&wb, cx, root);
    (wb, cx, heard)
}

fn restarts_in_folder_2<'a>(
    cx: &'a mut TestAppContext,
    root: &Path,
) -> (Entity<Workbench>, &'a mut VisualTestContext, Heard) {
    let (wb, first, _heard) = wiped_with_text(cx, root);
    ends(wb, first);
    let (wb, cx) = starts(cx, chat(1, 5));
    opens_with(&wb, cx, 2, vec![]);
    let heard = keeps(&wb, cx, root);
    all_is_kept(&wb, cx, root);
    (wb, cx, heard)
}

#[gpui::test]
fn the_text_of_an_erased_chat_goes_and_no_other(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx, _heard) = wiped_with_text(cx, dir.path());
    let gone = Says::Fails(ErrorCode::NotFound);
    assert_eq!(in_ten_minutes(&wb, cx, &waits(OVER), &gone), [LIST]);
    all_is_kept(&wb, cx, dir.path());
    let before = status(&wb, cx);
    in_ten_minutes(&wb, cx, &none_waits(), &gone);
    only_the_other_chats_text_is_left(&wb, cx, dir.path());
    assert_eq!(box_text(&wb, cx), "of the other chat");
    assert_eq!(status(&wb, cx), before, "nothing is said");
    assert_eq!(in_ten_minutes(&wb, cx, &none_waits(), &gone), []);
}

#[gpui::test]
fn it_goes_while_another_folder_is_open(cx: &mut TestAppContext) {
    let gone = Says::Fails(ErrorCode::NotFound);
    for restart in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (wb, cx, _heard) = match restart {
            true => restarts_in_folder_2(cx, dir.path()),
            false => {
                let (wb, cx, heard) = wiped_with_text(cx, dir.path());
                opens_with(&wb, cx, 2, vec![]);
                (wb, cx, heard)
            }
        };
        serves(&wb, cx, &waits(OVER), &gone);
        all_is_kept(&wb, cx, dir.path());
        in_ten_minutes(&wb, cx, &none_waits(), &gone);
        only_the_other_chats_text_is_left(&wb, cx, dir.path());
    }
}

#[gpui::test]
fn a_restart_after_the_erasing_takes_it_from_the_disk(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, first, _heard) = wiped_with_text(cx, dir.path());
    ends(wb, first);
    let (wb, cx) = starts(cx, chat(1, 5));
    let _heard = keeps(&wb, cx, dir.path());
    all_is_kept(&wb, cx, dir.path());
    serves(&wb, cx, &none_waits(), &Says::Fails(ErrorCode::NotFound));
    only_the_other_chats_text_is_left(&wb, cx, dir.path());
}

#[gpui::test]
fn a_chat_that_waits_keeps_its_text_over_a_restart_and_undo_brings_it_back(
    cx: &mut TestAppContext,
) {
    let gone = Says::Fails(ErrorCode::NotFound);
    for erase_at in [NEVER, OVER] {
        let dir = tempfile::tempdir().unwrap();
        let (wb, first, _heard) = wiped_with_text(cx, dir.path());
        ends(wb, first);
        let (wb, cx) = starts(cx, chat(1, 5));
        let _heard = keeps(&wb, cx, dir.path());
        later(cx, 2000);
        serves(&wb, cx, &waits(erase_at), &gone);
        all_is_kept(&wb, cx, dir.path());
        let again = in_ten_minutes(&wb, cx, &waits(erase_at), &gone);
        let due = if erase_at == OVER { vec![LIST] } else { vec![] };
        assert_eq!(again, due, "{erase_at}");
        later(cx, TEN_MINUTES / 2);
        assert_eq!(serves(&wb, cx, &waits(erase_at), &gone), []);
        all_is_kept(&wb, cx, dir.path());
        tell(&wb, cx, wiped(true));
        serves(&wb, cx, &none_waits(), &is_there(7));
        select(&wb, cx, 21);
        let text = box_text(&wb, cx);
        assert!(text.contains(WORDS[0]) && text.contains(WORDS[2]), "{text}");
        assert_eq!(on_model(&wb, cx, |m| m.attachments.len()), 2);
        all_is_kept(&wb, cx, dir.path());
        assert_eq!(in_ten_minutes(&wb, cx, &none_waits(), &gone), []);
        all_is_kept(&wb, cx, dir.path());
    }
}

#[gpui::test]
fn a_chat_that_came_back_unheard_keeps_its_text(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx, _heard) = restarts_in_folder_2(cx, dir.path());
    let asked = in_ten_minutes(&wb, cx, &none_waits(), &is_there(7));
    assert!(asked.contains(&LOOK), "{asked:?}");
    let gone = Says::Fails(ErrorCode::NotFound);
    assert_eq!(in_ten_minutes(&wb, cx, &none_waits(), &gone), []);
    all_is_kept(&wb, cx, dir.path());
    opens_with(&wb, cx, 1, both());
    serves(&wb, cx, &none_waits(), &is_there(7));
    select(&wb, cx, 21);
    assert!(box_text(&wb, cx).contains(WORDS[0]));
    all_is_kept(&wb, cx, dir.path());
}

#[gpui::test]
fn no_answer_but_not_found_takes_text_away(cx: &mut TestAppContext) {
    let gone = Says::Fails(ErrorCode::NotFound);
    let unclear = [
        (Says::Fails(ErrorCode::Internal), gone.clone()),
        (Says::Fails(ErrorCode::BadRequest), gone.clone()),
        (Says::Is(json!("no list")), gone.clone()),
        (none_waits(), Says::Fails(ErrorCode::Internal)),
        (none_waits(), Says::Fails(ErrorCode::BadRequest)),
        (none_waits(), Says::Is(json!("no chat"))),
        (none_waits(), Says::Is(json!({"chat_id": 20, "nodes": []}))),
    ];
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx, _heard) = restarts_in_folder_2(cx, dir.path());
    serves(&wb, cx, &waits(OVER), &gone);
    let before = status(&wb, cx);
    for (list, look) in unclear {
        let asked = in_ten_minutes(&wb, cx, &list, &look);
        assert!(asked.contains(&LIST), "{list:?}, {look:?}: {asked:?}");
        assert_eq!(asked.contains(&LOOK), list == none_waits());
        assert_eq!(status(&wb, cx), before, "{list:?}, {look:?}");
        all_is_kept(&wb, cx, dir.path());
    }
    in_ten_minutes(&wb, cx, &none_waits(), &gone);
    only_the_other_chats_text_is_left(&wb, cx, dir.path());
}

#[gpui::test]
fn without_a_connection_it_stays_and_is_asked_after_the_next(cx: &mut TestAppContext) {
    let gone = Says::Fails(ErrorCode::NotFound);
    for answered in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let (wb, cx, _heard) = restarts_in_folder_2(cx, dir.path());
        serves(&wb, cx, &waits(OVER), &gone);
        later(cx, TEN_MINUTES + 2000);
        for (call, says) in [(LIST, none_waits()), (LOOK, gone.clone())]
            .into_iter()
            .take(answered)
        {
            assert!(sent_all(&wb, cx).contains(&call), "{answered}: {call:?}");
            answer(&wb, cx, &call, says.result());
        }
        incoming(&wb, cx, Incoming::Closed("socket closed".into()));
        draw(cx);
        sent_all(&wb, cx);
        later(cx, TEN_MINUTES + 2000);
        assert_eq!(serves(&wb, cx, &none_waits(), &gone), [], "{answered}");
        all_is_kept(&wb, cx, dir.path());
        super::reconnect::back(&wb, cx, &[]);
        later(cx, 2000);
        let asked = serves(&wb, cx, &none_waits(), &gone);
        assert!(asked.contains(&LOOK), "{answered}: {asked:?}");
        only_the_other_chats_text_is_left(&wb, cx, dir.path());
    }
}

#[gpui::test]
fn an_answer_that_an_undo_overtook_takes_nothing_away(cx: &mut TestAppContext) {
    let gone = Says::Fails(ErrorCode::NotFound);
    for wiped_again in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (wb, cx, _heard) = restarts_in_folder_2(cx, dir.path());
        serves(&wb, cx, &waits(OVER), &gone);
        later(cx, TEN_MINUTES + 2000);
        assert!(sent_all(&wb, cx).contains(&LIST));
        answer(&wb, cx, &LIST, none_waits().result());
        assert!(sent_all(&wb, cx).contains(&LOOK));
        tell(&wb, cx, wiped(true));
        let mut list = none_waits();
        if wiped_again {
            tell(&wb, cx, wiped(false));
            list = waits(NEVER);
        }
        answer(&wb, cx, &LOOK, gone.result());
        serves(&wb, cx, &list, &gone);
        all_is_kept(&wb, cx, dir.path());
    }
}

#[gpui::test]
fn nothing_is_asked_while_no_kept_text_is_of_a_wiped_chat(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = starts(cx, both());
    let _heard = keeps(&wb, cx, dir.path());
    select(&wb, cx, 2);
    enter(cx, "");
    cx.simulate_input("of the other chat");
    tell(&wb, cx, wiped(false));
    let gone = Says::Fails(ErrorCode::NotFound);
    serves(&wb, cx, &waits(OVER), &gone);
    for _ in 0..3 {
        assert_eq!(in_ten_minutes(&wb, cx, &waits(OVER), &gone), []);
    }
    assert!(format!("{:?}", left(&wb, cx)).contains("of the other chat"));
}

#[gpui::test]
fn texts_an_older_app_left_are_all_read(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("0000000000001-1");
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join("a-file"), "what stands in old.txt").unwrap();
    let texts = r#"[{"project":{"id":1,"at":0},"node":{"id":1,"at":5},"what":{"is":"draft",
        "message":{"text":"an old draft","files":[{"kind":"file","name":"old.txt",
        "data":"a-file"}]},"options":{},"newest":2}},
        {"project":{"id":1,"at":0},"node":{"id":20,"at":7},"what":{"is":"about",
        "text":"an old description"}},
        {"project":{"id":7,"at":7},"node":null,"what":{"is":"draft",
        "message":{"text":"for a new chat","files":[]},"options":{}}}]"#;
    std::fs::write(old.join("unsent.json"), texts).unwrap();
    let (wb, cx) = starts(cx, both());
    opens_with(&wb, cx, 2, vec![]);
    let _heard = keeps(&wb, cx, dir.path());
    let kept = format!("{:?}", left(&wb, cx));
    for words in [
        "an old draft",
        "what stands in old.txt",
        "an old description",
        "for a new chat",
    ] {
        assert!(kept.contains(words), "{words}: {kept}");
    }
}

#[gpui::test]
fn it_is_asked_when_the_24_hours_are_over_and_then_every_ten_minutes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx, _heard) = restarts_in_folder_2(cx, dir.path());
    serves(&wb, cx, &waits(5000), &Says::Fails(ErrorCode::NotFound));
    let start = wb.read_with(cx, |t, _| t.live_ref().unwrap().now_ms());
    let mut asks = |now_ms, unix_ms| {
        let call = on_model(&wb, cx, |m| m.wiped_text_request(start + now_ms, unix_ms));
        call.is_some()
    };
    let day = 24 * 60 * 60 * 1000;
    assert!(!asks(day, 4999));
    assert!(asks(day, 5000));
    assert!(!asks(day + TEN_MINUTES - 1, 9000));
    assert!(asks(day + TEN_MINUTES, 9000));
    assert!(!asks(day + TEN_MINUTES, 9000));
}

#[gpui::test]
fn a_chat_that_came_back_unheard_and_was_deleted_since_keeps_its_text(cx: &mut TestAppContext) {
    let gone = Says::Fails(ErrorCode::NotFound);
    for list_first in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (wb, cx, _heard) = wiped_with_text(cx, dir.path());
        incoming(&wb, cx, Incoming::Closed("socket closed".into()));
        draw(cx);
        super::reconnect::back(&wb, cx, &[]);
        let nodes = Call::NodeList { project_id: 1 };
        if list_first {
            serves(&wb, cx, &none_waits(), &is_there(7));
        }
        answer(&wb, cx, &nodes, Ok(json!(both())));
        serves(&wb, cx, &none_waits(), &is_there(7));
        later(cx, 2000);
        tell(&wb, cx, Event::NodeDeleted { node_id: 20 });
        for _ in 0..2 {
            in_ten_minutes(&wb, cx, &none_waits(), &gone);
            all_is_kept(&wb, cx, dir.path());
        }
    }
}
