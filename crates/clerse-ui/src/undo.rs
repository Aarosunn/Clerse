//! Undo / redo: one stack per surface; `u` undoes the newest action of the focused
//! surface, `ctrl-r` redoes it. An entry is data: the daemon calls that take the action back and
//! the ones that do it again (soft deletes and their restores, `chat.canvas`), or, for a canvas
//! move, the placements it changed ([`Placements`]): those are applied onto the layout as it is
//! when `u` / `ctrl-r` comes, so what was saved since by steps that are not undoable (a push, a
//! new View's first spot, the camera) survives. So does what was written on a card since it was
//! renamed or filled ([`merge_item`]). Ids survive a soft delete, so an entry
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
    AsideId, Call, CanvasLayout, CollectionId, NodeId, ProjectId, SectionLayout, ViewId, ViewItem,
    WindowKind, WindowPlacement,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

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

    /// The step is calls to the daemon alone, and each `is` such a one.
    pub fn only_calls(&self, is: impl Fn(&Call) -> bool) -> bool {
        self.local.is_none()
            && self.placements.is_none()
            && self.undo.iter().chain(&self.redo).all(is)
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
    /// The queue of a line taken away by its x, or (`back`) put back.
    Queue { cleared: Cleared, back: bool },
}

/// What was in the queue of line `win`. Two are the same if they come from the same click.
#[derive(Debug, Clone)]
pub struct Cleared {
    pub win: u64,
    pub held: Arc<crate::chat::queue::Held>,
}

impl PartialEq for Cleared {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.held, &other.held)
    }
}

impl Eq for Cleared {}

impl std::hash::Hash for Cleared {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.held).hash(state);
    }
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
            Local::Queue { cleared, back } => Local::Queue {
                cleared: cleared.clone(),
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

/// `now`, a card's content, after the step that made `to` of `from`.
pub(crate) fn merge_item(now: &ViewItem, from: &ViewItem, to: &ViewItem) -> ViewItem {
    ViewItem {
        kind: pick(&now.kind, &from.kind, &to.kind),
        title: pick(&now.title, &from.title, &to.title),
        node_id: pick(&now.node_id, &from.node_id, &to.node_id),
        tool_use_id: pick(&now.tool_use_id, &from.tool_use_id, &to.tool_use_id),
        path: pick(&now.path, &from.path, &to.path),
        text: pick(&now.text, &from.text, &to.text),
        media_type: pick(&now.media_type, &from.media_type, &to.media_type),
        data: pick(&now.data, &from.data, &to.data),
    }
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
    /// Of what is in flight: another call of the same action or step has arrived, or may have.
    partly_arrived: HashSet<Carried>,
    /// Entries of undo and redo steps no answer came for, off their stack until what the daemon
    /// lists next tells on which side they belong ([`Undo::settle_lost`]).
    lost: Vec<(Surface, Entry)>,
    /// The canvas step the daemon just refused, for the status line ([`Undo::take_refused`]).
    refused: Option<String>,
}

/// A thing that a list of the daemon's holds for as long as it is not deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listed {
    Node(NodeId),
    View(ViewId),
    Aside(AsideId),
    Collection(CollectionId),
}

impl Listed {
    /// What `c` deletes or brings back, and whether it is there once `c` is done. A list then tells
    /// whether that happened: for a step of undo and for a click whose answer got lost.
    pub fn after(c: &Call) -> Option<(Listed, bool)> {
        Some(match c {
            Call::NodeDelete { node_id } => (Listed::Node(*node_id), false),
            Call::NodeRestore { node_id } => (Listed::Node(*node_id), true),
            Call::ViewDelete { view_id } => (Listed::View(*view_id), false),
            Call::ViewRestore { view_id } => (Listed::View(*view_id), true),
            Call::AsideDelete { aside_id } => (Listed::Aside(*aside_id), false),
            Call::AsideRestore { aside_id } => (Listed::Aside(*aside_id), true),
            Call::CollectionDelete { collection_id } => (Listed::Collection(*collection_id), false),
            Call::CollectionRestore { collection_id, .. } => {
                (Listed::Collection(*collection_id), true)
            }
            _ => return None,
        })
    }

