use super::side::{open_answered, settle, tabs};
use super::*;
use crate::state::side_windows::{SideKey, SideKind};
use clerse_model::test_support::shell;
use clerse_protocol::{
    Agent, NodeStatus, PermissionMode, Shell, ShellOutput, ShellStatus, ToolCall, ToolKind,
};

const CHAT: SideKey = SideKey {
    kind: SideKind::Shells,
    owner: 1,
};

pub(super) fn open_with(
    shells: Vec<Shell>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_answered(Call::ShellList { node_id: 1 }, json!(shells), cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[1].content.tools = (shells.iter())
            .map(|s| ToolCall {
                id: s.tool_call_id.clone(),
                name: "Bash".into(),
                kind: ToolKind::Command,
                input: json!({"command": s.command}),
                result: Some("runs".into()),
                ..Default::default()
            })
            .collect();
        l.dirty = true;
    });
    settle(&wb, cx);
    (wb, cx)
}

fn answer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, from: u64, text: &str) {
    let end = from + text.len() as u64;
    let out = ShellOutput {
        from,
        end,
        text: text.into(),
    };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let call = Call::ShellOutput { shell_id: 3, from };
        l.model.on_response(&call, Ok(json!(out)));
        l.dirty = true;
    });
    settle(wb, cx);
}

#[gpui::test]
fn a_press_on_stop_never_ends_on_the_next_command(cx: &mut TestAppContext) {
    use super::requests::{let_go_on, press_on};
    let run = |id| shell(id, ShellStatus::Running);
    let (wb, cx) = open_with(vec![run(3), run(4)], cx);
    super::side::open_list(&wb, cx, CHAT);
    sent(&wb, cx);
    let place = |cx: &mut VisualTestContext, sel| cx.debug_bounds(sel).expect(sel);
    let mut stops = ["side-stop-3", "side-stop-4"];
    stops.sort_by_key(|s| (place(cx, s).origin.y / px(1.)) as i32);
    let [upper, lower] = stops;
    let at = place(cx, upper).center();
    press_on(cx, upper);
    let ended = if upper == "side-stop-3" { 3 } else { 4 };
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let shell = shell(ended, ShellStatus::Stopped);
        l.model.apply(Event::ShellUpdated { shell });
        l.dirty = true;
    });
    settle(&wb, cx);
    assert!(
        place(cx, lower).contains(&at),
        "it stands in the other one's place"
    );
    let_go_on(cx, lower);
    assert_eq!(sent(&wb, cx), []);
}

#[gpui::test]
fn closing_the_window_sends_no_stop(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![shell(3, ShellStatus::Running)], cx);
    click_on(cx, "tool-1-1-0");
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), None);
    click_on(cx, "tool-output-1-1-0");
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), Some((vec![3], 3)));
    let read = |from| Call::ShellOutput { shell_id: 3, from };
    assert!(sent(&wb, cx).contains(&read(0)));
    answer(&wb, cx, 0, "one\ntwo\n");
    assert_eq!(sent(&wb, cx), [], "not at once: it runs");
    wb.update(cx, super::super::Workbench::tick_shells);
    assert_eq!(sent(&wb, cx), [read(8)]);
    click_on(cx, "shell-stop");
    assert_eq!(sent(&wb, cx), [Call::ShellStop { shell_id: 3 }]);
    let win = crate::chat::side::side_win(SideKind::Shells, 3);
    wb.update(cx, |t, cx| {
        t.side_event(win, crate::chat::window::SideHit::Close, cx);
    });
    settle(&wb, cx);
    assert_eq!(tabs(&wb, cx, CHAT), None);
    let stops = |c: &Call| matches!(c, Call::ShellStop { .. });
    assert!(!sent(&wb, cx).iter().any(stops));
}

#[gpui::test]
fn scrolled_up_it_stays_and_counts_new_lines(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![shell(3, ShellStatus::Running)], cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 3, cx));
    settle(&wb, cx);
    let text: String = (0..200).map(|i| format!("line {i}\n")).collect();
    answer(&wb, cx, 0, &text);
    assert!(cx.debug_bounds("shell-end").is_none(), "it follows");
    let win = crate::chat::side::side_win(SideKind::Shells, 3);
    let view = wb.read_with(cx, |t, _| t.windows[&win].clone());
    let at = |cx: &mut VisualTestContext| view.read_with(cx, |w, _| w.scroll.offset().y);
    let end = at(cx);
    assert!(end < px(0.));
    view.update(cx, |w, cx| {
        w.scroll.set_offset(gpui::point(px(0.), end + px(100.)));
        w.follow_tail = false;
        cx.notify();
    });
    settle(&wb, cx);
    assert!(cx.debug_bounds("shell-end").is_some());
    wb.update(cx, super::super::Workbench::tick_shells);
    answer(&wb, cx, text.len() as u64, "a\nb\nc\n");
    assert!((at(cx) - end - px(100.)).abs() < px(1.), "it stays");
    let (label, came) = view.read_with(cx, |w, _| (w.to_end_label(), at_end(w)));
    assert_eq!(
        (label.as_deref(), came),
        (Some("\u{2193} 3 new lines"), false)
    );
    click_on(cx, "shell-end");
    settle(&wb, cx);
    assert!(cx.debug_bounds("shell-end").is_none());
    assert!(view.read_with(cx, |w, _| at_end(w)));
}

