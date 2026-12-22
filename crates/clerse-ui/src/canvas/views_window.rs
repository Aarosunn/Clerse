//! A section's Views windows (UX page `vwins`, `W.st`): any number, each a tile with its folder
//! tab above and its Views tiled inside as cards (`viewer::panel`). Several can share one place as
//! a stack, a tab each: only the window it shows is a tile. A window shows while it has an open
//! card or was opened by hand; minimised it leaves the tiles and keeps its cards. One with no card
//! left stays in the list unseen, so an undo finds it again.
//!
//! Pure functions over the stored layout ([`SectionLayout::windows`], [`SectionLayout::stacks`]);
//! no gpui. A change here is drawn by the next `section::settle`.

use clerse_protocol::{
    NodeId, SectionLayout, SectionTile, ViewId, ViewsStack, ViewsWindow, ViewsWindowId,
};

use crate::canvas::landing::{self, Held as Dragged};
use crate::canvas::scene::{Rect, WinId};
use crate::canvas::section::{self, Drawn, Open, Solved};
use crate::canvas::split_tree;
use clerse_theme::tokens::{SYMBOL, SYMBOL_ABOVE, SYMBOL_GAP, SYMBOL_RIGHT};

/// The id a Views window goes by where a window id is wanted (its rename field): the chat's root
/// node and the window's own id with this bit (Views use bit 60, pinned files bit 61).
const WINDOW_TAG: u64 = 1 << 59;
const WINDOW_BITS: u32 = 16;

pub fn window_id(chat: NodeId, window: ViewsWindowId) -> WinId {
    WINDOW_TAG | (chat as u64) << WINDOW_BITS | window as u64
}

/// A Views window's name when the owner gave it none.
pub const DEFAULT_NAME: &str = "Views";

/// Windows without a View that a section remembers; the ones used longest ago are forgotten.
const UNSEEN_KEPT: usize = 16;

// ---------------------------------------------------------------- what a window is

pub fn find(s: &SectionLayout, id: ViewsWindowId) -> Option<&ViewsWindow> {
    s.windows.iter().find(|w| w.id == id)
}

fn find_mut(s: &mut SectionLayout, id: ViewsWindowId) -> Option<&mut ViewsWindow> {
    s.windows.iter_mut().find(|w| w.id == id)
}

/// "Views", "Views 2", or the name the owner gave it (`winName`).
pub fn name(w: &ViewsWindow) -> String {
    match (w.name.as_str(), w.number) {
        ("", n) if n > 1 => format!("{DEFAULT_NAME} {n}"),
        ("", _) => DEFAULT_NAME.into(),
        (name, _) => name.into(),
    }
}

/// Its open cards, oldest first.
pub fn open_cards(w: &ViewsWindow, open: &Open) -> Vec<ViewId> {
    (open.views.iter())
        .filter(|v| w.cards.contains(v))
        .copied()
        .collect()
}

/// How many cards it has, the minimised and hidden ones too.
pub fn card_count(w: &ViewsWindow, open: &Open) -> usize {
    let all = open.views.iter().chain(&open.resting);
    all.filter(|v| w.cards.contains(v)).count()
}

/// It has a card or was opened by hand (`winLive`).
pub fn live(w: &ViewsWindow, open: &Open) -> bool {
    w.empty || card_count(w, open) > 0
}

/// It can be seen: not minimised, with something to show (`winOpen`).
fn is_open(w: &ViewsWindow, open: &Open) -> bool {
    !w.minimised && (w.empty || open.views.iter().any(|v| w.cards.contains(v)))
}

