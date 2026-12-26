use super::*;
use crate::canvas::scene::{Body, DiffKind};
use crate::viewer::view_win;
use clerse_protocol::{ErrorCode, RpcError, ToolCall};

const PLACES: usize = 40;
const SENT: usize = 3;

fn hunks(places: usize) -> serde_json::Value {
    let hunk = |n: usize| {
        let lines = ["-old", "+new", " same", " same", " same", " same"];
        json!({"old_start": n * 100 + 1, "new_start": n * 100 + 1, "lines": lines})
    };
    (0..places).map(hunk).collect()
}

fn edit(id: &str, file: &serde_json::Value, has_more: bool) -> ToolCall {
    let input = json!({"file_path": "/w/a.rs", "old_string": "old", "new_string": "new"});
    serde_json::from_value(
        json!({"id": id, "name": "Edit", "kind": "edit", "input": input,
        "result": "ok", "has_more": has_more, "files": [file]}),
    )
    .unwrap()
}

fn cut(kept: bool) -> ToolCall {
    let size = json!({"added": PLACES, "removed": PLACES, "places": PLACES});
    let cut = json!({"kind": "first_part", "size": size, "kept": kept});
    let file = json!({"path": "/w/a.rs", "hunks": hunks(SENT), "cut": cut});
    edit("a", &file, kept)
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

fn open(tool: ToolCall, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_with_view(cx);
    change(&wb, cx, |m| m.nodes[1].content.tools = vec![tool]);
    let item = tool_item(&wb, cx, 0);
    view_answer(&wb, cx, a_view(1, item));
    windows::stand_free(&wb, cx, view_win(1), 1100., 124.);
    (wb, cx)
}

fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = sent(wb, cx);
    calls.retain(|c| matches!(c, Call::ToolOutput { .. }));
    calls
}

fn ask(id: &str) -> Call {
    Call::ToolOutput {
        node_id: 2,
        tool_use_id: id.into(),
    }
}

fn whole() -> serde_json::Value {
    json!({"text": "ok", "files": [{"path": "/w/a.rs", "hunks": hunks(PLACES)}]})
}

fn answer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: &str) {
    change(wb, cx, |m| {
        assert_eq!(m.on_response(&ask(id), Ok(whole())), []);
    });
}

fn drawn(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (usize, Vec<String>) {
    wb.read_with(cx, |t, cx| {
        match &t.windows[&view_win(1)].read(cx).win.body {
            Body::Unified { rows, .. } => (
                rows.iter().filter(|r| r.kind == DiffKind::Added).count(),
                (rows.iter().filter(|r| r.kind == DiffKind::Gap))
                    .map(|r| r.text.clone())
                    .collect(),
            ),
            other => panic!("{other:?}"),
        }
    })
}

fn scrolled(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (f32, f32) {
    wb.read_with(cx, |t, cx| {
        let scroll = &t.windows[&view_win(1)].read(cx).scroll;
        (
            -f32::from(scroll.offset().y),
            scroll.max_offset().height.into(),
        )
    })
}

fn click(cx: &mut VisualTestContext, on: &'static str) {
    let at = cx.debug_bounds(on).expect(on).center();
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
}

fn place_shown(cx: &mut VisualTestContext) -> Option<usize> {
    (1..=PLACES).find(|n| cx.debug_bounds(sel(format!("diff-place-{n}"))).is_some())
}

#[gpui::test]
fn a_big_edit_is_asked_for_once_when_it_is_open_and_then_shown_whole(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(true), cx);
    assert_eq!(asked(&wb, cx), [ask("a")]);
    let (added, gaps) = drawn(&wb, cx);
    assert_eq!(added, SENT);
    assert_eq!(gaps.last().unwrap(), "\u{22ef} 74 more changed lines");
    change(&wb, cx, |_| {});
    assert_eq!(asked(&wb, cx), []);
    answer(&wb, cx, "a");
    let (added, gaps) = drawn(&wb, cx);
    assert_eq!((added, gaps.len()), (PLACES, PLACES - 1));
    assert_eq!(gaps.last().unwrap(), "\u{22ef} 95 unchanged lines");
    change(&wb, cx, |_| {});
    assert_eq!(asked(&wb, cx), []);
}

#[gpui::test]
fn a_refusal_leaves_the_first_part_of_an_edit(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(true), cx);
    asked(&wb, cx);
    let no = RpcError::new(ErrorCode::NotFound, "no more output");
    change(&wb, cx, |m| {
        assert_eq!(m.on_response(&ask("a"), Err(no)), []);
    });
    assert_eq!(asked(&wb, cx), []);
    let (added, gaps) = drawn(&wb, cx);
    assert_eq!(added, SENT);
    assert_eq!(gaps.last().unwrap(), "\u{22ef} 74 more changed lines");
}

