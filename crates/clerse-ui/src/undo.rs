//! Undo / redo: one stack per surface; `u` undoes the newest action of the focused
//! surface, `ctrl-r` redoes it. An entry is data: the daemon calls that take the action back and
//! the ones that do it again (soft deletes and their restores, `chat.canvas`), or, for a canvas
//! move, the placements it changed ([`Placements`]): those are applied onto the layout as it is
//! when `u` / `ctrl-r` comes, so what was saved since by steps that are not undoable (a push, a
//! new View's first spot, the camera) survives. Ids survive a soft delete, so an entry
//! stays valid after any number of undo / redo rounds. Pure: the model sends what `undo` / `redo`
//! hand back.
//!
//! Answers are paired with their entry by request id, never by comparing calls: two equal calls
//! can be in flight at once (two `canvas.set` of the same layout, one `chat.archive` from the Hub
//! and one from the canvas), and the daemon may answer them in any order. A call that carries an
//! entry gets a [`Token`] when it is handed out and waits in `unsent` until the connection writes
//! it ([`Undo::wrote`] with that token), then in `in_flight` under its request id until answered.
//! The connection takes the handed-out tokens when it sends the batch they belong to
//! ([`Undo::tokens_for`]): an equal call that carries no entry (a camera or resize save) has no
//! token, so it can never take an entry's place.

use clerse_protocol::{
    Call, CanvasLayout, NodeId, ProjectId, SectionLayout, ViewId, WindowKind, WindowPlacement,
};
use std::collections::{HashMap, HashSet, VecDeque};

use crate::derive::TitleKey;

/// Where an action happened. The canvas has one stack per workspace (each has its own canvas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Surface {
    Canvas(ProjectId),
    Hub,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// For the status line ("undid <label>") or the Hub's toast ("Undid: <label>").
    pub label: String,
    pub undo: Vec<Call>,
    pub redo: Vec<Call>,
    /// What the step does in the UI: the redo direction. In a step with daemon calls it is done
    /// when the daemon has answered ([`Carried::local`]), so a refused call leaves no half of it.
    pub local: Option<Local>,
    /// A canvas move: the placements it changed. Its `canvas.set` is made when the step is taken
    /// ([`Placements::applied`] onto the layout of that moment), not stored in `undo` / `redo`;
    /// those are what the step did besides (a Views window closed with its cards, a View that
    /// tiled again, a branch opened at a place) and go out with it.
    pub placements: Option<Placements>,
    /// Given by [`Undo::push`]: which entry a call in flight belongs to.
    id: u64,
}

impl Entry {
    /// The step also moves windows: `p`.
    pub fn moving(self, p: Placements) -> Self {
        Entry {
            placements: Some(p),
            ..self
        }
    }

    pub fn new(label: impl Into<String>, undo: Vec<Call>, redo: Vec<Call>) -> Self {
        Entry {
            label: label.into(),
            undo,
            redo,
            local: None,
            placements: None,
            id: 0,
        }
    }

    /// A canvas move: `p` is what it changed.
    pub fn placements(label: impl Into<String>, p: Placements) -> Self {
        Entry {
            placements: Some(p),
            ..Entry::new(label, vec![], vec![])
        }
    }

    /// A step the UI alone does and takes back (no daemon call), `l` being the doing.
    pub fn local(label: impl Into<String>, l: Local) -> Self {
        Entry {
            local: Some(l),
            ..Entry::new(label, vec![], vec![])
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }
}

/// What a canvas step does in the UI; the workbench applies it ([`Entry::local`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Local {
    /// Hide / show all children (`X`, artifact `setKids`): window `win`'s children `ids`
    /// hidden (`hide`), or shown again.
    Kids { win: u64, ids: Vec<u64>, hide: bool },
    /// A name kept in the UI (`UiState::titles`): `None` is the window's own word.
    Title {
        key: TitleKey,
        from: Option<String>,
        to: Option<String>,
    },
    /// Tabs of an agents or shells window closed or minimised, or (`back`) put back.
    Side {
        step: crate::state::side_windows::Step,
        back: bool,
    },
}

impl Local {
    /// It is done with the canvas move it goes with, not once the daemon has answered: the tile and
    /// its tabs come and go together.
    pub fn at_once(&self) -> bool {
        matches!(self, Local::Side { .. })
    }

    /// The step that takes this one back.
    pub fn reversed(&self) -> Local {
        match self {
            Local::Kids { win, ids, hide } => Local::Kids {
                win: *win,
                ids: ids.clone(),
                hide: !hide,
            },
            Local::Title { key, from, to } => Local::Title {
                key: key.clone(),
                from: to.clone(),
                to: from.clone(),
            },
            Local::Side { step, back } => Local::Side {
                step: step.clone(),
                back: !back,
            },
        }
    }
}

/// What a canvas move changed in a workspace's layout: each placement and section it touched,
/// before and after (`None`: there was none, the window or section stood at its derived spot).
/// The camera is never part of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Placements {
    pub project_id: ProjectId,
    windows: Vec<Change<(WindowKind, i64), WindowPlacement>>,
    sections: Vec<Change<NodeId, SectionLayout>>,
}

#[derive(Debug, Clone, PartialEq)]
struct Change<K, T> {
    key: K,
    before: Option<T>,
    after: Option<T>,
}

/// What differs between lists `before` and `after`, by `key`.
fn changes<K: PartialEq, T: PartialEq + Clone>(
    before: &[T],
    after: &[T],
    key: impl Fn(&T) -> K,
) -> Vec<Change<K, T>> {
    let find = |l: &[T], k: &K| l.iter().find(|t| key(t) == *k).cloned();
    let mut out: Vec<Change<K, T>> = vec![];
    for t in before.iter().chain(after) {
        let k = key(t);
        if out.iter().any(|c| c.key == k) {
            continue;
        }
        let (b, a) = (find(before, &k), find(after, &k));
        if b != a {
            out.push(Change {
                key: k,
                before: b,
                after: a,
            });
        }
    }
    out
}

