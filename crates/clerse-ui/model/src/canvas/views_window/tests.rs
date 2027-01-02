use super::*;
use crate::canvas::section::Drawn;
use crate::canvas::section::solve;
use crate::canvas::section::tests::{W1, drawn, open, terminals, views, with};

fn stacked(n: i64) -> Drawn {
    let o = open(&[], &(1..=n).map(|i| 10 * i).collect::<Vec<_>>());
    let mut s = with(&open(&[], &[])).layout;
    for i in 1..=n {
        let id = add(&mut s, &o);
        find_mut(&mut s, id).unwrap().cards.push(Card::View(10 * i));
    }
    drawn(&s, &o)
}
fn row(d: &Drawn) -> Vec<ViewsWindowId> {
    tabs(&d.layout, &d.open, 1)
}
fn tiles(d: &Drawn) -> Vec<SectionTile> {
    solve(&d.layout).tiles.iter().map(|t| t.0).collect()
}

#[test]
fn a_window_opened_by_hand_lives_until_its_cards_go() {
    let d = with(&open(&[], &[]));
    let mut s = d.layout.clone();
    let id = add(&mut s, &d.open);
    let empty = drawn(&s, &d.open);
    assert_eq!(tiles(&empty), [W1]);
    let used = drawn(&empty.layout, &open(&[], &[7]));
    assert_eq!(
        find(&used.layout, id).map(|w| (w.empty, w.cards.clone())),
        Some((false, views([7]).to_vec()))
    );
    assert_eq!(tiles(&drawn(&used.layout, &open(&[], &[]))), []);
}

#[test]
fn a_stack_shows_one_window() {
    let d = stacked(3);
    assert_eq!(
        (row(&d), tiles(&d)),
        (vec![1, 2, 3], vec![SectionTile::Views(3)])
    );
    let mut s = d.layout.clone();
    show(&mut s, 1);
    let now = drawn(&s, &d.open);
    assert_eq!(tiles(&now), [W1]);
    let frame = |d: &Drawn| solve(&d.layout).tiles[0].1;
    assert_eq!(frame(&now), frame(&d));
}

#[test]
fn a_minimised_tab_leaves_its_stack_to_a_neighbour() {
    let d = stacked(3);
    let mut s = d.layout.clone();
    minimise(&mut s, 3, true);
    let mut gone = drawn(&s, &d.open);
    assert_eq!(
        (row(&gone), tiles(&gone)),
        (vec![1, 2], vec![SectionTile::Views(2)])
    );
    assert_eq!(minimised(&gone.layout, &gone.open), [(3, 1)]);
    minimise(&mut gone.layout, 3, false);
    let back = drawn(&gone.layout, &d.open);
    assert_eq!(
        (row(&back), tiles(&back)),
        (vec![1, 2, 3], vec![SectionTile::Views(3)])
    );
    assert_eq!(back.layout.w, d.layout.w);
}

#[test]
fn a_tab_takes_another_place_in_the_row() {
    let mut d = stacked(3);
    assert!(!reorder(&mut d.layout, &d.open, 3, 2));
    assert!(reorder(&mut d.layout, &d.open, 3, 0));
    assert_eq!(row(&d), [3, 1, 2]);
    assert!(reorder(&mut d.layout, &d.open, 3, 2));
    assert_eq!(row(&d), [1, 2, 3]);
}

#[test]
fn a_window_keeps_its_number() {
    let d = stacked(3);
    let names = |d: &Drawn| d.layout.windows.iter().map(name).collect::<Vec<_>>();
    assert_eq!(names(&d), ["Views", "Views 2", "Views 3"]);
    let o = open(&[], &[20, 30]);
    let mut s = drawn(&d.layout, &o).layout;
    let id = add(&mut s, &o);
    s.windows[1].name = "Notes".into();
    let now = drawn(&s, &o);
    assert_eq!(names(&now)[1..], ["Notes", "Views 3", "Views"]);
    assert_eq!(id, 4);
}

#[test]
fn a_new_view_goes_to_the_window_used_last() {
    let d = stacked(2);
    let mut s = d.layout;
    touch(&mut s, 1);
    minimise(&mut s, 1, true);
    let now = drawn(&s, &open(&[], &[10, 20, 70]));
    assert_eq!(find(&now.layout, 1).unwrap().cards, views([10, 70]));
    assert_eq!(tiles(&now), [W1]);
    let mut o = open(&[], &[10, 20]);
    o.resting = views([70]).to_vec();
    assert_eq!(tiles(&drawn(&s, &o)), [SectionTile::Views(2)]);
    (o.views, o.resting) = (views([10]).to_vec(), views([20, 70]).to_vec());
    minimise(&mut s, 1, false);
    let now = drawn(&s, &o).layout;
    assert_eq!(minimised(&now, &o), [(2, 1)], "its only card is minimised");
}

