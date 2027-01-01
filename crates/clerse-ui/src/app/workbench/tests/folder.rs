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

fn windows_that_ask(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<WinId> {
    wb.read_with(cx, |t, _| {
        let windows = t.scene.windows.iter();
        let asks = windows.flat_map(|w| {
            let crate::canvas::scene::Body::Thread { items, .. } = &w.body else {
                return vec![];
            };
            let folder = |i: &&_| matches!(i, crate::canvas::scene::Item::Folder { .. });
            items.iter().filter(folder).map(|_| w.id).collect()
        });
        asks.collect()
    })
}

fn send_again(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let mut first = node(5, Some(2), Role::User);
    first.content.replaced = true;
    let mut again = node(7, Some(2), Role::User);
    again.content.resend_of = Some(5);
    for node in [first, again, node(8, Some(7), Role::Assistant)] {
        let now = Event::NodeUpdated { node };
        incoming(wb, cx, Incoming::msg(ServerMsg::event(now)));
    }
    settle(wb, cx);
}

#[gpui::test]
fn a_helpers_folder_question_stays_in_its_window_when_the_message_is_sent_again(
    cx: &mut TestAppContext,
) {
    let (driver, path) = (Driver::Antigravity, Some("/lib".to_owned()));
    let helper = clerse_protocol::Agent {
        account_id: Some(1),
        asks_folder: true,
        asks_about: Some(clerse_protocol::FolderAsked {
            driver,
            path: "/lib".into(),
        }),
        ..agent(10, 6, "Docs")
    };
    let record = json!({"project_id": 1, "driver": driver, "path": "/lib", "seen": "ab",
        "files": ["AGENTS.md"], "found": [], "problems": []});
    let (wb, cx) = open_answered(Call::AgentList { node_id: 1 }, json!([helper]), cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let reply = [
            node(5, Some(2), Role::User),
            node(6, Some(5), Role::Assistant),
        ];
        l.model.nodes.extend(reply);
        let get = Call::FolderGet {
            project_id: 1,
            path: path.clone(),
            driver,
        };
        l.model.on_response(&get, Ok(record));
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(windows_that_ask(&wb, cx), [1]);
    send_again(&wb, cx);
    assert_eq!(windows_that_ask(&wb, cx), [1], "sent again");
    read_it(cx);
    assert_eq!(sent(&wb, cx), [], "only a click answers");
    click(cx, "folder-yes-1");
    let yes = Call::FolderAnswer {
        project_id: 1,
        path,
        driver,
        answer: FolderChoice::Yes,
        seen: Some("ab".into()),
    };
    assert_eq!(sent(&wb, cx), [yes]);
    let selected = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
    assert_eq!(selected, Some(8), "the reply that stands there");
}

#[gpui::test]
fn a_press_on_a_helpers_permission_card_selects_its_chat_when_the_message_was_sent_again(
    cx: &mut TestAppContext,
) {
    let helper = clerse_protocol::Agent {
        account_id: Some(1),
        ..agent(10, 6, "Docs")
    };
    let (wb, cx) = open_answered(Call::AgentList { node_id: 1 }, json!([helper]), cx);
    let reply = node(6, Some(5), Role::Assistant);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.nodes.push(reply));
    send_again(&wb, cx);
    let ask = PermissionRequest {
        node_id: 6,
        agent_id: Some(10),
        ..permission("p1", 1)
    };
    let asks = Event::ControlRequest(ask);
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(asks)));
    settle(&wb, cx);
    wb.update(cx, |t, cx| t.click_window(1, None, cx));
    cx.run_until_parked();
    let selected = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
    assert_eq!(selected, Some(8));
}

fn cleared_with_a_docked_branch(
    helper: clerse_protocol::Agent,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_answered(Call::AgentList { node_id: 1 }, json!([helper]), cx);
    let cleared = Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(cleared)));
    let mut docked = heads_branch(node(7, Some(6), Role::User));
    docked.content.docked = true;
    let new = [
        node(5, Some(2), Role::User),
        node(6, Some(5), Role::Assistant),
        docked,
        node(8, Some(7), Role::Assistant),
        node(9, Some(6), Role::User),
        node(11, Some(9), Role::Assistant),
    ];
    for mut node in new {
        node.content.session_epoch = 1;
        node.content.text = format!("text {}", node.id);
        let now = Event::NodeCreated { node };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(now)));
    }
    settle(&wb, cx);
    sent(&wb, cx);
    (wb, cx)
}

