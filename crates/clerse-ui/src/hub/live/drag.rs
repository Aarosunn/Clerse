use super::*;

pub(super) fn draggable(cx: &Ctx) -> bool {
    cx.s.layer == Layer::None && cx.view != HomeView::Archive
}

pub(super) fn start(st: &mut MenuState, live: &Live, row: usize) {
    let cx = Ctx::new(live, st);
    let pressed = cx.shown.get(row).copied().filter(|_| draggable(&cx));
    let set = pressed.map(|i| {
        let picked = cx.picked();
        let set = if picked.contains(&i) { picked } else { vec![i] };
        set.iter().map(|&j| cx.all[j].p.id).collect()
    });
    drop(cx);
    st.drag = set;
}

pub(super) fn drop_on(st: &mut MenuState, live: &Live, to: usize) -> Option<Action> {
    let dragged = st.drag.take()?;
    let target = live.collections.get(to)?;
    let cx = Ctx::new(live, st);
    let moving: Vec<(ProjectId, CollectionId)> = cx
        .listed(|_, id| dragged.contains(&id))
        .into_iter()
        .map(|i| cx.all[i].p)
        .map(|p| (p.id, p.collection_id))
        .collect();
    drop(cx);
    let (stay, moving): (Vec<_>, Vec<_>) = moving.into_iter().partition(|&(_, c)| c == target.id);
    if moving.is_empty() {
        if !stay.is_empty() {
            st.say(format!("Already in {}", target.name));
        }
        return None;
    }
    let before = Picks::of(st);
    st.cut.retain(|id| !moving.iter().any(|&(m, _)| m == *id));
    let action = move_to(st, live, &moving, target.id, &target.name);
    Some(remember(st, before, action))
}
