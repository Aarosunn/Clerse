//! A window that shows no message (a new branch, a chat after `/clear`) is left and entered like
//! any other: what was typed in it stays there, and what is typed in it goes nowhere else.

use super::windows::head_of;
use super::*;
use clerse_protocol::NodeStatus;

type App<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

fn new_branch(id: NodeId, at: NodeId) -> clerse_protocol::Node {
    let mut n = heads_branch(node(id, Some(at), Role::User));
    n.status = NodeStatus::Draft;
    n
}

fn nodes() -> Vec<clerse_protocol::Node> {
    vec![
        said(1, None, Role::User, "a question"),
        said(2, Some(1), Role::Assistant, "an answer"),
        new_branch(3, 2),
        new_branch(4, 2),
    ]
}

/// The chat 1 with the unsent branches 3 and 4, all three with words in their boxes, 4 selected.
fn typed_in_all(cx: &mut TestAppContext) -> App<'_> {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes())));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1800.), px(1000.)));
    for (n, (id, text)) in TYPED.into_iter().enumerate() {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| l.model.select(Some(id)))
        });
        super::sections::settle(&wb, cx);
        if n == 0 {
            cx.simulate_keystrokes("enter");
        }
        cx.simulate_input(text);
    }
    super::sections::settle(&wb, cx);
    sent(&wb, cx);
    (wb, cx)
}

const TYPED: [(NodeId, &str); 3] = [(1, "for the chat"), (3, "for three"), (4, "for four")];

fn text_of(win: WinId) -> &'static str {
    TYPED.iter().find(|(n, _)| *n as WinId == win).unwrap().1
}

/// Window `win` is the selected one and the box has its words; every other window shows its own.
fn is_in(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId, how: &str) {
    super::sections::settle(wb, cx);
    let (selected, at) = wb.read_with(cx, |t, _| (t.scene.selected, t.composer_win));
    assert_eq!((selected, at), (Some(win), Some(win)), "{how}");
    assert_eq!(box_text(wb, cx), text_of(win), "{how}");
    for (n, text) in TYPED {
        let drawn = wb.read_with(cx, |t, cx| t.windows[&(n as WinId)].read(cx).draft.clone());
        let want = (n as WinId != win).then_some(text);
        assert_eq!(
            drawn.as_ref().map(|d| d.as_ref()),
            want,
            "{how}: the box of {n}"
        );
    }
}

#[derive(Debug, Clone, Copy)]
enum On {
    Head,
    Body,
    Box,
}

fn click_window(cx: &mut VisualTestContext, win: WinId, on: On) {
    let named = |cx: &mut VisualTestContext, s: String| {
        cx.debug_bounds(Box::leak(s.into_boxed_str())).unwrap()
    };
    let at = match on {
        On::Head => head_of(cx, win).center(),
        On::Body => named(cx, format!("win-{win}")).center(),
        On::Box => named(cx, format!("box-{win}")).center(),
    };
    click(cx, at);
}

/// The bug: the click found no message in a new branch, so the chat stayed selected, and a click
/// into the branch's box put the caret into the chat's.
#[gpui::test]
fn a_click_enters_a_window_without_a_message(cx: &mut TestAppContext) {
    let (wb, cx) = typed_in_all(cx);
    is_in(&wb, cx, 4, "typed last");
    for on in [On::Head, On::Body, On::Box] {
        for win in [1, 3, 4, 3, 1, 4] {
            click_window(cx, win, on);
            is_in(&wb, cx, win, &format!("a click on the {on:?} of {win}"));
        }
    }
}

#[gpui::test]
fn enter_sends_to_the_branch_whose_box_was_clicked(cx: &mut TestAppContext) {
    let (wb, cx) = typed_in_all(cx);
    click_window(cx, 1, On::Head);
    is_in(&wb, cx, 1, "the chat");
    click_window(cx, 3, On::Box);
    super::sections::settle(&wb, cx);
    cx.simulate_input("!");
    assert_eq!(box_text(&wb, cx), "for three!");
    cx.simulate_keystrokes("enter");
    let turns: Vec<_> = (sent(&wb, cx).into_iter())
        .filter_map(|c| match c {
            Call::TurnSend {
                node_id, prompt, ..
            } => Some((node_id, prompt)),
            _ => None,
        })
        .collect();
    assert_eq!(turns, [(3, "for three!".to_string())]);
}

#[gpui::test]
fn keys_and_another_workspace_come_back_to_it(cx: &mut TestAppContext) {
    let (wb, cx) = typed_in_all(cx);
    click_window(cx, 1, On::Head);
    is_in(&wb, cx, 1, "the chat");
    wb.update_in(cx, |t, w, cx| {
        w.focus(&t.focus);
        t.adopt_focus(w, cx);
    });
    let mut seen = vec![];
    for key in ["j", "j", "k", "k"] {
        cx.simulate_keystrokes(key);
        super::sections::settle(&wb, cx);
        let win = wb.read_with(cx, |t, _| t.scene.selected).unwrap();
        is_in(&wb, cx, win, key);
        seen.push(win);
    }
    assert!(seen.contains(&3) && seen.contains(&4), "{seen:?}");
    // The Hub and back.
    click_window(cx, 3, On::Head);
    wb.update_in(cx, |t, w, cx| {
        w.focus(&t.focus);
        t.adopt_focus(w, cx);
    });
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.simulate_keystrokes("tab");
    is_in(&wb, cx, 3, "back from the Hub");
    // Another workspace and back: wherever it opens, each window can be entered.
    open_workspace(&wb, cx, 2, &[]);
    open_workspace(&wb, cx, 1, &nodes());
    super::sections::settle(&wb, cx);
    for win in [1, 3, 4] {
        click_window(cx, win, On::Head);
        is_in(&wb, cx, win, "after another workspace");
    }
}

/// `/clear` leaves a chat without a message too.
#[gpui::test]
fn a_click_enters_a_cleared_chat(cx: &mut TestAppContext) {
    let (wb, cx) = typed_in_all(cx);
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(super::clear::cleared(1))),
    );
    super::sections::settle(&wb, cx);
    let empty = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        matches!(&w.body, Body::Thread { items, .. } if items.is_empty())
    });
    assert!(empty);
    for on in [On::Head, On::Body, On::Box] {
        click_window(cx, 3, on);
        is_in(&wb, cx, 3, "the branch");
        click_window(cx, 1, on);
        is_in(
            &wb,
            cx,
            1,
            &format!("a click on the {on:?} of the cleared chat"),
        );
    }
}
