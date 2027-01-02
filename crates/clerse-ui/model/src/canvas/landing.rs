//! Where a held tile, tab or card goes in a section. The box shown while dragging and the drop are
//! the same [`preview`], so they cannot differ.

use clerse_protocol::{
    Card, CardKind, SectionLayout, SectionTile, SplitDir, TileSide, TileTree, ViewsStack,
    ViewsWindow, ViewsWindowId,
};

use crate::canvas::scene::Rect;
use crate::canvas::section::{self, Drawn, Home, Open, Solved, chat_own, settle_from, solve};
use crate::canvas::split_tree::{self, drop_side, insert_at, same, split};
use crate::canvas::views_window as windows;

const NEAR: f32 = 160.;
const RIM: f32 = 0.2;

pub const NEW_CARD: Card = Card::View(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    Tile(SectionTile),
    Tab(ViewsWindowId),
    Card(Card),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Beside(SectionTile, TileSide),
    Stack(ViewsWindowId),
    CardBeside(ViewsWindowId, Card, TileSide),
    Window(ViewsWindowId),
    NewWindow,
    Symbol(ViewsWindowId),
    Row(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabAt {
    pub rect: Rect,
    pub room: f32,
}

pub type Row<'a> = &'a [(ViewsWindowId, TabAt)];

pub fn target(d: &Drawn, now: &Solved, held: Held, row: Row, at: (f32, f32)) -> Option<Target> {
    match held {
        Held::Tile(t) => tile_target(d, now, t, at),
        Held::Tab(w) => tab_target(d, now, w, row, at),
        Held::Card(v) => card_target(d, now, v, at),
    }
}

pub fn fits(s: &SectionLayout, held: Held, on: ViewsWindowId) -> bool {
    let kind = |w| windows::find(s, w).map(windows::kind);
    match held {
        Held::Card(c) => kind(on) == Some(c.kind()),
        Held::Tab(w) | Held::Tile(SectionTile::Views(w)) => kind(on) == kind(w),
        Held::Tile(_) => false,
    }
}

pub fn preview(
    d: &Drawn,
    held: Held,
    target: Target,
    row: Row,
) -> Option<(SectionLayout, Option<Rect>)> {
    let into = match target {
        Target::Stack(w) | Target::CardBeside(w, ..) | Target::Window(w) | Target::Symbol(w) => {
            Some(w)
        }
        Target::Beside(..) | Target::NewWindow | Target::Row(_) => None,
    };
    if into.is_some_and(|w| !fits(&d.layout, held, w)) {
        return None;
    }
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
            let k = match next {
                Some(next) if k == t => SectionTile::Views(next),
                _ => k,
            };
            section::set_own(&mut s, t, d.home.views_w);
            place(&mut s, t, k, side)?;
        }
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
    let joins = matches!(held, Held::Card(v) if !d.open.views.contains(&v));
    if !joins && unchanged(&d.layout, &s) {
        return None;
    }
    let now = solve(&s);
    let rect = match (held, target) {
        (_, Target::Symbol(id)) => symbol(d, id),
        (Held::Tile(t), _) => now.tile(t),
        (Held::Tab(w), _) => now.tile(SectionTile::Views(w)),
        (Held::Card(v), _) => now.card(v),
    };
    Some((s, rect))
}

pub fn drop_at(d: &Drawn, held: Held, at: (f32, f32)) -> Option<(SectionLayout, Option<Rect>)> {
    let now = solve(&d.layout);
    preview(d, held, target(d, &now, held, &[], at)?, &[])
}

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
        return fits(&d.layout, Held::Tile(t), on).then_some(Target::Stack(on));
    }
    let new = !section::has(&d.layout, t);
    let near = new && !now.all().any(|(_, r)| r.contains(at)) && near(now.frame, at);
    drop_side(now.all().filter(|(k, _)| *k != t), at, near).map(beside)
}

