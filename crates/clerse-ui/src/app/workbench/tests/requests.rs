use super::*;

#[gpui::test]
fn request_keys_are_ignored_while_typing(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("enter");
    incoming(&wb, cx, request("r1", 1));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(
            crate::state::MODAL_GRACE_MS + 50,
        ));
    cx.simulate_input("y");
    let input = wb.read_with(cx, |t, _| t.input.clone());
    assert_eq!(input.read_with(cx, |i, _| i.text().to_string()), "y");
    assert!(
        responses(&sent(&wb, cx)).is_empty(),
        "y was text, not an answer"
    );
    // Leave the composer: now y answers the card on screen.
    cx.simulate_keystrokes("escape y");
    assert_eq!(
        responses(&sent(&wb, cx)),
        vec![("r1".to_string(), Decision::Allow)]
    );
    // The card leaves with permission_resolved.
    resolved(&wb, cx, "r1", true);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        assert!(l.model.permissions.is_empty());
        assert_eq!(l.model.mode, Mode::Normal);
    });
}

#[gpui::test]
fn request_keys_wait_for_the_grace_period(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    // Freeze the guard's clock at 0 (elapsed() of a future instant saturates to 0).
    let set_clock = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, at: Instant| {
        wb.update(cx, |t, _| t.live_mut().unwrap().started = at)
    };
    set_clock(&wb, cx, motion::now() + Duration::from_secs(3600));
    incoming(&wb, cx, request("r1", 1));
    cx.simulate_keystrokes("y");
    assert!(
        responses(&sent(&wb, cx)).is_empty(),
        "too soon after it appeared"
    );
    // Ten seconds later.
    set_clock(&wb, cx, motion::now() - Duration::from_secs(10));
    cx.simulate_keystrokes("y");
    assert_eq!(
        responses(&sent(&wb, cx)),
        vec![("r1".to_string(), Decision::Allow)]
    );
}

/// The grace period is for the card: Esc still closes the keys sheet that is open over it.
#[gpui::test]
fn a_card_that_just_came_does_not_hold_the_keys_sheet_open(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    // The guard's clock stands at 0.
    let later = motion::now() + std::time::Duration::from_secs(3600);
    wb.update(cx, |t, _| t.live_mut().unwrap().started = later);
    cx.simulate_keystrokes("?");
    let open =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.live_ref().unwrap().model.help);
    assert!(open(cx));
    incoming(&wb, cx, request("r1", 1));
    cx.simulate_keystrokes("escape");
    assert!(!open(cx));
    cx.simulate_keystrokes("y");
    assert!(responses(&sent(&wb, cx)).is_empty(), "the card still waits");
}

/// Row M70: a message is sent, its reply asks for something, and the next message is typed on
/// without looking. All of it is text: `y` in it once allowed the request.
#[gpui::test]
fn what_is_typed_after_a_send_is_text_and_answers_no_card(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::TurnSend { node_id: 2, .. }]),
        "{calls:?}"
    );
    assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
    let mut reply = node(4, Some(3), Role::Assistant);
    reply.status = clerse_protocol::NodeStatus::Streaming;
    let started = json!(clerse_protocol::TurnStarted {
        user_node: node(3, Some(2), Role::User),
        assistant_node: reply,
    });
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&calls[0], Ok(started));
        });
    });
    cx.run_until_parked();
    // The selection goes to the reply although the text box has the keys.
    let selected = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected);
    assert_eq!(selected, Some(4));
    incoming(&wb, cx, request("r1", 1));
    set_guard_clock(&wb, cx, 10);
    cx.simulate_input("yes and any day");
    assert_eq!(
        input.read_with(cx, |i, _| i.text().to_string()),
        "yes and any day"
    );
    assert!(responses(&sent(&wb, cx)).is_empty(), "text, not an answer");
}

/// A key the pause drops starts it again: a text typed on over the canvas never gets to the card.
#[gpui::test]
fn a_text_typed_over_a_new_card_never_answers_it(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    set_guard_clock(&wb, cx, -3600);
    incoming(&wb, cx, request("r1", 1));
    let start = motion::now();
    // Three seconds of typing, a key every 90 ms, on a clock of its own.
    for i in 0..34 {
        wb.update(cx, |t, _| {
            t.live_mut().unwrap().started = start - Duration::from_millis(i * 90);
        });
        cx.simulate_keystrokes(["o", "y", "a", "n", "d"][i as usize % 5]);
    }
    assert!(responses(&sent(&wb, cx)).is_empty(), "still typing");
    // Hands off for longer than the pause: now it is an answer.
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().started = start - Duration::from_secs(5);
    });
    cx.simulate_keystrokes("y");
    assert_eq!(
        responses(&sent(&wb, cx)),
        vec![("r1".to_string(), Decision::Allow)]
    );
}

