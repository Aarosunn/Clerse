use super::clear::{cleared, later, tell};
use super::composer::pick_model;
use super::outline::{LEFT_POPUPS, press_left_popup};
use super::unsent::{app, chat};
use super::*;
use crate::state::side_windows::{SideKey, SideKind};
use clerse_protocol::{Driver, NodeStatus};
use clerse_theme::components::{AgentLook, PickAt};
use clerse_theme::tokens::{
    ACCENT, ACCENT_TEXT, ANTIGRAVITY_COLOURS, AgentColours, BRANCH_WINDOW, BRICK, BUBBLE_FILL,
    CANVAS_DOT, CHAT_BOX, CHAT_CONTROL, CHAT_LINE, CHAT_METER, CHAT_PILL, CHAT_PILL_HOVER,
    CHAT_RAISED, CHAT_WINDOW, CHECKBOX_BORDER, CLAUDE_COLOURS, CLAY_HAIRLINE, CODEX_COLOURS, CREAM,
    FIGURE_PANEL, FORMULA_UNREAD, Grey, MARK_ANTIGRAVITY_EYE, MARK_CODEX_EYE, MODE_REQUEST,
    MODE_REQUEST_TEXT, PERM_CARD_LINE, PERM_CARD_TEXT, PILL_FOCUS, POPOUT_LINE, POPOUT_LINE_FOCUS,
    QUOTE_LINE, SECTION_BOX_DIM_A, SECTION_LINE, SECTION_LINE_WAITING, SEGMENT_SELECTED,
    SEND_QUIET, SIDE_FACTS_LINE, TAB_UNSELECTED_FILL, TEXT, WAIT_COUNTDOWN, color_a,
};

fn paths_of_mark(cx: &mut VisualTestContext) -> Vec<String> {
    let mark = ["tail-mark", "idle-mark"].map(|m| cx.debug_bounds(m));
    let mark = mark.into_iter().flatten().next().expect("a mark is drawn");
    let scale = cx.update(|w, _| w.scale_factor());
    let inside = |line: &String| {
        let mut at = line
            .split([' ', 'x'])
            .map(|n| n.parse::<f32>().unwrap_or(f32::NAN) / scale);
        let [x, y, w, h] = std::array::from_fn(|_| px(at.next().unwrap_or(f32::NAN)));
        let near = px(4.);
        let across = x >= mark.left() - near && x + w <= mark.right() + near;
        across && y >= mark.top() - near && y + h <= mark.top() + mark.size.width + near
    };
    let paths = cx.scene().into_iter().filter(|l| l.contains(" path "));
    paths.filter(inside).collect()
}

fn with(paths: &[String], colour: u32) -> usize {
    let gpui::Hsla { h, s, l, .. } = color(colour);
    let colour = format!("h: {h:?}, s: {s:?}, l: {l:?}");
    paths.iter().filter(|l| l.contains(&colour)).count()
}

fn hue_of(path: &str) -> f32 {
    let from = path.split("h: ").nth(1).unwrap();
    from.split(',').next().unwrap().parse().unwrap()
}

fn answered_by(account: i64) -> Vec<clerse_protocol::Node> {
    let mut nodes = chat(NodeStatus::Done);
    nodes.truncate(2);
    nodes.iter_mut().for_each(|n| n.account_id = account);
    nodes
}

fn draw_orders(paths: &[String]) -> usize {
    let order = |l: &String| {
        l.split(" path ")
            .nth(1)?
            .split(' ')
            .next()?
            .parse::<u32>()
            .ok()
    };
    let orders: HashSet<_> = paths.iter().map(|l| order(l).unwrap()).collect();
    orders.len()
}

#[gpui::test]
fn the_mark_of_a_chat_has_the_colours_of_its_cli(cx: &mut TestAppContext) {
    let (claude, codex, agy) = (CREAM, MARK_CODEX_EYE, MARK_ANTIGRAVITY_EYE);
    for (account, eye, paths, orders) in [(1, claude, 2, 1), (4, codex, 31, 1), (3, agy, 31, 1)] {
        let (_, cx) = app(cx, answered_by(account));
        let drawn = paths_of_mark(cx);
        let cost = (drawn.len(), draw_orders(&drawn));
        assert_eq!(cost, (paths, orders), "account {account}: {drawn:#?}");
        let plain = drawn.iter().filter(|l| l.contains("Solid(")).count();
        assert_eq!(plain, paths, "a gradient moves with the part in sight");
        let eyes = [claude, codex, agy].map(|of| with(&drawn, of));
        assert_eq!(eyes, [claude, codex, agy].map(|of| usize::from(of == eye)));
        assert_eq!(with(&drawn, BRICK), usize::from(eye == claude));
        let of = |hues: std::ops::Range<f32>| {
            let hues = drawn.iter().filter(|l| hues.contains(&hue_of(l)));
            hues.count() > 5
        };
        let blue_red_green = [of(0.55..0.75), of(0.0..0.1), of(0.2..0.45)];
        assert_eq!(blue_red_green, [eye != claude, eye == agy, eye == agy]);
    }
}

#[gpui::test]
fn a_chat_that_goes_on_with_another_cli_changes_its_mark(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, answered_by(1));
    pick_model(&wb, cx, 3, PickAt::Model(0));
    draw(cx);
    assert_eq!(
        with(&paths_of_mark(cx), BRICK),
        1,
        "nothing was sent to it yet"
    );
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for (id, parent, role) in [(4, 2, Role::User), (5, 4, Role::Assistant)] {
            let mut n = node(id, Some(parent), role);
            n.content.text = "more".into();
            n.account_id = 4;
            l.model.nodes.push(n);
        }
        l.dirty = true;
    });
    draw(cx);
    draw(cx);
    assert_eq!(with(&paths_of_mark(cx), MARK_CODEX_EYE), 1);
}

#[gpui::test]
fn a_new_chat_shows_the_cli_that_is_picked_for_it(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, vec![]);
    assert_eq!(with(&paths_of_mark(cx), BRICK), 1);
    for (account, colour, own) in [
        (2, MARK_ANTIGRAVITY_EYE, ANTIGRAVITY_COLOURS),
        (3, MARK_CODEX_EYE, CODEX_COLOURS),
    ] {
        pick_model(&wb, cx, account, PickAt::Model(0));
        draw(cx);
        assert_eq!(with(&paths_of_mark(cx), colour), 1);
        assert_eq!(fill_of_send(cx), format!("{:?}", color(own.send)));
        let tint = [color_a(own.section_a), color(own.section_line)].map(|c| format!("{c:?}"));
        assert_eq!(fill_and_line_of_section(cx, crate::derive::NO_CHAT), tint);
    }
}

fn all_with(cx: &mut VisualTestContext, colours: [u32; 2]) -> [usize; 2] {
    draw(cx);
    let paths = cx.scene().into_iter().filter(|l| l.contains(" path "));
    let paths: Vec<_> = paths.collect();
    colours.map(|colour| with(&paths, colour))
}

fn eyes(cx: &mut VisualTestContext) -> [usize; 2] {
    all_with(cx, [CREAM, MARK_CODEX_EYE])
}

#[gpui::test]
fn a_branch_with_nothing_sent_shows_the_cli_that_is_picked_for_it(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(3));
        l.dirty = true;
    });
    assert_eq!(eyes(cx), [2, 0]);
    pick_model(&wb, cx, 3, PickAt::Model(0));
    assert_eq!(eyes(cx), [1, 1], "the chat it left keeps its own");
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[2].status = NodeStatus::Done;
        l.model.nodes[2].account_id = 4;
        l.model.nodes.push(clerse_protocol::Node {
            account_id: 4,
            ..node(4, Some(3), Role::Assistant)
        });
        l.dirty = true;
    });
    assert_eq!(eyes(cx), [1, 1]);
    pick_model(&wb, cx, 1, PickAt::Model(0));
    assert_eq!(eyes(cx), [1, 1], "nothing was sent to it yet");
}

#[gpui::test]
fn a_cleared_branch_shows_the_cli_that_is_picked_for_it(cx: &mut TestAppContext) {
    for (is_cleared, picked) in [(false, [2, 0]), (true, [1, 1])] {
        let mut nodes = chat(NodeStatus::Done);
        nodes[2].status = NodeStatus::Done;
        nodes.push(node(4, Some(3), Role::Assistant));
        let (wb, cx) = app(cx, nodes);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.select(Some(3));
            l.dirty = true;
        });
        draw(cx);
        if is_cleared {
            tell(&wb, cx, cleared(3));
            later(cx, 2000);
        }
        assert_eq!(eyes(cx), [2, 0]);
        pick_model(&wb, cx, 3, PickAt::Model(0));
        assert_eq!(eyes(cx), picked, "cleared: {is_cleared}");
    }
}

const PATH_EDGE: f32 = 0.5;

