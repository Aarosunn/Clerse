use super::attempts::{hover, open_said};
use super::*;
use clerse_protocol::{ErrorCode, NodeStatus, RpcError};

const ASKED: &str = "Make the timeout configurable";

fn boxed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Option<WinId>, String, usize) {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let i = t.input.read(cx);
        (t.composer_win, i.text().to_string(), i.caret())
    })
}

fn draft_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> String {
    draw(cx);
    wb.read_with(cx, |t, _| {
        t.drafts.get(&win).map_or_default(|d| d.text.clone())
    })
}

fn typing(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w))
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    said: Result<serde_json::Value, RpcError>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(call, said);
            l.send_all(next);
        });
    });
    draw(cx);
}

fn no() -> Result<serde_json::Value, RpcError> {
    Err(RpcError::new(ErrorCode::BadRequest, "the disk is full"))
}

fn new_line(id: NodeId, of: Option<NodeId>) -> clerse_protocol::Node {
    let mut n = node(id, None, Role::User);
    n.status = NodeStatus::Draft;
    n.content.branch_of = of;
    match of {
        Some(_) => heads_branch(n),
        None => n,
    }
}

fn asks(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Call {
    let calls = sent(wb, cx);
    let [call] = &calls[..] else {
        panic!("{calls:?}")
    };
    call.clone()
}

fn turns(calls: &[Call]) -> Vec<(NodeId, String)> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::TurnSend {
                node_id, prompt, ..
            } => Some((*node_id, prompt.clone())),
            _ => None,
        })
        .collect()
}

fn branch_asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Call {
    cx.simulate_keystrokes("enter");
    cx.simulate_input("old");
    let (w, i) = hover(wb, cx, 1);
    sent(wb, cx);
    click_on(cx, sel(format!("branch-{w}-{i}")));
    asks(wb, cx)
}

#[gpui::test]
fn what_is_typed_after_the_click_on_branch_is_the_branchs(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let made = branch_asked(&wb, cx);
    cx.simulate_input(" now");
    paste(cx, ", please");
    cx.simulate_keystrokes("backspace");
    assert_eq!(draft_of(&wb, cx, 1), "old");
    assert_eq!(sent(&wb, cx), []);
    answer(&wb, cx, &made, Ok(json!(new_line(5, Some(1)))));
    let text = format!("{ASKED} now, pleas");
    assert_eq!(boxed(&wb, cx), (Some(5), text.clone(), text.len()));
    cx.simulate_input("e");
    assert_eq!(boxed(&wb, cx).1, format!("{text}e"));
    assert_eq!(draft_of(&wb, cx, 1), "old");
    assert!(turns(&sent(&wb, cx)).is_empty());
}

#[gpui::test]
fn enter_before_the_branch_is_there_sends_in_the_branch(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let made = branch_asked(&wb, cx);
    cx.simulate_input(" now");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("and");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("more");
    assert_eq!(sent(&wb, cx), []);
    let head = new_line(5, Some(1));
    let ev = Event::NodeCreated { node: head.clone() };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(ev)));
    cx.simulate_input("!");
    assert_eq!(sent(&wb, cx), []);
    answer(&wb, cx, &made, Ok(json!(head)));
    let calls = sent(&wb, cx);
    assert_eq!(turns(&calls), [(5, format!("{ASKED} now\n\nand"))]);
    assert_eq!(boxed(&wb, cx), (Some(5), "more!".into(), 5));
    assert_eq!(draft_of(&wb, cx, 1), "old");
}