fn at_end(w: &crate::chat::window::ThreadWindow) -> bool {
    (w.scroll.offset().y + w.scroll.max_offset().y).abs() < px(1.)
}

#[gpui::test]
fn tell_claude_is_said_once_and_its_message_is_not_drawn(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![shell(3, ShellStatus::Done)], cx);
    let users = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!()
            };
            (items.iter())
                .filter(|i| matches!(i, Item::User { .. }))
                .count()
        })
    };
    let before = users(cx);
    click_on(cx, "tell-3");
    assert_eq!(sent(&wb, cx), [Call::ShellTell { shell_id: 3 }]);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let told = Shell {
            told: true,
            ..shell(3, ShellStatus::Done)
        };
        l.model.apply(Event::ShellUpdated { shell: told });
        let mut user = node(9, Some(2), Role::User);
        user.content.text = "The background command ended.".into();
        user.content.shell_id = Some(3);
        l.model.apply(Event::NodeCreated { node: user });
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(users(cx), before);
    let told = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        matches!(&w.body, Body::Thread { items, .. }
            if items.iter().any(|i| matches!(i, Item::ShellEnded { told: true, .. })))
    });
    assert!(told, "the button is a word now");
    wb.update_in(cx, |t, w, cx| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        let mut reply = node(10, Some(9), Role::Assistant);
        reply.content.text = "Good.".into();
        l.model.apply(Event::NodeCreated { node: reply });
        l.model.select(Some(10));
        t.model_key("k", false, w, cx);
        assert_ne!(t.live_ref().unwrap().model.selected, Some(9));
    });
}

#[gpui::test]
fn a_command_with_the_old_rights_can_be_stopped_in_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![shell(3, ShellStatus::Running)], cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let accounts = json!(crate::fixtures::accounts());
        l.model.on_response(&Call::AccountList {}, Ok(accounts));
        l.model.nodes[0].content.permission_mode = Some(PermissionMode::Bypass);
        for n in &mut l.model.nodes {
            n.account_id = 4;
        }
        let mode = PermissionMode::Bypass;
        l.model.apply(Event::ChatModeUpdated {
            node_id: 1,
            mode,
            bypass_cli: None,
        });
        l.dirty = true;
    });
    settle(&wb, cx);
    assert!(cx.debug_bounds("rights-stop-3").is_none());
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mode = PermissionMode::Auto;
        l.model.apply(Event::ChatModeUpdated {
            node_id: 1,
            mode,
            bypass_cli: None,
        });
        l.dirty = true;
    });
    settle(&wb, cx);
    sent(&wb, cx);
    click_on(cx, "rights-stop-3");
    assert_eq!(sent(&wb, cx), [Call::ShellStop { shell_id: 3 }]);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let shell = shell(3, ShellStatus::Stopped);
        l.model.apply(Event::ShellUpdated { shell });
        l.dirty = true;
    });
    settle(&wb, cx);
    assert!(cx.debug_bounds("rights-stop-3").is_none(), "it is over");
}

fn asks(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.shell_ask.is_some())
}

fn ask_to_delete(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let there = Shell {
        parent_node_id: 4,
        ..shell(7, ShellStatus::Running)
    };
    let (wb, cx) = open_with(vec![shell(3, ShellStatus::Running), there], cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let restore = vec![Call::NodeRestore { node_id: 3 }];
            let delete = vec![Call::NodeDelete { node_id: 3 }];
            let calls = l.model.act("branch", delete, restore);
            l.send_all(calls);
        });
    });
    sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| {
        t.model_key("u", false, w, cx);
    });
    settle(&wb, cx);
    assert_eq!(sent(&wb, cx), [], "nothing before the answer");
    assert!(asks(&wb, cx) && cx.debug_bounds("question-sheet").is_some());
    (wb, cx)
}

