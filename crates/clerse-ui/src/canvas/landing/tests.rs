use clerse_protocol::SectionTile;

use super::*;
use crate::canvas::section::tests::{B2, B3, CHAT, W1, column, drawn, leaf, open, row, with};
use crate::canvas::section::{TAB, solve};

fn rect(d: &Drawn, t: SectionTile) -> Rect {
    solve(&d.layout, &d.open).tile(t).unwrap()
}
/// The point this far (0..1) across tile `t`.
fn on(d: &Drawn, t: SectionTile, (x, y): (f32, f32)) -> (f32, f32) {
    let r = rect(d, t);
    (r.x + x * r.w, r.y + y * r.h)
}
/// Tile `held` put down there: the tree right of the chat, and the left column.
fn dropped(d: &Drawn, held: SectionTile, at: (f32, f32)) -> Option<SectionLayout> {
    drop_at(d, Held::Tile(held), at).map(|(s, _)| s)
}
fn shape<T: Copy>(n: &TileTree<T>) -> TileTree<T> {
    match n {
        TileTree::Leaf(t) => leaf(*t),
        TileTree::Split(s) => split(s.dir, 0.5, shape(&s.a), shape(&s.b)),
    }
}

/// `dropSide`: the box under the pointer, then its nearest edge; a point on none counts for the
/// nearest only for something new.
#[test]
fn the_nearest_edge_of_the_tile_under_the_pointer_takes_the_drop() {
    let r = |x: f32| Rect {
        x,
        y: 0.,
        w: 100.,
        h: 200.,
    };
    let side = |at, near| drop_side([(1, r(0.)), (2, r(200.))], at, near);
    assert_eq!(side((10., 100.), false), Some((1, TileSide::Left)));
    assert_eq!(side((290., 100.), false), Some((2, TileSide::Right)));
    assert_eq!(side((250., 5.), false), Some((2, TileSide::Top)));
    assert_eq!(side((250., 195.), false), Some((2, TileSide::Bottom)));
    assert_eq!(side((330., 100.), false), None);
    assert_eq!(side((330., 100.), true), Some((2, TileSide::Right)));
}

/// Nothing goes above the chat or left of it: its lower edge is the place under it, every other
/// one the first place right of its column.
#[test]
fn the_chat_has_two_places() {
    let d = with(&open(&[2, 3], &[]));
    for at in [(0.02, 0.5), (0.5, 0.01), (0.98, 0.5)] {
        let s = dropped(&d, B3, on(&d, CHAT, at)).unwrap();
        assert_eq!(s.col, leaf(CHAT));
        assert_eq!(s.tree.as_ref().map(shape), Some(row(leaf(B3), leaf(B2))));
    }
    let s = dropped(&d, B3, on(&d, CHAT, (0.5, 0.98))).unwrap();
    assert_eq!(shape(&s.col), column(leaf(CHAT), leaf(B3)));
    assert_eq!(s.tree, Some(leaf(B2)));
    assert_eq!(
        preview(
            &d,
            Held::Tile(CHAT),
            Target::Beside(B2, TileSide::Left),
            &[]
        ),
        None
    );
}

/// On its own place, and where it stands already, a tile does not move; outside the tiles neither.
#[test]
fn a_drop_that_changes_nothing_is_none() {
    let d = with(&open(&[2, 3], &[]));
    assert_eq!(dropped(&d, B3, on(&d, B3, (0.5, 0.5))), None);
    assert_eq!(dropped(&d, B3, on(&d, B2, (0.98, 0.5))), None);
    let f = d.frame();
    assert_eq!(dropped(&d, B3, (f.x + f.w + 50., f.y + 50.)), None);
}

/// The box shown is the place and size the tile has after the drop, and the section fits again.
#[test]
fn a_moved_tile_keeps_its_width_and_the_section_its_own() {
    let d = with(&open(&[2, 3], &[]));
    let (s, mark) = drop_at(&d, Held::Tile(B3), on(&d, B2, (0.5, 0.98))).unwrap();
    assert_eq!(s.w, d.layout.w);
    assert_eq!(shape(s.tree.as_ref().unwrap()), column(leaf(B2), leaf(B3)));
    let after = drawn(&s, &d.open);
    assert_eq!(mark, Some(rect(&after, B3)));
    assert_eq!(after.layout.widths, d.layout.widths);
}