#[gpui::test]
fn a_refused_branch_gives_the_words_back(cx: &mut TestAppContext) {
    for sends in [false, true] {
        let (wb, cx) = open_said(cx);
        let made = branch_asked(&wb, cx);
        cx.simulate_input(" now");
        if sends {
            cx.simulate_keystrokes("enter");
            cx.simulate_input("mor");
        }
        answer(&wb, cx, &made, no());
        cx.simulate_input("e");
        let words = match sends {
            true => format!("{ASKED} now\n\nmore"),
            false => format!("{ASKED} nowe"),
        };
        let all = (Some(1), format!("{words}\n\nold"), words.len());
        assert_eq!(boxed(&wb, cx), all);
        cx.simulate_keystrokes("enter");
        assert!(turns(&sent(&wb, cx)).is_empty());
        assert_eq!(boxed(&wb, cx).1, all.1);
        let says = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
        assert!(
            says.contains("disk is full") && says.contains("not sent"),
            "{says}"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.simulate_keystrokes("enter");
        assert_eq!(turns(&sent(&wb, cx)), [(2, all.1)]);
    }
}

#[gpui::test]
fn a_branch_refused_from_another_workspace_gives_the_words_to_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let made = branch_asked(&wb, cx);
    cx.simulate_input(" now");
    let there = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.nodes.clone());
    let open = |cx: &mut VisualTestContext, project_id, nodes| {
        wb.update(cx, |t, _| {
            drop(t.live_mut().unwrap().model.open_project(project_id));
        });
        answer(&wb, cx, &Call::NodeList { project_id }, Ok(nodes));
    };
    let mut other = node(20, None, Role::User);
    other.project_id = 2;
    open(cx, 2, json!([other]));
    answer(&wb, cx, &made, no());
    assert_eq!(boxed(&wb, cx).1, "");
    open(cx, 1, json!(there));
    super::unsent::select(&wb, cx, 2);
    let (win, words, _) = boxed(&wb, cx);
    assert_eq!((win, words), (Some(1), format!("{ASKED} now\n\nold")));
}

#[gpui::test]
fn a_refused_branch_without_words_leaves_the_old_box_alone(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let made = branch_asked(&wb, cx);
    answer(&wb, cx, &made, no());
    assert_eq!(boxed(&wb, cx), (Some(1), "old".into(), 3));
}

#[gpui::test]
fn a_branch_that_comes_late_does_not_take_the_keys(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let made = branch_asked(&wb, cx);
    cx.simulate_input(" now");
    click_on(cx, "box-1");
    cx.simulate_input("er");
    assert_eq!(boxed(&wb, cx), (Some(1), "older".into(), 5));
    answer(&wb, cx, &made, Ok(json!(new_line(5, Some(1)))));
    cx.simulate_input("!");
    assert_eq!(boxed(&wb, cx), (Some(1), "older!".into(), 6));
    assert_eq!(draft_of(&wb, cx, 5), format!("{ASKED} now"));
    let made = branch_asked(&wb, cx);
    cx.simulate_input(" then");
    cx.simulate_keystrokes("escape");
    answer(&wb, cx, &made, Ok(json!(new_line(6, Some(1)))));
    assert!(!typing(&wb, cx));
    assert_eq!(boxed(&wb, cx).1, format!("{ASKED} then"));
}

