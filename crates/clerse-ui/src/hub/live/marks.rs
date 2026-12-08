//! Yazi-style marking on the list (hub-spec 4, menu.js 252-292): `space` marks, `v` marks a
//! range, `x` cuts, `p` pastes into a collection, `d d` archives the marked set.
//!
//! Marks and the cut hold canvases by id (menu.js holds the objects), so they outlive a filter,
//! a change of location and a re-sort of the live list. A canvas counts only while it is listed
//! and not archived: one archived meanwhile (another window, a redo) drops out of every count
//! and target, and comes back marked if it comes back. The range is held by the canvas it
//! started on and runs to the cursor in the list on screen; it belongs to that list, so going
//! to another location ends it (its rows stay marked, as Esc and a second `v` leave them).

use super::*;
use clerse_protocol::ProjectPatch;

impl Ctx<'_> {
    /// The cursor row, if the list shows it (the cursor can rest on a canvas a filter hides).
    pub(super) fn cursor_row(&self) -> Option<usize> {
        self.sel.filter(|i| self.shown.contains(i))
    }

    /// The live range's rows, from where it started to the cursor in `shown`, inclusive. A start
    /// the list no longer shows (filtered out, archived meanwhile) reads as the cursor row.
    fn range_rows(&self) -> &[usize] {
        let at = |i: usize| self.shown.iter().position(|&j| j == i);
        let (Some(start), Some(cur)) = (self.s.range, self.cursor_row().and_then(at)) else {
            return &[];
        };
        let from = (self.shown.iter())
            .position(|&i| self.all[i].p.id == start)
            .unwrap_or(cur);
        &self.shown[from.min(cur)..=from.max(cur)]
    }

    /// What is picked (menu.js `picked`): the marks and the live range, as indices into `all`,
    /// newest first.
    pub(super) fn picked(&self) -> Vec<usize> {
        let range = self.range_rows();
        self.listed(|i, id| range.contains(&i) || self.s.marked.contains(&id))
    }

    /// What `x` and `d d` act on (menu.js `targets`): the picked canvases, else the cursor row.
    pub(super) fn targets(&self) -> Vec<usize> {
        let picked = self.picked();
        if picked.is_empty() {
            self.cursor_row().into_iter().collect()
        } else {
            picked
        }
    }

    /// The cut canvases, newest first.
    pub(super) fn cut_rows(&self) -> Vec<usize> {
        self.listed(|_, id| self.s.cut.contains(&id))
    }

    /// The canvases that are not archived and pass `keep(index, id)`, newest first.
    pub(super) fn listed(&self, keep: impl Fn(usize, ProjectId) -> bool) -> Vec<usize> {
        (0..self.all.len())
            .filter(|&i| self.all[i].p.state.is_active() && keep(i, self.all[i].p.id))
            .collect()
    }
}