fn bar_of(cx: &mut VisualTestContext, tab: &'static str) -> String {
    later(cx, 2000);
    let tab = cx.debug_bounds(tab).expect("the window has a bar");
    let scale = cx.update(|w, _| w.scale_factor());
    let near = |a: f32, b: Pixels| (a / scale - f32::from(b)).abs() < 2.;
    let scene = cx.scene();
    let fills = scene.iter().filter_map(|line| {
        let ([x, y, _, h], look) = drawn_at(line)?;
        let h = h - 2. * PATH_EDGE;
        let is_bar = near(x, tab.left()) && near(y, tab.top()) && near(h, tab.size.height);
        look.split_once(" path ").filter(|_| is_bar)
    });
    let fills: Vec<_> = fills.map(|(_, look)| look).collect();
    let [bar] = fills[..] else {
        panic!("a bar is one shape: {fills:?}")
    };
    let first = bar.split_once("Hsla {").expect("a bar has a colour").1;
    format!("Hsla {{{}}}", first.split_once('}').unwrap().0)
}

#[gpui::test]
fn the_bar_of_the_picked_chat_has_the_colour_of_its_cli(cx: &mut TestAppContext) {
    let [claude, codex, agy] = [1, 4, 3].map(|account| {
        let (_, cx) = app(cx, answered_by(account));
        bar_of(cx, "win-tab-frame-1")
    });
    let own = [CLAUDE_COLOURS, CODEX_COLOURS, ANTIGRAVITY_COLOURS];
    let own = own.map(|of| format!("{:?}", color(of.bar)));
    assert_eq!([claude, codex, agy], own);
}

#[gpui::test]
fn the_bar_of_a_branch_with_nothing_sent_has_the_colour_of_the_picked_cli(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    super::unsent::select(&wb, cx, 3);
    later(cx, 2000);
    let (marks, bar) = (2, 1);
    assert_eq!(all_with(cx, [BRICK, CODEX_COLOURS.bar]), [marks + bar, 0]);
    pick_model(&wb, cx, 3, PickAt::Model(0));
    assert_eq!(all_with(cx, [BRICK, CODEX_COLOURS.bar]), [marks - 1, bar]);
}

fn colours_in(look: &str) -> Vec<String> {
    let colours = look.split("Hsla {").skip(1);
    let colours = colours.map(|c| format!("Hsla {{{}}}", c.split_once('}').unwrap().0));
    colours.collect()
}

fn place_of(cx: &mut VisualTestContext, name: &'static str) -> [f32; 4] {
    let b = cx.debug_bounds(name);
    let b = b.unwrap_or_else(|| panic!("{name} is not drawn"));
    [b.left(), b.top(), b.size.width, b.size.height].map(f32::from)
}

fn fill_of_send(cx: &mut VisualTestContext) -> String {
    later(cx, 2000);
    let button = place_of(cx, "composer-send");
    let scale = cx.update(|w, _| w.scale_factor());
    let near = |a: f32, b: f32| (a / scale - b).abs() < 1.;
    let scene = cx.scene();
    let fills = scene.iter().filter_map(|line| {
        let (at, look) = drawn_at(line)?;
        let is_button = at.into_iter().zip(button).all(|(a, b)| near(a, b));
        (is_button && look.contains(" quad ")).then(|| colours_in(look).swap_remove(0))
    });
    let fills: Vec<_> = fills.collect();
    let [fill] = &fills[..] else {
        panic!("a button is one shape: {fills:?}")
    };
    fill.clone()
}

fn fill_and_line_of_section(cx: &mut VisualTestContext, chat: i64) -> [String; 2] {
    later(cx, 2000);
    let [left, top, width, height] = place_of(cx, sel(format!("chat-section-{chat}")));
    let scale = cx.update(|w, _| w.scale_factor());
    let near = |a: f32, b: f32| (a / scale - b).abs() < 2.;
    let scene = cx.scene();
    let shapes = scene.iter().filter_map(|line| {
        let ([x, y, w, h], look) = drawn_at(line)?;
        let ends = near(x, left) && near(x + w, left + width) && near(y + h, top + height);
        ends.then(|| (w, colours_in(look)))
    });
    let mut fill_then_line: Vec<_> = shapes.collect();
    fill_then_line.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    let colours: Vec<_> = fill_then_line.into_iter().flat_map(|(_, c)| c).collect();
    colours.try_into().expect("a section is a fill and a line")
}

fn drawn_in(cx: &mut VisualTestContext, name: &'static str) -> Vec<([f32; 4], String)> {
    let [left, top, width, height] = place_of(cx, name);
    let scale = cx.update(|w, _| w.scale_factor());
    let scene = cx.scene();
    let drawn = scene.iter().filter_map(|line| {
        let (at, look) = drawn_at(line)?;
        let [x, y, w, h] = at.map(|n| n / scale);
        let across = x >= left - 2. && x + w <= left + width + 2.;
        let down = y >= top - 2. && y + h <= top + height + 2.;
        (across && down).then(|| ([x, y, w, h], look.to_string()))
    });
    drawn.collect()
}

fn colours_inside(cx: &mut VisualTestContext, name: &'static str) -> HashSet<String> {
    let [left, top, width, height] = place_of(cx, name);
    let scale = cx.update(|w, _| w.scale_factor());
    let scene = cx.scene();
    let inside = scene.iter().filter_map(|line| {
        let (at, look) = drawn_at(line)?;
        let [x, y, w, h] = at.map(|n| n / scale);
        let (x, y) = (x + w / 2., y + h / 2.);
        let is_inside = x > left && x < left + width && y > top && y < top + height;
        is_inside.then(|| colours_in(look))
    });
    inside.flatten().collect()
}

fn inks_of(cx: &mut VisualTestContext, name: &'static str) -> HashSet<String> {
    let drawn = drawn_in(cx, name).into_iter();
    let inks = drawn.filter(|(_, look)| look.contains(" sprite "));
    inks.flat_map(|(_, look)| colours_in(&look)).collect()
}

pub(super) fn said_as(colour: u32) -> String {
    format!("{:?}", color(colour))
}

#[gpui::test]
fn the_send_button_and_the_title_of_the_picked_chat_have_the_colours_of_its_cli(
    cx: &mut TestAppContext,
) {
    super::zoom_places::with_fonts(cx);
    let own = [CLAUDE_COLOURS, CODEX_COLOURS, ANTIGRAVITY_COLOURS];
    for (account, own) in [1, 4, 3].into_iter().zip(own) {
        let (_, cx) = app(cx, answered_by(account));
        let [send, title] = [own.send, own.title].map(said_as);
        assert_eq!(fill_of_send(cx), send, "account {account}");
        let title = HashSet::from([title]);
        assert_eq!(inks_of(cx, "win-title"), title, "account {account}");
    }
}

#[gpui::test]
fn the_message_box_and_its_branch_tab_have_the_grey_of_its_cli(cx: &mut TestAppContext) {
    for (account, grey) in [
        (1, CHAT_BOX.claude),
        (4, CHAT_BOX.codex),
        (3, CHAT_BOX.antigravity),
    ] {
        let (_, cx) = app(cx, answered_by(account));
        later(cx, 2000);
        for name in ["composer-box", "composer-branch"] {
            let fills = fills_under(cx, name);
            assert!(
                fills.contains(&said_as(grey)),
                "{account}, {name}: {fills:?}"
            );
        }
    }
}

#[gpui::test]
fn the_send_button_under_the_pointer_is_a_lighter_one_of_its_own_colour(cx: &mut TestAppContext) {
    let own = [CLAUDE_COLOURS, CODEX_COLOURS, ANTIGRAVITY_COLOURS];
    for (account, own) in [1, 4, 3].into_iter().zip(own) {
        let (_, cx) = app(cx, answered_by(account));
        later(cx, 2000);
        let at = cx.debug_bounds("composer-send").unwrap().center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        let hover = format!("{:?}", color(own.send_hover));
        assert_eq!(fill_of_send(cx), hover, "account {account}");
    }
}

#[gpui::test]
fn the_section_of_the_picked_chat_is_tinted_as_its_bar(cx: &mut TestAppContext) {
    let own = [CLAUDE_COLOURS, CODEX_COLOURS, ANTIGRAVITY_COLOURS];
    for (account, own) in [1, 4, 3].into_iter().zip(own) {
        let (_, cx) = app(cx, answered_by(account));
        let tint = [color_a(own.section_a), color(own.section_line)].map(|c| format!("{c:?}"));
        assert_eq!(fill_and_line_of_section(cx, 1), tint, "account {account}");
    }
}

#[gpui::test]
fn a_section_with_branches_is_tinted_as_the_one_that_is_picked(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    super::unsent::select(&wb, cx, 3);
    pick_model(&wb, cx, 3, PickAt::Model(0));
    for (picked, own) in [(3, CODEX_COLOURS), (2, CLAUDE_COLOURS)] {
        super::unsent::select(&wb, cx, picked);
        let tint = [color_a(own.section_a), color(own.section_line)].map(|c| format!("{c:?}"));
        assert_eq!(fill_and_line_of_section(cx, 1), tint, "message {picked}");
    }
}

