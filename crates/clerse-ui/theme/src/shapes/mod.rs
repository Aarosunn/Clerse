//! Shape painters: folder tab, canvas frame with popouts, boxy lines, dot grid, scroll fade.
//!
//! Geometry is pure and window-free: every shape is first built as an [`Outline`] (lines and
//! circular arcs in `f32` screen pixels), which tests can inspect. Painting turns an outline into a
//! gpui `Path` (`PathBuilder` + `Window::paint_path`, tessellated by lyon, 4x MSAA on Linux).
//!
//! All sizes are `Pixels` at paint time: callers convert design px with the current rem size, so
//! shapes follow canvas zoom. Stroke widths go through [`hairline`] (1 px floor).
//!
//! Measured from the 2x mockups (design px, 1x):
//! - frame: canvas rect inset 72 left (rail), 18 elsewhere, radius 30. Crumb popout x 577..1077,
//!   50 deep from the canvas edge; bottom bar x 577..1077, 54 deep; both corner 16, fillet 16.
//!   Minimap corner piece 250 x 148, corner 20, fillets 20.
//! - folder tab: slant runs 0.5 px across per px down; see [`TabGeom::for_height`].
//! - lines: corner radius 10 at 72% zoom (14 design px), butt ends.
//! - dots: 2.5 px circles on the 24 px grid.

use gpui::{Hsla, Path, PathBuilder, Pixels, Point, Window, point, prelude::*, px};
use kept::Kept;
use std::cell::RefCell;

type P = Point<f32>;

fn f(p: Pixels) -> f32 {
    f32::from(p)
}

/// Stroke width with a 1 px floor, so zoomed-out lines never vanish.
pub fn hairline(width: Pixels) -> Pixels {
    width.max(px(1.))
}

// ---------------------------------------------------------------------------------------------
// Outline: the pure geometry every shape is built from.
// ---------------------------------------------------------------------------------------------

/// One piece of an [`Outline`]. Arcs are circular, less than half a turn, SVG `sweep` semantics in
/// y-down screen space (`true` = clockwise on screen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line(P),
    Arc { to: P, radius: f32, sweep: bool },
}

impl Seg {
    pub fn to(&self) -> P {
        match *self {
            Seg::Line(to) | Seg::Arc { to, .. } => to,
        }
    }
}

/// A path of lines and arcs from `start`. `closed` outlines are filled; open ones are stroked.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub start: P,
    pub segs: Vec<Seg>,
    pub closed: bool,
}

impl Outline {
    pub fn end(&self) -> P {
        self.segs.last().map_or(self.start, Seg::to)
    }

    /// Points along the outline, arcs sampled every few degrees. For tests and bounds.
    pub fn flatten(&self) -> Vec<P> {
        let mut out = vec![self.start];
        let mut cur = self.start;
        for seg in &self.segs {
            if let Seg::Arc { to, radius, sweep } = *seg {
                let c = arc_center(cur, to, radius, sweep);
                let a0 = (cur.y - c.y).atan2(cur.x - c.x);
                let mut da = (to.y - c.y).atan2(to.x - c.x) - a0;
                // Minor arc in the sweep direction (positive angle = clockwise in y-down).
                if sweep && da < 0. {
                    da += std::f32::consts::TAU;
                }
                if !sweep && da > 0. {
                    da -= std::f32::consts::TAU;
                }
                let n = (da.abs().to_degrees() / 5.).ceil().max(1.) as usize;
                for i in 1..n {
                    let a = a0 + da * i as f32 / n as f32;
                    out.push(point(c.x + radius * a.cos(), c.y + radius * a.sin()));
                }
            }
            cur = seg.to();
            out.push(cur);
        }
        out
    }

    /// Axis-aligned bounds of the flattened outline: (min, max).
    pub fn extent(&self) -> (P, P) {
        let pts = self.flatten();
        let mut lo = pts[0];
        let mut hi = pts[0];
        for p in pts {
            lo = point(lo.x.min(p.x), lo.y.min(p.y));
            hi = point(hi.x.max(p.x), hi.y.max(p.y));
        }
        (lo, hi)
    }

    fn add_to(&self, b: &mut PathBuilder) {
        let pp = |p: P| point(px(p.x), px(p.y));
        b.move_to(pp(self.start));
        for seg in &self.segs {
            match *seg {
                Seg::Line(to) => b.line_to(pp(to)),
                Seg::Arc { to, radius, sweep } => {
                    b.arc_to(point(px(radius), px(radius)), px(0.), false, sweep, pp(to))
                }
            }
        }
        if self.closed {
            b.close();
        }
    }

