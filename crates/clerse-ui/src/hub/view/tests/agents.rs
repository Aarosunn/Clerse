use super::*;
use crate::app::client::Incoming;
use clerse_protocol::{ErrorCode, RpcError};
use gpui::{Bounds, Pixels, VisualTestContext};
use serde_json::{Value, json};

const MAY: [&str; 6] = [
    "agents_may_list",
    "agents_may_read",
    "agents_may_open",
    "agents_may_branch",
    "agents_may_write",
    "agents_may_start",
];

const IN_ROW: &str = "agent_messages_in_row";
const PER_CHAT: &str = "max_agents_per_chat";
const IN_ALL: &str = "max_agents";

const LIMITS: [(&str, u64, u64, u64); 3] = [
    (IN_ROW, 1, 100, 10),
    (PER_CHAT, 0, 10, 3),
    (IN_ALL, 0, 30, 10),
];

fn agents(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    wb.update_in(cx, |t, w, cx| t.menu_click(Click::Settings, w, cx));
    cx.run_until_parked();
    click_on(cx, "settings-nav-2");
    later(cx, 400);
    (wb, cx)
}

fn bounds(cx: &mut VisualTestContext, sel: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(sel.leak())
}

fn press(cx: &mut VisualTestContext, sel: String) {
    click_on(cx, sel.leak());
    later(cx, 400);
}

fn is_on(cx: &mut VisualTestContext, may: &str) -> bool {
    let switch = bounds(cx, format!("settings-switch-{may}")).expect("switch");
    let knob = bounds(cx, format!("settings-knob-{may}")).expect("knob");
    knob.center().x > switch.center().x
}

fn shows(cx: &mut VisualTestContext, limit: &str, number: &str) -> bool {
    bounds(cx, format!("settings-{limit}-shows-{number}")).is_some()
}

fn says_why(cx: &mut VisualTestContext, row: &str) -> bool {
    bounds(cx, format!("settings-why-{row}-0")).is_some()
}

fn set(key: &str, value: impl Into<Value>) -> Call {
    Call::SettingsSet {
        scope: "global".into(),
        key: key.into(),
        value: value.into(),
    }
}

fn get(key: &str) -> Call {
    Call::SettingsGet {
        scope: "global".into(),
        key: key.into(),
    }
}

fn sets(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent(wb, cx);
    calls.retain(|c| matches!(c, Call::SettingsSet { .. }));
    calls
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    call: &Call,
    result: Result<Value, RpcError>,
) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.on_response(call, result);
        l.dirty = true;
        cx.notify();
    });
    later(cx, 400);
}

fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    wb.update(cx, |t, _| t.live_mut().unwrap().look(false));
    let mut calls = sent(wb, cx);
    calls.retain(|c| matches!(c, Call::SettingsGet { .. }));
    calls
}

fn all_of_them() -> Vec<Call> {
    (MAY.into_iter())
        .chain(LIMITS.map(|(key, ..)| key))
        .map(get)
        .collect()
}

fn locked() -> RpcError {
    RpcError::new(ErrorCode::Internal, "the database is locked")
}

#[gpui::test]
fn each_switch_sends_its_own_key_and_on_is_the_default(cx: &mut TestAppContext) {
    let (wb, cx) = agents(cx);
    for may in MAY {
        assert!(is_on(cx, may), "{may}");
        press(cx, format!("settings-{may}"));
        assert_eq!(sets(&wb, cx), [set(may, false)]);
        assert!(!is_on(cx, may), "{may}");
        answer(&wb, cx, &set(may, false), Ok(Value::Null));
        assert!(!is_on(cx, may), "{may}");
        let others = MAY.iter().filter(|m| **m != may);
        assert!(others.copied().all(|m| is_on(cx, m)), "only {may}");
        press(cx, format!("settings-{may}"));
        assert_eq!(sets(&wb, cx), [set(may, Value::Null)]);
        answer(&wb, cx, &set(may, Value::Null), Ok(Value::Null));
        assert!(is_on(cx, may), "{may}");
    }
}

#[gpui::test]
fn a_number_goes_out_once_when_it_is_finished(cx: &mut TestAppContext) {
    let (wb, cx) = agents(cx);
    for (key, _, _, usual) in LIMITS {
        assert!(shows(cx, key, &usual.to_string()), "{key}");
        press(cx, format!("settings-{key}"));
        cx.simulate_keystrokes("7 8 backspace");
        assert_eq!(sets(&wb, cx), [], "{key}: not at each letter");
        cx.simulate_keystrokes("enter");
        assert_eq!(sets(&wb, cx), [set(key, 7)]);
        answer(&wb, cx, &set(key, 7), Ok(Value::Null));
        assert!(shows(cx, key, "7"), "{key}");

        press(cx, format!("settings-{key}"));
        cx.simulate_keystrokes("6");
        click_on(cx, "settings-nav-2");
        assert_eq!(sets(&wb, cx), [set(key, 6)], "a click beside it ends it");
        answer(&wb, cx, &set(key, 6), Ok(Value::Null));
    }
}