#[gpui::test]
fn an_edit_over_the_limit_says_that_the_rest_was_not_kept(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(false), cx);
    assert_eq!(asked(&wb, cx), []);
    let (added, gaps) = drawn(&wb, cx);
    assert_eq!(added, SENT);
    let said = "\u{22ef} 74 more changed lines were not kept";
    assert_eq!(gaps.last().unwrap(), said);
}

#[gpui::test]
fn a_change_of_which_no_place_was_kept_has_no_arrows(cx: &mut TestAppContext) {
    let size = json!({"added": 1, "removed": 0, "places": 1});
    let cut = json!({"kind": "first_part", "size": size, "kept": false});
    let file = json!({"path": "/w/a.rs", "hunks": [], "cut": cut});
    let (wb, cx) = open(edit("a", &file, false), cx);
    let said = "\u{22ef} 1 more changed line was not kept";
    assert_eq!(drawn(&wb, cx), (0, vec![said.to_string()]));
    for arrow in ["diff-prev", "diff-next"] {
        assert!(cx.debug_bounds(arrow).is_none(), "{arrow}");
    }
    assert!(cx.debug_bounds("diff-hunks").is_some());
}

#[gpui::test]
fn every_big_edit_of_one_diff_is_asked_for(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(true), cx);
    asked(&wb, cx);
    let second = ToolCall {
        id: "b".into(),
        ..cut(true)
    };
    change(&wb, cx, |m| m.nodes[1].content.tools.push(second));
    assert_eq!(asked(&wb, cx), [ask("b")]);
    let said = "\u{22ef} 74 more changed lines";
    assert_eq!(drawn(&wb, cx).1.iter().filter(|g| *g == said).count(), 2);
    let unchanged = drawn(&wb, cx).1.len() - 2;
    assert_eq!(unchanged, 2 * (SENT - 1), "none across what is missing");
    answer(&wb, cx, "b");
    assert_eq!(drawn(&wb, cx).0, SENT + PLACES);
    answer(&wb, cx, "a");
    assert_eq!(drawn(&wb, cx).0, 2 * PLACES);
}

#[gpui::test]
fn a_big_edit_jumps_to_each_place_and_to_the_last(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(true), cx);
    asked(&wb, cx);
    answer(&wb, cx, "a");
    assert_eq!(place_shown(cx), Some(1));
    assert_eq!(scrolled(&wb, cx).0, 0.);

    click(cx, "diff-next");
    assert_eq!(place_shown(cx), Some(2));
    let second = scrolled(&wb, cx).0;
    click(cx, "diff-next");
    assert_eq!(place_shown(cx), Some(3));
    let step = scrolled(&wb, cx).0 - second;
    assert!(second > 50. && step > 50., "{second} {step}");
    click(cx, "diff-next");
    let next = scrolled(&wb, cx).0 - second - step;
    assert!((next - step).abs() < 1., "{next} {step}");

    click(cx, "diff-prev");
    click(cx, "diff-prev");
    click(cx, "diff-prev");
    assert_eq!(place_shown(cx), Some(1));
    click(cx, "diff-prev");
    assert_eq!(place_shown(cx), Some(PLACES));
    let (at, end) = scrolled(&wb, cx);
    assert!((at - end).abs() < 1., "the last place is seen: {at} {end}");
    assert!(end > step * (PLACES - 6) as f32, "{end}");
    click(cx, "diff-prev");
    assert_eq!(place_shown(cx), Some(PLACES - 1));
    click(cx, "diff-next");
    click(cx, "diff-next");
    assert_eq!(place_shown(cx), Some(1));
}

#[gpui::test]
fn the_place_that_is_named_follows_the_wheel(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(true), cx);
    asked(&wb, cx);
    answer(&wb, cx, "a");
    click(cx, "diff-next");
    let second = scrolled(&wb, cx).0;
    click(cx, "diff-next");
    let step = scrolled(&wb, cx).0 - second;
    let to = |cx: &mut VisualTestContext, y: f32| {
        wb.read_with(cx, |t, cx| {
            let scroll = &t.windows[&view_win(1)].read(cx).scroll;
            scroll.set_offset(point(px(0.), px(-y)));
        });
        draw(cx);
        place_shown(cx)
    };
    assert_eq!(to(cx, second + 8. * step + step / 2.), Some(10));
    click(cx, "diff-next");
    assert_eq!(place_shown(cx), Some(11));
    let off = scrolled(&wb, cx).0 - second - 9. * step;
    assert!(off.abs() < step / 20., "{off} {second} {step}");
    assert_eq!(to(cx, 0.), Some(1));
}

