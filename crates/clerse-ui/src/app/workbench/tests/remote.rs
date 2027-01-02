use super::composer::open_empty;
use super::side::{open_answered, settle};
use super::slash_wipe::above_the_box;
use super::tips::hover_shows;
use super::unsent::select;
use super::*;
use crate::chat::slash::{SEND_FIRST, SuggestBody};
use clerse_protocol::{
    ChatRemoteControl, ErrorCode, Node, NodeStatus, PermissionMode, RemoteControl, RpcError,
};
use clerse_theme::components::{RemoteLook, SuggestKind};

const LINK: &str = "https://claude.ai/code/session_01AbCdEfGhIjKlMnOpQrStUv";
pub(super) const CODEX: i64 = 4;
const ANTIGRAVITY: i64 = 3;

fn connected() -> RemoteControl {
    RemoteControl::Connected { url: LINK.into() }
}

fn lost(for_good: bool) -> RemoteControl {
    RemoteControl::Lost {
        reason: "Claude Code says \u{201c}reconnecting\u{201d}".into(),
        for_good,
    }
}

fn failed() -> RemoteControl {
    RemoteControl::Failed {
        reason: "Claude Code 2.1.358 could not switch remote control on: no".into(),
    }
}

fn chat(node_id: NodeId, remote_control: RemoteControl) -> ChatRemoteControl {
    ChatRemoteControl {
        node_id,
        remote_control,
    }
}

fn told(wb: &Entity<Workbench>, cx: &mut VisualTestContext, head: NodeId, now: RemoteControl) {
    let chat = chat(head, now);
    let event = Event::ChatRemoteControlUpdated { chat };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
}

fn answers(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    result: Result<serde_json::Value, RpcError>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let calls = l.model.on_response(call, result);
            l.send_all(calls);
            l.dirty = true;
        });
    });
    draw(cx);
}

fn switch(node_id: NodeId, enabled: bool) -> Call {
    Call::ChatRemoteControl { node_id, enabled }
}

fn get(node_id: NodeId) -> Call {
    Call::ChatGetRemoteControl { node_id }
}

fn remote_calls(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent_all(wb, cx);
    calls.retain(|c| {
        matches!(
            c,
            Call::ChatRemoteControl { .. } | Call::ChatGetRemoteControl { .. }
        )
    });
    calls
}

fn turns(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = goes_out(wb, cx);
    calls.retain(|c| !matches!(c, Call::ChatCommands { .. }));
    calls
}

fn open_chat(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let of = chat(1, RemoteControl::Off);
    let (wb, cx) = open_answered(get(1), json!(of), cx);
    cx.update(|w, _| w.activate_window());
    remote_calls(&wb, cx);
    (wb, cx)
}

fn shows(cx: &mut VisualTestContext, sel: &'static str) -> bool {
    cx.debug_bounds(sel).is_some()
}

fn popup(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<WinId> {
    wb.read_with(cx, |t, _| t.remote_owner())
}

fn look(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Option<RemoteLook> {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == win)?;
        w.remote?.look
    })
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

fn type_and_enter(cx: &mut VisualTestContext, typed: &str) {
    cx.simulate_keystrokes("enter");
    cx.simulate_input(typed);
    cx.simulate_keystrokes("enter");
}

pub(super) fn account_of(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    (win, line, account): (NodeId, WinId, i64),
) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in l.model.nodes.iter_mut().filter(|n| win == 1 || n.id >= win) {
            n.account_id = account;
        }
        l.dirty = true;
        let options = clerse_protocol::TurnOptions {
            account_id: Some(account),
            ..Default::default()
        };
        t.controls.pick_again(line, options);
    });
    settle(wb, cx);
}