/// Enter goes to the text box right after a card appeared too: what follows is text.
#[gpui::test]
fn enter_reaches_the_text_box_during_the_grace_period(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    set_guard_clock(&wb, cx, -3600);
    incoming(&wb, cx, request("r1", 1));
    cx.simulate_keystrokes("enter");
    set_guard_clock(&wb, cx, 10);
    cx.simulate_input("okay why");
    let input = wb.read_with(cx, |t, _| t.input.clone());
    assert_eq!(input.read_with(cx, |i, _| i.text().to_string()), "okay why");
    assert!(responses(&sent(&wb, cx)).is_empty());
}

/// Click decision `key` on the canvas card that shows request `id`.
pub(super) fn click_decision_of(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: &str,
    key: &str,
) {
    let sel = decision_of(wb, cx, id, key);
    click_on(cx, sel);
}

/// The name of request `id`'s button for `key`, once it is drawn.
pub(super) fn decision_of(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: &str,
    key: &str,
) -> &'static str {
    draw(cx);
    let (win, item) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let at = l.request_of_item.iter().find(|(_, r)| r.as_str() == id);
        *at.expect("the request has a card on the canvas").0
    });
    Box::leak(format!("decide-{win}-{item}-{key}").into_boxed_str())
}

/// The requests whose cards are drawn as the ones the keys answer.
pub(super) fn active(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    use crate::canvas::scene::{Body, Item};
    draw(cx);
    wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        let cards = t.scene.windows.iter().flat_map(|w| match &w.body {
            Body::Thread { items, .. } => (items.iter().enumerate())
                .filter(|(_, i)| matches!(i, Item::Permission(p) if p.active))
                .map(|(i, _)| l.request_of_item[&(w.id, i)].clone())
                .collect(),
            _ => vec![],
        });
        cards.collect()
    })
}

/// The rows a card leaves out show in place after a click, stay as long as it waits, and answer
/// nothing.
#[gpui::test]
fn a_click_on_the_rows_left_out_shows_them(cx: &mut TestAppContext) {
    use crate::canvas::scene::{Body, Item};
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    let mut ask = permission("r1", 1);
    ask.tool_name = "Write".into();
    ask.kind = crate::fixtures::kind_of("Write");
    let lines: Vec<_> = (0..12).map(|i| i.to_string()).collect();
    ask.input = serde_json::json!({ "file_path": "/x", "content": lines.join("\n") });
    let arrives = |ask: &PermissionRequest| {
        Incoming::msg(ServerMsg::event(Event::ControlRequest(ask.clone())))
    };
    incoming(&wb, cx, arrives(&ask));
    let open = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        wb.read_with(cx, |t, _| {
            let of = |b: &Body| match b {
                Body::Thread { items, .. } => items.iter().find_map(|i| match i {
                    Item::Permission(p) => Some((p.files[0].rows.len(), p.open)),
                    _ => None,
                }),
                _ => None,
            };
            t.scene
                .windows
                .iter()
                .find_map(|w| of(&w.body))
                .expect("a card")
        })
    };
    assert_eq!(open(cx), (12, false));
    let more = decision_of(&wb, cx, "r1", "y").replace("decide-", "ask-more-");
    let more = more.replace("-y", "-0");
    click_on(cx, Box::leak(more.into_boxed_str()));
    assert_eq!(open(cx), (12, true));
    // Something else of the canvas changes: it stays open.
    let mut other = ask.clone();
    other.request_id = "r2".into();
    incoming(&wb, cx, arrives(&other));
    assert_eq!(open(cx), (12, true));
    assert!(responses(&sent(&wb, cx)).is_empty(), "no answer");
}

