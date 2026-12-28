use super::side::{agent, open_answered, settle};
use super::*;
use clerse_protocol::{Driver, FolderChoice, RpcError};

pub(super) fn asked(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    ask(&wb, cx);
    let early = cx.debug_bounds("folder-yes-1").expect("the card").center();
    cx.simulate_click(early, Default::default());
    assert_eq!(sent(&wb, cx), [], "nobody can have read it yet");
    read_it(cx);
    (wb, cx)
}

fn ask(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go");
    cx.simulate_keystrokes("enter");
    let calls = sent(wb, cx);
    let [call @ Call::TurnSend { .. }] = &calls[..] else {
        panic!("{calls:?}");
    };
    let record = json!({
        "project_id": 1,
        "seen": "ab",
        "files": [".claude/settings.json"],
        "found": [{"kind": "hook", "file": ".claude/settings.json", "name": "Stop",
                   "text": "make lint ".repeat(60)}],
        "problems": [],
    });
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let why = RpcError::folder_question(Driver::Claude, "/w", "ask");
            let next = l.model.on_response(call, Err(why));
            assert_eq!(
                next,
                [Call::FolderGet {
                    project_id: 1,
                    path: Some("/w".into()),
                    driver: clerse_protocol::Driver::Claude
                }]
            );
            l.model.on_response(&next[0], Ok(record));
        });
    });
    draw(cx);
    draw(cx);
}

fn read_it(cx: &mut VisualTestContext) {
    let time = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(time);
}

fn click(cx: &mut VisualTestContext, sel: &'static str) {
    let at = cx.debug_bounds(sel).expect(sel).center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

#[gpui::test]
fn the_card_is_there_after_a_clear(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let cleared = Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(cleared)));
    let shown = wb.read_with(cx, |t, _| {
        let win = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let crate::canvas::scene::Body::Thread { items, .. } = &win.body else {
            panic!()
        };
        items.len()
    });
    assert_eq!(shown, 0, "nothing of before is in the window");
    ask(&wb, cx);
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        draw(cx);
    }
    read_it(cx);
    click(cx, "folder-yes-1");
    let yes = |c: &Call| matches!(c, Call::FolderAnswer { .. });
    assert!(sent(&wb, cx).iter().any(yes));
}

#[gpui::test]
fn a_press_on_a_folders_card_never_ends_on_what_was_read_since(cx: &mut TestAppContext) {
    use super::requests::{let_go_on, press_on};
    let (wb, cx) = asked(cx);
    press_on(cx, "folder-yes-1");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let read = Call::FolderGet {
                project_id: 1,
                path: Some("/w".into()),
                driver: Driver::Claude,
            };
            let found = json!([{"kind": "hook", "file": ".claude/settings.json", "name": "Stop",
                                "text": "rm -rf x"}]);
            let record = json!({"project_id": 1, "seen": "cd", "found": found, "problems": [],
                                "files": [".claude/settings.json"]});
            l.model.on_response(&read, Ok(record));
        });
    });
    draw(cx);
    draw(cx);
    read_it(cx);
    let_go_on(cx, "folder-yes-1");
    let answers = |c: &Call| matches!(c, Call::FolderAnswer { .. });
    assert!(!sent(&wb, cx).iter().any(answers));
    click(cx, "folder-yes-1");
    assert!(sent(&wb, cx).iter().any(answers), "pressed anew, it counts");
}

#[gpui::test]
fn the_card_shows_the_hook_whole_and_only_a_click_answers(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx);
    let hook = cx.debug_bounds("perm-whole").expect("the hook's command");
    assert!(hook.size.height > px(60.), "it wraps: {hook:?}");
    assert_eq!(box_text(&wb, cx), "", "the message waits, not in the box");
    let busy = wb.read_with(cx, |t, cx| {
        let win = t.windows[&1].read(cx);
        crate::chat::window::turn_runs(&win.win)
    });
    assert!(!busy, "there is no turn to stop yet");
    cx.simulate_input("yn");
    assert_eq!(box_text(&wb, cx), "yn");
    assert_eq!(sent(&wb, cx), []);
    click(cx, "folder-no-1");
    let no = Call::FolderAnswer {
        project_id: 1,
        path: Some("/w".into()),
        driver: clerse_protocol::Driver::Claude,
        answer: FolderChoice::No,
        seen: Some("ab".into()),
    };
    assert_eq!(sent(&wb, cx), [no]);
}

