use super::*;
use crate::canvas::paint::intersects;
use crate::canvas::section::Home;
use crate::popups::radial::tests::open_left;
use crate::state::side_windows::{SideKey, SideKind};
use clerse_protocol::{
    CanvasLayout, SectionLayout, SectionTile, SplitDir, TileSplit, TileTree, TileWidth,
};
use clerse_theme::tokens::{POPOUT_LINE, POPOUT_LINE_FOCUS, SECTION_LINE, SECTION_LINE_WAITING};

const CLEAR: f32 = 14.;
const HALF_LINE: f32 = 0.75;
const HEAD: f32 = 12.;
const TAB: f32 = 32.;

fn stored(root: NodeId, x: f64) -> SectionLayout {
    Home::new((400., 600.), false).layout(root, (x, 0.))
}

fn row_of_chats(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for root in [10, 20] {
            for (id, parent, role) in [
                (root, None, Role::User),
                (root + 1, Some(root), Role::Assistant),
            ] {
                let node = node(id, parent, role);
                l.model.apply(Event::NodeCreated { node });
            }
        }
        l.ui.new_chat_size = Some((400., 600.));
        l.model.layout = Some(CanvasLayout {
            sections: vec![stored(1, 0.), stored(10, -494.), stored(20, -1002.)],
            ..Default::default()
        });
        l.model.select(Some(2));
        l.dirty = true;
    });
    draw(cx);
    (wb, cx)
}

fn standing_at(wb: &Entity<Workbench>, cx: &mut VisualTestContext, near: f64, far: f64) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.layout.as_mut().unwrap().sections =
            vec![stored(1, 0.), stored(10, near), stored(20, far)];
        l.dirty = true;
    });
    draw(cx);
}

fn with_branch(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        branch_3_made(&mut l.model);
        l.model.select(Some(2));
        l.dirty = true;
    });
    at_full_size(wb, cx);
}

fn at_full_size(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    draw(cx);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 1.;
        t.camera.pan = point(900., 100.);
    });
    draw(cx);
    super::camera_saved(wb, cx);
}

fn outlines(cx: &mut VisualTestContext, colours: &[u32]) -> Vec<([f32; 4], [f32; 4])> {
    let colours: Vec<String> = (colours.iter())
        .map(|c| format!("{:?}", gpui::Background::from(color(*c))))
        .collect();
    let scene = cx.scene();
    let k = cx.update(|w, _| w.scale_factor());
    (scene.iter())
        .filter(|l| l.contains(" path ") && colours.iter().any(|c| l.contains(c)))
        .filter_map(|l| {
            let (whole, look) = drawn_at(l)?;
            let seen: Vec<f32> = (look.split(" path ").next()?.split([' ', 'x']))
                .flat_map(str::parse)
                .collect();
            let seen: [f32; 4] = seen.try_into().ok()?;
            Some((whole.map(|n| n / k), seen.map(|n| n / k)))
        })
        .collect()
}

fn line(cx: &mut VisualTestContext) -> [f32; 4] {
    line_of(cx, 1)
}

fn line_of(cx: &mut VisualTestContext, root: NodeId) -> [f32; 4] {
    let own = mark(cx, root);
    let (right, bottom) = (f32::from(own.right()), f32::from(own.bottom()));
    let lines: Vec<_> = (outlines(cx, &[SECTION_LINE, SECTION_LINE_WAITING]).iter())
        .map(|l| l.0)
        .filter(|[x, y, w, h]| (x + w - right).abs() < 2. && (y + h - bottom).abs() < 2.)
        .collect();
    let [line] = lines[..] else {
        panic!("one line with a tab round section {root}: {lines:?}")
    };
    line
}

fn popup_edge(cx: &mut VisualTestContext) -> Option<f32> {
    (outlines(cx, &[POPOUT_LINE, POPOUT_LINE_FOCUS]).iter())
        .filter(|(whole, seen)| whole[2] > 200. && seen[2] > 0.)
        .map(|(_, seen)| seen[0])
        .reduce(f32::min)
}

fn mark(cx: &mut VisualTestContext, root: NodeId) -> gpui::Bounds<Pixels> {
    let mark = sel(crate::app::ui_map::section_mark(root));
    cx.debug_bounds(mark).expect("the section is drawn")
}

