//! Gallery page 4: every motion of the table, its curve drawn and a dot running it in a loop.
//! Open with `clerse --fixture gallery-motion`.

use super::*;
use crate::motion::{MOTIONS, Motion, Row, linear, pulse};
use gpui::{PathBuilder, canvas, point, px};

const COLUMNS: usize = 4;
const CELL: (f32, f32) = (384., 30.);
const PLOT: f32 = 22.;
const TRACK: f32 = 90.;
const DOT: f32 = 6.;
/// The dot rests at the end this long before it runs again, so each run is seen to land.
const REST_MS: u64 = 600;

/// The curve in a `PLOT` square: time to the right, progress up.
fn curve(m: Motion) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let k = f32::from(b.size.width);
            let at = |t: f32| b.origin + point(px(k * t), px(k * (1. - (m.ease)(t))));
            let mut path = PathBuilder::stroke(px(k / 16.));
            path.move_to(at(0.));
            for i in 1..=24 {
                path.line_to(at(i as f32 / 24.));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color(ACCENT_TEXT));
            }
        },
    )
    .size(u(PLOT))
    .flex_none()
}

fn motion_row(i: usize, r: &Row) -> Div {
    let m = r.motion;
    let round = Motion {
        ms: m.total_ms() + REST_MS,
        delay_ms: 0,
        ease: linear,
    };
    let dot = div()
        .absolute()
        .top(u((PLOT - DOT) / 2.))
        .size(u(DOT))
        .rounded_full()
        .bg(color(CREAM));
    let time = if m.delay_ms > 0 {
        format!("{} after {}", m.ms, m.delay_ms)
    } else {
        m.ms.to_string()
    };
    div()
        .w(u(CELL.0))
        .h(u(CELL.1))
        .flex()
        .items_center()
        .gap(u(10.))
        .child(curve(m))
        .child(
            div()
                .relative()
                .flex_none()
                .w(u(TRACK + DOT))
                .h(u(PLOT))
                .child(pulse(dot, ("motion", i), round, move |d, t| {
                    d.left(u(TRACK * m.at(t * round.ms as f32)))
                })),
        )
        .child(mono(11., TEXT_PROSE).child(r.name))
        .child(mono(11., TEXT_HINT).child(time))
}

pub(super) fn motion_page() -> impl IntoElement {
    let rows = MOTIONS.len().div_ceil(COLUMNS);
    div()
        .size_full()
        .p(u(28.))
        .flex()
        .flex_col()
        .gap(u(12.))
        .child(caption(
            "every motion: its curve, a dot running it, its name and time in ms",
        ))
        .child(
            div()
                .flex()
                .children(MOTIONS.chunks(rows).enumerate().map(|(c, col)| {
                    div().flex().flex_col().children(
                        (col.iter().enumerate()).map(|(i, r)| motion_row(c * rows + i, r)),
                    )
                })),
        )
}
