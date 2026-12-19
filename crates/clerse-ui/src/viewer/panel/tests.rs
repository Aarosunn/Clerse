use super::*;

const WIN: Rect = Rect {
    x: 10.,
    y: 20.,
    w: 600.,
    h: 400.,
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn at(l: &CardLayout, id: ViewId) -> Rect {
    l.cards
        .iter()
        .find(|(c, _)| *c == id)
        .expect("card laid out")
        .1
}

#[test]
fn one_card_fills_the_window_and_two_wide_cards_sit_side_by_side() {
    let mut t = CardTree::default();
    let l = t.rects(&[1], WIN);
    assert_eq!(l.cards, [(1, WIN)]);
    assert!(l.gutters.is_empty());
    // 600 x 400 is wider than 1.15 x tall: the second card goes beside, half each.
    let l = t.rects(&[1, 2], WIN);
    assert_eq!(at(&l, 1), rect(10., 20., 296., 400.));
    assert_eq!(at(&l, 2), rect(314., 20., 296., 400.));
    assert_eq!(
        l.gutters,
        [Gutter {
            across: true,
            rect: rect(306., 20., GAP, 400.)
        }]
    );
}

#[test]
fn a_third_card_splits_the_largest_along_its_longer_side() {
    let mut t = CardTree::default();
    t.rects(&[1, 2], WIN);
    // Both are 296 x 400, tied: the first is split, and it is taller than wide, so stacked.
    let l = t.rects(&[1, 2, 3], WIN);
    assert_eq!(at(&l, 1), rect(10., 20., 296., 196.));
    assert_eq!(at(&l, 3), rect(10., 224., 296., 196.));
    assert_eq!(at(&l, 2), rect(314., 20., 296., 400.));
    assert_eq!(l.gutters.len(), 2, "one gutter per split");
    // The fourth takes the now largest card (2) and splits it stacked too.
    let l = t.rects(&[1, 2, 3, 4], WIN);
    assert_eq!(at(&l, 2), rect(314., 20., 296., 196.));
    assert_eq!(at(&l, 4), rect(314., 224., 296., 196.));
}

#[test]
fn the_side_by_side_threshold_is_one_point_one_five() {
    let first_two = |w: f32, h: f32| {
        let mut t = CardTree::default();
        t.rects(&[1], rect(0., 0., w, h));
        t.rects(&[1, 2], rect(0., 0., w, h)).gutters[0].across
    };
    assert!(first_two(460., 400.), "w == h * 1.15");
    assert!(!first_two(459., 400.), "just under");
}

#[test]
fn a_share_never_takes_a_card_under_its_minimum() {
    let mut t = CardTree::default();
    // 2 x 170 + 8 is the least that holds two cards side by side.
    let l = t.rects(&[1, 2], rect(0., 0., 348., 130.));
    assert_eq!(at(&l, 1).w, MIN_W);
    assert_eq!(at(&l, 2).w, MIN_W);
    // Narrower than that, the second card is still given its minimum (it overflows).
    let l = t.rects(&[1, 2], rect(0., 0., 300., 130.));
    assert_eq!(at(&l, 1).w, MIN_W);
    assert_eq!(at(&l, 2).x, MIN_W + GAP);
}

#[test]
fn a_card_that_leaves_gives_its_room_and_comes_back_to_its_place() {
    let mut t = CardTree::default();
    t.rects(&[1, 2, 3], WIN);
    let before = t.rects(&[1, 2, 3], WIN);
    // Card 3 is minimised: card 1 takes the whole left column again.
    let l = t.rects(&[1, 2], WIN);
    assert_eq!(at(&l, 1), rect(10., 20., 296., 400.));
    assert_eq!(l.cards.len(), 2);
    // Restored: the same place and size as before it left.
    assert_eq!(t.rects(&[1, 2, 3], WIN), before);
}

#[test]
fn a_card_whose_neighbours_moved_apart_joins_as_new() {
    let mut t = CardTree::default();
    t.rects(&[1, 2, 3], WIN);
    // 3 sat under 1. With 1 gone too, there is no such neighbour left to recall it beside.
    t.rects(&[2], WIN);
    let l = t.rects(&[2, 3], WIN);
    assert_eq!(l.cards.len(), 2);
    assert_eq!(
        at(&l, 2).w + at(&l, 3).w + GAP,
        WIN.w,
        "a fresh split of the one card"
    );
}

#[test]
fn no_open_cards_is_an_empty_layout() {
    let mut t = CardTree::default();
    t.rects(&[1], WIN);
    assert_eq!(
        t.rects(&[], WIN),
        CardLayout {
            cards: vec![],
            gutters: vec![]
        }
    );
}

#[test]
fn a_card_moved_beside_another_takes_that_side_and_keeps_the_rest() {
    let mut t = CardTree::default();
    t.rects(&[1, 2, 3], WIN);
    // 1 | 2 side by side, 3 under 1. Card 2 dropped under card 3: 1 above 3 above 2.
    let m = t.moved(2, 3, TileSide::Bottom).expect("a new order");
    let l = m.lay(WIN);
    assert!(at(&l, 1).y < at(&l, 3).y && at(&l, 3).y < at(&l, 2).y);
    assert_eq!(at(&l, 2).x, at(&l, 3).x);
    // Card 2 left of card 1: same column, so the row splits again.
    let m = t.moved(2, 1, TileSide::Left).unwrap();
    let l = m.lay(WIN);
    assert!(at(&l, 2).x < at(&l, 1).x);
    assert_eq!(at(&l, 2).y, at(&l, 1).y);
}

#[test]
fn a_move_onto_itself_an_unknown_card_or_its_own_place_changes_nothing() {
    let mut t = CardTree::default();
    t.rects(&[1, 2], WIN);
    assert_eq!(t.moved(1, 1, TileSide::Left), None);
    assert_eq!(t.moved(1, 9, TileSide::Left), None);
    assert_eq!(
        t.moved(1, 2, TileSide::Left),
        None,
        "1 already stands left of 2"
    );
    assert_eq!(CardTree::default().moved(1, 2, TileSide::Left), None);
}

#[test]
fn the_drop_side_is_the_nearest_cards_closest_edge() {
    let a = rect(0., 0., 100., 100.);
    let b = rect(120., 0., 100., 100.);
    let others = [(1, a), (2, b)];
    assert_eq!(
        drop_side(&others, None, (10., 50.)),
        Some((1, TileSide::Left))
    );
    assert_eq!(
        drop_side(&others, None, (50., 95.)),
        Some((1, TileSide::Bottom))
    );
    assert_eq!(
        drop_side(&others, None, (215., 50.)),
        Some((2, TileSide::Right))
    );
    assert_eq!(
        drop_side(&others, None, (170., 5.)),
        Some((2, TileSide::Top))
    );
    // Outside every card: the nearest one.
    assert_eq!(
        drop_side(&others, None, (300., 50.)),
        Some((2, TileSide::Right))
    );
    // Over the held card's own place: it goes back there.
    let own = rect(0., 120., 220., 100.);
    assert_eq!(drop_side(&others, Some(own), (50., 150.)), None);
}