fn id_open(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> bool {
    find(s, id).is_some_and(|w| is_open(w, open))
}

fn stack_of(s: &SectionLayout, id: ViewsWindowId) -> Option<&ViewsStack> {
    s.stacks.iter().find(|k| k.tabs.contains(&id))
}

/// The windows in the place of `id` that have a tab there now, in the order of the row
/// (`stTabs`).
pub fn tabs(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> Vec<ViewsWindowId> {
    let all = stack_of(s, id).map_or(std::slice::from_ref(&id), |k| &k.tabs);
    (all.iter().copied())
        .filter(|&t| id_open(s, open, t))
        .collect()
}

/// The window that shows in the place of `id`: the stack's shown one; is it gone, the next tab,
/// else the one before (`stTop`).
pub fn top(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> ViewsWindowId {
    let Some(k) = stack_of(s, id) else {
        return id;
    };
    let at = k.tabs.iter().position(|&t| t == k.shown).unwrap_or(0);
    let ok = |t: &&ViewsWindowId| id_open(s, open, **t);
    (std::iter::once(&k.shown).find(ok))
        .or_else(|| k.tabs[at + 1..].iter().find(ok))
        .or_else(|| k.tabs[..at].iter().rev().find(ok))
        .copied()
        .unwrap_or(k.shown)
}

/// It is a tile now (`winShown`).
pub fn shown(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> bool {
    id_open(s, open, id) && top(s, open, id) == id
}

/// The minimised windows with their number of cards, in order: a symbol each.
pub fn minimised(s: &SectionLayout, open: &Open) -> Vec<(ViewsWindowId, usize)> {
    (s.windows.iter())
        .filter(|w| w.minimised && live(w, open))
        .map(|w| (w.id, card_count(w, open)))
        .collect()
}

/// The window a new View goes to: the living one used last (`useWin`).
pub fn last_used(s: &SectionLayout, open: &Open) -> Option<ViewsWindowId> {
    let living = s.windows.iter().filter(|w| live(w, open));
    living.max_by_key(|w| w.used).map(|w| w.id)
}

// ---------------------------------------------------------------- changing them

/// Window `id` is the one used last.
pub fn touch(s: &mut SectionLayout, id: ViewsWindowId) {
    let most = (s.windows.iter().filter(|w| w.id != id))
        .map(|w| w.used)
        .max();
    if let Some(w) = find_mut(s, id)
        && most.is_some_and(|m| w.used <= m)
    {
        w.used = most.unwrap_or(0) + 1;
    }
}

/// A window with nothing in it, used last.
pub(super) fn make(s: &mut SectionLayout) -> ViewsWindowId {
    let views = |t: &SectionTile| match t {
        SectionTile::Views(w) => Some(*w),
        _ => None,
    };
    // Not an id something still remembers.
    let id = (s.windows.iter().map(|w| w.id))
        .chain(s.stacks.iter().flat_map(|k| k.tabs.iter().copied()))
        .chain(s.away.iter().filter_map(|a| views(&a.tile)))
        .chain(s.tree.iter().flat_map(|t| t.leaves()).filter_map(views))
        .chain(s.col.leaves().into_iter().filter_map(views))
        .fold(0, ViewsWindowId::max)
        + 1;
    s.windows.push(ViewsWindow {
        id,
        ..Default::default()
    });
    touch(s, id);
    id
}

/// Add > View (`C.addView`): one more window, empty; a tab of the open one used last, if there is
/// one.
pub fn add(s: &mut SectionLayout, open: &Open) -> ViewsWindowId {
    let last = (s.windows.iter().filter(|w| is_open(w, open)))
        .max_by_key(|w| w.used)
        .map(|w| w.id);
    let id = make(s);
    if let Some(w) = find_mut(s, id) {
        w.empty = true;
    }
    if let Some(on) = last {
        stack(s, open, &[id], on);
        show(s, id);
    }
    id
}

/// Window `id` leaves the tiles for its symbol, or comes back to its place (`winMin`).
pub fn minimise(s: &mut SectionLayout, id: ViewsWindowId, on: bool) {
    if let Some(w) = find_mut(s, id) {
        w.minimised = on;
    }
    if !on {
        touch(s, id);
        show(s, id);
    }
}

/// Window `id` goes, its cards closed with it (`winClose`): it stays in the list unseen, so an
/// undo or a card that opens again finds it.
pub fn close(s: &mut SectionLayout, id: ViewsWindowId) {
    if let Some(w) = find_mut(s, id) {
        w.empty = false;
        w.minimised = false;
    }
}

/// The window that holds card `view`.
pub fn of_card(s: &SectionLayout, view: ViewId) -> Option<&ViewsWindow> {
    s.windows.iter().find(|w| w.cards.contains(&view))
}

/// The stack of window `id` shows it.
pub fn show(s: &mut SectionLayout, id: ViewsWindowId) {
    if let Some(k) = s.stacks.iter_mut().find(|k| k.tabs.contains(&id)) {
        k.shown = id;
    }
}

/// Windows `ids` become the last tabs in the place of window `on` (`stInto`). They hold no tile
/// and no place of their own any more.
pub(super) fn stack(s: &mut SectionLayout, open: &Open, ids: &[ViewsWindowId], on: ViewsWindowId) {
    for &id in ids {
        if stack_of(s, on).is_some_and(|k| k.tabs.contains(&id)) {
            continue;
        }
        unstack(s, open, id);
        match s.stacks.iter_mut().find(|k| k.tabs.contains(&on)) {
            Some(k) => k.tabs.push(id),
            None => s.stacks.push(ViewsStack {
                tabs: vec![on, id],
                shown: on,
            }),
        }
        s.away.retain(|a| a.tile != SectionTile::Views(id));
    }
}

/// Window `id` leaves its stack (`stOut`); a stack of one is none.
pub(super) fn unstack(s: &mut SectionLayout, open: &Open, id: ViewsWindowId) {
    let next = next_tab(s, open, id);
    let Some(i) = s.stacks.iter().position(|k| k.tabs.contains(&id)) else {
        return;
    };
    let k = &mut s.stacks[i];
    k.tabs.retain(|&t| t != id);
    if k.tabs.len() < 2 {
        s.stacks.remove(i);
    } else if k.shown == id {
        k.shown = next.unwrap_or(k.tabs[0]);
    }
}

/// The tab that shows when window `id` leaves its stack: the next one, else the one before.
pub(super) fn next_tab(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> Option<ViewsWindowId> {
    let row = tabs(s, open, id);
    let i = row.iter().position(|&t| t == id)?;
    (row.get(i + 1))
        .or_else(|| row.get(i.checked_sub(1)?))
        .copied()
}

/// Window `id` becomes tab `to` of the row of its stack, counted without itself (`tabRow`). False:
/// it is there already.
pub fn reorder(s: &mut SectionLayout, open: &Open, id: ViewsWindowId, to: usize) -> bool {
    let row = tabs(s, open, id);
    let rest: Vec<_> = row.iter().copied().filter(|&t| t != id).collect();
    if row.iter().position(|&t| t == id) == Some(to) || rest.is_empty() {
        return false;
    }
    let Some(k) = s.stacks.iter_mut().find(|k| k.tabs.contains(&id)) else {
        return false;
    };
    k.tabs.retain(|&t| t != id);
    let place = |t: ViewsWindowId| k.tabs.iter().position(|&o| o == t);
    let at = match rest.get(to) {
        Some(&before) => place(before),
        None => rest.last().and_then(|&last| place(last)).map(|i| i + 1),
    };
    k.tabs.insert(at.unwrap_or(k.tabs.len()), id);
    true
}

// ---------------------------------------------------------------- settling

/// Every open View has a window, every living window its number, and a stack's tile and the place
/// it left belong to the window it shows now (`winNumbers`, `stSettle`).
pub(super) fn settle(s: &mut SectionLayout, open: &Open) {
    let all: Vec<_> = s.windows.iter().map(|w| w.id).collect();
    for k in &mut s.stacks {
        k.tabs.retain(|t| all.contains(t));
    }
    s.stacks.retain(|k| k.tabs.len() > 1);

    let loose = |s: &SectionLayout, v| s.windows.iter().all(|w| !w.cards.contains(v));
    for (v, resting) in
        (open.views.iter().map(|v| (v, false))).chain(open.resting.iter().map(|v| (v, true)))
    {
        if !loose(s, v) {
            continue;
        }
        let id = last_used(s, open).unwrap_or_else(|| make(s));
        if let Some(w) = find_mut(s, id) {
            w.cards.push(*v);
        }
        if !resting {
            minimise(s, id, false);
        }
    }
    forget_unseen(s, open);
    number(s, open);

    for i in 0..s.stacks.len() {
        let id = top(s, open, s.stacks[i].shown);
        s.stacks[i].shown = id;
        if !id_open(s, open, id) {
            continue;
        }
        let others: Vec<_> = (s.stacks[i].tabs.iter().copied())
            .filter(|&t| t != id)
            .collect();
        for o in others {
            hand_over(s, o, id);
        }
    }
    for i in 0..s.windows.len() {
        let w = &s.windows[i];
        if w.empty && is_open(w, open) && !open_cards(w, open).is_empty() {
            // From here it lives and goes with its cards.
            s.windows[i].empty = false;
        }
    }
}

/// The tile of window `from`, its width and the place it left are window `to`'s now (`stSwap`).
pub(super) fn hand_over(s: &mut SectionLayout, from: ViewsWindowId, to: ViewsWindowId) {
    let (from, to) = (SectionTile::Views(from), SectionTile::Views(to));
    if section::has(s, from) {
        split_tree::rename(&mut s.col, from, to);
        if let Some(t) = &mut s.tree {
            split_tree::rename(t, from, to);
        }
        s.away.retain(|a| a.tile != to);
    } else if s.away.iter().any(|a| a.tile == from) {
        s.away.retain(|a| a.tile != to);
    }
    if s.widths.iter().any(|w| w.tile == from) {
        s.widths.retain(|w| w.tile != to);
    }
    for w in s.widths.iter_mut().filter(|w| w.tile == from) {
        w.tile = to;
    }
    for a in &mut s.away {
        if a.tile == from {
            a.tile = to;
        }
        for t in a.beside.iter_mut().filter(|t| **t == from) {
            *t = to;
        }
    }
}

fn forget_unseen(s: &mut SectionLayout, open: &Open) {
    let mut unseen: Vec<(u64, ViewsWindowId)> = (s.windows.iter())
        .filter(|w| !live(w, open))
        .map(|w| (w.used, w.id))
        .collect();
    unseen.sort_unstable();
    for (_, id) in unseen.iter().rev().skip(UNSEEN_KEPT) {
        unstack(s, open, *id);
        s.windows.retain(|w| w.id != *id);
    }
}

/// Each living window has the lowest free number, kept as long as it lives.
fn number(s: &mut SectionLayout, open: &Open) {
    let mut taken: Vec<u32> = vec![];
    for w in &mut s.windows {
        if !live(w, open) || taken.contains(&w.number) {
            w.number = 0;
        }
        taken.extend((w.number > 0).then_some(w.number));
    }
    for w in &mut s.windows {
        if w.number == 0 && live(w, open) {
            w.number = (1..).find(|n| !taken.contains(n)).unwrap_or(1);
            taken.push(w.number);
        }
    }
}

// ---------------------------------------------------------------- as drawn

/// The Views window with the colour (`C.selW`): its tab is brick, and the selected chat's or
/// branch's is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selected {
    pub chat: NodeId,
    pub id: ViewsWindowId,
    /// The canvas window that was selected then: once another one is, this is over.
    pub over: Option<WinId>,
}

/// A tab of a stack as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: ViewsWindowId,
    /// "Views · 2".
    pub label: String,
    /// It holds cards of the selected window.
    pub own: bool,
}

/// A minimised Views window: a round symbol at its section's top right.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub chat: NodeId,
    pub id: ViewsWindowId,
    pub name: String,
    pub cards: usize,
    /// It holds cards of the selected window.
    pub own: bool,
}

/// Where symbol `i` of `n` stands over a section whose box is `section`.
pub fn symbol_rect(section: Rect, i: usize, n: usize) -> Rect {
    let after = n.saturating_sub(i + 1) as f32 * (SYMBOL + SYMBOL_GAP);
    Rect {
        x: section.x + section.w - SYMBOL_RIGHT - SYMBOL - after,
        y: section.y - SYMBOL_ABOVE - SYMBOL,
        w: SYMBOL,
        h: SYMBOL,
    }
}

/// A Views window as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewsWin {
    /// The chat it belongs to (its root node).
    pub chat: NodeId,
    pub id: ViewsWindowId,
    /// Its box under the tab (canvas px); the tab stands on its top edge.
    pub frame: Rect,
    /// "Views", "Views 2", or the name the owner gave it.
    pub name: String,
    /// The open cards it holds.
    pub cards: Vec<WinId>,
    /// The windows that share its place, itself among them, in the order of the row; none when it
    /// stands alone.
    pub tabs: Vec<Tab>,
    /// It has the colour ([`Selected`]).
    pub sel: bool,
    /// A held card is over it (`.vpanel.vdrop`).
    pub drop: bool,
    /// The window itself is held by its tab (`.vpanel.pdrag`): drawn half see-through.
    pub held: bool,
}

fn label(name: &str, cards: usize) -> String {
    format!("{name} \u{b7} {cards}")
}

impl ViewsWin {
    /// The tab's text: "Views · 2" (`sectChrome`).
    pub fn label(&self) -> String {
        label(&self.name, self.cards.len())
    }

    /// Its place's id, the same whichever tab of the stack shows.
    pub fn place(&self) -> ViewsWindowId {
        (self.tabs.iter().map(|t| t.id).min()).unwrap_or(self.id)
    }

    /// The tab's box: above the frame, its width less the buttons' room.
    pub fn tab(&self) -> Rect {
        let h = section::TAB as f32;
        Rect {
            x: self.frame.x,
            y: self.frame.y - h,
            w: self.frame.w,
            h,
        }
    }
}

/// The Views windows of settled layout `s` with `open` open, drawn as `solved`.
pub fn drawn(s: &SectionLayout, open: &Open, solved: &Solved) -> Vec<ViewsWin> {
    let tab_of = |id| {
        let w = find(s, id)?;
        Some(Tab {
            id,
            label: label(&name(w), open_cards(w, open).len()),
            own: false,
        })
    };
    let tab = section::TAB as f32;
    (solved.cards.iter())
        .filter_map(|(id, cards)| {
            let tile = solved.tile(SectionTile::Views(*id))?;
            Some(ViewsWin {
                chat: s.root,
                id: *id,
                frame: Rect {
                    y: tile.y + tab,
                    h: (tile.h - tab).max(0.),
                    ..tile
                },
                name: name(find(s, *id)?),
                cards: (cards.cards.iter())
                    .map(|c| crate::viewer::view_win(c.0))
                    .collect(),
                tabs: match tabs(s, open, *id) {
                    row if row.len() > 1 => row.into_iter().filter_map(tab_of).collect(),
                    _ => vec![],
                },
                sel: false,
                drop: false,
                held: false,
            })
        })
        .collect()
}

/// The minimised windows of settled layout `s`, in order.
pub fn symbols(s: &SectionLayout, open: &Open) -> Vec<Symbol> {
    (minimised(s, open).into_iter())
        .filter_map(|(id, cards)| {
            Some(Symbol {
                chat: s.root,
                id,
                name: name(find(s, id)?),
                cards,
                own: false,
            })
        })
        .collect()
}

/// A card the pointer holds by its header (UX page `cardDrag`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardGrab {
    pub view: ViewId,
    /// The pointer's offset from the card's top-left (canvas px).
    pub off: (f32, f32),
    /// The card's rect when it was pressed.
    pub from: Rect,
    /// The press was a double-click's second: released in place it fills the Views window.
    pub double: bool,
}