#[gpui::test]
fn a_number_nobody_finished_changes_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = agents(cx);
    press(cx, format!("settings-{IN_ALL}"));
    answer(&wb, cx, &get(IN_ALL), Ok(json!(20)));
    click_on(cx, "settings-nav-2");
    assert_eq!(sets(&wb, cx), [], "another window's 20 stays");
    for keys in ["5 escape", "backspace enter", "2 0 enter"] {
        press(cx, format!("settings-{IN_ALL}"));
        cx.simulate_keystrokes(keys);
        later(cx, 400);
        assert_eq!(sets(&wb, cx), [], "{keys}");
        assert!(shows(cx, IN_ALL, "20"), "{keys}");
    }
}

#[gpui::test]
fn a_number_outside_its_range_is_not_sent_and_the_range_is_told(cx: &mut TestAppContext) {
    let (wb, cx) = agents(cx);
    for (key, least, most, usual) in LIMITS {
        for good in [least, most] {
            press(cx, format!("settings-{key}"));
            cx.simulate_input(&good.to_string());
            cx.simulate_keystrokes("enter");
            assert_eq!(sets(&wb, cx), [set(key, good)]);
            answer(&wb, cx, &set(key, good), Ok(Value::Null));
            assert!(!says_why(cx, key), "{key} {good}");
        }
        let past = (most + 1).to_string();
        let below = least.checked_sub(1).map(|n| n.to_string());
        for bad in [&past, "x", "+5", "1.5", "999999"]
            .into_iter()
            .chain(below.as_deref())
        {
            press(cx, format!("settings-{key}"));
            cx.simulate_input(bad);
            later(cx, 400);
            assert!(says_why(cx, key), "{key} {bad}: told while it is typed");
            cx.simulate_keystrokes("enter");
            click_on(cx, "settings-nav-2");
            later(cx, 400);
            assert_eq!(sets(&wb, cx), [], "{key} {bad}");
            assert!(shows(cx, key, bad), "{key} {bad}: it can be mended");
            assert!(says_why(cx, key), "{key} {bad}");
        }
        press(cx, format!("settings-{key}"));
        cx.simulate_keystrokes("4 enter");
        later(cx, 400);
        assert_eq!(sets(&wb, cx), [set(key, 4)], "it takes the bad one's place");
        assert!(!says_why(cx, key), "{key}");
        answer(&wb, cx, &set(key, 4), Ok(Value::Null));
        press(cx, format!("settings-back-{key}"));
        assert_eq!(sets(&wb, cx), [set(key, Value::Null)]);
        answer(&wb, cx, &set(key, Value::Null), Ok(Value::Null));
        assert!(shows(cx, key, &usual.to_string()), "{key}");
    }
}

#[gpui::test]
fn one_click_goes_back_to_the_default_and_writes_null(cx: &mut TestAppContext) {
    let (wb, cx) = agents(cx);
    for (key, _, _, usual) in LIMITS {
        let back = format!("settings-back-{key}");
        assert!(bounds(cx, back.clone()).is_none(), "{key} is the default");
        answer(&wb, cx, &get(key), Ok(json!(5)));
        press(cx, format!("settings-{key}"));
        cx.simulate_keystrokes("8");
        press(cx, back.clone());
        assert_eq!(sets(&wb, cx), [set(key, Value::Null)], "not the 8 before");
        assert!(shows(cx, key, &usual.to_string()), "{key}");
        answer(&wb, cx, &set(key, Value::Null), Ok(Value::Null));
        assert!(bounds(cx, back).is_none(), "{key}");

        press(cx, format!("settings-{key}"));
        cx.simulate_input("999");
        later(cx, 400);
        press(cx, format!("settings-back-{key}"));
        assert_eq!(sets(&wb, cx), [], "{key} is the default already");
        assert!(shows(cx, key, &usual.to_string()), "{key}");
        assert!(!says_why(cx, key), "{key}");
    }
}

#[gpui::test]
fn the_section_shows_what_the_daemon_has_and_what_another_window_sets(cx: &mut TestAppContext) {
    let (wb, cx) = open_menu(cx);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    wb.update_in(cx, |t, w, cx| t.menu_click(Click::Settings, w, cx));
    cx.run_until_parked();
    assert_eq!(asked(&wb, cx), [], "only while the section shows");
    click_on(cx, "settings-nav-2");
    assert_eq!(asked(&wb, cx), all_of_them());
    answer(&wb, cx, &get("agents_may_write"), Ok(json!(false)));
    answer(&wb, cx, &get(IN_ALL), Ok(json!(12)));
    answer(&wb, cx, &get(PER_CHAT), Ok(Value::Null));
    assert!(!is_on(cx, "agents_may_write") && is_on(cx, "agents_may_start"));
    assert!(shows(cx, IN_ALL, "12") && shows(cx, PER_CHAT, "3"));

    later(cx, 5_000);
    assert_eq!(asked(&wb, cx), all_of_them(), "also in a window behind");
    answer(&wb, cx, &get("agents_may_write"), Ok(Value::Null));
    answer(&wb, cx, &get(IN_ALL), Ok(json!(2)));
    assert!(is_on(cx, "agents_may_write") && shows(cx, IN_ALL, "2"));
    assert!(says_why(cx, PER_CHAT), "2 in all are fewer than 3 per chat");
}

