//! Undo / redo, one stack per surface, as data: the calls that take an action back and those that
//! do it again. How answers find their step, and why a canvas move is kept as places: ADR 0024, the
//! amendment on the client's steps. Pure: the model sends what `undo` / `redo` hand back.

use clerse_protocol::{
    AsideId, Call, CanvasLayout, Card, CardKind, CollectionId, NodeId, ProjectId, SectionLayout,
    ViewId, ViewItem, ViewsWindow,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::canvas::views_window;
use crate::state::erase::Parts;
use crate::state::wipe::{label_of_wipes, renumber_section};
use crate::viewer::item_call;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Surface {
    Canvas(ProjectId),
    Hub,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub label: String,
    pub undo: Vec<Call>,
    pub redo: Vec<Call>,
    pub local: Option<Local>,
    pub placements: Option<Placements>,
    id: u64,
}

impl Entry {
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

    pub fn placements(label: impl Into<String>, p: Placements) -> Self {
        Entry {
            placements: Some(p),
            ..Entry::new(label, vec![], vec![])
        }
    }

    pub fn local(label: impl Into<String>, l: Local) -> Self {
        Entry {
            local: Some(l),
            ..Entry::new(label, vec![], vec![])
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    fn lives_without(&mut self, gone: &Parts) -> bool {
        let of_wipe = |c: &Call| matches!(c, Call::ChatWipe { .. } | Call::ChatUnwipe { .. });
        if self.only_calls(of_wipe) {
            let (undo, redo) = (self.undo.len(), self.redo.len());
            self.undo.retain(|c| !gone.ends_wipe(c));
            self.redo.retain(|c| !gone.ends_wipe(c));
            if (self.undo.len(), self.redo.len()) == (undo, redo) {
                return true;
            }
            self.label = label_of_wipes(self.redo.len());
            return !self.undo.is_empty() && !self.redo.is_empty();
        }
        let named = self
            .undo
            .iter()
            .chain(&self.redo)
            .any(|c| gone.is_named_by(c));
        !named && !self.local.as_ref().is_some_and(|l| l.is_of(gone))
    }

    pub fn only_calls(&self, is: impl Fn(&Call) -> bool) -> bool {
        self.local.is_none()
            && self.placements.is_none()
            && self.undo.iter().chain(&self.redo).all(is)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Local {
    Kids {
        win: u64,
        ids: Vec<u64>,
        hide: bool,
    },
    Side {
        step: crate::state::side_windows::Step,
        back: bool,
    },
    Queue {
        cleared: Cleared,
        back: bool,
    },
}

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
    fn is_of(&self, gone: &Parts) -> bool {
        match self {
            Local::Kids { win, .. } => gone.has_window(*win),
            Local::Side { step, .. } => gone.has(step.key.owner),
            Local::Queue { cleared, .. } => {
                gone.has_window(cleared.win) || gone.has(cleared.held.node)
            }
        }
    }

    pub fn at_once(&self) -> bool {
        matches!(self, Local::Side { .. })
    }

    pub fn reversed(&self) -> Local {
        match self {
            Local::Kids { win, ids, hide } => Local::Kids {
                win: *win,
                ids: ids.clone(),
                hide: !hide,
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

#[derive(Debug, Clone, PartialEq)]
pub struct Placements {
    pub project_id: ProjectId,
    sections: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq)]
struct Change {
    root: NodeId,
    before: Option<SectionLayout>,
    after: Option<SectionLayout>,
}

fn changes(before: &[SectionLayout], after: &[SectionLayout]) -> Vec<Change> {
    let find = |l: &[SectionLayout], root| l.iter().find(|s| s.root == root).cloned();
    let mut out: Vec<Change> = vec![];
    for s in before.iter().chain(after) {
        if out.iter().any(|c| c.root == s.root) {
            continue;
        }
        let (b, a) = (find(before, s.root), find(after, s.root));
        if b != a {
            out.push(Change {
                root: s.root,
                before: b,
                after: a,
            });
        }
    }
    out
}

fn apply_changes(list: &mut Vec<SectionLayout>, cs: &[Change], back: bool) {
    for c in cs {
        let (from, to) = if back {
            (&c.after, &c.before)
        } else {
            (&c.before, &c.after)
        };
        let i = list.iter().position(|s| s.root == c.root);
        match (i, to) {
            (Some(i), None) => {
                list.remove(i);
            }
            (Some(i), Some(t)) => {
                list[i] =
                    (from.as_ref()).map_or_else(|| t.clone(), |f| merge_section(&list[i], f, t));
            }
            (None, Some(t)) => list.push(t.clone()),
            (None, None) => {}
        }
    }
}

fn pick<V: PartialEq + Clone>(now: &V, from: &V, to: &V) -> V {
    if from == to { now } else { to }.clone()
}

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
        versions: pick(&now.versions, &from.versions, &to.versions),
        data_bytes: pick(&now.data_bytes, &from.data_bytes, &to.data_bytes),
    }
}

fn item_in(calls: &mut [Call], card: ViewId) -> Option<&mut ViewItem> {
    calls.iter_mut().find_map(|c| match c {
        Call::ViewUpdate {
            view_id,
            item: Some(item),
            ..
        } if *view_id == card => Some(item),
        _ => None,
    })
}

fn merge_section(n: &SectionLayout, f: &SectionLayout, t: &SectionLayout) -> SectionLayout {
    let name = |s: &SectionLayout, id| {
        (s.windows.iter().find(|w| w.id == id)).map_or(String::new(), |w| w.name.clone())
    };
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
        let kind = |s: &SectionLayout, id| s.windows.iter().find(|w| w.id == id)?.kind();
        let other_kind = |w: &ViewsWindow| {
            let ours = kind(t, w.id).or(kind(f, w.id)).unwrap_or(CardKind::View);
            known(w.id) && w.kind().is_some_and(|k| k != ours)
        };
        let free = [n, f, t].map(views_window::next_id);
        let mut free = free.into_iter().max().unwrap_or(1)..;
        for w in &n.windows {
            let id = match other_kind(w) {
                true => free.next(),
                false => (!known(w.id)).then_some(w.id),
            };
            out.windows
                .extend(id.map(|id| ViewsWindow { id, ..w.clone() }));
        }
        let cards = |s: &SectionLayout| -> Vec<Card> {
            s.windows.iter().flat_map(|w| w.cards.clone()).collect()
        };
        let (placed, had) = (cards(t), cards(f));
        for w in &mut out.windows {
            if !known(w.id) {
                w.cards.retain(|c| !placed.contains(c));
            } else if let Some(o) = (n.windows.iter()).find(|o| o.id == w.id && !other_kind(o)) {
                w.name = name(n, w.id);
                let used =
                    |s: &SectionLayout| (s.windows.iter().find(|o| o.id == w.id)).map(|o| o.used);
                if used(f) == used(t) {
                    w.used = o.used;
                }
                let new = |c: &&Card| !placed.contains(c) && !had.contains(c);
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
    fn renumber(&mut self, from: NodeId, to: NodeId) {
        for c in &mut self.sections {
            for section in c.before.iter_mut().chain(&mut c.after) {
                renumber_section(section, from, to);
                c.root = section.root;
            }
        }
    }

    pub fn between(project_id: ProjectId, before: &CanvasLayout, after: &CanvasLayout) -> Self {
        Placements {
            project_id,
            sections: changes(&before.sections, &after.sections),
        }
    }

    pub fn applied(&self, now: &CanvasLayout, back: bool) -> CanvasLayout {
        let mut out = now.clone();
        apply_changes(&mut out.sections, &self.sections, back);
        let changed: Vec<_> = self.sections.iter().map(|c| c.root).collect();
        out.one_place(&changed);
        out
    }
}

const CAP: usize = 60;

const FIRST_ID: u64 = 1 << 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Action,
    ActionAgain,
    Step,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token(u64);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Carried {
    pub entry: u64,
    pub kind: Kind,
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
    ids: u64,
    ids_below: u64,
    unsent: VecDeque<(Token, Call, Carried)>,
    tokens: u64,
    in_flight: HashMap<u64, Carried>,
    partly_written: HashSet<Carried>,
    partly_arrived: HashSet<Carried>,
    lost: Vec<(Surface, Entry)>,
    refused: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listed {
    Node(NodeId),
    View(ViewId),
    Aside(AsideId),
    Collection(CollectionId),
}

impl Listed {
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
    pub fn push(&mut self, s: Surface, e: Entry) {
        let action = e.redo.clone();
        self.push_doing(s, e, &action);
    }

    pub fn push_doing(&mut self, s: Surface, mut e: Entry, action: &[Call]) {
        self.ids += 1;
        e.id = FIRST_ID + self.ids;
        let later = e.local.clone().filter(|l| !l.at_once());
        self.hand_out(e.id, Kind::Action, later, action);
        let st = self.stacks.entry(s).or_default();
        st.undone.clear();
        st.done.push(e);
        if st.done.len() > CAP {
            st.done.remove(0);
        }
    }

    pub fn put_below(&mut self, s: Surface, mut e: Entry) {
        let st = self.stacks.entry(s).or_default();
        let holds = |o: &Entry| e.undo.iter().all(|call| o.undo.contains(call));
        let known = st.done.iter().chain(&st.undone).any(holds);
        if known || st.done.len() >= CAP {
            return;
        }
        self.ids_below += 1;
        e.id = FIRST_ID - self.ids_below;
        st.done.insert(0, e);
    }

    pub fn drop_others(&mut self, undo: &Call, than: Option<u64>) {
        for st in self.stacks.values_mut() {
            for steps in [&mut st.done, &mut st.undone] {
                steps.retain(|e| Some(e.id) == than || !e.undo.contains(undo));
            }
        }
    }

    pub(crate) fn forget(&mut self, gone: &Parts) {
        for st in self.stacks.values_mut() {
            st.done.retain_mut(|e| e.lives_without(gone));
            st.undone.retain_mut(|e| e.lives_without(gone));
        }
        self.lost.retain_mut(|(_, e)| e.lives_without(gone));
    }

    pub fn renumber(&mut self, from: NodeId, to: NodeId) {
        let stacks = self.stacks.values_mut();
        let steps = stacks.flat_map(|st| st.done.iter_mut().chain(&mut st.undone));
        for places in steps.filter_map(|e| e.placements.as_mut()) {
            places.renumber(from, to);
        }
    }

    pub fn add_move(&mut self, s: Surface, undo: &Call, p: Placements) {
        let done = self.stacks.get_mut(&s).map(|st| &mut st.done);
        let made = done.and_then(|d| d.iter_mut().rev().find(|e| e.undo.contains(undo)));
        if let Some(e) = made {
            e.placements = Some(p);
        }
    }

    pub fn redone(&mut self, was: &Local, now: Local) {
        let mut done = self
            .stacks
            .values_mut()
            .flat_map(|st| st.done.iter_mut().rev());
        if let Some(e) = done.find(|e| e.local.as_ref() == Some(was)) {
            e.local = Some(now);
        }
    }

    pub fn takes_back(&self, s: Surface, undo: &Call) -> bool {
        (self.stacks.get(&s)).is_some_and(|st| st.done.iter().any(|e| e.undo.contains(undo)))
    }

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

    fn remove_unsent(&mut self, i: usize) -> Option<(Carried, bool)> {
        let (_, _, k) = self.unsent.remove(i)?;
        let partly = if self.waits(&k) {
            self.partly_written.contains(&k)
        } else {
            self.partly_written.remove(&k)
        };
        Some((k, partly))
    }

    fn waits(&self, k: &Carried) -> bool {
        self.unsent.iter().any(|(_, _, c)| c == k)
    }

    pub fn wrote(&mut self, req: u64, token: Token) {
        if let Some((k, _)) = self.take_unsent(token) {
            if self.waits(&k) {
                self.partly_written.insert(k.clone());
            }
            self.in_flight.insert(req, k);
        }
    }

    pub fn answered(&mut self, req: u64, refused: bool) -> Option<Carried> {
        let k = self.arrived(req)?;
        Some(self.settle(k, refused))
    }

    pub fn answered_unsent(&mut self, call: &Call, refused: bool) -> Option<Carried> {
        let i = self.unsent.iter().rposition(|(_, c, _)| c == call)?;
        let (k, _) = self.remove_unsent(i)?;
        Some(self.settle(k, refused))
    }

    fn settle(&mut self, k: Carried, refused: bool) -> Carried {
        if refused {
            self.refuse(&k);
        }
        k
    }

    pub fn refuse(&mut self, k: &Carried) {
        if k.kind == Kind::Step {
            self.refused = self.step_name(k.entry);
        }
        self.drop_entry(k.entry);
    }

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

    pub fn take_refused(&mut self) -> Option<String> {
        self.refused.take()
    }

    pub fn entry_of(&self, req: u64) -> Option<u64> {
        self.in_flight.get(&req).map(|k| k.entry)
    }

    pub fn entry_waiting(&self, token: Token) -> Option<u64> {
        let mut unsent = self.unsent.iter();
        unsent.find(|(t, ..)| *t == token).map(|(.., k)| k.entry)
    }

    pub fn entry(&self, id: u64) -> Option<&Entry> {
        let mut all = (self.stacks.values()).flat_map(|st| st.done.iter().chain(&st.undone));
        all.find(|e| e.id == id)
    }

    pub fn goes_again(&mut self, req: u64) {
        self.arrived(req);
    }

    pub fn waits_again(&mut self, token: Token) {
        self.take_unsent(token);
    }

    pub fn lost(&mut self, req: u64) {
        if let Some(k) = self.arrived(req) {
            self.give_up(k);
        }
    }

    pub fn never_written(&mut self, req: u64) {
        if let Some((k, partly)) = self.take_in_flight(req) {
            self.not_written(k, partly);
        }
    }

    fn take_in_flight(&mut self, req: u64) -> Option<(Carried, bool)> {
        let k = self.in_flight.remove(&req)?;
        let partly = match self.in_flight.values().any(|c| *c == k) {
            true => self.partly_arrived.contains(&k),
            false => self.partly_arrived.remove(&k),
        };
        Some((k, partly))
    }

    fn arrived(&mut self, req: u64) -> Option<Carried> {
        let (k, _) = self.take_in_flight(req)?;
        if self.in_flight.values().any(|c| *c == k) {
            self.partly_arrived.insert(k.clone());
        }
        Some(k)
    }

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

    pub fn skipped(&mut self, token: Token) {
        if let Some((k, _)) = self.take_unsent(token) {
            self.give_up(k);
        }
    }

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

    pub fn unsettled(&self, s: Surface) -> bool {
        self.lost.iter().any(|(of, _)| *of == s)
    }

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
            }
        }
    }

    pub fn sent_as(&mut self, req: u64, new: u64) {
        let carried = self.in_flight.remove(&req);
        self.in_flight.extend(carried.map(|k| (new, k)));
    }

    pub fn drop_in_flight(&mut self) {
        self.drop_in_flight_but(&[]);
    }

    pub fn drop_in_flight_but(&mut self, still: &[(u64, &Call)]) {
        let is_lost = |req: &u64| still.iter().all(|(id, _)| id != req);
        let lost = self.in_flight.extract_if(|req, _| is_lost(req));
        let lost: Vec<Carried> = lost.map(|(_, k)| k).collect();
        let goes_on = |k: &Carried| self.in_flight.values().any(|c| c == k);
        self.partly_arrived.retain(goes_on);
        for k in lost {
            self.give_up(k);
        }
        while let Some((k, partly)) = self.remove_unsent(0) {
            self.not_written(k, partly);
        }
    }

    pub fn drop_entry(&mut self, id: u64) {
        for st in self.stacks.values_mut() {
            st.done.retain(|e| e.id != id);
            st.undone.retain(|e| e.id != id);
        }
    }

    pub fn next(&self, s: Surface, back: bool) -> Option<&Entry> {
        let st = self.stacks.get(&s)?;
        if back {
            st.done.last()
        } else {
            st.undone.last()
        }
    }

    pub fn undo(&mut self, s: Surface) -> Option<&Entry> {
        let st = self.stacks.get_mut(&s)?;
        let e = st.done.pop()?;
        st.undone.push(e);
        st.undone.last()
    }

    pub fn redo(&mut self, s: Surface) -> Option<&Entry> {
        let st = self.stacks.get_mut(&s)?;
        let e = st.undone.pop()?;
        st.done.push(e);
        st.done.last()
    }

    pub fn entry_mut(&mut self, id: u64) -> Option<&mut Entry> {
        let stacks = self.stacks.values_mut();
        let mut all = stacks.flat_map(|st| st.done.iter_mut().chain(&mut st.undone));
        all.find(|e| e.id == id)
    }

    pub fn amend(&mut self, id: u64, undo: Vec<Call>) {
        if let Some(e) = self.entry_mut(id) {
            e.undo = undo;
        }
    }

    pub fn rename(&mut self, id: u64, label: &str) {
        if let Some(e) = self.entry_mut(id) {
            e.label = label.into();
        }
    }

    pub fn change_card_again(&mut self, card: ViewId, since: u64, mut now: ViewItem) -> Vec<Call> {
        let mut again = vec![];
        for e in self.stacks.values_mut().flat_map(|st| &mut st.done) {
            if e.id >= since
                && let Some(from) = item_in(&mut e.undo, card)
                && let Some(to) = item_in(&mut e.redo, card)
            {
                *to = merge_item(&now, from, to);
                *from = std::mem::replace(&mut now, to.clone());
                again.push((e.id, item_call(card, now.clone())));
            }
        }
        for (entry, call) in &again {
            self.hand_out(*entry, Kind::ActionAgain, None, std::slice::from_ref(call));
        }
        again.into_iter().map(|(_, call)| call).collect()
    }

    pub fn drop_card_changes(&mut self, card: ViewId, since: u64) {
        for st in self.stacks.values_mut() {
            (st.done).retain_mut(|e| e.id < since || item_in(&mut e.redo, card).is_none());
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