#[gpui::test]
fn a_section_that_waits_for_the_user_has_the_red_line_of_every_cli(cx: &mut TestAppContext) {
    let mut nodes = chat(NodeStatus::Streaming);
    nodes[..2].iter_mut().for_each(|n| n.account_id = 4);
    let (wb, cx) = app(cx, nodes);
    super::unsent::select(&wb, cx, 2);
    tell(&wb, cx, Event::ControlRequest(permission("r", 1)));
    let tint = [
        color_a(CODEX_COLOURS.section_a),
        color(SECTION_LINE_WAITING),
    ];
    assert_eq!(
        fill_and_line_of_section(cx, 1),
        tint.map(|c| format!("{c:?}"))
    );
}

#[gpui::test]
fn the_section_of_a_chat_that_is_not_picked_has_no_tint_of_its_cli(cx: &mut TestAppContext) {
    let mut nodes = answered_by(4);
    for (id, parent, role) in [(10, None, Role::User), (11, Some(10), Role::Assistant)] {
        nodes.push(node(id, parent, role));
    }
    let (wb, cx) = app(cx, nodes);
    super::unsent::select(&wb, cx, 11);
    let neutral = [color_a(SECTION_BOX_DIM_A), color(SECTION_LINE)].map(|c| format!("{c:?}"));
    assert_eq!(fill_and_line_of_section(cx, 1), neutral);
}

fn numbers_of(colour: &str) -> [f32; 4] {
    let words = colour.split([' ', ',', '}']);
    let numbers: Vec<_> = words.filter_map(|w| w.parse().ok()).collect();
    numbers.try_into().expect("a colour has four numbers")
}

fn is_brown(colour: &str) -> bool {
    let [h, s, l, a] = numbers_of(colour);
    let is_warm = !(1. / 6. ..=11. / 12.).contains(&h);
    is_warm && s > 0.02 && l < 0.35 && a > 0.
}

fn shapes_of_window(cx: &mut VisualTestContext, name: &'static str) -> Vec<([f32; 4], String)> {
    let shapes = drawn_in(cx, name).into_iter();
    let shapes = shapes.filter(|(_, look)| look.contains(" quad ") || look.contains(" path "));
    let shapes: Vec<_> = shapes.collect();
    assert!(shapes.len() > 10, "the window is drawn: {shapes:#?}");
    shapes
}

fn fills_under(cx: &mut VisualTestContext, name: &'static str) -> Vec<String> {
    let [left, top, width, height] = place_of(cx, name);
    let (at_x, at_y) = (left + width / 2., top + height / 2.);
    let scale = cx.update(|w, _| w.scale_factor());
    let scene = cx.scene();
    let fills = scene.iter().filter_map(|line| {
        let (at, look) = drawn_at(line)?;
        let [x, y, w, h] = at.map(|n| n / scale);
        let is_under = x < at_x && at_x < x + w && y < at_y && at_y < y + h;
        let is_shape = look.contains(" quad ") || look.contains(" path ");
        (is_under && is_shape).then(|| colours_in(look).swap_remove(0))
    });
    fills.collect()
}

const NOT_OF_THE_WINDOW: [u32; 3] = [CANVAS_DOT, TAB_UNSELECTED_FILL, SEND_QUIET];

fn browns_of_window(cx: &mut VisualTestContext, name: &'static str) -> Vec<String> {
    let browns = browns_other_than(cx, name, &NOT_OF_THE_WINDOW);
    browns.iter().map(|shape| format!("{shape:?}")).collect()
}

fn browns_other_than(
    cx: &mut VisualTestContext,
    name: &'static str,
    let_through: &[u32],
) -> Vec<([f32; 4], String)> {
    browns_among(shapes_of_window(cx, name), let_through)
}

fn browns_among(shapes: Vec<([f32; 4], String)>, let_through: &[u32]) -> Vec<([f32; 4], String)> {
    let let_through: Vec<_> = let_through.iter().copied().map(said_as).collect();
    let is_left = |colour: &String| is_brown(colour) && !let_through.contains(colour);
    let browns = (shapes.into_iter()).filter(|(_, look)| colours_in(look).iter().any(is_left));
    browns.collect()
}

const OF_EVERY_KIND: &str = "A `name` in a line.

> A quote.

```rust
let a = 1;
```

| a | b |
|---|---|
| 1 | 2 |

---

- [ ] one";

fn with_every_kind(account: i64) -> Vec<clerse_protocol::Node> {
    let mut nodes = chat(NodeStatus::Done);
    nodes.iter_mut().for_each(|n| n.account_id = account);
    nodes[1].content.text = OF_EVERY_KIND.into();
    nodes[1].content.tools = vec![clerse_protocol::ToolCall {
        id: "t".into(),
        name: "Bash".into(),
        kind: clerse_protocol::ToolKind::Command,
        input: json!({"command": "ls"}),
        result: Some("a.rs".into()),
        text_offset: Some(0),
        ..Default::default()
    }];
    nodes
}

#[gpui::test]
fn a_window_of_another_cli_has_no_brown_in_it_picked_or_not(cx: &mut TestAppContext) {
    for account in [4, 3] {
        let (wb, cx) = app(cx, with_every_kind(account));
        for picked in [2, 3] {
            super::unsent::select(&wb, cx, picked);
            later(cx, 2000);
            for name in ["win-1", "win-3"] {
                let browns = browns_of_window(cx, name);
                assert!(
                    browns.is_empty(),
                    "account {account}, {picked} is picked, {name}: {browns:#?}"
                );
            }
        }
    }
}

#[gpui::test]
fn nothing_turns_brown_under_the_pointer_in_a_window_of_another_cli(cx: &mut TestAppContext) {
    for account in [4, 3] {
        let mut nodes = with_every_kind(account);
        nodes.truncate(2);
        let (_, cx) = app(cx, nodes);
        later(cx, 2000);
        for (row, name) in [
            ("win-1", "win-mode-frame-1"),
            ("win-1", "tool-1-1-0"),
            ("tool-1-1-0", "tool-min-1-1-0"),
            ("msg-1-0", "copy-1-0"),
            ("reply-1-2", "rcopy-1-2"),
            ("win-1", "composer-attach"),
            ("win-1", "composer-model"),
        ] {
            let mut point_at = |name| {
                let [x, y, w, h] = place_of(cx, name);
                let at = gpui::point(px(x + w / 2.), px(y + h / 2.));
                cx.simulate_mouse_move(at, None, Modifiers::default());
                later(cx, 200);
                format!("{:?}", shapes_of_window(cx, "win-1"))
            };
            let before = point_at(row);
            assert_ne!(point_at(name), before, "{name} answers the pointer");
            let browns = browns_of_window(cx, "win-1");
            assert!(browns.is_empty(), "account {account}, {name}: {browns:#?}");
        }
    }
}

#[gpui::test]
fn the_window_its_box_and_the_messages_have_the_greys_of_its_cli_picked_or_not(
    cx: &mut TestAppContext,
) {
    for (account, agent) in [
        (1, AgentLook::Claude),
        (4, AgentLook::Codex),
        (3, AgentLook::Antigravity),
    ] {
        let mut nodes = with_every_kind(account);
        for (id, parent, role) in [(10, None, Role::User), (11, Some(10), Role::Assistant)] {
            nodes.push(node(id, parent, role));
        }
        let (wb, cx) = app(cx, nodes);
        for (picked, line) in [(11, CLAY_HAIRLINE), (2, CHAT_LINE), (3, CHAT_LINE)] {
            super::unsent::select(&wb, cx, picked);
            later(cx, 2000);
            let of_window = |of: Grey| said_as(agent.grey(of));
            for (name, fill) in [("win-1", CHAT_WINDOW), ("win-3", BRANCH_WINDOW)] {
                let shapes = shapes_of_window(cx, name);
                let [_, _, width, height] = place_of(cx, name);
                let is_body = |[_, _, w, h]: [f32; 4]| w > width - 4. && h > height / 2.;
                let bodies = shapes.iter().filter(|(at, _)| is_body(*at));
                let fills = bodies.map(|(_, look)| colours_in(look).swap_remove(0));
                let seen: Vec<_> = fills.filter(|fill| numbers_of(fill)[3] > 0.).collect();
                assert_eq!(seen, [of_window(fill)], "{agent:?}, {picked}, {name}");
                let drawn: HashSet<_> = shapes.iter().flat_map(|s| colours_in(&s.1)).collect();
                for of in [line, CHAT_BOX] {
                    let grey = of_window(of);
                    assert!(drawn.contains(&grey), "{agent:?}, {picked}, {name}: {grey}");
                }
            }
            if picked != 11 {
                let message = drawn_in(cx, "msg-1-0").into_iter();
                let mut message = message.filter(|(_, look)| look.contains(" quad "));
                let (_, bubble) = message.next().expect("a message has a bubble");
                let bubble = &colours_in(&bubble)[0];
                assert_eq!(*bubble, of_window(BUBBLE_FILL), "{agent:?}, {picked}");
            }
        }
    }
}

fn browns_beside_stop(cx: &mut VisualTestContext) -> Vec<String> {
    let mut browns = browns_of_window(cx, "win-1");
    let of_stop = drawn_in(cx, "composer-stop");
    let of_stop: Vec<_> = of_stop.iter().map(|shape| format!("{shape:?}")).collect();
    browns.retain(|shape| !of_stop.contains(shape));
    browns
}