fn frames(cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        cx.next_frame();
    }
}

fn toggle_list(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.toggle_collection());
        cx.notify();
    });
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

fn left_of(b: gpui::Bounds<Pixels>) -> f32 {
    f32::from(b.left())
}

pub(super) const LEFT_POPUPS: [&str; 6] = [
    "views",
    "btw question",
    "btw history",
    "agents",
    "shells",
    "tools",
];

pub(super) fn press_left_popup(wb: &Entity<Workbench>, cx: &mut VisualTestContext, popup: &str) {
    let side = |t: &mut Workbench, kind, cx: &mut Context<Workbench>| {
        t.toggle_side_list(SideKey { kind, owner: 1 }, cx);
    };
    wb.update_in(cx, |t, w, cx| match popup {
        "views" => t.with_live(w, cx, |l| l.model.toggle_collection()),
        "btw question" if t.btw.panel.is_some() => t.close_btw(w, cx),
        "btw question" => t.open_panel(1, crate::state::BtwMode::Ask, w, cx),
        "btw history" => t.toggle_btw_history(1, w, cx),
        "agents" => side(t, SideKind::Agents, cx),
        "shells" => side(t, SideKind::Shells, cx),
        _ => t.click_group(1, 2, 0, cx),
    });
}

#[gpui::test]
fn the_line_goes_round_each_left_popup_and_back(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    for (id, name) in [("r", "Read"), ("g", "Grep")] {
        tool_ran(&wb, cx, id, name, json!({"file_path": "a.rs"}));
    }
    with_branch(&wb, cx);
    for popup in LEFT_POPUPS {
        let (closed, section) = (line(cx), mark(cx, 1));
        assert!(near(closed[0], left_of(section) - HALF_LINE), "{closed:?}");
        press_left_popup(&wb, cx, popup);
        frames(cx, 40);
        let edge = popup_edge(cx).unwrap_or_else(|| panic!("{popup} is open"));
        let round = line(cx);
        assert!(
            near(edge - round[0], CLEAR + HALF_LINE),
            "{popup}: popup {edge}, line {round:?}"
        );
        let now = mark(cx, 1);
        assert_eq!(now.size, section.size, "{popup}: the section's own size");
        assert!(
            near(round[0] + round[2], f32::from(now.right()) + HALF_LINE),
            "{popup}: the other sides stay: {round:?} {now:?}"
        );
        press_left_popup(&wb, cx, popup);
        frames(cx, 40);
        assert_eq!(popup_edge(cx), None, "{popup} is shut");
        let (after, now) = (line(cx), mark(cx, 1));
        assert!(near(after[0], left_of(now) - HALF_LINE), "{popup}");
        assert_eq!(after[2..], closed[2..], "{popup}: the line as it was");
    }
}

#[gpui::test]
fn the_line_keeps_its_margin_while_a_popup_opens_and_closes(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    for (what, ms) in [("opens", 280.), ("closes", 190.)] {
        toggle_list(&wb, cx);
        let (mut between, mut margins) = (0, vec![]);
        for _ in 0..(ms / 16.667) as usize {
            cx.next_frame();
            let (round, box_left) = (line(cx), left_of(mark(cx, 1)));
            let Some(edge) = popup_edge(cx) else {
                continue;
            };
            if edge < box_left {
                margins.push(edge - round[0]);
                between += usize::from(edge > box_left - 280.);
            }
        }
        assert!(between >= 4, "{what}: seen on the way: {margins:?}");
        assert!(
            margins.iter().all(|m| (10. ..20.).contains(m)),
            "{what}: {margins:?}"
        );
        frames(cx, 20);
    }
}

