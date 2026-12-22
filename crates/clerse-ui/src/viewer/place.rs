//! Where a card sits (UX page `cardOut`, `cardIn`, `looseDrag`): in its chat's Views
//! window, or loose on the canvas at the rect its View stores (`View::place`, one source of
//! truth). A loose card is unlinked; a card that tiles again, or goes into another chat's section
//! ([`cross`]), is linked to the chat of that section. Each move is
//! one `view.update` and one undo step. Pure: no gpui.

use clerse_protocol::{Call, NodeId, ViewId, ViewPlace};

use crate::canvas::scene::Rect;
use crate::state::Model;

/// The least a card pulled out of its window gets (`cardOut`: 420 x 300).
pub const LOOSE_MIN: (f32, f32) = (420., 300.);
/// A new loose card's width and its height bounds (`vwSize`: 460 x min(max(320, chat h), 460)).
pub const LOOSE_W: f32 = 460.;
const LOOSE_H: (f32, f32) = (320., 460.);

/// A loose card's size beside a chat `chat_h` tall (`vwSize`); a double-click on its edge puts
/// it back.
pub fn loose_size(chat_h: f32) -> (f32, f32) {
    (LOOSE_W, chat_h.clamp(LOOSE_H.0, LOOSE_H.1))
}

/// `r` as a View's place.
pub fn place_of(r: Rect) -> ViewPlace {
    ViewPlace {
        x: f64::from(r.x),
        y: f64::from(r.y),
        w: f64::from(r.w),
        h: f64::from(r.h),
    }
}

/// A `view.update` that only moves View `id`: `place` (loose there) or `None` (tile it), and
/// links it to `link` or unlinks it.
fn update(id: ViewId, place: Option<ViewPlace>, link: Option<NodeId>) -> Call {
    Call::ViewUpdate {
        view_id: id,
        state: None,
        item: None,
        linked_id: link,
        unlink: link.is_none(),
        place,
        tile: place.is_none(),
    }
}

/// The calls that take View `id` back from `to`, and there (`None`: into its chat's Views window,
/// linked to `chat`; `Some`: loose there, unlinked when it leaves the window, its link kept when
/// it only moves). `None` when the View is gone or already there.
pub fn step(
    model: &Model,
    id: ViewId,
    to: Option<Rect>,
    chat: NodeId,
) -> Option<(Vec<Call>, Vec<Call>)> {
    let v = model.views.iter().find(|v| v.id == id)?;
    let (place, link) = (v.place, v.linked_id);
    let to = to.map(place_of);
    let new_link = match (place, to) {
        (_, None) => Some(chat),
        (None, Some(_)) => None,
        (Some(_), Some(_)) => link,
    };
    (to != place).then(|| {
        (
            vec![update(id, place, link)],
            vec![update(id, to, new_link)],
        )
    })
}

/// [`step`] of a card that goes into the section of chat `chat` from another one: it is linked to
/// that chat from then on, also when it was unlinked (`setLoose(v, false)` on every crossing).
pub fn cross(model: &Model, id: ViewId, chat: NodeId) -> Option<(Vec<Call>, Vec<Call>)> {
    let v = model.views.iter().find(|v| v.id == id)?;
    Some((
        vec![update(id, v.place, v.linked_id)],
        vec![update(id, None, Some(chat))],
    ))
}

/// [`step`] as undo step `label`.
pub fn put(
    model: &mut Model,
    id: ViewId,
    to: Option<Rect>,
    chat: NodeId,
    label: &str,
) -> Vec<Call> {
    match step(model, id, to, chat) {
        Some((undo, redo)) => model.act(label, undo, redo),
        None => vec![],
    }
}

/// New View `id` stands loose at `r`.
pub fn loose_at(id: ViewId, r: Rect) -> Call {
    update(id, Some(place_of(r)), None)
}

/// The rect a card pulled out to `at` gets: its own size, at least [`LOOSE_MIN`].
pub fn pulled_out(at: Rect) -> Rect {
    Rect {
        w: at.w.max(LOOSE_MIN.0),
        h: at.h.max(LOOSE_MIN.1),
        ..at
    }
}

/// View `id` named `title` (its item's title; a head double-click's field), one undo step
/// "rename View". Nothing when the View is gone, or the name is empty or unchanged.
pub fn rename(model: &mut Model, id: ViewId, title: &str) -> Vec<Call> {
    let title = title.trim();
    let Some(v) = model.views.iter().find(|v| v.id == id) else {
        return vec![];
    };
    if title.is_empty() || v.item.title == title {
        return vec![];
    }
    let item = |t: &str| Call::ViewUpdate {
        view_id: id,
        state: None,
        item: Some(clerse_protocol::ViewItem {
            title: t.to_string(),
            ..v.item.clone()
        }),
        linked_id: None,
        unlink: false,
        place: None,
        tile: false,
    };
    let (undo, redo) = (item(&v.item.title), item(title));
    model.act("rename View", vec![undo], vec![redo])
}