#[gpui::test]
fn every_new_line_has_the_keys_from_the_start(cx: &mut TestAppContext) {
    let aside = |branch: Option<NodeId>| clerse_protocol::Aside {
        id: 7,
        project_id: 1,
        node_id: Some(2),
        question: "why?".into(),
        account_id: 1,
        status: NodeStatus::Done,
        content: Default::default(),
        created_at: 0,
        branch_node_id: branch,
    };
    for (how, refuse) in ["chat", "b", "aside"]
        .into_iter()
        .flat_map(|how| [(how, false), (how, true)])
    {
        let (wb, cx) = open_said(cx);
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let list = Call::AsideList { project_id: 1 };
                l.model.on_response(&list, Ok(json!([aside(None)])));
                l.model.select(Some(2));
            });
        });
        draw(cx);
        sent(&wb, cx);
        match how {
            "chat" => {
                click_on(cx, "rail-New");
                click_on(cx, "add-row-0");
            }
            "b" => cx.simulate_keystrokes("b"),
            _ => wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    let calls = l.model.aside_branch(7);
                    l.send_all(calls);
                });
            }),
        }
        let made = asks(&wb, cx);
        cx.simulate_input("go");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("dbx");
        assert_eq!(sent(&wb, cx), [], "{how}");
        if refuse {
            answer(&wb, cx, &made, no());
            assert_eq!(boxed(&wb, cx), (Some(1), "go\n\ndbx".into(), 7), "{how}");
            assert!(turns(&sent(&wb, cx)).is_empty(), "{how}");
            continue;
        }
        let head = new_line(5, None);
        let value = match how {
            "aside" => {
                let node = heads_branch(node(5, Some(2), Role::User));
                let ev = |node| Incoming::msg(ServerMsg::event(Event::NodeCreated { node }));
                incoming(&wb, cx, ev(node));
                incoming(&wb, cx, ev(super::node(6, Some(5), Role::Assistant)));
                json!(aside(Some(5)))
            }
            _ => json!(head),
        };
        answer(&wb, cx, &made, Ok(value));
        let to = if how == "aside" { 6 } else { 5 };
        assert_eq!(turns(&sent(&wb, cx)), [(to, "go".into())], "{how}");
        assert_eq!(boxed(&wb, cx), (Some(5), "dbx".into(), 3), "{how}");
        assert!(typing(&wb, cx), "{how}");
    }
}

#[gpui::test]
fn a_command_waits_in_the_box_for_the_new_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    wb.update_in(cx, |t, w, cx| t.add_pick(0, w, cx));
    let made = asks(&wb, cx);
    cx.simulate_input("/clear");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), []);
    answer(&wb, cx, &made, Ok(json!(new_line(5, None))));
    let calls = sent(&wb, cx);
    let runs = |c: &Call| matches!(c, Call::TurnSend { .. } | Call::ChatClear { .. });
    assert!(!calls.iter().any(runs), "{calls:?}");
    assert_eq!(boxed(&wb, cx), (Some(5), "/clear".into(), 6));
}

#[gpui::test]
fn a_request_meanwhile_gets_none_of_the_keys(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let made = branch_asked(&wb, cx);
    incoming(&wb, cx, request("r1", 1));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.simulate_input(" yan");
    answer(&wb, cx, &made, Ok(json!(new_line(5, Some(1)))));
    cx.simulate_input("ay");
    assert_eq!(boxed(&wb, cx).1, format!("{ASKED} yanay"));
    assert!(responses(&sent(&wb, cx)).is_empty());
}

#[gpui::test]
fn a_cards_field_keeps_the_keys_when_the_branch_comes(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let made = branch_asked(&wb, cx);
    incoming(&wb, cx, request("r1", 1));
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    let button = super::requests::decision_of(&wb, cx, "r1", "r");
    click_on(cx, button);
    cx.simulate_input("not in ma");
    answer(&wb, cx, &made, Ok(json!(new_line(5, Some(1)))));
    cx.simulate_input("in");
    sent(&wb, cx);
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(turns(&calls).is_empty(), "{calls:?}");
    let said = calls.iter().find_map(|c| match c {
        Call::PermissionRespond { message, .. } => message.clone(),
        _ => None,
    });
    assert_eq!(said.as_deref(), Some("not in main"), "{calls:?}");
}

#[gpui::test]
fn words_for_a_branch_on_its_way_outlive_the_app(cx: &mut TestAppContext) {
    use crate::state::unsent::What;
    let (wb, cx) = open_said(cx);
    branch_asked(&wb, cx);
    let kept = |cx: &mut VisualTestContext| {
        let all = wb.update(cx, |t, cx| t.unsent(cx));
        let texts = all.into_iter().map(|u| match u.what {
            What::Draft { message, .. } => (u.node.map(|n| n.id), message.text),
            other => panic!("{other:?}"),
        });
        texts.collect::<Vec<_>>()
    };
    let old = (Some(1), "old".to_string());
    assert_eq!(kept(cx), std::slice::from_ref(&old));
    cx.simulate_input(" now");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("more");
    let sent = (Some(1), format!("{ASKED} now"));
    assert_eq!(kept(cx), [(Some(1), "more".into()), old, sent]);
}