#[gpui::test]
fn after_a_zoom_the_head_still_names_the_last_place(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(true), cx);
    asked(&wb, cx);
    answer(&wb, cx, "a");
    click(cx, "diff-prev");
    assert_eq!(place_shown(cx), Some(PLACES));
    for zoom in [0.6, 1.4, 1.] {
        wb.update(cx, |t, cx| t.set_zoom(zoom, point(1200., 300.), cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
        assert_eq!(place_shown(cx), Some(PLACES), "at {zoom}");
    }
    click(cx, "diff-next");
    assert_eq!(place_shown(cx), Some(1));
}

fn set_width(wb: &Entity<Workbench>, cx: &mut VisualTestContext, w: f64) {
    wb.update_in(cx, |t, window, cx| {
        t.with_live(window, cx, |l| {
            let mut view = l.model.views[0].clone();
            view.place.as_mut().unwrap().w = w;
            l.model.apply(Event::ViewUpdated { view });
            l.dirty = true;
        });
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn when_lines_wrap_after_a_jump_the_head_names_the_place_at_the_top(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(true), cx);
    asked(&wb, cx);
    let long = format!(" {}", "same ".repeat(10));
    let whole = whole().to_string().replace(" same", &long);
    change(&wb, cx, |m| {
        let whole = serde_json::from_str(&whole).unwrap();
        assert_eq!(m.on_response(&ask("a"), Ok(whole)), []);
    });
    for _ in 1..12 {
        click(cx, "diff-next");
    }
    assert_eq!(place_shown(cx), Some(12));
    let (at, end) = scrolled(&wb, cx);

    set_width(&wb, cx, 330.);
    let (still_at, longer) = scrolled(&wb, cx);
    assert!(longer > end * 1.2, "the lines wrap: {end} {longer}");
    assert!((still_at - at).abs() < 1., "{at} {still_at}");
    let top = place_shown(cx).unwrap();
    assert!(top < 12, "{top}");
    click(cx, "diff-next");
    assert_eq!(place_shown(cx), Some(top + 1));
    assert!(scrolled(&wb, cx).0 > at);
    click(cx, "diff-prev");
    assert_eq!(place_shown(cx), Some(top));
    assert!(scrolled(&wb, cx).0 <= at);
}

#[gpui::test]
fn an_edit_without_lines_beside_a_big_one_is_no_place(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(false), cx);
    let empty_hunk = json!([{"old_start": 9000, "new_start": 9000, "lines": []}]);
    for hunks in [json!([]), empty_hunk] {
        let mut bare = edit("b", &json!({"path": "/w/a.rs", "hunks": hunks}), false);
        bare.input = json!({"file_path": "/w/a.rs"});
        let last = ToolCall {
            id: "c".into(),
            ..cut(false)
        };
        for (tools, places) in [
            (vec![cut(false), bare.clone(), last], 2 * SENT),
            (vec![cut(false), bare], SENT),
        ] {
            change(&wb, cx, |m| m.nodes[1].content.tools = tools);
            assert_eq!(drawn(&wb, cx).0, places);
            click(cx, "diff-next");
            click(cx, "diff-prev");
            assert_eq!(place_shown(cx), Some(1));
            click(cx, "diff-prev");
            assert_eq!(place_shown(cx), Some(places));
            click(cx, "diff-next");
        }
    }
}

#[gpui::test]
fn a_jump_waits_for_the_whole_edit_so_the_last_place_is_the_last(cx: &mut TestAppContext) {
    let (wb, cx) = open(cut(true), cx);
    assert_eq!(asked(&wb, cx), [ask("a")]);
    assert!(cx.debug_bounds("diff-hunks").is_some());
    assert!(
        cx.debug_bounds("diff-prev").is_none(),
        "only a part is here"
    );
    answer(&wb, cx, "a");
    click(cx, "diff-prev");
    assert_eq!(place_shown(cx), Some(PLACES));
}

#[gpui::test]
fn a_small_edit_has_no_way_to_jump(cx: &mut TestAppContext) {
    let file = json!({"path": "/w/a.rs", "hunks": hunks(3)});
    let (wb, cx) = open(edit("a", &file, false), cx);
    assert_eq!(asked(&wb, cx), []);
    assert!(cx.debug_bounds("diff-hunks").is_some());
    assert!(cx.debug_bounds("diff-next").is_none());
    answer(&wb, cx, "a");
    assert_eq!(drawn(&wb, cx).0, 3);
}
