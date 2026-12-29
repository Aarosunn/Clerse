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
    assert_eq!(goes_out(&wb, cx), []);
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
        view_id: None,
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

fn asks_for_a_note(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let row = crate::app::ui_state::AttachRow::Note;
    wb.update_in(cx, |t, w, cx| t.attach_row(row, w, cx));
    draw(cx);
}

fn note_words(wb: &Entity<Workbench>, cx: &mut VisualTestContext, view: i64) -> Option<String> {
    let win = crate::viewer::view_win(view);
    wb.read_with(cx, |t, cx| t.windows[&win].read(cx).note_text(cx))
}

#[gpui::test]
fn new_note_in_full_screen_shows_the_note_and_it_takes_the_words(cx: &mut TestAppContext) {
    for out_of_sight in [false, true] {
        let (wb, cx) = open_said(cx);
        if out_of_sight {
            asks_for_a_note(&wb, cx);
            let first = asks(&wb, cx);
            let Call::ViewCreate { item, .. } = &first else {
                panic!("{first:?}")
            };
            answer(&wb, cx, &first, Ok(json!(a_view(3, item.clone()))));
            wb.update(cx, |t, cx| {
                let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap().rect;
                let c = t.last_canvas.unwrap();
                let right = c.x + c.w - (chat.x + chat.w) * 0.8;
                t.glide_camera((right, c.y - chat.y * 0.8), 0.8, cx);
            });
            camera_saved(&wb, cx);
        }
        wb.update_in(cx, |t, w, cx| t.type_in(1, w, cx));
        cx.simulate_input("old");
        assert_eq!(boxed(&wb, cx).1, "old");
        super::expand::full_screen(&wb, cx);
        sent(&wb, cx);
        asks_for_a_note(&wb, cx);
        let expanded = wb.read_with(cx, |t, _| t.scene.expanded.is_some());
        assert!(!expanded, "the note is on the canvas: {out_of_sight}");
        let made = asks(&wb, cx);
        let Call::ViewCreate { item, .. } = &made else {
            panic!("{made:?}")
        };
        cx.simulate_input("some words");
        cx.simulate_keystrokes("enter");
        answer(&wb, cx, &made, Ok(json!(a_view(4, item.clone()))));
        cx.simulate_input("more");
        assert_eq!(
            note_words(&wb, cx, 4).as_deref(),
            Some("some words\nmore"),
            "{out_of_sight}"
        );
        assert_eq!(boxed(&wb, cx).1, "old", "{out_of_sight}");
        let (note, seen) = wb.read_with(cx, |t, _| {
            let note = crate::viewer::view_win(4);
            let note = t.scene.windows.iter().find(|w| w.id == note).unwrap().rect;
            (note, t.target_camera().visible(t.last_canvas.unwrap()))
        });
        assert!(
            seen.x <= note.x
                && seen.y <= note.y
                && note.x + note.w <= seen.x + seen.w
                && note.y + note.h <= seen.y + seen.h,
            "{out_of_sight}: {note:?} in {seen:?}"
        );
        let calls = sent(&wb, cx);
        assert!(turns(&calls).is_empty(), "{calls:?}");
    }
}

const OWN_DRAFT: &str = "my unsent draft";

fn waits_for_a_note(
    cx: &mut TestAppContext,
    full: bool,
) -> (Entity<Workbench>, &mut VisualTestContext, Call) {
    let (wb, cx) = open_said(cx);
    wb.update_in(cx, |t, w, cx| t.type_in(1, w, cx));
    cx.simulate_input(OWN_DRAFT);
    if full {
        super::expand::full_screen(&wb, cx);
        sent(&wb, cx);
    }
    asks_for_a_note(&wb, cx);
    let made = asks(&wb, cx);
    (wb, cx, made)
}