fn row_index(row: Row, held: ViewsWindowId, x: f32) -> Option<usize> {
    let own = row.iter().position(|(id, _)| *id == held)?;
    let left = |(id, t): &&(ViewsWindowId, TabAt)| *id != held && t.rect.x + t.rect.w / 2. < x;
    let to = row.iter().filter(left).count();
    (to != own).then_some(to)
}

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
        let may = on != top && fits(&d.layout, Held::Tab(w), on);
        return may.then_some(Target::Stack(on));
    }
    drop_side(now.all(), at, false).map(beside)
}

pub fn hidden_tab(
    d: &Drawn,
    now: &Solved,
    places: impl Iterator<Item = (ViewsWindowId, Rect)>,
    at: (f32, f32),
) -> Option<ViewsWindowId> {
    let in_row = |id| {
        let tile = now.tile(SectionTile::Views(windows::top(&d.layout, &d.open, id)));
        let kind = windows::find(&d.layout, id).map_or(CardKind::View, windows::kind);
        tile.is_some_and(|t| t.x <= at.0 && at.0 < t.x + t.w - windows::tab_keep(kind))
    };
    (places.filter(|(_, r)| r.contains(at)).map(|(id, _)| id))
        .find(|&id| !windows::shown(&d.layout, &d.open, id) && in_row(id))
}

pub fn tab_back(s: &SectionLayout, id: ViewsWindowId, home: &Home, open: &Open) -> SectionLayout {
    let mut s = s.clone();
    windows::show(&mut s, id);
    section::settle(&s, home, open)
}