/// A branch pulled out of the chat is new: near the section's edge counts too.
#[test]
fn a_new_branch_has_a_place_beside_a_lone_chat() {
    let d = with(&open(&[], &[]));
    let f = d.frame();
    let (s, mark) = drop_at(&d, Held::Tile(B2), (f.x + f.w + 60., f.y + 400.)).unwrap();
    assert_eq!(s.tree, Some(leaf(B2)));
    assert_eq!(mark.map(|r| r.w), Some(860.));
    assert_eq!(drop_at(&d, Held::Tile(B2), (f.x + f.w + 600., f.y)), None);
}

/// Two Views windows, the second with card 8.
fn two_windows() -> Drawn {
    let one = with(&open(&[], &[7]));
    let mut s = one.layout.clone();
    let id = windows::make(&mut s);
    s.windows[1].cards.push(8);
    let d = drawn(&s, &open(&[], &[7, 8]));
    assert_eq!((id, solve(&d.layout, &d.open).tiles.len()), (2, 2));
    d
}

/// The head row or the middle of another Views window makes the held one a tab there; pulled out
/// again by its tab, it stands beside its own stack.
#[test]
fn a_window_stacks_on_another_and_leaves_by_its_tab() {
    let d = two_windows();
    let w2 = SectionTile::Views(2);
    let r = rect(&d, W1);
    for at in [on(&d, W1, (0.5, 0.5)), (r.x + 4., r.y + TAB as f32 / 2.)] {
        assert_eq!(
            target(&d, &solve(&d.layout, &d.open), Held::Tile(w2), &[], at),
            Some(Target::Stack(1))
        );
    }
    let (s, mark) = preview(&d, Held::Tile(w2), Target::Stack(1), &[]).unwrap();
    let d = drawn(&s, &d.open);
    assert_eq!(windows::tabs(&d.layout, &d.open, 1), [1, 2]);
    assert_eq!(
        d.layout.tree,
        Some(leaf(w2)),
        "the stack is one tile: the window it shows"
    );
    assert_eq!(mark, Some(rect(&d, w2)));
    let at = on(&d, w2, (0.98, 0.5));
    let (s, mark) = drop_at(&d, Held::Tab(2), at).unwrap();
    assert!(s.stacks.is_empty());
    assert_eq!(s.tree.as_ref().map(shape), Some(row(leaf(W1), leaf(w2))));
    assert_eq!(mark, solve(&s, &d.open).tile(w2));
}

/// A card lands beside another in its own window or in another one; the window it left stays only
/// while it has cards. On its own place, and off the windows, it goes nowhere.
#[test]
fn a_card_moves_within_and_between_windows() {
    let d = with(&open(&[], &[7, 8]));
    let card = |d: &Drawn, v| solve(&d.layout, &d.open).card(v).unwrap();
    let (r7, r8) = (card(&d, 7), card(&d, 8));
    let into = |d: &Drawn, v, at| drop_at(d, Held::Card(v), at);
    assert_eq!(into(&d, 8, (r8.x + r8.w / 2., r8.y + r8.h / 2.)), None);
    let (s, mark) = into(&d, 8, (r7.x + 3., r7.y + r7.h / 2.)).unwrap();
    assert_eq!(s.windows[0].tree, Some(row(leaf(8), leaf(7))));
    assert_eq!(mark, solve(&s, &d.open).card(8));

    let d = two_windows();
    let r7 = card(&d, 7);
    let (s, mark) = into(&d, 8, (r7.x + r7.w / 2., r7.y + r7.h - 3.)).unwrap();
    assert_eq!(s.windows[0].tree, Some(column(leaf(7), leaf(8))));
    assert_eq!(s.tree, Some(leaf(W1)));
    assert_eq!(mark, solve(&s, &d.open).card(8));
}

/// A loose card over a section without a Views window gets one.
#[test]
fn a_loose_card_makes_a_window_where_there_is_none() {
    let d = with(&open(&[2], &[]));
    let (s, mark) = drop_at(&d, Held::Card(7), on(&d, B2, (0.5, 0.5))).unwrap();
    assert_eq!(s.windows[0].cards, [7]);
    let after = drawn(&s, &open(&[2], &[7]));
    assert_eq!(mark, solve(&after.layout, &after.open).card(7));
}