/// A card taller than its chat: what it asks is in view when it comes, and its answers are once the
/// user has scrolled there, which nothing takes back but another request.
#[gpui::test]
fn a_tall_card_opens_at_what_it_asks(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let mut ask = permission("r1", 1);
    ask.details = (0..60).map(|i| format!("line {i}")).collect();
    let arrives = |ask: &PermissionRequest| {
        Incoming::msg(ServerMsg::event(Event::ControlRequest(ask.clone())))
    };
    let view = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.bounds())
    };
    let opened = |cx: &mut VisualTestContext| {
        let (view, card) = (view(cx), cx.debug_bounds("perm-card").expect("the card"));
        assert!(card.size.height > view.size.height, "{card:?} in {view:?}");
        let down = card.top() - view.top();
        assert!(down >= px(14.) && down < px(60.), "{card:?} in {view:?}");
    };
    incoming(&wb, cx, arrives(&ask));
    opened(cx);
    opened(cx); // and stays there
    let yes = decision_of(&wb, cx, "r1", "y");
    let at = view(cx).center();
    let wheel = |cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-9000.))),
            ..Default::default()
        });
    };
    wheel(cx);
    for _ in 0..2 {
        let (view, yes) = (view(cx), cx.debug_bounds(yes).expect("the button"));
        assert!(yes.bottom() < view.bottom(), "{yes:?} in {view:?}");
    }
    // Another request behind it: the keys still answer the first, so that is what shows.
    let mut other = ask.clone();
    other.request_id = "r2".into();
    incoming(&wb, cx, arrives(&other));
    let first = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).first_card());
    assert!(first.is_some());
}

/// The button says what a rule would allow from then on, so none of it is cut.
#[gpui::test]
fn the_button_of_an_always_names_all_it_covers(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let long = format!("network access to https://{}.example", "a".repeat(120));
    let mut rows = vec![];
    for tool in ["Bash", &long] {
        let mut ask = permission(tool, 1);
        ask.tool_name = tool.into();
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::ControlRequest(ask))),
        );
        let sel = decision_of(&wb, cx, tool, "a");
        rows.push(cx.debug_bounds(sel).expect("the button"));
        if tool == long {
            let card = cx.debug_bounds("perm-card").expect("the card");
            assert!(rows[1].right() <= card.right(), "{rows:?} in {card:?}");
        }
        resolved(&wb, cx, tool, false);
    }
    assert!(rows[1].size.height > rows[0].size.height, "{rows:?}");
}

/// Move the guard's clock: a future origin freezes it at 0, a past one steps it forward.
pub(super) fn set_guard_clock(wb: &Entity<Workbench>, cx: &mut VisualTestContext, secs_ago: i64) {
    use std::time::Duration;
    let at = if secs_ago < 0 {
        motion::now() + Duration::from_secs(-secs_ago as u64)
    } else {
        motion::now() - Duration::from_secs(secs_ago as u64)
    };
    wb.update(cx, |t, _| t.live_mut().unwrap().started = at);
}

#[gpui::test]
fn a_decision_click_waits_for_the_grace_period_then_sends_what_its_key_sends(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    set_guard_clock(&wb, cx, -3600);
    incoming(&wb, cx, request("r1", 1));
    for key in ["y", "a", "n", "d"] {
        click_decision_of(&wb, cx, "r1", key);
    }
    assert!(
        responses(&sent(&wb, cx)).is_empty(),
        "too soon after the card appeared"
    );
    // Ten seconds later. The request stays queued until `permission_resolved`, so the
    // key can be pressed after the click and the two calls compared.
    set_guard_clock(&wb, cx, 10);
    for (key, decision) in [
        ("y", Decision::Allow),
        ("a", Decision::AllowAlways),
        ("n", Decision::Deny),
        ("d", Decision::Defer),
    ] {
        click_decision_of(&wb, cx, "r1", key);
        let by_click = sent(&wb, cx);
        assert_eq!(
            responses(&by_click),
            vec![("r1".to_string(), decision)],
            "a click on {key}"
        );
        cx.simulate_keystrokes(key);
        assert_eq!(
            by_click,
            sent(&wb, cx),
            "the click on {key} sent what the key sends"
        );
    }
}

/// Several cards in one chat: the keys are the oldest one's, a click answers the card it is on, and
/// the card that was clicked keeps the keys until it is gone.
#[gpui::test]
fn a_decision_click_on_a_queued_card_answers_that_card(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    set_guard_clock(&wb, cx, -3600);
    incoming(&wb, cx, request("r1", 1));
    incoming(&wb, cx, request("r2", 1));
    set_guard_clock(&wb, cx, 10);
    draw(cx);
    cx.simulate_keystrokes("y");
    let to = |id: &str, d| vec![(id.to_string(), d)];
    assert_eq!(responses(&sent(&wb, cx)), to("r1", Decision::Allow));
    for (key, decision) in [
        ("y", Decision::Allow),
        ("a", Decision::AllowAlways),
        ("n", Decision::Deny),
        ("d", Decision::Defer),
    ] {
        click_decision_of(&wb, cx, "r2", key);
        assert_eq!(responses(&sent(&wb, cx)), to("r2", decision));
    }
    assert_eq!(active(&wb, cx), ["r2"]);
    click_decision_of(&wb, cx, "r1", "n");
    assert_eq!(responses(&sent(&wb, cx)), to("r1", Decision::Deny));
    assert_eq!(active(&wb, cx), ["r1"]);
}