/// What releasing a held card here does.
#[derive(Debug, Clone, PartialEq)]
pub enum CardDrop {
    /// It lands in a Views window of this section, which is `layout` then. `tiled`: it was a card
    /// of the section already; else it was loose.
    Land {
        layout: Box<SectionLayout>,
        tiled: bool,
    },
    /// A tiled card leaves its section: it floats, loose.
    Out,
    /// Nothing changes: a tiled card goes back to its tile, a loose one stays where it is put.
    Stay,
}

/// Card `view` held at canvas point `at` over section `d`: what its release would do, and the box
/// where it would land. The window under it is lit. `loose`: the held card stands free.
pub fn held(
    d: &Drawn,
    wins: &mut [ViewsWin],
    view: ViewId,
    loose: bool,
    at: (f32, f32),
) -> (CardDrop, Option<Rect>) {
    if let Some(w) = (wins.iter_mut()).find(|w| w.frame.contains(at) || w.tab().contains(at)) {
        w.drop = true;
    }
    let card = Dragged::Card(view);
    let landed = landing::target(d, card, at).and_then(|target| landing::preview(d, card, target));
    match landed {
        Some((layout, rect)) => {
            let layout = Box::new(layout);
            let tiled = !loose;
            (CardDrop::Land { layout, tiled }, rect)
        }
        None if !loose && !d.frame().contains(at) => (CardDrop::Out, None),
        None => (CardDrop::Stay, None),
    }
}

#[cfg(test)]
mod tests;
