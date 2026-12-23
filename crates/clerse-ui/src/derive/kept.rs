//! Chat windows kept from one derive to the next: what the daemon says of one chat makes only that
//! chat's windows anew. A chat goes with its section: its branches, the counters on its messages and
//! what `/clear` cut loose from it read each other.
//!
//! A window is kept when nothing it is made of changed: its messages (nothing touched its chat), the
//! time (each text that says one says until when it holds, [`Clock`]) and the little it reads from
//! outside its chat ([`Outside`]). Whatever is not known to be a change of one chat makes all of
//! them anew ([`Scope::All`]). A drag derives on every frame: looking for what changed builds nothing,
//! what is remembered is written only when it is another. In tests each derive that keeps windows is compared with a whole one.

use super::*;
use clerse_protocol::AccountId;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::collections::hash_map::Entry;
use std::rc::Rc;

/// The chats a derive makes the windows of anew.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    All,
    /// Those these messages are in, and the windows with a time to say.
    Chats(BTreeSet<NodeId>),
}

/// The time a scene is made at. What says a time asks here, so the clock knows how long all that was
/// said holds.
pub(super) struct Clock {
    now_ms: i64,
    until: Cell<i64>,
}

const MINUTE: i64 = 60_000;

impl Clock {
    pub(super) fn at(now_ms: i64) -> Self {
        Clock {
            now_ms,
            until: Cell::new(i64::MAX),
        }
    }

    /// Until when what was said since the last call holds.
    fn take_until(&self) -> i64 {
        self.until.replace(i64::MAX)
    }

    fn holds_until(&self, at: i64) {
        self.until.set(self.until.get().min(at));
    }

    /// The time since `start`, in whole `step`s.
    fn steps(&self, start: i64, step: i64) -> i64 {
        let gone = (self.now_ms - start).max(0) / step;
        self.holds_until(start + (gone + 1) * step);
        gone
    }

    /// "12s", "1m 4s" since `start`.
    pub(super) fn ran(&self, start: i64) -> String {
        format_duration(self.steps(start, 1000) * 1000)
    }

    pub(super) fn minutes_since(&self, start: i64) -> i64 {
        self.steps(start, MINUTE)
    }

    /// Seconds to `deadline`, the last one begun counted whole.
    pub(super) fn seconds_to(&self, deadline: i64) -> u32 {
        let left = ((deadline - self.now_ms).max(0) as u64).div_ceil(1000);
        if left > 0 {
            self.holds_until(deadline - (left as i64 - 1) * 1000);
        }
        left as u32
    }

    /// [`relative_time`].
    pub(super) fn ago(&self, at: i64) -> String {
        match (self.now_ms - at).max(0) / MINUTE {
            0..60 => _ = self.steps(at, MINUTE),
            60..1440 => _ = self.steps(at, 60 * MINUTE),
            1440..2880 => self.holds_until(at + 2880 * MINUTE),
            _ => {} // a date
        }
        relative_time(at, self.now_ms)
    }

    /// [`is_old`].
    pub(super) fn old(&self, at: i64) -> bool {
        let old = is_old(at, self.now_ms);
        if !old {
            self.holds_until(at + OLD_MS + 1);
        }
        old
    }

    pub(super) fn now_ms(&self) -> i64 {
        self.now_ms
    }
}

/// What a chat's windows read that is not in that chat.
#[derive(Debug, Clone)]
struct Outside {
    project: Option<ProjectId>,
    front: Option<String>,
    question: usize,
    /// The model of each account's newest reply.
    said_model: Vec<(AccountId, String)>,
    /// How many tokens a chat of each model holds ([`newest_context`]).
    sizes: BTreeMap<String, u64>,
}

impl Outside {
    fn of(model: &Model) -> Self {
        let said = said_models(model).into_iter();
        let mut sizes = BTreeMap::new();
        for u in model.context.values() {
            if !sizes.contains_key(&u.model)
                && let Some(newest) = newest_context(model, &u.model)
            {
                sizes.insert(u.model.clone(), newest.max_tokens);
            }
        }
        Outside {
            project: model.project,
            front: model.front_request().map(str::to_string),
            question: model.question_index(),
            said_model: said.map(|(a, m)| (a, m.to_string())).collect(),
            sizes,
        }
    }

    /// It is what [`Self::of`] would make now.
    fn holds(&self, model: &Model) -> bool {
        let said = || (model.nodes.iter().rev()).filter(|n| n.content.model.is_some());
        let newest = |a: AccountId| said().find(|n| n.account_id == a)?.content.model.as_deref();
        self.project == model.project
            && self.front.as_deref() == model.front_request()
            && self.question == model.question_index()
            && (self.said_model.iter()).all(|(a, m)| newest(*a) == Some(m))
            && said().all(|n| self.said_model.iter().any(|(a, _)| *a == n.account_id))
            && (self.sizes.iter())
                .all(|(on, size)| newest_context(model, on).map(|u| u.max_tokens) == Some(*size))
            && (model.context.values()).all(|u| self.sizes.contains_key(&u.model))
    }
}