#[gpui::test]
fn the_command_opens_the_popup_and_sends_nothing(cx: &mut TestAppContext) {
    for typed in ["/remote-control", "/rc", "/remote"] {
        let (wb, cx) = open_chat(cx);
        turns(&wb, cx);
        type_and_enter(cx, typed);
        settle(&wb, cx);
        assert_eq!(turns(&wb, cx), [], "{typed}");
        assert_eq!(popup(&wb, cx), Some(1), "{typed}");
        assert_eq!(box_text(&wb, cx), "", "{typed}");
        assert!(!wb.read_with(cx, |t, _| t.in_box), "{typed}");
        assert!(shows(cx, "remote-popup"), "{typed}");

        type_and_enter(cx, typed);
        assert_eq!(popup(&wb, cx), Some(1), "{typed} again leaves it open");
    }
}

#[gpui::test]
fn the_command_in_a_branch_opens_the_popup_of_the_branch(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    select(&wb, cx, 4);
    type_and_enter(cx, "/rc");
    assert_eq!(popup(&wb, cx), Some(3));
    settle(&wb, cx);
    assert_eq!(remote_calls(&wb, cx), []);
    answers(&wb, cx, &get(3), Ok(json!(chat(3, RemoteControl::Off))));
    click_on(cx, "remote-switch");
    assert_eq!(remote_calls(&wb, cx), [switch(3, true)]);
}

#[gpui::test]
fn the_popup_switches_on_and_shows_the_code_only_while_connected(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    click_on(cx, "remote-1");
    settle(&wb, cx);
    click_on(cx, "remote-switch");
    click_on(cx, "remote-switch");
    assert_eq!(
        remote_calls(&wb, cx),
        [switch(1, true)],
        "one is on its way"
    );
    let on = json!(chat(1, RemoteControl::Connecting));
    answers(&wb, cx, &switch(1, true), Ok(on));
    assert_eq!(look(&wb, cx, 1), Some(RemoteLook::Connecting));
    assert!(!shows(cx, "remote-qr"));
    for (now, code) in [
        (connected(), true),
        (lost(false), false),
        (connected(), true),
        (lost(true), false),
        (failed(), false),
        (RemoteControl::Unknown, false),
        (RemoteControl::Off, false),
    ] {
        let of = format!("{now:?}");
        told(&wb, cx, 1, now);
        assert_eq!(shows(cx, "remote-qr"), code, "{of}");
        assert_eq!(shows(cx, "remote-link"), code, "{of}");
        assert_eq!(shows(cx, "remote-copy"), code, "{of}");
    }
}

#[gpui::test]
fn the_switch_of_each_state_does_what_it_says(cx: &mut TestAppContext) {
    for (now, on) in [
        (RemoteControl::Off, true),
        (RemoteControl::Connecting, false),
        (connected(), false),
        (lost(false), false),
        (lost(true), true),
        (failed(), true),
        (RemoteControl::Unknown, false),
    ] {
        let (wb, cx) = open_chat(cx);
        let of = format!("{now:?}");
        told(&wb, cx, 1, now);
        click_on(cx, "remote-1");
        settle(&wb, cx);
        click_on(cx, "remote-switch");
        assert_eq!(remote_calls(&wb, cx), [switch(1, on)], "{of}");
    }
}

#[gpui::test]
fn the_mark_stays_and_one_click_on_it_switches_off(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    assert!(!shows(cx, "remote-end-1"));
    told(&wb, cx, 1, connected());
    settle(&wb, cx);
    assert_eq!(popup(&wb, cx), None);
    click_on(cx, "remote-end-1");
    assert_eq!(remote_calls(&wb, cx), [switch(1, false)]);
    assert_eq!(popup(&wb, cx), None);
    assert_eq!(look(&wb, cx, 1), Some(RemoteLook::Connected), "not yet off");

    let off = json!(chat(1, RemoteControl::Off));
    told(&wb, cx, 1, RemoteControl::Off);
    answers(&wb, cx, &switch(1, false), Ok(off));
    assert_eq!(remote_calls(&wb, cx), [get(1)]);
    assert_eq!(look(&wb, cx, 1), Some(RemoteLook::Off));
    settle(&wb, cx);
    assert!(!shows(cx, "remote-end-1"));
}