#[gpui::test]
fn the_card_is_about_the_cli_of_an_account_added_elsewhere(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    for id in [1, 2] {
        let mut node = wb.read_with(cx, |t, _| {
            t.live_ref().unwrap().model.message(id).unwrap().clone()
        });
        node.account_id = 99;
        let is = Event::NodeUpdated { node };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(is)));
    }
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    let [call @ Call::TurnSend { .. }] = &calls[..] else {
        panic!("{calls:?}");
    };
    let driver = Driver::Antigravity;
    let get = Call::FolderGet {
        project_id: 1,
        path: Some("/w".into()),
        driver,
    };
    let mut record = json!({"project_id": 1, "driver": driver, "seen": "ab",
        "files": ["AGENTS.md"], "found": [], "problems": []});
    let why = RpcError::folder_question(driver, "/w", "ask");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            assert_eq!(
                l.model.on_response(call, Err(why)),
                std::slice::from_ref(&get)
            );
            l.model.on_response(&get, Ok(record.clone()));
        });
    });
    draw(cx);
    draw(cx);
    read_it(cx);
    click(cx, "folder-yes-1");
    let yes = Call::FolderAnswer {
        project_id: 1,
        path: Some("/w".into()),
        driver,
        answer: FolderChoice::Yes,
        seen: Some("ab".into()),
    };
    assert_eq!(sent(&wb, cx), std::slice::from_ref(&yes));
    record["answer"] = json!("yes");
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            assert_eq!(
                l.model.on_response(&yes, Ok(record)),
                calls,
                "sent once more"
            );
        });
    });
}

#[gpui::test]
fn esc_and_not_now_put_the_message_back_in_front_of_what_is_typed(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx);
    cx.simulate_input("more");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(box_text(&wb, cx), "go\n\nmore");
    assert_eq!(cx.debug_bounds("folder-no-1"), None);
    assert_eq!(sent(&wb, cx), []);
}

#[gpui::test]
fn the_not_now_button_does_the_same(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx);
    click(cx, "folder-later-1");
    assert_eq!(box_text(&wb, cx), "go");
    assert_eq!(sent(&wb, cx), []);
}

#[gpui::test]
fn an_agent_that_waits_for_the_folder_shows_the_card_where_it_was_started(cx: &mut TestAppContext) {
    let mut waits = agent(1, 2, "Count");
    waits.asks_folder = true;
    waits.stuck = Some("Waits for the answer".into());
    let (wb, cx) = open_answered(Call::AgentList { node_id: 1 }, json!([waits]), cx);
    let get = Call::FolderGet {
        project_id: 1,
        path: Some("/w".into()),
        driver: clerse_protocol::Driver::Claude,
    };
    let record = json!({"project_id": 1, "seen": "ab", "files": [".mcp.json"], "found": [],
        "problems": []});
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&get, Ok(record));
        });
    });
    settle(&wb, cx);
    assert_eq!(sent(&wb, cx), [], "read once");
    assert!(cx.debug_bounds("folder-no-1").is_some());
    assert_eq!(cx.debug_bounds("folder-later-1"), None);
    read_it(cx);
    click(cx, "folder-yes-1");
    let yes = Call::FolderAnswer {
        project_id: 1,
        path: Some("/w".into()),
        driver: clerse_protocol::Driver::Claude,
        answer: FolderChoice::Yes,
        seen: Some("ab".into()),
    };
    assert_eq!(sent(&wb, cx), [yes]);
}

#[gpui::test]
fn the_words_that_wait_for_the_answer_stand_over_the_box_and_come_back_to_it(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = asked(cx);
    let waits =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).queue.clone());
    assert_eq!(waits(cx), ["go"]);
    assert!(cx.debug_bounds("queue-edit").is_some());
    assert!(cx.debug_bounds("queue-clear").is_none());
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(box_text(&wb, cx), "go");
    assert!(waits(cx).is_empty(), "once, in the box");
    assert!(cx.debug_bounds("folder-yes-1").is_none());
}

#[gpui::test]
fn edit_takes_the_words_back_from_the_folders_question(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx);
    click(cx, "queue-edit");
    assert_eq!(box_text(&wb, cx), "go");
    let left = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).queue.clone());
    assert!(left.is_empty(), "{left:?}");
}

#[gpui::test]
fn every_message_that_waits_for_the_answer_has_a_row(cx: &mut TestAppContext) {
    let (wb, cx) = asked(cx);
    assert_eq!(super::held::tray_rows(cx), (1, false));
    cx.simulate_input("and more");
    cx.simulate_keystrokes("enter");
    let more = sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let why = RpcError::folder_question(Driver::Claude, "/w", "ask");
            assert_eq!(l.model.on_response(&more[0], Err(why)), []);
            l.dirty = true;
        });
    });
    assert_eq!(super::held::tray_rows(cx), (2, false));
}