pub fn left_stack(
    layout: SectionLayout,
    from: ViewsWindowId,
    v: Card,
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

pub fn symbol_rects(d: &Drawn) -> impl Iterator<Item = (ViewsWindowId, Rect)> {
    let (all, frame) = (windows::minimised(&d.layout, &d.open), d.frame());
    let n = all.len();
    (all.into_iter().enumerate()).map(move |(i, (id, _))| (id, windows::symbol_rect(frame, i, n)))
}

pub fn over(d: &Drawn, at: (f32, f32)) -> bool {
    d.frame().contains(at) || symbol_rects(d).any(|(_, r)| r.contains(at))
}

fn symbol(d: &Drawn, id: ViewsWindowId) -> Option<Rect> {
    symbol_rects(d).find(|(w, _)| *w == id).map(|(_, r)| r)
}

fn card_target(d: &Drawn, now: &Solved, v: Card, at: (f32, f32)) -> Option<Target> {
    let tiled = d.open.views.contains(&v);
    let own = |id| tiled && windows::find(&d.layout, id).is_some_and(|w| w.cards.contains(&v));
    let may = |id| fits(&d.layout, Held::Card(v), id);
    if let Some((id, _)) = symbol_rects(d).find(|(id, r)| r.contains(at) && !own(*id)) {
        return may(id).then_some(Target::Symbol(id));
    }
    let over = now
        .cards
        .iter()
        .find(|(id, _)| (now.tile(SectionTile::Views(*id))).is_some_and(|r| r.contains(at)));
    let Some((id, cards)) = over else {
        let here = now.frame.contains(at) || v == NEW_CARD && near(now.frame, at);
        let none_of_its_kind = !now.cards.iter().any(|(id, _)| may(*id));
        return (none_of_its_kind && here).then_some(Target::NewWindow);
    };
    if !may(*id) {
        return None;
    }
    let own = cards.rect(v).is_some();
    let others = || cards.cards.iter().copied().filter(|(k, _)| *k != v);
    if others().next().is_none() {
        return (!own).then_some(Target::Window(*id));
    }
    let (k, side) = drop_side(others(), at, !own)?;
    debug_assert!(d.open.views.contains(&k));
    Some(Target::CardBeside(*id, k, side))
}

fn join_open(open: &mut Open, t: SectionTile) {
    match t {
        SectionTile::Branch(n) if !open.branches.contains(&n) => open.branches.push(n),
        SectionTile::Agents(_) | SectionTile::Shells(_) if !open.agents.contains(&t) => {
            open.agents.push(t);
        }
        _ => {}
    }
}

fn take_tile(s: &mut SectionLayout, t: SectionTile) {
    if t == SectionTile::Chat {
        return;
    }
    let col = split_tree::remove(s.col.clone(), t).0;
    s.col = col.unwrap_or(TileTree::Leaf(SectionTile::Chat));
    s.tree = (s.tree.take()).and_then(|n| split_tree::remove(n, t).0);
}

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

fn take_card(s: &mut SectionLayout, v: Card, keep: Option<ViewsWindowId>) {
    for w in &mut s.windows {
        w.tree = (w.tree.take()).and_then(|n| split_tree::remove(n, v).0);
        w.away.retain(|a| a.tile != v);
        if Some(w.id) != keep {
            w.cards.retain(|c| *c != v);
        }
    }
}

pub fn without(d: &Drawn, s: &SectionLayout, v: Card) -> SectionLayout {
    let (mut s, mut open) = (s.clone(), d.open.clone());
    let had = s.tree.is_some();
    open.views.retain(|o| *o != v);
    open.resting.retain(|o| *o != v);
    take_card(&mut s, v, None);
    settle_from(s, had, &d.home, &open)
}

pub fn windows_that_cross(from: &Drawn, held: Held) -> Vec<ViewsWindowId> {
    let (shown, all) = match held {
        Held::Tile(SectionTile::Views(w)) => (w, windows::tabs(&from.layout, &from.open, w)),
        Held::Tab(w) => (w, vec![w]),
        Held::Tile(_) | Held::Card(_) => return vec![],
    };
    let kind = windows::find(&from.layout, shown).map(windows::kind);
    match kind.is_some_and(windows::may_cross) {
        true => all,
        false => vec![],
    }
}

/// The section `into` as it would know the held windows of `from`: under new ids, in no place yet.
pub fn guest(from: &Drawn, held: Held, into: &Drawn) -> Option<(Drawn, Held)> {
    let (Held::Tile(SectionTile::Views(held_id)) | Held::Tab(held_id)) = held else {
        return None;
    };
    let mut d = into.clone();
    let ids: Vec<_> = (windows::next_id(&d.layout)..)
        .zip(windows_that_cross(from, held))
        .collect();
    for &(id, was) in &ids {
        let w = windows::find(&from.layout, was)?;
        d.open.views.extend(windows::open_cards(w, &from.open));
        d.layout.windows.push(ViewsWindow {
            id,
            number: 0,
            used: 0,
            ..w.clone()
        });
    }
    let shown = ids.iter().find(|(_, was)| *was == held_id)?.0;
    windows::touch(&mut d.layout, shown);
    if ids.len() > 1 {
        let tabs = ids.iter().map(|(id, _)| *id).collect();
        d.layout.stacks.push(ViewsStack { tabs, shown });
    }
    let tile = SectionTile::Views(shown);
    let width = match held {
        Held::Tile(t) => section::own(&from.layout.widths, t),
        Held::Tab(_) | Held::Card(_) => d.home.views_w,
    };
    section::set_own(&mut d.layout, tile, width);
    Some((d, Held::Tile(tile)))
}

pub fn without_windows(d: &Drawn, held: Held) -> SectionLayout {
    let (mut s, mut open) = (d.layout.clone(), d.open.clone());
    let had = s.tree.is_some();
    for id in windows_that_cross(d, held) {
        leave_stack(&mut s, &open, id);
        let cards = windows::find(&s, id).map_or(vec![], |w| w.cards.clone());
        open.views.retain(|c| !cards.contains(c));
        s.windows.retain(|w| w.id != id);
    }
    settle_from(s, had, &d.home, &open)
}

fn place_card(s: &mut SectionLayout, open: &Open, v: Card, target: Target) -> Option<()> {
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