#[gpui::test]
fn the_plain_frame_of_a_chat_alone_goes_round_its_popup(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    at_full_size(&wb, cx);
    let closed = line(cx);
    toggle_list(&wb, cx);
    frames(cx, 40);
    let edge = popup_edge(cx).expect("the list is open");
    let (round, own) = (line(cx), mark(cx, 1));
    assert!(near(edge - round[0], CLEAR + HALF_LINE), "{edge} {round:?}");
    assert!(
        near(round[0] + round[2], f32::from(own.right()) + HALF_LINE)
            && near(round[1], f32::from(own.top()) - TAB - HALF_LINE)
            && near(round[1] + round[3], f32::from(own.bottom()) + HALF_LINE),
        "the other sides are the section's: {round:?} {own:?}"
    );
    toggle_list(&wb, cx);
    frames(cx, 40);
    assert_eq!(line(cx)[2..], closed[2..], "the line as it was");
}

#[gpui::test]
fn a_chat_alone_has_the_line_the_tab_and_the_pin_of_every_section(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    super::canvas_full::titled(&wb, cx, "A name of many words");
    super::canvas_full::canvas_says(&wb, cx, false);
    at_full_size(&wb, cx);
    for zoom in [0.2, 1., 2.] {
        wb.update(cx, |t, _| {
            t.camera.zoom = zoom;
            t.camera.pan = point(300., 200.);
        });
        draw(cx);
        let [left, top, right, bottom] = chat_seen(&wb, cx);
        let side = CLEAR * zoom;
        let want = [left - side, top - HEAD * zoom, right + side, bottom + side];
        let got = alone_line(cx, zoom);
        assert!(same_place(got, want), "{zoom}: {got:?}, not {want:?}");

        let mut place = |name| cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}"));
        let (title, pin) = (place("section-title"), place("section-pin-off"));
        let middle = want[1] - TAB * zoom / 2.;
        for at in [title.center().y, pin.center().y] {
            assert!(near(f32::from(at), middle), "{zoom}: in the tab, {at:?}");
        }
        assert!(pin.left() > title.right() && f32::from(pin.right()) < want[2]);
        let (bar, word) = (place("win-head-frame-1"), place("win-title"));
        assert!(near(f32::from(bar.size.height), 26. * zoom), "{bar:?}");
        assert!(
            word.size.width < title.size.width / 2.,
            "{zoom}: the bar says Chat, the tab the name: {word:?} {title:?}"
        );
    }
}

#[gpui::test]
fn an_old_canvas_opens_with_each_chat_in_its_place_and_no_section_over_another(
    cx: &mut TestAppContext,
) {
    const CLOSEST_OF_TWO_CHATS: f64 = 80.;
    let (wb, cx) = row_of_chats(cx);
    let beside = stored(10, -(400. + CLOSEST_OF_TWO_CHATS));
    let mut below = stored(20, 0.);
    below.y = 600. + CLOSEST_OF_TWO_CHATS;
    let old = CanvasLayout {
        sections: vec![stored(1, 0.), beside, below],
        ..Default::default()
    };
    let mut model = live_model();
    model.nodes = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.nodes.clone());
    model.layout = Some(old.clone());
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(model, w, cx));
    draw(cx);
    let mut taken: Vec<Rect> = vec![];
    for s in &old.sections {
        let chat = rect_of(&wb, cx, s.root as WinId);
        let (x, y) = (s.x as f32 + 14., s.y as f32 + 12.);
        assert_eq!([chat.x, chat.y, chat.w, chat.h], [x, y, 400., 600.]);
        let line = wb.read_with(cx, |t, _| {
            let own = (t.scene.sections.iter())
                .find(|o| o.tiled.as_ref().is_some_and(|t| t.chat == s.root));
            own.expect("it has its section").rect
        });
        assert_eq!(
            [line.x, line.y, line.w, line.h],
            [x - 14., y - 12., 428., 626.]
        );
        let with_tab = Rect {
            y: line.y - 32.,
            h: line.h + 32.,
            ..line
        };
        for other in &taken {
            assert!(!intersects(with_tab, *other), "{with_tab:?} {other:?}");
        }
        taken.push(with_tab);
    }
    let moved = sections_saved(&sent(&wb, cx));
    assert!(moved.iter().flatten().all(|s| old.sections.contains(s)));
}

fn alone_line(cx: &mut VisualTestContext, zoom: f32) -> [f32; 4] {
    let half = (2. * HALF_LINE * zoom).max(1.) / 2.;
    let [x, y, w, h] = line(cx);
    [x + half, y + half + TAB * zoom, x + w - half, y + h - half]
}

