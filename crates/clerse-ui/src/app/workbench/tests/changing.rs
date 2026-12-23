//! What is clicked and typed while a window plays out a change of its thread (`chat::window::hold`):
//! the thread under the pointer is not the one the app has by then.
use super::clear::{cleared, later, open_family, tell};
use super::requests::{decision_of, set_guard_clock};
use super::*;

fn plays(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> bool {
    wb.read_with(cx, |t, cx| t.windows[&win].read(cx).in_hold())
}

/// Reply 2 ran three tools, in a group and an edit, and `r1` waits under them.
fn asked_after_tools(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_live(cx);
    for (id, name, input) in [
        ("t0", "Read", json!({"file_path": "a.rs"})),
        ("t1", "Grep", json!({"pattern": "x"})),
        (
            "t2",
            "Edit",
            json!({"file_path": "b.rs", "old_string": "a", "new_string": "b"}),
        ),
    ] {
        tool_ran(&wb, cx, id, name, input);
    }
    incoming(&wb, cx, request("r1", 1));
    set_guard_clock(&wb, cx, 10);
    camera_saved(&wb, cx);
    later(cx, 1000);
    (wb, cx)
}

/// The tool lines of every chat begin to fold.
fn fold(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.ui.tools_min = true;
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    assert!(plays(wb, cx, 1), "the fold plays");
}

fn at(cx: &mut VisualTestContext, sel: &'static str) -> Point<Pixels> {
    cx.debug_bounds(sel).expect(sel).center()
}

#[gpui::test]
fn a_click_on_allow_counts_while_the_tools_above_it_fold(cx: &mut TestAppContext) {
    let (wb, cx) = asked_after_tools(cx);
    let allow = decision_of(&wb, cx, "r1", "y");
    fold(&wb, cx);
    let there = at(cx, allow);
    click(cx, there);
    let want = [("r1".to_string(), Decision::Allow)];
    assert_eq!(responses(&sent(&wb, cx)), want);
}

/// Pressed while the lines fold and let go after.
#[gpui::test]
fn a_press_on_allow_is_a_click_when_the_fold_ends_under_it(cx: &mut TestAppContext) {
    let (wb, cx) = asked_after_tools(cx);
    let allow = decision_of(&wb, cx, "r1", "y");
    fold(&wb, cx);
    let (there, m) = (at(cx, allow), Modifiers::default());
    cx.simulate_mouse_move(there, None, m);
    cx.simulate_mouse_down(there, MouseButton::Left, m);
    later(cx, 300);
    assert!(!plays(&wb, cx, 1));
    let moved = decision_of(&wb, cx, "r1", "y");
    assert_ne!(allow, moved, "its row is another by now");
    let there = at(cx, moved);
    cx.simulate_mouse_move(there, Some(MouseButton::Left), m);
    cx.simulate_mouse_up(there, MouseButton::Left, m);
    cx.run_until_parked();
    let want = [("r1".to_string(), Decision::Allow)];
    assert_eq!(responses(&sent(&wb, cx)), want);
}

#[gpui::test]
fn a_click_on_a_folding_line_opens_what_it_stands_for(cx: &mut TestAppContext) {
    let (wb, cx) = asked_after_tools(cx);
    let group = (1..6)
        .map(|i| sel(format!("tools-1-{i}")))
        .find(|s| cx.debug_bounds(s).is_some())
        .expect("the line of the group");
    fold(&wb, cx);
    let there = at(cx, group);
    click(cx, there);
    wb.read_with(cx, |t, _| {
        let panel = t.tools.panel.as_ref().expect("the panel of the group");
        assert_eq!((panel.node, panel.first), (2, 0));
    });
}

/// What `/clear` takes away has no buttons any more while it fades: a click there is one on the
/// window.
#[gpui::test]
fn a_message_that_clear_takes_away_has_no_buttons(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_family(cx);
    later(cx, 1000);
    let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
    let message = at(cx, "msg-1-0");
    cx.simulate_mouse_move(message, None, Modifiers::default());
    cx.run_until_parked();
    let copy = at(cx, "copy-1-0");
    click(cx, copy);
    assert_eq!(copied(cx).as_deref(), Some("text 1"));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("mine".into()));
    sent(&wb, cx);

    tell(&wb, cx, cleared(1));
    assert!(plays(&wb, cx, 1));
    assert!(cx.debug_bounds("copy-1-0").is_none(), "it is gone at once");
    for there in [message, copy] {
        click(cx, there);
        assert!(plays(&wb, cx, 1), "a click does not cut it short");
        assert!(cx.debug_bounds("copy-1-0").is_none(), "nor comes it back");
    }
    assert_eq!(copied(cx).as_deref(), Some("mine"));
    assert_eq!(sent(&wb, cx), vec![]);
    wb.read_with(cx, |t, _| assert_eq!(t.scene.selected, Some(1)));
}

/// The first key opens a field and the rest is text: none is lost, wherever the change is by then.
#[gpui::test]
fn a_name_typed_while_tools_fold_is_whole(cx: &mut TestAppContext) {
    let (wb, cx) = asked_after_tools(cx);
    resolved(&wb, cx, "r1", false);
    later(cx, 1000);
    fold(&wb, cx);
    cx.simulate_keystrokes("e");
    cx.simulate_input("Fresh name");
    let name = wb.read_with(cx, |t, cx| {
        let f = t.renaming.as_ref()?;
        Some(f.input.read(cx).content.to_string())
    });
    assert_eq!(name.as_deref(), Some("Fresh name"));
}

#[gpui::test]
fn a_reason_typed_while_tools_fold_is_whole(cx: &mut TestAppContext) {
    let (wb, cx) = asked_after_tools(cx);
    fold(&wb, cx);
    cx.simulate_keystrokes("r");
    cx.simulate_input("not any day");
    let why = wb.read_with(cx, |t, cx| {
        let f = t.perm_reply.as_ref()?;
        Some(f.input.read(cx).content.to_string())
    });
    assert_eq!(why.as_deref(), Some("not any day"));
    assert!(responses(&sent(&wb, cx)).is_empty());
}

#[gpui::test]
fn what_is_typed_in_the_text_box_during_a_clear_stays_in_it(cx: &mut TestAppContext) {
    clerse_theme::motion::force_on();
    let (wb, cx) = open_family(cx);
    later(cx, 1000);
    tell(&wb, cx, cleared(1));
    assert!(plays(&wb, cx, 1));
    cx.simulate_keystrokes("i");
    cx.simulate_input("half ");
    later(cx, 2000);
    assert!(!plays(&wb, cx, 1));
    cx.simulate_input("a word");
    assert_eq!(box_text(&wb, cx), "half a word");
}