    /// Tessellate: filled if `stroke` is `None`, else stroked with that width (butt ends).
    pub fn to_path(&self, stroke: Option<Pixels>) -> Option<Path<Pixels>> {
        let mut b = match stroke {
            Some(w) => PathBuilder::stroke(w),
            None => PathBuilder::fill(),
        };
        self.add_to(&mut b);
        b.build().ok()
    }
}

fn arc_center(from: P, to: P, r: f32, sweep: bool) -> P {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let d = (dx * dx + dy * dy).sqrt().max(1e-6);
    let h = (r * r - d * d / 4.).max(0.).sqrt();
    let s = if sweep { 1. } else { -1. };
    point(
        (from.x + to.x) / 2. - dy / d * h * s,
        (from.y + to.y) / 2. + dx / d * h * s,
    )
}

fn sub(a: P, b: P) -> P {
    point(a.x - b.x, a.y - b.y)
}
fn len(a: P) -> f32 {
    (a.x * a.x + a.y * a.y).sqrt()
}
fn cross(a: P, b: P) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Round a polyline's corners: vertex `i` gets a circular arc of `radii[i]` tangent to both
/// neighbouring segments. Where two corners want more of a segment than it has, both shrink in
/// proportion, so arcs never overlap. Open polylines keep their first and last points exactly.
/// Duplicate consecutive points are dropped; returns `None` for fewer than 2 (open) or 3 (closed)
/// distinct points.
pub fn round_corners(pts: &[P], radii: &[f32], closed: bool) -> Option<Outline> {
    let mut v: Vec<(P, f32)> = Vec::with_capacity(pts.len());
    for (i, &p) in pts.iter().enumerate() {
        let r = radii.get(i).copied().unwrap_or(0.).max(0.);
        if v.last().is_none_or(|&(q, _)| len(sub(p, q)) > 1e-4) {
            v.push((p, r));
        }
    }
    if closed && v.len() > 1 && len(sub(v[0].0, v[v.len() - 1].0)) <= 1e-4 {
        v.pop();
    }
    let n = v.len();
    if n < if closed { 3 } else { 2 } {
        return None;
    }
    let at = |i: isize| v[i.rem_euclid(n as isize) as usize].0;
    let has_corner = |i: usize| closed || (i > 0 && i < n - 1);

    // Wanted tangent length per vertex, and tan(turn/2).
    let mut k = vec![0f32; n];
    let mut want = vec![0f32; n];
    for i in 0..n {
        if !has_corner(i) {
            continue;
        }
        let (p, c, q) = (at(i as isize - 1), at(i as isize), at(i as isize + 1));
        let (d1, d2) = (sub(c, p), sub(q, c));
        let turn = cross(d1, d2).atan2(d1.x * d2.x + d1.y * d2.y).abs();
        if turn > 1e-3 && turn < std::f32::consts::PI - 1e-3 {
            k[i] = (turn / 2.).tan();
            want[i] = v[i].1 * k[i];
        }
    }
    // Scale per segment: segment i runs from vertex i to i+1.
    let segs = if closed { n } else { n - 1 };
    let scale: Vec<f32> = (0..segs)
        .map(|i| {
            let l = len(sub(at(i as isize + 1), at(i as isize)));
            let w = want[i] + want[(i + 1) % n];
            if w > l { l / w } else { 1. }
        })
        .collect();
    let mut t = vec![0f32; n];
    for i in 0..n {
        let before = if i > 0 {
            scale[i - 1]
        } else if closed {
            scale[segs - 1]
        } else {
            1.
        };
        let after = if i < segs { scale[i] } else { 1. };
        t[i] = want[i] * before.min(after);
    }

    // Each corner: tangent-in point a, tangent-out point b.
    let corner = |i: usize| -> Option<(P, P, f32, bool)> {
        if t[i] < 1e-4 {
            return None;
        }
        let (p, c, q) = (at(i as isize - 1), at(i as isize), at(i as isize + 1));
        let (d1, d2) = (sub(c, p), sub(q, c));
        let (u1, u2) = (
            point(d1.x / len(d1), d1.y / len(d1)),
            point(d2.x / len(d2), d2.y / len(d2)),
        );
        let a = point(c.x - u1.x * t[i], c.y - u1.y * t[i]);
        let b = point(c.x + u2.x * t[i], c.y + u2.y * t[i]);
        Some((a, b, t[i] / k[i], cross(d1, d2) > 0.))
    };
    let corners: Vec<_> = (0..n).map(corner).collect();
    let entry = |i: usize| corners[i].map_or(v[i].0, |c| c.0);

    let start = entry(0);
    let mut out = Vec::new();
    for (i, c) in corners.iter().enumerate() {
        if let Some((_, b, radius, sweep)) = *c {
            out.push(Seg::Arc {
                to: b,
                radius,
                sweep,
            });
        }
        if i + 1 < n {
            out.push(Seg::Line(entry(i + 1)));
        }
    }
    if closed {
        out.push(Seg::Line(start));
    }
    Some(Outline {
        start,
        segs: out,
        closed,
    })
}