#[gpui::test]
fn a_branch_with_running_shells_asks_before_it_goes(cx: &mut TestAppContext) {
    let gone = Call::NodeDelete { node_id: 3 };
    let (wb, cx) = ask_to_delete(cx);
    cx.simulate_keystrokes("escape");
    settle(&wb, cx);
    assert!(!asks(&wb, cx));
    assert_eq!(sent(&wb, cx), [], "the branch stays, and so does the step");
    wb.update_in(cx, |t, w, cx| {
        t.model_key("u", false, w, cx);
    });
    settle(&wb, cx);
    click_on(cx, "shells-leave");
    assert_eq!(sent(&wb, cx), [gone]);
}

#[gpui::test]
fn the_shells_question_keeps_the_keys_from_the_canvas(cx: &mut TestAppContext) {
    let (wb, cx) = ask_to_delete(cx);
    let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan);
    let before = pan(cx);
    cx.simulate_keystrokes("shift-h space");
    settle(&wb, cx);
    assert_eq!(pan(cx), before);
    assert!(wb.read_with(cx, |t, _| !t.space_held));
    assert!(asks(&wb, cx));
}

#[gpui::test]
fn its_running_shells_are_stopped_when_the_user_says_so(cx: &mut TestAppContext) {
    let (wb, cx) = ask_to_delete(cx);
    click_on(cx, "shells-stop");
    let stop = Call::ShellStop { shell_id: 7 };
    assert_eq!(
        sent(&wb, cx),
        [stop, Call::NodeDelete { node_id: 3 }],
        "only the branch's"
    );
}

fn agent(id: i64, parent: i64, status: &str) -> Agent {
    serde_json::from_value(json!({"id": id, "project_id": 1, "chat_id": 1,
        "parent_node_id": parent, "tool_call_id": format!("t{id}"), "description": "Count",
        "status": status, "tool_call_count": 0, "started_at": 1}))
    .unwrap()
}

fn helper(id: i64, parent: i64, status: &str) -> Agent {
    Agent {
        account_id: Some(4),
        ..agent(id, parent, status)
    }
}

fn counted(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> usize {
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread {
            composer: Composer::Full { agents, .. },
            ..
        } = &w.body
        else {
            panic!()
        };
        agents.all()
    })
}

#[gpui::test]
fn after_a_codex_reply_the_empty_box_still_stops_its_helper(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![], cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let accounts = json!(crate::fixtures::accounts());
        l.model.on_response(&Call::AccountList {}, Ok(accounts));
        for n in &mut l.model.nodes {
            n.account_id = 4;
        }
        for agent in [
            helper(1, 2, "running"),
            helper(2, 2, "done"),
            helper(3, 4, "running"),
            agent(4, 2, "running"),
        ] {
            l.model.apply(Event::AgentUpdated { agent });
        }
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(counted(&wb, cx), 1);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let agent = helper(3, 4, "done");
        l.model.apply(Event::AgentUpdated { agent });
        l.dirty = true;
    });
    settle(&wb, cx);
    sent(&wb, cx);
    click_on(cx, "composer-stop");
    assert_eq!(sent(&wb, cx), [Call::TurnCancel { node_id: Some(2) }]);
}

#[gpui::test]
fn a_running_reply_counts_a_helper_of_an_earlier_session(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![], cx);
    let message = node(9, Some(2), Role::User);
    let mut reply = node(10, Some(9), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    reply.claude_session_id = Some("b".into());
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[1].claude_session_id = Some("a".into());
        for node in [message, reply] {
            l.model.apply(Event::NodeCreated { node });
        }
        for agent in [helper(1, 2, "running"), agent(2, 2, "running")] {
            l.model.apply(Event::AgentUpdated { agent });
        }
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(counted(&wb, cx), 1);
}