fn browns_beside_the_signs_of_waiting(cx: &mut VisualTestContext) -> Vec<String> {
    let mut browns = browns_other_than(cx, "win-1", &NOT_OF_THE_WINDOW);
    if cx.debug_bounds("composer-stop").is_some() {
        let of_stop = drawn_in(cx, "composer-stop");
        browns.retain(|shape| !of_stop.contains(shape));
    }
    let [_, tab_top, _, tab_height] = place_of(cx, "win-tab-frame-1");
    browns.retain(|([_, y, _, h], _)| y + h / 2. > tab_top + tab_height);
    let [_, _, width, height] = place_of(cx, "win-1");
    let is_frame = |([_, _, w, h], look): &([f32; 4], String)| {
        *w > width - 4. && *h > height / 2. && numbers_of(&colours_in(look)[0])[3] == 0.
    };
    browns.retain(|shape| !is_frame(shape));
    browns.iter().map(|shape| format!("{shape:?}")).collect()
}

const FIGURES: [&str; 8] = [
    r#"root = Flow("", ["ui[Client] -> d[Daemon]: socket", "d* -> db[SQLite]"])"#,
    r#"root = Col([a, h])
a = Array("", ["2", "5*", "8"], ["1: mid"])
h = HashTable("", [["ann: 1"], [], ["bob: 2", "cy: 3"]])"#,
    r#"root = Tree("", ["8*", ["3", "1", "6"], "10"])"#,
    r#"root = Circuit("", [Down([V("Vin", "1 V")]), R("R", "1 k"), Tap("Vout"), Down([C("C", "1 nF")])])"#,
    r#"root = Logic("", ["X = XOR(A, B)", "S = NAND(X, C)"])"#,
    r#"root = Col([t, b, s])
t = Table("", ["A", "B"], [["0", "1"], ["1", "0"]])
b = Bar("", ["x", "y"], [2, 1], "s")
s = Steps("", [Step("One", "done", ""), Step("Two", "", "")])"#,
    r#"root = Walkthrough("", [f, g])
f = Frame("One.", Array("", ["2", "5*"], []))
g = Frame("Two.", Array("", ["2*", "5"], []))"#,
    r#"root = Stack("", ["main", "read*"])"#,
];

#[gpui::test]
fn a_figure_in_a_window_of_another_cli_has_no_brown_in_it(cx: &mut TestAppContext) {
    for (account, figure) in [4, 3].iter().flat_map(|a| FIGURES.map(|f| (*a, f))) {
        for is_whole in [true, false] {
            let mut nodes = answered_by(account);
            let end = if is_whole { "\n```" } else { "\nmore = Flow(" };
            nodes[1].content.text = format!("```ui\n{figure}{end}");
            if !is_whole {
                nodes[1].status = NodeStatus::Streaming;
            }
            let (_, cx) = app(cx, nodes);
            for ms in [50, 400, 4000] {
                later(cx, ms);
                let browns = match is_whole {
                    true => browns_of_window(cx, "win-1"),
                    false => browns_beside_stop(cx),
                };
                assert!(
                    browns.is_empty(),
                    "account {account}, whole: {is_whole}, after {ms} ms, {figure}: {browns:#?}"
                );
            }
            let parts = drawn_in(cx, "figure-2-0.0").len();
            let least = if is_whole { 4 } else { 1 };
            assert!(parts >= least, "{figure}, whole: {is_whole}: {parts} parts");
            for name in ["figure-2-0.0", "on-2-1-0-0-0"] {
                let Some(at) = cx.debug_bounds(name).filter(|_| is_whole) else {
                    continue;
                };
                cx.simulate_mouse_move(at.center(), None, Modifiers::default());
                later(cx, 200);
                let browns = browns_of_window(cx, "win-1");
                assert!(browns.is_empty(), "{account}, over {name}: {browns:#?}");
            }
        }
    }
}

#[gpui::test]
fn a_picked_card_leaves_no_tint_of_the_cli_on_the_section_of_its_chat(cx: &mut TestAppContext) {
    let tints = [1, 4, 3].map(|account| {
        let (wb, cx) = open_with_views(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        wb.update(cx, |t, _| {
            let model = &mut t.live_mut().unwrap().model;
            model.nodes.iter_mut().for_each(|n| n.account_id = account);
            model.select(Some(2));
        });
        [1, crate::viewer::view_win(1)].map(|window| {
            wb.update_in(cx, |t, w, cx| {
                t.win_event(crate::chat::window::WinEvent::Select(window), w, cx);
            });
            fill_and_line_of_section(cx, 1)
        })
    });
    let [[claude, of_card], codex, agy] = tints;
    assert!(claude != codex[0] && claude != agy[0], "the chat is picked");
    assert_eq!([&codex[1], &agy[1]], [&of_card; 2], "its card is picked");
}

#[gpui::test]
fn typing_in_a_chat_keeps_the_colours_of_its_cli(cx: &mut TestAppContext) {
    for (account, key, field, tab) in [
        (1, ACCENT, PILL_FOCUS.claude, CHAT_BOX.claude),
        (4, CODEX_COLOURS.bar, CHAT_BOX.codex, CHAT_BOX.codex),
        (
            3,
            ANTIGRAVITY_COLOURS.bar,
            CHAT_BOX.antigravity,
            CHAT_BOX.antigravity,
        ),
    ] {
        let (wb, cx) = app(cx, answered_by(account));
        wb.update_in(cx, Workbench::focus_composer);
        later(cx, 2000);
        for (name, colour) in [("composer-box", field), ("composer-branch", tab)] {
            let fills = fills_under(cx, name);
            let has = fills.contains(&said_as(colour));
            assert!(has, "account {account}, {name}: {fills:?}");
        }
        let [left, top, width, height] = place_of(cx, "composer-attach");
        let is_cap = |[x, y, w, _]: [f32; 4]| {
            x + w < left && x > left - 2. * width && y > top - height && y < top + height
        };
        let caps = drawn_in(cx, "composer-box").into_iter();
        let caps = caps.filter(|(at, look)| is_cap(*at) && look.contains(" quad "));
        let caps: Vec<_> = caps.map(|(_, look)| colours_in(&look)[0].clone()).collect();
        assert_eq!(caps, [said_as(key)], "account {account}: the key cap");
        if account != 1 {
            let browns = browns_of_window(cx, "win-1");
            assert!(browns.is_empty(), "account {account}: {browns:#?}");
        }
    }
}

fn browns_in_sight(cx: &mut VisualTestContext) -> HashSet<String> {
    later(cx, 2000);
    let scene = cx.scene();
    let shapes = scene.iter().filter_map(|line| drawn_at(line));
    let shapes = shapes.filter(|(_, look)| look.contains(" quad ") || look.contains(" path "));
    let browns = shapes.filter_map(|(at, look)| {
        let mut colours = colours_in(look);
        colours.retain(|c| is_brown(c));
        (!colours.is_empty()).then(|| format!("{at:?} {colours:?}"))
    });
    browns.collect()
}

#[gpui::test]
fn the_menus_of_the_message_box_of_another_cli_have_no_brown_in_them(cx: &mut TestAppContext) {
    use super::composer::{categories_of, told_usage, usage_of};
    for account in [4, 3] {
        let (wb, cx) = app(cx, answered_by(account));
        let categories = Some(categories_of(60_000));
        let usage = clerse_protocol::ContextUsage {
            categories,
            ..usage_of(60_000, Some(900_000))
        };
        told_usage(&wb, cx, usage);
        for (button, inside) in [
            (
                "composer-model",
                &["picker-account-1", "picker-model-0"][..],
            ),
            ("composer-attach", &["popover-row-0", "popover-row-3"][..]),
            ("composer-context", &["ctx-panel"][..]),
        ] {
            let shut = browns_in_sight(cx);
            click_on(cx, button);
            for row in inside {
                later(cx, 500);
                let at = cx.debug_bounds(row).unwrap_or_else(|| panic!("no {row}"));
                cx.simulate_mouse_move(at.center(), None, Modifiers::default());
                let open = browns_in_sight(cx);
                let new: Vec<_> = open.difference(&shut).collect();
                assert!(new.is_empty(), "account {account}, {row}: {new:#?}");
            }
            click_on(cx, button);
        }
    }
}

#[gpui::test]
fn a_tool_that_runs_and_a_plan_have_no_brown_track_in_a_window_of_another_cli(
    cx: &mut TestAppContext,
) {
    for account in [4, 3] {
        let mut nodes = with_every_kind(account);
        nodes.truncate(2);
        nodes[1].status = NodeStatus::Streaming;
        nodes[1].content.tools[0].result = None;
        nodes[1].content.tools[0].text_offset = None;
        let (wb, cx) = app(cx, nodes);
        later(cx, 2000);
        let browns = browns_beside_stop(cx);
        assert!(browns.is_empty(), "account {account}, a tool: {browns:#?}");
        super::items::add_plan(&wb, cx);
        for _ in 0..2 {
            later(cx, 2000);
            let browns = browns_beside_stop(cx);
            assert!(browns.is_empty(), "account {account}, a plan: {browns:#?}");
            click_on(cx, "plan-pill");
        }
    }
}

#[gpui::test]
fn the_stop_button_has_the_colours_of_the_send_button_of_its_cli(cx: &mut TestAppContext) {
    let own = [CLAUDE_COLOURS, CODEX_COLOURS, ANTIGRAVITY_COLOURS];
    for (account, own) in [1, 4, 3].into_iter().zip(own) {
        let mut nodes = answered_by(account);
        nodes[1].status = NodeStatus::Streaming;
        let (_, cx) = app(cx, nodes);
        later(cx, 2000);
        let drawn = drawn_in(cx, "composer-stop").into_iter();
        let shapes = drawn.filter(|(_, look)| look.contains(" quad "));
        let fills: Vec<_> = shapes
            .map(|(_, look)| colours_in(&look)[0].clone())
            .collect();
        assert_eq!(fills, [own.send, own.send_ink].map(said_as), "{account}");
    }
}

fn driver_of(account: i64) -> Driver {
    match account {
        4 => Driver::Codex,
        3 => Driver::Antigravity,
        _ => Driver::Claude,
    }
}

fn asks(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    account: i64,
    change: impl FnOnce(&mut PermissionRequest),
) {
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.nodes[1].status = NodeStatus::Streaming;
    });
    let mut ask = permission("r", 1);
    ask.driver = driver_of(account);
    change(&mut ask);
    tell(wb, cx, Event::ControlRequest(ask));
    super::cards::pause(wb, cx);
}

