use clerse_protocol::ViewsWindow;
use proptest::prelude::*;
use serde_json::{Value, json};

use super::*;
use crate::canvas::landing::{self, Held as Dragged, Target};

const ROOT: NodeId = 1;
pub(in crate::canvas) const CHAT: SectionTile = SectionTile::Chat;
pub(in crate::canvas) const B2: SectionTile = SectionTile::Branch(2);
pub(in crate::canvas) const B3: SectionTile = SectionTile::Branch(3);
pub(in crate::canvas) const W1: SectionTile = SectionTile::Views(1);

pub(in crate::canvas) fn home() -> Home {
    Home::new((860., 900.), false)
}
fn first() -> SectionLayout {
    home().layout(ROOT, (368., 112.))
}
pub(in crate::canvas) fn views<const N: usize>(ids: [i64; N]) -> [Card; N] {
    ids.map(Card::View)
}
pub(in crate::canvas) fn terminals<const N: usize>(ids: [i64; N]) -> [Card; N] {
    ids.map(|terminal| Card::Terminal { terminal })
}
pub(in crate::canvas) fn open(branches: &[i64], views: &[i64]) -> Open {
    Open {
        branches: branches.to_vec(),
        views: views.iter().copied().map(Card::View).collect(),
        ..Default::default()
    }
}
fn settled(o: &Open) -> SectionLayout {
    settle(&first(), &home(), o)
}
pub(in crate::canvas) fn drawn(s: &SectionLayout, o: &Open) -> Drawn {
    Drawn {
        id: crate::canvas::layout::MAIN,
        layout: settle(s, &home(), o),
        home: home(),
        open: o.clone(),
        views: vec![],
        flows: false,
        way: None,
    }
}
pub(in crate::canvas) fn with(o: &Open) -> Drawn {
    drawn(&first(), o)
}
pub(in crate::canvas) fn row<T>(a: TileTree<T>, b: TileTree<T>) -> TileTree<T> {
    split(SplitDir::Row, 0.5, a, b)
}
pub(in crate::canvas) fn column<T>(a: TileTree<T>, b: TileTree<T>) -> TileTree<T> {
    split(SplitDir::Column, 0.5, a, b)
}
pub(in crate::canvas) fn leaf<T>(t: T) -> TileTree<T> {
    TileTree::Leaf(t)
}
fn xywh(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}
fn widths(s: &SectionLayout) -> Vec<(SectionTile, f32)> {
    solve(s).all().map(|(t, r)| (t, r.w)).collect()
}
fn rects(s: &SectionLayout) -> (Rect, Vec<(SectionTile, Rect)>) {
    let r = solve(s);
    (r.frame, r.all().collect())
}

fn tile_named(name: &str) -> SectionTile {
    let id = || name[1..].parse().unwrap();
    match name.as_bytes()[0] {
        b'c' => CHAT,
        b'b' => SectionTile::Branch(id()),
        _ => SectionTile::Views(id()),
    }
}

fn side_named(v: &Value) -> TileSide {
    match v.as_str().unwrap() {
        "l" => TileSide::Left,
        "r" => TileSide::Right,
        "t" => TileSide::Top,
        _ => TileSide::Bottom,
    }
}