/// Pressed on Allow of one card, let go over Allow of the next, which has come into its place: neither
/// is answered.
#[gpui::test]
fn a_press_on_a_card_never_ends_on_the_next_one(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    set_guard_clock(&wb, cx, -3600);
    incoming(&wb, cx, request("r1", 1));
    incoming(&wb, cx, request("r2", 1));
    set_guard_clock(&wb, cx, 10);
    sent(&wb, cx);
    let first = decision_of(&wb, cx, "r1", "y");
    press_on(cx, first);
    resolved(&wb, cx, "r1", true);
    super::clear::later(cx, 1000);
    let next = decision_of(&wb, cx, "r2", "y");
    assert_eq!(next, first, "it stands in the other one's place");
    let_go_on(cx, next);
    assert_eq!(responses(&sent(&wb, cx)), []);
    // Pressed anew, it counts.
    click_on(cx, next);
    let want = [("r2".to_string(), Decision::Allow)];
    assert_eq!(responses(&sent(&wb, cx)), want);
}

pub(super) fn press_on(cx: &mut VisualTestContext, sel: &'static str) {
    let (at, m) = (
        cx.debug_bounds(sel).expect(sel).center(),
        Modifiers::default(),
    );
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, MouseButton::Left, m);
    cx.run_until_parked();
}

pub(super) fn let_go_on(cx: &mut VisualTestContext, sel: &'static str) {
    let (at, m) = (
        cx.debug_bounds(sel).expect(sel).center(),
        Modifiers::default(),
    );
    cx.simulate_mouse_move(at, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(at, MouseButton::Left, m);
    cx.run_until_parked();
}

#[gpui::test]
fn a_decision_click_answers_while_the_composer_has_the_focus(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("enter");
    set_guard_clock(&wb, cx, -3600);
    incoming(&wb, cx, request("r1", 1));
    sent(&wb, cx);
    click_decision_of(&wb, cx, "r1", "y");
    assert!(responses(&sent(&wb, cx)).is_empty(), "the grace period");
    set_guard_clock(&wb, cx, 10);
    // A typed y is text here (`request_keys_are_ignored_while_typing`); a click is not.
    click_decision_of(&wb, cx, "r1", "y");
    assert_eq!(
        responses(&sent(&wb, cx)),
        vec![("r1".to_string(), Decision::Allow)]
    );
}

#[gpui::test]
fn a_request_for_another_project_does_not_take_the_keys(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    incoming(&wb, cx, request("r9", 7));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(
            crate::state::MODAL_GRACE_MS + 50,
        ));
    cx.simulate_keystrokes("y n a");
    assert!(responses(&sent(&wb, cx)).is_empty());
    wb.read_with(cx, |t, _| {
        assert_eq!(t.live_ref().unwrap().model.mode, Mode::Normal);
        assert_eq!(t.scene.inbox, 1, "it only counts in the inbox badge");
    });
}

#[gpui::test]
fn a_held_d_in_the_hub_does_not_archive_row_after_row(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.view = View::Menu);
    wb.update_in(cx, |t, w, cx| t.model_key("d", false, w, cx));
    wb.update_in(cx, |t, w, cx| t.model_key("d", true, w, cx));
    assert!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.armed
            == Some('d')),
        "the repeat is dropped: still waiting for a second press"
    );
}

/// A folder is what people paste. What is copied can end with a line break.
#[gpui::test]
fn ctrl_v_puts_the_copied_text_in_a_field_of_the_hub(cx: &mut TestAppContext) {
    use crate::hub::live::{Click, open_settings};
    use crate::hub::model::{AccountField, Section};
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.view = View::Menu;
        open_settings(&mut m.menu, Some(Section::Usage));
    });
    let folder = Click::AccountField(AccountField::Folder);
    wb.update_in(cx, |t, w, cx| t.menu_click(folder, w, cx));
    paste(cx, "/home/me/.claude 3\n");
    wb.read_with(cx, |t, _| {
        let form = format!("{:?}", t.live_ref().unwrap().model.menu.sheet.adding);
        assert!(form.contains(r#"folder: "/home/me/.claude 3""#), "{form}");
    });
}

#[gpui::test]
fn a_held_decision_key_in_waiting_answers_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    incoming(&wb, cx, request("r1", 1));
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        // (tab itself would wait out the card's grace period.)
        m.view = View::Menu;
        m.menu.layer = crate::hub::live::Layer::Waiting;
        m.menu.request = Some("r1".into());
    });
    sent(&wb, cx);
    wb.update_in(cx, |t, w, cx| t.model_key("y", true, w, cx));
    assert!(responses(&sent(&wb, cx)).is_empty(), "held: dropped");
    wb.update_in(cx, |t, w, cx| t.model_key("y", false, w, cx));
    // A fresh press is held for the Hub's undo window, then sent (hub::live::due).
    assert!(responses(&sent(&wb, cx)).is_empty(), "held for undo");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let due: Vec<_> = (0..crate::hub::live::HOLD_TICKS)
            .flat_map(|_| crate::hub::live::due(&mut l.model.menu, &l.model.permissions, 0))
            .collect();
        l.send_all(due);
    });
    assert_eq!(responses(&sent(&wb, cx)), [("r1".into(), Decision::Allow)]);
}