/// The only tab of its stack that shows, pulled onto another window: its tile goes with it (once
/// only, or the daemon refuses the layout), and the minimised tab stays behind alone.
#[test]
fn the_last_open_tab_of_a_stack_takes_its_tile_along() {
    let mut s = two_windows().layout;
    let o = open(&[], &[7, 8]);
    let third = windows::make(&mut s);
    s.windows[2].empty = true;
    let d = drawn(&s, &o);
    let (s, _) = preview(
        &d,
        Held::Tile(SectionTile::Views(third)),
        Target::Stack(2),
        &[],
    )
    .unwrap();
    let mut s = drawn(&s, &d.open).layout;
    windows::minimise(&mut s, 2, true);
    let d = drawn(&s, &d.open);
    assert_eq!(windows::tabs(&d.layout, &d.open, third), [third]);
    let (s, mark) = preview(&d, Held::Tab(third), Target::Stack(1), &[]).unwrap();
    let tiles: Vec<_> = solve(&s, &d.open).tiles.iter().map(|(t, _)| *t).collect();
    assert_eq!(tiles, [SectionTile::Views(third)]);
    assert_eq!(windows::tabs(&s, &d.open, third), [1, third]);
    assert!(mark.is_some());
}

/// Three windows in one stack, card `10 * i` in window `i`, window 3 shown.
fn stacked() -> Drawn {
    let o = open(&[], &[10, 20, 30]);
    let mut s = with(&open(&[], &[])).layout;
    for i in 1..=3 {
        windows::add(&mut s, &o);
        s.windows[i - 1].cards.push(10 * i as i64);
    }
    drawn(&s, &o)
}

/// `tabRow`: the tabs whose middle is left of the pointer stand before the held one, whatever
/// their widths and however far the row is scrolled; the box is its own size after them.
#[test]
fn a_tab_takes_its_place_in_the_row_by_the_middles_of_the_others() {
    let d = stacked();
    let now = solve(&d.layout, &d.open);
    let tile = now.tile(SectionTile::Views(3)).unwrap();
    // Scrolled by 30: the first tab starts left of the row.
    let mut x = tile.x - 30.;
    let row: Vec<_> = [(1, 88., 13.), (2, 160., 13.), (3, 120., 32.)]
        .map(|(id, w, room)| {
            let rect = Rect {
                x,
                y: tile.y + 3.,
                w,
                h: 23.,
            };
            x += w + room;
            (id, TabAt { rect, room })
        })
        .to_vec();
    let over = |held, x| target(&d, &now, Held::Tab(held), &row, (x, tile.y - 5.));
    let middle = |i: usize| row[i].1.rect.x + row[i].1.rect.w / 2.;
    assert_eq!(over(1, middle(1) - 1.), None, "its own place");
    assert_eq!(over(1, middle(1) + 1.), Some(Target::Row(1)));
    assert_eq!(over(1, middle(2) + 1.), Some(Target::Row(2)));
    assert_eq!(over(3, middle(0) + 1.), Some(Target::Row(1)));
    assert_eq!(over(3, tile.x), Some(Target::Row(0)));

    let (s, mark) = preview(&d, Held::Tab(1), Target::Row(2), &row).unwrap();
    assert_eq!(windows::tabs(&s, &d.open, 1), [2, 3, 1]);
    assert_eq!(s.stacks[0].shown, 3, "the shown tab stays");
    let mark = mark.unwrap();
    let start = row[0].1.rect.x;
    assert_eq!((mark.x, mark.w), (start + 160. + 13. + 120. + 32., 88.));
    assert_eq!(preview(&d, Held::Tab(1), Target::Row(0), &row), None);
    // A row that is not measured is no place.
    assert_eq!(
        target(&d, &now, Held::Tab(1), &[], (middle(2), tile.y)),
        None
    );
}