/// Take `cs` back (`back`) or do them again on `list`: one that has none on the target side goes,
/// one that is not there comes whole, and for the rest `merge(now, from, to)` sets only what the
/// step changed.
fn apply_changes<K: PartialEq, T: Clone>(
    list: &mut Vec<T>,
    cs: &[Change<K, T>],
    back: bool,
    key: impl Fn(&T) -> K,
    merge: impl Fn(&T, &T, &T) -> T,
) {
    for c in cs {
        let (from, to) = if back {
            (&c.after, &c.before)
        } else {
            (&c.before, &c.after)
        };
        let i = list.iter().position(|t| key(t) == c.key);
        match (i, to) {
            (Some(i), None) => {
                list.remove(i);
            }
            (Some(i), Some(t)) => {
                list[i] = (from.as_ref()).map_or_else(|| t.clone(), |f| merge(&list[i], f, t));
            }
            (None, Some(t)) => list.push(t.clone()),
            (None, None) => {}
        }
    }
}

/// `to` where the step changed it (`from` differs), else `now`.
fn pick<V: PartialEq + Clone>(now: &V, from: &V, to: &V) -> V {
    if from == to { now } else { to }.clone()
}

fn merge_window(n: &WindowPlacement, f: &WindowPlacement, t: &WindowPlacement) -> WindowPlacement {
    WindowPlacement {
        x: pick(&n.x, &f.x, &t.x),
        y: pick(&n.y, &f.y, &t.y),
        w: pick(&n.w, &f.w, &t.w),
        h: pick(&n.h, &f.h, &t.h),
        ..*n
    }
}

/// A section's place, and its sizes with all its trees and windows: those only make sense
/// together, so they go as one. What came meanwhile stays: a name, a window, a View in its window.
/// So do the tab that shows in a stack and the window used last, unless the step changed them.
fn merge_section(n: &SectionLayout, f: &SectionLayout, t: &SectionLayout) -> SectionLayout {
    let name = |s: &SectionLayout, id| {
        (s.windows.iter().find(|w| w.id == id)).map_or(String::new(), |w| w.name.clone())
    };
    // The layout without what is compared on its own.
    let tiling = |s: &SectionLayout| {
        let mut s = s.clone();
        (s.x, s.y) = (0., 0.);
        for w in &mut s.windows {
            w.name.clear();
        }
        s
    };
    let (from, to) = (tiling(f), tiling(t));
    let mut out = if from == to { n.clone() } else { t.clone() };
    if from != to {
        let known = |id| [f, t].iter().any(|s| s.windows.iter().any(|w| w.id == id));
        out.windows
            .extend(n.windows.iter().filter(|w| !known(w.id)).cloned());
        let cards = |s: &SectionLayout| -> Vec<ViewId> {
            s.windows.iter().flat_map(|w| w.cards.clone()).collect()
        };
        let (placed, had) = (cards(t), cards(f));
        for w in &mut out.windows {
            if !known(w.id) {
                w.cards.retain(|c| !placed.contains(c));
            } else if let Some(o) = n.windows.iter().find(|o| o.id == w.id) {
                w.name = name(n, w.id);
                let used =
                    |s: &SectionLayout| (s.windows.iter().find(|o| o.id == w.id)).map(|o| o.used);
                if used(f) == used(t) {
                    w.used = o.used;
                }
                let new = |c: &&ViewId| !placed.contains(c) && !had.contains(c);
                w.cards.extend(o.cards.iter().filter(new));
            }
        }
    }
    if from != to {
        for k in &mut out.stacks {
            let now = n.stacks.iter().find(|o| k.tabs.contains(&o.shown));
            if let Some(now) = now.filter(|_| f.stacks.contains(k)) {
                k.shown = now.shown;
            }
        }
    }
    for w in &mut out.windows {
        w.name = pick(&w.name, &name(f, w.id), &name(t, w.id));
    }
    out.x = pick(&n.x, &f.x, &t.x);
    out.y = pick(&n.y, &f.y, &t.y);
    out
}

impl Placements {
    /// The placements and sections that differ between layouts `before` and `after`.
    pub fn between(project_id: ProjectId, before: &CanvasLayout, after: &CanvasLayout) -> Self {
        Placements {
            project_id,
            windows: changes(&before.windows, &after.windows, |p| (p.kind, p.id)),
            sections: changes(&before.sections, &after.sections, |s| s.root),
        }
    }

    /// `now` with this step taken back (`back`) or done again. Only what the step changed is set
    /// (a move's x / y; a tiling's sizes and shares) and the rest is kept as `now` has it: a
    /// section moved and then resized keeps its new size when the move is undone. A placement
    /// the step made is removed by its undo, one it removed comes back whole. Everything else in
    /// `now`, the camera included, stays.
    pub fn applied(&self, now: &CanvasLayout, back: bool) -> CanvasLayout {
        let mut out = now.clone();
        let (windows, sections) = (&mut out.windows, &mut out.sections);
        apply_changes(
            windows,
            &self.windows,
            back,
            |p| (p.kind, p.id),
            merge_window,
        );
        apply_changes(sections, &self.sections, back, |s| s.root, merge_section);
        // A card that went to another section since, with no step of its own, is in one of them.
        let changed: Vec<_> = self.sections.iter().map(|c| c.key).collect();
        out.one_place(&changed);
        out
    }
}

/// Entries kept per canvas; the oldest fall off (artifact `UNDO.push`: 60).
const CAP: usize = 60;
/// Entries the Hub keeps (menu.js `hubPush`: 60).
pub const HUB_CAP: usize = 60;

fn cap(s: Surface) -> usize {
    match s {
        Surface::Hub => HUB_CAP,
        Surface::Canvas(_) => CAP,
    }
}

/// What a call that carries an entry does for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The action itself, as recorded ([`Undo::push`]).
    Action,
    /// An undo or redo of it ([`Undo::sent`]).
    Step,
}

/// One handed-out call that carries an entry: what the connection gives back when it writes the
/// call ([`Undo::wrote`]) or fails to ([`Undo::unwritten`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token(u64);