#[gpui::test]
fn what_is_typed_after_new_note_is_in_the_note(cx: &mut TestAppContext) {
    for refuse in [false, true] {
        let (wb, cx) = open_said(cx);
        cx.simulate_keystrokes("enter");
        cx.simulate_input("old");
        let row = crate::app::ui_state::AttachRow::Note;
        wb.update_in(cx, |t, w, cx| t.attach_row(row, w, cx));
        draw(cx);
        let made = asks(&wb, cx);
        let Call::ViewCreate { item, .. } = &made else {
            panic!("{made:?}")
        };
        cx.simulate_input("one");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("tw");
        assert_eq!(sent(&wb, cx), []);
        if refuse {
            answer(&wb, cx, &made, no());
            assert_eq!(boxed(&wb, cx), (Some(1), "one\ntw\n\nold".into(), 6));
            continue;
        }
        answer(&wb, cx, &made, Ok(json!(a_view(3, item.clone()))));
        cx.simulate_input("o");
        let win = crate::viewer::view_win(3);
        let note = wb.read_with(cx, |t, cx| t.windows[&win].read(cx).note_text(cx));
        assert_eq!(note.as_deref(), Some("one\ntwo"));
        assert_eq!(boxed(&wb, cx).1, "old");
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        draw(cx);
        let calls = sent(&wb, cx);
        let saved = |c: &Call| matches!(c, Call::ViewUpdate { item: Some(i), .. } if i.text.as_deref() == Some("one\ntwo"));
        assert!(calls.iter().any(saved), "{calls:?}");
    }
}

#[gpui::test]
fn a_new_note_is_the_one_its_answer_names(cx: &mut TestAppContext) {
    for own_first in [false, true] {
        let (wb, cx) = open_said(cx);
        let row = crate::app::ui_state::AttachRow::Note;
        wb.update_in(cx, |t, w, cx| t.attach_row(row, w, cx));
        draw(cx);
        let made = asks(&wb, cx);
        let Call::ViewCreate { item, .. } = &made else {
            panic!("{made:?}")
        };
        cx.simulate_input("on");
        view_answer(&wb, cx, a_view(3, item.clone()));
        cx.simulate_input("e ");
        if own_first {
            view_answer(&wb, cx, a_view(4, item.clone()));
        }
        cx.simulate_input("t");
        answer(&wb, cx, &made, Ok(json!(a_view(4, item.clone()))));
        cx.simulate_input("wo");
        let text = |cx: &mut VisualTestContext, view| {
            let win = crate::viewer::view_win(view);
            wb.read_with(cx, |t, cx| t.windows[&win].read(cx).note_text(cx))
        };
        assert_eq!(text(cx, 4).as_deref(), Some("one two"), "{own_first}");
        assert_eq!(text(cx, 3).as_deref(), Some(""), "{own_first}");
    }
}

fn open_both(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_said(cx);
    for (id, parent, role) in [(4, None, Role::User), (5, Some(4), Role::Assistant)] {
        let node = node(id, parent, role);
        let ev = Event::NodeCreated { node };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(ev)));
    }
    assert_eq!(boxed(&wb, cx).0, Some(1));
    (wb, cx)
}

#[gpui::test]
fn a_picker_closes_when_another_chat_gets_the_box(cx: &mut TestAppContext) {
    use crate::app::ui_state::Menu;
    for menu in [Menu::Model, Menu::Attach, Menu::Context] {
        let (wb, cx) = open_both(cx);
        wb.update_in(cx, |t, w, cx| t.open_menu(menu, w, cx));
        draw(cx);
        let open = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.controls.open);
        assert_eq!(open(cx), Some((menu, 1)));
        sent(&wb, cx);
        let mut ask = permission("r2", 1);
        ask.node_id = 5;
        let ev = Event::ControlRequest(ask);
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(ev)));
        assert_eq!(boxed(&wb, cx).0, Some(4));
        assert_eq!(open(cx), None);
        super::requests::set_guard_clock(&wb, cx, 10);
        super::requests::click_decision_of(&wb, cx, "r2", "y");
        let calls = sent(&wb, cx);
        assert_eq!(responses(&calls), [("r2".to_string(), Decision::Allow)]);
    }
}

