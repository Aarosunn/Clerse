//! The mark of what works beside a chat, an agent or a background shell: on its tab, in its list
//! and over its window (`.ag-mk`).

use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    AnyElement, Bounds, ElementId, IntoElement, ParentElement, PathBuilder, Pixels, Styled, canvas,
    div, point, px,
};

/// How an agent or a shell stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideMark {
    Running,
    /// It waits for a permission.
    Asks,
    /// It cannot go on by itself.
    Stuck,
    Failed,
    Done,
    /// The user stopped it.
    Stopped,
}

impl SideMark {
    /// It wants to be looked at: brick, and its text red.
    pub fn hot(self) -> bool {
        matches!(self, Self::Asks | Self::Stuck | Self::Failed)
    }
}

/// The mark: a cream square that turns while it runs, else a sign (on brick when it is hot).
/// `id`: unique among the marks of its parent. `lit`: on the shown tab, where a tick is paler.
/// A running one repaints its window every frame (`motion::pulse`).
pub fn side_mark(mark: SideMark, id: impl Into<ElementId>, lit: bool) -> AnyElement {
    let disc = div()
        .flex_none()
        .size(u(SIDE_MARK))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center();
    let sign = |s: &'static str, c: u32| text_w(TYPE_SIDE_MARK, c, WEIGHT_BOLD).child(s);
    match mark {
        SideMark::Running => motion::pulse(disc, id, motion::EYE_TURN, |d, t| {
            let deg = 360. * (motion::EYE_TURN.ease)(t);
            d.child(turned_square(
                SIDE_MARK_EYE,
                SIDE_MARK_EYE_RADIUS,
                deg,
                CREAM,
            ))
        }),
        SideMark::Asks => disc
            .bg(color(BRICK))
            .child(sign("?", CREAM))
            .into_any_element(),
        SideMark::Stuck | SideMark::Failed => disc
            .bg(color(BRICK))
            .child(sign("!", CREAM))
            .into_any_element(),
        SideMark::Done => {
            let c = if lit { SIDE_DONE_SHOWN } else { SIDE_DONE };
            disc.child(icon(Icon::Check, u(TYPE_SIDE_MARK), color(c)))
                .into_any_element()
        }
        SideMark::Stopped => disc
            .child(sign("\u{2013}", SIDE_STOPPED))
            .into_any_element(),
    }
}

/// A rounded square of `side` design px that turns for as long as it is drawn. It paints alone in
/// each frame: the window it is in keeps its drawing. All of them turn together.
pub(super) fn turning_square(side: f32, radius: f32, c: u32) -> AnyElement {
    let turn = motion::EYE_TURN;
    live(move |b: Bounds<Pixels>, window, _| {
        let moves = !motion::disabled();
        let t = match moves {
            true => (now_ms() / turn.ms as f64).fract() as f32,
            false => 0.,
        };
        paint_square(b, radius / side, 360. * (turn.ease)(t), c, window);
        if moves {
            window.request_animation_frame();
        }
    })
    .flex_none()
    .size(u(side))
    .into_any_element()
}

/// The square that fills `b`, turned by `deg`; `round`: its radius over its side. Layout has no
/// rotation, so it is painted.
fn paint_square(b: Bounds<Pixels>, round: f32, deg: f32, c: u32, window: &mut Window) {
    let (sin, cos) = deg.to_radians().sin_cos();
    let side = f32::from(b.size.width);
    let (half, r) = (side / 2., round * side);
    let mid = b.center();
    let at = |x: f32, y: f32| mid + point(px(x * cos - y * sin), px(x * sin + y * cos));
    let mut path = PathBuilder::fill();
    path.move_to(at(-half + r, -half));
    path.line_to(at(half - r, -half));
    path.curve_to(at(half, -half + r), at(half, -half));
    path.line_to(at(half, half - r));
    path.curve_to(at(half - r, half), at(half, half));
    path.line_to(at(-half + r, half));
    path.curve_to(at(-half, half - r), at(-half, half));
    path.line_to(at(-half, -half + r));
    path.curve_to(at(-half + r, -half), at(-half, -half));
    if let Ok(path) = path.build() {
        window.paint_path(path, color(c));
    }
}
