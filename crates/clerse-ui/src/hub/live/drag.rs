//! Dragging list rows onto a sidebar collection (hub-spec 5, menu.js 1186-1211).
//!
//! The view starts a drag from a row ([`Click::DragStart`]) and reports its drop on a collection
//! row ([`Click::Drop`]); between them the model holds the dragged canvases by id, so a re-sort
//! of the live list mid-drag cannot change what moves. A drop is a paste of those canvases: the
//! same move as `p` ([`move_to`]), so it is one undo entry.

use super::*;

/// Rows drag on Recent and a collection's list, never on Archive, and not under a sheet.
pub(super) fn draggable(cx: &Ctx) -> bool {
    cx.s.screen == MenuScreen::Home && cx.s.layer == Layer::None && cx.view != HomeView::Archive
}

/// A drag starts on list row `row`: it takes the picked canvases when that row is one of them,
/// else that canvas alone (menu.js `dragstart`). A drag from where rows do not drag takes none.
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

/// The drag ends on collection row `to` of the sidebar: the dragged canvases that are not in
/// it move there and leave the cut (menu.js `drop`); all of them already in it only says so.
/// Marks and the range end with a move. A drop with no drag, or on a collection the list lacks,
/// does nothing.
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
    remember(st, before, action)
}
