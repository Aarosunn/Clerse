//! A click on a button that is not a card's answers none that waits, whoever has the keys.

use super::*;

/// What is always there to click while a card waits, and what the card's own window has.
const BUTTONS: [&str; 14] = [
    "rail-New",
    "rail-Keys",
    "rail-Inbox",
    "rail-Home",
    "rail-Clerse",
    "rail-Settings",
    "bar-Focus",
    "bar-ZoomOut",
    "bar-ZoomReset",
    "bar-ZoomIn",
    "crumb-thread",
    "minimap-open",
    "composer-model",
    "composer-attach",
];

/// btw is opened by a menu's row: there is no button to find.
const BTW: &str = "btw";

fn press(wb: &Entity<Workbench>, cx: &mut VisualTestContext, button: &'static str) {
    if button == BTW {
        wb.update_in(cx, |t, w, cx| t.open_btw_on(1, w, cx));
        cx.run_until_parked();
    } else {
        click_on(cx, button);
    }
    draw(cx);
}

/// A question of two, the first one answered.
fn half_answered() -> PermissionRequest {
    let mut ask = permission("q1", 1);
    ask.tool_name = "AskUserQuestion".into();
    ask.kind = crate::fixtures::kind_of("AskUserQuestion");
    let q = |text: &str| json!({"question": text, "options": [{"label": "A"}, {"label": "B"}]});
    ask.input = json!({"questions": [q("One?"), q("Two?")]});
    ask
}

fn into_the_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update_in(cx, |t, w, cx| {
        t.win_event(crate::chat::window::WinEvent::Type(1), w, cx)
    });
    draw(cx);
    assert!(wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w)));
}

fn no_button_answers(cx: &mut TestAppContext, question: bool, typing: bool) {
    for button in BUTTONS.into_iter().chain([BTW]) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        let ask = match question {
            true => half_answered(),
            false => permission("r1", 1),
        };
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::ControlRequest(ask))),
        );
        let wait = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
        cx.executor().advance_clock(wait);
        if question {
            cx.simulate_keystrokes("1");
        }
        if typing {
            into_the_box(&wb, cx);
        }
        cx.executor().advance_clock(wait);
        sent(&wb, cx);
        press(&wb, cx, button);
        let calls = sent(&wb, cx);
        let answered = |c: &Call| matches!(c, Call::PermissionRespond { .. });
        assert!(!calls.iter().any(answered), "{button}: {calls:?}");
        wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            assert_eq!(m.permissions.len(), 1, "{button}");
            assert_eq!(m.question_index(), usize::from(question), "{button}");
        });
    }
}

#[gpui::test]
fn no_button_answers_a_permission_card(cx: &mut TestAppContext) {
    no_button_answers(cx, false, false);
}

#[gpui::test]
fn no_button_answers_a_permission_card_while_one_types(cx: &mut TestAppContext) {
    no_button_answers(cx, false, true);
}

#[gpui::test]
fn no_button_answers_a_question(cx: &mut TestAppContext) {
    no_button_answers(cx, true, false);
}

#[gpui::test]
fn no_button_answers_a_question_while_one_types(cx: &mut TestAppContext) {
    no_button_answers(cx, true, true);
}

fn no_button_says_not_now(cx: &mut TestAppContext, typing: bool) {
    for button in BUTTONS.into_iter().chain([BTW]) {
        let (wb, cx) = super::folder::asked(cx);
        if typing {
            into_the_box(&wb, cx);
        } else {
            wb.update_in(cx, |t, w, cx| t.leave_box(w, cx));
        }
        draw(cx);
        press(&wb, cx, button);
        let waits = wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            m.folder_card(|n| n == 2).is_some()
        });
        assert!(waits, "{button}");
        let calls = sent(&wb, cx);
        let answered = |c: &Call| matches!(c, Call::FolderAnswer { .. });
        assert!(!calls.iter().any(answered), "{button}: {calls:?}");
    }
}

