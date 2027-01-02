mod away;

use super::clear::{later, tell};
use super::slash_wipe::{
    BRANCH_LEFT, BUSY, Daemon, GET, above_the_box, answer, asked, branch, branch_3_leaves, breaks,
    cut, drawn, enter, family, heir, line_in, list, on_model, queued, reads, reconnects, reply,
    reply_is, stand, status, wipe, wiped_as,
};
use super::unsent::{Heard, finds, left, opens_with, select};
use super::*;
use crate::chat::slash::{SEND_FIRST, SuggestBody};
use crate::state::unsent::{Card, Made, Named, Of, Unsent, What};
use clerse_protocol::{Aside, AttachmentInput, AttachmentKind, ErrorCode, NodeStatus, RpcError};
use std::path::Path;

const COMMAND: &str = "/wipe-now";
const ALL_GONE: &str =
    "erased, no undo: cards, branches, the trash and copies elsewhere can still hold its words";
const SESSION_CAN_STAY: &str = "erased, but a session file with its words can still be on the disk";
const TRACES: &str = "erased, but traces of it can stay on the disk until Clerse has cleaned up";
const NO_WORDS: &str =
    "/wipe-now erases only the chat it is typed in: send it without words behind it";

type Told = (bool, bool, u32, u32);
const WHOLE: Told = (true, true, 1, 0);

fn erase(node_id: NodeId) -> Call {
    Call::ChatWipe {
        node_id,
        keep_window: true,
        now: true,
    }
}

fn erased_as(heir_id: NodeId, (log, words, trashed, left): Told) -> serde_json::Value {
    let mut says = wiped_as(3, heir_id);
    says["erased"] = json!({
        "log_emptied": log,
        "old_words_gone": words,
        "sessions_trashed": trashed,
        "sessions_left": left,
    });
    says
}

fn erased_but_stays(stays: &[(&str, bool)]) -> serde_json::Value {
    let mut says = erased_as(9, (true, true, 0, stays.len() as u32));
    let named = |&(why, tried_again)| json!({"why": why, "tried_again": tried_again});
    says["erased"]["stays"] = stays.iter().map(named).collect();
    says
}

fn chat_1_erased(daemon: &Daemon) -> (Daemon, Event) {
    let after = daemon.chat_1_wiped(9);
    let event = after.event(3, (1, 9), false);
    after.wiped.borrow_mut().clear();
    (after, event)
}

fn erases_chat_1(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &Daemon,
    told: Told,
) -> Daemon {
    erases_chat_1_and_hears(wb, cx, daemon, erased_as(9, told))
}

fn erases_chat_1_and_hears(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &Daemon,
    says: serde_json::Value,
) -> Daemon {
    enter(cx, COMMAND);
    assert_eq!(asked(wb, cx), [erase(1)]);
    let (after, event) = chat_1_erased(daemon);
    tell(wb, cx, event);
    after.answers(wb, cx);
    answer(wb, cx, &erase(1), Ok(says));
    after
}

fn another_window_erases_chat_1(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &Daemon,
) -> Daemon {
    let (after, event) = chat_1_erased(daemon);
    tell(wb, cx, event);
    after.answers(wb, cx);
    after
}

fn presses(wb: &Entity<Workbench>, cx: &mut VisualTestContext, key: &str) -> Vec<Call> {
    cx.simulate_keystrokes("escape");
    sent_all(wb, cx);
    cx.simulate_keystrokes(key);
    draw(cx);
    let mut calls = sent(wb, cx);
    calls.retain(|c| {
        !matches!(
            c,
            Call::ChatNodes { .. } | Call::CanvasGet { .. } | Call::CanvasSet { .. }
        )
    });
    calls
}

fn rows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    wb.read_with(cx, |t, _| match t.slash.view().map(|v| v.body) {
        Some(SuggestBody::Rows { rows, .. }) => (rows.iter())
            .map(|r| {
                let note = r.note.as_ref().map(ToString::to_string);
                (r.label.to_string(), note.unwrap_or_default())
            })
            .collect(),
        _ => vec![],
    })
}

fn at(node: NodeId, what: What) -> Unsent {
    Unsent {
        project: Some(Made { id: 1, at: 0 }),
        node: Some(Made { id: node, at: 0 }),
        what,
        wiped: None,
    }
}

fn draft(text: &str) -> What {
    What::Draft {
        message: text.into(),
        options: Default::default(),
        newest: None,
    }
}

fn nodes_of(all: &[Unsent]) -> Vec<NodeId> {
    all.iter().filter_map(|u| u.node.map(|n| n.id)).collect()
}

fn file(name: &str) -> AttachmentInput {
    AttachmentInput {
        kind: AttachmentKind::File,
        name: name.into(),
        media_type: None,
        data: format!("what stands in {name}"),
        upload: None,
    }
}

fn attaches(wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &str) {
    on_model(wb, cx, |m| m.attach(file(name)));
}

fn box_and_files(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (String, usize) {
    let files = on_model(wb, cx, |m| m.attachments.len());
    (box_text(wb, cx), files)
}

fn half_answers(wb: &Entity<Workbench>, cx: &mut VisualTestContext, words: &str) {
    let mut ask = permission("r1", 1);
    (ask.requested_at, ask.tool_use_id) = (Some(1), Some("tool".into()));
    tell(wb, cx, Event::ControlRequest(ask));
    land_rows(wb, cx);
    later(cx, crate::state::MODAL_GRACE_MS + 50);
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("r");
    cx.simulate_input(words);
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let field = t.perm_reply.as_ref().expect("the reason has its field");
        assert_eq!(&*field.input.read(cx).content, words);
    });
}

fn full_of_text(wb: &Entity<Workbench>, cx: &mut VisualTestContext, daemon: &mut Daemon) {
    let mut runs = reply(2, 1);
    runs.status = NodeStatus::Streaming;
    daemon.chats.get_mut(&1).unwrap()[1] = runs.clone();
    tell(wb, cx, Event::NodeUpdated { node: runs });
    enter(cx, "for the old chat");
    attaches(wb, cx, "notes.txt");
    half_answers(wb, cx, "half a reason");
    wb.read_with(cx, |t, _| {
        assert_eq!(t.queue.paragraphs(1), ["for the old chat"]);
    });
}