#[test]
fn the_section_is_laid_out_as_on_the_page() {
    let runs: Vec<Value> = serde_json::from_str(include_str!("page.json")).unwrap();
    for (n, run) in runs.iter().enumerate() {
        let px = |v: &Value| v.as_f64().unwrap() as f32;
        let views = run["views"].as_bool().unwrap();
        let home = Home::new((px(&run["box"][0]), px(&run["box"][1])), views);
        let mut s = home.layout(ROOT, (0., 0.));
        s.windows = [1, 2]
            .map(|id| ViewsWindow {
                id,
                ..Default::default()
            })
            .to_vec();
        let mut o = open(&[], &[]);
        if views {
            s.windows[0].cards.push(Card::View(11));
            o.views.push(Card::View(11));
        }
        for (i, step) in run["steps"].as_array().unwrap().iter().enumerate() {
            let at = format!("run {n} step {i} {step}\n{s:?}");
            let tile = |k: &str| tile_named(step[k].as_str().unwrap());
            let card = |k: &str| step[k].as_i64().unwrap();
            let by = || {
                (
                    f64::from(px(&step["by"][1][0])),
                    f64::from(px(&step["by"][1][1])),
                )
            };
            let place = |s: &SectionLayout, held, target| {
                let d = Drawn {
                    id: 1,
                    layout: s.clone(),
                    home,
                    open: o.clone(),
                    views: vec![],
                    flows: false,
                    way: None,
                };
                landing::preview(&d, held, target, &[]).map_or(s.clone(), |(s, _)| s)
            };
            match step["op"].as_str().unwrap() {
                "toggle" => match tile("tile") {
                    SectionTile::Branch(b) if o.branches.contains(&b) => {
                        o.branches.retain(|x| *x != b);
                    }
                    SectionTile::Branch(b) => {
                        o.branches.push(b);
                        o.branches.sort_unstable();
                    }
                    SectionTile::Views(w) => {
                        let first = Card::View(w * 10 + 1);
                        if o.views.contains(&first) {
                            let on = !views_window::find(&s, w).unwrap().minimised;
                            views_window::minimise(&mut s, w, on);
                        } else {
                            s.windows[w as usize - 1].cards.push(first);
                            o.views.push(first);
                        }
                    }
                    t => panic!("{t:?}"),
                },
                "card" => {
                    let v = card("card");
                    s.windows[v as usize / 10 - 1].cards.push(Card::View(v));
                    o.views.push(Card::View(v));
                }
                "edge" => s = drag_edges(&s, by()),
                "gutter" => {
                    let g = solve(&s).gutters[step["gutter"].as_u64().unwrap() as usize];
                    s = drag_gutter(&s, g.which, by());
                }
                "place" => {
                    let target = Target::Beside(tile("on"), side_named(&step["side"]));
                    s = place(&s, Dragged::Tile(tile("tile")), target);
                }
                "moveCard" => {
                    let (v, on) = (card("card"), card("on"));
                    let target =
                        Target::CardBeside(v / 10, Card::View(on), side_named(&step["side"]));
                    s = place(&s, Dragged::Card(Card::View(v)), target);
                }
                _ => {}
            }
            s = settle(&s, &home, &o);
            let r = solve(&s);
            let same = |r: Rect, v: &Value| (0..4).all(|i| (xywh(r)[i] - px(&v[i])).abs() < 0.01);
            let size = &step["size"];
            assert_eq!([r.frame.w, r.frame.h], [px(&size[0]), px(&size[1])], "{at}");
            let tiles = step["tiles"].as_object().unwrap();
            assert_eq!(r.all().count(), tiles.len(), "{at}");
            for (k, v) in tiles {
                let got = r.tile(tile_named(k)).unwrap();
                assert!(same(got, v), "{k}: {got:?}, page {v}\n{at}");
            }
            for (k, v) in step["cards"].as_object().unwrap() {
                let got = r.card(Card::View(k.parse().unwrap())).unwrap();
                assert!(same(got, v), "card {k}: {got:?}, page {v}\n{at}");
            }
        }
    }
}

#[test]
fn a_chat_alone_stands_free_in_its_section_until_its_first_tile() {
    let one = settled(&open(&[], &[]));
    let r = solve(&one);
    assert_eq!(xywh(r.chat), [382., 124., 860., 900.]);
    assert_eq!(xywh(r.frame), [368., 112., 888., 926.]);
    assert!(r.tiles.is_empty() && r.gutters.is_empty());

    let two = settle(&one, &home(), &open(&[2], &[]));
    let r = solve(&two);
    assert_eq!(xywh(r.chat), [382., 124., 860., 900.]);
    assert_eq!(xywh(r.frame), [368., 112., 888. + 14. + 860., 926.]);

    let again = settle(&two, &home(), &open(&[], &[]));
    assert_eq!(xywh(solve(&again).frame), [368., 112., 888., 926.]);
}

#[test]
fn opening_a_tile_widens_only_a_section_without_room() {
    let one = settled(&open(&[2], &[]));
    assert_eq!(one.w, 888. + 14. + 860.);
    let o = open(&[2, 3], &[7]);
    let s = settle(&one, &home(), &o);
    assert_eq!(s.w, one.w);
    assert_eq!(
        widths(&s),
        [(CHAT, 572.), (B2, 390.), (B3, 390.), (W1, 340.)]
    );
    let mut small = one.clone();
    small.w = 900.;
    assert_eq!(
        settle(&small, &home(), &o).w,
        3. * 390. + 340. + 3. * 14. + 28.
    );
    let gutters = solve(&s).gutters;
    assert_eq!(gutters.len(), 3);
    assert!((gutters.iter()).all(|g| (g.rect.y, g.rect.w, g.rect.h) == (150., 14., 874.)));
    let mut wide = one;
    wide.w = 3000.;
    assert_eq!(settle(&wide, &home(), &o).w, 3000.);
}