/// Offset a polyline `d` px to the right of travel (screen space), keeping parallel edges.
/// For a clockwise shape that is inward. Radii follow: convex corners shrink, concave grow.
fn offset_right(pts: &[P], radii: &[f32], d: f32) -> (Vec<P>, Vec<f32>) {
    let n = pts.len();
    let normal = |a: P, b: P| {
        let e = sub(b, a);
        let l = len(e).max(1e-6);
        point(-e.y / l, e.x / l)
    };
    let mut out = Vec::with_capacity(n);
    let mut rs = Vec::with_capacity(n);
    for i in 0..n {
        let n1 = if i > 0 {
            Some(normal(pts[i - 1], pts[i]))
        } else {
            None
        };
        let n2 = if i + 1 < n {
            Some(normal(pts[i], pts[i + 1]))
        } else {
            None
        };
        let (off, r) = match (n1, n2) {
            (Some(a), Some(b)) => {
                let m = d / (1. + a.x * b.x + a.y * b.y).max(1e-3);
                let convex = cross(a, b) > 0.;
                let r = if convex { radii[i] - d } else { radii[i] + d };
                (point((a.x + b.x) * m, (a.y + b.y) * m), r.max(0.))
            }
            (Some(a), None) | (None, Some(a)) => (point(a.x * d, a.y * d), 0.),
            (None, None) => (point(0., 0.), 0.),
        };
        out.push(point(pts[i].x + off.x, pts[i].y + off.y));
        rs.push(r);
    }
    (out, rs)
}

thread_local! {
    static OUTLINES: RefCell<Kept<(Outline, Option<Pixels>)>> = const { RefCell::new(Kept::new()) };
}

/// How far apart two points of an outline may be and still be the same, px: it comes out a hair
/// different at each place it is worked out at.
const SAME: f32 = 0.002;

impl Outline {
    /// [`Self::to_path`], cut into triangles once for all places the same outline is painted at.
    fn kept_path(&self, stroke: Option<Pixels>) -> Option<Path<Pixels>> {
        let at = self.start;
        let shape = self.seen_from_start();
        OUTLINES.with_borrow_mut(|kept| {
            let cut = || Some(((shape.clone(), stroke), shape.to_path(stroke)?));
            let path = kept.path(|(o, s)| *s == stroke && o.is_like(&shape), cut);
            path.map(|p| p.moved(point(px(at.x), px(at.y))))
        })
    }

    /// The outline as seen from its start.
    fn seen_from_start(&self) -> Outline {
        let seg = |s: &Seg| match *s {
            Seg::Line(to) => Seg::Line(sub(to, self.start)),
            Seg::Arc { to, radius, sweep } => Seg::Arc {
                to: sub(to, self.start),
                radius,
                sweep,
            },
        };
        Outline {
            start: point(0., 0.),
            segs: self.segs.iter().map(seg).collect(),
            closed: self.closed,
        }
    }

    /// The same outline to within [`SAME`]; both seen from their start.
    fn is_like(&self, o: &Outline) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() < SAME;
        let turn = |s: &Seg| match *s {
            Seg::Line(_) => None,
            Seg::Arc { radius, sweep, .. } => Some((radius, sweep)),
        };
        let like = |(a, b): (&Seg, &Seg)| {
            let turns = match (turn(a), turn(b)) {
                (None, None) => true,
                (Some((r, s)), Some((q, t))) => near(r, q) && s == t,
                _ => false,
            };
            turns && near(a.to().x, b.to().x) && near(a.to().y, b.to().y)
        };
        self.closed == o.closed
            && self.segs.len() == o.segs.len()
            && self.segs.iter().zip(&o.segs).all(like)
    }
}