/// The entry a call belongs to, and what the call does for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Carried {
    pub entry: u64,
    pub kind: Kind,
    /// What the UI does once the daemon has done the call.
    pub local: Option<Local>,
}

#[derive(Debug, Default)]
struct Stack {
    done: Vec<Entry>,
    undone: Vec<Entry>,
}

#[derive(Debug, Default)]
pub struct Undo {
    stacks: HashMap<Surface, Stack>,
    /// The last id given.
    ids: u64,
    /// Calls handed out that carry an entry, oldest first, until the connection writes them
    /// ([`Undo::wrote`]) or fails to ([`Undo::unwritten`]).
    unsent: VecDeque<(Token, Call, Carried)>,
    /// The last token given.
    tokens: u64,
    /// Written calls that carry an entry, by request id, until the daemon answers them
    /// ([`Undo::answered`]) or the socket closes under them ([`Undo::lost`]).
    in_flight: HashMap<u64, Carried>,
    /// Actions and steps of which some call was written while others still wait in `unsent`:
    /// part of them reached the daemon, so a later call that fails to be written does not undo
    /// the whole ([`Undo::unwritten`]).
    partly_written: HashSet<Carried>,
    /// Entries of undo and redo steps no answer came for, off their stack until what the daemon
    /// lists next tells on which side they belong ([`Undo::settle_lost`]).
    lost: Vec<(Surface, Entry)>,
    /// The canvas step the daemon just refused, for the status line ([`Undo::take_refused`]).
    refused: Option<String>,
}

/// A list of the daemon tells whether `c` happened: it leaves out what is deleted.
fn is_listed(c: &Call) -> bool {
    matches!(
        c,
        Call::NodeDelete { .. }
            | Call::NodeRestore { .. }
            | Call::ViewDelete { .. }
            | Call::ViewRestore { .. }
            | Call::AsideDelete { .. }
            | Call::AsideRestore { .. }
            | Call::CollectionDelete { .. }
            | Call::CollectionRestore { .. }
    )
}

impl Undo {
    /// A new action: it is the next to undo, and the redo list is void. The caller sends
    /// `e.redo` (the action).
    pub fn push(&mut self, s: Surface, e: Entry) {
        let action = e.redo.clone();
        self.push_doing(s, e, &action);
    }

    /// [`Undo::push`] for an entry whose action goes out as `action` rather than as its `redo`
    /// (a canvas move: its calls are made when the step is taken).
    pub fn push_doing(&mut self, s: Surface, mut e: Entry, action: &[Call]) {
        self.ids += 1;
        e.id = self.ids;
        let later = e.local.clone().filter(|l| !l.at_once());
        self.hand_out(e.id, Kind::Action, later, action);
        let st = self.stacks.entry(s).or_default();
        st.undone.clear();
        st.done.push(e);
        if st.done.len() > cap(s) {
            st.done.remove(0);
        }
    }

    /// Canvas move `p` belongs to the newest step of `s` that `undo` takes back: what that step
    /// made came in and took its place.
    pub fn add_move(&mut self, s: Surface, undo: &Call, p: Placements) {
        let done = self.stacks.get_mut(&s).map(|st| &mut st.done);
        let made = done.and_then(|d| d.iter_mut().rev().find(|e| e.undo.contains(undo)));
        if let Some(e) = made {
            e.placements = Some(p);
        }
    }

    /// The UI did `was` again as `now`: the undo of it takes that back.
    pub fn redone(&mut self, was: &Local, now: Local) {
        let mut done = self
            .stacks
            .values_mut()
            .flat_map(|st| st.done.iter_mut().rev());
        if let Some(e) = done.find(|e| e.local.as_ref() == Some(was)) {
            e.local = Some(now);
        }
    }

    /// A step of `s` that `undo` takes back is done.
    pub fn takes_back(&self, s: Surface, undo: &Call) -> bool {
        (self.stacks.get(&s)).is_some_and(|st| st.done.iter().any(|e| e.undo.contains(undo)))
    }

    /// `calls` go out as the undo or redo of entry `id` (as sent: the caller may have
    /// rewritten the entry's calls), `local` being that step's part in the UI.
    pub fn sent(&mut self, id: u64, local: Option<Local>, calls: &[Call]) {
        self.hand_out(id, Kind::Step, local, calls);
    }

    fn hand_out(&mut self, entry: u64, kind: Kind, local: Option<Local>, calls: &[Call]) {
        let carried = Carried { entry, kind, local };
        for c in calls {
            self.tokens += 1;
            self.unsent
                .push_back((Token(self.tokens), c.clone(), carried.clone()));
        }
    }

    /// The tokens of batch `calls`, about to be written in this order: each handed-out call, oldest
    /// first, pairs with the next equal call of the batch. Returns the token of each call (`None`:
    /// it carries no entry), and the handed-out tokens the batch does not hold. A handed-out call
    /// goes out with the batch of the handler that made it, so those were never sent.
    pub fn tokens_for(&self, calls: &[Call]) -> (Vec<Option<Token>>, Vec<Token>) {
        let mut out = vec![None; calls.len()];
        let mut left = vec![];
        let mut from = 0;
        for (t, c, _) in &self.unsent {
            match (from..calls.len()).find(|&i| &calls[i] == c) {
                Some(i) => {
                    out[i] = Some(*t);
                    from = i + 1;
                }
                None => left.push(*t),
            }
        }
        (out, left)
    }

    fn take_unsent(&mut self, token: Token) -> Option<(Carried, bool)> {
        let i = self.unsent.iter().position(|(t, _, _)| *t == token)?;
        self.remove_unsent(i)
    }

    /// Takes handed-out call `i` off `unsent`: what it carries, and whether another call of the
    /// same action or step was already written ([`Undo::partly_written`], forgotten with its last
    /// call).
    fn remove_unsent(&mut self, i: usize) -> Option<(Carried, bool)> {
        let (_, _, k) = self.unsent.remove(i)?;
        let partly = if self.waits(&k) {
            self.partly_written.contains(&k)
        } else {
            self.partly_written.remove(&k)
        };
        Some((k, partly))
    }