#[test]
fn a_chat_that_starts_with_views_is_narrower() {
    let home = Home::new((860., 900.), true);
    let o = open(&[], &[7]);
    let s = settle(&home.layout(ROOT, (0., 0.)), &home, &o);
    assert_eq!(widths(&s), [(CHAT, 777.), (W1, 703.)]);
    assert_eq!(Home::new((390., 250.), true).h, 300. + HEAD + PAD);
}

#[test]
fn a_tile_under_the_chat_comes_back_under_it() {
    let o = open(&[2], &[]);
    let mut s = settled(&o);
    s.col = split(SplitDir::Column, 0.4, leaf(CHAT), leaf(B2));
    s.tree = None;
    s = settle(&s, &home(), &o);
    let before = rects(&s);
    let gone = settle(&s, &home(), &open(&[], &[]));
    assert_eq!(gone.col, leaf(CHAT));
    assert_eq!(rects(&settle(&gone, &home(), &o)), before);
}

#[test]
fn a_tile_without_its_neighbour_joins_the_row() {
    let s = settle(&settled(&open(&[2, 3], &[])), &home(), &open(&[2], &[]));
    let o = open(&[3, 4], &[]);
    let s = settle(&s, &home(), &o);
    assert_eq!(s.tree.map(|t| t.leaves().len()), Some(2));
}

#[test]
fn tiles_that_leave_the_chat_alone_come_back_as_they_stood() {
    let o = open(&[2, 3], &[]);
    let d = with(&o);
    let (s, _) = landing::preview(
        &d,
        Dragged::Tile(B3),
        Target::Beside(B2, TileSide::Bottom),
        &[],
    )
    .expect("under branch 2");
    let was = rects(&s);
    let gone = settle(&s, &home(), &open(&[], &[]));
    assert_eq!(gone.tree, None);
    let back = settle(&gone, &home(), &o);
    assert_eq!(rects(&back), was);
}

#[test]
fn a_tile_comes_back_beside_what_still_stands_there() {
    let o = open(&[2, 3], &[7]);
    let d = with(&o);
    let order = |s: &SectionLayout| -> Vec<SectionTile> {
        (s.tree.iter()).flat_map(|t| t.leaves()).copied().collect()
    };
    let (s, _) = landing::preview(
        &d,
        Dragged::Tile(B2),
        Target::Beside(CHAT, TileSide::Right),
        &[],
    )
    .expect("first beside the chat");
    assert_eq!(order(&s), [B2, B3, W1]);
    let d = drawn(&s, &open(&[3], &[7]));
    let (s, _) = landing::preview(
        &d,
        Dragged::Tile(W1),
        Target::Beside(CHAT, TileSide::Bottom),
        &[],
    )
    .expect("under the chat");
    assert_eq!(order(&settle(&s, &home(), &o)), [B2, B3]);
}

#[test]
fn a_tile_that_shows_has_no_place_to_come_back_to() {
    let o = open(&[2, 3], &[]);
    let gone = settle(&settled(&o), &home(), &open(&[2], &[]));
    let mut s = settled(&o);
    s.away = gone.away;
    assert_eq!(s.away.len(), 1);
    let s = settle(&s, &home(), &o);
    assert!(s.away.is_empty());
    assert_eq!(leaves(&s), [CHAT, B2, B3]);
}

#[test]
fn the_default_layout_undoes_every_arrangement() {
    let o = open(&[2, 3], &[7]);
    let fresh = settled(&o);
    let mut s = drag_gutter(&fresh, GutterId::Tree(1), (200., 0.));
    s = drag_edges(&s, (900., -200.));
    s = settle(&s, &home(), &o);
    assert_ne!(rects(&s), rects(&fresh));
    assert_eq!(
        rects(&settle(&home().reset(&s), &home(), &o)),
        rects(&fresh)
    );
}

#[test]
fn an_agents_window_stands_beside_what_started_it() {
    let mut o = open(&[2, 3], &[]);
    let (of_b2, of_chat) = (SectionTile::Agents(2), SectionTile::Shells(ROOT));
    o.agents = vec![of_b2, of_chat, SectionTile::Agents(9)];
    let order: Vec<_> = solve(&settled(&o)).tiles.iter().map(|t| t.0).collect();
    assert_eq!(order, [of_chat, B2, of_b2, B3]);
}