    /// The list that holds it, if it is of workspace `project_id`.
    pub fn list(self, project_id: ProjectId) -> Call {
        match self {
            Listed::Node(_) => Call::NodeList { project_id },
            Listed::View(_) => Call::ViewList { project_id },
            Listed::Aside(_) => Call::AsideList { project_id },
            Listed::Collection(_) => Call::CollectionList {},
        }
    }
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
        let k = self.arrived(req)?;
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

    /// The entry the call in flight as request `req` carries.
    pub fn entry_of(&self, req: u64) -> Option<u64> {
        self.in_flight.get(&req).map(|k| k.entry)
    }

    /// The entry the handed-out call of `token` carries.
    pub fn entry_waiting(&self, token: Token) -> Option<u64> {
        let mut unsent = self.unsent.iter();
        unsent.find(|(t, ..)| *t == token).map(|(.., k)| k.entry)
    }

    pub fn entry(&self, id: u64) -> Option<&Entry> {
        let mut all = (self.stacks.values()).flat_map(|st| st.done.iter().chain(&st.undone));
        all.find(|e| e.id == id)
    }

    /// Request `req` got no answer, but it goes out again: its entry stays where it is.
    pub fn goes_again(&mut self, req: u64) {
        self.arrived(req);
    }

    /// The same for a call that was not written.
    pub fn waits_again(&mut self, token: Token) {
        self.take_unsent(token);
    }

    /// Request `req` will never be answered (the socket closed with it in flight).
    pub fn lost(&mut self, req: u64) {
        if let Some(k) = self.arrived(req) {
            self.give_up(k);
        }
    }

    /// Request `req` never reached the daemon, though it was on its way: as [`Undo::unwritten`].
    pub fn never_written(&mut self, req: u64) {
        if let Some((k, partly)) = self.take_in_flight(req) {
            self.not_written(k, partly);
        }
    }

    /// Takes request `req` off `in_flight`: what it carries, and whether another call of the same
    /// action or step has arrived.
    fn take_in_flight(&mut self, req: u64) -> Option<(Carried, bool)> {
        let k = self.in_flight.remove(&req)?;
        let partly = match self.in_flight.values().any(|c| *c == k) {
            true => self.partly_arrived.contains(&k),
            false => self.partly_arrived.remove(&k),
        };
        Some((k, partly))
    }

    /// The same for one that the daemon has, or may have.
    fn arrived(&mut self, req: u64) -> Option<Carried> {
        let (k, _) = self.take_in_flight(req)?;
        if self.in_flight.values().any(|c| *c == k) {
            self.partly_arrived.insert(k.clone());
        }
        Some(k)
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
            .extend(entry.filter(|(_, e)| e.redo.iter().any(|c| Listed::after(c).is_some())));
    }

    /// A step of `s` waits for the daemon's lists. Until then no other is taken: it would be an
    /// older one, not the one the user means.
    pub fn unsettled(&self, s: Surface) -> bool {
        self.lost.iter().any(|(of, _)| *of == s)
    }

    /// The daemon listed what there is: entries of steps no answer came for go back to the side
    /// they belong to. `there`: whether a thing is there as far as the lists tell (`None`: not listed
    /// yet). One that is done in part counts as done, so `u` brings back all of it.
    pub fn settle_lost(&mut self, there: impl Fn(Surface, Listed) -> Option<bool>) {
        for (s, e) in std::mem::take(&mut self.lost) {
            let told: Option<Vec<bool>> = (e.redo.iter().filter_map(Listed::after))
                .map(|(thing, after)| Some(there(s, thing)? == after))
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
        self.partly_arrived.clear();
        for k in lost {
            self.give_up(k);
        }
        while let Some((k, partly)) = self.remove_unsent(0) {
            self.not_written(k, partly);
        }
    }

    /// Entry `id` is no step any more.
    pub fn drop_entry(&mut self, id: u64) {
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
mod tests;