#[gpui::test]
fn a_dropped_esc_leaves_the_focus_in_the_composer(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("enter");
    // Freeze the guard's clock inside the grace period.
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().started = motion::now() + std::time::Duration::from_secs(3600)
    });
    incoming(&wb, cx, request("r1", 1));
    cx.simulate_keystrokes("escape");
    let input = wb.read_with(cx, |t, _| t.input.clone());
    assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
}

/// `eb612550`: you type in chat 3 while chat 1 waits. Opening its Waiting entry, by Enter or by
/// the row's button, selects chat 1 and it stays selected; the draft stays with chat 3. The click on Waiting itself
/// counts though leaving the composer has just given the request's card the keys.
#[gpui::test]
fn a_waiting_entry_stays_selected_when_you_were_typing_in_another_chat(cx: &mut TestAppContext) {
    use crate::hub::live::{Click, KeyBtn};
    use clerse_theme::components::RailAction;
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.dirty = true;
    });
    incoming(&wb, cx, request("r1", 1));
    let draw = |cx: &mut VisualTestContext| {
        draw(cx);
    };
    for by_key in [true, false] {
        // A click into chat 3's composer, and typing there.
        wb.update_in(cx, |t, w, cx| {
            t.click_window(3, None, cx);
            w.focus(&t.input.read(cx).focus.clone());
        });
        draw(cx);
        wb.update(cx, |t, cx| {
            t.input.update(cx, |i, _| i.fill("half a thought".into()))
        });
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(3));
        wb.update_in(cx, |t, w, cx| t.rail(RailAction::Inbox, w, cx));
        draw(cx);
        assert!(!wb.read_with(cx, |t, _| t.on_canvas()), "Waiting is up");
        if by_key {
            wb.update_in(cx, |t, w, cx| t.model_key("enter", false, w, cx));
        } else {
            wb.update_in(cx, |t, w, cx| {
                t.menu_click(Click::Key(KeyBtn::Enter), w, cx)
            });
        }
        draw(cx);
        draw(cx);
        wb.read_with(cx, |t, cx| {
            assert!(t.on_canvas());
            assert_eq!(t.scene.selected, Some(1), "by key: {by_key}");
            assert_eq!(t.input.read(cx).text(), "", "the draft is chat 3's");
            assert_eq!(
                t.drafts.get(&3).map(|d| d.text.as_str()),
                Some("half a thought")
            );
        });
    }
}

/// The card of a question a reply left: a click sends the answer, a held number does not.
#[gpui::test]
fn a_click_on_an_answer_sends_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let mut reply = node(2, Some(1), Role::Assistant);
    reply.content.tools = vec![clerse_protocol::ToolCall {
        id: "q".into(),
        name: "question".into(),
        kind: clerse_protocol::ToolKind::Question,
        input: json!({"questions": [{"question": "Which DB?", "options":
            [{"label": "SQLite"}, {"label": "Postgres"}]}]}),
        result: Some(String::new()),
        ..Default::default()
    }];
    let event = Event::NodeUpdated { node: reply };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(event)));
    sent(&wb, cx);
    let turns = |calls: Vec<Call>| -> Vec<String> {
        (calls.into_iter())
            .filter_map(|c| match c {
                Call::TurnSend { prompt, .. } => Some(prompt),
                _ => None,
            })
            .collect()
    };
    wb.update_in(cx, |t, w, cx| t.model_key("1", true, w, cx));
    assert!(turns(sent(&wb, cx)).is_empty(), "held");
    let item = wb.read_with(cx, |t, _| {
        let Body::Thread { items, .. } = &t.scene.windows[0].body else {
            panic!("a thread")
        };
        items
            .iter()
            .position(|i| matches!(i, Item::Question { .. }))
            .expect("the card")
    });
    let sel: &'static str = Box::leak(format!("answer-1-{item}-2").into_boxed_str());
    click_on(cx, sel);
    assert_eq!(turns(sent(&wb, cx)), ["Postgres"]);
}