/// A chat window or branch window, and what it adds to the maps of [`Derived`].
#[derive(Debug, Clone)]
pub(super) struct Made {
    pub(super) win: Win,
    /// The message each of its items shows.
    pub(super) nodes: Vec<NodeId>,
    pub(super) requests: Vec<(usize, String)>,
    pub(super) counters: Vec<(usize, Vec<NodeId>)>,
    pub(super) title_key: Option<TitleKey>,
    pub(super) daemon: Option<DaemonWindow>,
}

impl Made {
    fn show(&self, d: &mut Derived) -> Win {
        let id = self.win.id;
        let nodes = self.nodes.iter().enumerate();
        d.node_of_item.extend(nodes.map(|(i, n)| ((id, i), *n)));
        let requests = self.requests.iter().cloned();
        d.request_of_item
            .extend(requests.map(|(i, r)| ((id, i), r)));
        let counters = self.counters.iter().cloned();
        d.counters_of.extend(counters.map(|(i, on)| ((id, i), on)));
        (d.title_key).extend(self.title_key.clone().map(|k| (id, k)));
        d.daemon_window.extend(self.daemon.map(|w| (id, w)));
        self.win.clone()
    }
}

/// What a window was made of, besides the messages.
#[derive(Debug, Clone)]
struct Basis {
    /// The messages it shows, as in [`Stretch`], by id.
    line: Vec<(NodeId, Vec<NodeId>, Option<NodeId>)>,
    around: Around,
}

#[derive(Debug, Clone, PartialEq)]
struct Around {
    /// The chat of the section it stands in.
    section: NodeId,
    /// [`Ctx::cut_from_branch`]: that is another chat.
    cut_from_branch: Option<bool>,
    /// The selected window says the mode of the keys.
    keys: Option<Mode>,
}

fn ids<'a>(s: &'a Stretch, nodes: &'a [Node]) -> impl Iterator<Item = NodeId> + 'a {
    s.nodes.iter().map(|&i| nodes[i].id)
}

impl Basis {
    fn of(line: &[Stretch], around: Around, nodes: &[Node]) -> Self {
        let line = line.iter();
        Basis {
            line: line
                .map(|s| (s.head, ids(s, nodes).collect(), s.instead_of))
                .collect(),
            around,
        }
    }

    /// It is what [`Self::of`] would make of these.
    fn holds(&self, line: &[Stretch], around: &Around, nodes: &[Node]) -> bool {
        self.around == *around
            && self.line.len() == line.len()
            && (self.line.iter().zip(line)).all(|((head, shows, instead_of), s)| {
                *head == s.head
                    && *instead_of == s.instead_of
                    && shows.iter().copied().eq(ids(s, nodes))
            })
    }
}

#[derive(Debug, Clone)]
struct Kept {
    made: Made,
    basis: Basis,
    /// The times at which what it says of the time is right.
    holds: std::ops::Range<i64>,
    /// The last derive had it.
    shown: bool,
}

/// The threads of the open chats and those of the closed ones (`chat.canvas`).
#[derive(Debug)]
pub(super) struct Found {
    pub(super) open: Threads,
    pub(super) closed: Vec<Thread>,
}

impl Found {
    fn new(nodes: &[Node]) -> Self {
        let mut open = thread_map(nodes);
        let heads = nodes.iter().filter(|n| n.content.off_canvas);
        let heads: HashSet<NodeId> = heads.map(|n| n.id).collect();
        // In tree order: what a head hangs off is in an earlier thread, of the same chat.
        let mut off: HashSet<NodeId> = HashSet::new();
        let (closed, list) = open.list.into_iter().partition(|t: &Thread| {
            let closed = (t.from).map_or(heads.contains(&t.head), |from| off.contains(&from));
            if closed {
                off.extend(t.nodes.iter().map(|&i| nodes[i].id));
            }
            closed
        });
        open.list = list;
        Found { open, closed }
    }
}

/// The windows of the last derive.
#[derive(Debug, Clone, Default)]
pub struct Windows {
    kept: RefCell<(Option<Outside>, HashMap<WinId, Kept>)>,
    /// The threads, and the messages they were found in.
    threads: RefCell<Option<(Vec<Shape>, Rc<Found>)>>,
}

/// A cache says nothing about the state it is in.
impl PartialEq for Windows {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The windows of one derive as they are made: those that can be are taken from the last one.
pub(super) struct Making<'a> {
    cache: &'a Windows,
    outside: Outside,
    /// The chats (of sections) whose windows are made anew; `None`: all.
    touched: Option<HashSet<NodeId>>,
    kept: HashMap<WinId, Kept>,
}