fn paint_outline(
    window: &mut Window,
    o: Option<Outline>,
    stroke: Option<Pixels>,
    c: impl Into<gpui::Background>,
) {
    if let Some(path) = o.and_then(|o| o.kept_path(stroke)) {
        window.paint_path(path, c);
    }
}

/// A filled square of side `size` with corners of `radius`, centred on `at` and turned by
/// `turn` of a full circle (a div cannot turn).
pub fn paint_square(
    window: &mut Window,
    at: Point<Pixels>,
    size: f32,
    radius: f32,
    turn: f32,
    fill: Hsla,
) {
    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
    let to = |x: f32, y: f32| at + point(px(x * cos - y * sin), px(x * sin + y * cos));
    let (h, i) = (size / 2., size / 2. - radius);
    let mut b = PathBuilder::fill();
    b.move_to(to(-i, -h));
    b.line_to(to(i, -h));
    b.curve_to(to(h, -i), to(h, -h));
    b.line_to(to(h, i));
    b.curve_to(to(i, h), to(h, h));
    b.line_to(to(-i, h));
    b.curve_to(to(-h, i), to(-h, h));
    b.line_to(to(-h, -i));
    b.curve_to(to(-i, -h), to(-h, -h));
    b.close();
    if let Ok(p) = b.build() {
        window.paint_path(p, fill);
    }
}

