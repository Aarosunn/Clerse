use super::side::settle;
use super::*;
use clerse_protocol::NodeStatus;
use gpui::Bounds;
use serde_json::Value;

const HEREDOC: &str = "cat > a.json <<'EOF'\n{\n  \"a\": 1\n}\nEOF\nnpm run check";

pub(super) fn ran(id: &str, input: Value) -> Value {
    json!({"id": id, "name": "Bash", "kind": "command", "input": input, "result": "ok"})
}

pub(super) fn chat_that_ran(
    cx: &mut TestAppContext,
    status: NodeStatus,
    tools: Vec<Value>,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1100.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[1].status = status;
        l.model.nodes[1].content.tools = serde_json::from_value(json!(tools)).unwrap();
        l.dirty = true;
    });
    settle(&wb, cx);
    land_rows(&wb, cx);
    sent(&wb, cx);
    (wb, cx)
}

fn many(n: usize) -> Vec<Value> {
    let command = |i| format!("cd dir{i} && make all | tail -n {i} && echo {i}\necho done {i}");
    let ran = |i| {
        ran(
            &format!("t{i}"),
            json!({"command": command(i), "description": format!("Build {i}")}),
        )
    };
    (0..n).map(ran).collect()
}

fn row(part: &str, i: usize) -> &'static str {
    sel(format!("tool{part}-1-{}-{i}", i + 1))
}

fn top(cx: &mut VisualTestContext, name: &'static str) -> Pixels {
    cx.debug_bounds(name).expect(name).top()
}

fn is_drawn(cx: &mut VisualTestContext, name: &'static str) -> bool {
    cx.debug_bounds(name).is_some()
}

fn cards_asked_for(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    (sent(wb, cx).into_iter())
        .filter_map(|c| match c {
            Call::ViewCreate { item, .. } => item.tool_use_id,
            _ => None,
        })
        .collect()
}

fn follows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> bool {
    wb.read_with(cx, |t, cx| t.windows[&1].read(cx).follow_tail)
}

#[gpui::test]
fn a_click_on_a_commands_row_opens_its_steps_in_place_and_the_next_closes_them(
    cx: &mut TestAppContext,
) {
    let described = json!({"command": "cd site && npm test", "description": "Run the tests"});
    let tools = vec![
        ran("a", described),
        ran("b", json!({"command": "ls | wc -l"})),
    ];
    let (wb, cx) = chat_that_ran(cx, NodeStatus::Done, tools);
    for i in [0, 1] {
        assert!(!is_drawn(cx, row("-steps", i)));
        click_on(cx, row("", i));
        settle(&wb, cx);
        let steps = cx.debug_bounds(row("-steps", i)).expect("its steps");
        let head: Bounds<Pixels> = cx.debug_bounds(row("", i)).unwrap();
        assert!(steps.top() >= head.bottom(), "{steps:?} under {head:?}");
        assert!(steps.size.height > head.size.height * 1.5, "two steps");
        assert!(!is_drawn(cx, row("-steps", 1 - i)), "the other row");
        assert_eq!(cards_asked_for(&wb, cx), [""; 0]);
        click_on(cx, row("", i));
        settle(&wb, cx);
        assert!(!is_drawn(cx, row("-steps", i)));
        assert_eq!(cards_asked_for(&wb, cx), [""; 0]);
    }
}

#[gpui::test]
fn the_output_button_of_an_open_row_opens_the_card_with_the_output(cx: &mut TestAppContext) {
    let tools = vec![
        ran("a", json!({"command": "ls"})),
        ran("b", json!({"command": "pwd"})),
    ];
    let (wb, cx) = chat_that_ran(cx, NodeStatus::Done, tools);
    assert!(!is_drawn(cx, row("-output", 1)));
    click_on(cx, row("", 1));
    settle(&wb, cx);
    click_on(cx, row("-output", 1));
    assert_eq!(cards_asked_for(&wb, cx), ["b"]);
    settle(&wb, cx);
    assert!(is_drawn(cx, row("-steps", 1)), "the row stays open");
}

#[gpui::test]
fn a_heredoc_in_an_open_row_shows_its_text_after_a_click(cx: &mut TestAppContext) {
    let (wb, cx) = chat_that_ran(
        cx,
        NodeStatus::Done,
        vec![ran("a", json!({"command": HEREDOC}))],
    );
    click_on(cx, row("", 0));
    settle(&wb, cx);
    let (fold, text) = ("tool-heredoc-1-1-0-1", "tool-heredoc-text-1-1-0-1");
    let height =
        |cx: &mut VisualTestContext| cx.debug_bounds(row("-steps", 0)).unwrap().size.height;
    let folded = height(cx);
    assert!(!is_drawn(cx, text));
    click_on(cx, fold);
    settle(&wb, cx);
    let shown = cx
        .debug_bounds(text)
        .expect("the text of the heredoc")
        .size
        .height;
    assert!(shown > px(40.), "its three lines: {shown:?}");
    assert!((height(cx) - folded - shown).abs() < px(1.));
    click_on(cx, fold);
    settle(&wb, cx);
    assert!(!is_drawn(cx, text));
    assert_eq!(height(cx), folded);
}