/// A symbol takes a card before anything else under the pointer, and its window stays minimised.
/// Its own window's takes it only when it is loose.
#[test]
fn a_symbol_takes_a_card() {
    let mut s = two_windows().layout;
    s.windows[1].cards.push(9);
    windows::minimise(&mut s, 2, true);
    let d = drawn(&s, &open(&[], &[7, 8, 9]));
    let now = solve(&d.layout, &d.open);
    let symbol = windows::symbol_rect(d.frame(), 0, 1);
    let at = (symbol.x + 12., symbol.y + 12.);
    let over = |d: &Drawn, v| target(d, &now, Held::Card(v), &[], at);
    assert_eq!(over(&d, 7), Some(Target::Symbol(2)));
    assert_eq!(over(&d, 8), None, "its own window");
    let mut loose = d.clone();
    loose.open.views.retain(|v| *v != 8);
    assert_eq!(over(&loose, 8), Some(Target::Symbol(2)));
    let back = preview(&loose, Held::Card(8), Target::Symbol(2), &[]);
    assert_eq!(back.unwrap().1, Some(symbol), "the window still listed it");
    // In front of a window that reaches under it.
    let mut under = now.clone();
    under.tiles[0].1.y -= 100.;
    under.tiles[0].1.h += 100.;
    assert_eq!(
        target(&d, &under, Held::Card(7), &[], at),
        Some(Target::Symbol(2))
    );

    let (s, mark) = preview(&d, Held::Card(7), Target::Symbol(2), &[]).unwrap();
    assert_eq!(mark, Some(symbol));
    let after = drawn(&s, &d.open);
    assert_eq!(windows::minimised(&after.layout, &after.open), [(2, 3)]);
    assert!(
        solve(&after.layout, &after.open).tiles.is_empty(),
        "the window it left empty is gone"
    );
}

/// `end` of `cardDrag`: the stack a card left shows its window again, but not when the card went
/// into the tab it opened there.
#[test]
fn a_stack_keeps_an_opened_tab_only_with_the_card_in_it() {
    let mut d = stacked();
    d.open.views.push(31);
    d.layout.windows[2].cards.push(31);
    let d = drawn(&d.layout, &d.open);
    let mut opened = d.clone();
    opened.layout = tab_back(&d.layout, 1, &d.home, &d.open);
    assert_eq!(solve(&opened.layout, &d.open).tiles[0].0, W1);
    let left = |t| {
        let (s, _) = preview(&opened, Held::Card(31), t, &[]).unwrap();
        left_stack(s, 3, 31, &d.home, &d.open).stacks[0].shown
    };
    assert_eq!(left(Target::CardBeside(1, 10, TileSide::Right)), 1);
    assert_eq!(left(Target::NewWindow), 3);
}

/// Only a tab that does not show opens, and only where its row can be seen.
#[test]
fn a_hidden_tab_is_found_under_the_pointer() {
    let d = stacked();
    let now = solve(&d.layout, &d.open);
    let t = now.tile(SectionTile::Views(3)).unwrap();
    let place = |id, x| {
        let r = Rect {
            x,
            y: t.y + 3.,
            w: 100.,
            h: 23.,
        };
        (id, r)
    };
    let end = t.x + t.w - VIEWS_WIN_TAB_KEEP;
    let row = [place(3, t.x), place(1, t.x + 130.), place(2, end - 50.)];
    let at = |x| hidden_tab(&d, &now, row.into_iter(), (x, t.y + 10.));
    assert_eq!(at(t.x + 50.), None, "it shows");
    assert_eq!(at(t.x + 150.), Some(1));
    assert_eq!((at(end - 10.), at(end + 10.)), (Some(2), None));
}

/// `cardOut` / `cardIn`: a card that crosses is in one section after it. The window it leaves empty
/// goes, one in a stack leaves its place to the other tab, and the new section opens a window for
/// it.
#[test]
fn a_card_that_crosses_is_in_the_other_section_only() {
    let cards = |s: &SectionLayout| -> Vec<ViewId> {
        s.windows.iter().flat_map(|w| w.cards.clone()).collect()
    };
    let from = with(&open(&[], &[10]));
    let to = with(&open(&[3], &[]));
    let at = (to.frame().x + 40., to.frame().y + 40.);
    let now = solve(&to.layout, &to.open);
    let t = target(&to, &now, Held::Card(10), &[], at);
    assert_eq!(t, Some(Target::NewWindow));
    let (there, rect) = preview(&to, Held::Card(10), Target::NewWindow, &[]).unwrap();
    assert!(rect.is_some_and(|r| r.w > 0.));
    let left = without(&from, &from.layout, 10);
    assert_eq!((cards(&left), cards(&there)), (vec![], vec![10]));
    assert!(section::has(&from.layout, W1) && !section::has(&left, W1));
    assert!(left.w < from.layout.w, "only the chat is left");

    let d = stacked();
    let shown = d.layout.stacks[0].shown;
    let v = windows::find(&d.layout, shown).unwrap().cards[0];
    let left = without(&d, &d.layout, v);
    let mut open = d.open.clone();
    open.views.retain(|o| *o != v);
    let next = windows::top(&left, &open, shown);
    assert!(next != shown && section::has(&left, SectionTile::Views(next)));
}