#[gpui::test]
fn what_is_typed_for_a_branch_on_its_way_can_be_seen(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    let made = branch_asked(&wb, cx);
    let shown = |cx: &mut VisualTestContext, win: WinId| {
        draw(cx);
        wb.read_with(cx, |t, cx| {
            let draft = t.windows[&win].read(cx).draft.clone();
            draft.map(|d| d.to_string())
        })
    };
    assert_eq!(shown(cx, 1), Some("old".into()));
    cx.simulate_input(" now");
    assert_eq!(shown(cx, 1), Some(format!("{ASKED} now")));
    click_on(cx, "box-1");
    assert_eq!(boxed(&wb, cx).1, "old");
    answer(&wb, cx, &made, Ok(json!(new_line(5, Some(1)))));
    assert_eq!(shown(cx, 5), Some(format!("{ASKED} now")));
}

fn a_file(dir: &tempfile::TempDir, name: &str) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, "one").unwrap();
    path
}

fn files_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Vec<String> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let files = match t.composer_win == Some(win) {
            true => &t.live_ref().unwrap().model.attachments[..],
            false => t.drafts.get(&win).map_or(&[][..], |d| &d.files),
        };
        files.iter().map(|f| f.name.clone()).collect()
    })
}

#[gpui::test]
fn dropped_files_are_in_the_box_of_the_chat_they_fell_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for (on, other, branch) in [(4, 1, false), (1, 4, true)] {
        let (wb, cx) = open_both(cx);
        if branch {
            branch_asked(&wb, cx);
        }
        let dropped = WinEvent::DropFiles(on, vec![a_file(&dir, "a.txt")]);
        wb.update_in(cx, |t, w, cx| t.win_event(dropped, w, cx));
        assert_eq!(boxed(&wb, cx).0, Some(on));
        assert_eq!(files_of(&wb, cx, on), ["a.txt"]);
        assert_eq!(files_of(&wb, cx, other), [""; 0]);
    }
}

#[gpui::test]
fn picked_files_are_for_the_chat_that_asked(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    let picked = |cx: &mut VisualTestContext, names: &[&str], images_only| {
        let paths: Vec<_> = names.iter().map(|n| a_file(&dir, n)).collect();
        let to = BoxAt {
            line: Some(1),
            project: Some(1),
        };
        wb.update_in(cx, |t, w, cx| t.attach_for(to, &paths, images_only, w, cx));
        draw(cx);
    };
    picked(cx, &["a.txt"], false);
    wb.update_in(cx, |t, w, cx| t.type_in(4, w, cx));
    cx.simulate_input("other");
    picked(cx, &["a.txt", "b.txt"], false);
    assert_eq!(files_of(&wb, cx, 1), ["a.txt", "b.txt"], "each once");
    picked(cx, &["c.txt"], true);
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(status.contains("c.txt: not an image"), "{status}");
    assert_eq!(files_of(&wb, cx, 1), ["a.txt", "b.txt"]);
    assert_eq!(files_of(&wb, cx, 4), [""; 0]);
    assert_eq!(boxed(&wb, cx), (Some(4), "other".into(), 5));
}

