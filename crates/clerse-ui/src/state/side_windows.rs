//! The windows beside a chat or a branch that hold a tab for each of its agents, or of its
//! background shells: which are open, their tabs, and which one shows.
//!
//! It lives in the UI only (after a restart all are closed) and knows ids alone: what an agent is
//! called and how it stands comes from the model, where the window stands from the section's
//! layout. Opening and switching tabs are no undo steps; what takes a tab or the window away
//! gives a [`Step`], which [`SideWindows::undo`] and [`SideWindows::redo`] apply onto the tabs as
//! they are then.

use clerse_protocol::{NodeId, SectionTile};
use std::collections::HashMap;

/// An agent's or a shell's record id.
pub type SideId = i64;

/// What a window holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SideKind {
    Agents,
    Shells,
}

impl SideKind {
    fn word(self) -> &'static str {
        match self {
            SideKind::Agents => "agents",
            SideKind::Shells => "shells",
        }
    }
}

/// Names a window: each chat and branch has at most one of a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SideKey {
    pub kind: SideKind,
    /// The node its chat or branch starts at.
    pub owner: NodeId,
}

impl SideKey {
    /// Its tile in the section.
    pub fn tile(self) -> SectionTile {
        match self.kind {
            SideKind::Agents => SectionTile::Agents(self.owner),
            SideKind::Shells => SectionTile::Shells(self.owner),
        }
    }
}

/// The tabs of an open window: never empty, and `shown` is one of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SideTabs {
    pub tabs: Vec<SideId>,
    pub shown: SideId,
}

impl SideTabs {
    /// The tabs that `listed` has; the shown one's place is taken as in [`SideTabs::without`].
    /// `None`: it has none of them.
    pub fn only(&self, listed: impl Fn(SideId) -> bool) -> Option<Self> {
        let tabs: Vec<SideId> = self.tabs.iter().copied().filter(|&t| listed(t)).collect();
        let before = self.tabs.iter().take_while(|&&t| t != self.shown);
        let at = before.filter(|&&t| listed(t)).count();
        let next = *tabs.get(at).or(tabs.last())?;
        let shown = if listed(self.shown) { self.shown } else { next };
        Some(Self { tabs, shown })
    }

    /// `tab` goes. The shown one's place is taken by the tab that moves into it, else by the last.
    /// `None`: it was the only one.
    fn without(mut self, tab: SideId) -> Option<Self> {
        let at = self.tabs.iter().position(|&t| t == tab)?;
        self.tabs.remove(at);
        let next = *self.tabs.get(at).or(self.tabs.last())?;
        if self.shown == tab {
            self.shown = next;
        }
        Some(self)
    }
}

/// What opening a tab did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// The window came with it.
    Window,
    /// The window was open and now shows it.
    Tab,
    /// It was shown already.
    Already,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Change {
    CloseTab(SideId),
    MinimiseTab(SideId),
    Close,
    Fold,
}

/// One undo step: a tab or a whole window that went, and the tabs from before.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Step {
    pub key: SideKey,
    change: Change,
    before: SideTabs,
}

impl Step {
    /// The tab that went; `None`: the whole window did, so its tile left the section too.
    pub fn tab(&self) -> Option<SideId> {
        match self.change {
            Change::CloseTab(t) | Change::MinimiseTab(t) => Some(t),
            Change::Close | Change::Fold => None,
        }
    }

    /// The dash did it, not an x.
    pub fn minimises(&self) -> bool {
        matches!(self.change, Change::MinimiseTab(_) | Change::Fold)
    }

    /// The window was minimised: it comes back where it stood. A closed one opens at its default
    /// place.
    pub fn folds(&self) -> bool {
        self.change == Change::Fold
    }

    /// The step's name; `tab_name` is that of [`Step::tab`].
    pub fn label(&self, tab_name: &str) -> String {
        let kind = self.key.kind.word();
        match self.change {
            Change::CloseTab(_) => format!("close {tab_name}'s tab"),
            Change::MinimiseTab(_) => format!("minimise {tab_name}'s tab"),
            Change::Close => format!("close the {kind} window"),
            Change::Fold => format!("minimise the {kind} window"),
        }
    }
}