#[test]
fn a_parked_branch_takes_its_agents_window() {
    let agents = SectionTile::Agents(2);
    let mut all = open(&[2, 3], &[]);
    all.agents = vec![agents];
    let s = settled(&all);
    let was = rects(&s);
    let mut parked = open(&[3], &[]);
    parked.agents = vec![agents];
    let away = settle(&s, &home(), &parked);
    let left: Vec<_> = solve(&away).tiles.iter().map(|t| t.0).collect();
    assert_eq!(left, [B3]);
    assert_eq!(rects(&settle(&away, &home(), &all)), was);
}

#[test]
fn closing_gives_the_exact_widths_back() {
    let two = open(&[2, 3], &[]);
    let s = drag_gutter(&settled(&two), GutterId::Tree(1), (120., 0.));
    let s = settle(&s, &home(), &two);
    let was = widths(&s);
    let mut o = two.clone();
    o.agents = vec![SectionTile::Agents(2)];
    let with = settle(&s, &home(), &o);
    assert_eq!(widths(&with).len(), 4);
    assert_eq!(widths(&settle(&with, &home(), &two)), was);
}

#[test]
fn x_forgets_the_place_a_fold_keeps_it() {
    let (agents, two) = (SectionTile::Agents(2), open(&[2, 3], &[]));
    let mut o = two.clone();
    o.agents = vec![agents];
    let mut moved = settled(&o);
    let shape = row(row(leaf(agents), leaf(B2)), leaf(B3));
    moved.tree = Some(shape);
    let order = |s: &SectionLayout| -> Vec<_> {
        let back = settle(s, &home(), &o);
        solve(&back).tiles.iter().map(|t| t.0).collect()
    };
    let mut gone = settle(&moved, &home(), &two);
    assert_eq!(order(&gone), [agents, B2, B3]);
    forget(&mut gone, agents);
    assert_eq!(order(&gone), [B2, agents, B3]);
}

#[test]
fn a_layout_with_unknown_ids_still_loads() {
    let o = open(&[2], &[7]);
    let mut s = first();
    s.w = 2000.;
    s.tree = Some(row(
        row(leaf(SectionTile::Branch(99)), leaf(B2)),
        leaf(SectionTile::Views(5)),
    ));
    s.stacks = vec![clerse_protocol::ViewsStack {
        tabs: vec![5, 6],
        shown: 6,
    }];
    let s = settle(&s, &home(), &o);
    let tiles: Vec<_> = solve(&s).tiles.iter().map(|t| t.0).collect();
    assert_eq!(tiles.len(), 2, "{tiles:?}");
    assert!(tiles.contains(&B2) && s.stacks.is_empty());
    let mut bad = first();
    bad.col = column(leaf(B2), leaf(CHAT));
    let s = settle(&bad, &home(), &o);
    assert_eq!(s.col, leaf(CHAT));
    assert_eq!(solve(&s).tiles.len(), 2);
}

#[derive(Debug, Clone)]
enum Step {
    Branch(i64),
    Card(Card),
    Minimise(usize),
    Window,
    Gutter(usize, (f64, f64)),
    Edges((f64, f64)),
    Drop(usize, (f32, f32)),
    DropTab(usize, (f32, f32)),
    DropCard(usize, (f32, f32)),
}

fn step() -> impl Strategy<Value = Step> {
    step_with((1..8i64).prop_map(Card::View))
}

fn step_of_both_kinds() -> impl Strategy<Value = Step> {
    step_with((1..5i64, any::<bool>()).prop_map(|(id, view)| match view {
        true => Card::View(id),
        false => Card::Terminal { terminal: id },
    }))
}

fn step_with(card: impl Strategy<Value = Card>) -> impl Strategy<Value = Step> {
    let by = || (-900..900i32, -900..900i32).prop_map(|(x, y)| (f64::from(x), f64::from(y)));
    let at = || (0f32..1., 0f32..1.);
    prop_oneof![
        3 => (2..6i64).prop_map(Step::Branch),
        3 => card.prop_map(Step::Card),
        2 => (0..4usize).prop_map(Step::Minimise),
        1 => Just(Step::Window),
        3 => (0..8usize, by()).prop_map(|(i, by)| Step::Gutter(i, by)),
        2 => by().prop_map(Step::Edges),
        4 => (0..8usize, at()).prop_map(|(i, at)| Step::Drop(i, at)),
        1 => (0..8usize, at()).prop_map(|(i, at)| Step::DropTab(i, at)),
        2 => (0..8usize, at()).prop_map(|(i, at)| Step::DropCard(i, at)),
    ]
}

