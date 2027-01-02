use clerse_protocol::{Call, NodeId, ViewId, ViewPlace};

use crate::canvas::scene::Rect;
use crate::state::Model;

pub const LOOSE_MIN: (f32, f32) = (420., 300.);
pub const LOOSE_W: f32 = 460.;
const LOOSE_H: (f32, f32) = (320., 460.);

pub fn loose_size(chat_h: f32) -> (f32, f32) {
    (LOOSE_W, chat_h.clamp(LOOSE_H.0, LOOSE_H.1))
}

pub fn place_of(r: Rect) -> ViewPlace {
    ViewPlace {
        x: f64::from(r.x),
        y: f64::from(r.y),
        w: f64::from(r.w),
        h: f64::from(r.h),
    }
}

pub fn rect_of(p: ViewPlace) -> Rect {
    Rect {
        x: p.x as f32,
        y: p.y as f32,
        w: p.w as f32,
        h: p.h as f32,
    }
}

fn update(id: ViewId, place: Option<ViewPlace>, link: Option<NodeId>) -> Call {
    Call::ViewUpdate {
        view_id: id,
        state: None,
        item: None,
        linked_id: link,
        unlink: link.is_none(),
        place,
        tile: place.is_none(),
        seen: None,
    }
}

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

pub fn cross(model: &Model, id: ViewId, chat: NodeId) -> Option<(Vec<Call>, Vec<Call>)> {
    let v = model.views.iter().find(|v| v.id == id)?;
    Some((
        vec![update(id, v.place, v.linked_id)],
        vec![update(id, None, Some(chat))],
    ))
}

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

pub fn loose_at(id: ViewId, r: Rect) -> Call {
    update(id, Some(place_of(r)), None)
}

pub fn pulled_out(at: Rect) -> Rect {
    Rect {
        w: at.w.max(LOOSE_MIN.0),
        h: at.h.max(LOOSE_MIN.1),
        ..at
    }
}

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
        seen: None,
    };
    let (undo, redo) = (item(&v.item.title), item(title));
    model.act("rename View", vec![undo], vec![redo])
}