impl Windows {
    /// The threads: the last ones, while no message came, went or moved.
    pub(super) fn threads(&self, nodes: &[Node]) -> Rc<Found> {
        let shapes = || nodes.iter().map(Shape::of);
        let mut last = self.threads.borrow_mut();
        match &*last {
            Some((of, found)) if shapes().eq(of.iter().copied()) => found.clone(),
            _ => {
                let found = Rc::new(Found::new(nodes));
                *last = Some((shapes().collect(), found.clone()));
                found
            }
        }
    }

    pub(super) fn making(&self, ctx: &Ctx, touched: Option<HashSet<NodeId>>) -> Making<'_> {
        let (outside, mut kept) = self.kept.take();
        let same = outside.filter(|o| o.holds(ctx.model));
        kept.values_mut().for_each(|k| k.shown = false);
        Making {
            cache: self,
            touched: touched.filter(|_| same.is_some()),
            outside: same.unwrap_or_else(|| Outside::of(ctx.model)),
            kept,
        }
    }
}

impl Making<'_> {
    /// The window of thread `head` (`None`: the empty workspace's), in the section of chat `section`.
    pub(super) fn window(
        &mut self,
        ctx: &Ctx,
        d: &mut Derived,
        head: Option<NodeId>,
        section: NodeId,
    ) -> Win {
        let Some(head) = head else {
            return thread_win(ctx, None).show(d);
        };
        let id = head as WinId;
        let nodes = &ctx.model.nodes[..];
        let line = ctx.lines.get(&head).map_or(&[][..], Vec::as_slice);
        let around = Around {
            section,
            cut_from_branch: (ctx.index.get(&head)).and_then(|&i| ctx.cut_from_branch(&nodes[i])),
            keys: (ctx.selected_win == Some(id)).then_some(ctx.model.mode),
        };
        let now = ctx.clock.now_ms();
        let make = || {
            ctx.clock.take_until();
            let made = thread_win(ctx, Some(head));
            (made, now..ctx.clock.take_until())
        };
        let kept = match self.kept.entry(id) {
            Entry::Occupied(was) => {
                let was = was.into_mut();
                let untouched = (self.touched.as_ref()).is_some_and(|t| !t.contains(&section));
                let same = was.basis.holds(line, &around, nodes);
                if !(untouched && same && was.holds.contains(&now)) {
                    (was.made, was.holds) = make();
                }
                if !same {
                    was.basis = Basis::of(line, around, nodes);
                }
                was.shown = true;
                was
            }
            Entry::Vacant(new) => {
                let (made, holds) = make();
                new.insert(Kept {
                    made,
                    basis: Basis::of(line, around, nodes),
                    holds,
                    shown: true,
                })
            }
        };
        kept.made.show(d)
    }

    /// All are made: they are what the next derive has.
    pub(super) fn done(mut self) {
        self.kept.retain(|_, k| k.shown);
        self.cache.kept.replace((Some(self.outside), self.kept));
    }
}

/// `d`, made with windows of the derive before, is what a whole derive makes.
#[cfg(test)]
pub(crate) fn assert_whole(d: &Derived, model: &Model, ui: &UiState, now_ms: i64) {
    let work = WORK.get();
    // The app does none of this: it is not in what the performance gate counts.
    crate::app::allocs::uncounted(|| {
        let ui = UiState {
            windows: Default::default(),
            ..ui.clone()
        };
        let whole = derive_scene(model, &ui, now_ms, &Scope::All);
        for (a, b) in d.scene.windows.iter().zip(&whole.scene.windows) {
            assert_eq!(a, b, "a kept window is not what it would be now");
        }
        assert_eq!(*d, whole);
    });
    WORK.set(work);
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    type Says = fn(&Clock, i64) -> String;

    proptest! {
        /// What the clock says stays until the time it names, and is something else then.
        #[test]
        fn a_time_holds_until_the_clock_says(
            at in 0..4_000_000_000i64,
            gone in prop_oneof![-5000..5000i64, 0..4_000_000i64, 0..200_000_000i64],
            part in 0.0..1.0f64,
        ) {
            let all: [Says; 5] = [
                |c, t| c.ran(t),
                |c, t| c.minutes_since(t).to_string(),
                |c, t| c.seconds_to(t).to_string(),
                |c, t| c.ago(t),
                |c, t| c.old(t).to_string(),
            ];
            for says in all {
                let now = at + gone;
                let clock = Clock::at(now);
                let said = says(&clock, at);
                let until = clock.take_until();
                prop_assert!(until > now);
                let last = until.min(now + 400_000_000);
                let between = now + ((last - 1 - now) as f64 * part) as i64;
                for t in [between, last - 1] {
                    prop_assert_eq!(&says(&Clock::at(t), at), &said);
                }
                if until < i64::MAX {
                    prop_assert_ne!(&says(&Clock::at(until), at), &said);
                }
            }
        }
    }
}
