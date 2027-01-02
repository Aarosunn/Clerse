use super::swap::{CLOCK, at, mix, part, view};
use super::*;
use crate::app::workbench::GLIDES;
use crate::canvas::expand::{SAY_BACK, SAY_EXPANDED};
use clerse_protocol::{Agent, AgentStatus, Node, NodeStatus, PermissionRequest, TurnStarted};

const LOWEST: (f32, f32) = (crate::canvas::fit::MIN_W, crate::canvas::fit::MIN_H);

fn numbered(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    chats: &[(NodeId, u8, Option<u8>)],
) {
    let mut canvas = list(&[]);
    canvas.chats = (chats.iter())
        .map(|&(chat_id, place, number)| CanvasChat {
            chat_id,
            folder_id: 1,
            pinned: false,
            used_at: 0,
            number,
            place: number.and(Some(place)),
        })
        .collect();
    event(wb, cx, Event::CanvasChatsUpdated { canvas });
}

pub(super) fn event(wb: &Entity<Workbench>, cx: &mut VisualTestContext, event: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
}

pub(super) fn button(cx: &mut VisualTestContext, number: u8) -> Option<gpui::Bounds<Pixels>> {
    cx.debug_bounds(sel(format!("rail-chat-{number}")))
}

pub(super) fn goes_to(cx: &mut VisualTestContext, number: u8) {
    let at = button(cx, number).expect("its number is in the bar");
    click(cx, at.center());
    draw(cx);
}

fn bar(cx: &mut VisualTestContext) -> Vec<String> {
    let mut all = vec![];
    for n in 1..=9 {
        if button(cx, n).is_none() {
            continue;
        }
        let mut says = n.to_string();
        for word in ["here", "works", "waits"] {
            if (cx.debug_bounds(sel(format!("rail-chat-{n}-{word}")))).is_some() {
                says = format!("{says} {word}");
            }
        }
        all.push(says);
    }
    all
}

pub(super) fn streaming(id: NodeId, parent: NodeId) -> Node {
    let mut reply = node(id, Some(parent), Role::Assistant);
    reply.status = NodeStatus::Streaming;
    reply
}

pub(super) fn asks(id: &str, at: NodeId) -> Event {
    Event::ControlRequest(PermissionRequest {
        node_id: at,
        ..permission(id, 1)
    })
}

fn agent(status: AgentStatus) -> Event {
    let agent = Agent {
        chat_id: 40,
        status,
        ..super::super::side::agent(9, 41, "Reader")
    };
    Event::AgentUpdated { agent }
}

#[gpui::test]
fn the_bar_shows_the_daemons_numbers_in_their_order(cx: &mut TestAppContext) {
    let (wb, cx) = chats(cx, LARGE, &[(1, 0), (20, 1), (30, 2), (40, 3)]);
    numbered(
        &wb,
        cx,
        &[
            (30, 2, Some(4)),
            (1, 0, Some(1)),
            (20, 1, Some(2)),
            (40, 3, None),
        ],
    );
    assert_eq!(bar(cx), ["1 here", "2", "4"]);
    let top = |cx: &mut VisualTestContext, n| {
        let b = button(cx, n).unwrap();
        assert_eq!((b.left(), b.size), (px(12.), gpui::size(px(40.), px(40.))));
        f32::from(b.top())
    };
    let plus = cx.debug_bounds("rail-New").unwrap();
    let first = f32::from(plus.bottom()) + 4. + 8. + 4.;
    let tops = [1, 2, 4].map(|n| top(cx, n));
    assert_eq!(tops, [first, first + 42., first + 84.]);

    numbered(&wb, cx, &[(1, 0, None)]);
    assert_eq!(bar(cx), [""; 0], "a chat without a number has no button");
}

