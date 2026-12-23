use super::*;
use clerse_protocol::ProjectPatch;

impl Ctx<'_> {
    pub(super) fn cursor_row(&self) -> Option<usize> {
        self.sel.filter(|i| self.shown.contains(i))
    }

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

    pub(super) fn picked(&self) -> Vec<usize> {
        let range = self.range_rows();
        self.listed(|i, id| range.contains(&i) || self.s.marked.contains(&id))
    }

    pub(super) fn targets(&self) -> Vec<usize> {
        let picked = self.picked();
        if picked.is_empty() {
            self.cursor_row().into_iter().collect()
        } else {
            picked
        }
    }

    pub(super) fn cut_rows(&self) -> Vec<usize> {
        self.listed(|_, id| self.s.cut.contains(&id))
    }

    pub(super) fn listed(&self, keep: impl Fn(usize, ProjectId) -> bool) -> Vec<usize> {
        (0..self.all.len())
            .filter(|&i| self.all[i].p.state.is_active() && keep(i, self.all[i].p.id))
            .collect()
    }
}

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

pub(super) fn has_picks(st: &MenuState, live: &Live) -> bool {
    let cx = Ctx::new(live, st);
    !cx.picked().is_empty() || !cx.cut_rows().is_empty()
}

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

pub(super) fn remember(st: &mut MenuState, before: Picks, action: Action) -> Option<Action> {
    if let Action::Do { redo, .. } = &action
        && let [call] = &redo[..]
    {
        st.taken = Some((call.clone(), before));
    }
    Some(action)
}

pub fn update_answered(st: &mut MenuState, call: &Call) {
    st.taken.take_if(|(sent, _)| sent == call);
}

pub fn update_refused(st: &mut MenuState, call: &Call) {
    if let Some((_, before)) = st.taken.take_if(|(sent, _)| sent == call) {
        st.marked = before.marked;
        st.range = before.range;
        st.cut = before.cut;
    }
}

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