/// The status bar's extras (menu.js `status`): "Range" while one is live, how many are picked,
/// how many are cut, joined by " · ".
pub(super) fn extras(cx: &Ctx) -> String {
    let (picked, cut) = (cx.picked().len(), cx.cut_rows().len());
    [
        cx.s.range.is_some().then(|| s("Range")),
        (picked > 0).then(|| format!("{picked} marked")),
        (cut > 0).then(|| format!("{cut} cut")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// `space`: mark the cursor row, or unmark it, then the cursor steps down (clamped).
pub(super) fn toggle_mark(st: &mut MenuState, live: &Live) {
    let cx = Ctx::new(live, st);
    let Some(id) = cx.cursor_row().map(|i| cx.all[i].p.id) else {
        return;
    };
    drop(cx);
    if !st.marked.remove(&id) {
        st.marked.insert(id);
    }
    step(st, live, 1);
}

/// `v`: start a range at the cursor row, or end the live one.
pub(super) fn range_key(st: &mut MenuState, live: &Live) {
    if st.range.is_some() {
        end_range(st, live);
        return;
    }
    let cx = Ctx::new(live, st);
    let start = cx.cursor_row().map(|i| cx.all[i].p.id);
    drop(cx);
    st.range = start;
}

/// End the live range, its rows joining the marks: a second `v`, Esc, another location.
pub(super) fn end_range(st: &mut MenuState, live: &Live) {
    if st.range.is_none() {
        return;
    }
    let cx = Ctx::new(live, st);
    let rows: Vec<ProjectId> = cx.range_rows().iter().map(|&i| cx.all[i].p.id).collect();
    drop(cx);
    st.marked.extend(rows);
    st.range = None;
}

/// Esc's middle step: something is picked or cut (what the status bar counts).
pub(super) fn has_picks(st: &MenuState, live: &Live) -> bool {
    let cx = Ctx::new(live, st);
    !cx.picked().is_empty() || !cx.cut_rows().is_empty()
}

/// `x`: the targets become the cut, in place of the last one; marks and the range end. Nothing
/// moves until `p`.
pub(super) fn cut_targets(st: &mut MenuState, live: &Live) {
    let cx = Ctx::new(live, st);
    let ids: BTreeSet<ProjectId> = cx.targets().iter().map(|&i| cx.all[i].p.id).collect();
    drop(cx);
    if ids.is_empty() {
        return;
    }
    st.say(format!(
        "Cut {}: go to a collection and press p",
        canvases(ids.len())
    ));
    st.cut = ids;
    st.marked.clear();
    st.range = None;
}

/// `p` into collection `c` (menu.js `paste`): the cut canvases not in it already move there,
/// and the cut is used up. An empty cut, or one wholly in `c`, only says so (the cut stays).
pub(super) fn paste(st: &mut MenuState, live: &Live, c: CollectionId) -> Option<Action> {
    let name = live.collections.iter().find(|x| x.id == c)?.name.clone();
    let cx = Ctx::new(live, st);
    let cut = cx.cut_rows();
    let moving: Vec<(ProjectId, CollectionId)> = (cut.iter())
        .map(|&i| cx.all[i].p)
        .filter(|p| p.collection_id != c)
        .map(|p| (p.id, p.collection_id))
        .collect();
    drop(cx);
    if cut.is_empty() {
        st.say("Nothing cut: x cuts the marked canvases");
        return None;
    }
    if moving.is_empty() {
        st.say(format!("Already in {name}"));
        return None;
    }
    let before = Picks::of(st);
    st.cut.clear();
    let action = move_to(st, live, &moving, c, &name);
    remember(st, before, action)
}

/// The marks, the range and the cut as they were before a move or an archive took them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picks {
    marked: BTreeSet<ProjectId>,
    range: Option<ProjectId>,
    cut: BTreeSet<ProjectId>,
}

impl Picks {
    pub(super) fn of(st: &MenuState) -> Self {
        Self {
            marked: st.marked.clone(),
            range: st.range,
            cut: st.cut.clone(),
        }
    }
}

/// A move or an archive says what it did and clears the marks and the cut before the daemon
/// answers; `before` is kept with the call it sent, to give them back if the daemon refuses
/// ([`update_refused`]).
pub(super) fn remember(st: &mut MenuState, before: Picks, action: Action) -> Option<Action> {
    if let Action::Do { redo, .. } = &action
        && let [call] = &redo[..]
    {
        st.taken = Some((call.clone(), before));
    }
    Some(action)
}

/// The daemon answered the `project.update_many` that took the marks and the cut: they stay
/// cleared.
pub fn update_answered(st: &mut MenuState, call: &Call) {
    st.taken.take_if(|(sent, _)| sent == call);
}

/// The daemon refused (or never got) the `project.update_many` that took the marks and the cut:
/// nothing moved, so they come back. The caller says the error, replacing "Moved ...".
pub fn update_refused(st: &mut MenuState, call: &Call) {
    if let Some((_, before)) = st.taken.take_if(|(sent, _)| sent == call) {
        st.marked = before.marked;
        st.range = before.range;
        st.cut = before.cut;
    }
}

/// Move canvases, each given with the collection it is in, to collection `c` named `name`
/// (menu.js `moveTo`): one undoable `project.update_many` whose undo puts each back where it
/// was. Marks and the range end. Moved out of the collection on screen, the cursor goes on as
/// `d d` sends it.
pub(super) fn move_to(
    st: &mut MenuState,
    live: &Live,
    moving: &[(ProjectId, CollectionId)],
    c: CollectionId,
    name: &str,
) -> Action {
    let ids: Vec<ProjectId> = moving.iter().map(|&(id, _)| id).collect();
    let cx = Ctx::new(live, st);
    let leaves = matches!(cx.view, HomeView::Collection(v) if v != c);
    let cursor = leaves.then(|| cursor_after(&cx, &ids));
    drop(cx);
    if let Some((ws, next)) = cursor {
        st.ws = ws;
        st.ws_next = next;
    }
    st.marked.clear();
    st.range = None;
    let n = canvases(moving.len());
    st.say(format!("Moved {n} to {name}"));
    let to = |(id, to): (ProjectId, CollectionId)| ProjectPatch {
        project_id: id,
        collection_id: Some(to),
        state: None,
    };
    Action::Do {
        label: format!("move {n} to {name}"),
        undo: vec![Call::ProjectUpdateMany {
            updates: moving.iter().map(|&m| to(m)).collect(),
        }],
        redo: vec![Call::ProjectUpdateMany {
            updates: ids.iter().map(|&id| to((id, c))).collect(),
        }],
    }
}

/// `d d` (menu.js `archiveMany`): archive the targets, all but the running or waiting ones (a
/// running chat keeps its canvas out of Archive; busy is what the status pill shows, [`Busy`]).
/// With every target busy nothing changes, the marks included. Otherwise one undoable
/// `project.update_many` archives the rest, whose undo makes each what it was (Recent lists by
/// last activity, so each returns to its place); marks and the range end and the archived leave
/// the cut. Nothing for an empty list.
pub(super) fn archive_targets(st: &mut MenuState, live: &Live) -> Option<Action> {
    let cx = Ctx::new(live, st);
    if cx.shown.is_empty() {
        return None;
    }
    let (ok, busy): (Vec<usize>, Vec<usize>) =
        (cx.targets().into_iter()).partition(|&i| cx.all[i].busy.is_none());
    if ok.is_empty() {
        drop(cx);
        st.say("Chat is running, can't archive");
        return None;
    }
    let set = |i: usize, state| ProjectPatch {
        project_id: cx.all[i].p.id,
        collection_id: None,
        state: Some(state),
    };
    let undo = ok.iter().map(|&i| set(i, cx.all[i].p.state)).collect();
    let redo = ok.iter().map(|&i| set(i, ItemState::Archived)).collect();
    let ids: Vec<ProjectId> = ok.iter().map(|&i| cx.all[i].p.id).collect();
    let (ws, next) = cursor_after(&cx, &ids);
    drop(cx);
    let before = Picks::of(st);
    st.ws = ws;
    st.ws_next = next;
    st.marked.clear();
    st.range = None;
    st.cut.retain(|id| !ids.contains(id));
    let n = canvases(ids.len());
    st.say(match busy.len() {
        0 => format!("Archived {n}"),
        k => format!("Archived {n}, {k} running kept"),
    });
    remember(
        st,
        before,
        Action::Do {
            label: format!("archive {n}"),
            undo: vec![Call::ProjectUpdateMany { updates: undo }],
            redo: vec![Call::ProjectUpdateMany { updates: redo }],
        },
    )
}

/// The cursor's canvas, pinned, and where the cursor goes once the canvases `leaving` leave the
/// list: the next row that stays, else the nearest one before. (menu.js keeps the cursor's row
/// number instead, so its cursor jumps to another canvas unless its own row was archived; here
/// the cursor keeps its canvas.)
fn cursor_after(cx: &Ctx, leaving: &[ProjectId]) -> (Option<ProjectId>, Option<ProjectId>) {
    let id = |i: usize| cx.all[i].p.id;
    let next = cx.cursor_row().and_then(|sel| {
        let at = cx.shown.iter().position(|&i| i == sel)?;
        let stays = |i: &&usize| !leaving.contains(&id(**i));
        (cx.shown[at + 1..].iter().find(stays))
            .or_else(|| cx.shown[..at].iter().rev().find(stays))
            .map(|&i| id(i))
    });
    (cx.ws().map(|w| w.p.id), next)
}