#[gpui::test]
fn a_chat_that_is_not_there_has_no_number(cx: &mut TestAppContext) {
    let (wb, cx) = chats(cx, LARGE, &[(1, 0), (20, 1)]);
    let three = [(1, 0, Some(1)), (20, 1, Some(2)), (60, 2, Some(3))];
    numbered(&wb, cx, &three);
    assert_eq!(bar(cx), ["1 here", "2"], "the list is ahead of the chats");
    comes(&wb, cx, said(60, None, Role::User, "a new chat"));
    assert_eq!(bar(cx), ["1 here", "2", "3"]);
    let mut closed = said(20, None, Role::User, "a chat");
    closed.content.off_canvas = true;
    event(&wb, cx, Event::NodeUpdated { node: closed });
    assert_eq!(bar(cx), ["1 here", "3"], "it is closed already");
}

#[gpui::test]
fn a_click_on_a_number_glides_the_view_there_and_moves_no_chat(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    GLIDES.set(true);
    let (wb, cx) = five(cx, LARGE);
    comes(&wb, cx, said(41, Some(40), Role::Assistant, "a reply"));
    look_at(&wb, cx, 1, 0.9);
    advance_chats(cx, 3.);
    sent_all(&wb, cx);
    let spots = sections(&wb, cx);
    at(&wb, cx, 0.);
    let from = view(&wb, cx);
    goes_to(cx, 4);
    assert_eq!(bar(cx), ["1", "2", "3", "4 here", "5"]);
    let shows = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.scene.selected);
    assert_eq!(shows(cx), Some(40));
    let to = wb.read_with(cx, |t, _| t.target_camera().pan);
    assert!(to.y < from.1 - 900., "it is far below: {from:?} {to:?}");
    for ms in [0., 60., 180., 300., 360.] {
        at(&wb, cx, ms);
        let want = (mix(from.0, to.x, part(ms)), mix(from.1, to.y, part(ms)));
        let now = view(&wb, cx);
        assert!(near(now, want), "{ms} of {CLOCK} ms: {now:?} {want:?}");
        assert_eq!(sections(&wb, cx), spots, "{ms}");
    }
    assert_eq!(in_view(&wb, cx), [40]);

    cx.simulate_input("typed at once");
    draw(cx);
    let (typed, box_of) = wb.read_with(cx, |t, cx| {
        (t.input.read(cx).text().to_string(), t.composer_win)
    });
    assert_eq!((typed.as_str(), box_of), ("typed at once", Some(40)));
    advance_chats(cx, 3.);
    let calls = sent_all(&wb, cx);
    let shown = |c: &Call| matches!(c, Call::CanvasShow { node_id: 40, .. });
    assert_eq!(calls.iter().filter(|c| shown(c)).count(), 1, "{calls:?}");
    let only_looks = |c: &Call| match c {
        Call::CanvasSet { layout, .. } => layout.sections.is_empty(),
        Call::TurnSend { .. } | Call::ChatCanvas { .. } => false,
        _ => true,
    };
    assert!(calls.iter().all(only_looks), "{calls:?}");
}

#[gpui::test]
fn a_number_brings_the_view_back_to_the_chat_he_is_in(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    comes(&wb, cx, heads_branch(node(3, Some(2), Role::User)));
    picks(&wb, cx, 3);
    look_at(&wb, cx, 50, 0.9);
    assert_eq!(in_view(&wb, cx), [50]);
    goes_to(cx, 1);
    assert_eq!(in_view(&wb, cx), [1]);
    let selected = wb.read_with(cx, |t, _| t.scene.selected);
    assert_eq!(selected, Some(1), "from the branch to the chat");
    look_at(&wb, cx, 50, 0.9);
    goes_to(cx, 1);
    assert_eq!(in_view(&wb, cx), [1], "and once more");
}

#[gpui::test]
fn a_number_leaves_full_screen_and_a_waiting_card_for_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
    draw(cx);
    goes_to(cx, 2);
    assert!(!wb.read_with(cx, |t, _| t.scene.is_expanded()));
    assert_eq!(in_view(&wb, cx), [20]);

    comes(&wb, cx, streaming(41, 40));
    event(&wb, cx, asks("a", 41));
    assert_eq!(bar(cx), ["1", "2 here", "3", "4 waits", "5"]);
    goes_to(cx, 4);
    cx.simulate_input("y");
    let (typed, waiting) = wb.read_with(cx, |t, cx| {
        let waiting = t.live_ref().unwrap().model.waiting_count();
        (t.input.read(cx).text().to_string(), waiting)
    });
    assert_eq!((typed.as_str(), waiting), ("y", 1), "a letter is no answer");
}