mod bumps;
mod cost;
mod frame;
pub(crate) mod kept;
mod lines;
mod section;
mod tab;
pub use bumps::*;
pub use cost::*;
pub use frame::*;
pub use lines::*;
pub use section::*;
pub use tab::*;

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, size};

    #[test]
    fn an_outline_is_cut_once_for_all_its_places() {
        let g = TabGeom::for_height(px(31.));
        let tab = |x: f32, y: f32, w: f32| {
            let b = Bounds::new(point(px(x), px(y)), size(px(w), px(31.)));
            tab_fill(b, &g).unwrap()
        };
        let cuts = || OUTLINES.with_borrow(Kept::len);
        for (x, y) in [(0., 0.), (213.7, 90.1), (1033.4, -5.5)] {
            assert!(tab(x, y, 180.3).kept_path(None).is_some());
            assert_eq!(cuts(), 1, "at {x}, {y}");
        }
        tab(0., 0., 181.3).kept_path(None);
        assert_eq!(cuts(), 2, "another width");
        tab(0., 0., 180.3).kept_path(Some(px(1.)));
        assert_eq!(cuts(), 3, "its line");
    }

    #[test]
    fn the_bodys_shadow_darkens_a_tab_as_much_as_on_the_ux_page() {
        // Sampled from the page in full screen (zoom 0.8) down a brick tab: #A24034 1 px above
        // the body (10% darker than #B4473A), #AF4538 at 10 px (2.8%), #B34639 at 17 px.
        let near = body_shade(1., 0.8);
        assert!((0.09..0.11).contains(&near), "{near}");
        let mid = body_shade(10., 0.8);
        assert!((0.02..0.03).contains(&mid), "{mid}");
        assert!(body_shade(17., 0.8) < 0.008);
        // Zoom scales it: the same share at the same design distance.
        assert!((body_shade(2., 0.4) - body_shade(4., 0.8)).abs() < 1e-4);
    }

    fn bx(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }
    fn pts(v: &[(f32, f32)]) -> Vec<Point<Pixels>> {
        v.iter().map(|&(x, y)| point(px(x), px(y))).collect()
    }
    fn near(a: P, b: P) -> bool {
        (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
    }

    #[test]
    fn a_ring_arc_starts_at_twelve_and_turns_clockwise() {
        let c = point(10., 10.);
        assert_eq!(ring_arc(c, 5., 0.), None);
        let half = ring_arc(c, 5., 0.5).unwrap();
        assert!(near(half.start, point(10., 5.)));
        assert!(near(half.end(), point(10., 15.)));
        // Clockwise from 12 in y-down: the right half.
        assert!(half.flatten().iter().all(|p| p.x >= 10. - 1e-3));
        let full = ring_arc(c, 5., 1.).unwrap();
        let (lo, hi) = full.extent();
        assert!(near(lo, point(5., 5.)) && near(hi, point(15., 15.)));
        assert!(near(full.end(), full.start));
    }
    fn arcs(o: &Outline) -> Vec<f32> {
        o.segs
            .iter()
            .filter_map(|s| {
                if let Seg::Arc { radius, .. } = s {
                    Some(*radius)
                } else {
                    None
                }
            })
            .collect()
    }

    fn workbench() -> Outline {
        let n = [
            Notch::Edge {
                edge: Edge::Top,
                start: px(505.),
                length: px(500.),
                depth: px(50.),
                corner: px(16.),
                fillet: px(16.),
            },
            Notch::Edge {
                edge: Edge::Bottom,
                start: px(505.),
                length: px(500.),
                depth: px(54.),
                corner: px(16.),
                fillet: px(16.),
            },
            Notch::Corner {
                corner: Corner::BottomRight,
                width: px(250.),
                height: px(148.),
                radius: px(20.),
                fillet: px(20.),
            },
        ];
        canvas_outline(bx(72., 18., 1510., 964.), px(30.), &n).unwrap()
    }

    #[test]
    fn notch_outline_is_closed_and_inside_the_canvas() {
        let o = workbench();
        assert!(o.closed);
        assert!(near(o.start, o.end()));
        let (lo, hi) = o.extent();
        assert!(lo.x >= 72. - 1e-3 && lo.y >= 18. - 1e-3, "{lo:?}");
        assert!(hi.x <= 1582. + 1e-3 && hi.y <= 982. + 1e-3, "{hi:?}");
        // 4 rect corners (one replaced by the minimap's 3) + 4 + 4 notch corners, all rounded.
        assert_eq!(arcs(&o).len(), 3 + 3 + 4 + 4);
        // The crumb popout's bottom really reaches 50 px into the canvas.
        assert!(
            o.flatten()
                .iter()
                .any(|p| (p.y - 68.).abs() < 1e-3 && p.x > 577. && p.x < 1077.)
        );
    }

    #[test]
    fn rail_drawer_flares_into_the_rail_edge_with_concave_joins() {
        let o = rail_drawer(bx(72., 300., 168., 190.), px(16.), px(16.));
        assert!(o.closed && near(o.start, o.end()));
        let (lo, hi) = o.extent();
        // Flares reach 16 px above and below the panel, all on the rail's side of x = 72..240.
        assert!(
            near(lo, point(72., 284.)) && near(hi, point(240., 506.)),
            "{lo:?} {hi:?}"
        );
        // The top flare is concave: its midpoint lies on the circle centred (88, 284), r 16,
        // i.e. pulled toward the panel's corner (72, 300), not away from it.
        let mid = o
            .flatten()
            .into_iter()
            .find(|p| (p.x - (88. - 16. * 0.5f32.sqrt())).abs() < 0.5 && p.y > 284. && p.y < 300.)
            .expect("a point on the top flare");
        let d = ((mid.x - 88.).powi(2) + (mid.y - 284.).powi(2)).sqrt();
        assert!((d - 16.).abs() < 0.1, "{d}");
        assert!(
            mid.y > 284. + 16. * (1. - 0.5f32.sqrt()) - 0.6,
            "concave: {mid:?}"
        );
        assert_eq!(arcs(&o), vec![16., 16., 16., 16.]);
    }

    #[test]
    fn short_notch_clamps_its_radii() {
        let n = [Notch::Edge {
            edge: Edge::Left,
            start: px(100.),
            length: px(10.),
            depth: px(8.),
            corner: px(16.),
            fillet: px(16.),
        }];
        let o = canvas_outline(bx(0., 0., 400., 300.), px(30.), &n).unwrap();
        let r = arcs(&o);
        // Corners share the 10 px run and the 8 px depth: each gets at most half of the shorter.
        assert_eq!(r.len(), 8);
        assert!(r[4..].iter().all(|&r| r <= 4. + 1e-3), "{r:?}");
        let (lo, hi) = o.extent();
        assert!(lo.x >= -1e-3 && lo.y >= -1e-3 && hi.x <= 400. + 1e-3 && hi.y <= 300. + 1e-3);
    }

    #[test]
    fn boxy_line_clamps_and_touches_both_ends() {
        // All four turn directions, one short segment (6 px) in the middle.
        let p = pts(&[
            (0., 0.),
            (40., 0.),
            (40., 30.),
            (34., 30.),
            (34., 60.),
            (80., 60.),
            (80., 20.),
        ]);
        let o = boxy_line(&p, px(12.)).unwrap();
        assert!(near(o.start, point(0., 0.)));
        assert!(near(o.end(), point(80., 20.)));
        let r = arcs(&o);
        assert_eq!(r.len(), 5);
        assert!(
            (r[1] - 3.).abs() < 1e-3 && (r[2] - 3.).abs() < 1e-3,
            "{r:?}"
        );
        assert!(
            (r[0] - 12.).abs() < 1e-3 && (r[4] - 12.).abs() < 1e-3,
            "{r:?}"
        );
        // Sweep follows the turn: right turn (clockwise on screen) first, then a left turn.
        let sweeps: Vec<bool> = o
            .segs
            .iter()
            .filter_map(|s| {
                if let Seg::Arc { sweep, .. } = s {
                    Some(*sweep)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(sweeps, [true, true, false, false, false]);
    }

    #[test]
    fn boxy_line_single_and_two_segments() {
        let one = boxy_line(&pts(&[(5., 5.), (50., 5.)]), px(10.)).unwrap();
        assert_eq!(one.segs, vec![Seg::Line(point(50., 5.))]);
        let two = boxy_line(&pts(&[(0., 0.), (0., 50.), (-30., 50.)]), px(10.)).unwrap();
        assert!(near(two.end(), point(-30., 50.)));
        assert_eq!(arcs(&two), vec![10.]);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        assert!(boxy_line(&[], px(10.)).is_none());
        assert!(boxy_line(&pts(&[(1., 1.)]), px(10.)).is_none());
        assert!(boxy_line(&pts(&[(1., 1.), (1., 1.)]), px(10.)).is_none());
        // Zero-length segment in the middle is dropped; collinear points get no arc.
        let o = boxy_line(&pts(&[(0., 0.), (10., 0.), (10., 0.), (20., 0.)]), px(10.)).unwrap();
        assert!(arcs(&o).is_empty() && near(o.end(), point(20., 0.)));
        // U-turn: no arc, no NaN.
        let u = boxy_line(&pts(&[(0., 0.), (10., 0.), (0., 0.)]), px(10.)).unwrap();
        assert!(
            u.flatten()
                .iter()
                .all(|p| p.x.is_finite() && p.y.is_finite())
        );
        assert!(canvas_outline(bx(0., 0., 0., 0.), px(30.), &[]).is_none());
        assert!(tab_outline(bx(0., 0., 0., 0.), &TabGeom::for_height(px(0.))).is_none());
        let _ = tab_outline(bx(0., 0., 5., 40.), &TabGeom::for_height(px(40.)));
    }

    #[test]
    fn tab_outline_fills_the_requested_box() {
        for (h, two) in [(42., false), (31., false), (58., false), (34., true)] {
            let mut g = TabGeom::for_height(px(h));
            g.two_sided = two;
            let o = tab_outline(bx(100., 50., 300., h), &g).unwrap();
            let (lo, hi) = o.extent();
            assert!(near(lo, point(100., 50.)), "{h}: {lo:?}");
            assert!(near(hi, point(400., 50. + h)), "{h}: {hi:?}");
            assert!(near(o.end(), point(400., 50. + h)));
            // The stroke centre line stays inside the box sideways and on top.
            let s = tab_stroke(bx(100., 50., 300., h), &g, px(1.)).unwrap();
            let (slo, shi) = s.extent();
            assert!(
                slo.x >= 100.4 && slo.y >= 50.4 && shi.x <= 400. + 1e-3,
                "{slo:?} {shi:?}"
            );
        }
    }
}

#[cfg(test)]
mod g3_tests {
    use super::*;
    use gpui::{Bounds, size};

    fn bx(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn a_left_popout_is_the_rail_drawer_mirrored_onto_its_rect() {
        let o = side_popout(bx(0., 20., 300., 100.), px(18.), px(20.));
        let (lo, hi) = o.extent();
        assert!(
            lo.x.abs() < 0.5 && (hi.x - 300.).abs() < 0.5,
            "{lo:?} {hi:?}"
        );
        // The flares reach above and below along the right edge (the window's left edge).
        assert!(
            lo.y.abs() < 0.5 && (hi.y - 140.).abs() < 0.5,
            "{lo:?} {hi:?}"
        );
        assert_eq!(o.start, point(300., 0.));
    }
}