fn toggle<T: PartialEq>(all: &mut Vec<T>, id: T) {
    match all.iter().position(|x| *x == id) {
        Some(i) => drop(all.remove(i)),
        None => all.push(id),
    }
}

fn take(d: &Drawn, step: &Step) -> Drawn {
    let (mut s, mut o) = (d.layout.clone(), d.open.clone());
    let f = d.frame();
    let point = |at: (f32, f32)| (f.x + at.0 * f.w, f.y + at.1 * f.h);
    let dropped = |held: Option<Dragged>, at| {
        let Some(held) = held else {
            return s.clone();
        };
        match landing::drop_at(d, held, point(at)) {
            Some((s, rect)) => {
                let now = solve(&settle(&s, &d.home, &d.open));
                let landed = match held {
                    Dragged::Tile(t) => now.tile(t),
                    Dragged::Tab(w) => now.tile(SectionTile::Views(w)),
                    Dragged::Card(v) => now.card(v),
                };
                assert_eq!(rect, landed, "the box shown is where it lands: {held:?}");
                s
            }
            None => s.clone(),
        }
    };
    match *step {
        Step::Branch(b) => toggle(&mut o.branches, b),
        Step::Card(c) => toggle(&mut o.views, c),
        Step::Minimise(i) => {
            if let Some(w) = s.windows.get(i).cloned() {
                views_window::minimise(&mut s, w.id, !w.minimised);
            }
        }
        Step::Window if s.windows.len() < 4 => drop(views_window::add(&mut s, &o)),
        Step::Window => {}
        Step::Gutter(i, by) => {
            if let Some(g) = solve(&s).gutters.get(i) {
                s = drag_gutter(&s, g.which, by);
            }
        }
        Step::Edges(by) => s = drag_edges(&s, by),
        Step::Drop(i, at) => {
            let held = solve(&s).tiles.get(i).map(|t| Dragged::Tile(t.0));
            s = dropped(held, at);
        }
        Step::DropTab(i, at) => {
            let held = s.stacks.first().and_then(|k| k.tabs.get(i)).copied();
            let held = held.filter(|w| views_window::tabs(&s, &o, *w).contains(w));
            s = dropped(held.map(Dragged::Tab), at);
        }
        Step::DropCard(i, at) => s = dropped(o.views.get(i).map(|v| Dragged::Card(*v)), at),
    }
    drawn(&s, &o)
}

fn is_a_tiling(d: &Drawn) {
    let (s, o) = (&d.layout, &d.open);
    assert_eq!(&settle(s, &d.home, o), s, "settling twice changes nothing");
    let r = solve(s);
    let tiles: Vec<_> = r.all().collect();
    let mut want = o.tiles(s);
    want.push(CHAT);
    assert_eq!(
        tiles.iter().map(|t| t.0).collect::<HashSet<_>>(),
        want.into_iter().collect()
    );
    let f = r.frame;
    assert_eq!((r.chat.x, r.chat.y), (f.x + 14., f.y + 12.));
    for (i, (t, q)) in tiles.iter().enumerate() {
        let alone = *t == CHAT && s.col == leaf(CHAT);
        let h = if alone { INNER_MIN_H } else { (TILES.h)(t) } as f32;
        let w = (TILES.w)(t) as f32;
        assert!(
            q.w > w - 0.01 && q.h > h - 0.01,
            "{t:?} is under its minimum: {q:?}"
        );
        assert!(
            q.x >= f.x + 13.99 && q.x + q.w <= f.x + f.w - 13.99,
            "{t:?} {q:?} {f:?}"
        );
        assert!(
            q.y >= f.y + 11.99 && q.y + q.h <= f.y + f.h - 13.99,
            "{t:?} {q:?} {f:?}"
        );
        for (u, p) in &tiles[i + 1..] {
            let apart = |a: f32, aw: f32, b: f32, bw: f32| a + aw < b + 0.01 || b + bw < a + 0.01;
            assert!(
                apart(q.x, q.w, p.x, p.w) || apart(q.y, q.h, p.y, p.h),
                "{t:?} {q:?} lies over {u:?} {p:?}"
            );
        }
    }
}