/// "Other…" of a question turns into a text field: Enter there answers, Esc gives the rows back,
/// and what is typed answers nothing by itself.
#[gpui::test]
fn a_question_is_answered_in_own_words(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let mut ask = permission("q1", 1);
    ask.tool_name = "AskUserQuestion".into();
    ask.kind = crate::fixtures::kind_of("AskUserQuestion");
    ask.input = json!({"questions": [
        {"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]},
        {"question": "And then?", "options": [{"label": "C"}]},
    ]});
    let ask = ServerMsg::event(Event::ControlRequest(ask));
    incoming(&wb, cx, Incoming::msg(ask));
    let later = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
        cx.executor().advance_clock(grace);
    };
    let open = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let at = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.question_index());
        (wb.read_with(cx, |t, _| t.perm_reply.is_some()), at)
    };
    later(cx);
    let other = decision_of(&wb, cx, "q1", "3");
    click_on(cx, other);
    assert_eq!(open(cx), (true, 0));
    assert!(cx.debug_bounds("question-field").is_some());
    cx.simulate_input("1 n");
    cx.simulate_keystrokes("escape");
    assert_eq!(open(cx), (false, 0), "Esc: the rows again");
    later(cx);
    cx.simulate_keystrokes("3");
    assert_eq!(open(cx), (true, 0), "its key");
    cx.simulate_input("1 of each");
    cx.simulate_keystrokes("enter");
    assert_eq!(open(cx), (false, 1), "the next question");
    // Typed on: too soon to be an answer to that.
    cx.simulate_keystrokes("1");
    assert!(responses(&sent(&wb, cx)).is_empty());
    // A click on an option while the field is open answers with it, and the field goes.
    later(cx);
    cx.simulate_keystrokes("2");
    assert_eq!(open(cx), (true, 1));
    let option = decision_of(&wb, cx, "q1", "1");
    click_on(cx, option);
    let calls = sent(&wb, cx);
    let answers = calls.iter().find_map(|c| match c {
        Call::PermissionRespond { updated_input, .. } => {
            Some(updated_input.clone()?["answers"].clone())
        }
        _ => None,
    });
    let said = json!({"Which?": "1 of each", "And then?": "C"});
    assert_eq!(answers, Some(said), "{calls:?}");
    assert!(!open(cx).0);
}

/// A question that takes several answers, by clicks: each ticks its row, the words in the open field
/// are ticked too, and only "done" sends.
#[gpui::test]
fn several_answers_are_ticked_and_sent_with_done(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let mut ask = permission("q1", 1);
    ask.tool_name = "AskUserQuestion".into();
    ask.kind = crate::fixtures::kind_of("AskUserQuestion");
    ask.input = json!({"questions": [{"question": "Which?", "multiSelect": true,
        "options": [{"label": "A"}, {"label": "B"}, {"label": "C"}]}]});
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ControlRequest(ask))),
    );
    land_rows(&wb, cx);
    sent(&wb, cx);
    let pick = |cx: &mut VisualTestContext, key: &str| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        draw(cx);
        let row = decision_of(&wb, cx, "q1", key);
        click_on(cx, row);
    };
    let ticks = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let items = t.scene.windows.iter().flat_map(|w| match &w.body {
                Body::Thread { items, .. } => &items[..],
                _ => &[],
            });
            let card = items.filter_map(|i| match i {
                Item::Permission(p) => Some(p),
                _ => None,
            });
            let rows = card
                .flat_map(|p| &p.options)
                .map(|o| (o.label.clone(), o.picked));
            rows.collect::<Vec<_>>()
        })
    };
    let rows = |a, b, c, (other, own): (&str, bool)| {
        let row = |l: &str, on| (l.to_string(), on);
        vec![
            row("A", Some(a)),
            row("B", Some(b)),
            row("C", Some(c)),
            row(other, Some(own)),
            row("done", None),
            row("decline", None),
        ]
    };
    assert_eq!(
        ticks(cx),
        rows(false, false, false, ("Other\u{2026}", false))
    );
    pick(cx, "1");
    pick(cx, "2");
    pick(cx, "1");
    pick(cx, "4");
    cx.simulate_input("my own");
    pick(cx, "3");
    assert_eq!(ticks(cx), rows(false, true, true, ("my own", true)));
    assert_eq!(responses(&sent(&wb, cx)), vec![], "nothing before done");
    pick(cx, "enter");
    let calls = sent(&wb, cx);
    let answers = calls.iter().find_map(|c| match c {
        Call::PermissionRespond { updated_input, .. } => {
            Some(updated_input.clone()?["answers"].clone())
        }
        _ => None,
    });
    assert_eq!(
        answers,
        Some(json!({"Which?": ["B", "C", "my own"]})),
        "{calls:?}"
    );
}