#[gpui::test]
fn files_picked_for_a_branch_on_its_way_follow_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for (there, win) in [(true, 5), (false, 1)] {
        let (wb, cx) = open_said(cx);
        let made = branch_asked(&wb, cx);
        let to = wb.update(cx, |t, _| t.files_asked());
        let says = if there {
            Ok(json!(new_line(5, Some(1))))
        } else {
            no()
        };
        answer(&wb, cx, &made, says);
        let paths = [a_file(&dir, "a.txt")];
        wb.update_in(cx, |t, w, cx| {
            let to = t.files_come(to);
            t.attach_for(to, &paths, false, w, cx);
        });
        assert_eq!(files_of(&wb, cx, win), ["a.txt"]);
    }
}

#[gpui::test]
fn a_message_sent_early_is_the_same_as_one_sent_in_the_branch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = a_file(&dir, "a.txt");
    let mut head = new_line(5, Some(1));
    head.account_id = 2;
    head.content.model = Some("opus".into());
    head.content.effort = Some("high".into());
    let mut send = |there: bool, leave: bool| {
        let (wb, cx) = open_said(cx);
        let made = branch_asked(&wb, cx);
        if there {
            answer(&wb, cx, &made, Ok(json!(head.clone())));
        }
        cx.simulate_input(" now");
        let files = std::slice::from_ref(&file);
        wb.update_in(cx, |t, w, cx| t.attach_paths(files, false, w, cx));
        cx.simulate_keystrokes("enter");
        if leave {
            click_on(cx, "box-1");
        }
        if !there {
            assert_eq!(sent(&wb, cx), []);
            answer(&wb, cx, &made, Ok(json!(head.clone())));
        }
        let mut calls = sent(&wb, cx);
        calls.retain(|c| matches!(c, Call::TurnSend { .. }));
        calls
    };
    let at_once = send(true, false);
    let [
        Call::TurnSend {
            options,
            attachments,
            ..
        },
    ] = &at_once[..]
    else {
        panic!("{at_once:?}")
    };
    assert_eq!(options.model.as_deref(), Some("opus"));
    assert_eq!(options.effort.as_deref(), Some("high"));
    assert_eq!(options.account_id, Some(2));
    assert_eq!(attachments.len(), 1);
    assert_eq!(send(false, false), at_once);
    assert_eq!(send(false, true), at_once);
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    for key in keys.split(' ') {
        let key = gpui::Keystroke::parse(key).unwrap();
        cx.update(|w, cx| w.dispatch_keystroke(key, cx));
    }
}

fn typed_now(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
}

fn sent_with_files(calls: &[Call]) -> Vec<(NodeId, &str, Vec<&str>)> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::TurnSend {
                node_id,
                prompt,
                attachments,
                ..
            } => {
                let names = attachments.iter().map(|a| a.name.as_str()).collect();
                Some((*node_id, prompt.as_str(), names))
            }
            _ => None,
        })
        .collect()
}

fn attach_held_back(wb: &Entity<Workbench>, cx: &mut VisualTestContext, path: std::path::PathBuf) {
    wb.update_in(cx, |t, w, cx| {
        t.attach_paths(std::slice::from_ref(&path), false, w, cx);
    });
    while cx.dispatcher.tick(true) {}
    if path.exists() {
        std::fs::remove_file(&path).unwrap();
    }
}

fn enter_while_a_file_is_read(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    file: std::path::PathBuf,
) {
    cx.simulate_keystrokes("enter");
    draw(cx);
    sent(wb, cx);
    attach_held_back(wb, cx, file);
    press(cx, "l o o k");
    assert_eq!(typed_now(wb, cx), "look");
    press(cx, "enter");
    assert_eq!(turns(&sent(wb, cx)), [], "not without its file");
    assert_eq!(typed_now(wb, cx), "", "the box is free for the next one");
}

#[gpui::test]
fn a_message_sent_while_its_file_is_read_goes_with_that_file_only(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    enter_while_a_file_is_read(&wb, cx, a_file(&dir, "a.txt"));
    attach_held_back(&wb, cx, a_file(&dir, "b.txt"));
    press(cx, "n e x t");
    draw(cx);
    let calls = sent(&wb, cx);
    assert_eq!(sent_with_files(&calls), [(2, "look", vec!["a.txt"])]);
    assert_eq!(boxed(&wb, cx), (Some(1), "next".into(), 4));
    assert_eq!(files_of(&wb, cx, 1), ["b.txt"]);
}