fn chat_seen(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> [f32; 4] {
    let r = rect_of(wb, cx, 1);
    wb.read_with(cx, |t, _| {
        let c = t.drawn_camera();
        let (x, y) = (c.pan.x + r.x * c.zoom, c.pan.y + r.y * c.zoom);
        [x, y, x + r.w * c.zoom, y + r.h * c.zoom]
    })
}

fn same_place(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| near(*a, b))
}

#[gpui::test]
fn the_line_of_a_chat_alone_is_14_px_away_and_36_above_at_every_zoom(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    at_full_size(&wb, cx);
    for zoom in [0.2, 1., 2.] {
        wb.update(cx, |t, _| t.camera.zoom = zoom);
        draw(cx);
        let [left, top, right, bottom] = chat_seen(&wb, cx);
        let (side, above) = (CLEAR * zoom, HEAD * zoom);
        let want = [left - side, top - above, right + side, bottom + side];
        let got = alone_line(cx, zoom);
        assert!(same_place(got, want), "{zoom}: {got:?}, not {want:?}");
    }
}

#[gpui::test]
fn a_chat_alone_and_its_popup_have_the_same_margin_in_every_frame(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    at_full_size(&wb, cx);
    for what in ["opens", "closes"] {
        toggle_list(&wb, cx);
        let mut past_the_box = 0;
        for frame in 0..40 {
            cx.next_frame();
            let [left, top, right, bottom] = chat_seen(&wb, cx);
            let edge = popup_edge(cx).map_or(left, |edge| edge.min(left));
            past_the_box += usize::from(edge < left - CLEAR);
            let want = [edge - CLEAR, top - HEAD, right + CLEAR, bottom + CLEAR];
            let got = alone_line(cx, 1.);
            assert!(
                same_place(got, want),
                "{what}, frame {frame}: {got:?}, not {want:?}"
            );
        }
        assert!(past_the_box >= 4, "{what}: {past_the_box} frames");
    }
}

#[gpui::test]
fn a_popup_of_a_branch_under_the_chat_is_gone_round_too(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    let closed = line(cx);
    let select = |cx: &mut VisualTestContext, right: bool| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let (all, chat, branch) = (
                l.model.layout.as_mut().unwrap(),
                TileTree::Leaf(SectionTile::Chat),
                TileTree::Leaf(SectionTile::Branch(3)),
            );
            let (mut s, w) = (stored(1, 0.), 400.);
            s.h = 1000.;
            s.widths = [SectionTile::Chat, SectionTile::Branch(3)]
                .map(|tile| TileWidth { tile, w })
                .into();
            if right {
                (s.tree, s.w) = (Some(branch), 842.);
            } else {
                s.col = TileTree::Split(Box::new(TileSplit {
                    dir: SplitDir::Column,
                    share: 0.5,
                    a: chat,
                    b: branch,
                }));
            }
            *(all.sections.iter_mut().find(|s| s.root == 1)).unwrap() = s;
            l.model.select(Some(3));
            l.dirty = true;
        });
        at_full_size(&wb, cx);
    };
    select(cx, false);
    let (above, own) = (rect_of(&wb, cx, 1), rect_of(&wb, cx, 3));
    assert!(own.x == above.x && own.y > above.y, "the branch is below");
    toggle_list(&wb, cx);
    frames(cx, 40);
    let (edge, round) = (popup_edge(cx).expect("its list"), line(cx));
    assert!(near(edge - round[0], CLEAR + HALF_LINE), "{edge} {round:?}");
    toggle_list(&wb, cx);
    frames(cx, 40);
    select(cx, true);
    toggle_list(&wb, cx);
    frames(cx, 40);
    popup_edge(cx).expect("its list");
    let round = line(cx);
    assert!(
        near(round[0], left_of(mark(cx, 1)) - HALF_LINE),
        "it stays inside the box, which changes nothing: {round:?} {closed:?}"
    );
}