/// The keys a card names, pressed in the window. While the caret is in the text box they are text, and
/// the card says so; after Esc a number and Space tick, and Enter sends.
#[gpui::test]
fn the_keys_of_a_card_work_once_the_text_box_is_left(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update_in(cx, |t, w, cx| t.focus_composer(w, cx));
    let mut ask = permission("q1", 1);
    ask.tool_name = "AskUserQuestion".into();
    ask.kind = crate::fixtures::kind_of("AskUserQuestion");
    ask.input = json!({"questions": [{"question": "Which?", "multiSelect": true,
        "options": [{"label": "A"}, {"label": "B"}, {"label": "C"}]}]});
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ControlRequest(ask))),
    );
    land_rows(&wb, cx);
    let press = |cx: &mut VisualTestContext, keys: &str| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        draw(cx);
        cx.simulate_keystrokes(keys);
        draw(cx);
    };
    // The text box, what the card's window knows of the caret, the ticks.
    let state = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let model = &t.live_ref().unwrap().model;
            let ticks: Vec<_> = model.ticked.options.iter().copied().collect();
            let in_box = t.windows[&1].read(cx).in_box;
            (t.input.read(cx).text().to_string(), in_box, ticks)
        })
    };
    sent(&wb, cx);
    press(cx, "1 space 2");
    assert_eq!(state(cx), ("1 2".into(), true, vec![]));
    press(cx, "escape");
    assert_eq!(state(cx), ("1 2".into(), false, vec![]));
    press(cx, "enter");
    assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.ticked.none));
    press(cx, "1");
    assert_eq!(state(cx).2, [0], "a number ticks");
    press(cx, "j");
    press(cx, "space");
    assert_eq!(state(cx), ("1 2".into(), false, vec![0, 1]));
    assert!(!wb.read_with(cx, |t, _| t.space_held), "no pan");
    press(cx, "k");
    press(cx, "space");
    assert_eq!(responses(&sent(&wb, cx)), vec![], "nothing before Enter");
    press(cx, "enter");
    let calls = sent(&wb, cx);
    let answers = calls.iter().find_map(|c| match c {
        Call::PermissionRespond { updated_input, .. } => {
            Some(updated_input.clone()?["answers"].clone())
        }
        _ => None,
    });
    assert_eq!(answers, Some(json!({"Which?": ["B"]})));
    // Space pans again.
    cx.simulate_keystrokes("space");
    assert!(wb.read_with(cx, |t, _| t.space_held));
}

/// A permission card is not answered by what is typed, and says that its keys wait.
#[gpui::test]
fn typing_answers_no_permission_card_and_the_card_says_so(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update_in(cx, |t, w, cx| t.focus_composer(w, cx));
    incoming(&wb, cx, request("r1", 1));
    land_rows(&wb, cx);
    let in_box =
        |cx: &mut VisualTestContext| wb.read_with(cx, |t, cx| t.windows[&1].read(cx).in_box);
    sent(&wb, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    draw(cx);
    cx.simulate_keystrokes("y a n d");
    draw(cx);
    assert!(in_box(cx));
    assert_eq!(responses(&sent(&wb, cx)), vec![]);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!in_box(cx));
    use clerse_theme::components::{CardKeys, perm_timeout_label as says};
    assert_eq!(
        says(Some(9), CardKeys::InBox),
        "Esc for keys \u{b7} times out in 9s"
    );
    assert_eq!(says(Some(9), CardKeys::Work), "times out in 9s");
}