/// Every agents and shells window of the workspace.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SideWindows {
    open: HashMap<SideKey, SideTabs>,
    /// The tabs of minimised windows, which they have again when they open.
    folded: HashMap<SideKey, SideTabs>,
}

impl SideWindows {
    /// The windows of chats and branches that are gone are forgotten.
    pub fn retain_owners(&mut self, live: impl Fn(NodeId) -> bool) {
        self.open.retain(|k, _| live(k.owner));
        self.folded.retain(|k, _| live(k.owner));
    }

    /// Forget the tabs of window `key`, open or minimised, that `listed` does not have: their agents
    /// are gone, or belong to a reply that is not shown. Nothing draws them, so what is done to
    /// the window next must not count them.
    pub fn prune(&mut self, key: SideKey, listed: impl Fn(SideId) -> bool) {
        for of in [&mut self.open, &mut self.folded] {
            if let Some(w) = of.remove(&key).and_then(|w| w.only(&listed)) {
                of.insert(key, w);
            }
        }
    }

    /// The tabs of window `key`, while it is open.
    pub fn get(&self, key: SideKey) -> Option<&SideTabs> {
        self.open.get(&key)
    }

    /// Every open window, in no order.
    pub fn iter(&self) -> impl Iterator<Item = (SideKey, &SideTabs)> {
        self.open.iter().map(|(k, w)| (*k, w))
    }

    /// `tab` has a tab in the open window `key`.
    pub fn has(&self, key: SideKey, tab: SideId) -> bool {
        self.get(key).is_some_and(|w| w.tabs.contains(&tab))
    }

    /// Show `tab` in window `key`: at the end of the row when it has no tab yet.
    pub fn open(&mut self, key: SideKey, tab: SideId) -> Opened {
        let was = self.open.get(&key).map(|w| w.shown);
        let old = self.folded.remove(&key);
        let w = self.open.entry(key).or_insert_with(|| {
            old.unwrap_or(SideTabs {
                tabs: vec![],
                shown: tab,
            })
        });
        if !w.tabs.contains(&tab) {
            w.tabs.push(tab);
        }
        w.shown = tab;
        match was {
            None => Opened::Window,
            Some(t) if t == tab => Opened::Already,
            Some(_) => Opened::Tab,
        }
    }

    /// Give each of `all` (the sorted list) a tab in window `key`. The shown one stays; a window
    /// that was not open shows the first of the list.
    pub fn open_all(&mut self, key: SideKey, all: &[SideId]) {
        let Some(&first) = all.first() else { return };
        let shown = self.get(key).map_or(first, |w| w.shown);
        for &t in all.iter().chain([&shown]) {
            self.open(key, t);
        }
    }

    /// The x of `tab`; that of the last tab closes the window.
    pub fn close_tab(&mut self, key: SideKey, tab: SideId) -> Option<Step> {
        self.act(key, Change::CloseTab(tab))
    }

    /// The dash: the shown tab goes, or, when it is the only one, the window folds.
    pub fn minimise(&mut self, key: SideKey) -> Option<Step> {
        let shown = self.get(key)?.shown;
        self.act(key, Change::MinimiseTab(shown))
    }

    /// The x in the head: the window closes with all its tabs.
    pub fn close(&mut self, key: SideKey) -> Option<Step> {
        self.act(key, Change::Close)
    }

    /// Take `s` back: the tabs from before it, beside those opened since. `alive` says which
    /// agents or shells still exist. False when none does: nothing changed.
    pub fn undo(&mut self, s: &Step, alive: impl Fn(SideId) -> bool) -> bool {
        let mut tabs = s.before.tabs.clone();
        tabs.retain(|&t| alive(t));
        let Some(&first) = tabs.first() else {
            return false;
        };
        let shown = match s.before.shown {
            t if tabs.contains(&t) => t,
            _ => first,
        };
        if let Some(now) = self.open.get(&s.key).or(self.folded.get(&s.key)) {
            let since = now.tabs.iter().filter(|t| !s.before.tabs.contains(t));
            tabs.extend(since);
        }
        self.folded.remove(&s.key);
        self.open.insert(s.key, SideTabs { tabs, shown });
        true
    }

