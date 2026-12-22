//! Picking up a tile, a tab or a card and putting it down in a section (UX page `dropSide`,
//! `tPlace`, `winPlace`, `tabPlace`, `cardPlace`).
//!
//! [`target`] says which place the pointer means. [`preview`] says what that place is: the
//! section's layout with the held thing there, and the box it takes. The box shown while dragging
//! and the drop are the same call, so they cannot differ. Pure.

use clerse_protocol::{
    SectionLayout, SectionTile, SplitDir, TileSide, TileTree, ViewId, ViewsWindowId,
};

use crate::canvas::scene::Rect;
use crate::canvas::section::{self, Drawn, Home, Open, Solved, chat_own, settle_from, solve};
use crate::canvas::split_tree::{self, drop_side, insert_at, same, split};
use crate::canvas::views_window as windows;
use clerse_theme::tokens::VIEWS_WIN_TAB_KEEP;

/// How far outside a section its nearest tile still counts for something new (canvas px).
const NEAR: f32 = 160.;
/// The middle of a Views window means its stack: this part of its sides does not (`stZone`).
const RIM: f32 = 0.2;

/// A View that is not made yet: a reply on its way out of its chat. It is new wherever it goes.
pub const NEW_CARD: ViewId = 0;

/// What is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// A tile: a branch, an agents window, a Views window with its whole stack. One that is not
    /// in the section yet is new there (a message pulled out as a branch).
    Tile(SectionTile),
    /// One tab of a stack.
    Tab(ViewsWindowId),
    /// A View: a card of the section, or one that comes from outside it.
    Card(ViewId),
}

/// A place in a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Beside, above or under a tile. The chat takes `Bottom` (the left column under it) and
    /// `Right` (first right of that column).
    Beside(SectionTile, TileSide),
    /// A tab in the place of this Views window.
    Stack(ViewsWindowId),
    /// A card: beside another one in this window.
    CardBeside(ViewsWindowId, ViewId, TileSide),
    /// A card: the only one in this window.
    Window(ViewsWindowId),
    /// A card: a Views window of its own.
    NewWindow,
    /// A card: into this minimised window, which stays minimised.
    Symbol(ViewsWindowId),
    /// A tab: this place in its own row, counted without itself.
    Row(usize),
}

/// A tab as its row laid it out (canvas px): its box, and the room from there to the next tab.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabAt {
    pub rect: Rect,
    pub room: f32,
}

/// The row of tabs a held tab stands in, in order, as drawn; empty for anything else.
pub type Row<'a> = &'a [(ViewsWindowId, TabAt)];

/// The place in section `d`, drawn as `now`, that `held` means at canvas point `at`; `None`: none,
/// or its own. `row`: a held tab's.
pub fn target(d: &Drawn, now: &Solved, held: Held, row: Row, at: (f32, f32)) -> Option<Target> {
    match held {
        Held::Tile(t) => tile_target(d, now, t, at),
        Held::Tab(w) => tab_target(d, now, w, row, at),
        Held::Card(v) => card_target(d, now, v, at),
    }
}