    /// Some call of `k` still waits to be written.
    fn waits(&self, k: &Carried) -> bool {
        self.unsent.iter().any(|(_, _, c)| c == k)
    }

    /// The connection wrote the call of `token` as request `req`: its answer is paired by that id.
    pub fn wrote(&mut self, req: u64, token: Token) {
        if let Some((k, _)) = self.take_unsent(token) {
            if self.waits(&k) {
                self.partly_written.insert(k.clone());
            }
            self.in_flight.insert(req, k);
        }
    }

    /// The daemon answered request `req`: the entry it carried, if any. If the daemon `refused`
    /// it, that entry leaves both lists: a refused action did not happen (`u` must not take it
    /// back), and after a refused undo or redo, taking it back or doing it again would act on a
    /// state that is not there.
    pub fn answered(&mut self, req: u64, refused: bool) -> Option<Carried> {
        let k = self.in_flight.remove(&req)?;
        Some(self.settle(k, refused))
    }

    /// An answer to a call no connection wrote (fixtures and tests answer the model directly,
    /// right after it hands a call out, and may leave earlier calls unanswered):
    /// [`Undo::answered`] for the newest handed-out call equal to `call`.
    pub fn answered_unsent(&mut self, call: &Call, refused: bool) -> Option<Carried> {
        let i = self.unsent.iter().rposition(|(_, c, _)| c == call)?;
        let (k, _) = self.remove_unsent(i)?;
        Some(self.settle(k, refused))
    }

    fn settle(&mut self, k: Carried, refused: bool) -> Carried {
        if refused {
            if k.kind == Kind::Step {
                self.refused = self.step_name(k.entry);
            }
            self.drop_entry(k.entry);
        }
        k
    }

    /// The canvas step of entry `id` as the status line names it: `undo "move section"`. An entry
    /// that sits on the undone list was being undone.
    fn step_name(&self, id: u64) -> Option<String> {
        let mut canvas = (self.stacks.iter())
            .filter(|(s, _)| matches!(s, Surface::Canvas(_)))
            .map(|(_, st)| st);
        canvas.find_map(|st| {
            let named = |list: &[Entry], verb: &str| {
                (list.iter().find(|e| e.id == id)).map(|e| format!("{verb} \"{}\"", e.label))
            };
            named(&st.undone, "undo").or_else(|| named(&st.done, "redo"))
        })
    }

    /// What [`Undo::step_name`] said of the step refused last, once.
    pub fn take_refused(&mut self) -> Option<String> {
        self.refused.take()
    }

    /// Request `req` will never be answered (the socket closed with it in flight).
    pub fn lost(&mut self, req: u64) {
        if let Some(k) = self.in_flight.remove(&req) {
            self.give_up(k);
        }
    }

    /// Writing the call of `token` failed: it never reached the daemon, so whatever it did for
    /// its entry did not happen. An action that did not happen must not be taken back: its entry
    /// is dropped. An undo or redo that did not happen leaves the entry on the wrong side: it is
    /// given up ([`Undo::lost`]). But when another call of the same action or step was written, part of
    /// it did happen: it is given up instead ([`Undo::lost`]), so an action keeps its entry.
    pub fn unwritten(&mut self, token: Token) {
        if let Some((k, partly)) = self.take_unsent(token) {
            self.not_written(k, partly);
        }
    }

    fn not_written(&mut self, k: Carried, partly: bool) {
        if partly || k.kind == Kind::Step {
            self.give_up(k);
        } else {
            self.drop_entry(k.entry);
        }
    }

    /// The call of `token` is not in the batch being written ([`Undo::tokens_for`]'s leftovers):
    /// it is given up ([`Undo::lost`]), not known to have failed.
    pub fn skipped(&mut self, token: Token) {
        if let Some((k, _)) = self.take_unsent(token) {
            self.give_up(k);
        }
    }

    /// No answer will come for `k`. An undo or redo step may or may not have happened, so its
    /// entry leaves the stack, and waits for the daemon's lists if they can tell; an action keeps
    /// its entry (the failed send is said elsewhere).
    fn give_up(&mut self, k: Carried) {
        if k.kind != Kind::Step {
            return;
        }
        let mut stacks = self.stacks.iter();
        let entry = stacks.find_map(|(s, st)| {
            let mut all = st.done.iter().chain(&st.undone);
            all.find(|e| e.id == k.entry).map(|e| (*s, e.clone()))
        });
        self.drop_entry(k.entry);
        self.lost
            .extend(entry.filter(|(_, e)| e.redo.iter().any(is_listed)));
    }

    /// A step of `s` waits for the daemon's lists. Until then no other is taken: it would be an
    /// older one, not the one the user means.
    pub fn unsettled(&self, s: Surface) -> bool {
        self.lost.iter().any(|(of, _)| *of == s)
    }

    /// The daemon listed what there is: entries of steps no answer came for go back to the side
    /// they belong to. `happened`: whether such a call is done as far as the lists tell (`None`:
    /// not listed yet). One that is done in part counts as done, so `u` brings back all of it.
    pub fn settle_lost(&mut self, happened: impl Fn(Surface, &Call) -> Option<bool>) {
        for (s, e) in std::mem::take(&mut self.lost) {
            let told: Option<Vec<bool>> = (e.redo.iter().filter(|c| is_listed(c)))
                .map(|c| happened(s, c))
                .collect();
            let Some(told) = told else {
                self.lost.push((s, e));
                continue;
            };
            let st = self.stacks.entry(s).or_default();
            if told.contains(&true) {
                let at = st.done.partition_point(|d| d.id < e.id);
                st.done.insert(at, e);
            } else if st.done.last().is_none_or(|d| d.id < e.id) {
                let at = st.undone.partition_point(|u| u.id > e.id);
                st.undone.insert(at, e);
            } // else: a newer action has voided the redo of it
        }
    }

