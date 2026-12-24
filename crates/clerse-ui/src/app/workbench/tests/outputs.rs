use super::*;
use crate::canvas::scene::Body;
use crate::viewer::view_win;
use clerse_protocol::{CUT_MARK, ErrorCode, RpcError, ViewState};

const LINES: std::ops::RangeInclusive<usize> = 41..=130;

fn numbered() -> String {
    LINES
        .map(|n| format!("{n}\tlet value_{n} = {n};\n"))
        .collect()
}

fn ask() -> Call {
    Call::ToolOutput {
        node_id: 2,
        tool_use_id: "a".into(),
    }
}

fn change(wb: &Entity<Workbench>, cx: &mut VisualTestContext, f: impl FnOnce(&mut Model)) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            f(&mut l.model);
            l.dirty = true;
        });
    });
    draw(cx);
}

fn open_cut(
    card: usize,
    has_more: bool,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_with_views(cx);
    change(&wb, cx, |m| {
        let t = &mut m.nodes[1].content.tools[card];
        let whole = numbered();
        let short = whole.lines().take(40).collect::<Vec<_>>().join("\n");
        t.result = Some(format!("{short}\n{CUT_MARK}"));
        t.has_more = has_more;
    });
    (wb, cx)
}

fn answer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, call: &Call, text: &str) {
    let text = json!({ "text": text });
    change(wb, cx, |m| assert_eq!(m.on_response(call, Ok(text)), []));
}

fn drawn(wb: &Entity<Workbench>, cx: &mut VisualTestContext, view: i64) -> (u32, Vec<String>) {
    wb.read_with(cx, |t, cx| {
        match &t.windows[&view_win(view)].read(cx).win.body {
            Body::Code { first, lines, .. } => (*first, lines.to_vec()),
            Body::Terminal { lines, .. } => (0, lines.to_vec()),
            other => panic!("{other:?}"),
        }
    })
}

fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent(wb, cx);
    calls.retain(|c| matches!(c, Call::ToolOutput { .. }));
    calls
}

#[gpui::test]
fn a_cut_read_is_asked_for_once_and_shown_whole_where_it_was_scrolled(cx: &mut TestAppContext) {
    let (wb, cx) = open_cut(0, true, cx);
    assert_eq!(asked(&wb, cx), [ask()]);
    let (first, lines) = drawn(&wb, cx, 1);
    assert_eq!((first, lines.len()), (41, 41));
    assert_eq!(lines.last().unwrap(), CUT_MARK);
    change(&wb, cx, |_| {});
    assert_eq!(asked(&wb, cx), []);

    let place = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| t.windows[&view_win(1)].read(cx).scroll.clone())
    };
    let down = point(px(0.), px(-90.));
    place(cx).set_offset(down);
    draw(cx);
    assert_eq!(place(cx).offset(), down);
    let before = place(cx).max_offset().height;
    answer(&wb, cx, &ask(), &numbered());
    let (first, lines) = drawn(&wb, cx, 1);
    assert_eq!((first, lines.len()), (41, 90));
    assert_eq!(lines[0], "let value_41 = 41;");
    assert_eq!(lines[89], "let value_130 = 130;");
    assert_eq!(place(cx).offset(), down);
    assert!(place(cx).max_offset().height > before + px(400.));
    change(&wb, cx, |_| {});
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn a_cut_command_is_shown_whole_too(cx: &mut TestAppContext) {
    let (wb, cx) = open_cut(1, true, cx);
    let ask = Call::ToolOutput {
        node_id: 2,
        tool_use_id: "b".into(),
    };
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&ask));
    answer(&wb, cx, &ask, "one\ntwo\nthree");
    assert_eq!(drawn(&wb, cx, 2).1, ["$ ls", "one", "two", "three"]);
}

#[gpui::test]
fn a_closed_card_lets_go_of_its_text_and_an_open_one_asks_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_cut(0, true, cx);
    asked(&wb, cx);
    answer(&wb, cx, &ask(), &numbered());
    let text = wb.read_with(cx, |t, _| {
        let whole = t.live_ref().unwrap().model.whole_output(2, "a");
        std::sync::Arc::downgrade(whole.unwrap())
    });
    let show = |cx: &mut VisualTestContext, state| {
        change(&wb, cx, |m| {
            m.views.iter_mut().find(|v| v.id == 1).unwrap().state = state;
        });
    };
    show(cx, ViewState::Closed);
    draw(cx);
    assert_eq!(text.strong_count(), 0);
    assert_eq!(asked(&wb, cx), []);
    show(cx, ViewState::Open);
    assert_eq!(asked(&wb, cx), [ask()]);
    show(cx, ViewState::Closed);
    answer(&wb, cx, &ask(), &numbered());
    let late = |t: &Workbench| t.live_ref().unwrap().model.whole_output(2, "a").is_some();
    assert!(!wb.read_with(cx, |t, _| late(t)));
}

#[gpui::test]
fn after_a_lost_connection_it_asks_again_only_for_what_did_not_come(cx: &mut TestAppContext) {
    let (wb, cx) = open_cut(0, true, cx);
    assert_eq!(asked(&wb, cx), [ask()]);
    let again = |cx: &mut VisualTestContext| {
        change(&wb, cx, |m| m.on_closed("gone"));
        assert_eq!(asked(&wb, cx), []);
        change(&wb, cx, |m| drop(m.on_connected()));
        asked(&wb, cx)
    };
    assert_eq!(again(cx), [ask()]);
    assert_eq!(drawn(&wb, cx, 1).1.last().unwrap(), CUT_MARK);
    answer(&wb, cx, &ask(), &numbered());
    assert_eq!(again(cx), []);
    assert_eq!(drawn(&wb, cx, 1).1.len(), 90);
}

#[gpui::test]
fn a_refusal_leaves_the_short_text_and_is_not_asked_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_cut(0, true, cx);
    asked(&wb, cx);
    let no = RpcError::new(ErrorCode::NotFound, "no more output");
    change(&wb, cx, |m| assert_eq!(m.on_response(&ask(), Err(no)), []));
    change(&wb, cx, |_| {});
    assert_eq!(asked(&wb, cx), []);
    let (first, lines) = drawn(&wb, cx, 1);
    assert_eq!((first, lines.len()), (41, 41));
    assert_eq!(lines.last().unwrap(), CUT_MARK);
}

#[gpui::test]
fn a_reply_from_before_keeps_the_mark_and_asks_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_cut(0, false, cx);
    assert_eq!(asked(&wb, cx), []);
    assert_eq!(drawn(&wb, cx, 1).1.last().unwrap(), CUT_MARK);
}

#[gpui::test]
fn a_view_that_brings_its_call_is_shown_whole(cx: &mut TestAppContext) {
    let (wb, cx) = open_cut(0, true, cx);
    asked(&wb, cx);
    change(&wb, cx, |m| {
        let mut call = m.nodes[1].content.tools[0].clone();
        call.id = "far".into();
        let v = m.views.iter_mut().find(|v| v.id == 1).unwrap();
        (v.item.node_id, v.item.tool_use_id) = (Some(77), Some("far".into()));
        v.calls = vec![call];
    });
    let ask = Call::ToolOutput {
        node_id: 77,
        tool_use_id: "far".into(),
    };
    assert_eq!(asked(&wb, cx), std::slice::from_ref(&ask));
    answer(&wb, cx, &ask, &numbered());
    assert_eq!(drawn(&wb, cx, 1).1.len(), 90);
}