fn asks_with(wb: &Entity<Workbench>, cx: &mut VisualTestContext, account: i64, several: bool) {
    asks(wb, cx, account, |ask| {
        ask.tool_name = "AskUserQuestion".into();
        ask.kind = crate::fixtures::kind_of("AskUserQuestion");
        ask.input = json!({"questions": [{"question": "Which?", "multiSelect": several, "typed": true,
            "options": [{"label": "A"}, {"label": "B"}]}]});
    });
}

fn asks_to_edit_far_below_line_one(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    account: i64,
) {
    asks(wb, cx, account, |ask| {
        ask.tool_name = "Edit".into();
        ask.kind = crate::fixtures::kind_of("Edit");
        ask.input = json!({"file_path": "a.rs"});
        ask.files = vec![clerse_protocol::FilePatch {
            path: "a.rs".into(),
            hunks: vec![clerse_protocol::PatchHunk {
                old_start: 40,
                new_start: 40,
                lines: ["-let a = 1;", "+let a = 2;"].map(String::from).to_vec(),
            }],
            ..Default::default()
        }];
    });
}

fn asks_about_the_folder(wb: &Entity<Workbench>, cx: &mut VisualTestContext, account: i64) {
    let has_a_folder_card = |cli: &Driver| *cli != Driver::Codex;
    let driver = Some(driver_of(account)).filter(has_a_folder_card);
    let driver = driver.unwrap_or(Driver::Claude);
    let send = Call::TurnSend {
        node_id: 2,
        prompt: "go".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    let record = json!({"project_id": 1, "driver": driver, "seen": "ab", "files": ["AGENTS.md"],
        "problems": [],
        "found": [{"kind": "whole", "file": "AGENTS.md", "name": "", "text": "be kind"}]});
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let why = clerse_protocol::RpcError::folder_question(driver, "/w", "ask");
            let next = l.model.on_response(&send, Err(why));
            l.model.on_response(&next[0], Ok(record));
        });
    });
    draw(cx);
}

const UNREAD: &str = r"so \(\unknown{x}\)";
const EMPTY: &str = r"so \(\frac{}{2}\)";

fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[0].content.text = text.into();
        l.dirty = true;
    });
    draw(cx);
}

fn writes(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) {
    wb.update_in(cx, Workbench::focus_composer);
    wb.update(cx, |t, cx| {
        t.input.update(cx, |e, cx| {
            e.fill(text.into());
            cx.emit(crate::chat::note_editor::NoteEvent::Edited);
            cx.notify();
        });
    });
    draw(cx);
}

fn selects_all_of_it(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-a");
    draw(cx);
}

fn describes(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update_in(cx, |t, w, cx| t.start_about_edit(1, w, cx));
    draw(cx);
}

type Reach = fn(&Entity<Workbench>, &mut VisualTestContext, i64);

struct Seen {
    what: &'static str,
    reach: Reach,
    part: &'static str,
    greys: &'static [Grey],
}

const STATES: [Seen; 14] = [
    Seen {
        what: "a permission card with a command",
        reach: |wb, cx, account| asks(wb, cx, account, |_| {}),
        part: "perm-card",
        greys: &[CHAT_PILL, CHAT_METER],
    },
    Seen {
        what: "a permission card with a diff",
        reach: asks_to_edit_far_below_line_one,
        part: "perm-card",
        greys: &[CHAT_PILL, CHAT_METER, FIGURE_PANEL, CHAT_WINDOW],
    },
    Seen {
        what: "a permission card with its reply box",
        reach: |wb, cx, account| {
            asks(wb, cx, account, |_| {});
            cx.simulate_keystrokes("r");
            draw(cx);
            assert!(cx.debug_bounds("perm-reply-box").is_some());
        },
        part: "perm-card",
        greys: &[CHAT_PILL],
    },
    Seen {
        what: "a question with one answer",
        reach: |wb, cx, account| asks_with(wb, cx, account, false),
        part: "perm-card",
        greys: &[CHAT_PILL, CHAT_METER],
    },
    Seen {
        what: "a question answered in own words",
        reach: |wb, cx, account| {
            asks_with(wb, cx, account, false);
            cx.simulate_keystrokes("3");
            draw(cx);
            assert!(cx.debug_bounds("question-field").is_some());
        },
        part: "perm-card",
        greys: &[CHAT_PILL, CHAT_METER],
    },
    Seen {
        what: "a question with several answers",
        reach: |wb, cx, account| {
            asks_with(wb, cx, account, true);
            cx.simulate_keystrokes("1");
            draw(cx);
        },
        part: "perm-card",
        greys: &[CHAT_PILL, CHAT_METER, CHECKBOX_BORDER],
    },
    Seen {
        what: "a folder card",
        reach: asks_about_the_folder,
        part: "perm-card",
        greys: &[CHAT_PILL],
    },
    Seen {
        what: "a selected word in the message box",
        reach: |wb, cx, _| {
            writes(wb, cx, "word");
            selects_all_of_it(cx);
        },
        part: "switch-math",
        greys: &[CHAT_RAISED, CHAT_LINE],
    },
    Seen {
        what: "a selected word in a sent message that is edited",
        reach: |wb, cx, _| {
            wb.update_in(cx, |t, w, cx| t.start_msg_edit(1, 0, w, cx));
            draw(cx);
            selects_all_of_it(cx);
        },
        part: "switch-math",
        greys: &[CHAT_RAISED, CHAT_LINE],
    },
    Seen {
        what: "a formula that cannot be read, sent and in the message box",
        reach: |wb, cx, _| {
            says(wb, cx, UNREAD);
            writes(wb, cx, UNREAD);
        },
        part: "composer-box",
        greys: &[CHAT_CONTROL],
    },
    Seen {
        what: "a formula that cannot be read in a sent message",
        reach: |wb, cx, _| says(wb, cx, UNREAD),
        part: "formulas",
        greys: &[CHAT_CONTROL],
    },
    Seen {
        what: "a formula with an empty place in a sent message",
        reach: |wb, cx, _| says(wb, cx, EMPTY),
        part: "formulas",
        greys: &[QUOTE_LINE],
    },
    Seen {
        what: "dots under what may be math",
        reach: |wb, cx, _| {
            writes(wb, cx, "");
            cx.simulate_input("x^2 (24/7)");
            draw(cx);
        },
        part: "composer-box",
        greys: &[QUOTE_LINE],
    },
    Seen {
        what: "the open form of the description",
        reach: |wb, cx, _| describes(wb, cx),
        part: "about-form",
        greys: &[QUOTE_LINE],
    },
];

