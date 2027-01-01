use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    AnyElement, Bounds, IntoElement, ParentElement, PathBuilder, Pixels, Styled, Window, div, live,
    point, px,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideMark {
    Running,
    Asks,
    Stuck,
    Failed,
    Done,
    Stopped,
}

impl SideMark {
    pub fn hot(self) -> bool {
        matches!(self, Self::Asks | Self::Stuck | Self::Failed)
    }
}

pub fn side_mark(mark: SideMark, lit: bool) -> AnyElement {
    let disc = div()
        .flex_none()
        .size(u(SIDE_MARK))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center();
    let sign = |s: &'static str, c: u32| text_w(TYPE_SIDE_MARK, c, WEIGHT_BOLD).child(s);
    match mark {
        SideMark::Running => disc
            .child(turning_square(SIDE_MARK_EYE, SIDE_MARK_EYE_RADIUS, CREAM))
            .into_any_element(),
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

pub(super) fn silent_mark() -> AnyElement {
    (div().flex_none().size(u(SIDE_MARK)))
        .flex()
        .items_center()
        .justify_center()
        .child(still_square(SIDE_MARK_EYE, SIDE_MARK_EYE_RADIUS))
        .into_any_element()
}

pub fn works_square(silent: bool) -> AnyElement {
    match silent {
        true => still_square(SIDE_CHIP_EYE, SIDE_CHIP_EYE_RADIUS).into_any_element(),
        false => turning_square(SIDE_CHIP_EYE, SIDE_CHIP_EYE_RADIUS, CREAM),
    }
}

fn still_square(side: f32, radius: f32) -> Div {
    div()
        .flex_none()
        .size(u(side))
        .rounded(u(radius))
        .bg(color(SIDE_CHIP_EYE_REST))
}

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