#[gpui::test]
fn a_refused_change_goes_back_and_says_why(cx: &mut TestAppContext) {
    let (wb, cx) = agents(cx);
    press(cx, "settings-agents_may_branch".into());
    answer(&wb, cx, &set("agents_may_branch", false), Err(locked()));
    assert!(is_on(cx, "agents_may_branch") && says_why(cx, "agents_may_branch"));
    answer(&wb, cx, &get("agents_may_branch"), Ok(Value::Null));
    assert!(
        says_why(cx, "agents_may_branch"),
        "reading it again is no news"
    );
    press(cx, "settings-agents_may_branch".into());
    assert!(!is_on(cx, "agents_may_branch") && !says_why(cx, "agents_may_branch"));
    answer(&wb, cx, &set("agents_may_branch", false), Ok(Value::Null));
    assert!(!is_on(cx, "agents_may_branch") && !says_why(cx, "agents_may_branch"));

    answer(&wb, cx, &get(IN_ALL), Ok(json!(20)));
    press(cx, format!("settings-{IN_ALL}"));
    cx.simulate_keystrokes("5 enter");
    assert!(shows(cx, IN_ALL, "5"));
    answer(&wb, cx, &set(IN_ALL, 5), Err(locked()));
    assert!(shows(cx, IN_ALL, "20") && says_why(cx, IN_ALL));
    answer(&wb, cx, &get(IN_ALL), Ok(json!(21)));
    assert!(shows(cx, IN_ALL, "21") && !says_why(cx, IN_ALL));
}

#[gpui::test]
fn the_last_of_two_quick_presses_counts(cx: &mut TestAppContext) {
    let (wb, cx) = agents(cx);
    press(cx, "settings-agents_may_read".into());
    press(cx, "settings-agents_may_read".into());
    let both = [
        set("agents_may_read", false),
        set("agents_may_read", Value::Null),
    ];
    assert_eq!(sets(&wb, cx), both);
    answer(&wb, cx, &both[0], Ok(Value::Null));
    assert!(
        is_on(cx, "agents_may_read"),
        "the second is still on its way"
    );
    answer(&wb, cx, &both[1], Err(locked()));
    assert!(!is_on(cx, "agents_may_read") && says_why(cx, "agents_may_read"));
}

#[gpui::test]
fn after_a_lost_connection_the_section_reads_all_again(cx: &mut TestAppContext) {
    let (wb, cx) = agents(cx);
    answer(&wb, cx, &get(IN_ALL), Ok(json!(12)));
    press(cx, "settings-agents_may_write".into());
    assert!(!is_on(cx, "agents_may_write"));
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.on_lost(1, &set("agents_may_write", false));
        l.on_incoming(Incoming::Closed("gone".into()));
        cx.notify();
    });
    later(cx, 400);
    assert!(
        is_on(cx, "agents_may_write"),
        "nobody knows that it was done"
    );
    assert!(shows(cx, IN_ALL, "12"));
    sent(&wb, cx);
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        let calls = l.model.on_connected();
        assert!(calls.contains(&get("agents_may_write")), "it was pressed");
        cx.notify();
    });
    assert_eq!(asked(&wb, cx), all_of_them());
    answer(&wb, cx, &get("agents_may_write"), Ok(json!(false)));
    assert!(!is_on(cx, "agents_may_write"), "it was done");
    let said = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        menu_scene(wb, cx).toast.map(|t| t.text)
    };
    assert_eq!(said(&wb, cx), None);

    press(cx, "settings-agents_may_write".into());
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        (l.model).on_lost(2, &set("agents_may_write", Value::Null));
        l.on_incoming(Incoming::Closed("gone".into()));
        l.model.on_connected();
    });
    answer(&wb, cx, &get("agents_may_write"), Ok(json!(false)));
    assert!(!is_on(cx, "agents_may_write"));
    let not_done = "connection lost \u{2014} not done: change a setting";
    assert_eq!(said(&wb, cx).as_deref(), Some(not_done));
}

#[gpui::test]
fn a_low_window_scrolls_to_what_agents_can_never_do(cx: &mut TestAppContext) {
    let (_, cx) = agents(cx);
    for (w, h) in [(896., 561.), (fit::MIN_W, fit::MIN_H)] {
        cx.simulate_resize(size(px(w), px(h)));
        later(cx, 400);
        let body = cx.debug_bounds("settings-body").expect("body");
        wheel(cx, body.center(), 2_000.);
        later(cx, 400);
        let never = cx.debug_bounds("settings-agents-never").expect("line");
        assert!(never.bottom() <= body.bottom(), "{w}");
        for (key, ..) in LIMITS {
            let field = bounds(cx, format!("settings-{key}")).expect("field");
            assert!(field.right() < body.right(), "{w} {key}");
        }
        wheel(cx, body.center(), -2_000.);
    }
}