/// The section when `held` is put down at `target`, and the box it takes there (canvas px).
/// `None`: that changes nothing. `row`: a held tab's.
pub fn preview(
    d: &Drawn,
    held: Held,
    target: Target,
    row: Row,
) -> Option<(SectionLayout, Option<Rect>)> {
    let mut s = d.layout.clone();
    let mut open = d.open.clone();
    match (held, target) {
        (Held::Tile(SectionTile::Views(w)), Target::Stack(on)) => {
            let all =
                (s.stacks.iter().find(|k| k.tabs.contains(&w))).map_or(vec![w], |k| k.tabs.clone());
            if all.contains(&on) {
                return None;
            }
            let top = windows::top(&s, &open, w);
            take_tile(&mut s, SectionTile::Views(top));
            stack_on(&mut s, &open, &all, on, w);
        }
        (Held::Tab(w), Target::Stack(on)) => {
            if windows::tabs(&s, &open, w).contains(&on) {
                return None;
            }
            leave_stack(&mut s, &open, w);
            stack_on(&mut s, &open, &[w], on, w);
        }
        (Held::Tile(t), Target::Beside(k, side)) => {
            join_open(&mut open, t);
            place(&mut s, t, k, side)?;
        }
        (Held::Tab(w), Target::Beside(k, side)) => {
            let t = SectionTile::Views(w);
            let next = windows::next_tab(&s, &open, w);
            leave_stack(&mut s, &open, w);
            // Beside its own stack: beside the tab that shows there without it.
            let k = match next {
                Some(next) if k == t => SectionTile::Views(next),
                _ => k,
            };
            // It has a new window's width.
            section::set_own(&mut s, t, d.home.views_w);
            place(&mut s, t, k, side)?;
        }
        // Only the row changes: the tile it stands over stays as it is.
        (Held::Tab(w), Target::Row(to)) => {
            return windows::reorder(&mut s, &open, w, to).then(|| (s, row_box(row, w, to)));
        }
        (Held::Card(v), _) => {
            if !open.views.contains(&v) {
                open.resting.retain(|o| *o != v);
                open.views.push(v);
            }
            place_card(&mut s, &open, v, target)?;
        }
        _ => return None,
    }
    let had = d.layout.tree.is_some();
    let s = settle_from(s, had, &d.home, &open);
    // A loose card comes back even when its window still lists it as it was.
    let joins = matches!(held, Held::Card(v) if !d.open.views.contains(&v));
    if !joins && unchanged(&d.layout, &s) {
        return None;
    }
    let now = solve(&s, &open);
    let rect = match (held, target) {
        (_, Target::Symbol(id)) => symbol(d, id),
        (Held::Tile(t), _) => now.tile(t),
        (Held::Tab(w), _) => now.tile(SectionTile::Views(w)),
        (Held::Card(v), _) => now.card(v),
    };
    Some((s, rect))
}

/// [`target`] and [`preview`] at once: what letting go of `held` at `at` does. Not for a tab over
/// its own row, which has to be measured.
pub fn drop_at(d: &Drawn, held: Held, at: (f32, f32)) -> Option<(SectionLayout, Option<Rect>)> {
    let now = solve(&d.layout, &d.open);
    preview(d, held, target(d, &now, held, &[], at)?, &[])
}