fn last_row(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (usize, Option<NodeId>) {
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let crate::canvas::scene::Body::Thread { items, .. } = &w.body else {
            panic!("a chat")
        };
        let last = items.len() - 1;
        let of = &t.live_ref().unwrap().node_of_item;
        (last, of.get(&(1, last)).copied())
    })
}

fn helper_asks(wb: &Entity<Workbench>, cx: &mut VisualTestContext, reply: NodeId) -> usize {
    let ask = PermissionRequest {
        node_id: reply,
        agent_id: Some(10),
        ..permission("p1", 1)
    };
    let asks = Event::ControlRequest(ask);
    incoming(wb, cx, Incoming::msg(ServerMsg::event(asks)));
    settle(wb, cx);
    let (card, _) = last_row(wb, cx);
    wb.read_with(cx, |t, _| {
        let asked = &t.live_ref().unwrap().request_of_item;
        assert_eq!(asked.get(&(1, card)).map(String::as_str), Some("p1"));
    });
    card
}

fn asks_about_a_folder(reply: NodeId) -> clerse_protocol::Agent {
    clerse_protocol::Agent {
        account_id: Some(1),
        asks_folder: true,
        asks_about: Some(clerse_protocol::FolderAsked {
            driver: Driver::Antigravity,
            path: "/lib".into(),
        }),
        ..agent(10, reply, "Docs")
    }
}

fn its_question_is_read(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> usize {
    let driver = Driver::Antigravity;
    let record = json!({"project_id": 1, "driver": driver, "path": "/lib", "seen": "ab",
        "files": ["AGENTS.md"], "found": [], "problems": []});
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let get = Call::FolderGet {
            project_id: 1,
            path: Some("/lib".into()),
            driver,
        };
        l.model.on_response(&get, Ok(record));
        l.dirty = true;
    });
    settle(wb, cx);
    assert_eq!(windows_that_ask(wb, cx), [1]);
    last_row(wb, cx).0
}

fn presses_select_what_stands_there(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    card: usize,
) {
    use clerse_theme::components::AttemptsHit;
    let at = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            (l.line_in(1), l.model.selected)
        })
    };
    wb.update(cx, |t, cx| t.click_window(1, Some(card), cx));
    settle(wb, cx);
    assert_eq!(at(cx), (1, Some(11)), "the chat's own line");
    wb.update(cx, |t, cx| {
        let counters = &t.live_ref().unwrap().counters_of;
        let (&(win, item), _) = counters.iter().next().unwrap();
        t.step_version(win, item, 0, AttemptsHit::Next, cx);
    });
    settle(wb, cx);
    assert_eq!(at(cx), (7, Some(8)), "the branch in its place");
    let (card, _) = last_row(wb, cx);
    for item in [None, Some(card)] {
        wb.update(cx, |t, cx| t.click_window(1, item, cx));
        settle(wb, cx);
        assert_eq!(at(cx), (7, Some(8)), "a press on {item:?}");
    }
}

#[gpui::test]
fn a_press_on_a_helpers_permission_card_selects_what_stands_there_after_a_clear(
    cx: &mut TestAppContext,
) {
    let helper = clerse_protocol::Agent {
        account_id: Some(1),
        ..agent(10, 2, "Docs")
    };
    let (wb, cx) = cleared_with_a_docked_branch(helper, cx);
    let card = helper_asks(&wb, cx, 2);
    presses_select_what_stands_there(&wb, cx, card);
    read_it(cx);
    sent(&wb, cx);
    super::requests::click_decision_of(&wb, cx, "p1", "y");
    let yes = ("p1".to_string(), Decision::Allow);
    assert_eq!(responses(&sent(&wb, cx)), [yes], "its button answers");
}

