use super::command_rows::{chat_that_ran, ran};
use super::side::settle;
use super::unsent::left;
use super::*;
use clerse_protocol::NodeStatus;
use std::time::Duration;

const COMMAND: &str = "sort -rh a.txt --nope | wc -l";
const STEPS: [&str; 2] = ["sort -rh a.txt --nope", "  | wc -l"];
pub(super) const MENU: &str = "popover-row-0";

fn open_row<'a>(
    command: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let tools = vec![ran("a", json!({ "command": command }))];
    let (wb, cx) = chat_that_ran(cx, NodeStatus::Done, tools);
    click_on(cx, "tool-1-1-0");
    settle(&wb, cx);
    (wb, cx)
}

fn part(cx: &mut VisualTestContext, word: &str) -> Point<Pixels> {
    let (n, step) = (STEPS.iter().enumerate())
        .find(|(_, step)| step.contains(word))
        .expect("a step has it");
    let step_is_at = cx
        .debug_bounds(sel(format!("tool-step-1-1-0-{n}")))
        .expect("the step is drawn");
    let letters = step.find(word).unwrap() as f32 + word.len() as f32 / 2.;
    let letter = step_is_at.size.width / step.len() as f32;
    point(step_is_at.left() + letter * letters, step_is_at.center().y)
}

pub(super) fn rest_on(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx);
}

pub(super) fn tip_is(cx: &mut VisualTestContext, says: &str) -> bool {
    cx.debug_bounds(sel(format!("text-tip: {says}"))).is_some()
}

fn click_part(cx: &mut VisualTestContext, word: &str) {
    let at = part(cx, word);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
}

pub(super) fn menu_is_open(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    draw(cx);
    wb.read_with(cx, |t, _| t.words.is_open())
}

pub(super) fn typed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<(WinId, String)> {
    wb.read_with(cx, |t, cx| {
        let p = t.btw.panel.as_ref().filter(|p| p.asked.is_none())?;
        Some((p.win, p.input.read(cx).text().to_string()))
    })
}

fn ask_about(wb: &Entity<Workbench>, cx: &mut VisualTestContext, word: &str) -> String {
    click_part(cx, word);
    assert!(menu_is_open(wb, cx), "{word}");
    click_on(cx, MENU);
    settle(wb, cx);
    assert!(!menu_is_open(wb, cx), "{word}");
    let (win, text) = typed(wb, cx).expect("a btw");
    assert_eq!(win, 1);
    text
}

fn question(named: &str) -> String {
    format!("What does {named} do in this command?\n\n```\n{COMMAND}\n```")
}

fn asides(calls: Vec<Call>) -> Vec<(NodeId, String)> {
    let asked = |call| match call {
        Call::AsideAsk {
            node_id, prompt, ..
        } => Some((node_id, prompt)),
        _ => None,
    };
    calls.into_iter().filter_map(asked).collect()
}

#[gpui::test]
fn a_known_part_says_what_it_does_and_an_unknown_one_nothing(cx: &mut TestAppContext) {
    let (_, cx) = open_row(COMMAND, cx);
    let known = [
        ("sort", "Sorts lines"),
        (
            "-rh",
            "-r: Turns the order around · -h: Sorts sizes such as 2K and 1G",
        ),
        ("wc", "Counts lines, words and bytes"),
        ("-l", "Counts the lines"),
    ];
    for (word, says) in known {
        let at = part(cx, word);
        assert!(!tip_is(cx, says), "{word}: not yet");
        rest_on(cx, at);
        assert!(tip_is(cx, says), "{word}: {says}");
        assert!(cx.debug_bounds("text-tip").is_some());
        let away = point(px(1590.), px(1090.));
        rest_on(cx, away);
    }
}

#[gpui::test]
fn no_tip_stays_when_the_pointer_goes_on_to_an_unknown_part(cx: &mut TestAppContext) {
    let (_, cx) = open_row(COMMAND, cx);
    let boxes = |cx: &mut VisualTestContext, word: &str| {
        let at = part(cx, word);
        rest_on(cx, at);
        cx.update(|w, _| w.painted_quads().len())
    };
    let without_tip = boxes(cx, "a.txt");
    for unknown in ["a.txt", "--nope"] {
        assert!(boxes(cx, "-rh") > without_tip, "it says what -rh does");
        assert_eq!(boxes(cx, unknown), without_tip, "{unknown}");
    }
}