/// A card that goes away while its field is typed in: the words are in the chat's box, in front of
/// what is there, and what is typed on goes on in them. Nothing is sent, no other card answered.
#[gpui::test]
fn the_words_of_a_card_that_goes_away_go_on_in_the_box(cx: &mut TestAppContext) {
    use clerse_protocol::PermissionOutcome::{Allowed, Cancelled, TimedOut};
    let gone = |outcome| {
        Incoming::msg(ServerMsg::event(Event::PermissionResolved {
            request_id: "q1".into(),
            node_id: None,
            agent_id: None,
            allowed: outcome == Allowed,
            reason: "gone".into(),
            outcome: Some(outcome),
            resolved_at: None,
            message: None,
            tool_use_id: None,
        }))
    };
    let question = || {
        let mut ask = permission("q1", 1);
        ask.tool_name = "AskUserQuestion".into();
        ask.kind = crate::fixtures::kind_of("AskUserQuestion");
        ask.input = json!({"questions": [{"question": "Which?", "options": [{"label": "A"}]}]});
        ask
    };
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    sent(&wb, cx);
    // (the request, the key of its field, why it goes, another card waits)
    let bash = || permission("q1", 1);
    for (ask, key, why, other) in [
        (question(), "2", TimedOut, false),
        (question(), "2", Cancelled, true),
        (question(), "2", Allowed, false),
        (bash(), "r", TimedOut, false),
        (bash(), "r", Cancelled, true),
    ] {
        cx.simulate_keystrokes("enter");
        cx.simulate_input("draft");
        cx.simulate_keystrokes("escape");
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::ControlRequest(ask))),
        );
        if other {
            incoming(&wb, cx, request("r2", 1));
        }
        cx.run_until_parked();
        let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
        cx.executor().advance_clock(grace);
        cx.simulate_keystrokes(key);
        assert!(wb.read_with(cx, |t, _| t.perm_reply.is_some()), "{key}");
        cx.simulate_input("my long ");
        incoming(&wb, cx, gone(why));
        cx.simulate_input("answer");
        cx.run_until_parked();
        cx.simulate_input(" y");
        assert!(wb.read_with(cx, |t, _| t.perm_reply.is_none()));
        assert_eq!(box_text(&wb, cx), "my long answer y\n\ndraft", "{why:?}");
        let calls = sent(&wb, cx);
        assert!(responses(&calls).is_empty(), "{calls:?}");
        assert!(!calls.iter().any(|c| matches!(c, Call::TurnSend { .. })));
        if other {
            resolved(&wb, cx, "r2", false);
        }
        cx.simulate_keystrokes("ctrl-a backspace escape");
        assert_eq!(box_text(&wb, cx), "");
    }
}

/// A request comes while a path is typed: the field keeps its text and the keys. The card has them
/// when it closes, after the pause.
#[gpui::test]
fn a_request_leaves_the_path_field_alone(cx: &mut TestAppContext) {
    for already in [false, true] {
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        cx.simulate_keystrokes("ctrl-n");
        draw(cx);
        cx.simulate_input("/srv/");
        if already {
            // The workspace is opened again with the request there.
            wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    l.model.permissions.push(permission("r1", 1));
                    l.model.open_project(1);
                })
            });
        } else {
            incoming(&wb, cx, request("r1", 1));
        }
        draw(cx);
        cx.simulate_input("y");
        let path = wb.read_with(cx, |t, cx| t.path_input.read(cx).content.to_string());
        assert_eq!(path, "/w/srv/y");
        sent(&wb, cx);
        cx.simulate_keystrokes("enter");
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ProjectAdd { path, .. }] if path == "/w/srv/y"),
            "{calls:?}"
        );
        cx.simulate_keystrokes("y");
        assert!(
            responses(&sent(&wb, cx)).is_empty(),
            "the card was just seen"
        );
        let pause = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
        cx.executor().advance_clock(pause);
        cx.simulate_keystrokes("y");
        assert_eq!(
            responses(&sent(&wb, cx)),
            vec![("r1".to_string(), Decision::Allow)]
        );
    }
}

/// The same while a request of another chat waits: the words go on in the chat of their own card, and
/// the other chat, which is next, gets none of them.
#[gpui::test]
fn the_words_of_a_card_never_go_to_the_box_of_another_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    for (id, parent, role) in [(4, None, Role::User), (5, Some(4), Role::Assistant)] {
        let node = node(id, parent, role);
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::NodeCreated { node })),
        );
    }
    incoming(&wb, cx, request("q1", 1));
    draw(cx);
    let grace = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(grace);
    cx.simulate_keystrokes("r");
    assert!(wb.read_with(cx, |t, _| t.perm_reply.is_some()));
    cx.simulate_input("my long ");
    let mut other = permission("r2", 1);
    other.node_id = 5;
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ControlRequest(other))),
    );
    let win = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.composer_win);
    assert_eq!(
        win(cx),
        Some(1),
        "a card that is being written on keeps the view"
    );
    resolved(&wb, cx, "q1", false);
    cx.simulate_input("answer");
    assert_eq!(box_text(&wb, cx), "my long answer");
    assert_eq!(win(cx), Some(1));
    let other = wb.read_with(cx, |t, _| t.drafts.get(&4).cloned());
    assert_eq!(other, None);
    assert!(responses(&sent(&wb, cx)).is_empty());
}
