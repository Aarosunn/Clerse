//! A section's Views windows and their stacks (ADR 0028). One with no card left stays in the list
//! unseen, so an undo finds it again.

use clerse_protocol::{
    Card, CardKind, NodeId, SectionLayout, SectionTile, ViewsStack, ViewsWindow, ViewsWindowId,
};

use crate::canvas::scene::{Rect, WinId};
use crate::canvas::section::{self, Open, Solved};
use crate::canvas::split_tree;
use clerse_theme::tokens::{
    SYMBOL, SYMBOL_ABOVE, SYMBOL_GAP, SYMBOL_RIGHT, TERMINALS_WIN_TAB_KEEP, VIEWS_WIN_TAB_KEEP,
};

const WINDOW_TAG: u64 = 1 << 59;
const WINDOW_BITS: u32 = 16;

pub fn window_id(chat: NodeId, window: ViewsWindowId) -> WinId {
    WINDOW_TAG | (chat as u64) << WINDOW_BITS | window as u64
}

pub const DEFAULT_NAME: &str = "Views";
const TERMINALS: &str = "Terminals";

const UNSEEN_KEPT: usize = 16;

pub fn find(s: &SectionLayout, id: ViewsWindowId) -> Option<&ViewsWindow> {
    s.windows.iter().find(|w| w.id == id)
}

fn find_mut(s: &mut SectionLayout, id: ViewsWindowId) -> Option<&mut ViewsWindow> {
    s.windows.iter_mut().find(|w| w.id == id)
}

pub fn kind(w: &ViewsWindow) -> CardKind {
    w.kind().unwrap_or(CardKind::View)
}

/// A View belongs to its chat; a shell to none.
pub fn may_cross(of: CardKind) -> bool {
    of == CardKind::Terminal
}

pub fn tab_keep(of: CardKind) -> f32 {
    match of {
        CardKind::View => VIEWS_WIN_TAB_KEEP,
        CardKind::Terminal => TERMINALS_WIN_TAB_KEEP,
    }
}

pub fn name(w: &ViewsWindow) -> String {
    let numbered = match kind(w) {
        CardKind::View => DEFAULT_NAME,
        CardKind::Terminal => TERMINALS,
    };
    match (w.name.as_str(), w.number) {
        ("", n) if n > 1 => format!("{numbered} {n}"),
        ("", _) => numbered.into(),
        (name, _) => name.into(),
    }
}

pub fn open_cards(w: &ViewsWindow, open: &Open) -> Vec<Card> {
    (open.views.iter())
        .filter(|v| w.cards.contains(v))
        .copied()
        .collect()
}

pub fn card_count(w: &ViewsWindow, open: &Open) -> usize {
    let all = open.views.iter().chain(&open.resting);
    all.filter(|v| w.cards.contains(v)).count()
}

pub fn live(w: &ViewsWindow, open: &Open) -> bool {
    w.empty || card_count(w, open) > 0
}

fn is_open(w: &ViewsWindow, open: &Open) -> bool {
    !w.minimised && (w.empty || open.views.iter().any(|v| w.cards.contains(v)))
}

fn id_open(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> bool {
    find(s, id).is_some_and(|w| is_open(w, open))
}

fn stack_of(s: &SectionLayout, id: ViewsWindowId) -> Option<&ViewsStack> {
    s.stacks.iter().find(|k| k.tabs.contains(&id))
}

pub fn tabs(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> Vec<ViewsWindowId> {
    let all = stack_of(s, id).map_or(std::slice::from_ref(&id), |k| &k.tabs);
    (all.iter().copied())
        .filter(|&t| id_open(s, open, t))
        .collect()
}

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

pub fn shown(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> bool {
    id_open(s, open, id) && top(s, open, id) == id
}

pub fn minimised(s: &SectionLayout, open: &Open) -> Vec<(ViewsWindowId, usize)> {
    (s.windows.iter())
        .filter(|w| live(w, open) && !is_open(w, open))
        .map(|w| (w.id, card_count(w, open)))
        .collect()
}

pub fn last_used(s: &SectionLayout, open: &Open, of: CardKind) -> Option<ViewsWindowId> {
    let living = (s.windows.iter()).filter(|w| live(w, open) && kind(w) == of);
    living.max_by_key(|w| w.used).map(|w| w.id)
}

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

pub(crate) fn next_id(s: &SectionLayout) -> ViewsWindowId {
    let views = |t: &SectionTile| match t {
        SectionTile::Views(w) => Some(*w),
        _ => None,
    };
    (s.windows.iter().map(|w| w.id))
        .chain(s.stacks.iter().flat_map(|k| k.tabs.iter().copied()))
        .chain(s.away.iter().filter_map(|a| views(&a.tile)))
        .chain(s.tree.iter().flat_map(|t| t.leaves()).filter_map(views))
        .chain(s.col.leaves().into_iter().filter_map(views))
        .fold(0, ViewsWindowId::max)
        + 1
}

pub(super) fn make(s: &mut SectionLayout) -> ViewsWindowId {
    let id = next_id(s);
    s.windows.push(ViewsWindow {
        id,
        ..Default::default()
    });
    touch(s, id);
    id
}

pub fn add(s: &mut SectionLayout, open: &Open) -> ViewsWindowId {
    let last = (s.windows.iter())
        .filter(|w| is_open(w, open) && kind(w) == CardKind::View)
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

pub fn minimise(s: &mut SectionLayout, id: ViewsWindowId, on: bool) {
    if let Some(w) = find_mut(s, id) {
        w.minimised = on;
    }
    if !on {
        touch(s, id);
        show(s, id);
    }
}

pub fn close(s: &mut SectionLayout, id: ViewsWindowId) {
    if let Some(w) = find_mut(s, id) {
        w.empty = false;
        w.minimised = false;
    }
}

pub fn of_card(s: &SectionLayout, card: Card) -> Option<&ViewsWindow> {
    s.windows.iter().find(|w| w.cards.contains(&card))
}

pub fn show(s: &mut SectionLayout, id: ViewsWindowId) {
    if let Some(k) = s.stacks.iter_mut().find(|k| k.tabs.contains(&id)) {
        k.shown = id;
    }
}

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

pub(super) fn next_tab(s: &SectionLayout, open: &Open, id: ViewsWindowId) -> Option<ViewsWindowId> {
    let row = tabs(s, open, id);
    let i = row.iter().position(|&t| t == id)?;
    (row.get(i + 1))
        .or_else(|| row.get(i.checked_sub(1)?))
        .copied()
}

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
        let id = last_used(s, open, v.kind()).unwrap_or_else(|| make(s));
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
            s.windows[i].empty = false;
        }
    }
}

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
    for of in [CardKind::View, CardKind::Terminal] {
        let mut unseen: Vec<(u64, ViewsWindowId)> = (s.windows.iter())
            .filter(|w| !live(w, open) && kind(w) == of)
            .map(|w| (w.used, w.id))
            .collect();
        unseen.sort_unstable();
        for (_, id) in unseen.iter().rev().skip(UNSEEN_KEPT) {
            unstack(s, open, *id);
            s.windows.retain(|w| w.id != *id);
        }
    }
}