#[gpui::test]
fn a_docked_branch_stops_its_own_helpers_and_not_the_chats(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![], cx);
    let change = |cx: &mut VisualTestContext, f: &dyn Fn(&mut crate::chat::live::Live)| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            f(l);
            l.dirty = true;
        });
        settle(&wb, cx);
    };
    let runs = |l: &mut crate::chat::live::Live, agent| {
        l.model.apply(Event::AgentUpdated { agent });
    };
    change(cx, &|l| {
        l.model.nodes[2].content.docked = true;
        l.ui.dock_pick.insert(1, 3);
        l.model.select(Some(4));
        runs(l, helper(1, 2, "running"));
    });
    assert_eq!(counted(&wb, cx), 0);
    assert!(cx.debug_bounds("composer-stop").is_none());

    change(cx, &|l| {
        l.model.nodes[2].content.window_session_epoch = Some(1);
    });
    assert_eq!(counted(&wb, cx), 0, "the branch was cleared");

    change(cx, &|l| {
        l.model.nodes[2].content.window_session_epoch = None;
        l.model.nodes[2].content.replaced = true;
        let mut again = node(9, Some(2), Role::User);
        again.content.resend_of = Some(3);
        for node in [again, node(10, Some(9), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node });
        }
        l.model.select(Some(10));
        runs(l, helper(2, 4, "running"));
        runs(l, helper(3, 10, "running"));
    });
    assert_eq!(counted(&wb, cx), 2, "both attempts are the branch's");
    sent(&wb, cx);
    click_on(cx, "composer-stop");
    assert_eq!(sent(&wb, cx), [Call::TurnCancel { node_id: Some(10) }]);

    change(cx, &|l| {
        l.ui.dock_pick.clear();
        l.model.select(Some(2));
    });
    assert_eq!(counted(&wb, cx), 1, "the chat's own");
}

#[gpui::test]
fn after_a_retry_the_stop_still_counts_the_helpers_of_the_old_replies(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![], cx);
    let mut again = node(11, None, Role::User);
    again.content.resend_of = Some(1);
    let mut reply = node(12, Some(11), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let later = [
            node(9, Some(2), Role::User),
            node(10, Some(9), Role::Assistant),
        ];
        l.model.nodes[0].content.replaced = true;
        for node in later.into_iter().chain([again, reply.clone()]) {
            l.model.apply(Event::NodeCreated { node });
        }
        for agent in [
            helper(1, 2, "running"),
            helper(2, 10, "running"),
            helper(3, 4, "running"),
            agent(4, 2, "running"),
        ] {
            l.model.apply(Event::AgentUpdated { agent });
        }
        l.model.select(Some(12));
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(counted(&wb, cx), 2, "while the retry runs");
    reply.status = NodeStatus::Done;
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.apply(Event::NodeUpdated { node: reply });
        let agent = helper(3, 4, "done");
        l.model.apply(Event::AgentUpdated { agent });
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(counted(&wb, cx), 2, "once it is over");
    sent(&wb, cx);
    click_on(cx, "composer-stop");
    assert_eq!(sent(&wb, cx), [Call::TurnCancel { node_id: Some(12) }]);
}

#[gpui::test]
fn a_turn_claude_started_has_a_quiet_line_and_its_stop_names_the_agents(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![], cx);
    let mut message = node(9, Some(2), Role::User);
    message.content.text = "Agent \u{201c}Count\u{201d} finished".into();
    message.content.woken = true;
    let mut reply = node(10, Some(9), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for agent in [
            agent(1, 2, "done"),
            agent(2, 2, "running"),
            agent(3, 2, "running"),
            agent(4, 99, "running"),
        ] {
            l.model.apply(Event::AgentUpdated { agent });
        }
        for node in [message, reply] {
            l.model.apply(Event::NodeCreated { node });
        }
        l.dirty = true;
    });
    settle(&wb, cx);
    wb.update(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, composer } = &w.body else {
            panic!()
        };
        let line = Item::Woken("Agent \u{201c}Count\u{201d} finished".into());
        assert!(items.contains(&line), "{items:?}");
        assert!(matches!(composer, Composer::Full { agents, .. } if agents.all() == 2));
        let l = t.live_mut().unwrap();
        assert!(l.model.retry(9).is_empty());
        assert!(l.model.status.contains("by itself"));
    });
}

#[gpui::test]
fn output_that_cannot_be_read_is_said_and_not_shown_as_none(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(vec![shell(3, ShellStatus::Running)], cx);
    wb.update(cx, |t, cx| t.open_side(CHAT, 3, cx));
    settle(&wb, cx);
    assert!(cx.debug_bounds("reply-quiet").is_none());
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let call = Call::ShellOutput {
            shell_id: 3,
            from: 0,
        };
        let why = format!("the output could not be read: {}", "why\n".repeat(10));
        let e = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Internal, why);
        l.model.on_response(&call, Err(e));
        l.dirty = true;
    });
    settle(&wb, cx);
    let said = cx.debug_bounds("reply-quiet").expect("it is said");
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let as_large_as_the_output = px(10. * clerse_theme::tokens::TYPE_LABEL * 1.45 * zoom);
    assert!(said.size.height >= as_large_as_the_output, "{said:?}");
    answer(&wb, cx, 0, "one\n");
    assert!(cx.debug_bounds("reply-quiet").is_none());
}