    /// The socket closed: no call in flight will be answered (each is given up, [`Undo::lost`]),
    /// and none waiting to be written will reach the daemon ([`Undo::unwritten`]).
    pub fn drop_in_flight(&mut self) {
        let lost: Vec<Carried> = self.in_flight.drain().map(|(_, k)| k).collect();
        for k in lost {
            self.give_up(k);
        }
        while let Some((k, partly)) = self.remove_unsent(0) {
            self.not_written(k, partly);
        }
    }

    fn drop_entry(&mut self, id: u64) {
        for st in self.stacks.values_mut() {
            st.done.retain(|e| e.id != id);
            st.undone.retain(|e| e.id != id);
        }
    }

    /// The entry `u` (`back`) or `ctrl-r` would take next on `s`, left where it is.
    pub fn next(&self, s: Surface, back: bool) -> Option<&Entry> {
        let st = self.stacks.get(&s)?;
        if back {
            st.done.last()
        } else {
            st.undone.last()
        }
    }

    /// Take back the newest action of `s`; the caller sends `entry.undo`.
    pub fn undo(&mut self, s: Surface) -> Option<&Entry> {
        let st = self.stacks.get_mut(&s)?;
        let e = st.done.pop()?;
        st.undone.push(e);
        st.undone.last()
    }

    /// Do the newest undone action of `s` again; the caller sends `entry.redo`.
    pub fn redo(&mut self, s: Surface) -> Option<&Entry> {
        let st = self.stacks.get_mut(&s)?;
        let e = st.undone.pop()?;
        st.done.push(e);
        st.done.last()
    }

    /// The daemon's answer to an action says what taking it back needs (`collection.delete`
    /// answers with the workspaces it moved): it becomes the undo of entry `id`, taken back or
    /// not.
    pub fn amend(&mut self, id: u64, undo: Vec<Call>) {
        for st in self.stacks.values_mut() {
            if let Some(e) = st
                .done
                .iter_mut()
                .chain(st.undone.iter_mut())
                .find(|e| e.id == id)
            {
                e.undo = undo;
                return;
            }
        }
    }

    #[cfg(test)]
    pub fn can_undo(&self, s: Surface) -> bool {
        self.stacks.get(&s).is_some_and(|st| !st.done.is_empty())
    }

    #[cfg(test)]
    pub fn can_redo(&self, s: Surface) -> bool {
        self.stacks.get(&s).is_some_and(|st| !st.undone.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The connection writes `call` alone as request `req` (`Live::send_all`).
    fn write(u: &mut Undo, req: u64, call: &Call) {
        if let [Some(t)] = u.tokens_for(std::slice::from_ref(call)).0[..] {
            u.wrote(req, t);
        }
    }

    /// Writing `call` alone failed.
    fn fail(u: &mut Undo, call: &Call) {
        if let [Some(t)] = u.tokens_for(std::slice::from_ref(call)).0[..] {
            u.unwritten(t);
        }
    }

    fn del(id: i64) -> Entry {
        Entry::new(
            "delete branch",
            vec![Call::NodeRestore { node_id: id }],
            vec![Call::NodeDelete { node_id: id }],
        )
    }

    #[test]
    fn undo_and_redo_walk_one_surface_in_order() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        assert!(u.undo(c).is_none() && u.redo(c).is_none());
        u.push(c, del(1));
        u.push(c, del(2));
        assert_eq!(u.undo(c).unwrap().undo, [Call::NodeRestore { node_id: 2 }]);
        assert_eq!(u.undo(c).unwrap().undo, [Call::NodeRestore { node_id: 1 }]);
        assert!(u.undo(c).is_none(), "nothing left");
        assert_eq!(u.redo(c).unwrap().redo, [Call::NodeDelete { node_id: 1 }]);
        assert_eq!(u.redo(c).unwrap().redo, [Call::NodeDelete { node_id: 2 }]);
        assert!(u.redo(c).is_none());
        // Undo after redo sends the restore again: the ids are the same (soft delete).
        assert_eq!(u.undo(c).unwrap().undo, [Call::NodeRestore { node_id: 2 }]);
    }

    /// The connection went before the answer to a step (found by killing the daemon between two
    /// keys): what the daemon lists after it is back decides, so a deleted branch stays reachable.
    #[test]
    fn a_step_without_an_answer_goes_where_the_daemon_says() {
        let c = Surface::Canvas(1);
        let deleted = |gone: bool| {
            move |_, call: &Call| {
                Some(match call {
                    Call::NodeDelete { .. } => gone,
                    _ => !gone,
                })
            }
        };
        for written in [true, false] {
            for gone in [true, false] {
                let mut u = Undo::default();
                u.push(c, del(1));
                u.push(c, del(2));
                for id in [1, 2] {
                    write(&mut u, id, &Call::NodeDelete { node_id: id as i64 });
                    u.answered(id, false);
                }
                let e = u.undo(c).unwrap().clone();
                u.sent(e.id(), None, &e.undo);
                if written {
                    write(&mut u, 3, &e.undo[0]);
                }
                u.drop_in_flight();
                assert_eq!(u.next(c, true).unwrap().redo, del(1).redo);
                assert!(
                    u.next(c, false).is_none(),
                    "off the stack until it is known"
                );
                u.settle_lost(|_, _| None);
                assert!(u.next(c, false).is_none(), "nothing listed yet");
                u.settle_lost(deleted(gone));
                let (undo, redo) = if gone { (2, None) } else { (1, Some(2)) };
                assert_eq!(u.next(c, true).unwrap().redo, del(undo).redo);
                assert_eq!(
                    u.next(c, false).map(|e| &e.redo),
                    redo.map(|i| del(i).redo).as_ref()
                );
            }
        }
    }

    /// Several steps without an answer keep the order of their actions, and a new action voids
    /// the redo of an older one.
    #[test]
    fn steps_without_an_answer_keep_their_order() {
        let c = Surface::Canvas(1);
        let mut u = Undo::default();
        for id in 1..=3 {
            u.push(c, del(id));
            write(&mut u, id as u64, &Call::NodeDelete { node_id: id });
            u.answered(id as u64, false);
        }
        for _ in 0..2 {
            let e = u.undo(c).unwrap().clone();
            u.sent(e.id(), None, &e.undo);
        }
        u.drop_in_flight();
        // 3 came back, 2 did not.
        let happened = |_, call: &Call| Some(*call != Call::NodeDelete { node_id: 3 });
        let mut newer = Undo {
            lost: u.lost.clone(),
            ..Undo::default()
        };
        u.settle_lost(happened);
        assert_eq!(u.next(c, false).unwrap().redo, del(3).redo);
        assert_eq!(u.undo(c).unwrap().redo, del(2).redo);
        assert_eq!(u.undo(c).unwrap().redo, del(1).redo);

        newer.ids = 3;
        newer.push(c, del(4));
        newer.settle_lost(happened);
        assert!(newer.next(c, false).is_none());
        assert_eq!(newer.undo(c).unwrap().redo, del(4).redo);
        assert_eq!(newer.undo(c).unwrap().redo, del(2).redo);
    }

    #[test]
    fn surfaces_and_workspaces_have_their_own_stacks() {
        let mut u = Undo::default();
        u.push(Surface::Canvas(1), del(1));
        u.push(Surface::Hub, del(9));
        assert!(u.undo(Surface::Canvas(2)).is_none(), "another workspace");
        assert_eq!(
            u.undo(Surface::Hub).unwrap().redo,
            [Call::NodeDelete { node_id: 9 }]
        );
        assert!(u.can_undo(Surface::Canvas(1)));
    }

    #[test]
    fn a_new_action_voids_redo_and_the_stack_is_capped() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        u.push(c, del(1));
        u.undo(c);
        assert!(u.can_redo(c));
        u.push(c, del(2));
        assert!(!u.can_redo(c), "redo is void after a new action");
        for i in 0..(CAP as i64 + 5) {
            u.push(c, del(i));
        }
        let mut n = 0;
        while u.undo(c).is_some() {
            n += 1;
        }
        assert_eq!(n, CAP);
    }