#[gpui::test]
fn the_fan_is_gone_round_and_moves_no_section(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    standing_at(&wb, cx, -548., -1056.);
    with_branch(&wb, cx);
    let other = mark(cx, 10);
    open_left(&wb, cx);
    frames(cx, 40);
    let (own, round) = (left_of(mark(cx, 1)), line(cx));
    let ids = [
        "radial-views",
        "radial-agents",
        "radial-shells",
        "radial-history",
    ];
    let buttons = ids.into_iter().filter_map(|b| cx.debug_bounds(b));
    let edge = buttons.map(left_of).fold(f32::INFINITY, f32::min);
    assert!(round[0] < own - 60., "past the box: {round:?}");
    assert!(near(edge - round[0], CLEAR + HALF_LINE), "{edge} {round:?}");
    assert_eq!(mark(cx, 10), other, "a hover moves no section");
}

fn with_buttons(wb: &Entity<Workbench>, cx: &mut VisualTestContext, agents: bool, shells: bool) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        let can = &mut l.model.accounts[0].capabilities;
        (can.agents, can.shells) = (agents, shells);
        l.dirty = true;
        cx.notify();
    });
}

fn between_the_lines(cx: &mut VisualTestContext) -> f32 {
    line(cx)[0] - (f32::from(mark(cx, 10).right()) + HALF_LINE)
}

#[gpui::test]
fn the_closest_chat_stands_aside_until_the_fan_is_gone(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    let step = 428. + f64::from(crate::canvas::relax::GAP);
    standing_at(&wb, cx, -step, -2. * step);
    with_branch(&wb, cx);
    let places = |cx: &mut VisualTestContext| [10, 20].map(|id| rect_of(&wb, cx, id));
    let home = places(cx);
    sent(&wb, cx);
    for (count, agents, shells) in [(2, false, false), (3, true, false), (4, true, true)] {
        with_buttons(&wb, cx, agents, shells);
        open_left(&wb, cx);
        let mut gaps = vec![];
        for _ in 0..40 {
            gaps.push(between_the_lines(cx));
            cx.next_frame();
        }
        let more = ["radial-agents", "radial-shells"].map(|b| cx.debug_bounds(b).is_some());
        assert_eq!(more, [agents, shells], "{count} buttons");
        let open = between_the_lines(cx);
        assert!(near(open, 24. - 2. * HALF_LINE), "{count}: {open}");
        let aside = places(cx);
        assert!(aside[0].x < home[0].x, "{count}: {aside:?}");
        assert!(
            near(home[1].x - aside[1].x, home[0].x - aside[0].x),
            "{count}: the next keeps its 80: {aside:?}"
        );
        cx.simulate_mouse_move(point(px(1500.), px(900.)), None, Modifiers::default());
        for _ in 0..60 {
            cx.next_frame();
            gaps.push(between_the_lines(cx));
        }
        assert!(gaps.iter().all(|gap| *gap > 0.), "{count}: {gaps:?}");
        assert_eq!(cx.debug_bounds("radial-fan"), None, "{count}: it is gone");
        assert_eq!(places(cx), home, "{count}: back in its exact place");
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    draw(cx);
    let saved = sections_saved(&sent(&wb, cx)).concat();
    assert_eq!(saved, vec![], "only drawn");
}

#[gpui::test]
fn a_fan_that_gets_more_buttons_gets_more_room(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_buttons(&wb, cx, false, false);
    with_branch(&wb, cx);
    open_left(&wb, cx);
    frames(cx, 40);
    let two = rect_of(&wb, cx, 10);
    with_buttons(&wb, cx, true, false);
    frames(cx, 40);
    let open = between_the_lines(cx);
    assert!(near(open, 24. - 2. * HALF_LINE), "{open}");
    assert!(rect_of(&wb, cx, 10).x < two.x - 10., "it went on: {two:?}");
}

#[gpui::test]
fn a_section_in_the_way_stands_aside_until_the_popup_shuts(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    let places = |cx: &mut VisualTestContext| [10, 20].map(|id| rect_of(&wb, cx, id));
    let home = places(cx);
    toggle_list(&wb, cx);
    frames(cx, 6);
    let on_the_way = places(cx);
    frames(cx, 40);
    let aside = places(cx);
    let moved = home[0].x - aside[0].x;
    assert!(
        on_the_way[0].x < home[0].x && on_the_way[0].x > aside[0].x,
        "it slides: {on_the_way:?}"
    );
    let gap = line(cx)[0] - f32::from(mark(cx, 10).right());
    assert!(near(gap, 24. - HALF_LINE), "24 px clear of the line: {gap}");
    assert!(near(home[1].x - aside[1].x, moved), "the next keeps its 80");
    assert_eq!(aside.map(|r| r.y), home.map(|r| r.y));
    let saved = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        draw(cx);
        let mut calls = sections_saved(&sent(&wb, cx));
        calls.retain(|s| !s.is_empty());
        calls
    };
    assert_eq!(saved(cx), Vec::<Vec<SectionLayout>>::new(), "only drawn");
    toggle_list(&wb, cx);
    frames(cx, 40);
    assert_eq!(places(cx), home, "back in its exact place");
    assert_eq!(saved(cx), Vec::<Vec<SectionLayout>>::new());
}