#[gpui::test]
fn a_message_that_waits_for_its_file_is_sent_in_its_own_chat(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    enter_while_a_file_is_read(&wb, cx, a_file(&dir, "a.txt"));
    wb.update_in(cx, |t, w, cx| t.type_in(4, w, cx));
    press(cx, "h i");
    draw(cx);
    let calls = sent(&wb, cx);
    assert_eq!(sent_with_files(&calls), [(2, "look", vec!["a.txt"])]);
    assert_eq!(boxed(&wb, cx), (Some(4), "hi".into(), 2));
    assert_eq!(files_of(&wb, cx, 4), [""; 0]);
    assert_eq!(draft_of(&wb, cx, 1), "");
}

#[gpui::test]
fn a_message_whose_file_cannot_be_read_comes_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    enter_while_a_file_is_read(&wb, cx, dir.path().join("gone.txt"));
    attach_held_back(&wb, cx, a_file(&dir, "b.txt"));
    draw(cx);
    assert_eq!(turns(&sent(&wb, cx)), []);
    assert_eq!(boxed(&wb, cx).1, "look");
    assert_eq!(files_of(&wb, cx, 1), ["b.txt"]);
    let says = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(says.contains("not sent: gone.txt: "), "{says}");
}

#[gpui::test]
fn a_first_message_that_waits_for_its_file_starts_its_own_chat(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = super::unsent::app(cx, vec![]);
    enter_while_a_file_is_read(&wb, cx, a_file(&dir, "a.txt"));
    let nodes = [node(4, None, Role::User), node(5, Some(4), Role::Assistant)];
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let list = Call::NodeList { project_id: 1 };
            l.model.on_response(&list, Ok(json!(nodes)));
            l.model.select(Some(5));
        });
    });
    draw(cx);
    draw(cx);
    let mut calls = sent(&wb, cx);
    assert_eq!(turns(&calls), []);
    calls.retain(|c| matches!(c, Call::BranchCreate { .. }));
    let [made] = &calls[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(boxed(&wb, cx).1, "");
    answer(&wb, cx, made, Ok(json!(new_line(9, None))));
    let calls = sent(&wb, cx);
    assert_eq!(sent_with_files(&calls), [(9, "look", vec!["a.txt"])]);
    assert_eq!(files_of(&wb, cx, 4), [""; 0]);
}

#[gpui::test]
fn a_message_for_a_branch_on_its_way_waits_for_its_file_too(cx: &mut TestAppContext) {
    for (read_first, leaves) in [(true, true), (true, false), (false, true), (false, false)] {
        let dir = tempfile::tempdir().unwrap();
        let (wb, cx) = open_said(cx);
        let made = branch_asked(&wb, cx);
        attach_held_back(&wb, cx, a_file(&dir, "a.txt"));
        press(cx, "enter");
        assert_eq!(typed_now(&wb, cx), "");
        if leaves {
            wb.update_in(cx, |t, w, cx| t.type_in(1, w, cx));
        }
        if read_first {
            draw(cx);
        }
        assert_eq!(turns(&sent(&wb, cx)), []);
        answer(&wb, cx, &made, Ok(json!(new_line(5, Some(1)))));
        draw(cx);
        let calls = sent(&wb, cx);
        assert_eq!(sent_with_files(&calls), [(5, ASKED, vec!["a.txt"])]);
        assert_eq!(draft_of(&wb, cx, 5), "");
    }
}