#[gpui::test]
fn an_off_answered_late_does_not_hide_that_it_is_on_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    told(&wb, cx, 1, connected());
    settle(&wb, cx);
    click_on(cx, "remote-end-1");
    told(&wb, cx, 1, RemoteControl::Off);
    told(&wb, cx, 1, connected());
    let off = json!(chat(1, RemoteControl::Off));
    answers(&wb, cx, &switch(1, false), Ok(off));
    assert_eq!(look(&wb, cx, 1), Some(RemoteLook::Connected));
}

#[gpui::test]
fn the_mark_says_how_it_stands(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    let tip = "text-tip: Remote control: your phone can read and answer this chat";
    told(&wb, cx, 1, connected());
    settle(&wb, cx);
    assert!(hover_shows(cx, "remote-1", tip));
}

#[gpui::test]
fn other_agents_do_not_offer_it(cx: &mut TestAppContext) {
    for (account, says) in [
        (CODEX, "/rc is not available with Codex"),
        (ANTIGRAVITY, "/rc is not available with Antigravity"),
    ] {
        let (wb, cx) = open_chat(cx);
        assert!(shows(cx, "remote-1"));
        account_of(&wb, cx, (1, 1, account));
        assert!(!shows(cx, "remote-1"), "{says}");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("/r");
        let listed = wb.read_with(cx, |t, _| {
            let rows = t.slash.shown.iter();
            rows.map(|s| s.label.clone()).collect::<Vec<_>>()
        });
        assert!(!listed.iter().any(|l| l == "/remote-control"), "{listed:?}");
        cx.simulate_input("c");
        turns(&wb, cx);
        cx.simulate_keystrokes("enter");
        let said = wb.read_with(cx, |t, _| t.slash.message());
        assert_eq!(said.as_deref(), Some(says));
        assert_eq!(turns(&wb, cx), []);
        assert_eq!(popup(&wb, cx), None);
    }
}

#[gpui::test]
fn a_chat_that_went_on_with_codex_can_still_be_switched_off(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    told(&wb, cx, 1, connected());
    account_of(&wb, cx, (1, 1, CODEX));
    click_on(cx, "remote-end-1");
    assert_eq!(remote_calls(&wb, cx), [switch(1, false)]);
    told(&wb, cx, 1, RemoteControl::Off);
    assert!(!shows(cx, "remote-1"));
}

fn picks_claude(wb: &Entity<Workbench>, cx: &mut VisualTestContext, line: WinId) {
    let options = clerse_protocol::TurnOptions {
        account_id: Some(1),
        ..Default::default()
    };
    wb.update(cx, |t, _| t.controls.pick_again(line, options));
    settle(wb, cx);
}

#[gpui::test]
fn after_codex_the_command_says_that_claude_needs_a_message_first(cx: &mut TestAppContext) {
    for typed in ["/remote-control", "/rc"] {
        for (win, tip) in [(1, 2), (3, 4)] {
            let (wb, cx) = open_chat(cx);
            select(&wb, cx, tip);
            account_of(&wb, cx, (win, win as WinId, CODEX));
            picks_claude(&wb, cx, win as WinId);
            turns(&wb, cx);
            type_and_enter(cx, typed);
            settle(&wb, cx);
            let of = format!("{typed} in {win}");
            assert_eq!(above_the_box(&wb, cx).as_deref(), Some(SEND_FIRST), "{of}");
            assert_eq!(box_text(&wb, cx), typed, "{of}");
            assert_eq!(popup(&wb, cx), None, "{of}");
            assert!(!shows(cx, "remote-popup"), "{of}");
            assert_eq!(turns(&wb, cx), [], "{of}");
        }
    }
}

#[gpui::test]
fn after_codex_the_command_still_opens_the_popup_of_a_chat_that_is_on(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    told(&wb, cx, 1, connected());
    account_of(&wb, cx, (1, 1, CODEX));
    picks_claude(&wb, cx, 1);
    type_and_enter(cx, "/rc");
    settle(&wb, cx);
    assert_eq!(popup(&wb, cx), Some(1));
    assert_eq!(above_the_box(&wb, cx), None);
}