#[gpui::test]
fn a_click_offers_a_btw_with_the_part_and_the_command_and_sends_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_row(COMMAND, cx);
    for (word, named) in [
        ("sort", "`sort`"),
        ("-rh", "`-rh` of `sort`"),
        ("--nope", "`--nope` of `sort`"),
        ("|", "`|`"),
        ("-l", "`-l` of `wc`"),
    ] {
        assert_eq!(ask_about(&wb, cx, word), question(named));
        assert_eq!(asides(sent(&wb, cx)), [], "{word}");
    }
    cx.simulate_input(" Briefly.");
    cx.simulate_keystrokes("enter");
    let wanted = question("`-l` of `wc`").replace("command?", "command? Briefly.");
    assert_eq!(asides(sent(&wb, cx)), [(2, wanted)]);
}

#[gpui::test]
fn a_press_on_a_part_that_moves_is_no_click(cx: &mut TestAppContext) {
    let (wb, cx) = open_row(COMMAND, cx);
    let (none, left) = (Modifiers::none(), MouseButton::Left);
    let from = part(cx, "sort");
    for comes_back in [false, true] {
        cx.simulate_mouse_move(from, None, none);
        cx.simulate_mouse_down(from, left, none);
        let mut to = from + point(px(40.), px(0.));
        cx.simulate_mouse_move(to, Some(left), none);
        if comes_back {
            to = from;
            cx.simulate_mouse_move(to, Some(left), none);
        }
        cx.simulate_mouse_up(to, left, none);
        assert!(!menu_is_open(&wb, cx), "comes back: {comes_back}");
    }
    click_part(cx, "sort");
    assert!(menu_is_open(&wb, cx), "one that stays is a click");
}

#[gpui::test]
fn the_menu_closes_without_a_btw(cx: &mut TestAppContext) {
    let (wb, cx) = open_row(COMMAND, cx);
    let elsewhere = point(px(1500.), px(900.));
    let ways: [&dyn Fn(&mut VisualTestContext); 2] =
        [&|cx| cx.simulate_keystrokes("escape"), &|cx| {
            cx.simulate_click(elsewhere, Modifiers::none());
        }];
    for (i, close) in ways.into_iter().enumerate() {
        click_part(cx, "wc");
        assert!(menu_is_open(&wb, cx), "{i}");
        close(cx);
        assert!(!menu_is_open(&wb, cx), "{i}");
        assert_eq!(typed(&wb, cx), None, "{i}");
    }
}

#[gpui::test]
fn only_an_offered_question_somebody_changed_is_kept(cx: &mut TestAppContext) {
    let (wb, cx) = open_row(COMMAND, cx);
    let close = |cx: &mut VisualTestContext| {
        wb.update_in(cx, Workbench::close_btw);
        draw(cx);
    };
    ask_about(&wb, cx, "sort");
    assert_eq!(left(&wb, cx), []);
    close(cx);
    assert_eq!(ask_about(&wb, cx, "wc"), question("`wc`"));
    cx.simulate_input(" Why?");
    assert_eq!(left(&wb, cx).len(), 1);
    close(cx);
    let changed = question("`wc`").replace("command?", "command? Why?");
    let both = format!("{}\n\n{changed}", question("`sort`"));
    assert_eq!(ask_about(&wb, cx, "sort"), both);
    assert_eq!(left(&wb, cx).len(), 1);
}

#[gpui::test]
fn an_offered_question_that_was_asked_and_refused_is_kept(cx: &mut TestAppContext) {
    let (wb, cx) = open_row(COMMAND, cx);
    ask_about(&wb, cx, "sort");
    cx.simulate_keystrokes("enter");
    assert_eq!(asides(sent(&wb, cx)).len(), 1);
    wb.update(cx, |t, cx| {
        let refused = (2, None, question("`sort`"));
        let l = t.live_mut().unwrap();
        l.model.refused_asks.push(refused);
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    assert_eq!(typed(&wb, cx), Some((1, question("`sort`"))));
    assert_eq!(left(&wb, cx).len(), 1);
}

#[gpui::test]
fn a_part_of_a_chat_that_is_gone_opens_no_btw_and_says_so(cx: &mut TestAppContext) {
    let (wb, cx) = open_row(COMMAND, cx);
    click_part(cx, "sort");
    let gone = Event::NodeDeleted { node_id: 1 };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(gone)));
    draw(cx);
    click_on(cx, MENU);
    assert!(!menu_is_open(&wb, cx));
    wb.read_with(cx, |t, _| {
        assert!(t.btw.panel.is_none());
        assert_eq!(t.live_ref().unwrap().model.status, "this chat is gone");
    });
}
