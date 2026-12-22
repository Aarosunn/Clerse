//! Boxy lines, dots, the progress ring, the dot grid.

use super::*;
use gpui::{Bounds, Edges, Hsla, Pixels, Point, Window, point, px, quad, size};

// ---------------------------------------------------------------------------------------------
// Boxy line.
// ---------------------------------------------------------------------------------------------

/// Centre line of a boxy connection: the axis-aligned polyline with each corner rounded by
/// `radius`, clamped to half the shorter adjacent segment. Endpoints are kept exactly.
pub fn boxy_line(points: &[Point<Pixels>], radius: Pixels) -> Option<Outline> {
    let pts: Vec<P> = points.iter().map(|p| point(f(p.x), f(p.y))).collect();
    let rs: Vec<f32> = (0..pts.len())
        .map(|i| {
            if i == 0 || i + 1 == pts.len() {
                return 0.;
            }
            let l1 = len(sub(pts[i], pts[i - 1]));
            let l2 = len(sub(pts[i + 1], pts[i]));
            f(radius).min(l1 / 2.).min(l2 / 2.)
        })
        .collect();
    round_corners(&pts, &rs, false)
}

/// Stroke a boxy line: butt ends, no end marks, no dashes. `width` gets the 1 px floor.
pub fn paint_boxy_line(
    window: &mut Window,
    points: &[Point<Pixels>],
    radius: Pixels,
    width: Pixels,
    color: Hsla,
) {
    paint_outline(
        window,
        boxy_line(points, radius),
        Some(hairline(width)),
        color,
    );
}

/// A solid dot of diameter `d` centred on `at` (the ends of a viewer link).
pub fn paint_dot(window: &mut Window, at: Point<Pixels>, d: Pixels, c: Hsla) {
    let half = point(d / 2., d / 2.);
    window.paint_quad(quad(
        Bounds::new(at - half, size(d, d)),
        d / 2.,
        c,
        Edges::default(),
        gpui::transparent_black(),
        Default::default(),
    ));
}

// ---------------------------------------------------------------------------------------------
// Progress ring.
// ---------------------------------------------------------------------------------------------

/// The open arc of a progress ring: centre `c`, radius `r`, from 12 o'clock clockwise for
/// `frac` (0..=1) of a turn, as quarter arcs (an [`Outline`] arc is under half a turn). `None`
/// for nothing done.
pub fn ring_arc(c: P, r: f32, frac: f32) -> Option<Outline> {
    let frac = frac.clamp(0., 1.);
    if frac <= 0. {
        return None;
    }
    let at = |t: f32| {
        let a = (t - 0.25) * std::f32::consts::TAU;
        point(c.x + r * a.cos(), c.y + r * a.sin())
    };
    let n = (frac * 4.).ceil() as usize;
    let segs = (1..=n)
        .map(|i| Seg::Arc {
            to: at(frac * i as f32 / n as f32),
            radius: r,
            sweep: true,
        })
        .collect();
    Some(Outline {
        start: at(0.),
        segs,
        closed: false,
    })
}

/// A small progress ring filling its box: a `track` circle with the done `frac` stroked over it
/// in `fill` (the plan card's "2 of 5").
pub fn progress_ring(frac: f32, track: Hsla, fill: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let d = f(b.size.width.min(b.size.height));
            let w = (d * 0.16).max(1.);
            let c = point(f(b.center().x), f(b.center().y));
            let r = (d - w) / 2.;
            paint_outline(window, ring_arc(c, r, 1.), Some(px(w)), track);
            paint_outline(window, ring_arc(c, r, frac), Some(px(w)), fill);
        },
    )
    .size_full()
}

// ---------------------------------------------------------------------------------------------
// Dot grid.
// ---------------------------------------------------------------------------------------------

/// Dot diameter in screen px, at any zoom: the page scales the grid's tile, not the dot in it
/// (`radial-gradient(var(--dot) 1.2px, transparent 1.3px)`).
pub const DOT_SIZE: f32 = 2.5;

/// Px between two dots at `zoom`, as on the page at every zoom; `None` where there is no grid.
pub fn dot_step(zoom: f32) -> Option<f32> {
    let step = crate::tokens::DOT_GRID * zoom;
    (step > 0. && step.is_finite()).then_some(step)
}

/// Paint canvas dots over `bounds`: one circle per `DOT_GRID * zoom` px, phase locked to `origin`
/// (where world (0,0) is on screen, i.e. the pan). One quad, whose pattern the GPU draws: zoomed
/// out there are tens of thousands of dots.
pub fn paint_dot_grid(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    zoom: f32,
    color: Hsla,
) {
    let Some(step) = dot_step(zoom) else {
        return;
    };
    // The pattern has a dot on the corner of its quad: start on the last dot before `bounds`.
    let dot_before = |lo: Pixels, o: Pixels| o + px(((lo - o) / px(step)).floor() * step);
    let corner = point(
        dot_before(bounds.left(), origin.x),
        dot_before(bounds.top(), origin.y),
    );
    let k = window.scale_factor();
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        window.paint_quad(gpui::fill(
            Bounds::from_corners(corner, bounds.bottom_right()),
            gpui::pattern_dots(color, DOT_SIZE * k, step * k),
        ));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page never thins its dots: 24 px apart times the zoom, down to its least zoom.
    #[test]
    fn the_dots_stand_a_grid_step_apart_at_every_zoom() {
        assert_eq!(dot_step(1.), Some(24.));
        assert!((dot_step(0.2).unwrap() - 4.8).abs() < 1e-4);
        assert_eq!((dot_step(0.), dot_step(f32::INFINITY)), (None, None));
    }
}