    /// Do `s` again, on the tabs as they are now. The step it was this time, which the next undo
    /// takes back; `None` when there is nothing it could take away.
    pub fn redo(&mut self, s: &Step) -> Option<Step> {
        self.act(s.key, s.change)
    }

    fn act(&mut self, key: SideKey, change: Change) -> Option<Step> {
        let before = self.get(key)?.clone();
        // The only tab takes the window with it.
        let change = match change {
            Change::CloseTab(t) if before.tabs == [t] => Change::Close,
            Change::MinimiseTab(t) if before.tabs == [t] => Change::Fold,
            c => c,
        };
        let left = match change {
            Change::CloseTab(t) | Change::MinimiseTab(t) if !before.tabs.contains(&t) => {
                return None;
            }
            Change::CloseTab(t) | Change::MinimiseTab(t) => before.clone().without(t),
            Change::Close | Change::Fold => None,
        };
        match left {
            Some(w) => {
                self.open.insert(key, w);
            }
            None => {
                self.open.remove(&key);
            }
        }
        if change == Change::Fold {
            self.folded.insert(key, before.clone());
        }
        Some(Step {
            key,
            change,
            before,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: SideKey = SideKey {
        kind: SideKind::Agents,
        owner: 1,
    };

    /// Window [`KEY`] with `tabs`, `shown` showing.
    fn with(tabs: &[SideId], shown: SideId) -> SideWindows {
        let mut s = SideWindows::default();
        for &t in tabs.iter().chain([&shown]) {
            s.open(KEY, t);
        }
        s
    }

    fn now(s: &SideWindows) -> Option<(&[SideId], SideId)> {
        s.get(KEY).map(|w| (&w.tabs[..], w.shown))
    }

    #[test]
    fn opening_twice_adds_one_tab() {
        let mut s = SideWindows::default();
        assert_eq!(s.open(KEY, 5), Opened::Window);
        assert_eq!(s.open(KEY, 6), Opened::Tab);
        assert_eq!(s.open(KEY, 6), Opened::Already);
        assert_eq!(s.open(KEY, 5), Opened::Tab, "it has a tab: it shows");
        assert_eq!(now(&s), Some((&[5, 6][..], 5)));
    }

    #[test]
    fn a_chat_and_its_branch_and_the_two_kinds_have_their_own_windows() {
        let mut s = with(&[5], 5);
        let branch = SideKey { owner: 2, ..KEY };
        let shells = SideKey {
            kind: SideKind::Shells,
            ..KEY
        };
        assert_eq!(s.open(branch, 7), Opened::Window);
        assert_eq!(s.open(shells, 5), Opened::Window);
        s.close(KEY);
        assert!(now(&s).is_none() && s.has(branch, 7) && s.has(shells, 5));
    }

    #[test]
    fn open_all_keeps_the_shown_tab_else_shows_the_first() {
        let mut s = with(&[7], 7);
        s.open_all(KEY, &[5, 6, 7]);
        assert_eq!(now(&s), Some((&[7, 5, 6][..], 7)));
        let mut s = SideWindows::default();
        s.open_all(KEY, &[5, 6]);
        assert_eq!(now(&s), Some((&[5, 6][..], 5)));
        s.close(KEY);
        s.open_all(KEY, &[]);
        assert_eq!(now(&s), None);
    }

    #[test]
    fn closing_the_shown_tab_shows_its_neighbour() {
        let mut s = with(&[5, 6, 7], 6);
        s.close_tab(KEY, 6);
        assert_eq!(now(&s), Some((&[5, 7][..], 7)), "the same index");
        s.close_tab(KEY, 7);
        assert_eq!(now(&s), Some((&[5][..], 5)), "else the last");
        let step = s.close_tab(KEY, 5).unwrap();
        assert_eq!(now(&s), None, "the last tab takes the window");
        assert_eq!(step.label("Tester"), "close the agents window");
        let mut s = with(&[5, 6, 7], 7);
        s.close_tab(KEY, 5);
        assert_eq!(now(&s), Some((&[6, 7][..], 7)), "a hidden one: no switch");
        assert!(s.close_tab(KEY, 5).is_none(), "it has no tab");
    }

    #[test]
    fn dash_on_the_last_tab_folds() {
        let mut s = with(&[5, 6], 6);
        let step = s.minimise(KEY).unwrap();
        assert_eq!((step.tab(), step.folds()), (Some(6), false));
        assert_eq!(step.label("Tester"), "minimise Tester's tab");
        assert_eq!(now(&s), Some((&[5][..], 5)));
        let step = s.minimise(KEY).unwrap();
        assert_eq!((step.tab(), step.folds()), (None, true));
        assert_eq!(step.label(""), "minimise the agents window");
        assert_eq!(now(&s), None);
        // Folded, it still has its tab; closed, it starts over.
        assert_eq!(s.open(KEY, 7), Opened::Window);
        assert_eq!(now(&s), Some((&[5, 7][..], 7)));
        s.close(KEY);
        s.open(KEY, 7);
        assert_eq!(now(&s), Some((&[7][..], 7)));
    }

    #[test]
    fn undo_keeps_tabs_opened_since() {
        let mut s = with(&[5, 6], 6);
        let step = s.close(KEY).unwrap();
        s.open(KEY, 7);
        assert!(s.undo(&step, |_| true));
        assert_eq!(now(&s), Some((&[5, 6, 7][..], 6)));
        // A tab comes back at its place, and shows if it did.
        let step = s.close_tab(KEY, 5).unwrap();
        s.open(KEY, 8);
        assert!(s.undo(&step, |_| true));
        assert_eq!(now(&s), Some((&[5, 6, 7, 8][..], 6)));
    }

    #[test]
    fn redo_takes_the_same_tab_or_window_again() {
        let mut s = with(&[5, 6, 7], 6);
        let tab = s.minimise(KEY).unwrap();
        s.undo(&tab, |_| true);
        s.open(KEY, 5);
        assert!(s.redo(&tab).is_some(), "6 goes, though 5 shows now");
        assert_eq!(now(&s), Some((&[5, 7][..], 5)));
        assert!(s.redo(&tab).is_none(), "it is gone");
        let mut s = with(&[5], 5);
        let fold = s.minimise(KEY).unwrap();
        s.undo(&fold, |_| true);
        assert_eq!(now(&s), Some((&[5][..], 5)));
        assert!(s.redo(&fold).is_some());
        assert_eq!(now(&s), None);
        s.open(KEY, 6);
        assert_eq!(now(&s), Some((&[5, 6][..], 6)), "redone, it is folded");
    }

    #[test]
    fn undo_leaves_out_what_no_longer_exists() {
        let mut s = with(&[5, 6], 6);
        let step = s.close(KEY).unwrap();
        assert!(!s.undo(&step, |_| false));
        assert_eq!(now(&s), None);
        assert!(s.undo(&step, |t| t == 5));
        assert_eq!(now(&s), Some((&[5][..], 5)), "the shown one is gone");
    }
    #[test]
    fn a_redone_step_gives_back_what_it_took_this_time() {
        let mut s = with(&[5], 5);
        let fold = s.minimise(KEY).unwrap();
        s.undo(&fold, |_| true);
        s.open(KEY, 7);
        let again = s.redo(&fold).unwrap();
        s.undo(&again, |_| true);
        assert_eq!(now(&s), Some((&[5, 7][..], 7)));
        // 6 closed, and 5 gone since: redone, it takes the window.
        let mut s = with(&[5, 6], 6);
        let tab = s.close_tab(KEY, 6).unwrap();
        s.undo(&tab, |t| t == 6);
        s.prune(KEY, |t| t == 6);
        assert_eq!(s.redo(&tab).unwrap().tab(), None);
    }

    #[test]
    fn tabs_of_what_is_gone_are_forgotten() {
        let mut s = with(&[5, 6, 7], 6);
        s.prune(KEY, |t| t != 6);
        assert_eq!(now(&s), Some((&[5, 7][..], 7)));
        s.close_tab(KEY, 5);
        s.minimise(KEY);
        s.prune(KEY, |t| t != 7);
        s.open(KEY, 8);
        assert_eq!(now(&s), Some((&[8][..], 8)), "a minimised one's too");
        s.prune(KEY, |_| false);
        assert_eq!(now(&s), None);
    }
}
