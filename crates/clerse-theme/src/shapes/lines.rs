//! Boxy lines, dots, the progress ring, the dot grid, scroll fades and dashed lines.

use super::*;
use gpui::{
    Bounds, Div, Edges, Hsla, Pixels, Point, Rems, Window, div, linear_color_stop, linear_gradient,
    point, px, quad, size,
};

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

/// Dot diameter in design px (2.5 px circles in the mockups).
pub const DOT_SIZE: f32 = 2.5;

/// Paint canvas dots over `bounds`: one circle per `DOT_GRID * zoom` px, phase locked to `origin`
/// (where world (0,0) is on screen, i.e. the pan). One quad each, in one layer. When zoomed
/// far out the grid thins (spacing doubles) instead of turning into noise.
pub fn paint_dot_grid(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    zoom: f32,
    color: Hsla,
) {
    paint_dot_grid_around(window, bounds, origin, zoom, color, &[]);
}

/// [`paint_dot_grid`] minus the dots inside `holes` (opaque surfaces painted over them anyway).
pub fn paint_dot_grid_around(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    zoom: f32,
    color: Hsla,
    holes: &[Bounds<Pixels>],
) {
    let mut step = crate::tokens::DOT_GRID * zoom;
    if step <= 0. || !step.is_finite() {
        return;
    }
    while step < 8. {
        step *= 2.;
    }
    let d = (DOT_SIZE * zoom).max(1.);
    let b = bf(bounds);
    let first = |lo: f32, o: f32| o + ((lo - o) / step).ceil() * step;
    // One layer for the whole grid: the dots never overlap, so they share one paint order.
    // Outside a layer gpui works out each quad's order against every quad already painted, and
    // a few thousand dots made that a third of the frame.
    window.paint_layer(bounds, |window| {
        let mut y = first(b.origin.y, f(origin.y));
        while y <= b.origin.y + b.size.height {
            let mut x = first(b.origin.x, f(origin.x));
            while x <= b.origin.x + b.size.width {
                if !holes.iter().any(|h| h.contains(&point(px(x), px(y)))) {
                    let q = Bounds::new(point(px(x - d / 2.), px(y - d / 2.)), size(px(d), px(d)));
                    window.paint_quad(quad(
                        q,
                        px(d / 2.),
                        color,
                        px(0.),
                        gpui::transparent_black(),
                        Default::default(),
                    ));
                }
                x += step;
            }
            y += step;
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Scroll fade.
// ---------------------------------------------------------------------------------------------

/// Which edge of a scroll body a fade sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadeEdge {
    Top,
    Bottom,
}

/// Overlay for the top or bottom of a scrolling body: `color` (the body colour) fading to
/// transparent over `height`. A gpui 0.2.2 `linear_gradient` background on an absolute div; put it
/// as the last child of a `relative()` container that wraps the scroll area.
pub fn scroll_fade(edge: FadeEdge, height: Rems, color: Hsla) -> Div {
    let clear = Hsla { a: 0., ..color };
    let d = div().absolute().left_0().right_0().h(height);
    match edge {
        // Angle 180 = towards the bottom, so the first stop is at the top.
        FadeEdge::Top => d.top_0().bg(linear_gradient(
            180.,
            linear_color_stop(color, 0.),
            linear_color_stop(clear, 1.),
        )),
        FadeEdge::Bottom => d.bottom_0().bg(linear_gradient(
            0.,
            linear_color_stop(color, 0.),
            linear_color_stop(clear, 1.),
        )),
    }
}

// ---------------------------------------------------------------------------------------------
// Dashed line (run7 G2).
// ---------------------------------------------------------------------------------------------

/// At most this many dash pieces per line (a line longer than that at its zoom is cut short).
pub const MAX_DASH_PIECES: usize = 20_000;

/// The straight pieces of a dashed polyline: `dash` long, `gap` apart, measured along it.
pub fn dashes(points: &[Point<Pixels>], dash: f32, gap: f32) -> Vec<[Point<Pixels>; 2]> {
    let mut out = vec![];
    if dash <= 0. || gap < 0. {
        return out;
    }
    // At least half a pixel each, so a far zoom cannot ask for millions of pieces.
    let (dash, gap) = (dash.max(0.5), gap.max(0.5));
    let period = dash + gap;
    // Phase along the period, carried across corners.
    let mut phase = 0f32;
    // Hard bound, whatever float rounding does: per segment its length over the smallest
    // step (+ corner slack), and MAX_DASH_PIECES for the whole line.
    let mut budget = MAX_DASH_PIECES * 2;
    for w in points.windows(2) {
        let (a, b) = (point(f(w[0].x), f(w[0].y)), point(f(w[1].x), f(w[1].y)));
        let l = len(sub(b, a));
        if l <= 0. {
            continue;
        }
        let at = |t: f32| point(px(a.x + (b.x - a.x) * t / l), px(a.y + (b.y - a.y) * t / l));
        let mut t = 0f32;
        let mut steps = (l / dash.min(gap)) as usize + 4;
        while t < l && steps > 0 && budget > 0 && out.len() < MAX_DASH_PIECES {
            steps -= 1;
            budget -= 1;
            if phase >= period - 1e-3 {
                phase = 0.;
            }
            let on = phase < dash;
            let left = if on { dash - phase } else { period - phase };
            // Every step moves at least 1e-2 px: float rounding can never stall the loop.
            let end = (t + left.max(1e-2)).min(l);
            if on {
                out.push([at(t), at(end)]);
            }
            phase += end - t;
            t = end;
        }
    }
    out
}

/// Stroke a polyline as dashes (a View's unlinked or preview line).
pub fn paint_dashed_line(
    window: &mut Window,
    points: &[Point<Pixels>],
    (dash, gap): (f32, f32),
    width: Pixels,
    color: Hsla,
) {
    // One path of many pieces: one tessellation and one draw for the whole line, not one per
    // 2 px dash.
    let mut path = gpui::PathBuilder::stroke(hairline(width));
    let mut any = false;
    for [a, b] in dashes(points, dash, gap) {
        if a != b {
            path.move_to(a);
            path.line_to(b);
            any = true;
        }
    }
    if any && let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