fn line_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: WinId) -> Option<String> {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let status = t.windows[&chat].read(cx).status.clone();
        status.map(|(line, _)| line)
    })
}

fn arrows(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: WinId) {
    wb.update_in(cx, |t, w, cx| t.toggle_expand(chat, w, cx));
}

#[gpui::test]
fn no_line_about_full_screen_stands_in_the_chat_a_number_goes_to(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    for (from, there, back) in [(1, (20, 2), 1), (20, (1, 1), 2)] {
        goes_to(cx, back);
        arrows(&wb, cx, from);
        assert_eq!(line_of(&wb, cx, from).as_deref(), Some(SAY_EXPANDED));
        goes_to(cx, there.1);
        assert_eq!(line_of(&wb, cx, there.0), None);
        goes_to(cx, back);
        assert_eq!(line_of(&wb, cx, from), None, "nor in the one it left");
    }
}

#[gpui::test]
fn the_line_of_a_chat_put_back_does_not_follow_to_another(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 1);
    arrows(&wb, cx, 1);
    arrows(&wb, cx, 1);
    assert_eq!(line_of(&wb, cx, 1).as_deref(), Some(SAY_BACK));
    goes_to(cx, 2);
    assert_eq!(line_of(&wb, cx, 20), None);
    goes_to(cx, 1);
    assert_eq!(line_of(&wb, cx, 1), None, "the view has moved since");
}

#[gpui::test]
fn a_refused_fold_is_not_told_after_full_screen(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 1);
    arrows(&wb, cx, 1);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Park(1), w, cx));
    goes_to(cx, 2);
    assert_eq!(line_of(&wb, cx, 20), None);
    goes_to(cx, 1);
    assert_eq!(line_of(&wb, cx, 1), None);
}

#[gpui::test]
fn an_error_in_full_screen_still_stands_after_a_number(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 1);
    arrows(&wb, cx, 1);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.notice("the disk is full".into());
        l.dirty = true;
    });
    goes_to(cx, 2);
    assert_eq!(line_of(&wb, cx, 20).as_deref(), Some("the disk is full"));
}

#[gpui::test]
fn what_is_half_typed_stays_in_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 2);
    cx.simulate_input("for the second");
    goes_to(cx, 5);
    let typed = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
    };
    assert_eq!(typed(cx), "");
    cx.simulate_input("for the fifth");
    goes_to(cx, 2);
    assert_eq!(typed(cx), "for the second");
    goes_to(cx, 5);
    assert_eq!(typed(cx), "for the fifth");
}

#[gpui::test]
fn a_number_whose_chat_left_during_the_press_opens_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    goes_to(cx, 1);
    let at = button(cx, 3).unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    comes(&wb, cx, said(60, None, Role::User, "a new chat"));
    let now = [
        (1, 0, Some(1)),
        (20, 1, Some(2)),
        (60, 2, Some(3)),
        (40, 3, Some(4)),
        (50, 4, Some(5)),
    ];
    numbered(&wb, cx, &now);
    sent_all(&wb, cx);
    lets_go(cx, at);
    assert_eq!(bar(cx), ["1 here", "2", "3", "4", "5"]);
    let calls = sent_all(&wb, cx);
    let opens = |c: &Call| matches!(c, Call::ChatCanvas { .. } | Call::CanvasShow { .. });
    assert!(!calls.iter().any(opens), "{calls:?}");
}