#[gpui::test]
fn a_section_moved_meanwhile_stays_where_it_was_put(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    let home = rect_of(&wb, cx, 10);
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
    frames(cx, 40);
    let aside = rect_of(&wb, cx, 10);
    assert!(aside.x < home.x - 100., "{aside:?} {home:?}");
    let grab = super::windows::head_of(cx, 10).center();
    let by = point(px(-30.), px(700.));
    drag_by(cx, grab, by);
    let calls = sent(&wb, cx);
    frames(cx, 40);
    let put = rect_of(&wb, cx, 10);
    assert!(
        near(put.x, aside.x - 30.) && near(put.y, aside.y + 700.),
        "where the hand let go: {aside:?} {put:?}"
    );
    let saved = sections_saved(&calls);
    let own = saved.iter().flatten().rfind(|s| s.root == 10);
    assert!(near(own.expect("it is saved").x as f32 + 14., put.x));
    wb.update_in(cx, Workbench::close_btw);
    frames(cx, 40);
    assert_eq!(rect_of(&wb, cx, 10), put, "and it stays there");
}

#[gpui::test]
fn no_section_slides_while_a_button_is_down(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    let home = rect_of(&wb, cx, 10);
    let (free, m) = (point(px(1500.), px(900.)), Modifiers::default());
    cx.simulate_mouse_move(free, None, m);
    cx.simulate_mouse_down(free, MouseButton::Left, m);
    toggle_list(&wb, cx);
    frames(cx, 40);
    assert!(popup_edge(cx).is_some());
    assert_eq!(rect_of(&wb, cx, 10), home, "the button is down");
    cx.simulate_mouse_up(free, MouseButton::Left, m);
    frames(cx, 40);
    assert!(rect_of(&wb, cx, 10).x < home.x - 100., "now it makes room");
}

#[gpui::test]
fn the_line_is_drawn_while_only_its_bulge_is_on_screen(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    toggle_list(&wb, cx);
    frames(cx, 40);
    wb.update(cx, |t, _| t.camera.pan.x = 1700.);
    draw(cx);
    let own = rect_of(&wb, cx, 1);
    let left = wb.read_with(cx, |t, _| t.drawn_camera().pan.x + own.x);
    let edge = popup_edge(cx).expect("the list is on screen");
    assert!(left > 1650. && edge < 1500., "{left} {edge}");
    let round = line(cx);
    assert!(near(edge - round[0], CLEAR + HALF_LINE), "{edge} {round:?}");
}

fn margins(wb: &Entity<Workbench>, cx: &mut VisualTestContext, popup: &'static str) -> (f32, f32) {
    let (_, above, below) = clerse_theme::components::LEFT_POPUP_ROOM;
    let shown = cx.debug_bounds(popup).expect("it is open");
    let (pan, bulge) = wb.read_with(cx, |t, _| {
        let [holder] = &t.room.holders[..] else {
            panic!("it needs room")
        };
        (t.drawn_camera().pan.y, holder.outside.bulge())
    });
    let top = f32::from(shown.top()) + above - pan;
    let bottom = f32::from(shown.bottom()) - below - pan;
    assert!(bottom - top > 40., "{popup}: {shown:?}");
    (top - bulge.top, bulge.bottom - bottom)
}