/// The same tiles and cards in the same places.
fn unchanged(a: &SectionLayout, b: &SectionLayout) -> bool {
    fn both<T: PartialEq>(a: &Option<TileTree<T>>, b: &Option<TileTree<T>>) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => same(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
    same(&a.col, &b.col)
        && both(&a.tree, &b.tree)
        && a.stacks == b.stacks
        && a.windows.len() == b.windows.len()
        && (a.windows.iter().zip(&b.windows))
            .all(|(a, b)| a.id == b.id && a.cards == b.cards && both(&a.tree, &b.tree))
}

// ---------------------------------------------------------------- where the pointer is

/// The Views window at `at` whose header row or middle that is: its stack.
fn stack_under(now: &Solved, at: (f32, f32)) -> Option<ViewsWindowId> {
    let (id, r) = now.tiles.iter().find_map(|&(t, r)| match t {
        SectionTile::Views(id) if r.contains(at) => Some((id, r)),
        _ => None,
    })?;
    let tab = section::TAB as f32;
    let (x, y) = ((at.0 - r.x) / r.w, (at.1 - r.y - tab) / (r.h - tab));
    let middle = |v: f32| v > RIM && v < 1. - RIM;
    (y < 0. || middle(x) && middle(y)).then_some(id)
}

/// On the chat there are two places only: below it, and first right of its column.
fn beside(hit: (SectionTile, TileSide)) -> Target {
    match hit {
        (SectionTile::Chat, TileSide::Bottom) => Target::Beside(hit.0, TileSide::Bottom),
        (SectionTile::Chat, _) => Target::Beside(hit.0, TileSide::Right),
        (t, side) => Target::Beside(t, side),
    }
}

fn near(r: Rect, at: (f32, f32)) -> bool {
    let wide = Rect {
        x: r.x - NEAR,
        y: r.y - NEAR,
        w: r.w + 2. * NEAR,
        h: r.h + 2. * NEAR,
    };
    wide.contains(at)
}

fn tile_target(d: &Drawn, now: &Solved, t: SectionTile, at: (f32, f32)) -> Option<Target> {
    if let SectionTile::Views(w) = t
        && let Some(on) = stack_under(now, at)
        && on != w
    {
        return Some(Target::Stack(on));
    }
    // Just outside the tiles the nearest one counts for something new, so a chat that is alone in
    // its section has a place beside and under it.
    let new = !section::has(&d.layout, t);
    let near = new && !now.all().any(|(_, r)| r.contains(at)) && near(now.frame, at);
    drop_side(now.all().filter(|(k, _)| *k != t), at, near).map(beside)
}

/// The place of tab `held` in its row with the pointer at `x`: as many tabs before it as have their
/// middle left of the pointer (`tabRow`). `None`: its own.
fn row_index(row: Row, held: ViewsWindowId, x: f32) -> Option<usize> {
    let own = row.iter().position(|(id, _)| *id == held)?;
    let left = |(id, t): &&(ViewsWindowId, TabAt)| *id != held && t.rect.x + t.rect.w / 2. < x;
    let to = row.iter().filter(left).count();
    (to != own).then_some(to)
}

/// The box of tab `held` as tab `to` of its row: its own size, after the tabs before it.
fn row_box(row: Row, held: ViewsWindowId, to: usize) -> Option<Rect> {
    let own = row.iter().find(|(id, _)| *id == held)?.1.rect;
    let before = row.iter().filter(|(id, _)| *id != held).take(to);
    let x = row.first()?.1.rect.x + before.map(|(_, t)| t.rect.w + t.room).sum::<f32>();
    Some(Rect { x, ..own })
}

fn tab_target(
    d: &Drawn,
    now: &Solved,
    w: ViewsWindowId,
    tabs: Row,
    at: (f32, f32),
) -> Option<Target> {
    let top = windows::top(&d.layout, &d.open, w);
    let own = now.tile(SectionTile::Views(top))?;
    let row = Rect {
        y: own.y - 10.,
        h: section::TAB as f32 + 18.,
        ..own
    };
    if row.contains(at) {
        return row_index(tabs, w, at.0).map(Target::Row);
    }
    if let Some(on) = stack_under(now, at) {
        return (on != top).then_some(Target::Stack(on));
    }
    drop_side(now.all(), at, false).map(beside)
}

/// The hidden tab of section `d` at `at`: `places` says where the tabs stand. Not one scrolled out
/// of its row, which ends before the window's buttons.
pub fn hidden_tab(
    d: &Drawn,
    now: &Solved,
    places: impl Iterator<Item = (ViewsWindowId, Rect)>,
    at: (f32, f32),
) -> Option<ViewsWindowId> {
    let in_row = |id| {
        let tile = now.tile(SectionTile::Views(windows::top(&d.layout, &d.open, id)));
        tile.is_some_and(|t| t.x <= at.0 && at.0 < t.x + t.w - VIEWS_WIN_TAB_KEEP)
    };
    (places.filter(|(_, r)| r.contains(at)).map(|(id, _)| id))
        .find(|&id| !windows::shown(&d.layout, &d.open, id) && in_row(id))
}

/// Section `s`, whose stack of window `id` shows that window again.
pub fn tab_back(s: &SectionLayout, id: ViewsWindowId, home: &Home, open: &Open) -> SectionLayout {
    let mut s = s.clone();
    windows::show(&mut s, id);
    section::settle(&s, home, open)
}

/// `layout` after card `v` of window `from` was let go in it: a tab opened on the way in the stack
/// it left goes back, unless the card landed in the window that shows there now (`end`).
pub fn left_stack(
    layout: SectionLayout,
    from: ViewsWindowId,
    v: ViewId,
    home: &Home,
    open: &Open,
) -> SectionLayout {
    let stays = windows::of_card(&layout, v).is_some_and(|w| {
        let row = (layout.stacks.iter()).find(|k| k.tabs.contains(&from));
        row.is_some_and(|k| k.shown == w.id)
    });
    match stays {
        true => layout,
        false => tab_back(&layout, from, home, open),
    }
}

/// The symbols of section `d`'s minimised windows, over its top edge.
pub fn symbol_rects(d: &Drawn) -> impl Iterator<Item = (ViewsWindowId, Rect)> {
    let (all, frame) = (windows::minimised(&d.layout, &d.open), d.frame());
    let n = all.len();
    (all.into_iter().enumerate()).map(move |(i, (id, _))| (id, windows::symbol_rect(frame, i, n)))
}

/// Canvas point `at` is over section `d`: in its box, or on a symbol above it.
pub fn over(d: &Drawn, at: (f32, f32)) -> bool {
    d.frame().contains(at) || symbol_rects(d).any(|(_, r)| r.contains(at))
}

fn symbol(d: &Drawn, id: ViewsWindowId) -> Option<Rect> {
    symbol_rects(d).find(|(w, _)| *w == id).map(|(_, r)| r)
}

fn card_target(d: &Drawn, now: &Solved, v: ViewId, at: (f32, f32)) -> Option<Target> {
    // A symbol first: it stands over the section's edge. A loose card may also go into the window
    // it was in.
    let tiled = d.open.views.contains(&v);
    let own = |id| tiled && windows::find(&d.layout, id).is_some_and(|w| w.cards.contains(&v));
    if let Some((id, _)) = symbol_rects(d).find(|(id, r)| r.contains(at) && !own(*id)) {
        return Some(Target::Symbol(id));
    }
    let over = now
        .cards
        .iter()
        .find(|(id, _)| (now.tile(SectionTile::Views(*id))).is_some_and(|r| r.contains(at)));
    let Some((id, cards)) = over else {
        // Beside a section with no Views window a new card opens one.
        let here = now.frame.contains(at) || v == NEW_CARD && near(now.frame, at);
        return (now.cards.is_empty() && here).then_some(Target::NewWindow);
    };
    let own = cards.rect(v).is_some();
    let others = || cards.cards.iter().copied().filter(|(k, _)| *k != v);
    if others().next().is_none() {
        return (!own).then_some(Target::Window(*id));
    }
    let (k, side) = drop_side(others(), at, !own)?;
    debug_assert!(d.open.views.contains(&k));
    Some(Target::CardBeside(*id, k, side))
}

// ---------------------------------------------------------------- putting it there

/// A tile that is not open yet will be.
fn join_open(open: &mut Open, t: SectionTile) {
    match t {
        SectionTile::Branch(n) if !open.branches.contains(&n) => open.branches.push(n),
        SectionTile::Agents(_) | SectionTile::Shells(_) if !open.agents.contains(&t) => {
            open.agents.push(t);
        }
        _ => {}
    }
}

/// Tile `t` out of the trees, without a memory of its place.
fn take_tile(s: &mut SectionLayout, t: SectionTile) {
    if t == SectionTile::Chat {
        return;
    }
    let col = split_tree::remove(s.col.clone(), t).0;
    s.col = col.unwrap_or(TileTree::Leaf(SectionTile::Chat));
    s.tree = (s.tree.take()).and_then(|n| split_tree::remove(n, t).0);
}

/// Tile `t` to `side` of tile `on`, half its room, with its own width (`tPlace`); a new one has
/// the chat's.
fn place(s: &mut SectionLayout, t: SectionTile, on: SectionTile, side: TileSide) -> Option<()> {
    if t == SectionTile::Chat || t == on {
        return None;
    }
    take_tile(s, t);
    if !section::has(s, on) {
        return None;
    }
    s.away.retain(|a| a.tile != t);
    if s.widths.iter().all(|w| w.tile != t) {
        let w = chat_own(s);
        section::set_own(s, t, w);
    }
    if on == SectionTile::Chat && side != TileSide::Bottom {
        let new = TileTree::Leaf(t);
        s.tree = Some(match s.tree.take() {
            Some(rest) => split(SplitDir::Row, 0.5, new, rest),
            None => new,
        });
    } else if s.col.leaves().contains(&&on) {
        s.col = insert_at(s.col.clone(), on, t, side);
    } else {
        s.tree = (s.tree.take()).map(|n| insert_at(n, on, t, side));
    }
    Some(())
}

/// Window `w` leaves its stack; the stack's tile shows the next tab, or goes when there is none.
fn leave_stack(s: &mut SectionLayout, open: &Open, w: ViewsWindowId) {
    let t = SectionTile::Views(w);
    if section::has(s, t) {
        match windows::next_tab(s, open, w) {
            Some(next) => windows::hand_over(s, w, next),
            None => take_tile(s, t),
        }
    }
    windows::unstack(s, open, w);
}

/// Windows `all` become tabs in the place of `on`, which shows `w`.
fn stack_on(
    s: &mut SectionLayout,
    open: &Open,
    all: &[ViewsWindowId],
    on: ViewsWindowId,
    w: ViewsWindowId,
) {
    windows::stack(s, open, all, on);
    windows::show(s, w);
    windows::touch(s, w);
}

/// Card `v` out of the trees and out of every Views window but `keep`.
fn take_card(s: &mut SectionLayout, v: ViewId, keep: Option<ViewsWindowId>) {
    for w in &mut s.windows {
        w.tree = (w.tree.take()).and_then(|n| split_tree::remove(n, v).0);
        w.away.retain(|a| a.tile != v);
        if Some(w.id) != keep {
            w.cards.retain(|c| *c != v);
        }
    }
}

/// Section `d`, arranged as `s`, without card `v`, which went to another section: a window it
/// leaves empty goes too, as after a move inside the section.
pub fn without(d: &Drawn, s: &SectionLayout, v: ViewId) -> SectionLayout {
    let (mut s, mut open) = (s.clone(), d.open.clone());
    let had = s.tree.is_some();
    open.views.retain(|o| *o != v);
    open.resting.retain(|o| *o != v);
    take_card(&mut s, v, None);
    settle_from(s, had, &d.home, &open)
}

/// Card `v` to `target` (`cardPlace`).
fn place_card(s: &mut SectionLayout, open: &Open, v: ViewId, target: Target) -> Option<()> {
    let id = match target {
        Target::CardBeside(id, ..) | Target::Window(id) | Target::Symbol(id) => id,
        Target::NewWindow => windows::make(s),
        Target::Beside(..) | Target::Stack(_) | Target::Row(_) => return None,
    };
    take_card(s, v, Some(id));
    let w = s.windows.iter_mut().find(|w| w.id == id)?;
    match target {
        Target::CardBeside(_, on, side) => {
            let tree = w.tree.take().filter(|n| n.leaves().contains(&&on))?;
            w.tree = Some(insert_at(tree, on, v, side));
        }
        _ if !w.minimised && windows::open_cards(w, open).iter().all(|c| *c == v) => {
            w.tree = Some(TileTree::Leaf(v));
        }
        _ => {}
    }
    if !w.cards.contains(&v) {
        w.cards.push(v);
    }
    if !w.minimised {
        windows::touch(s, id);
        windows::show(s, id);
    }
    Some(())
}

#[cfg(test)]
mod tests;