#[test]
fn old_windows_without_a_view_are_forgotten() {
    let mut s = with(&open(&[], &[])).layout;
    for _ in 0..UNSEEN_KEPT + 3 {
        make(&mut s);
    }
    let s = drawn(&s, &open(&[], &[])).layout;
    assert_eq!(s.windows.len(), UNSEEN_KEPT);
    assert_eq!(s.windows[0].id, 4);
    assert_eq!(s.tree, None);
}

fn with_windows(cards: &[&[Card]], o: &Open) -> Drawn {
    let mut s = with(&open(&[], &[])).layout;
    for cards in cards {
        let id = make(&mut s);
        find_mut(&mut s, id).unwrap().cards = cards.to_vec();
    }
    drawn(&s, o)
}

fn open_cards_of(cards: &[&[Card]]) -> Open {
    let mut o = open(&[], &[]);
    o.views = cards.concat();
    o
}

#[test]
fn a_new_view_passes_by_a_terminal_window_that_was_used_last() {
    let cards: [&[Card]; 2] = [&views([10]), &terminals([10])];
    let mut o = open_cards_of(&cards);
    let mut s = with_windows(&cards, &o).layout;
    assert!(s.windows[1].used > s.windows[0].used);
    o.views.push(Card::View(20));
    let now = drawn(&s, &o).layout;
    assert_eq!(find(&now, 1).unwrap().cards, views([10, 20]));
    assert_eq!(find(&now, 2).unwrap().cards, terminals([10]));

    touch(&mut s, 1);
    o.views.extend(terminals([20]));
    let now = drawn(&s, &o).layout;
    assert_eq!(find(&now, 1).unwrap().cards, views([10, 20]));
    assert_eq!(find(&now, 2).unwrap().cards, terminals([10, 20]));
}

#[test]
fn a_new_view_beside_terminals_only_gets_a_window_of_its_own() {
    let cards: [&[Card]; 1] = [&terminals([3])];
    let mut o = open_cards_of(&cards);
    let s = with_windows(&cards, &o).layout;
    o.views.push(Card::View(3));
    let d = drawn(&s, &o);
    let all: Vec<_> = d.layout.windows.iter().map(|w| &w.cards[..]).collect();
    assert_eq!(all, [&terminals([3])[..], &views([3])[..]]);
    assert_eq!(tiles(&d).len(), 2);
}

#[test]
fn a_views_window_opened_by_hand_stacks_on_views_only() {
    let cards: [&[Card]; 1] = [&terminals([3])];
    let o = open_cards_of(&cards);
    let mut s = with_windows(&cards, &o).layout;
    let id = add(&mut s, &o);
    assert_eq!(s.stacks, []);
    let d = drawn(&s, &o);
    assert_eq!(tiles(&d).len(), 2);
    let second = add(&mut s, &o);
    assert_eq!(tabs(&s, &o, id), [id, second]);
}

#[test]
fn views_and_terminals_count_by_themselves() {
    let cards: [&[Card]; 5] = [
        &terminals([1]),
        &views([1]),
        &terminals([2]),
        &views([2]),
        &terminals([3]),
    ];
    let o = open_cards_of(&cards);
    let d = with_windows(&cards, &o);
    let names = |s: &SectionLayout| s.windows.iter().map(name).collect::<Vec<_>>();
    let all = [
        "Terminals",
        "Views",
        "Terminals 2",
        "Views 2",
        "Terminals 3",
    ];
    assert_eq!(names(&d.layout), all);
    let mut less = o.clone();
    less.views.retain(|c| *c != terminals([1])[0]);
    let mut s = drawn(&d.layout, &less).layout;
    let id = make(&mut s);
    find_mut(&mut s, id).unwrap().cards = terminals([4]).to_vec();
    less.views.extend(terminals([4]));
    let s = drawn(&s, &less).layout;
    assert_eq!(
        names(&s)[1..],
        [
            "Views",
            "Terminals 2",
            "Views 2",
            "Terminals 3",
            "Terminals"
        ]
    );
}

#[test]
fn unseen_terminal_windows_push_no_views_window_out() {
    let mut s = with(&open(&[], &[])).layout;
    for id in 1..=2 * UNSEEN_KEPT as i64 {
        let w = make(&mut s);
        find_mut(&mut s, w).unwrap().cards = match id % 2 {
            0 => views([id]).to_vec(),
            _ => terminals([id]).to_vec(),
        };
    }
    let now = drawn(&s, &open(&[], &[])).layout;
    assert_eq!(now.windows.len(), 2 * UNSEEN_KEPT);
}