#[gpui::test]
fn the_cards_and_the_math_button_of_another_cli_have_no_brown_in_them(cx: &mut TestAppContext) {
    let mut faults = vec![];
    for account in [4, 3] {
        for state in &STATES {
            let (wb, cx) = app(cx, answered_by(account));
            cx.update(|w, _| w.activate_window());
            (state.reach)(&wb, cx, account);
            later(cx, 2000);
            let what = format!("account {account}, {}", state.what);
            let browns = match state.part {
                "perm-card" => browns_beside_the_signs_of_waiting(cx),
                _ => browns_of_window(cx, "win-1"),
            };
            faults.extend((!browns.is_empty()).then(|| format!("{what}: {browns:#?}")));
            let drawn = colours_inside(cx, state.part);
            let agent = crate::derive::agent_look(driver_of(account));
            let mut greys = state.greys.iter().map(|of| said_as(agent.grey(*of)));
            let missing = greys.find(|grey| !drawn.contains(grey));
            faults.extend(missing.map(|grey| format!("{what}: no {grey}")));
            cx.update(|w, _| w.remove_window());
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

fn line_of_card(cx: &mut VisualTestContext) -> String {
    let card = place_of(cx, "perm-card");
    let is_card = |at: [f32; 4]| at.iter().zip(card).all(|(a, b)| (a - b).abs() < 1.);
    let shapes = drawn_in(cx, "perm-card").into_iter();
    let mut shapes = shapes.filter(|(at, look)| is_card(*at) && look.contains(" quad "));
    let (_, card) = shapes.next().expect("the card has a shape of its own");
    colours_in(&card).swap_remove(1)
}

fn lit_keys_of_card(cx: &mut VisualTestContext) -> Vec<(String, HashSet<String>)> {
    let lit = [MODE_REQUEST, CODEX_COLOURS.key, ANTIGRAVITY_COLOURS.key].map(said_as);
    let drawn = drawn_in(cx, "perm-card");
    let inks_on = |[left, top, width, height]: [f32; 4]| {
        let is_on = |[x, y, w, h]: [f32; 4]| {
            let (x, y) = (x + w / 2., y + h / 2.);
            x > left && x < left + width && y > top && y < top + height
        };
        let words = drawn.iter().filter(|(_, look)| look.contains(" sprite "));
        let words = words.filter(|(at, _)| is_on(*at));
        words.flat_map(|(_, look)| colours_in(look)).collect()
    };
    let shapes = drawn.iter().filter(|(_, look)| look.contains(" quad "));
    let fills = shapes.map(|(at, look)| (*at, colours_in(look).swap_remove(0)));
    let keys = fills.filter(|(_, fill)| lit.contains(fill));
    keys.map(|(at, fill)| (fill, inks_on(at))).collect()
}

#[gpui::test]
fn the_lit_key_and_the_line_of_a_card_have_the_colours_of_its_cli(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let own = |of: AgentColours| [of.key, of.key_ink];
    let mut faults = vec![];
    for (account, [fill, ink], line) in [
        (1, [MODE_REQUEST, MODE_REQUEST_TEXT], PERM_CARD_LINE.claude),
        (4, own(CODEX_COLOURS), CHAT_LINE.codex),
        (3, own(ANTIGRAVITY_COLOURS), CHAT_LINE.antigravity),
    ] {
        let of_cli = (
            vec![(said_as(fill), HashSet::from([said_as(ink)]))],
            said_as(line),
        );
        for state in STATES.iter().filter(|s| s.part == "perm-card") {
            let (wb, cx) = app(cx, answered_by(account));
            cx.update(|w, _| w.activate_window());
            (state.reach)(&wb, cx, account);
            later(cx, 2000);
            let seen = (lit_keys_of_card(cx), line_of_card(cx));
            let what = format!("account {account}, {}", state.what);
            faults.extend((seen != of_cli).then(|| format!("{what}: {seen:#?}")));
            cx.update(|w, _| w.remove_window());
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

fn carets_in_card(cx: &mut VisualTestContext) -> Vec<String> {
    let shapes = drawn_in(cx, "perm-card").into_iter();
    let is_caret = |[_, _, w, h]: [f32; 4]| w < 2.5 && h > 8.;
    let carets = shapes.filter(|(at, look)| is_caret(*at) && look.contains(" quad "));
    let colours = carets.map(|(_, look)| colours_in(&look).swap_remove(0));
    colours.collect()
}

#[gpui::test]
fn the_caret_and_the_last_seconds_of_a_card_are_orange_for_claude_only(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    for (account, caret, last_seconds) in [
        (1, ACCENT_TEXT, WAIT_COUNTDOWN),
        (4, TEXT, PERM_CARD_TEXT),
        (3, TEXT, PERM_CARD_TEXT),
    ] {
        let (mut carets, mut times) = (vec![], vec![]);
        for state in STATES.iter().filter(|s| s.part == "perm-card") {
            let (wb, cx) = app(cx, answered_by(account));
            cx.update(|w, _| w.activate_window());
            (state.reach)(&wb, cx, account);
            later(cx, 2000);
            carets.extend(carets_in_card(cx));
            if cx.debug_bounds("perm-time").is_some() {
                times.push(inks_of(cx, "perm-time"));
            }
            cx.update(|w, _| w.remove_window());
        }
        let two_fields = vec![said_as(caret); 2];
        let all_but_the_folder_card = vec![HashSet::from([said_as(last_seconds)]); 6];
        assert_eq!(
            (carets, times),
            (two_fields, all_but_the_folder_card),
            "account {account}"
        );
    }
}

#[gpui::test]
fn the_math_words_of_a_box_without_the_caret_have_no_brown_in_them(cx: &mut TestAppContext) {
    for account in [4, 3] {
        let mut nodes = chat(NodeStatus::Done);
        nodes.iter_mut().for_each(|n| n.account_id = account);
        let (wb, cx) = app(cx, nodes);
        super::unsent::select(&wb, cx, 2);
        writes(&wb, cx, UNREAD);
        super::unsent::select(&wb, cx, 3);
        later(cx, 2000);
        let agent = crate::derive::agent_look(driver_of(account));
        let drawn = colours_inside(cx, "box-1");
        let grey = said_as(agent.grey(CHAT_CONTROL));
        assert!(
            drawn.contains(&grey),
            "account {account}: no {grey} in {drawn:?}"
        );
        let browns = browns_of_window(cx, "win-1");
        assert!(browns.is_empty(), "account {account}: {browns:#?}");
    }
}

fn fill_and_line_of_button(cx: &mut VisualTestContext) -> HashSet<String> {
    later(cx, 2000);
    let button = drawn_in(cx, "switch-math").into_iter();
    let button = button.filter(|(_, look)| look.contains(" quad "));
    let colours = button.flat_map(|(_, look)| colours_in(&look));
    colours.filter(|c| numbers_of(c)[3] > 0.).collect()
}

fn button_and_formula(cx: &mut VisualTestContext) -> (HashSet<String>, bool, bool) {
    let button = fill_and_line_of_button(cx);
    let words = colours_inside(cx, "note-editor");
    let has = |colour| words.contains(&said_as(colour));
    (button, has(SEGMENT_SELECTED), has(CHAT_CONTROL.codex))
}

#[gpui::test]
fn the_math_button_follows_the_chat_that_shows_the_box(cx: &mut TestAppContext) {
    let of = |agent: AgentLook| {
        let button = [CHAT_RAISED, CHAT_LINE].map(|of| said_as(agent.grey(of)));
        let is_claude = agent == AgentLook::Claude;
        (HashSet::from(button), is_claude, !is_claude)
    };
    let selected = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        writes(wb, cx, UNREAD);
        selects_all_of_it(cx);
        button_and_formula(cx)
    };
    let (wb, new) = app(cx, vec![]);
    assert_eq!(selected(&wb, new), of(AgentLook::Claude));
    pick_model(&wb, new, 3, PickAt::Model(0));
    assert_eq!(selected(&wb, new), of(AgentLook::Codex), "nothing is sent");
    pick_model(&wb, new, 1, PickAt::Model(0));
    assert_eq!(selected(&wb, new), of(AgentLook::Claude), "picked back");
    let mut nodes = answered_by(4);
    for (id, parent, role) in [(10, None, Role::User), (11, Some(10), Role::Assistant)] {
        nodes.push(node(id, parent, role));
    }
    let (wb, two) = app(cx, nodes);
    for (picked, agent) in [
        (2, AgentLook::Codex),
        (11, AgentLook::Claude),
        (2, AgentLook::Codex),
    ] {
        super::unsent::select(&wb, two, picked);
        assert_eq!(selected(&wb, two), of(agent), "message {picked}");
    }
}

#[gpui::test]
fn the_math_button_under_the_pointer_has_a_grey_of_its_cli(cx: &mut TestAppContext) {
    for account in [1, 4, 3] {
        let (wb, cx) = app(cx, answered_by(account));
        writes(&wb, cx, "word");
        selects_all_of_it(cx);
        later(cx, 2000);
        let at = cx.debug_bounds("switch-math").unwrap().center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        let button = fill_and_line_of_button(cx);
        let agent = crate::derive::agent_look(driver_of(account));
        let own = [CHAT_CONTROL, CHAT_LINE].map(|of| said_as(agent.grey(of)));
        assert_eq!(button, HashSet::from(own), "account {account}");
    }
}

fn with_left_popups(
    cx: &mut TestAppContext,
    account: i64,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = app(cx, answered_by(account));
    cx.simulate_resize(gpui::size(px(2400.), px(1300.)));
    for (id, name) in [("r", "Read"), ("g", "Grep")] {
        tool_ran(&wb, cx, id, name, json!({"file_path": "a.rs"}));
    }
    let mut view = a_view(1, tool_item(&wb, cx, 0));
    view.state = clerse_protocol::ViewState::Closed;
    view_answer(&wb, cx, view);
    let aside = |id: i64, branch: Option<i64>| {
        json!({
            "id": id, "project_id": 1, "node_id": 2, "question": "why?", "status": "done",
            "content": {"text": OF_EVERY_KIND}, "created_at": id, "account_id": account,
            "branch_node_id": branch,
        })
    };
    let agents = [(10, "Reader"), (11, "Writer")].map(|(id, name)| side::agent(id, 2, name));
    let shells = [clerse_model::test_support::shell(
        3,
        clerse_protocol::ShellStatus::Running,
    )];
    let answers = [
        (Call::AgentList { node_id: 1 }, json!(agents)),
        (Call::ShellList { node_id: 1 }, json!(shells)),
        (
            Call::AsideList { project_id: 1 },
            json!([aside(5, None), aside(6, Some(3))]),
        ),
    ];
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(2));
        for (call, answer) in answers {
            l.model.on_response(&call, Ok(answer));
        }
        l.dirty = true;
    });
    side::settle(&wb, cx);
    (wb, cx)
}

fn panel_of(popup: &str) -> &'static str {
    match popup {
        "views" => "views-panel",
        "btw question" | "btw history" => "btw-panel",
        "tools" => "tools-panel",
        _ => "side-panel",
    }
}

fn shapes_in(cx: &mut VisualTestContext, name: &'static str) -> Vec<([f32; 4], String)> {
    let mut shapes = drawn_in(cx, name);
    shapes.retain(|(_, look)| look.contains(" quad ") || look.contains(" path "));
    shapes
}

#[gpui::test]
fn the_popups_at_the_left_of_a_chat_of_another_cli_have_no_brown_in_them(cx: &mut TestAppContext) {
    for (account, popup) in [4, 3].iter().flat_map(|a| LEFT_POPUPS.map(|p| (*a, p))) {
        let (wb, cx) = with_left_popups(cx, account);
        if popup == "agents" {
            let kind = crate::state::side_windows::SideKind::Agents;
            let key = crate::state::side_windows::SideKey { kind, owner: 1 };
            wb.update(cx, |t, cx| t.open_side(key, 10, cx));
            side::settle(&wb, cx);
        }
        press_left_popup(&wb, cx, popup);
        later(cx, 2000);
        if popup == "btw history" {
            click_on(cx, "btw-row-5");
        }
        let lit_by_pointer = match popup {
            "views" => &["views-row-0", "views-close"][..],
            "btw question" => &["btw-history", "btw-close"][..],
            "btw history" => &["btw-row-6", "btw-pin-note", "btw-row-5", "btw-close"][..],
            "agents" => &["side-row-1", "side-all", "side-close"][..],
            "shells" => &["side-row-0", "side-stop-3"][..],
            _ => &["tools-row-0", "tools-row-1", "tools-close"][..],
        };
        let is_clean = |cx: &mut VisualTestContext, at: &str| {
            let shapes = shapes_in(cx, panel_of(popup));
            let browns = browns_among(shapes.clone(), &NOT_OF_THE_WINDOW);
            assert!(
                browns.is_empty(),
                "account {account}, {popup}, {at}: {browns:#?}"
            );
            shapes
        };
        let mut before = is_clean(cx, "at rest");
        for name in lit_by_pointer {
            let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
            cx.simulate_mouse_move(at.center(), None, Modifiers::default());
            later(cx, 200);
            let now = is_clean(cx, name);
            assert_ne!(now, before, "{popup}: {name} answers the pointer");
            before = now;
        }
        if popup == "tools" {
            click_on(cx, "tools-row-0");
            later(cx, 200);
            is_clean(cx, "a picked row");
        }
        if popup == "btw question" {
            click_on(cx, "btw-box");
            cx.simulate_input("why?");
            cx.simulate_keystrokes("enter");
            later(cx, 200);
            assert!(cx.debug_bounds("btw-pin").is_some(), "it has its answer");
            is_clean(cx, "answered");
        }
    }
}

pub(super) fn frame_of_popup(cx: &mut VisualTestContext, name: &'static str) -> Vec<String> {
    let zoom = place_of(cx, name)[2] / 360.;
    let shapes = shapes_in(cx, name).into_iter();
    let frame = shapes.filter(|([_, _, w, h], _)| {
        let is_body = *w > 290. * zoom && *h > 50. * zoom;
        let is_seam = (w - 4. * zoom).abs() < 0.5 && *h > 50. * zoom;
        is_body || is_seam
    });
    frame
        .map(|(_, look)| colours_in(&look).swap_remove(0))
        .collect()
}

pub(super) fn end_of_the_seam(cx: &mut VisualTestContext, name: &'static str) -> f32 {
    let zoom = place_of(cx, name)[2] / 360.;
    let shapes = shapes_in(cx, name).into_iter();
    let mut seams = shapes.filter(|([_, _, w, h], look)| {
        look.contains(" quad ") && (w - 4. * zoom).abs() < 0.5 && *h > 50. * zoom
    });
    let ([_, y, _, h], _) = seams.next().expect("a seam");
    y + h
}

#[gpui::test]
fn a_popup_at_the_left_flows_into_the_side_of_its_chat_below_too(cx: &mut TestAppContext) {
    let (wb, cx) = with_left_popups(cx, 1);
    for popup in LEFT_POPUPS {
        press_left_popup(&wb, cx, popup);
        later(cx, 2000);
        let [_, top, width, height] = place_of(cx, panel_of(popup));
        let foot = top + height - 60. * width / 360.;
        let joined = foot + 18. * width / 360.;
        let end = end_of_the_seam(cx, panel_of(popup));
        assert!((end - joined).abs() < 1., "{popup}: {end} {joined}");
        press_left_popup(&wb, cx, popup);
        later(cx, 2000);
    }
}

const OF_EVERY_AGENT: [(i64, AgentLook); 3] = [
    (1, AgentLook::Claude),
    (4, AgentLook::Codex),
    (3, AgentLook::Antigravity),
];

fn line_of_popup(agent: AgentLook, is_lit: bool) -> String {
    let (claude, other) = match is_lit {
        true => (POPOUT_LINE_FOCUS, QUOTE_LINE),
        false => (POPOUT_LINE, CHAT_LINE),
    };
    said_as(match agent {
        AgentLook::Claude => claude,
        _ => agent.grey(other),
    })
}

#[gpui::test]
fn a_popup_at_the_left_is_one_piece_with_its_window(cx: &mut TestAppContext) {
    for (account, agent) in OF_EVERY_AGENT {
        let (wb, cx) = with_left_popups(cx, account);
        let fill = said_as(agent.grey(CHAT_WINDOW));
        for popup in LEFT_POPUPS {
            press_left_popup(&wb, cx, popup);
            later(cx, 2000);
            let line = line_of_popup(agent, ["btw question", "tools"].contains(&popup));
            let [seam, body] = [fill.clone(), fill.clone()];
            let seen = frame_of_popup(cx, panel_of(popup));
            assert_eq!(seen, [seam, line, body], "{agent:?}, {popup}");
            press_left_popup(&wb, cx, popup);
            later(cx, 2000);
        }
    }
}

#[gpui::test]
fn a_popup_in_full_screen_has_the_colours_of_its_chat(cx: &mut TestAppContext) {
    for (account, agent) in OF_EVERY_AGENT {
        let (wb, cx) = with_left_popups(cx, account);
        wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
        later(cx, 2000);
        press_left_popup(&wb, cx, "agents");
        later(cx, 2000);
        let [_, _, width, _] = place_of(cx, "side-panel");
        let shapes = shapes_in(cx, "side-panel").into_iter();
        let body = shapes.filter(|([_, _, w, _], _)| *w > width - 2.);
        let colours = body.flat_map(|(_, look)| colours_in(&look));
        let seen: HashSet<_> = colours.filter(|c| numbers_of(c)[3] > 0.).collect();
        let fill = said_as(agent.grey(CHAT_WINDOW));
        let own = HashSet::from([fill, line_of_popup(agent, false)]);
        assert_eq!(seen, own, "{agent:?}");
    }
}

#[gpui::test]
fn a_popup_of_a_branch_with_nothing_sent_has_the_colours_of_the_picked_cli(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    super::unsent::select(&wb, cx, 3);
    press_left_popup(&wb, cx, "views");
    later(cx, 2000);
    for (account, agent) in [(1, AgentLook::Claude), (3, AgentLook::Codex)] {
        pick_model(&wb, cx, account, PickAt::Model(0));
        later(cx, 2000);
        let [seam, body] = [CHAT_WINDOW; 2].map(|of| said_as(agent.grey(of)));
        let seen = frame_of_popup(cx, "views-panel");
        assert_eq!(seen, [seam, line_of_popup(agent, false), body], "{agent:?}");
    }
}

#[gpui::test]
fn the_round_buttons_at_the_left_of_a_chat_have_its_greys(cx: &mut TestAppContext) {
    use crate::popups::radial::tests::open_left;
    for (account, agent) in OF_EVERY_AGENT {
        let (wb, cx) = with_left_popups(cx, account);
        open_left(&wb, cx);
        let colours = |cx: &mut VisualTestContext, name| -> Vec<String> {
            let shapes = shapes_in(cx, name).into_iter();
            shapes.flat_map(|(_, look)| colours_in(&look)).collect()
        };
        let grey = |of: Grey| said_as(agent.grey(of));
        let button = colours(cx, "radial-views");
        for of in [CHAT_RAISED, CHAT_LINE] {
            assert!(button.contains(&grey(of)), "{agent:?}: {button:?}");
        }
        let scene = cx.scene();
        let paths = scene.iter().filter(|l| l.contains(" path "));
        let line_then_fill = [CHAT_LINE, CHAT_WINDOW].map(grey);
        let bump = paths.filter_map(|l| {
            let colours = colours_in(drawn_at(l)?.1);
            line_then_fill.iter().position(|g| colours == [g.clone()])
        });
        let bump: Vec<_> = bump.collect();
        assert!(bump.ends_with(&[0, 1]), "{agent:?}: {bump:?}");
        for name in ["radial-views", "radial-agents", "radial-history"] {
            let before = colours(cx, name);
            let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
            cx.simulate_mouse_move(at.center(), None, Modifiers::default());
            later(cx, 200);
            assert_ne!(colours(cx, name), before, "{name} answers the pointer");
            if agent != AgentLook::Claude {
                let browns = browns_among(shapes_in(cx, name), &NOT_OF_THE_WINDOW);
                assert!(browns.is_empty(), "{agent:?}, {name}: {browns:#?}");
            }
        }
    }
}

#[gpui::test]
fn the_formulas_and_the_math_button_of_a_btw_have_the_greys_of_its_cli(cx: &mut TestAppContext) {
    for (account, agent) in OF_EVERY_AGENT {
        let (wb, cx) = with_left_popups(cx, account);
        cx.update(|w, _| w.activate_window());
        press_left_popup(&wb, cx, "btw question");
        later(cx, 2000);
        click_on(cx, "btw-box");
        cx.simulate_input(UNREAD);
        later(cx, 2000);
        let unread = said_as(agent.grey(FORMULA_UNREAD));
        let typed = colours_inside(cx, "btw-box");
        assert!(typed.contains(&unread), "{agent:?}, typed: {typed:?}");
        selects_all_of_it(cx);
        let button = [CHAT_RAISED, CHAT_LINE].map(|of| said_as(agent.grey(of)));
        assert_eq!(
            fill_and_line_of_button(cx),
            HashSet::from(button),
            "{agent:?}"
        );
        cx.simulate_keystrokes("enter");
        later(cx, 2000);
        let asked = colours_inside(cx, "btw-question");
        assert!(asked.contains(&unread), "{agent:?}, asked: {asked:?}");
    }
}

#[gpui::test]
fn a_commands_window_has_the_greys_of_its_chats_cli(cx: &mut TestAppContext) {
    for (account, agent) in OF_EVERY_AGENT {
        let shell = clerse_model::test_support::shell(3, clerse_protocol::ShellStatus::Running);
        let (wb, cx) = super::shells::open_with(vec![shell], cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model
                .nodes
                .iter_mut()
                .for_each(|n| n.account_id = account);
            l.dirty = true;
        });
        super::side::settle(&wb, cx);
        click_on(cx, "tool-1-1-0");
        super::side::settle(&wb, cx);
        if agent != AgentLook::Claude {
            let browns = browns_of_window(cx, "win-1");
            assert!(browns.is_empty(), "account {account}: {browns:#?}");
        }
        click_on(cx, "tool-output-1-1-0");
        super::side::settle(&wb, cx);
        let win = crate::chat::side::side_win(crate::state::side_windows::SideKind::Shells, 3);
        let name = sel(format!("win-{win}"));
        let check = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, picked: bool| {
            later(cx, 2000);
            let (look, lit) = wb.read_with(cx, |t, _| {
                let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
                (w.agent(), w.side.head.as_ref().unwrap().lit)
            });
            assert_eq!(lit, picked, "account {account}, picked: {picked}");
            if agent != AgentLook::Claude {
                let browns = browns_of_window(cx, name);
                assert!(
                    browns.is_empty(),
                    "account {account}, picked: {picked}: {browns:#?}"
                );
            }
            let drawn = colours_inside(cx, name);
            for of in [BRANCH_WINDOW, CHAT_LINE, SIDE_FACTS_LINE] {
                let grey = said_as(agent.grey(of));
                assert!(
                    drawn.contains(&grey),
                    "account {account}, picked: {picked}: no {grey}"
                );
            }
            assert_eq!(look, agent, "account {account}, picked: {picked}");
        };
        check(&wb, cx, true);
        wb.update_in(cx, |t, w, cx| {
            t.win_event(crate::chat::window::WinEvent::Select(1), w, cx);
        });
        check(&wb, cx, false);
    }
}