fn the_daemon_says(
    said: &[&str],
    made: &Call,
    wb: &Entity<Workbench>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Call::ViewCreate { item, .. } = made else {
        panic!("{made:?}")
    };
    let view = a_view(4, item.clone());
    wb.update(cx, |t, cx| {
        t.with_live(window, cx, |l| {
            for what in said {
                match *what {
                    "event" => l.model.apply(Event::ViewUpdated { view: view.clone() }),
                    "answer" => {
                        let next = l.model.on_response(made, Ok(json!(view)));
                        l.send_all(next);
                    }
                    _ => panic!("{what}"),
                }
            }
        });
        cx.notify();
    });
}

#[gpui::test]
fn a_letter_typed_before_the_frame_that_opens_a_note_goes_to_the_note(cx: &mut TestAppContext) {
    let cases: [(bool, &[&str], &[&str]); 4] = [
        (false, &["event"], &["answer"]),
        (true, &["event"], &["answer"]),
        (false, &["answer"], &["event"]),
        (false, &[], &["event", "answer"]),
    ];
    for ((full, before, with_the_letter), words) in
        cases.into_iter().flat_map(|c| [(c, ""), (c, "a word ")])
    {
        let (wb, cx, made) = waits_for_a_note(cx, full);
        cx.simulate_input(words);
        cx.update(|w, cx| the_daemon_says(before, &made, &wb, w, cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        draw(cx);
        cx.update(|w, cx| {
            the_daemon_says(with_the_letter, &made, &wb, w, cx);
            w.dispatch_keystroke(gpui::Keystroke::parse("x").unwrap(), cx);
        });
        cx.simulate_input("yz");
        let case = format!("{words:?}, {before:?}, {with_the_letter:?}, full screen: {full}");
        let note = note_words(&wb, cx, 4);
        assert_eq!(note, Some(format!("{words}xyz")), "{case}");
        assert_eq!(boxed(&wb, cx).1, OWN_DRAFT, "{case}");
    }
}

fn once_effects_are_done(
    rounds: usize,
    window: &Window,
    cx: &mut gpui::App,
    look: impl FnOnce(&mut Window, &mut gpui::App) + 'static,
) {
    window.defer(cx, move |w, cx| match rounds {
        0 => look(w, cx),
        _ => once_effects_are_done(rounds - 1, w, cx, look),
    });
}

#[gpui::test]
fn a_new_note_is_drawn_with_the_keys_in_the_step_that_gives_them(cx: &mut TestAppContext) {
    for event_first in [false, true] {
        let (wb, cx, made) = waits_for_a_note(cx, false);
        if event_first {
            cx.update(|w, cx| the_daemon_says(&["event"], &made, &wb, w, cx));
        }
        let seen = Rc::new(std::cell::Cell::new(None));
        cx.update(|w, cx| {
            the_daemon_says(&["answer"], &made, &wb, w, cx);
            w.draw(cx).clear(cx);
            let (seen, wb, before) = (seen.clone(), wb.clone(), w.draw_counters().draws);
            once_effects_are_done(8, w, cx, move |w, cx| {
                let has_keys = wb.read(cx).note_focused(w, cx);
                seen.set(Some((has_keys, w.draw_counters().draws - before)));
            });
        });
        assert_eq!(seen.get(), Some((true, 1)), "event first: {event_first}");
    }
}

#[gpui::test]
fn a_note_that_cannot_be_made_leaves_the_chat_in_full_screen(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    super::expand::full_screen(&wb, cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.connected = false);
    asks_for_a_note(&wb, cx);
    assert!(wb.read_with(cx, |t, _| t.scene.expanded.is_some()));
}

#[gpui::test]
fn full_screen_before_the_new_note_is_there_gives_the_chat_the_keys(cx: &mut TestAppContext) {
    let (wb, cx) = open_said(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("old");
    asks_for_a_note(&wb, cx);
    let made = asks(&wb, cx);
    let Call::ViewCreate { item, .. } = &made else {
        panic!("{made:?}")
    };
    cx.simulate_input("for the note");
    super::expand::full_screen(&wb, cx);
    assert_eq!(boxed(&wb, cx).1, "old");
    answer(&wb, cx, &made, Ok(json!(a_view(3, item.clone()))));
    cx.simulate_input("er");
    assert_eq!(boxed(&wb, cx).1, "older");
    assert!(wb.read_with(cx, |t, _| t.scene.expanded.is_some()));
    let calls = sent(&wb, cx);
    let saved = |c: &Call| matches!(c, Call::ViewUpdate { item: Some(i), .. } if i.text.as_deref() == Some("for the note"));
    assert!(calls.iter().any(saved), "{calls:?}");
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
    assert_eq!(super::refused::told(&wb, cx), None, "it is for chat 1");
    assert_eq!(files_of(&wb, cx, 1), ["a.txt", "b.txt"]);
    assert_eq!(files_of(&wb, cx, 4), [""; 0]);
    assert_eq!(boxed(&wb, cx), (Some(4), "other".into(), 5));
    wb.update_in(cx, |t, w, cx| t.type_in(1, w, cx));
    let told = super::refused::told(&wb, cx);
    assert_eq!(told.as_deref(), Some("c.txt is not an image"));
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
        draw(cx);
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

fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        let key = gpui::Keystroke::parse(key).unwrap();
        cx.update(|w, cx| w.dispatch_keystroke(key, cx));
    }
}

fn typed_now(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
}

fn attached_now(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    wb.read_with(cx, |t, _| {
        let files = t.live_ref().unwrap().model.attachments.iter();
        files.map(|f| (f.name.clone(), f.data.clone())).collect()
    })
}

fn attach_unread(wb: &Entity<Workbench>, cx: &mut VisualTestContext, path: &std::path::Path) {
    wb.update_in(cx, |t, w, cx| {
        t.attach_paths(&[path.to_path_buf()], false, w, cx);
    });
}

fn read_off_the_window(cx: &mut VisualTestContext, path: &std::path::Path) {
    std::fs::write(path, "written after the typing").unwrap();
    while cx.dispatcher.tick(true) {}
    std::fs::remove_file(path).unwrap();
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

#[derive(Clone, Copy, PartialEq, Debug)]
enum To {
    IdleChat,
    BusyChat,
    BranchOnItsWay,
    FirstChat,
}

#[gpui::test]
fn enter_while_a_file_is_read_leaves_the_message_in_its_box(cx: &mut TestAppContext) {
    for to in [
        To::IdleChat,
        To::BusyChat,
        To::BranchOnItsWay,
        To::FirstChat,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let file = a_file(&dir, "a.txt");
        let (wb, cx) = match to {
            To::FirstChat => super::unsent::app(cx, vec![]),
            _ => open_said(cx),
        };
        if to == To::BusyChat {
            let runs = Event::AssistantDelta {
                node_id: 2,
                text: "wor".into(),
                offset: None,
            };
            incoming(&wb, cx, Incoming::msg(ServerMsg::event(runs)));
        }
        let branch = (to == To::BranchOnItsWay).then(|| branch_asked(&wb, cx));
        if branch.is_none() {
            cx.simulate_keystrokes("enter");
        }
        draw(cx);
        sent(&wb, cx);

        attach_unread(&wb, cx, &file);
        let before = typed_now(&wb, cx);
        press(cx, "l o o k");
        let text = before + "look";
        assert_eq!(typed_now(&wb, cx), text, "{to:?}");
        read_off_the_window(cx, &file);
        press(cx, "enter");
        assert_eq!(sent(&wb, cx), [], "{to:?}: not without its file");
        assert_eq!(typed_now(&wb, cx), text, "{to:?}");
        assert_eq!(attached_now(&wb, cx), [], "{to:?}: the reader is held back");
        let says = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
        assert!(says.contains("not sent"), "{to:?}: {says}");

        draw(cx);
        let there = ("a.txt".into(), "written after the typing".into());
        assert_eq!(attached_now(&wb, cx), [there], "{to:?}");
        assert_eq!(sent(&wb, cx), [], "{to:?}: nothing goes by itself");
        cx.simulate_keystrokes("enter");
        assert_eq!(typed_now(&wb, cx), "", "{to:?}");
        let mut calls = sent(&wb, cx);
        let node = match to {
            To::IdleChat => 2,
            To::BusyChat => {
                turn_ends(&wb, cx, super::held::done_at(2));
                2
            }
            To::BranchOnItsWay => {
                answer(&wb, cx, &branch.unwrap(), Ok(json!(new_line(5, Some(1)))));
                5
            }
            To::FirstChat => {
                let made = calls
                    .iter()
                    .find(|c| matches!(c, Call::BranchCreate { .. }));
                answer(&wb, cx, made.unwrap(), Ok(json!(new_line(9, None))));
                9
            }
        };
        calls.extend(sent(&wb, cx));
        let all = [(node, text.as_str(), vec!["a.txt"])];
        assert_eq!(sent_with_files(&calls), all, "{to:?}");
    }
}

#[gpui::test]
fn files_are_attached_in_the_order_they_came(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    let (a, b, c) = (
        a_file(&dir, "a.txt"),
        a_file(&dir, "b.txt"),
        a_file(&dir, "c.txt"),
    );
    for file in [&a, &b, &c] {
        attach_unread(&wb, cx, file);
    }
    draw(cx);
    assert_eq!(files_of(&wb, cx, 1), ["a.txt", "b.txt", "c.txt"]);
}

#[gpui::test]
fn a_file_dropped_twice_at_once_says_so(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    let twice = [a_file(&dir, "a.txt"), a_file(&dir, "a.txt")];
    wb.update_in(cx, |t, w, cx| t.attach_paths(&twice, false, w, cx));
    draw(cx);
    assert_eq!(files_of(&wb, cx, 1), ["a.txt"]);
    let says = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(says, "a.txt is already attached");
}

#[gpui::test]
fn a_good_file_leaves_the_error_of_the_one_dropped_before_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    attach_unread(&wb, cx, &dir.path().join("gone.txt"));
    attach_unread(&wb, cx, &a_file(&dir, "a.txt"));
    draw(cx);
    assert_eq!(files_of(&wb, cx, 1), ["a.txt"]);
    let says = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(says.contains("gone.txt"), "{says:?}");
}

#[gpui::test]
fn a_file_that_arrives_leaves_the_error_of_another_chat(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = open_both(cx);
    attach_unread(&wb, cx, &a_file(&dir, "a.txt"));
    wb.update_in(cx, |t, w, cx| {
        t.type_in(4, w, cx);
        t.attach_note("chat 4 failed".into(), w, cx);
    });
    assert_eq!(attached_now(&wb, cx), [], "the file is not read yet");
    draw(cx);
    assert_eq!(files_of(&wb, cx, 1), ["a.txt"]);
    assert_eq!(files_of(&wb, cx, 4), [""; 0]);
    let says = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(says, "chat 4 failed");
}

#[gpui::test]
fn a_file_goes_to_its_own_box_when_the_user_went_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = a_file(&dir, "a.txt");
    let (wb, cx) = open_both(cx);
    cx.simulate_keystrokes("enter");
    attach_unread(&wb, cx, &file);
    press(cx, "l o o k");
    wb.update_in(cx, |t, w, cx| t.type_in(4, w, cx));
    press(cx, "h i enter");
    let calls = sent(&wb, cx);
    assert_eq!(turns(&calls), [(5, "hi".into())], "this box has no file");
    read_off_the_window(cx, &file);
    draw(cx);
    assert_eq!(files_of(&wb, cx, 1), ["a.txt"]);
    assert_eq!(draft_of(&wb, cx, 1), "look");
    assert_eq!(files_of(&wb, cx, 4), [""; 0]);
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
    attach_unread(&wb, cx, &a_file(&dir, "a.txt"));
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

#[gpui::test]
fn ctrl_home_and_ctrl_end_go_to_the_ends_of_the_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("i");
    draw(cx);
    to_the_ends_of_the_text(cx, |cx| typed_now(&wb, cx));
}