#[gpui::test]
fn a_reply_that_fails_gives_back_the_message_that_waits_for_its_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    let runs = Event::AssistantDelta {
        node_id: 2,
        text: "wor".into(),
        offset: None,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(runs)));
    enter_while_a_file_is_read(&wb, cx, a_file(&dir, "a.txt"));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let reply = l.model.nodes.iter_mut().find(|n| n.id == 2);
            reply.unwrap().status = NodeStatus::Error;
        });
    });
    draw(cx);
    assert_eq!(turns(&sent(&wb, cx)), []);
    assert_eq!(boxed(&wb, cx).1, "look");
    assert_eq!(files_of(&wb, cx, 1), ["a.txt"]);
}

#[gpui::test]
fn a_message_that_waits_for_its_file_is_kept_when_the_daemon_goes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    enter_while_a_file_is_read(&wb, cx, a_file(&dir, "a.txt"));
    wb.update_in(cx, |t, w, cx| {
        t.type_in(4, w, cx);
        t.with_live(w, cx, |l| l.model.on_disconnected("gone"));
    });
    draw(cx);
    assert_eq!(turns(&sent(&wb, cx)), []);
    assert_eq!(draft_of(&wb, cx, 1), "look");
    assert_eq!(files_of(&wb, cx, 1), ["a.txt"]);
}

#[gpui::test]
fn a_message_that_waits_for_its_file_is_not_sent_in_a_closed_chat(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    enter_while_a_file_is_read(&wb, cx, a_file(&dir, "a.txt"));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let root = l.model.nodes.iter_mut().find(|n| n.id == 1);
            root.unwrap().content.off_canvas = true;
            l.model.select(Some(5));
        });
    });
    draw(cx);
    assert_eq!(turns(&sent(&wb, cx)), []);
    assert_eq!(draft_of(&wb, cx, 1), "look");
    assert_eq!(files_of(&wb, cx, 1), ["a.txt"]);
}

#[gpui::test]
fn a_file_read_while_a_note_opens_goes_to_the_chat_it_was_made_from(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_with_views(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    click_on(cx, "views-win-add");
    sent(&wb, cx);
    let menu = wb.read_with(cx, |t, _| t.views_menu).unwrap();
    wb.update_in(cx, |t, w, cx| t.views_menu_pick(menu, 0, w, cx));
    draw(cx);
    let calls = sent(&wb, cx);
    let [made @ Call::ViewCreate { item, .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    attach_held_back(&wb, cx, a_file(&dir, "a.txt"));
    let there = json!(a_view(9, item.clone()));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let next = l.model.on_response(made, Ok(there));
            l.send_all(next);
        });
    });
    for _ in 0..3 {
        cx.update(|w, _| w.refresh());
    }
    let waits = wb.read_with(cx, |t, _| {
        t.live_ref().unwrap().model.coming.typing().is_some()
    });
    assert!(!waits, "the note is open before the file is read");
    draw(cx);
    assert_eq!(files_of(&wb, cx, 1), ["a.txt"]);
}

#[gpui::test]
fn a_note_made_in_a_views_window_has_the_keys_from_the_click_on(cx: &mut TestAppContext) {
    for heard in [false, true] {
        let (wb, cx) = open_with_views(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        click_on(cx, "views-win-add");
        sent(&wb, cx);
        let menu = wb
            .read_with(cx, |t, _| t.views_menu)
            .expect("the menu is open");
        wb.update_in(cx, |t, w, cx| {
            t.views_menu_pick(menu, 0, w, cx);
            if heard {
                t.hear(w, cx, []);
            }
        });
        cx.simulate_input("first li");
        let calls = sent(&wb, cx);
        let [made @ Call::ViewCreate { item, .. }] = &calls[..] else {
            panic!("{calls:?}")
        };
        answer(&wb, cx, made, Ok(json!(a_view(9, item.clone()))));
        cx.simulate_input("ne");
        let win = crate::viewer::view_win(9);
        let note = wb.read_with(cx, |t, cx| t.windows[&win].read(cx).note_text(cx));
        assert_eq!(note.as_deref(), Some("first line"), "heard: {heard}");
        assert_eq!(boxed(&wb, cx).1, "");
    }
}