#[gpui::test]
fn after_a_send_every_chat_keeps_its_number(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    comes(&wb, cx, node(31, Some(30), Role::Assistant));
    goes_to(cx, 3);
    cx.simulate_input("go on");
    cx.simulate_keystrokes("enter");
    let calls = goes_out(&wb, cx);
    let send = (calls.iter().find(|c| matches!(c, Call::TurnSend { .. }))).expect("it is sent");
    let started = TurnStarted {
        user_node: said(32, Some(31), Role::User, "go on"),
        assistant_node: streaming(33, 32),
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(send, Ok(json!(started)));
        });
    });
    let swapped = [
        (30, 0, Some(3)),
        (50, 4, Some(5)),
        (1, 2, Some(1)),
        (20, 1, Some(2)),
        (40, 3, Some(4)),
    ];
    numbered(&wb, cx, &swapped);
    assert_eq!(bar(cx), ["1", "2", "3 here works", "4", "5"]);
}

#[gpui::test]
fn a_dot_tells_of_the_whole_chat_and_waiting_comes_first(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    comes(&wb, cx, node(31, Some(30), Role::Assistant));
    comes(&wb, cx, heads_branch(node(32, Some(31), Role::User)));
    comes(&wb, cx, node(35, Some(31), Role::User));
    comes(&wb, cx, node(41, Some(40), Role::Assistant));
    goes_to(cx, 1);
    assert_eq!(bar(cx), ["1 here", "2", "3", "4", "5"]);
    comes(&wb, cx, streaming(33, 32));
    assert_eq!(bar(cx), ["1 here", "2", "3 works", "4", "5"]);
    comes(&wb, cx, streaming(36, 35));
    event(&wb, cx, asks("a", 33));
    assert_eq!(bar(cx), ["1 here", "2", "3 waits", "4", "5"]);
    permission_ends(&wb, cx, "a");
    assert_eq!(bar(cx), ["1 here", "2", "3 works", "4", "5"]);
    for id in [33, 36] {
        let mut done = streaming(id, id - 1);
        done.status = NodeStatus::Done;
        event(&wb, cx, Event::NodeUpdated { node: done });
    }
    assert_eq!(bar(cx), ["1 here", "2", "3", "4", "5"]);

    event(&wb, cx, agent(AgentStatus::Running));
    assert_eq!(bar(cx), ["1 here", "2", "3", "4 works", "5"], "its agent");
    event(&wb, cx, asks("b", 41));
    assert_eq!(bar(cx), ["1 here", "2", "3", "4 waits", "5"]);
    permission_ends(&wb, cx, "b");
    event(&wb, cx, agent(AgentStatus::Done));
    assert_eq!(bar(cx), ["1 here", "2", "3", "4", "5"]);
}

fn permission_ends(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: &str) {
    let ended = Event::PermissionResolved {
        request_id: id.into(),
        node_id: None,
        agent_id: None,
        allowed: true,
        reason: String::new(),
        outcome: None,
        resolved_at: None,
        message: None,
        tool_use_id: None,
    };
    event(wb, cx, ended);
}

#[gpui::test]
fn the_words_of_a_reply_do_not_draw_the_bar_again(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    comes(&wb, cx, streaming(3, 2));
    assert_eq!(bar(cx), ["1 here works", "2", "3", "4", "5"]);
    let drawn = |cx: &mut VisualTestContext, event: Event| {
        cx.run_until_parked();
        let before = cx.update(|w, _| w.draw_counters());
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
        let after = cx.update(|w, _| w.draw_counters());
        assert!(after.draws > before.draws, "it is drawn");
        after.views - before.views
    };
    let word = |text: &str| Event::AssistantDelta {
        node_id: 3,
        text: text.into(),
        offset: None,
    };
    drawn(cx, word("The first "));
    for text in ["words ", "of ", "a ", "reply."] {
        assert_eq!(drawn(cx, word(text)), 1, "only the chat: {text}");
    }
}