#[gpui::test]
fn the_code_goes_in_the_same_moment_as_the_closed_popup(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_chat(cx);
    told(&wb, cx, 1, connected());
    type_and_enter(cx, "/remote-control");
    draw(cx);
    let now = |t: &Workbench| (t.remote.is_drawn(), t.remote.has_code());
    assert_eq!(wb.read_with(cx, |t, _| now(t)), (true, true));
    wb.update(cx, |t, cx| t.close_remote(cx));
    draw(cx);
    assert_eq!(wb.read_with(cx, |t, _| now(t)), (true, true), "closing");
    let seen = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let log = seen.clone();
    let _watch =
        cx.update(|_, cx| cx.observe(&wb, move |wb, cx| log.borrow_mut().push(now(wb.read(cx)))));
    let wipe = std::time::Duration::from_millis(clerse_theme::motion::LEFT_POPUP_OUT.ms);
    cx.executor().advance_clock(wipe);
    cx.run_until_parked();
    let seen = seen.borrow();
    let gone = seen.iter().find(|(drawn, _)| !drawn);
    assert_eq!(
        gone,
        Some(&(false, false)),
        "before the next frame: {seen:?}"
    );
}

#[gpui::test]
fn the_whole_link_is_copied_and_the_button_says_so_for_a_while(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    told(&wb, cx, 1, connected());
    click_on(cx, "remote-1");
    settle(&wb, cx);
    click_on(cx, "remote-copy");
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some(LINK));
    let says = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.remote.says_copied);
    assert!(says(cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1700));
    cx.run_until_parked();
    assert!(!says(cx));
}

#[gpui::test]
fn a_refusal_is_told_in_the_popup_or_under_the_chat(cx: &mut TestAppContext) {
    let refuses = || {
        let why = "send a message first: Claude Code is not running in this chat";
        Err(RpcError::new(ErrorCode::BadRequest, why))
    };
    let said = "Send a message first: Claude Code is not running in this chat";
    let (wb, cx) = open_chat(cx);
    click_on(cx, "remote-1");
    settle(&wb, cx);
    click_on(cx, "remote-switch");
    answers(&wb, cx, &switch(1, true), refuses());
    let refused = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            l.model.remote_refused(1).map(str::to_string)
        })
    };
    assert_eq!(refused(cx).as_deref(), Some(said));
    assert_eq!(status(&wb, cx), "");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(popup(&wb, cx), None);
    assert_eq!((refused(cx), status(&wb, cx).as_str()), (None, ""));

    told(&wb, cx, 1, connected());
    settle(&wb, cx);
    click_on(cx, "remote-end-1");
    answers(&wb, cx, &switch(1, false), refuses());
    assert_eq!(status(&wb, cx), said);
    assert_eq!(look(&wb, cx, 1), Some(RemoteLook::Connected));
}

fn refuse_switch(wb: &Entity<Workbench>, cx: &mut VisualTestContext, enabled: bool) {
    click_on(cx, "remote-switch");
    answers(wb, cx, &switch(1, enabled), refusal());
    assert!(says_refused(wb, cx));
}

fn says_refused(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    settle(wb, cx);
    assert_eq!(popup(wb, cx), Some(1), "the popup stays open");
    wb.read_with(cx, |t, _| {
        let model = &t.live_ref().unwrap().model;
        model.remote_refused(1).is_some()
    })
}

fn message(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: NodeId, after: NodeId) {
    let asked = node(id, Some(after), Role::User);
    for node in [asked, streaming(id + 1, id)] {
        let made = Event::NodeCreated { node };
        incoming(wb, cx, Incoming::msg(ServerMsg::event(made)));
    }
}

