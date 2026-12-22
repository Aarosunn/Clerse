use super::*;
use crate::canvas::section::Drawn;
use crate::canvas::section::solve;
use crate::canvas::section::tests::{W1, drawn, open, with};

/// Windows 1..=n in one stack, window `i` with card `10 * i`; the last one shows.
fn stacked(n: i64) -> Drawn {
    let o = open(&[], &(1..=n).map(|i| 10 * i).collect::<Vec<_>>());
    let mut s = with(&open(&[], &[])).layout;
    for i in 1..=n {
        let id = add(&mut s, &o);
        find_mut(&mut s, id).unwrap().cards.push(10 * i);
    }
    drawn(&s, &o)
}
fn row(d: &Drawn) -> Vec<ViewsWindowId> {
    tabs(&d.layout, &d.open, 1)
}
fn tiles(d: &Drawn) -> Vec<SectionTile> {
    solve(&d.layout, &d.open)
        .tiles
        .iter()
        .map(|t| t.0)
        .collect()
}

/// Add > View makes one more window, a tab of the open one used last; its first card takes over
/// from "opened by hand", so it goes with its cards.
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
        Some((false, vec![7]))
    );
    assert_eq!(tiles(&drawn(&used.layout, &open(&[], &[]))), []);
}

/// A stack is one tile, the window it shows; another tab takes the tile with its width.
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
    let frame = |d: &Drawn| solve(&d.layout, &d.open).tiles[0].1;
    assert_eq!(frame(&now), frame(&d));
}

/// The shown tab minimised: the next one shows, else the one before. Back, it is shown again at
/// its place in the row.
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

/// A tab moves within its row; the tabs of minimised windows keep their place between.
#[test]
fn a_tab_takes_another_place_in_the_row() {
    let mut d = stacked(3);
    assert!(!reorder(&mut d.layout, &d.open, 3, 2));
    assert!(reorder(&mut d.layout, &d.open, 3, 0));
    assert_eq!(row(&d), [3, 1, 2]);
    assert!(reorder(&mut d.layout, &d.open, 3, 2));
    assert_eq!(row(&d), [1, 2, 3]);
}

/// "Views", "Views 2": the lowest free number, kept as long as the window lives; a name wins.
#[test]
fn a_window_keeps_its_number() {
    let d = stacked(3);
    let names = |d: &Drawn| d.layout.windows.iter().map(name).collect::<Vec<_>>();
    assert_eq!(names(&d), ["Views", "Views 2", "Views 3"]);
    // Window 1 loses its card; the next window takes its number.
    let o = open(&[], &[20, 30]);
    let mut s = drawn(&d.layout, &o).layout;
    let id = add(&mut s, &o);
    s.windows[1].name = "Notes".into();
    let now = drawn(&s, &o);
    assert_eq!(names(&now)[1..], ["Notes", "Views 3", "Views"]);
    assert_eq!(id, 4);
}

/// A new View goes to the window used last, which comes back if it is minimised.
#[test]
fn a_new_view_goes_to_the_window_used_last() {
    let d = stacked(2);
    let mut s = d.layout.clone();
    touch(&mut s, 1);
    minimise(&mut s, 1, true);
    let now = drawn(&s, &open(&[], &[10, 20, 70]));
    assert_eq!(find(&now.layout, 1).unwrap().cards, [10, 70]);
    assert_eq!(tiles(&now), [W1]);
    // A card that is minimised itself does not open its window.
    let mut o = open(&[], &[10, 20]);
    o.resting = vec![70];
    assert_eq!(tiles(&drawn(&s, &o)), [SectionTile::Views(2)]);
}

/// Windows without a View are forgotten, the ones used longest ago first.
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