#[gpui::test]
fn in_a_low_window_nothing_in_the_bar_overlaps(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, SMALL);
    let column = |cx: &mut VisualTestContext, offline: bool| -> Vec<(f32, f32)> {
        let mut names: Vec<String> = ["Home", "wordmark", "New"].map(Into::into).to_vec();
        names.extend((1..=5).map(|n| format!("chat-{n}")));
        names.extend(offline.then(|| "offline".into()));
        names.extend(["Keys", "Inbox", "Clerse", "Settings"].map(Into::into));
        let mut spans = vec![];
        for name in names {
            let b = cx.debug_bounds(sel(format!("rail-{name}")));
            let b = b.unwrap_or_else(|| panic!("{name} is in the bar"));
            spans.push((b.top().into(), b.bottom().into()));
        }
        spans
    };
    let fits = |cx: &mut VisualTestContext, size: (f32, f32), offline| {
        resize(cx, size);
        let spans = column(cx, offline);
        for (above, below) in spans.iter().zip(&spans[1..]) {
            assert!(above.1 <= below.0, "{size:?}: {above:?} {below:?}");
        }
        assert!(spans.last().unwrap().1 <= size.1 - 8., "{size:?}");
    };
    for size in [SMALL, LOWEST, (896., 620.), LARGE] {
        fits(cx, size, false);
    }
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));
    wb.update(cx, |t, _| t.live_mut().unwrap().model.on_late());
    draw(cx);
    for size in [SMALL, LOWEST, (896., 620.), LARGE] {
        fits(cx, size, true);
    }
}

fn file_card(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let mut item = super::super::notes::note_item("one");
    item.kind = clerse_protocol::ViewKind::File;
    item.path = Some("/w/a.txt".into());
    view_answer(wb, cx, a_view(3, item));
}

fn into_card(wb: &Entity<Workbench>, cx: &mut VisualTestContext, card: WinId) {
    let at = cx.debug_bounds(sel(format!("win-{card}"))).expect("drawn");
    click(cx, at.center());
    draw(cx);
    assert_eq!(colour(wb, cx), "card");
}

fn goes_at_once(cx: &mut VisualTestContext, number: u8) {
    let position = button(cx, number).expect("it is in the bar").center();
    let (modifiers, button) = (Modifiers::default(), MouseButton::Left);
    cx.simulate_mouse_move(position, None, modifiers);
    let down = gpui::MouseDownEvent {
        position,
        modifiers,
        button,
        click_count: 1,
        first_mouse: false,
    };
    let up = gpui::MouseUpEvent {
        position,
        modifiers,
        button,
        click_count: 1,
    };
    cx.update(|w, app| {
        w.dispatch_event(gpui::PlatformInput::MouseDown(down), app);
        w.dispatch_event(gpui::PlatformInput::MouseUp(up), app);
    });
    draw(cx);
}

fn colour(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> &'static str {
    draw(cx);
    match wb.read_with(cx, |t, _| t.scene.views_lit) {
        true => "card",
        false => "chat",
    }
}

fn types_a_command(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (String, Option<WinId>) {
    cx.run_until_parked();
    cx.simulate_input("bun");
    draw(cx);
    wb.read_with(cx, |t, cx| {
        (t.input.read(cx).text().to_string(), t.composer_win)
    })
}

#[gpui::test]
fn a_number_takes_the_keys_from_the_card_last_used_in_its_chat(cx: &mut TestAppContext) {
    for size in [LARGE, SMALL] {
        let (wb, cx) = five(cx, size);
        cx.update(|w, _| w.activate_window());
        file_card(&wb, cx);
        goes_at_once(cx, 1);
        cx.run_until_parked();
        into_card(&wb, cx, crate::viewer::view_win(3));
        goes_at_once(cx, 2);
        assert_eq!(colour(&wb, cx), "chat");
        goes_at_once(cx, 1);
        assert_eq!(colour(&wb, cx), "chat", "{size:?}");
        assert_eq!(types_a_command(&wb, cx), ("bun".into(), Some(1)));
        into_card(&wb, cx, crate::viewer::view_win(3));
        goes_at_once(cx, 1);
        assert_eq!(colour(&wb, cx), "chat", "his own number, {size:?}");
        let branches = |c: &Call| matches!(c, Call::BranchCreate { .. });
        assert!(!sent_all(&wb, cx).iter().any(branches));
    }
}