#[gpui::test]
fn a_message_in_the_chat_takes_back_that_it_could_not_be_switched_on(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    click_on(cx, "remote-1");
    settle(&wb, cx);
    refuse_switch(&wb, cx, true);
    message(&wb, cx, 5, 4);
    assert!(says_refused(&wb, cx), "that one went to the branch");
    message(&wb, cx, 7, 2);
    assert!(!says_refused(&wb, cx));
    assert_eq!(status(&wb, cx), "");

    told(&wb, cx, 1, connected());
    refuse_switch(&wb, cx, false);
    message(&wb, cx, 9, 8);
    assert!(says_refused(&wb, cx), "it is still on");
}

#[gpui::test]
fn another_mode_takes_back_that_it_could_not_be_switched_on(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    click_on(cx, "remote-1");
    settle(&wb, cx);
    let in_mode = |cx: &mut VisualTestContext, node_id, mode| {
        let told = Event::ChatModeUpdated {
            node_id,
            mode,
            bypass_cli: None,
        };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(told)));
    };
    in_mode(cx, 1, PermissionMode::Bypass);
    refuse_switch(&wb, cx, true);
    in_mode(cx, 3, PermissionMode::Bypass);
    assert!(says_refused(&wb, cx), "that is the branch");
    in_mode(cx, 1, PermissionMode::Auto);
    assert!(!says_refused(&wb, cx));
}

#[gpui::test]
fn a_switch_refused_while_the_reply_starts_is_not_refused_after_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    click_on(cx, "remote-1");
    settle(&wb, cx);
    message(&wb, cx, 5, 2);
    refuse_switch(&wb, cx, true);
    let ended = Event::Result {
        node_id: 6,
        text: "done".into(),
        cost_usd: None,
        usage: json!({}),
        is_error: false,
        reason: None,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(ended)));
    assert!(!says_refused(&wb, cx));
}

fn refusal() -> Result<serde_json::Value, RpcError> {
    let why = "Send a message first: Claude Code is not running in this chat.";
    Err(RpcError::new(ErrorCode::BadRequest, why))
}

fn streaming(id: NodeId, after: NodeId) -> Node {
    let mut reply = node(id, Some(after), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    reply
}

#[gpui::test]
fn a_reply_that_came_and_ended_before_the_next_frame_takes_the_refusal_back(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_chat(cx);
    click_on(cx, "remote-1");
    settle(&wb, cx);
    click_on(cx, "remote-switch");
    let ended = Event::Result {
        node_id: 6,
        text: "done".into(),
        cost_usd: None,
        usage: json!({}),
        is_error: false,
        reason: None,
    };
    let asked = node(5, Some(2), Role::User);
    let events = [
        Event::NodeCreated { node: asked },
        Event::NodeCreated {
            node: streaming(6, 5),
        },
        ended,
    ];
    wb.update_in(cx, |t, w, cx| {
        let l = t.live_mut().unwrap();
        l.model.on_response(&switch(1, true), refusal());
        let events = events.map(|e| Incoming::msg(ServerMsg::event(e)));
        t.hear(w, cx, events);
    });
    assert!(!says_refused(&wb, cx));
}

#[gpui::test]
fn a_switch_refused_while_claude_starts_is_not_refused_once_claude_runs(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    click_on(cx, "remote-1");
    settle(&wb, cx);
    message(&wb, cx, 5, 2);
    refuse_switch(&wb, cx, true);
    let mut reply = streaming(6, 5);
    let updated = |node: &Node| {
        let node = node.clone();
        Incoming::msg(ServerMsg::event(Event::NodeUpdated { node }))
    };
    incoming(&wb, cx, updated(&reply));
    assert!(says_refused(&wb, cx), "Claude has said nothing yet");
    reply.content.model = Some("claude-haiku-5-5".into());
    incoming(&wb, cx, updated(&reply));
    assert!(!says_refused(&wb, cx));

    refuse_switch(&wb, cx, true);
    reply.content.text = "Half of it".into();
    incoming(&wb, cx, updated(&reply));
    assert!(says_refused(&wb, cx), "that one came while Claude ran");
}

#[gpui::test]
fn without_the_daemon_nobody_knows_and_then_it_is_asked_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    told(&wb, cx, 1, connected());
    click_on(cx, "remote-1");
    settle(&wb, cx);
    assert!(shows(cx, "remote-qr"));
    incoming(&wb, cx, Incoming::Closed("gone".into()));
    assert_eq!(look(&wb, cx, 1), Some(RemoteLook::Unknown));
    assert!(!shows(cx, "remote-qr"));
    remote_calls(&wb, cx);
    super::reconnect::back(&wb, cx, &[]);
    assert!(remote_calls(&wb, cx).contains(&get(1)));
}