#[gpui::test]
fn the_line_keeps_its_margin_above_and_below_a_popup(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    for popup in ["views-panel", "btw-panel"] {
        let press = |cx: &mut VisualTestContext| match popup {
            "views-panel" => toggle_list(&wb, cx),
            _ => wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx)),
        };
        press(cx);
        frames(cx, 40);
        let (above, below) = margins(&wb, cx, popup);
        assert!(
            near(above, CLEAR) && near(below, CLEAR),
            "{popup}: {above} {below}"
        );
        press(cx);
        frames(cx, 40);
    }
}

fn asides(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ids: std::ops::Range<i64>) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        for id in ids {
            let aside = clerse_protocol::Aside {
                id,
                project_id: 1,
                node_id: Some(2),
                question: format!("why {id}?"),
                status: clerse_protocol::NodeStatus::Done,
                content: clerse_protocol::NodeContent {
                    text: "Because.".into(),
                    ..Default::default()
                },
                created_at: id,
                account_id: 1,
                branch_node_id: None,
                view_id: None,
            };
            l.model.apply(Event::AsideUpdated { aside });
        }
        l.dirty = true;
        cx.notify();
    });
}

#[gpui::test]
fn the_line_goes_below_a_btw_history_too_tall_for_its_place(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    asides(&wb, cx, 5..35);
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
    frames(cx, 40);
    let tall = cx.debug_bounds("btw-panel").unwrap().size.height;
    assert!(f32::from(tall) > 500., "it fills its room: {tall:?}");
    let (above, below) = margins(&wb, cx, "btw-panel");
    assert!(near(above, CLEAR) && near(below, CLEAR), "{above} {below}");
}

#[gpui::test]
fn a_popup_that_grows_never_stands_out_of_the_line(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    asides(&wb, cx, 5..7);
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
    frames(cx, 40);
    let before = cx.debug_bounds("btw-panel").unwrap().size.height;
    asides(&wb, cx, 7..12);
    let mut seen = vec![];
    for _ in 0..20 {
        cx.next_frame();
        seen.push(margins(&wb, cx, "btw-panel"));
    }
    let after = cx.debug_bounds("btw-panel").unwrap().size.height;
    assert!(after > before + px(60.), "it grew: {before:?} {after:?}");
    assert!(
        (seen.iter()).all(|(above, below)| near(*above, CLEAR) && near(*below, CLEAR)),
        "{seen:?}"
    );
}

#[gpui::test]
fn a_section_that_stands_aside_is_never_crossed_by_the_line(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    let home = rect_of(&wb, cx, 10);
    for what in ["opens", "closes"] {
        toggle_list(&wb, cx);
        let mut gaps = vec![];
        for _ in 0..40 {
            cx.next_frame();
            gaps.push((line(cx)[0] - f32::from(mark(cx, 10).right())).round());
        }
        assert!(gaps.iter().all(|gap| *gap >= 0.), "{what}: {gaps:?}");
    }
    assert_eq!(rect_of(&wb, cx, 10), home, "back in its place");
}

#[gpui::test]
fn the_line_holds_every_button_of_a_fan_that_closes(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    wb.update(cx, |t, _| {
        let can = &mut t.live_mut().unwrap().model.accounts[0].capabilities;
        (can.agents, can.shells) = (true, true);
    });
    with_branch(&wb, cx);
    open_left(&wb, cx);
    frames(cx, 40);
    let (m, away) = (Modifiers::default(), point(px(1500.), px(900.)));
    cx.simulate_mouse_move(away, None, m);
    let ids = [
        "radial-views",
        "radial-agents",
        "radial-shells",
        "radial-history",
    ];
    let open = left_of(cx.debug_bounds("radial-shells").expect("four buttons"));
    let (mut late, mut seen) = (0, vec![]);
    for _ in 0..60 {
        cx.next_frame();
        let buttons = ids.into_iter().filter_map(|b| cx.debug_bounds(b));
        let Some(edge) = buttons.map(left_of).reduce(f32::min) else {
            break;
        };
        late += usize::from(edge > open + 1.);
        seen.push((edge - line(cx)[0]).round());
    }
    assert!(late >= 8, "seen while it closes: {seen:?}");
    assert!(seen.iter().all(|gap| *gap >= 5.), "{seen:?}");
    frames(cx, 20);
    let (round, own) = (line(cx), mark(cx, 1));
    assert!(near(round[0], left_of(own) - HALF_LINE), "the box again");
}