fn number(s: &mut SectionLayout, open: &Open) {
    let mut taken: Vec<(CardKind, u32)> = vec![];
    for w in &mut s.windows {
        if !live(w, open) || taken.contains(&(kind(w), w.number)) {
            w.number = 0;
        }
        taken.extend((w.number > 0).then_some((kind(w), w.number)));
    }
    for w in &mut s.windows {
        if w.number == 0 && live(w, open) {
            let of = kind(w);
            w.number = (1..).find(|n| !taken.contains(&(of, *n))).unwrap_or(1);
            taken.push((of, w.number));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: ViewsWindowId,
    pub label: String,
    pub own: bool,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub chat: NodeId,
    pub id: ViewsWindowId,
    pub name: String,
    pub cards: usize,
    pub own: bool,
    pub kind: CardKind,
    pub running: bool,
}

pub fn symbol_rect(section: Rect, i: usize, n: usize) -> Rect {
    let after = n.saturating_sub(i + 1) as f32 * (SYMBOL + SYMBOL_GAP);
    Rect {
        x: section.x + section.w - SYMBOL_RIGHT - SYMBOL - after,
        y: section.y - SYMBOL_ABOVE - SYMBOL,
        w: SYMBOL,
        h: SYMBOL,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewsWin {
    pub chat: NodeId,
    pub id: ViewsWindowId,
    pub kind: CardKind,
    pub frame: Rect,
    pub name: String,
    pub cards: Vec<WinId>,
    pub tabs: Vec<Tab>,
    pub sel: bool,
}

fn label(name: &str, cards: usize) -> String {
    format!("{name} \u{b7} {cards}")
}

impl ViewsWin {
    pub fn at(chat: NodeId, w: &ViewsWindow, cards: Vec<Card>, tile: Rect) -> Self {
        let tab = section::TAB as f32;
        ViewsWin {
            chat,
            id: w.id,
            kind: kind(w),
            frame: Rect {
                y: tile.y + tab,
                h: (tile.h - tab).max(0.),
                ..tile
            },
            name: name(w),
            cards: cards.into_iter().map(crate::viewer::card_win).collect(),
            tabs: vec![],
            sel: false,
        }
    }

    pub fn tile(&self) -> Rect {
        let tab = self.tab();
        Rect {
            h: tab.h + self.frame.h,
            ..tab
        }
    }

    pub fn label(&self) -> String {
        label(&self.name, self.cards.len())
    }

    pub fn place(&self) -> ViewsWindowId {
        (self.tabs.iter().map(|t| t.id).min()).unwrap_or(self.id)
    }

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

pub fn drawn(s: &SectionLayout, open: &Open, solved: &Solved) -> Vec<ViewsWin> {
    let tab_of = |id| {
        let w = find(s, id)?;
        Some(Tab {
            id,
            label: label(&name(w), open_cards(w, open).len()),
            own: false,
            running: false,
        })
    };
    (solved.cards.iter())
        .filter_map(|(id, cards)| {
            let tile = solved.tile(SectionTile::Views(*id))?;
            let cards = cards.cards.iter().map(|c| c.0).collect();
            let mut win = ViewsWin::at(s.root, find(s, *id)?, cards, tile);
            let row = tabs(s, open, *id);
            if row.len() > 1 {
                win.tabs = row.into_iter().filter_map(tab_of).collect();
            }
            Some(win)
        })
        .collect()
}

pub fn symbols(s: &SectionLayout, open: &Open) -> Vec<Symbol> {
    (minimised(s, open).into_iter())
        .filter_map(|(id, cards)| {
            let w = find(s, id)?;
            Some(Symbol {
                chat: s.root,
                id,
                name: name(w),
                cards,
                own: false,
                kind: kind(w),
                running: false,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