    #[test]
    fn a_refused_call_forgets_its_entry() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        u.push(c, del(1));
        u.push(c, del(2));
        write(&mut u, 1, &Call::NodeDelete { node_id: 1 });
        write(&mut u, 2, &Call::NodeDelete { node_id: 2 });
        assert_eq!(u.answered(1, true).map(|k| k.kind), Some(Kind::Action));
        assert_eq!(u.answered(2, false).map(|k| k.kind), Some(Kind::Action));
        assert_eq!(u.undo(c).unwrap().redo, [Call::NodeDelete { node_id: 2 }]);
        assert!(u.undo(c).is_none(), "entry 1 is gone");
    }

    /// C28: a canvas keeps 60 steps too (artifact `UNDO.push`: `st.length > 60` drops the
    /// oldest), each workspace its own.
    #[test]
    fn a_canvas_keeps_sixty_entries() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        for i in 0..61 {
            u.push(c, del(i));
        }
        u.push(Surface::Canvas(2), del(99));
        let mut last = None;
        let mut n = 0;
        while let Some(e) = u.undo(c) {
            last = Some(e.redo.clone());
            n += 1;
        }
        assert_eq!(n, 60);
        assert_eq!(
            last.unwrap(),
            [Call::NodeDelete { node_id: 1 }],
            "0 fell off"
        );
        assert!(u.can_undo(Surface::Canvas(2)));
    }

    /// H8b: the Hub keeps 60 (menu.js `hubPush`), the oldest dropped; a canvas keeps its own
    /// [`CAP`].
    #[test]
    fn the_hub_keeps_sixty_entries() {
        let mut u = Undo::default();
        for i in 0..(HUB_CAP as i64 + 1) {
            u.push(Surface::Hub, del(i));
        }
        let mut last = None;
        let mut n = 0;
        while let Some(e) = u.undo(Surface::Hub) {
            last = Some(e.redo.clone());
            n += 1;
        }
        assert_eq!(n, HUB_CAP);
        assert_eq!(
            last.unwrap(),
            [Call::NodeDelete { node_id: 1 }],
            "0 fell off"
        );
    }

    /// H8b: an undo or redo the daemon refuses drops its entry, from whichever list it is in;
    /// one it answers keeps it. A request no step sent is not a step.
    #[test]
    fn a_refused_step_drops_its_entry() {
        let mut u = Undo::default();
        let h = Surface::Hub;
        u.push(h, del(1));
        u.push(h, del(2));
        let id = u.undo(h).unwrap().id();
        u.sent(id, None, &[Call::NodeRestore { node_id: 2 }]);
        write(&mut u, 10, &Call::NodeRestore { node_id: 2 });
        assert!(u.answered(11, true).is_none());
        assert_eq!(
            u.answered(10, true),
            Some(Carried {
                entry: id,
                kind: Kind::Step,
                local: None,
            })
        );
        assert!(!u.can_redo(h), "the refused undo is gone");
        assert_eq!(u.undo(h).unwrap().redo, [Call::NodeDelete { node_id: 1 }]);
        // A redo answered: the entry stays, and its request is no longer in flight.
        let id = u.redo(h).unwrap().id();
        u.sent(id, None, &[Call::NodeDelete { node_id: 1 }]);
        write(&mut u, 12, &Call::NodeDelete { node_id: 1 });
        assert!(u.answered(12, false).is_some());
        assert!(u.answered(12, true).is_none());
        assert!(u.can_undo(h));
    }

    /// C28: two equal undo steps in flight (two `canvas.set` of one layout, say) are answered
    /// out of order, and the first answer is a refusal: the entry whose request was refused is
    /// the one dropped. (Pairing by call took the oldest equal call, so it dropped the other.)
    #[test]
    fn equal_steps_in_flight_pair_with_their_own_answers() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        let restore = Call::NodeRestore { node_id: 1 };
        let e = |n: i64| Entry::new(format!("e{n}"), vec![restore.clone()], vec![]);
        u.push(c, e(1));
        u.push(c, e(2));
        let e2 = u.undo(c).unwrap().id();
        u.sent(e2, None, std::slice::from_ref(&restore));
        write(&mut u, 7, &restore);
        let e1 = u.undo(c).unwrap().id();
        u.sent(e1, None, std::slice::from_ref(&restore));
        write(&mut u, 8, &restore);
        assert_eq!(u.answered(8, true).map(|k| k.entry), Some(e1));
        assert_eq!(u.answered(7, false).map(|k| k.entry), Some(e2));
        assert_eq!(u.redo(c).unwrap().label, "e2", "e1's refused undo is gone");
        assert!(u.redo(c).is_none());
    }

    /// C28: one action done twice, from the Hub and from the canvas (a `chat.archive` of one
    /// chat): the refused one leaves its own surface's stack, whichever answer comes first.
    #[test]
    fn equal_actions_on_two_surfaces_pair_with_their_own_answers() {
        let mut u = Undo::default();
        let (h, c) = (Surface::Hub, Surface::Canvas(1));
        u.push(h, del(1));
        write(&mut u, 3, &Call::NodeDelete { node_id: 1 });
        u.push(c, del(1));
        write(&mut u, 4, &Call::NodeDelete { node_id: 1 });
        u.answered(4, true);
        u.answered(3, false);
        assert!(u.can_undo(h), "the Hub's archive went through");
        assert!(!u.can_undo(c), "the canvas's was refused");
    }

    /// Hfix, keyed by request: a step whose write failed or whose socket closed is dropped; an
    /// action that was written and got no answer keeps its entry. R-A8: an action whose write
    /// failed never reached the daemon, so it leaves the stack too. Nothing of either is left to
    /// pair with later.
    #[test]
    fn calls_that_get_no_answer_give_up_their_steps() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        u.push(c, del(1));
        u.push(c, del(2));
        write(&mut u, 1, &Call::NodeDelete { node_id: 1 });
        fail(&mut u, &Call::NodeDelete { node_id: 2 });
        u.lost(1);
        assert!(u.answered(1, true).is_none(), "nothing left in flight");
        let e = u.undo(c).unwrap();
        assert_eq!(
            e.redo,
            [Call::NodeDelete { node_id: 1 }],
            "the unwritten action left, the lost one stays"
        );
        let id = e.id();
        u.sent(id, None, &[Call::NodeRestore { node_id: 1 }]);
        fail(&mut u, &Call::NodeRestore { node_id: 1 });
        assert!(!u.can_redo(c), "the unwritten undo is dropped");
        u.push(c, del(2));
        write(&mut u, 2, &Call::NodeDelete { node_id: 2 });
        let id = u.undo(c).unwrap().id();
        u.sent(id, None, &[Call::NodeRestore { node_id: 2 }]);
        write(&mut u, 3, &Call::NodeRestore { node_id: 2 });
        u.lost(3);
        assert!(!u.can_redo(c) && !u.can_undo(c), "the lost undo is dropped");
        // A step handed out and never written, then the socket closes: dropped too.
        u.push(c, del(3));
        write(&mut u, 4, &Call::NodeDelete { node_id: 3 });
        let id = u.undo(c).unwrap().id();
        u.sent(id, None, &[Call::NodeRestore { node_id: 3 }]);
        u.drop_in_flight();
        assert!(!u.can_redo(c));
        assert!(
            u.answered_unsent(&Call::NodeRestore { node_id: 3 }, true)
                .is_none()
        );
        // So is an action never written; one in flight keeps its entry.
        u.push(c, del(4));
        write(&mut u, 5, &Call::NodeDelete { node_id: 4 });
        u.push(c, del(5));
        u.drop_in_flight();
        assert_eq!(u.undo(c).unwrap().redo, [Call::NodeDelete { node_id: 4 }]);
        assert!(u.undo(c).is_none(), "the unwritten delete of 5 left");
    }

    /// R-F2ab: an action of two calls whose first was written and second failed to be: the
    /// first changed the daemon, so `u` must still take it back. With none written it leaves.
    #[test]
    fn an_action_written_in_part_keeps_its_entry() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        let two = |a, b| {
            Entry::new(
                "delete branches",
                vec![
                    Call::NodeRestore { node_id: a },
                    Call::NodeRestore { node_id: b },
                ],
                vec![
                    Call::NodeDelete { node_id: a },
                    Call::NodeDelete { node_id: b },
                ],
            )
        };
        u.push(c, two(1, 2));
        write(&mut u, 1, &Call::NodeDelete { node_id: 1 });
        fail(&mut u, &Call::NodeDelete { node_id: 2 });
        assert!(u.can_undo(c), "delete 1 happened: the entry stays");
        u.push(c, two(3, 4));
        fail(&mut u, &Call::NodeDelete { node_id: 3 });
        fail(&mut u, &Call::NodeDelete { node_id: 4 });
        assert_eq!(
            u.undo(c).unwrap().redo[0],
            Call::NodeDelete { node_id: 1 },
            "nothing of 3 / 4 happened: that entry left"
        );
        // The same through a closed socket: one written, one still waiting.
        u.push(c, two(5, 6));
        write(&mut u, 2, &Call::NodeDelete { node_id: 5 });
        u.drop_in_flight();
        assert_eq!(u.undo(c).unwrap().redo[0], Call::NodeDelete { node_id: 5 });
    }

    /// H2b review: the daemon's answer can say what the undo must send (`collection.delete`
    /// answers with the workspaces it moved); it replaces the entry's undo, taken back or not.
    #[test]
    fn an_answer_amends_the_undo_of_the_entry_its_call_did() {
        let mut u = Undo::default();
        let h = Surface::Hub;
        let restore = |ids: Vec<i64>| Call::CollectionRestore {
            collection_id: 2,
            project_ids: ids,
        };
        let delete = Call::CollectionDelete { collection_id: 2 };
        u.push(
            h,
            Entry::new("delete", vec![restore(vec![1])], vec![delete.clone()]),
        );
        write(&mut u, 1, &delete);
        u.push(h, del(9));
        let deleted = u.answered(1, false).unwrap().entry;
        u.amend(deleted, vec![restore(vec![1, 4])]);
        u.undo(h);
        assert_eq!(u.undo(h).unwrap().undo, [restore(vec![1, 4])]);
        // Already taken back (the answer came after `u`): the redo's next undo has it.
        u.amend(deleted, vec![restore(vec![4])]);
        u.redo(h);
        assert_eq!(u.undo(h).unwrap().undo, [restore(vec![4])]);
        // An id no entry has changes nothing.
        u.amend(99, vec![]);
        assert_eq!(u.redo(h).unwrap().undo, [restore(vec![4])]);
    }

    /// F1b (Fable review): a label-less `canvas.set` (a camera or resize save) equal to an undo
    /// step's goes out beside it. It carries no token, so its refusal leaves the step's entry
    /// alone; the step's own refusal drops it. (Pairing by call gave the first one written the
    /// step's slot.)
    #[test]
    fn an_equal_call_without_a_token_never_takes_an_entrys_place() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        let set = Call::CanvasSet {
            project_id: 1,
            layout: CanvasLayout::default(),
        };
        u.push(c, Entry::new("move", vec![set.clone()], vec![]));
        let id = u.undo(c).unwrap().id();
        u.sent(id, None, std::slice::from_ref(&set));
        let (tokens, left) = u.tokens_for(std::slice::from_ref(&set));
        assert!(left.is_empty());
        let step = tokens[0].unwrap();
        // The camera save is written first, as request 5, without a token; the step as 6.
        u.wrote(6, step);
        assert!(u.answered(5, true).is_none(), "the save carries nothing");
        assert!(u.can_redo(c), "its refusal leaves the step");
        assert_eq!(u.answered(6, true).map(|k| k.entry), Some(id));
        assert!(!u.can_redo(c), "the step's own refusal drops it");
    }

    /// F1b: a batch pairs each handed-out call with its own place in the batch, in order; a
    /// handed-out call the batch does not hold is left over (never sent).
    #[test]
    fn a_batch_pairs_handed_out_calls_in_order_and_leaves_the_rest() {
        let mut u = Undo::default();
        let c = Surface::Canvas(1);
        u.push(c, del(1));
        u.push(c, del(2));
        let other = Call::NodeDelete { node_id: 9 };
        let batch = [
            other.clone(),
            Call::NodeDelete { node_id: 2 },
            other.clone(),
        ];
        let (tokens, left) = u.tokens_for(&batch);
        assert_eq!(tokens.iter().filter(|t| t.is_some()).count(), 1);
        assert!(tokens[1].is_some(), "the delete of 2 is the handed-out one");
        assert_eq!(left.len(), 1, "the delete of 1 is not in the batch");
        u.skipped(left[0]);
        u.wrote(1, tokens[1].unwrap());
        assert!(u.answered(1, true).is_some());
        // 2's refused action left; 1's unsent action keeps its entry (`give_up`).
        assert_eq!(u.undo(c).unwrap().redo, [Call::NodeDelete { node_id: 1 }]);
        assert!(u.undo(c).is_none());
    }

    /// Undoing an older change of a section leaves a View opened since in the window it is in, and
    /// never puts one in two windows.
    #[test]
    fn a_card_opened_since_stays_in_its_window() {
        use clerse_protocol::{SectionLayout, TileTree, ViewsWindow};
        let window = |id, cards: &[i64]| ViewsWindow {
            id,
            cards: cards.to_vec(),
            tree: cards.first().map(|c| TileTree::Leaf(*c)),
            ..Default::default()
        };
        let section = |chat_w: f64, windows: Vec<ViewsWindow>| {
            let home = crate::canvas::section::Home::new((860., 900.), false);
            SectionLayout {
                chat_w,
                windows,
                ..home.layout(1, (0., 0.))
            }
        };
        let canvas = |s: SectionLayout| CanvasLayout {
            sections: vec![s],
            ..Default::default()
        };
        let cards = |l: &CanvasLayout| -> Vec<(i64, Vec<i64>)> {
            (l.sections[0].windows.iter())
                .map(|w| (w.id, w.cards.clone()))
                .collect()
        };
        let before = canvas(section(400., vec![window(1, &[1]), window(2, &[2])]));
        let after = canvas(section(500., vec![window(1, &[1]), window(2, &[2])]));
        let p = Placements::between(1, &before, &after);
        let now = canvas(section(500., vec![window(1, &[1]), window(2, &[2, 3])]));
        assert_eq!(
            cards(&p.applied(&now, true)),
            [(1, vec![1]), (2, vec![2, 3])]
        );
        // Card 2 moved to a window made since: undo puts it back, once.
        let now = canvas(section(
            500.,
            vec![window(1, &[1]), window(2, &[]), window(3, &[2, 4])],
        ));
        assert_eq!(
            cards(&p.applied(&now, true)),
            [(1, vec![1]), (2, vec![2]), (3, vec![4])]
        );
    }

    /// Undoing a step that touched no tab leaves the tab that shows now, and the window used
    /// last; a step that changed them puts them back.
    #[test]
    fn an_unrelated_step_leaves_the_tab_that_shows() {
        use clerse_protocol::{SectionLayout, ViewsStack, ViewsWindow};
        let canvas = |chat_w: f64, shown: i64| {
            let home = crate::canvas::section::Home::new((860., 900.), false);
            let window = |id| ViewsWindow {
                id,
                used: 1 + u64::from(id == shown),
                ..Default::default()
            };
            CanvasLayout {
                sections: vec![SectionLayout {
                    chat_w,
                    windows: vec![window(1), window(2)],
                    stacks: vec![ViewsStack {
                        tabs: vec![1, 2],
                        shown,
                    }],
                    ..home.layout(1, (0., 0.))
                }],
                ..Default::default()
            }
        };
        let gutter = Placements::between(1, &canvas(400., 1), &canvas(500., 1));
        let now = canvas(500., 2);
        assert_eq!(gutter.applied(&now, true), canvas(400., 2));
        assert_eq!(gutter.applied(&canvas(400., 2), false), now);
        let tab = Placements::between(1, &canvas(400., 1), &canvas(500., 2));
        assert_eq!(tab.applied(&now, true), canvas(400., 1));
    }
}