#[gpui::test]
fn a_slide_waits_until_the_last_button_is_up(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    with_branch(&wb, cx);
    let home = rect_of(&wb, cx, 10);
    let (free, m) = (point(px(1500.), px(900.)), Modifiers::default());
    cx.simulate_mouse_move(free, None, m);
    toggle_list(&wb, cx);
    frames(cx, 5);
    cx.simulate_mouse_down(free, MouseButton::Left, m);
    frames(cx, 1);
    let held = rect_of(&wb, cx, 10);
    assert!(held.x < home.x - 10., "on its way: {held:?}");
    cx.simulate_mouse_down(free, MouseButton::Right, m);
    cx.simulate_mouse_up(free, MouseButton::Right, m);
    frames(cx, 20);
    assert_eq!(rect_of(&wb, cx, 10), held, "the left button is down");
    cx.simulate_mouse_up(free, MouseButton::Left, m);
    frames(cx, 40);
    assert!(rect_of(&wb, cx, 10).x < held.x - 10., "now it goes on");
}

#[gpui::test]
fn the_line_of_a_waiting_chat_alone_is_lit_all_the_way_round(cx: &mut TestAppContext) {
    let (wb, cx) = row_of_chats(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let ask = permission("q", 1);
        l.model.apply(Event::ControlRequest(ask));
        l.dirty = true;
    });
    at_full_size(&wb, cx);
    toggle_list(&wb, cx);
    frames(cx, 40);
    let edge = popup_edge(cx).expect("the list is open");
    let lines = outlines(cx, &[SECTION_LINE_WAITING]);
    let [(round, _)] = lines[..] else {
        panic!("one lit line: {lines:?}")
    };
    assert!(near(edge - round[0], CLEAR + HALF_LINE), "{edge} {round:?}");
    assert_eq!(line(cx), round, "and no quiet one under it");
}

#[gpui::test]
fn a_card_dropped_on_a_section_that_stands_aside_keeps_its_place(cx: &mut TestAppContext) {
    use crate::viewer::view_win;
    let (wb, cx) = super::abroad::open_two(false, cx);
    let home = wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let sections = &mut l.model.layout.as_mut().unwrap().sections;
        let one = sections.iter().find(|s| s.root == 1).unwrap().clone();
        let ten = sections.iter_mut().find(|s| s.root == 10).unwrap();
        (ten.x, ten.y) = (one.x - ten.w - 94., one.y);
        let x = ten.x;
        l.model.select(Some(2));
        l.dirty = true;
        x
    });
    toggle_list(&wb, cx);
    frames(cx, 40);
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.3;
        t.camera.pan = point(700., 100.);
    });
    draw(cx);
    sent(&wb, cx);
    let (m, left) = (Modifiers::default(), Some(MouseButton::Left));
    let chat = rect_of(&wb, cx, 10);
    assert!(f64::from(chat.x) < home - 100., "it stands aside: {chat:?}");
    let grab = super::windows::head_of(cx, view_win(2)).center();
    let to = (chat.x + chat.w / 2., chat.y + chat.h / 2.);
    let to = super::sections::screen(&wb, cx, to);
    cx.simulate_mouse_move(grab, None, m);
    cx.simulate_mouse_down(grab, MouseButton::Left, m);
    cx.simulate_mouse_move(to, left, m);
    super::sections::settle(&wb, cx);
    cx.simulate_mouse_up(to, MouseButton::Left, m);
    super::sections::settle(&wb, cx);
    let saved = sections_saved(&sent(&wb, cx));
    let ten = saved.iter().flatten().find(|s| s.root == 10);
    let ten = ten.expect("the card came in");
    assert!(ten.windows.iter().any(|w| w.cards.contains(&2)), "{ten:?}");
    assert_eq!(ten.x, home, "its own place is saved");
}