#[gpui::test]
fn a_press_on_a_helpers_folder_question_selects_what_stands_there_after_a_clear(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = cleared_with_a_docked_branch(asks_about_a_folder(2), cx);
    let card = its_question_is_read(&wb, cx);
    presses_select_what_stands_there(&wb, cx, card);
    read_it(cx);
    click(cx, "folder-yes-1");
    let yes = |c: &Call| matches!(c, Call::FolderAnswer { .. });
    assert!(sent(&wb, cx).iter().any(yes), "its button answers");
}

#[gpui::test]
fn a_press_on_the_question_of_a_message_sent_before_a_clear_selects_what_stands_there(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = cleared_with_a_docked_branch(agent(10, 2, "Docs"), cx);
    let send = Call::TurnSend {
        node_id: 2,
        prompt: "go".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    let record = json!({"project_id": 1, "seen": "ab", "files": [".mcp.json"], "found": [],
        "problems": []});
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let why = RpcError::folder_question(Driver::Claude, "/w", "ask");
        let get = l.model.on_response(&send, Err(why));
        l.model.on_response(&get[0], Ok(record));
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(windows_that_ask(&wb, cx), [1]);
    let (card, _) = last_row(&wb, cx);
    presses_select_what_stands_there(&wb, cx, card);
}

fn times(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(usize, NodeId)> {
    wb.read_with(cx, |t, _| {
        let times = t.live_ref().unwrap().turn_times().remove(&1);
        let times = times.unwrap_or_default();
        times.iter().map(|t| (t.item, t.node)).collect()
    })
}

#[gpui::test]
fn the_time_stays_under_its_reply_when_the_card_of_a_helper_follows(cx: &mut TestAppContext) {
    for (sent_again, reply, folder) in [(true, 8, false), (false, 6, false), (false, 6, true)] {
        let helper = match folder {
            true => asks_about_a_folder(6),
            false => clerse_protocol::Agent {
                account_id: Some(1),
                ..agent(10, 6, "Docs")
            },
        };
        let (wb, cx) = open_answered(Call::AgentList { node_id: 1 }, json!([helper]), cx);
        let nodes = [
            node(5, Some(2), Role::User),
            node(6, Some(5), Role::Assistant),
        ];
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.nodes.extend(nodes);
            l.dirty = true;
        });
        if sent_again {
            send_again(&wb, cx);
        }
        let mut done = wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            m.message(reply).unwrap().clone()
        });
        done.content.text = "Done".into();
        done.content.finished_at = Some(done.created_at + 4_200);
        let now = Event::NodeUpdated { node: done };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(now)));
        settle(&wb, cx);
        let (row, of) = last_row(&wb, cx);
        assert_eq!(of, Some(reply));
        assert_eq!(times(&wb, cx), [(row, reply)]);
        let card = match folder {
            true => its_question_is_read(&wb, cx),
            false => helper_asks(&wb, cx, 6),
        };
        assert_eq!(card, row + 1);
        let why = format!("sent again: {sent_again}, about a folder: {folder}");
        assert_eq!(times(&wb, cx), [(row, reply)], "{why}");
    }
}

#[gpui::test]
fn a_message_that_waits_for_the_folder_asks_only_where_it_stands(cx: &mut TestAppContext) {
    let none: [clerse_protocol::Agent; 0] = [];
    for (from, asks) in [(6, vec![]), (8, vec![1])] {
        let (wb, cx) = open_answered(Call::AgentList { node_id: 1 }, json!(none), cx);
        let reply = node(6, Some(5), Role::Assistant);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.nodes.push(reply));
        send_again(&wb, cx);
        let send = Call::TurnSend {
            node_id: from,
            prompt: "go".into(),
            options: Default::default(),
            attachments: vec![],
            goes_on: true,
        };
        let record = json!({"project_id": 1, "seen": "ab", "files": [".mcp.json"], "found": [],
            "problems": []});
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let why = RpcError::folder_question(Driver::Claude, "/w", "ask");
            let get = l.model.on_response(&send, Err(why));
            l.model.on_response(&get[0], Ok(record));
            l.dirty = true;
        });
        settle(&wb, cx);
        assert_eq!(windows_that_ask(&wb, cx), asks, "sent from {from}");
    }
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