fn kinds_are_apart(d: &Drawn) {
    let s = &d.layout;
    let all = |cards: Vec<Card>| {
        let terminals = cards.iter().filter(|c| c.view().is_none()).count();
        assert!(
            terminals == 0 || terminals == cards.len(),
            "{cards:?}\n{s:?}"
        );
    };
    let cards_of = |id: &ViewsWindowId| -> Vec<Card> {
        let w = views_window::find(s, *id);
        w.map_or(vec![], |w| w.cards.clone())
    };
    for w in &s.windows {
        all(w.cards.clone());
        let tiled = w.tree.iter().flat_map(|t| t.leaves());
        all(tiled.copied().chain(w.cards.clone()).collect());
    }
    for k in &s.stacks {
        all(k.tabs.iter().flat_map(cards_of).collect());
    }
    for c in &d.open.views {
        let holders = s.windows.iter().filter(|w| w.cards.contains(c)).count();
        assert_eq!(holders, 1, "{c:?}\n{s:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

    #[test]
    fn views_and_terminals_never_share_a_window_or_a_stack(
        steps in prop::collection::vec(step_of_both_kinds(), 1..24),
    ) {
        let mut d = with(&open(&[], &[]));
        for step in &steps {
            d = take(&d, step);
            is_a_tiling(&d);
            kinds_are_apart(&d);
        }
    }

    #[test]
    fn any_arrangement_stays_a_tiling(steps in prop::collection::vec(step(), 1..24)) {
        let mut d = with(&open(&[], &[]));
        for step in &steps {
            d = take(&d, step);
            is_a_tiling(&d);
        }
    }

    #[test]
    fn a_tile_that_goes_and_comes_back_changes_nothing(
        steps in prop::collection::vec(step(), 1..16),
        which in 0..8usize,
    ) {
        let d = steps.iter().fold(with(&open(&[], &[])), |d, s| take(&d, s));
        let before = rects(&d.layout);
        let tiles = solve(&d.layout).tiles;
        if tiles.is_empty() {
            return Ok(());
        }
        let back = match tiles[which % tiles.len()].0 {
            SectionTile::Views(w) if views_window::tabs(&d.layout, &d.open, w).len() == 1 => {
                let mut s = d.layout.clone();
                views_window::minimise(&mut s, w, true);
                let mut s = drawn(&s, &d.open).layout;
                prop_assert!(views_window::minimised(&s, &d.open).iter().any(|m| m.0 == w));
                views_window::minimise(&mut s, w, false);
                drawn(&s, &d.open)
            }
            SectionTile::Branch(b) => {
                let mut o = d.open.clone();
                o.branches.retain(|x| *x != b);
                drawn(&drawn(&d.layout, &o).layout, &d.open)
            }
            _ => return Ok(()),
        };
        prop_assert_eq!(rects(&back.layout), before);
    }

    #[test]
    fn a_gutter_dragged_back_brings_every_rect_back(
        steps in prop::collection::vec(step(), 1..16),
        which in 0..8usize,
        by in (-300..300i32, -300..300i32),
    ) {
        let d = steps.iter().fold(with(&open(&[], &[])), |d, s| take(&d, s));
        let o = &d.open;
        let gutters = solve(&d.layout).gutters;
        if gutters.is_empty() {
            return Ok(());
        }
        let i = which % gutters.len();
        let g = gutters[i];
        prop_assert_eq!(&drag_gutter(&d.layout, g.which, (0., 0.)), &d.layout);
        prop_assert_eq!(&drag_edges(&d.layout, (0., 0.)), &d.layout);
        let by = (f64::from(by.0), f64::from(by.1));
        let there = drawn(&drag_gutter(&d.layout, g.which, by), o);
        let now = solve(&there.layout).gutters;
        let went = (f64::from(now[i].rect.x - g.rect.x), f64::from(now[i].rect.y - g.rect.y));
        let others = |all: &[Gutter]| {
            let mut all = all.to_vec();
            all.remove(i);
            all.iter().filter(|o| o.dir == g.dir).map(|o| (o.rect.x, o.rect.y)).collect::<Vec<_>>()
        };
        if others(&gutters) == others(&now) {
            let back = drawn(&drag_gutter(&there.layout, g.which, (-went.0, -went.1)), o);
            prop_assert_eq!(rects(&back.layout), rects(&d.layout));
        }
    }

    #[test]
    fn a_saved_section_loads_exactly(steps in prop::collection::vec(step(), 1..16)) {
        let d = steps.iter().fold(with(&open(&[], &[])), |d, s| take(&d, s));
        let text = serde_json::to_string(&d.layout).unwrap();
        let loaded = drawn(&serde_json::from_str(&text).unwrap(), &d.open);
        prop_assert_eq!(rects(&loaded.layout), rects(&d.layout));
        prop_assert_eq!(&loaded.layout.widths, &d.layout.widths);
    }
}

#[test]
fn a_chat_made_or_closed_is_shown_at_the_held_zoom_but_opening_a_canvas_is_not() {
    let drawn = |root: NodeId| Drawn {
        id: 1,
        layout: home().layout(root, (368., 112.)),
        home: home(),
        open: open(&[], &[]),
        views: vec![],
        flows: false,
        way: None,
    };
    let (a, b) = (drawn(ROOT), drawn(10));
    let both = [a.clone(), b.clone()];
    let one = [a.clone()];
    let none = BTreeSet::new();
    assert_eq!(chats_changed(&one, &both, &b, &none, None), Some(b.frame()));
    let left = |root| chats_changed(&both, &one, &a, &none, root);
    assert_eq!(left(Some(10)), Some(a.frame()));
    assert_eq!(left(None), None);
    assert_eq!(chats_changed(&both, &both, &a, &none, None), None);
    assert_eq!(chats_changed(&[], &one, &a, &none, None), None);
    assert_eq!(
        chats_changed(&[drawn(NO_CHAT)], &one, &a, &none, None),
        None
    );
}

#[test]
fn the_only_chat_reopened_from_the_new_chat_window_is_shown() {
    let drawn = |root: NodeId| Drawn {
        id: 1,
        layout: home().layout(root, (368., 112.)),
        home: home(),
        open: open(&[], &[]),
        views: vec![],
        flows: false,
        way: None,
    };
    let a = drawn(ROOT);
    let closed = BTreeSet::from([ROOT]);
    assert_eq!(
        chats_changed(
            &[drawn(NO_CHAT)],
            std::slice::from_ref(&a),
            &a,
            &closed,
            None
        ),
        Some(a.frame())
    );
    assert_eq!(
        chats_changed(&[], std::slice::from_ref(&a), &a, &closed, None),
        None
    );
}

#[test]
fn a_tiled_section_is_pushed_52_from_the_box_of_a_chat_alone() {
    let at = |id, root, branches: &[NodeId], y| {
        let open = open(branches, &[]);
        Drawn {
            id,
            layout: settle(&home().layout(root, (368., y)), &home(), &open),
            home: home(),
            open,
            views: vec![],
            flows: false,
            way: None,
        }
    };
    let (lone, tiled) = (at(1, ROOT, &[], 0.), at(2, 10, &[2], 500.));
    let mover = Mover {
        section: 1,
        dir: None,
    };
    let moved = pushed(&[lone.clone(), tiled], &[], Some(mover));
    let top = frame(&moved[0]).y;
    let chat = solve(&lone.layout).chat;
    assert_eq!(top - (lone.frame().y + lone.frame().h), 80.);
    assert_eq!(top - (chat.y + chat.h), 94.);
}

#[test]
fn a_new_chat_is_placed_120_under_the_lowest_one_at_the_left_edge() {
    let at = |root, x: f64, y: f64| SectionLayout {
        x,
        y,
        h: 400.,
        ..home().layout(root, (0., 0.))
    };
    let new = at(9, 0., 0.);
    let others = [at(1, 900., 500.), at(2, 300., 100.), new.clone()];
    let got = below(&new, &others).unwrap();
    assert_eq!((got.x, got.y), (300., 900. + 120. - 12.));
    assert_eq!(solve(&got).chat.y, 500. + 400. + 120.);
    assert_eq!(below(&new, std::slice::from_ref(&new)), None);
}

#[test]
fn a_stored_section_takes_its_cards_out_of_the_others() {
    let with = |root, cards: &[i64], x| SectionLayout {
        windows: vec![clerse_protocol::ViewsWindow {
            id: 1,
            cards: cards.iter().copied().map(Card::View).collect(),
            ..Default::default()
        }],
        ..home().layout(root, (x, 0.))
    };
    let cards = |l: &CanvasLayout| -> Vec<Vec<Card>> {
        let of = |s: &SectionLayout| s.windows.iter().flat_map(|w| w.cards.clone()).collect();
        l.sections.iter().map(of).collect()
    };
    let one = store(&CanvasLayout::default(), &[with(1, &[], 0.)]);
    let two = store(&one, &[with(2, &[7, 8], 2000.)]);
    let step = crate::undo::Placements::between(1, &one, &two);
    let over = store(&two, &[with(1, &[7], 0.)]);
    assert_eq!(cards(&over), [views([7]), views([8])]);
    assert_eq!(
        cards(&step.applied(&over, false)),
        [vec![], views([7, 8]).to_vec()]
    );

    let mut old = CanvasLayout {
        sections: vec![with(1, &[7], 0.), with(2, &[7, 8], 2000.)],
        ..Default::default()
    };
    old.one_place(&[]);
    assert_eq!(cards(&old), [views([7]), views([8])]);
}

#[test]
fn a_stored_section_takes_terminals_out_of_every_other_place() {
    let terminal = terminals([3])[0];
    let window = |id, card| ViewsWindow {
        id,
        cards: vec![card],
        ..Default::default()
    };
    let place = json!({"x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0});
    let before: CanvasLayout = serde_json::from_value(json!({
        "free": [{"id": 1, "place": place, "minimised": false, "shown": 1,
            "tabs": [{"id": 1, "cards": [{"terminal": 3}, {"terminal": 4}]}]}],
        "free_cards": [{"terminal": 3, "place": place}]}))
    .unwrap();
    let mut from = home().layout(2, (2000., 0.));
    from.windows = vec![window(1, terminal), window(2, Card::View(3))];
    let before = store(&before, &[from]);
    let mut to = home().layout(1, (0., 0.));
    to.windows = vec![window(1, terminal)];
    let after = serde_json::to_value(store(&before, &[to])).unwrap();
    let cards = |section: usize, window: usize| {
        after["sections"][section]["windows"][window]["cards"].clone()
    };
    let nothing = Value::Null;
    assert_eq!(
        (cards(1, 0), cards(0, 0)),
        (json!([{"terminal": 3}]), nothing.clone())
    );
    assert_eq!(cards(0, 1), json!([3]), "View 3 is another card");
    assert_eq!(
        after["free"][0]["tabs"][0]["cards"],
        json!([{"terminal": 4}])
    );
    assert_eq!(after["free_cards"], nothing);
}

fn chat_at(i: usize, root: NodeId, x: f64, y: f64) -> Drawn {
    let home = Home::new((600., 500.), false);
    Drawn {
        id: crate::canvas::layout::chat_section(i),
        layout: settle(&home.layout(root, (x, y)), &home, &Open::default()),
        home,
        open: Open::default(),
        views: vec![],
        flows: false,
        way: None,
    }
}

#[test]
fn a_grown_section_pushes_its_neighbour() {
    let a = chat_at(0, 1, 0., 0.);
    let b = chat_at(1, 20, a.layout.w + 80., 0.);
    let far = chat_at(2, 30, 0., 5000.);
    let grown = drag_edges(&a.layout, (100., 0.));
    let mover = Mover {
        section: a.id,
        dir: None,
    };
    let all = [a, b.clone(), far];
    assert!(pushed(&all, &[], None).is_empty(), "80 is clear");
    let moved = pushed(&all, std::slice::from_ref(&grown), Some(mover));
    assert_eq!(
        moved,
        [SectionLayout {
            x: b.layout.x + 100.,
            ..b.layout.clone()
        }]
    );
    let less = SectionLayout {
        h: b.layout.h - 50.,
        ..b.layout.clone()
    };
    let was = [all[0].layout.clone(), b.layout.clone()];
    let (drawn, new) = moves(&all, &was, vec![grown.clone(), less.clone()], mover);
    let pushed = SectionLayout {
        x: b.layout.x + 100.,
        ..less
    };
    assert_eq!(new, [pushed, grown]);
    assert_eq!(drawn.len(), 3);
}

#[test]
fn a_slide_counts_only_from_the_place_it_began() {
    let d = chat_at(2, 2, -480., 0.);
    let shift = Shift {
        home: -480.,
        by: -250.,
    };
    let mut slid = Slid(HashMap::from([(2, shift)]));
    assert_eq!(slid.drawn(&d).layout.x, -730.);
    assert_eq!(slid.drawn(&chat_at(2, 2, -500., 0.)).layout.x, -500.);
    assert_eq!(slid.take(2), Some(shift));
    assert_eq!(slid.by(&d.layout), 0.);
    slid.put_back(2, shift);
    assert_eq!(slid.by(&d.layout), -250.);
}
