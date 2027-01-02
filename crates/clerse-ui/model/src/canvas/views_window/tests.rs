use super::*;
use crate::canvas::section::Drawn;
use crate::canvas::section::solve;
use crate::canvas::section::tests::{W1, drawn, open, views, with};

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