#[gpui::test]
fn no_button_says_not_now_for_the_folder(cx: &mut TestAppContext) {
    no_button_says_not_now(cx, false);
}

#[gpui::test]
fn no_button_says_not_now_for_the_folder_while_one_types(cx: &mut TestAppContext) {
    no_button_says_not_now(cx, true);
}

/// A question comes while the path of a new workspace is typed: the Enter after it was for the path.
#[gpui::test]
fn the_enter_of_the_path_field_answers_no_card(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_keystrokes("ctrl-n");
    cx.simulate_input("/w/x");
    let ask = Event::ControlRequest(half_answered());
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(ask)));
    let wait = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(wait);
    let path = wb.read_with(cx, |t, _| t.path_input.clone());
    path.update(cx, |_, cx| {
        cx.emit(crate::chat::input::Submitted("/w/x".into()))
    });
    cx.run_until_parked();
    let answered = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.question_index());
    assert_eq!(answered, 0);
}

/// A click away keeps a new name, whichever button it is on: it is saved, or the field is still open.
#[gpui::test]
fn a_button_drops_no_new_name(cx: &mut TestAppContext) {
    for button in BUTTONS.into_iter().chain([BTW]) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        wb.update_in(cx, |t, w, cx| t.start_rename(1, w, cx));
        draw(cx);
        cx.simulate_input("Fresh");
        sent(&wb, cx);
        press(&wb, cx, button);
        let named = |c: &Call| matches!(c, Call::ChatUpdate { title: Some(t), .. } if t == "Fresh");
        let calls = sent(&wb, cx);
        let open = wb.read_with(cx, |t, cx| {
            let f = t.renaming.as_ref()?;
            Some(f.input.read(cx).content.to_string())
        });
        let kept = calls.iter().any(named) || open.as_deref() == Some("Fresh");
        assert!(kept, "{button}: {calls:?}, {open:?}");
    }
}

/// The `+` of the text box opens its menu while a card waits; its keys are the menu's.
#[gpui::test]
fn the_plus_menu_opens_beside_a_card(cx: &mut TestAppContext) {
    for typing in [false, true] {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        let ask = Event::ControlRequest(half_answered());
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(ask)));
        if typing {
            into_the_box(&wb, cx);
        }
        let wait = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
        cx.executor().advance_clock(wait);
        press(&wb, cx, "composer-attach");
        let open = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| {
                let m = &t.live_ref().unwrap().model;
                (t.controls.open.is_some(), m.question_index())
            })
        };
        assert_eq!(open(cx), (true, 0));
        cx.simulate_keystrokes("1 n y");
        assert_eq!(open(cx).1, 0);
        cx.simulate_keystrokes("escape");
        assert_eq!(open(cx), (false, 0));
        assert_eq!(responses(&sent(&wb, cx)), []);
    }
}

/// Esc closes what is open beside a waiting card, and the card stays as it is.
#[gpui::test]
fn esc_closes_what_is_open_and_answers_no_card(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let ask = Event::ControlRequest(half_answered());
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(ask)));
    land_rows(&wb, cx);
    let wait = std::time::Duration::from_millis(crate::state::MODAL_GRACE_MS + 50);
    cx.executor().advance_clock(wait);
    cx.simulate_keystrokes("1");
    wb.update_in(cx, |t, w, cx| {
        t.open_btw_on(1, w, cx);
        w.focus(&t.focus.clone());
    });
    draw(cx);
    assert!(wb.read_with(cx, |t, _| t.btw.panel.is_some()));
    cx.executor().advance_clock(wait);
    for _ in 0..3 {
        cx.simulate_keystrokes("escape");
        cx.executor().advance_clock(wait);
        draw(cx);
    }
    assert!(wb.read_with(cx, |t, _| t.btw.panel.is_none()));
    assert_eq!(responses(&sent(&wb, cx)), []);
    let at = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.question_index());
    assert_eq!(at, 1, "half answered as before");
}
