use super::clear::{cleared, later, tell};
use super::composer::pick_model;
use super::unsent::{app, chat};
use super::*;
use clerse_protocol::NodeStatus;
use clerse_theme::components::PickAt;
use clerse_theme::tokens::{
    ANTIGRAVITY_BODY, BRICK, CODEX_BODY, CREAM, MARK_ANTIGRAVITY_EYE, MARK_CODEX_EYE,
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
    for (account, eye, paths, orders) in [(1, claude, 2, 2), (4, codex, 2, 2), (3, agy, 31, 1)] {
        let (_, cx) = app(cx, answered_by(account));
        let drawn = paths_of_mark(cx);
        let cost = (drawn.len(), draw_orders(&drawn));
        assert_eq!(cost, (paths, orders), "account {account}: {drawn:#?}");
        let plain = drawn.iter().filter(|l| l.contains("Solid(")).count();
        assert_eq!(plain, paths, "a gradient moves with the part in sight");
        let eyes = [claude, codex, agy].map(|of| with(&drawn, of));
        assert_eq!(eyes, [claude, codex, agy].map(|of| usize::from(of == eye)));
        let bodies = [BRICK, CODEX_BODY].map(|of| with(&drawn, of));
        assert_eq!(bodies, [claude, codex].map(|of| usize::from(of == eye)));
        let of = |hues: std::ops::Range<f32>| {
            let hues = drawn.iter().filter(|l| hues.contains(&hue_of(l)));
            hues.count()
        };
        if eye == agy {
            let (blue, green) = (of(0.5..0.6), of(0.35..0.5));
            assert!(blue > 5 && green > 5, "{blue} blue, {green} green");
            assert_eq!(blue + green, paths - 1, "all but the eye");
        }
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
    for (account, colour) in [(2, MARK_ANTIGRAVITY_EYE), (3, MARK_CODEX_EYE)] {
        pick_model(&wb, cx, account, PickAt::Model(0));
        draw(cx);
        assert_eq!(with(&paths_of_mark(cx), colour), 1);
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

fn bar_of(cx: &mut VisualTestContext, tab: &'static str) -> String {
    later(cx, 2000);
    let tab = cx.debug_bounds(tab).expect("the window has a bar");
    let scale = cx.update(|w, _| w.scale_factor());
    let near = |a: f32, b: Pixels| (a / scale - f32::from(b)).abs() < 2.;
    let scene = cx.scene();
    let fills = scene.iter().filter_map(|line| {
        let ([x, y, _, h], look) = drawn_at(line)?;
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
    let own = [BRICK, CODEX_BODY, ANTIGRAVITY_BODY].map(|of| format!("{:?}", color(of)));
    assert_eq!([claude, codex, agy], own);
}

#[gpui::test]
fn the_bar_of_a_branch_with_nothing_sent_has_the_colour_of_the_picked_cli(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    super::unsent::select(&wb, cx, 3);
    later(cx, 2000);
    let (marks, bar) = (2, 1);
    assert_eq!(all_with(cx, [BRICK, CODEX_BODY]), [marks + bar, 0]);
    pick_model(&wb, cx, 3, PickAt::Model(0));
    assert_eq!(all_with(cx, [BRICK, CODEX_BODY]), [marks - 1, 1 + bar]);
}