#[gpui::test]
fn nothing_above_a_row_moves_when_it_opens(cx: &mut TestAppContext) {
    let (wb, cx) = chat_that_ran(cx, NodeStatus::Streaming, many(60));
    let view = wb.read_with(cx, |t, _| t.windows[&1].clone());
    assert!(
        follows(&wb, cx),
        "the reply runs, so the list is at its end"
    );
    let end = view.read_with(cx, |w, _| w.scroll.offset().y);
    assert!(end < px(-300.), "more rows than fit: {end:?}");
    for clicked in [59, 57] {
        let seen = [clicked - 3, clicked - 1, clicked].map(|i| row("", i));
        let before = seen.map(|name| top(cx, name));
        click_on(cx, row("", clicked));
        settle(&wb, cx);
        assert!(is_drawn(cx, row("-steps", clicked)));
        for (name, before) in seen.into_iter().zip(before) {
            assert!(
                (top(cx, name) - before).abs() < px(1.),
                "{name}, {clicked} opened"
            );
        }
        assert!(!follows(&wb, cx), "its steps are below the end of the view");
        click_on(cx, row("", clicked));
        settle(&wb, cx);
        assert!(follows(&wb, cx), "closed again, the list is at its end");
    }

    view.update(cx, |w, cx| {
        w.follow_tail = false;
        w.scroll.set_offset(point(px(0.), end / 2.));
        cx.notify();
    });
    settle(&wb, cx);
    let in_view = |cx: &mut VisualTestContext, i: &usize| {
        let list = view.read_with(cx, |w, _| w.scroll.bounds());
        let row = cx.debug_bounds(row("", *i));
        row.is_some_and(|r| r.top() > list.top() + px(80.) && r.bottom() < list.bottom())
    };
    let first = (0..60).find(|i| in_view(cx, i)).expect("a row in view");
    let seen = [first - 1, first, first + 4].map(|i| row("", i));
    let before = seen.map(|name| top(cx, name));
    click_on(cx, row("", first + 4));
    settle(&wb, cx);
    assert_eq!(seen.map(|name| top(cx, name)), before);
    click_on(cx, row("", first));
    settle(&wb, cx);
    assert_eq!(
        seen[..2].iter().map(|n| top(cx, n)).collect::<Vec<_>>(),
        before[..2]
    );
    assert!(
        top(cx, seen[2]) > before[2] + px(40.),
        "what is below makes room"
    );
}

#[gpui::test]
fn a_risky_step_is_marked_on_the_closed_row_and_at_its_step(cx: &mut TestAppContext) {
    let input = json!({"command": "npm ci && rm -rf dist", "description": "Start anew"});
    let (wb, cx) = chat_that_ran(cx, NodeStatus::Done, vec![ran("a", input)]);
    let head = cx.debug_bounds(row("", 0)).unwrap();
    let mark = cx.debug_bounds("tool-risk").expect("a mark while closed");
    assert!(head.contains(&mark.center()), "{mark:?} in {head:?}");
    assert!(!is_drawn(cx, "step-risk"));
    click_on(cx, row("", 0));
    settle(&wb, cx);
    assert!(is_drawn(cx, "tool-risk"), "the row keeps its mark");
    let steps = cx.debug_bounds(row("-steps", 0)).unwrap();
    let mark = cx.debug_bounds("step-risk").expect("a mark at the step");
    assert!(steps.contains(&mark.center()), "{mark:?} in {steps:?}");
    assert!(
        mark.center().y > steps.center().y,
        "at the second of two steps"
    );
}

#[gpui::test]
fn a_risk_in_the_text_of_a_heredoc_is_marked_beside_its_fold(cx: &mut TestAppContext) {
    let input = json!({"command": "echo \"$(cat <<E)\"\nhi $(rm x)\nE\nls"});
    let (wb, cx) = chat_that_ran(cx, NodeStatus::Done, vec![ran("a", input)]);
    click_on(cx, row("", 0));
    settle(&wb, cx);
    let fold = cx.debug_bounds("tool-heredoc-1-1-0-1").unwrap();
    let mark = cx.debug_bounds("step-risk").expect("a mark at the fold");
    assert!(mark.left() > fold.right(), "{mark:?} after {fold:?}");
    assert!(mark.center().y > fold.top() && mark.center().y < fold.bottom());
}

#[gpui::test]
fn the_mark_of_a_long_command_stays_in_its_row(cx: &mut TestAppContext) {
    let command = format!("eval \"rm {}\"", "a-long-name ".repeat(60));
    let (_, cx) = chat_that_ran(
        cx,
        NodeStatus::Done,
        vec![ran("a", json!({"command": command}))],
    );
    let note = cx.debug_bounds("tool-note").unwrap();
    let mark = cx.debug_bounds("tool-risk").expect("a mark while closed");
    assert!(mark.right() <= note.left(), "{mark:?} before {note:?}");
    assert!(mark.size.width > px(40.));
}

#[gpui::test]
fn a_command_that_only_names_a_risky_one_has_no_mark(cx: &mut TestAppContext) {
    let tools = vec![ran("a", json!({"command": "echo 'rm -rf dist' && ls"}))];
    let (wb, cx) = chat_that_ran(cx, NodeStatus::Done, tools);
    click_on(cx, row("", 0));
    settle(&wb, cx);
    assert!(is_drawn(cx, row("-steps", 0)));
    assert!(!is_drawn(cx, "tool-risk") && !is_drawn(cx, "step-risk"));
}