fn open_two_tabs(
    cx: &mut TestAppContext,
    account: i64,
    kind: SideKind,
    tabs: [i64; 2],
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = with_left_popups(cx, account);
    let shells = [3, 4]
        .map(|id| clerse_model::test_support::shell(id, clerse_protocol::ShellStatus::Running));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        (l.model).on_response(&Call::ShellList { node_id: 1 }, Ok(json!(shells)));
        l.dirty = true;
    });
    side::settle(&wb, cx);
    for tab in tabs {
        wb.update(cx, |t, cx| t.open_side(SideKey { kind, owner: 1 }, tab, cx));
        side::settle(&wb, cx);
    }
    later(cx, 2000);
    (wb, cx)
}

fn press_window(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: u64) {
    wb.update_in(cx, |t, w, cx| {
        t.win_event(crate::chat::window::WinEvent::Select(id), w, cx);
    });
    later(cx, 2000);
}

#[gpui::test]
fn the_tabs_and_the_output_of_a_side_window_have_the_colours_of_its_cli(cx: &mut TestAppContext) {
    use super::tab_row::{is_filled, is_inked, tab_shapes};
    super::zoom_places::with_fonts(cx);
    let agents = ["agent-tab-10", "agent-tab-x-10", "agent-tab-11"];
    let shells = ["shell-tab-3", "shell-tab-x-3", "shell-tab-4"];
    for (account, agent) in [(4, AgentLook::Codex), (3, AgentLook::Antigravity)] {
        for (kind, tabs, [behind, close, front]) in [
            (SideKind::Agents, [10, 11], agents),
            (SideKind::Shells, [3, 4], shells),
        ] {
            let (wb, cx) = open_two_tabs(cx, account, kind, tabs);
            is_filled(cx, front, agent.colours().bar);
            is_inked(cx, front, agent.colours().title);
            is_filled(cx, behind, agent.grey(CHAT_PILL));
            if kind == SideKind::Shells {
                let window = sel(format!("win-{}", crate::chat::side::side_win(kind, 4)));
                let fills = fills_under(cx, window);
                let floor = said_as(agent.grey(FIGURE_PANEL));
                assert!(fills.contains(&floor), "{agent:?}: {fills:?}");
            }

            let at = cx.debug_bounds(close).unwrap().center();
            cx.simulate_mouse_move(at, None, Modifiers::default());
            later(cx, 2000);
            let shapes = tab_shapes(cx, behind, " path ");
            let hovered = shapes.iter().flat_map(|(look, _)| colours_in(look));
            let greys = [CHAT_PILL, CHAT_PILL_HOVER].map(|of| said_as(agent.grey(of)));
            assert_eq!(hovered.collect::<HashSet<_>>(), greys.into(), "{behind}");
            let boxes = drawn_in(cx, close).into_iter();
            let boxes = boxes.filter(|(_, look)| look.contains(" quad "));
            let fills = boxes.map(|(_, look)| colours_in(&look).swap_remove(0));
            let grey = said_as(agent.grey(CHAT_METER));
            assert_eq!(fills.collect::<Vec<_>>(), [grey], "{agent:?}, {close}");
            cx.simulate_mouse_move(gpui::point(px(1.), px(1.)), None, Modifiers::default());

            press_window(&wb, cx, 1);
            is_filled(cx, front, TAB_UNSELECTED_FILL);
            is_filled(cx, behind, agent.grey(CHAT_PILL));
        }
    }
}

#[gpui::test]
fn a_section_is_tinted_as_its_picked_side_window_and_not_with_a_picked_card(
    cx: &mut TestAppContext,
) {
    let tint_of = |own: AgentColours| {
        [color_a(own.section_a), color(own.section_line)].map(|c| format!("{c:?}"))
    };
    for (account, agent) in OF_EVERY_AGENT {
        for (kind, tabs) in [(SideKind::Agents, [10, 11]), (SideKind::Shells, [3, 4])] {
            let (wb, cx) = open_two_tabs(cx, account, kind, tabs);
            let seen = fill_and_line_of_section(cx, 1);
            assert_eq!(seen, tint_of(agent.colours()), "{agent:?}, {kind:?}");

            wb.update(cx, |t, cx| t.open_view(1, cx));
            let view = a_view(1, tool_item(&wb, cx, 0));
            view_answer(&wb, cx, view);
            press_window(&wb, cx, crate::viewer::view_win(1));
            let seen = fill_and_line_of_section(cx, 1);
            assert_eq!(seen, tint_of(CLAUDE_COLOURS), "{agent:?}, a card");
        }
    }
}