#[gpui::test]
fn a_new_chat_offers_it_after_its_first_message(cx: &mut TestAppContext) {
    let (wb, cx) = open_empty(cx);
    cx.update(|w, _| w.activate_window());
    type_and_enter(cx, "/remote-control");
    settle(&wb, cx);
    assert_eq!(popup(&wb, cx), Some(crate::derive::EMPTY_WIN));
    click_on(cx, "remote-switch");
    assert_eq!(remote_calls(&wb, cx), []);

    type_and_enter(cx, "hello");
    let made = Call::BranchCreate {
        project_id: 1,
        parent_id: None,
        message_id: None,
        options: Default::default(),
        repos: None,
    };
    let calls = sent_all(&wb, cx);
    let made = (calls
        .iter()
        .find(|c| matches!(c, Call::BranchCreate { .. })))
    .unwrap_or(&made);
    answers(&wb, cx, made, Ok(json!(node(1, None, Role::User))));
    assert_eq!(popup(&wb, cx), Some(1));
}

#[gpui::test]
fn the_popup_of_one_chat_does_not_show_another(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    told(&wb, cx, 3, connected());
    assert_eq!(look(&wb, cx, 3), Some(RemoteLook::Connected));
    assert_eq!(look(&wb, cx, 1), Some(RemoteLook::Off));
    click_on(cx, "remote-1");
    settle(&wb, cx);
    assert!(!shows(cx, "remote-qr"));
    click_on(cx, "remote-3");
    settle(&wb, cx);
    assert_eq!(popup(&wb, cx), Some(3));
    assert!(shows(cx, "remote-qr"));
    click_on(cx, "remote-3");
    assert_eq!(popup(&wb, cx), None);
}

#[gpui::test]
fn the_list_shows_the_short_name_and_lights_it_when_typed(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    cx.simulate_keystrokes("enter");
    for (typed, lit) in [("/rem", false), ("/rc", true)] {
        cx.simulate_keystrokes("ctrl-a delete");
        cx.simulate_input(typed);
        draw(cx);
        let Some(SuggestBody::Rows { rows, cursor, .. }) =
            wb.read_with(cx, |t, _| t.slash.view().map(|v| v.body))
        else {
            panic!("no rows for {typed}")
        };
        let row = &rows[0];
        let short = SuggestKind::Short {
            name: "/rc".into(),
            typed: lit,
        };
        assert_eq!((row.label.as_ref(), &row.kind), ("/remote-control", &short));
        assert_eq!(cursor, Some(0));
        assert_eq!(row.matched.is_empty(), lit, "{typed}");
    }
}

#[gpui::test]
fn in_a_low_window_the_popup_stays_inside_and_scrolls(cx: &mut TestAppContext) {
    let (wb, cx) = open_chat(cx);
    told(&wb, cx, 1, connected());
    cx.simulate_resize(gpui::size(px(896.), px(561.)));
    settle(&wb, cx);
    click_on(cx, "remote-1");
    settle(&wb, cx);
    let popup = cx.debug_bounds("remote-popup").unwrap();
    let copy = cx.debug_bounds("remote-copy").unwrap();
    assert!(popup.bottom() < px(561.) + px(60.), "{popup:?}");
    assert!(copy.top() > popup.top());
}