fn in_the_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext, keys: &str) {
    wb.update_in(cx, Workbench::focus_composer);
    draw(cx);
    cx.simulate_input(keys);
    cx.simulate_keystrokes("enter");
    draw(cx);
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

#[gpui::test]
fn an_erased_chat_whose_branch_leaves_the_canvas_says_both_over_an_older_error(
    cx: &mut TestAppContext,
) {
    for error_stands in [false, true] {
        let (wb, cx, daemon) = family(cx);
        super::plus::stand(&wb, cx, &[(1, 0)]);
        if error_stands {
            on_model(&wb, cx, |m| m.notice("It broke".into()));
        }
        enter(cx, COMMAND);
        assert_eq!(asked(&wb, cx), [erase(1)]);
        let (mut after, event) = chat_1_erased(&daemon);
        tell(&wb, cx, event);
        branch_3_leaves(&wb, cx, &mut after);
        after.answers(&wb, cx);
        answer(&wb, cx, &erase(1), Ok(erased_as(9, WHOLE)));
        let said = format!("chat {ALL_GONE}\n{BRANCH_LEFT}");
        assert_eq!(line_in(&wb, cx, 9), Some(said), "{error_stands}");
    }
}

#[gpui::test]
fn it_goes_out_once_for_the_window_of_the_box(cx: &mut TestAppContext) {
    for (at, head) in [(2, 1), (4, 3)] {
        let (wb, cx, _) = family(cx);
        select(&wb, cx, at);
        enter(cx, COMMAND);
        assert_eq!(asked(&wb, cx), [erase(head)]);
        assert_eq!(box_text(&wb, cx), "");
        later(cx, 2000);
        assert_eq!(asked(&wb, cx), []);
    }
}

#[gpui::test]
fn it_stands_behind_wipe_and_is_picked_there(cx: &mut TestAppContext) {
    let (wb, cx, _) = family(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/");
    draw(cx);
    let rows = rows(&wb, cx);
    let names: Vec<&str> = rows.iter().take(4).map(|r| r.0.as_str()).collect();
    assert_eq!(names, ["/clear", "/wipe", COMMAND, "/compact"]);
    assert_eq!(rows[2].1, "erases this chat at once, no undo");
    cx.simulate_keystrokes("down down enter");
    draw(cx);
    assert_eq!(asked(&wb, cx), [erase(1)]);
}

#[gpui::test]
fn wipe_in_full_or_in_part_never_erases_at_once(cx: &mut TestAppContext) {
    let erases = |c: &Call| matches!(c, Call::ChatWipe { now: true, .. });
    for typed in ["/w", "/wi", "/wipe", "/wipe ", "/now", "/no", "/n"] {
        let (wb, cx, _) = family(cx);
        enter(cx, typed);
        let calls = asked(&wb, cx);
        assert!(!calls.iter().any(erases), "{typed:?} sent {calls:?}");
        if typed.starts_with("/wi") {
            assert_eq!(calls, [wipe(1)], "{typed:?}");
        }
    }
    for part in ["/", "/w", "/wi"] {
        for downs in 1..4 {
            let (wb, cx, _) = family(cx);
            cx.simulate_keystrokes("enter");
            cx.simulate_input(part);
            for _ in 0..downs {
                cx.simulate_keystrokes("down");
            }
            cx.simulate_input(&"/wipe"[part.len()..]);
            cx.simulate_keystrokes("enter");
            draw(cx);
            assert_eq!(asked(&wb, cx), [wipe(1)], "{part:?}, {downs} times down");
        }
    }
}

#[gpui::test]
fn words_behind_it_go_nowhere(cx: &mut TestAppContext) {
    for typed in ["/wipe-now some words", "/wipe-now\nsome words"] {
        let (wb, cx, _) = family(cx);
        cx.simulate_keystrokes("enter");
        paste(cx, typed);
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(asked(&wb, cx), []);
        assert_eq!(above_the_box(&wb, cx).as_deref(), Some(NO_WORDS));
        assert_eq!(box_text(&wb, cx), typed);
    }
    let (wb, cx, _) = family(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/wipe-now some words");
    cx.simulate_keystrokes("home right right right right right right right right right");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(asked(&wb, cx), [], "the caret stands behind the name");
    assert_eq!(above_the_box(&wb, cx).as_deref(), Some(NO_WORDS));
    assert_eq!(box_text(&wb, cx), "/wipe-now some words");
}

#[gpui::test]
fn an_empty_chat_has_nothing_to_erase(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes = Call::NodeList { project_id: 1 };
    m.on_response(&nodes, Ok(json!([heir(9, false)])));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.update(|w, _| w.activate_window());
    draw(cx);
    enter(cx, COMMAND);
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(above_the_box(&wb, cx).as_deref(), Some(SEND_FIRST));
}

#[gpui::test]
fn the_empty_chat_stands_where_the_erased_one_stood(cx: &mut TestAppContext) {
    for event_first in [false, true] {
        let (wb, cx, daemon) = family(cx);
        let before = stand(&wb, cx, (1, 1));
        enter(cx, COMMAND);
        assert_eq!(asked(&wb, cx), [erase(1)]);
        let (after, event) = chat_1_erased(&daemon);
        let says = Ok(erased_as(9, WHOLE));
        if event_first {
            tell(&wb, cx, event);
            after.answers(&wb, cx);
            assert_eq!(stand(&wb, cx, (1, 1)), before, "nothing moves twice");
            answer(&wb, cx, &erase(1), says);
        } else {
            answer(&wb, cx, &erase(1), says);
            tell(&wb, cx, event);
            after.answers(&wb, cx);
        }
        for ms in [0, 2000] {
            later(cx, ms);
            assert_eq!(stand(&wb, cx, (9, 1)), before);
            assert_eq!(drawn(&wb, cx), [3, 9]);
            assert_eq!(line_in(&wb, cx, 9), Some(format!("chat {ALL_GONE}")));
        }
        cx.simulate_input("go on");
        assert_eq!(box_text(&wb, cx), "go on", "the caret is in its box");
        cx.simulate_keystrokes("ctrl-a delete");
        list(&wb, cx, &[]);
        assert_eq!(presses(&wb, cx, "u"), []);
        assert_eq!(status(&wb, cx), "nothing to undo");
        assert_eq!(presses(&wb, cx, "ctrl-r"), []);
    }
}

#[gpui::test]
fn steps_about_the_erased_chat_go_and_the_others_stay(cx: &mut TestAppContext) {
    for own in [true, false] {
        let (wb, cx, daemon) = family(cx);
        on_model(&wb, cx, |m| {
            let hide = |node_id, hidden| Call::ReplyUpdate {
                node_id,
                hidden: Some(hidden),
                display_text: None,
            };
            for node in [2, 4] {
                m.act(
                    "hide reply",
                    vec![hide(node, false)],
                    vec![hide(node, true)],
                );
            }
            for view_id in [1, 2] {
                let back = Call::ViewRestore { view_id };
                m.act(
                    "delete view",
                    vec![back],
                    vec![Call::ViewDelete { view_id }],
                );
            }
        });
        match own {
            true => erases_chat_1(&wb, cx, &daemon, WHOLE),
            false => another_window_erases_chat_1(&wb, cx, &daemon),
        };
        sent_all(&wb, cx);
        assert_eq!(presses(&wb, cx, "u"), [Call::ViewRestore { view_id: 2 }]);
        let shows = Call::ReplyUpdate {
            node_id: 4,
            hidden: Some(false),
            display_text: None,
        };
        assert_eq!(presses(&wb, cx, "u"), [shows]);
        assert_eq!(presses(&wb, cx, "u"), []);
        assert_eq!(status(&wb, cx), "nothing to undo");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gone {
    Answer,
    Event,
    List,
}

fn side_question(id: i64, node_id: Option<NodeId>, view_id: Option<i64>) -> Aside {
    Aside {
        id,
        project_id: 1,
        node_id,
        question: "why?".into(),
        account_id: 1,
        status: NodeStatus::Done,
        content: Default::default(),
        created_at: 0,
        branch_node_id: None,
        view_id,
    }
}

fn deletes(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    how: Gone,
    (back, call): (Call, Call),
) {
    on_model(wb, cx, |m| m.act("delete", vec![back], vec![call.clone()]));
    let event = match call {
        Call::ViewDelete { view_id } => Event::ViewDeleted { view_id },
        Call::AsideDelete { aside_id } => Event::AsideDeleted { aside_id },
        Call::NodeDelete { node_id } => Event::NodeDeleted { node_id },
        _ => panic!("{call:?}"),
    };
    match how {
        Gone::Answer if !matches!(call, Call::NodeDelete { .. }) => {
            answer(wb, cx, &call, Ok(json!(null)));
        }
        Gone::Answer | Gone::Event => tell(wb, cx, event),
        Gone::List => {
            let (nodes, views, asides) = on_model(wb, cx, |m| {
                let (nodes, views, asides) = (m.nodes.iter(), m.views.iter(), m.asides.iter());
                let gone = |id: i64| match call {
                    Call::NodeDelete { node_id } => [node_id, node_id + 1].contains(&id),
                    _ => false,
                };
                let card = |id| matches!(call, Call::ViewDelete { view_id } if view_id == id);
                let aside = |id| matches!(call, Call::AsideDelete { aside_id } if aside_id == id);
                (
                    json!(nodes.filter(|n| !gone(n.id)).collect::<Vec<_>>()),
                    json!(views.filter(|v| !card(v.id)).collect::<Vec<_>>()),
                    json!(asides.filter(|a| !aside(a.id)).collect::<Vec<_>>()),
                )
            });
            let project_id = 1;
            answer(wb, cx, &Call::NodeList { project_id }, Ok(nodes));
            answer(wb, cx, &Call::ViewList { project_id }, Ok(views));
            answer(wb, cx, &Call::AsideList { project_id }, Ok(asides));
        }
    }
}

fn view_steps(view_id: i64) -> (Call, Call) {
    (Call::ViewRestore { view_id }, Call::ViewDelete { view_id })
}

fn aside_steps(aside_id: i64) -> (Call, Call) {
    (
        Call::AsideRestore { aside_id },
        Call::AsideDelete { aside_id },
    )
}

fn deletes_of_each(wb: &Entity<Workbench>, cx: &mut VisualTestContext, how: Gone) {
    for (id, node, card) in [(5, Some(2), None), (6, Some(4), None), (9, None, Some(1))] {
        let aside = side_question(id, node, card);
        tell(wb, cx, Event::AsideUpdated { aside });
    }
    let item = serde_json::from_value(json!({"kind": "note", "title": "n", "text": "n"}));
    let view = a_view(3, item.unwrap());
    tell(wb, cx, Event::ViewUpdated { view });
    deletes(wb, cx, how, aside_steps(6));
    deletes(wb, cx, how, view_steps(2));
    let (back, delete) = view_steps(3);
    on_model(wb, cx, |m| m.act("new note", vec![delete], vec![back]));
    deletes(wb, cx, how, aside_steps(5));
    deletes(wb, cx, how, aside_steps(9));
    deletes(wb, cx, how, view_steps(1));
    sent_all(wb, cx);
}

fn makes_branch_7(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    for node in [branch(7, false), reply(8, 7)] {
        tell(wb, cx, Event::NodeCreated { node });
    }
}

fn deletes_a_branch(wb: &Entity<Workbench>, cx: &mut VisualTestContext, how: Gone) {
    makes_branch_7(wb, cx);
    let hide = |hidden| Call::ReplyUpdate {
        node_id: 8,
        hidden: Some(hidden),
        display_text: None,
    };
    on_model(wb, cx, |m| {
        m.act("hide reply", vec![hide(false)], vec![hide(true)])
    });
    let (node_id, back) = (7, Call::NodeRestore { node_id: 7 });
    deletes(wb, cx, how, (back, Call::NodeDelete { node_id }));
    sent_all(wb, cx);
}

fn only_the_other_chats_steps_are_left(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    case: &str,
) {
    assert_eq!(presses(wb, cx, "u"), [view_steps(2).0], "{case}");
    assert_eq!(presses(wb, cx, "u"), [aside_steps(6).0], "{case}");
    assert_eq!(presses(wb, cx, "u"), [], "{case}");
    assert_eq!(status(wb, cx), "nothing to undo", "{case}");
}

#[gpui::test]
fn steps_about_what_was_deleted_in_the_erased_chat_go_too(cx: &mut TestAppContext) {
    for how in [Gone::Answer, Gone::Event, Gone::List] {
        for own in [true, false] {
            let (wb, cx, daemon) = family(cx);
            deletes_of_each(&wb, cx, how);
            deletes_a_branch(&wb, cx, how);
            match own {
                true => erases_chat_1(&wb, cx, &daemon, WHOLE),
                false => another_window_erases_chat_1(&wb, cx, &daemon),
            };
            only_the_other_chats_steps_are_left(&wb, cx, &format!("{how:?}, own: {own}"));
        }
    }
}

fn leaves_for(wb: &Entity<Workbench>, cx: &mut VisualTestContext, project_id: i64) {
    let mut there = said(project_id * 10, None, Role::User, "elsewhere");
    there.project_id = project_id;
    opens_with(wb, cx, project_id, vec![there]);
}

const NODES: Call = Call::NodeList { project_id: 1 };

fn answers_lists(wb: &Entity<Workbench>, cx: &mut VisualTestContext, now: &Daemon) {
    loop {
        let mut lists = sent_all(wb, cx);
        lists.retain(|c| [NODES, Call::WipeList {}].contains(c));
        if lists.is_empty() {
            return;
        }
        for call in lists {
            match call {
                NODES => answer(wb, cx, &NODES, Ok(json!(now.nodes()))),
                _ => answer(wb, cx, &call, now.says(&call)),
            }
        }
    }
}

fn is_told_that_chat_1_is_erased(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    daemon: &Daemon,
) -> Daemon {
    let (after, event) = chat_1_erased(daemon);
    tell(wb, cx, event);
    let look = Call::ChatNodes { node_id: 1 };
    answer(wb, cx, &look, after.says(&look));
    sent_all(wb, cx);
    list(wb, cx, &[]);
    after
}

fn half_edits(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: NodeId) {
    let text = "half an edit".to_owned();
    finds(wb, cx, vec![at(node, What::Edit { reply: false, text })]);
    assert_eq!(edits(wb, cx), [node]);
}

fn deletes_a_half_edited_branch(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    makes_branch_7(wb, cx);
    half_edits(wb, cx, 7);
    tell(wb, cx, Event::NodeDeleted { node_id: 7 });
    assert_eq!(edits(wb, cx), [7]);
}

fn edits(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<NodeId> {
    let mut all = left(wb, cx);
    all.retain(|u| matches!(u.what, What::Edit { .. }));
    nodes_of(&all)
}

fn opens_canvas_1(wb: &Entity<Workbench>, cx: &mut VisualTestContext, now: &Daemon) {
    opens_with(wb, cx, 1, now.nodes());
    answer(wb, cx, &GET, now.says(&GET));
}

#[gpui::test]
fn steps_of_a_canvas_that_is_not_open_go_too(cx: &mut TestAppContext) {
    for opened_meanwhile in [None, Some(1), Some(3)] {
        let (wb, cx, daemon) = family(cx);
        deletes_of_each(&wb, cx, Gone::Event);
        deletes_a_branch(&wb, cx, Gone::Event);
        leaves_for(&wb, cx, 2);
        let after = is_told_that_chat_1_is_erased(&wb, cx, &daemon);
        match opened_meanwhile {
            Some(1) => opens_canvas_1(&wb, cx, &after),
            Some(other) => leaves_for(&wb, cx, other),
            None => {}
        }
        answers_lists(&wb, cx, &after);
        opens_canvas_1(&wb, cx, &after);
        only_the_other_chats_steps_are_left(&wb, cx, &format!("{opened_meanwhile:?}"));
    }
}

#[gpui::test]
fn an_edit_in_a_deleted_branch_of_a_closed_canvas_goes_too(cx: &mut TestAppContext) {
    for opened_meanwhile in [None, Some(1), Some(3)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("unsent");
        let (wb, cx, daemon) = family(cx);
        let _heard = Heard::keeping(&wb, cx, &root);
        deletes_a_half_edited_branch(&wb, cx);
        assert!(cx.simulate_close(), "it is on the disk");
        assert!(on_disk(&root).contains("half an edit"));
        leaves_for(&wb, cx, 2);
        let after = is_told_that_chat_1_is_erased(&wb, cx, &daemon);
        assert_eq!(edits(&wb, cx), [7], "nobody knows yet whether it is back");
        match opened_meanwhile {
            Some(1) => opens_canvas_1(&wb, cx, &after),
            Some(other) => leaves_for(&wb, cx, other),
            None => {}
        }
        answers_lists(&wb, cx, &after);
        assert!(edits(&wb, cx).is_empty(), "{opened_meanwhile:?}");
        assert!(!on_disk(&root).contains("half an edit"));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fails {
    Nodes,
    Wipes,
    ConnectionBeforeNodes,
    ConnectionBeforeWipes,
}

#[gpui::test]
fn deleted_text_waits_for_both_lists_of_a_closed_canvas(cx: &mut TestAppContext) {
    for fails in [
        Fails::Nodes,
        Fails::Wipes,
        Fails::ConnectionBeforeNodes,
        Fails::ConnectionBeforeWipes,
    ] {
        let (wb, cx, daemon) = family(cx);
        deletes_a_half_edited_branch(&wb, cx);
        leaves_for(&wb, cx, 2);
        let after = is_told_that_chat_1_is_erased(&wb, cx, &daemon);
        let busy = || Err(RpcError::new(ErrorCode::Internal, "the database is busy"));
        if fails == Fails::Nodes {
            answer(&wb, cx, &NODES, busy());
            answer(&wb, cx, &NODES, busy());
            list(&wb, cx, &[]);
        }
        if [Fails::Wipes, Fails::ConnectionBeforeWipes].contains(&fails) {
            answer(&wb, cx, &NODES, Ok(json!(after.nodes())));
        }
        if fails == Fails::Wipes {
            answer(&wb, cx, &Call::WipeList {}, busy());
        }
        if [Fails::ConnectionBeforeNodes, Fails::ConnectionBeforeWipes].contains(&fails) {
            incoming(&wb, cx, Incoming::Closed("socket closed".into()));
            assert_eq!(edits(&wb, cx), [7], "{fails:?}");
            super::reconnect::back(&wb, cx, &[]);
            list(&wb, cx, &[]);
        }
        assert_eq!(edits(&wb, cx), [7], "{fails:?}");
        sent_all(&wb, cx);
        opens_canvas_1(&wb, cx, &after);
        answers_lists(&wb, cx, &after);
        assert!(edits(&wb, cx).is_empty(), "{fails:?}");
        assert_eq!(presses(&wb, cx, "u"), [], "{fails:?}");
    }
}

#[gpui::test]
fn a_branch_that_came_back_while_its_canvas_was_closed_keeps_all(cx: &mut TestAppContext) {
    for wiped in [false, true] {
        let (wb, cx, daemon) = family(cx);
        let shows = Call::ReplyUpdate {
            node_id: 4,
            hidden: Some(false),
            display_text: None,
        };
        let hides = Call::ReplyUpdate {
            node_id: 4,
            hidden: Some(true),
            display_text: None,
        };
        on_model(&wb, cx, |m| {
            m.act("hide reply", vec![shows.clone()], vec![hides])
        });
        half_edits(&wb, cx, 3);
        if wiped {
            let without = daemon.branch_wiped(3, 30);
            tell(&wb, cx, without.event(2, (3, 30), false));
            without.answers(&wb, cx);
        } else {
            tell(&wb, cx, Event::NodeDeleted { node_id: 3 });
        }
        leaves_for(&wb, cx, 2);
        if wiped {
            tell(&wb, cx, daemon.event(2, (3, 30), true));
        }
        let after = is_told_that_chat_1_is_erased(&wb, cx, &daemon);
        leaves_for(&wb, cx, 3);
        list(&wb, cx, &[]);
        assert_eq!(edits(&wb, cx), [3], "only canvas 3 was read");
        answers_lists(&wb, cx, &after);
        assert_eq!(edits(&wb, cx), [3], "wiped: {wiped}");
        opens_canvas_1(&wb, cx, &after);
        answers_lists(&wb, cx, &after);
        assert_eq!(edits(&wb, cx), [3], "wiped: {wiped}");
        assert_eq!(presses(&wb, cx, "u"), [shows], "wiped: {wiped}");
    }
}

#[gpui::test]
fn a_branch_with_a_wipe_that_was_not_heard_yet_keeps_its_text(cx: &mut TestAppContext) {
    for undone_between_the_lists in [false, true] {
        let (wb, cx, daemon) = family(cx);
        half_edits(&wb, cx, 3);
        leaves_for(&wb, cx, 2);
        let mut after = is_told_that_chat_1_is_erased(&wb, cx, &daemon);
        let stands = after.chats.remove(&3);
        let wipe = after.event(2, (3, 30), false);
        answer(&wb, cx, &NODES, Ok(json!(after.nodes())));
        tell(&wb, cx, wipe);
        if undone_between_the_lists {
            after.chats.extend(stands.map(|nodes| (3, nodes)));
            tell(&wb, cx, after.event(2, (3, 30), true));
        }
        let waiting = after.wiped.borrow().clone();
        list(&wb, cx, &waiting);
        assert_eq!(edits(&wb, cx), [3], "{undone_between_the_lists}");
    }
}

#[gpui::test]
fn a_branch_deleted_after_the_list_was_read_keeps_its_text(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    deletes_a_half_edited_branch(&wb, cx);
    leaves_for(&wb, cx, 2);
    let mut after = is_told_that_chat_1_is_erased(&wb, cx, &daemon);
    after.chats.insert(7, vec![cut(7, 9, false), reply(8, 7)]);
    opens_canvas_1(&wb, cx, &after);
    assert_eq!(edits(&wb, cx), [7]);
    tell(&wb, cx, Event::NodeDeleted { node_id: 7 });
    list(&wb, cx, &[]);
    assert_eq!(edits(&wb, cx), [7], "the chat it is now can be restored");
}

#[gpui::test]
fn a_branch_deleted_between_two_lists_keeps_its_text(cx: &mut TestAppContext) {
    for connection_breaks in [false, true] {
        let (wb, cx, daemon) = family(cx);
        deletes_a_half_edited_branch(&wb, cx);
        let (restores, deletes) = (
            Call::NodeRestore { node_id: 7 },
            Call::NodeDelete { node_id: 7 },
        );
        on_model(&wb, cx, |m| {
            m.act(
                "delete branch",
                vec![restores.clone()],
                vec![deletes.clone()],
            )
        });
        answer(&wb, cx, &deletes, Ok(json!(null)));
        leaves_for(&wb, cx, 2);
        let mut after = is_told_that_chat_1_is_erased(&wb, cx, &daemon);
        after.chats.insert(7, vec![cut(7, 9, false), reply(8, 7)]);
        answer(&wb, cx, &NODES, Ok(json!(after.nodes())));
        if connection_breaks {
            incoming(&wb, cx, Incoming::Closed("socket closed".into()));
            super::reconnect::back(&wb, cx, &[]);
        }
        after.chats.remove(&7);
        opens_canvas_1(&wb, cx, &after);
        answers_lists(&wb, cx, &after);
        assert_eq!(edits(&wb, cx), [7], "breaks: {connection_breaks}");
        let undone = presses(&wb, cx, "u");
        assert_eq!(
            undone,
            [restores],
            "breaks: {connection_breaks}, {}",
            status(&wb, cx)
        );
    }
}

#[gpui::test]
fn a_branch_deleted_after_the_undo_of_its_wipe_keeps_its_text(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    half_edits(&wb, cx, 3);
    leaves_for(&wb, cx, 2);
    let mut after = is_told_that_chat_1_is_erased(&wb, cx, &daemon);
    after.chats.remove(&3);
    let wipe = after.event(2, (3, 30), false);
    answer(&wb, cx, &NODES, Ok(json!(after.nodes())));
    tell(&wb, cx, wipe);
    tell(&wb, cx, after.event(2, (3, 30), true));
    opens_canvas_1(&wb, cx, &after);
    answers_lists(&wb, cx, &after);
    assert_eq!(edits(&wb, cx), [3], "deleted before the second list");
}

#[gpui::test]
fn deleted_text_that_stays_on_the_disk_is_told_too(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let (wb, cx, daemon) = family(cx);
    let _heard = Heard::keeping(&wb, cx, &root);
    deletes_a_half_edited_branch(&wb, cx);
    select(&wb, cx, 2);
    in_the_box(&wb, cx, COMMAND);
    assert_eq!(asked(&wb, cx), [erase(1)]);
    cx.simulate_input("typed since");
    leaves_for(&wb, cx, 2);
    let (after, event) = chat_1_erased(&daemon);
    tell(&wb, cx, event);
    sent_all(&wb, cx);
    answer(&wb, cx, &erase(1), Ok(erased_as(9, WHOLE)));
    assert_eq!(status(&wb, cx), format!("chat {ALL_GONE}"));
    assert!(cx.simulate_close());
    let dirs = std::fs::read_dir(&root).unwrap().flatten();
    let dirs: Vec<_> = dirs.map(|d| d.path()).filter(|p| p.is_dir()).collect();
    let may = |mode| {
        for dir in &dirs {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    may(0o500);
    answers_lists(&wb, cx, &after);
    let line = status(&wb, cx);
    may(0o700);
    let said = "chat erased, but what was typed in it is still on the disk: ";
    assert!(line.starts_with(said) && line.contains("denied"), "{line}");
    opens_canvas_1(&wb, cx, &after);
    select(&wb, cx, 9);
    assert_eq!(box_text(&wb, cx), "typed since");
    assert!(edits(&wb, cx).is_empty());
}

fn without_branch_3(daemon: &Daemon) -> Daemon {
    let mut next = daemon.clone();
    for nodes in next.chats.values_mut() {
        nodes.retain(|n| ![3, 4, 13, 14].contains(&n.id));
    }
    next.chats.retain(|_, nodes| !nodes.is_empty());
    next
}

#[gpui::test]
fn text_of_a_branch_wiped_before_waits_for_its_own_undo(cx: &mut TestAppContext) {
    for (retried, connection_lost, wipes_read_first) in [
        (true, false, true),
        (true, false, false),
        (true, true, true),
        (false, false, false),
        (false, true, false),
    ] {
        let case = format!("{retried}, {connection_lost}, {wipes_read_first}");
        let (wb, cx, mut daemon) = family(cx);
        let mut again = branch(13, false);
        again.content.resend_of = Some(3);
        let of_branch = [again, reply(14, 13)];
        for node in of_branch.iter().filter(|_| retried) {
            tell(&wb, cx, Event::NodeCreated { node: node.clone() });
            daemon.chats.get_mut(&1).unwrap().push(node.clone());
        }
        let edited = if retried { 13 } else { 3 };
        let text = "half an edit".to_owned();
        let edit = at(edited, What::Edit { reply: false, text });
        finds(&wb, cx, vec![edit]);
        let is_kept = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
            let all = left(wb, cx);
            let edits = all.iter().filter(|u| matches!(u.what, What::Edit { .. }));
            nodes_of(&edits.cloned().collect::<Vec<_>>()) == [edited]
        };
        assert!(is_kept(&wb, cx), "{case}");

        let now = without_branch_3(&daemon);
        let wipes = [super::slash_wipe::waiting(2, 3, 30)];
        if connection_lost {
            incoming(&wb, cx, Incoming::Closed("socket closed".into()));
            reconnects(&wb, cx, &now);
        } else {
            let mut there = said(20, None, Role::User, "elsewhere");
            there.project_id = 2;
            opens_with(&wb, cx, 2, vec![there]);
            opens_with(&wb, cx, 1, now.nodes());
            answer(&wb, cx, &GET, now.says(&GET));
        }
        if wipes_read_first {
            list(&wb, cx, &wipes);
        }
        select(&wb, cx, 2);
        sent_all(&wb, cx);
        in_the_box(&wb, cx, COMMAND);
        assert_eq!(asked(&wb, cx), [erase(1)], "{case}");
        if !wipes_read_first {
            list(&wb, cx, &wipes);
        }
        let after = without_branch_3(&now.chat_1_wiped(9));
        let event = after.event(3, (1, 9), false);
        after.wiped.replace(wipes.to_vec());
        tell(&wb, cx, event);
        after.answers(&wb, cx);
        answer(&wb, cx, &erase(1), Ok(erased_as(9, WHOLE)));
        assert_eq!(status(&wb, cx), format!("chat {ALL_GONE}"), "{case}");
        assert!(is_kept(&wb, cx), "{case}: {:?}", left(&wb, cx));
    }
}

#[gpui::test]
fn text_of_a_branch_that_came_back_on_a_closed_canvas_stays(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let text = "half an edit".to_owned();
    let edit = at(3, What::Edit { reply: false, text });
    finds(&wb, cx, vec![edit.clone()]);
    assert_eq!(left(&wb, cx), std::slice::from_ref(&edit));
    tell(&wb, cx, Event::NodeDeleted { node_id: 3 });
    draw(cx);
    let mut there = said(20, None, Role::User, "elsewhere");
    there.project_id = 2;
    opens_with(&wb, cx, 2, vec![there]);
    for node in [branch(3, false), reply(4, 3)] {
        tell(&wb, cx, Event::NodeCreated { node });
    }
    let (after, event) = chat_1_erased(&daemon);
    tell(&wb, cx, event);
    let look = Call::ChatNodes { node_id: 1 };
    answer(&wb, cx, &look, after.says(&look));
    list(&wb, cx, &[]);
    assert_eq!(left(&wb, cx), [edit]);
}

#[gpui::test]
fn a_note_that_was_taken_back_does_not_come_again(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    let (back, delete) = view_steps(1);
    on_model(&wb, cx, |m| {
        m.act("new note", vec![delete.clone()], vec![back])
    });
    assert_eq!(presses(&wb, cx, "u"), std::slice::from_ref(&delete));
    answer(&wb, cx, &delete, Ok(json!(null)));
    select(&wb, cx, 2);
    erases_chat_1(&wb, cx, &daemon, WHOLE);
    assert_eq!(presses(&wb, cx, "ctrl-r"), []);
}

#[gpui::test]
fn a_wipe_whose_window_was_erased_after_it_has_no_undo(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    enter(cx, "/wipe");
    answer(&wb, cx, &wipe(1), Ok(wiped_as(2, 8)));
    let mut first = daemon.chat_1_wiped(8);
    tell(&wb, cx, first.event(2, (1, 8), false));
    first.answers(&wb, cx);
    let used = [
        said(8, None, Role::User, "again"),
        said(18, Some(8), Role::Assistant, "ok"),
    ];
    for node in &used {
        tell(&wb, cx, Event::NodeUpdated { node: node.clone() });
    }
    first.chats.insert(8, used.to_vec());
    select(&wb, cx, 18);
    sent_all(&wb, cx);
    enter(cx, COMMAND);
    assert_eq!(asked(&wb, cx), [erase(8)]);
    let mut after = first.clone();
    after.chats.remove(&8);
    after.chats.insert(9, vec![heir(9, false)]);
    after.layout.swap(8, 9);
    let event = after.event(3, (8, 9), false);
    after.wiped.borrow_mut().retain(|w| w.wipe_id != 3);
    tell(&wb, cx, event);
    after.answers(&wb, cx);
    answer(&wb, cx, &erase(8), Ok(erased_as(9, WHOLE)));
    let still = after.wiped.borrow().clone();
    list(&wb, cx, &still);
    sent_all(&wb, cx);
    assert_eq!(presses(&wb, cx, "u"), []);
    assert_eq!(status(&wb, cx), "nothing to undo");
}

#[gpui::test]
fn nothing_the_app_kept_of_it_is_left(cx: &mut TestAppContext) {
    for own in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("unsent");
        let (wb, first, mut daemon) = family(cx);
        let mut heard = Heard::keeping(&wb, first, &root);
        select(&wb, first, 4);
        first.simulate_keystrokes("enter");
        first.simulate_input("of the branch");
        select(&wb, first, 2);
        full_of_text(&wb, first, &mut daemon);
        wb.update(first, |t, cx| t.keep_now(cx));
        assert!(first.simulate_close());
        let words = [
            "for the old chat",
            "half a reason",
            "what stands in notes.txt",
        ];
        for text in words {
            assert!(on_disk(&root).contains(text), "{text}");
        }

        if own {
            in_the_box(&wb, first, COMMAND);
            assert_eq!(asked(&wb, first), [erase(1)]);
        }
        another_window_erases_chat_1(&wb, first, &daemon);
        if own {
            answer(&wb, first, &erase(1), Ok(erased_as(9, WHOLE)));
        }
        let disk = on_disk(&root);
        for text in words {
            assert!(!disk.contains(text), "{text} in {disk}");
        }
        assert!(disk.contains("of the branch"), "{disk}");
        heard.pass_on(first);
        draw(first);
        assert_eq!(box_and_files(&wb, first), (String::new(), 0));
        wb.read_with(first, |t, _| {
            assert_eq!(t.queue.all().count(), 0);
            assert!(t.perm_reply.is_none());
        });
        assert_eq!(nodes_of(&left(&wb, first)), [3]);
        assert!(first.simulate_close());
        drop(wb);
        first.update(|w, _| w.remove_window());
        first.run_until_parked();

        let (wb, next, _) = family(cx);
        let mut heard = Heard::keeping(&wb, next, &root);
        select(&wb, next, 4);
        assert!(next.simulate_close(), "it has read what is on the disk");
        heard.pass_on(next);
        draw(next);
        assert_eq!(box_text(&wb, next), "of the branch");
        assert_eq!(nodes_of(&left(&wb, next)), [3]);
    }
}

#[gpui::test]
fn the_line_names_what_is_left_over(cx: &mut TestAppContext) {
    for (told, says) in [
        (WHOLE, ALL_GONE),
        ((true, true, 0, 0), ALL_GONE),
        ((true, true, 0, 1), SESSION_CAN_STAY),
        ((false, false, 0, 1), SESSION_CAN_STAY),
        ((false, true, 1, 0), TRACES),
        ((true, false, 1, 0), TRACES),
    ] {
        let (wb, cx, daemon) = family(cx);
        erases_chat_1(&wb, cx, &daemon, told);
        assert_eq!(status(&wb, cx), format!("chat {says}"), "{told:?}");
        later(cx, 2000);
        assert_eq!(line_in(&wb, cx, 9), Some(format!("chat {says}")));

        let (wb, cx, daemon) = family(cx);
        select(&wb, cx, 4);
        enter(cx, COMMAND);
        let after = daemon.branch_wiped(3, 9);
        let event = after.event(3, (3, 9), false);
        after.wiped.borrow_mut().clear();
        tell(&wb, cx, event);
        after.answers(&wb, cx);
        answer(&wb, cx, &erase(3), Ok(erased_as(9, told)));
        assert_eq!(status(&wb, cx), format!("branch {says}"), "{told:?}");
        assert_eq!(drawn(&wb, cx), [1, 9]);
    }
}

#[gpui::test]
fn the_line_says_why_a_session_file_stays_and_whether_it_is_tried_again(cx: &mut TestAppContext) {
    const NEEDED: &str =
        "erased, but its session file stays: another chat or branch still needs it";
    const OTHER_DISK: &str = "erased, but its session file stays: the trash is on another disk";
    const IN_USE: &str = "erased, but its session file stays: it is still in use";
    let again = |line: &str| format!("{line}; Clerse tries again every hour");
    let cases: [(&[(&str, bool)], String); 12] = [
        (&[("needed", false)], NEEDED.into()),
        (&[("needed", true)], again(NEEDED)),
        (&[("trash_on_other_disk", false)], OTHER_DISK.into()),
        (&[("in_use", true)], again(IN_USE)),
        (&[("in_use", false)], IN_USE.into()),
        (&[("other", false)], SESSION_CAN_STAY.into()),
        (&[("other", true)], again(SESSION_CAN_STAY)),
        (&[("of_a_newer_daemon", false)], SESSION_CAN_STAY.into()),
        (&[("in_use", true), ("needed", false)], NEEDED.into()),
        (
            &[("needed", true), ("other", false)],
            SESSION_CAN_STAY.into(),
        ),
        (&[("in_use", true), ("needed", true)], again(NEEDED)),
        (
            &[("trash_on_other_disk", false), ("needed", false)],
            NEEDED.into(),
        ),
    ];
    for (stays, says) in cases {
        let (wb, cx, daemon) = family(cx);
        erases_chat_1_and_hears(&wb, cx, &daemon, erased_but_stays(stays));
        assert_eq!(status(&wb, cx), format!("chat {says}"), "{stays:?}");
        assert_eq!(line_in(&wb, cx, 9), Some(format!("chat {says}")));
    }
}

#[gpui::test]
fn the_line_names_the_copy_of_another_cli_and_no_hourly_try(cx: &mut TestAppContext) {
    for (account, driver, who) in [
        (2, clerse_protocol::Driver::Codex, "Codex"),
        (3, clerse_protocol::Driver::Antigravity, "Antigravity"),
    ] {
        let in_use = "erased, but its session file stays: it is still in use; Clerse tries again \
                      every hour";
        let theirs = ("other_cli", false);
        for (stays, left_over, says) in [
            (&[theirs][..], 1, ALL_GONE),
            (&[theirs], 2, SESSION_CAN_STAY),
            (&[theirs, ("in_use", true)], 2, in_use),
        ] {
            let (wb, cx, daemon) = family(cx);
            on_model(&wb, cx, |m| {
                m.accounts.retain(|a| a.id == 1);
                let mut other = m.accounts[0].clone();
                (other.id, other.driver) = (account, driver);
                m.accounts.push(other);
                let ran = m.nodes.iter_mut().find(|n| n.id == 2).unwrap();
                ran.account_id = account;
                ran.claude_session_id = Some("theirs".into());
                let mut more = said(12, Some(1), Role::Assistant, "of Claude");
                more.claude_session_id = Some("ours".into());
                m.apply(Event::NodeCreated { node: more });
            });
            let mut told = erased_but_stays(stays);
            told["erased"]["sessions_left"] = json!(left_over);
            erases_chat_1_and_hears(&wb, cx, &daemon, told);
            let line = format!("chat {says}. {who} keeps its own copy");
            assert_eq!(status(&wb, cx), line, "{stays:?}, {left_over} left");
        }
    }
}

#[gpui::test]
fn text_that_stays_on_the_disk_is_told_with_the_reason(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let (wb, cx, daemon) = family(cx);
    let mut heard = Heard::keeping(&wb, cx, &root);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half typed");
    assert!(cx.simulate_close(), "it is on the disk");
    let own = std::fs::read_dir(&root).unwrap().flatten();
    let own = own.map(|d| d.path()).find(|p| p.is_dir()).unwrap();
    let may = |mode| {
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    may(0o500);
    another_window_erases_chat_1(&wb, cx, &daemon);
    let line = status(&wb, cx);
    heard.pass_on(cx);
    let after = status(&wb, cx);
    may(0o700);
    let first = format!("chat {TRACES}");
    assert_eq!((line.as_str(), after.as_str()), (&*first, &*first));

    let (wb, cx, daemon) = family(cx);
    let mut heard = Heard::keeping(&wb, cx, &root);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half typed");
    select(&wb, cx, 4);
    cx.simulate_input("of the branch");
    assert!(cx.simulate_close());
    let dirs = std::fs::read_dir(&root).unwrap().flatten();
    let dirs: Vec<_> = dirs.map(|d| d.path()).filter(|p| p.is_dir()).collect();
    let may = |mode| {
        for dir in &dirs {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    select(&wb, cx, 2);
    cx.simulate_keystrokes("ctrl-a delete");
    attaches(&wb, cx, "notes.txt");
    assert!(cx.simulate_close());
    may(0o500);
    erases_chat_1(&wb, cx, &daemon, WHOLE);
    let line = status(&wb, cx);
    heard.pass_on(cx);
    let after = status(&wb, cx);
    may(0o700);
    let said = "chat erased, but what was typed in it is still on the disk: ";
    assert!(line.starts_with(said) && line.contains("denied"), "{line}");
    assert_eq!(after, line, "no other line takes its place");
    assert!(cx.simulate_close());
    heard.pass_on(cx);
    draw(cx);
    assert_eq!(
        status(&wb, cx),
        format!("chat {ALL_GONE}"),
        "now it is gone"
    );
}

#[gpui::test]
fn a_refusal_changes_nothing(cx: &mut TestAppContext) {
    let (wb, cx, mut daemon) = family(cx);
    full_of_text(&wb, cx, &mut daemon);
    let before = stand(&wb, cx, (1, 1));
    let kept = left(&wb, cx);
    in_the_box(&wb, cx, COMMAND);
    assert_eq!(asked(&wb, cx), [erase(1)]);
    assert_eq!(
        left(&wb, cx),
        kept,
        "nothing goes before the daemon said yes"
    );
    let busy = RpcError::new(ErrorCode::Busy, BUSY);
    answer(&wb, cx, &erase(1), Err(busy));
    assert_eq!(above_the_box(&wb, cx).as_deref(), Some(BUSY));
    assert_eq!(box_and_files(&wb, cx), (COMMAND.into(), 1));
    assert_eq!(stand(&wb, cx, (1, 1)), before);
    cx.simulate_keystrokes("ctrl-a delete");
    assert_eq!(left(&wb, cx), kept);
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn a_refusal_that_comes_after_the_end_of_the_reply_is_over(cx: &mut TestAppContext) {
    for ends_before in [false, true] {
        let (wb, cx, _) = family(cx);
        tell(&wb, cx, reply_is(2, NodeStatus::Streaming));
        enter(cx, COMMAND);
        assert_eq!(asked(&wb, cx), [erase(1)]);
        let busy = Err(RpcError::new(ErrorCode::Busy, BUSY));
        let ends = reply_is(2, NodeStatus::Done);
        if ends_before {
            tell(&wb, cx, ends);
            answer(&wb, cx, &erase(1), busy);
        } else {
            answer(&wb, cx, &erase(1), busy);
            assert_eq!(above_the_box(&wb, cx).as_deref(), Some(BUSY));
            tell(&wb, cx, ends);
        }
        assert_eq!(above_the_box(&wb, cx), None, "ends before: {ends_before}");
        assert_eq!(box_text(&wb, cx), COMMAND);
        assert_eq!(asked(&wb, cx), []);
    }
}

#[gpui::test]
fn a_call_that_was_lost_is_not_sent_again(cx: &mut TestAppContext) {
    let not_done = "connection lost — not done: erase a chat";
    for done in [true, false] {
        for heard_the_event in [false, true] {
            if heard_the_event && !done {
                continue;
            }
            let (wb, cx, mut daemon) = family(cx);
            full_of_text(&wb, cx, &mut daemon);
            let kept = left(&wb, cx).len();
            in_the_box(&wb, cx, COMMAND);
            assert_eq!(asked(&wb, cx), [erase(1)]);
            cx.simulate_input("typed since");
            let (after, event) = chat_1_erased(&daemon);
            if heard_the_event {
                tell(&wb, cx, event);
                after.answers(&wb, cx);
            }
            breaks(&wb, cx, &erase(1));
            assert_eq!(left(&wb, cx).len(), kept, "all is there");
            sent_all(&wb, cx);
            let now = if done { &after } else { &daemon };
            let again = on_model(&wb, cx, Model::on_connected);
            assert!(!again.contains(&erase(1)), "{again:?}");
            on_model(&wb, cx, |m| m.on_closed("again"));
            reconnects(&wb, cx, now);
            now.answers(&wb, cx);
            let look = Call::ChatNodes { node_id: 1 };
            answer(&wb, cx, &look, now.says(&look));
            list(&wb, cx, &[]);
            later(cx, 2000);
            let calls = asked(&wb, cx);
            assert_eq!(calls, [], "done: {done}");
            if !done {
                assert_eq!(status(&wb, cx), not_done);
                select(&wb, cx, 2);
                assert_eq!(
                    box_and_files(&wb, cx),
                    ("half a reason\n\ntyped since".into(), 1)
                );
                continue;
            }
            assert_eq!(status(&wb, cx), format!("chat {TRACES}"));
            assert_eq!(
                nodes_of(&left(&wb, cx)).iter().filter(|n| **n < 3).count(),
                0
            );
            select(&wb, cx, 9);
            assert_eq!(box_and_files(&wb, cx), ("typed since".into(), 0));
        }
    }
}

#[gpui::test]
fn a_daemon_that_cannot_tell_is_no_yes(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    attaches(&wb, cx, "notes.txt");
    enter(cx, COMMAND);
    assert_eq!(asked(&wb, cx), [erase(1)]);
    breaks(&wb, cx, &erase(1));
    reconnects(&wb, cx, &daemon);
    let look = Call::ChatNodes { node_id: 1 };
    let failed = RpcError::new(ErrorCode::Internal, "the database is busy");
    answer(&wb, cx, &look, Err(failed));
    let line = status(&wb, cx);
    assert!(line.contains("cannot be told"), "{line}");
    select(&wb, cx, 2);
    assert_eq!(box_and_files(&wb, cx).1, 1);
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn what_is_typed_after_enter_is_for_the_new_chat(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("before the walk");
    cx.simulate_keystrokes("up");
    assert_eq!(box_text(&wb, cx), "text 5");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(COMMAND);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(asked(&wb, cx), [erase(1)]);
    cx.simulate_input("typed since");
    let (after, event) = chat_1_erased(&daemon);
    tell(&wb, cx, event);
    after.answers(&wb, cx);
    answer(&wb, cx, &erase(1), Ok(erased_as(9, WHOLE)));
    assert_eq!(box_text(&wb, cx), "typed since");
    assert!(matches!(&left(&wb, cx)[..], [Unsent { node: Some(n), .. }] if n.id == 9));
    cx.simulate_keystrokes("up");
    assert_eq!(
        box_text(&wb, cx),
        "typed since",
        "no old message is recalled"
    );
}

#[gpui::test]
fn what_is_typed_after_a_walk_to_the_oldest_message_stays(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    cx.simulate_keystrokes("enter");
    for _ in 0..3 {
        if box_text(&wb, cx) != "text 1" {
            cx.simulate_keystrokes("up");
        }
    }
    assert_eq!(box_text(&wb, cx), "text 1");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(COMMAND);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(asked(&wb, cx), [erase(1)]);
    cx.simulate_input("typed since");
    let (after, event) = chat_1_erased(&daemon);
    tell(&wb, cx, event);
    after.answers(&wb, cx);
    answer(&wb, cx, &erase(1), Ok(erased_as(9, WHOLE)));
    assert_eq!(box_text(&wb, cx), "typed since");
}

#[gpui::test]
fn a_plain_wipe_of_another_window_keeps_the_text(cx: &mut TestAppContext) {
    for undone_at in 0..3 {
        let (wb, cx, daemon) = family(cx);
        queued(&wb, cx);
        assert_eq!(nodes_of(&left(&wb, cx)), [1]);
        let after = daemon.chat_1_wiped(9);
        tell(&wb, cx, after.event(3, (1, 9), false));
        let back = daemon.event(3, (1, 9), true);
        after.wiped.borrow_mut().clear();
        after
            .wiped
            .borrow_mut()
            .push(super::slash_wipe::waiting(3, 1, 9));
        match undone_at {
            0 => tell(&wb, cx, back),
            1 => {
                let look = Call::ChatNodes { node_id: 1 };
                let gone = RpcError::new(ErrorCode::NotFound, "no such chat");
                for call in reads(&wb, cx) {
                    let says = after.says(&call);
                    match call == look {
                        true => answer(&wb, cx, &look, Err(gone.clone())),
                        false => answer(&wb, cx, &call, says),
                    }
                }
                tell(&wb, cx, back);
                list(&wb, cx, &[]);
            }
            _ => {
                after.answers(&wb, cx);
                assert_eq!(drawn(&wb, cx), [3, 9]);
                assert_eq!(status(&wb, cx), "chat wiped: gone for good in 24 hours");
                assert_eq!(nodes_of(&left(&wb, cx)), [1], "it can come back");
                assert_eq!(presses(&wb, cx, "u"), []);
                tell(&wb, cx, back);
            }
        }
        daemon.answers(&wb, cx);
        later(cx, 2000);
        assert_eq!(drawn(&wb, cx), [1, 3], "{undone_at}");
        select(&wb, cx, 2);
        assert_eq!(nodes_of(&left(&wb, cx)), [1], "{undone_at}");
        assert_eq!(asked(&wb, cx), []);
    }
}

#[gpui::test]
fn another_window_forgets_it_too(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half typed");
    attaches(&wb, cx, "notes.txt");
    another_window_erases_chat_1(&wb, cx, &daemon);
    assert_eq!(drawn(&wb, cx), [3, 9]);
    assert_eq!(status(&wb, cx), format!("chat {TRACES}"));
    assert_eq!(box_and_files(&wb, cx), (String::new(), 0));
    assert_eq!(left(&wb, cx), []);
    cx.simulate_keystrokes("up");
    assert_eq!(box_text(&wb, cx), "", "no old message is recalled");
}

#[gpui::test]
fn a_name_half_typed_in_its_field_goes_too(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    cx.simulate_keystrokes("e");
    cx.simulate_input("half a name");
    assert_eq!(left(&wb, cx).len(), 1);
    another_window_erases_chat_1(&wb, cx, &daemon);
    assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
    assert_eq!(left(&wb, cx), []);
}

#[gpui::test]
fn another_canvas_opened_before_it_is_known_forgets_it_too(cx: &mut TestAppContext) {
    for before_the_event in [true, false] {
        let (wb, cx, daemon) = family(cx);
        cx.simulate_keystrokes("enter");
        cx.simulate_input("half typed");
        attaches(&wb, cx, "notes.txt");
        let (after, event) = chat_1_erased(&daemon);
        let mut there = said(20, None, Role::User, "elsewhere");
        there.project_id = 2;
        if before_the_event {
            opens_with(&wb, cx, 2, vec![there]);
            tell(&wb, cx, event);
        } else {
            tell(&wb, cx, event);
            opens_with(&wb, cx, 2, vec![there]);
        }
        let look = Call::ChatNodes { node_id: 1 };
        assert!(sent_all(&wb, cx).contains(&look));
        assert_eq!(nodes_of(&left(&wb, cx)), [1]);
        answer(&wb, cx, &look, after.says(&look));
        list(&wb, cx, &[]);
        assert_eq!(left(&wb, cx), [], "{before_the_event}");
        assert_eq!(drawn(&wb, cx), [20]);
    }
}

fn names_a_node(what: &What) -> bool {
    match what {
        What::Draft { .. }
        | What::Pick { .. }
        | What::Held { .. }
        | What::Edit { .. }
        | What::About { .. }
        | What::AboutInBox { .. }
        | What::Later { .. }
        | What::Again { .. }
        | What::Sent { .. }
        | What::Answer { .. }
        | What::OwnWords(_) => true,
        What::Question { view, .. } => view.is_none(),
        What::Name { of, .. } => !matches!(of, Named::Card { .. } | Named::Step { .. }),
        What::Note { .. } | What::OtherText(_) | What::File(_) | What::Step { .. } => false,
    }
}

fn one_of_each(node: NodeId, reply: NodeId) -> Vec<Unsent> {
    let words = |what: &str| format!("{what} of {node}");
    let made = |id| Made { id, at: 0 };
    let asked = json!({"project_id": 1, "node_id": reply, "agent_id": null, "tool_use_id": "t"});
    let own_words = json!({"request": format!("own {node}"), "asked": asked,
        "field": words("reason"), "so_far": [0, {}, {"options": [], "words": null, "none": false}],
        "for_box": words("reason")});
    let mut lost = asked;
    for (key, value) in [
        ("decision", json!("deny")),
        ("reason", json!(words("sent reason"))),
        ("words", json!(words("sent reason"))),
        ("written", json!(true)),
    ] {
        lost[key] = value;
    }
    let kinds = vec![
        at(node, draft(&words("draft"))),
        at(
            node,
            What::Pick {
                options: clerse_protocol::TurnOptions {
                    model: Some("haiku".into()),
                    ..Default::default()
                },
                newest: None,
            },
        ),
        at(
            node,
            What::Held {
                reply: made(reply),
                messages: vec![words("queued").as_str().into()],
                after_stop: false,
                options: Default::default(),
            },
        ),
        at(
            node,
            What::Edit {
                reply: false,
                text: words("edit"),
            },
        ),
        at(
            node,
            What::Question {
                text: words("btw"),
                open: false,
                view: None,
            },
        ),
        at(
            node,
            What::About {
                text: words("about"),
                typed_on: None,
            },
        ),
        at(
            node,
            What::AboutInBox {
                text: words("half about"),
            },
        ),
        at(
            node,
            What::Later {
                schedule: made(5),
                text: words("change of a set message"),
            },
        ),
        at(
            node,
            What::Name {
                of: Named::Branch,
                text: words("name"),
            },
        ),
        at(
            node,
            What::Sent {
                call: Call::TurnSend {
                    node_id: reply,
                    prompt: words("on its way"),
                    options: Default::default(),
                    attachments: vec![],
                    goes_on: true,
                },
                request: node as u64,
                since: None,
                stood: None,
                newest: 6,
                card: None::<Card>,
            },
        ),
        at(
            reply,
            What::Answer {
                request: format!("lost {node}"),
                lost: serde_json::from_value(lost).unwrap(),
                field: None,
                so_far: Default::default(),
            },
        ),
        at(
            reply,
            What::OwnWords(serde_json::from_value(own_words).unwrap()),
        ),
    ];
    let again = What::Again {
        of: Of::Chat(node, serde_json::from_value(json!("name")).unwrap()),
        value: json!([words("name again"), "owner"]),
        known: vec![json!([null, null])],
    };
    assert!(kinds.iter().all(|u| names_a_node(&u.what)));
    kinds.into_iter().chain([at(node, again)]).collect()
}

fn whatever_is_newest(mut all: Vec<Unsent>) -> Vec<Unsent> {
    for u in &mut all {
        if let What::Draft { newest, .. } = &mut u.what {
            *newest = None;
        }
    }
    all
}

#[gpui::test]
fn every_kind_of_text_goes_and_that_of_another_chat_stays(cx: &mut TestAppContext) {
    for own in [true, false] {
        for i in 0..one_of_each(1, 2).len() {
            let (wb, cx, daemon) = family(cx);
            let mut runs = said(2, Some(1), Role::Assistant, "text 2");
            runs.status = NodeStatus::Streaming;
            tell(&wb, cx, Event::NodeUpdated { node: runs });
            let of_chat = one_of_each(1, 2).swap_remove(i);
            let of_branch = one_of_each(3, 4).swap_remove(i);
            let kind = format!("{:?}, own: {own}", of_chat.what);
            finds(&wb, cx, vec![of_chat, of_branch]);
            let asked = format!("{:?}", sent_all(&wb, cx)).contains("of 1");
            let before = format!("{:?}", left(&wb, cx));
            let there = asked || before.contains("of 1") || i == 1;
            assert!(there, "{kind}: {before}");
            let stays = left(&wb, cx);
            let stays = stays.iter().filter(|u| u.node.is_some_and(|n| n.id > 2));
            let stays = whatever_is_newest(stays.cloned().collect());
            select(&wb, cx, 2);
            match own {
                true if !box_text(&wb, cx).is_empty() => continue,
                true => erases_chat_1(&wb, cx, &daemon, WHOLE),
                false => another_window_erases_chat_1(&wb, cx, &daemon),
            };
            let mut after = left(&wb, cx);
            after.retain(
                |u| !matches!((&u.what, u.node), (What::Pick { .. }, Some(n)) if n.id == 9),
            );
            assert!(!format!("{after:?}").contains("of 1"), "{kind}: {after:?}");
            assert_eq!(whatever_is_newest(after), stays, "{kind}");
        }
    }
}

#[gpui::test]
fn a_connection_that_breaks_while_it_is_looked_up_is_asked_again(cx: &mut TestAppContext) {
    let (wb, cx, daemon) = family(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half typed");
    assert_eq!(nodes_of(&left(&wb, cx)), [1]);
    let (after, event) = chat_1_erased(&daemon);
    tell(&wb, cx, event);
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    draw(cx);
    assert_eq!(box_text(&wb, cx), "half typed");
    sent_all(&wb, cx);
    reconnects(&wb, cx, &after);
    let look = Call::ChatNodes { node_id: 1 };
    answer(&wb, cx, &look, after.says(&look));
    list(&wb, cx, &[]);
    later(cx, 2000);
    assert_eq!(drawn(&wb, cx), [3, 9]);
    assert_eq!(left(&wb, cx), []);
    assert_eq!(reads(&wb, cx), []);
    answer(&wb, cx, &GET, after.says(&GET));
    assert_eq!(drawn(&wb, cx), [3, 9]);
}
