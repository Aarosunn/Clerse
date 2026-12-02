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

use gpui::{
    Bounds, Corners, Div, Edges, Hsla, Path, PathBuilder, Pixels, Point, Rems, Window, div,
    linear_color_stop, linear_gradient, point, prelude::*, px, quad, size,
};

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

fn paint_outline(window: &mut Window, o: Option<Outline>, stroke: Option<Pixels>, c: Hsla) {
    if let Some(path) = o.and_then(|o| o.to_path(stroke)) {
        window.paint_path(path, c);
    }
}

// ---------------------------------------------------------------------------------------------
// Folder tab.
// ---------------------------------------------------------------------------------------------

/// Proportions of a folder tab. Build with [`TabGeom::for_height`]; tweak fields if needed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabGeom {
    /// Horizontal run of the slant per px of height.
    pub slant: f32,
    /// Top-left (and, two-sided, top-right of the left slant) corner radius.
    pub corner: Pixels,
    /// Convex curve where the top edge turns into the slant.
    pub shoulder: Pixels,
    /// Concave curve where the slant lands on the body's top edge.
    pub foot: Pixels,
    /// How far the fill reaches below the tab box, over the body's top border, so there is no seam.
    pub cover: Pixels,
    /// Slant on both sides (the inner tabs of a stack). Otherwise the left side is straight.
    pub two_sided: bool,
}

impl TabGeom {
    /// Canvas window tab, fitted to canvas-1 at heights 42 (main window) and 31 (side and parked
    /// windows). `height` is the tab box height: tab top to the body's top edge.
    pub fn for_height(height: Pixels) -> Self {
        let h = f(height);
        TabGeom {
            slant: 0.5,
            corner: px(h * 0.19),
            shoulder: px(h * 0.36),
            foot: px(h * 0.32),
            // At least the 2 px border of the body it sits on, at any zoom.
            cover: px((2. * h / 42.).max(2.)),
            two_sided: false,
        }
    }

    /// The reader view's big tab (58 high in reading-1): same slant, tighter shoulder and corner.
    pub fn reader(height: Pixels) -> Self {
        let h = f(height);
        TabGeom {
            corner: px(h * 0.14),
            shoulder: px(h * 0.28),
            ..Self::for_height(height)
        }
    }

    /// Horizontal space the right side (slant plus curves) takes; the label area is the rest.
    pub fn slant_width(&self, height: Pixels) -> Pixels {
        px(self.side_run(f(height)) + self.foot_tangent())
    }

    fn turn_tan(&self) -> f32 {
        // Turn angle between horizontal and the slant; tan(angle/2).
        let a = (1f32).atan2(self.slant);
        (a / 2.).tan()
    }
    fn foot_tangent(&self) -> f32 {
        f(self.foot) * self.turn_tan()
    }
    fn side_run(&self, h: f32) -> f32 {
        h * self.slant
    }
}

/// The tab's polygon vertices and radii, clockwise from the bottom-left. `low` is the y the left
/// end starts at (bottom, or bottom + cover for the fill).
fn tab_polygon(b: Bounds<f32>, g: &TabGeom, low: f32) -> (Vec<P>, Vec<f32>) {
    let (l, t, r, btm) = (
        b.origin.x,
        b.origin.y,
        b.origin.x + b.size.width,
        b.origin.y + b.size.height,
    );
    let h = b.size.height;
    let (run, ft) = (g.side_run(h), g.foot_tangent());
    let (corner, shoulder, foot) = (f(g.corner), f(g.shoulder), f(g.foot));
    let mut pts = Vec::new();
    let mut rs = Vec::new();
    if g.two_sided {
        pts.extend([
            point(l, low),
            point(l, btm),
            point(l + ft, btm),
            point(l + ft + run, t),
        ]);
        rs.extend([0., 0., foot, shoulder]);
    } else {
        pts.extend([point(l, low), point(l, t)]);
        rs.extend([0., corner]);
    }
    pts.extend([point(r - ft - run, t), point(r - ft, btm), point(r, btm)]);
    rs.extend([shoulder, foot, 0.]);
    (pts, rs)
}

/// The tab's outer contour, open: up the left side, across the top, down the slant, along the
/// foot to the box's right edge. Its extent is exactly `bounds`.
pub fn tab_outline(bounds: Bounds<Pixels>, g: &TabGeom) -> Option<Outline> {
    let b = bf(bounds);
    let (pts, rs) = tab_polygon(b, g, b.origin.y + b.size.height);
    round_corners(&pts, &rs, false)
}

/// The tab's fill: the contour closed along the bottom, reaching `cover` below the box.
pub fn tab_fill(bounds: Bounds<Pixels>, g: &TabGeom) -> Option<Outline> {
    let b = bf(bounds);
    let low = b.origin.y + b.size.height + f(g.cover);
    let (mut pts, mut rs) = tab_polygon(b, g, low);
    pts.push(point(b.origin.x + b.size.width, low));
    rs.push(0.);
    round_corners(&pts, &rs, true)
}

/// The tab's outline stroke centre line: the contour moved `width / 2` inward (into the window
/// shape), so the stroke sits inside the box like a CSS inset border. On the left (and, two-sided,
/// the feet) it runs down over the cover, so it meets the body's own border without a gap.
pub fn tab_stroke(bounds: Bounds<Pixels>, g: &TabGeom, width: Pixels) -> Option<Outline> {
    let b = bf(bounds);
    let low = b.origin.y + b.size.height + f(g.cover);
    let (pts, rs) = tab_polygon(b, g, low);
    let (pts, rs) = offset_right(&pts, &rs, f(width) / 2.);
    round_corners(&pts, &rs, false)
}

/// Colours of one tab. `outline` of `None` paints no stroke.
#[derive(Clone, Copy, Debug)]
pub struct TabStyle {
    pub fill: Hsla,
    pub outline: Option<Hsla>,
    pub outline_width: Pixels,
}

impl TabStyle {
    /// Selected window: solid accent with the strong outline. `zoom` scales the 1 px outline.
    pub fn selected(zoom: f32) -> Self {
        use crate::tokens::*;
        TabStyle {
            fill: color(ACCENT),
            outline: Some(color(ACCENT_OUTLINE)),
            outline_width: hairline(px(zoom)),
        }
    }
    /// Every other window: raised grey with the faint accent outline.
    pub fn unselected(zoom: f32) -> Self {
        use crate::tokens::*;
        TabStyle {
            fill: color(WINDOW_RAISED),
            outline: Some(color_a(ACCENT_OUTLINE_FAINT_A)),
            outline_width: hairline(px(zoom)),
        }
    }
}

/// Paint a folder tab in `bounds` (tab top to body top). Paint it after the body so its fill
/// covers the body's top border under the tab.
pub fn paint_tab(window: &mut Window, bounds: Bounds<Pixels>, g: &TabGeom, s: &TabStyle) {
    paint_outline(window, tab_fill(bounds, g), None, s.fill);
    if let Some(c) = s.outline {
        paint_outline(
            window,
            tab_stroke(bounds, g, s.outline_width),
            Some(s.outline_width),
            c,
        );
    }
}

/// A body strip: rounded rect with a hairline border, the visible part of a folded or stacked
/// folder's body. Corner radii in clockwise order from top-left.
pub fn paint_body(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    fill: Hsla,
    border: Hsla,
    border_width: Pixels,
) {
    window.paint_quad(quad(
        bounds,
        radii,
        fill,
        Edges::all(border_width),
        border,
        Default::default(),
    ));
}

/// Folded form (parked and context items): tab over a thin sliver of body.
/// `bounds` covers both; the tab is `tab_width` x `tab_height`, the sliver is the rest.
#[allow(clippy::too_many_arguments)]
pub fn paint_folded(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    tab_width: Pixels,
    tab_height: Pixels,
    radius: Pixels,
    style: &TabStyle,
    body: Hsla,
    border: Hsla,
) {
    let body_b = Bounds::new(
        point(bounds.origin.x, bounds.origin.y + tab_height),
        size(bounds.size.width, bounds.size.height - tab_height),
    );
    let r = radius.min(body_b.size.height / 2.);
    paint_body(
        window,
        body_b,
        Corners {
            top_left: px(0.),
            top_right: r,
            bottom_right: r,
            bottom_left: r,
        },
        body,
        border,
        style.outline_width,
    );
    let tab = Bounds::new(bounds.origin, size(tab_width, tab_height));
    paint_tab(window, tab, &TabGeom::for_height(tab_height), style);
}

/// Stacked form (several windows of one kind): folders back to front, each tab further right and
/// one `step` lower, each body strip hidden behind the next folder. `tabs` are (left offset, width)
/// of each tab from `origin`; the last is the front folder, whose body the caller draws below
/// `origin.y + (n-1) * step + tab_height`. Inner tabs slant on both sides.
#[allow(clippy::too_many_arguments)]
pub fn paint_tab_stack(
    window: &mut Window,
    origin: Point<Pixels>,
    width: Pixels,
    tabs: &[(Pixels, Pixels)],
    tab_height: Pixels,
    step: Pixels,
    radius: Pixels,
    styles: &[TabStyle],
    body: Hsla,
    border: Hsla,
) {
    for (i, &(x, w)) in tabs.iter().enumerate() {
        let top = origin.y + step * i as f32;
        let Some(style) = styles.get(i).or(styles.last()) else {
            return;
        };
        let body_top = top + tab_height;
        if i + 1 < tabs.len() {
            // Strip down to where the next folder's body starts (its rounded corners show on top).
            let strip = Bounds::new(point(origin.x, body_top), size(width, step + radius));
            let tl = if i == 0 && x == px(0.) {
                px(0.)
            } else {
                radius
            };
            paint_body(
                window,
                strip,
                Corners {
                    top_left: tl,
                    top_right: radius,
                    bottom_right: px(0.),
                    bottom_left: px(0.),
                },
                body,
                border,
                style.outline_width,
            );
        }
        let mut g = TabGeom::for_height(tab_height);
        g.two_sided = x > px(0.);
        paint_tab(
            window,
            Bounds::new(point(origin.x + x, top), size(w, tab_height)),
            &g,
            style,
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Canvas frame with popouts.
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Right,
    Bottom,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

/// A frame piece cut into the canvas outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notch {
    /// Popout from an edge: `start` is measured from the canvas rect's left (top/bottom edges) or
    /// top (left/right edges), `length` along the edge, `depth` into the canvas. `corner` rounds its
    /// two convex outer corners, `fillet` the two concave joins with the frame edge.
    Edge {
        edge: Edge,
        start: Pixels,
        length: Pixels,
        depth: Pixels,
        corner: Pixels,
        fillet: Pixels,
    },
    /// Piece filling a canvas corner (the minimap): `width` x `height`, one convex corner, two fillets.
    Corner {
        corner: Corner,
        width: Pixels,
        height: Pixels,
        radius: Pixels,
        fillet: Pixels,
    },
}

/// The canvas outline: `rect` with corner radius `radius`, minus the notches. Closed, clockwise.
pub fn canvas_outline(rect: Bounds<Pixels>, radius: Pixels, notches: &[Notch]) -> Option<Outline> {
    let b = bf(rect);
    let (l, t, r, btm) = (
        b.origin.x,
        b.origin.y,
        b.origin.x + b.size.width,
        b.origin.y + b.size.height,
    );
    let rad = f(radius);
    let mut pts: Vec<P> = Vec::new();
    let mut rs: Vec<f32> = Vec::new();
    // Clockwise: TL corner, top edge, TR, right edge, BR, bottom edge, BL, left edge.
    let order = [
        (Corner::TopLeft, Edge::Top),
        (Corner::TopRight, Edge::Right),
        (Corner::BottomRight, Edge::Bottom),
        (Corner::BottomLeft, Edge::Left),
    ];
    for (c, e) in order {
        // Corner (or corner notch). Local frame: corner point, then unit vectors along the incoming
        // edge (a) and the outgoing edge (b), both pointing away from the corner.
        let (cp, a, bv) = match c {
            Corner::TopLeft => (point(l, t), point(0., 1.), point(1., 0.)),
            Corner::TopRight => (point(r, t), point(-1., 0.), point(0., 1.)),
            Corner::BottomRight => (point(r, btm), point(0., -1.), point(-1., 0.)),
            Corner::BottomLeft => (point(l, btm), point(1., 0.), point(0., -1.)),
        };
        let cn = notches.iter().find_map(|n| match *n {
            Notch::Corner {
                corner,
                width,
                height,
                radius,
                fillet,
            } if corner == c => Some((width, height, radius, fillet)),
            _ => None,
        });
        match cn {
            Some((w, h, nr, fl)) => {
                // `a` vertical: the incoming edge is a side, so its run is the piece's height.
                let (along_a, along_b) = if a.x == 0. {
                    (f(h), f(w))
                } else {
                    (f(w), f(h))
                };
                let at =
                    |s: f32, u: f32| point(cp.x + a.x * s + bv.x * u, cp.y + a.y * s + bv.y * u);
                pts.extend([at(along_a, 0.), at(along_a, along_b), at(0., along_b)]);
                rs.extend([f(fl), f(nr), f(fl)]);
            }
            None => {
                pts.push(cp);
                rs.push(rad);
            }
        }
        // Edge notches, in travel order.
        let mut ns: Vec<_> = notches
            .iter()
            .filter_map(|n| match *n {
                Notch::Edge {
                    edge,
                    start,
                    length,
                    depth,
                    corner,
                    fillet,
                } if edge == e => Some((
                    f(start),
                    f(start) + f(length),
                    f(depth),
                    f(corner),
                    f(fillet),
                )),
                _ => None,
            })
            .collect();
        let forward = matches!(e, Edge::Top | Edge::Right);
        ns.sort_by(|x, y| x.0.total_cmp(&y.0));
        if !forward {
            ns.reverse();
        }
        for (s0, s1, d, cr, fl) in ns {
            let at = |s: f32, d: f32| match e {
                Edge::Top => point(l + s, t + d),
                Edge::Right => point(r - d, t + s),
                Edge::Bottom => point(l + s, btm - d),
                Edge::Left => point(l + d, t + s),
            };
            let (a0, a1) = if forward { (s0, s1) } else { (s1, s0) };
            pts.extend([at(a0, 0.), at(a0, d), at(a1, d), at(a1, 0.)]);
            rs.extend([fl, cr, cr, fl]);
        }
    }
    round_corners(&pts, &rs, true)
}

/// Paint the clay frame: everything in `window_bounds` outside `canvas`. Paint it after the canvas
/// surface and dots, so the popouts cover them.
pub fn paint_frame(
    window: &mut Window,
    window_bounds: Bounds<Pixels>,
    canvas: &Outline,
    color: Hsla,
) {
    let mut b = PathBuilder::fill();
    let o = window_bounds.origin;
    let s = window_bounds.size;
    // Outer rect counter-clockwise, canvas clockwise: the canvas is a hole under either fill rule.
    b.move_to(o);
    b.line_to(point(o.x, o.y + s.height));
    b.line_to(point(o.x + s.width, o.y + s.height));
    b.line_to(point(o.x + s.width, o.y));
    b.close();
    canvas.add_to(&mut b);
    if let Ok(path) = b.build() {
        window.paint_path(path, color);
    }
}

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
/// (where world (0,0) is on screen, i.e. the pan). Batched quads, one primitive each. When zoomed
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
/// Every dot is one primitive in gpui's draw-order tree, the largest per-frame cost of the canvas.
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
    let mut y = first(b.origin.y, f(origin.y));
    while y <= b.origin.y + b.size.height {
        let mut x = first(b.origin.x, f(origin.x));
        while x <= b.origin.x + b.size.width {
            if holes.iter().any(|h| h.contains(&point(px(x), px(y)))) {
                x += step;
                continue;
            }
            let q = Bounds::new(point(px(x - d / 2.), px(y - d / 2.)), size(px(d), px(d)));
            window.paint_quad(quad(
                q,
                px(d / 2.),
                color,
                px(0.),
                gpui::transparent_black(),
                Default::default(),
            ));
            x += step;
        }
        y += step;
    }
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
// Rail drawer.
// ---------------------------------------------------------------------------------------------

/// The rail's Add drawer: `panel` is its rectangle, whose left edge sits on the rail's right edge.
/// Right corners are convex (`radius`); at the left the clay flares `fillet` px above and below
/// the panel along the rail edge with concave arcs, so the drawer reads as growing out of the
/// rail. Closed, clockwise; the flares make it `2 * fillet` taller than `panel`.
pub fn rail_drawer(panel: Bounds<Pixels>, radius: Pixels, fillet: Pixels) -> Outline {
    let b = bf(panel);
    let (x0, y0, x1, y1) = (
        b.origin.x,
        b.origin.y,
        b.origin.x + b.size.width,
        b.origin.y + b.size.height,
    );
    let (r, fl) = (f(radius), f(fillet));
    Outline {
        start: point(x0, y0 - fl),
        segs: vec![
            Seg::Arc {
                to: point(x0 + fl, y0),
                radius: fl,
                sweep: false,
            },
            Seg::Line(point(x1 - r, y0)),
            Seg::Arc {
                to: point(x1, y0 + r),
                radius: r,
                sweep: true,
            },
            Seg::Line(point(x1, y1 - r)),
            Seg::Arc {
                to: point(x1 - r, y1),
                radius: r,
                sweep: true,
            },
            Seg::Line(point(x0 + fl, y1)),
            Seg::Arc {
                to: point(x0, y1 + fl),
                radius: fl,
                sweep: false,
            },
            Seg::Line(point(x0, y0 - fl)),
        ],
        closed: true,
    }
}

/// Fill [`rail_drawer`].
pub fn paint_rail_drawer(
    window: &mut Window,
    panel: Bounds<Pixels>,
    radius: Pixels,
    fillet: Pixels,
    c: Hsla,
) {
    paint_outline(window, Some(rail_drawer(panel, radius, fillet)), None, c);
}

fn bf(b: Bounds<Pixels>) -> Bounds<f32> {
    Bounds::new(
        point(f(b.origin.x), f(b.origin.y)),
        size(f(b.size.width), f(b.size.height)),
    )
}

// ---------------------------------------------------------------------------------------------
// run7 G3: side popouts (the btw panel) and the hover half-ring.
// ---------------------------------------------------------------------------------------------

/// `o` mirrored about the vertical line x = `axis` (its arcs turn the other way).
pub fn mirror_x(o: &Outline, axis: f32) -> Outline {
    let m = |p: P| point(2. * axis - p.x, p.y);
    Outline {
        start: m(o.start),
        segs: o
            .segs
            .iter()
            .map(|s| match *s {
                Seg::Line(p) => Seg::Line(m(p)),
                Seg::Arc { to, radius, sweep } => Seg::Arc {
                    to: m(to),
                    radius,
                    sweep: !sweep,
                },
            })
            .collect(),
        closed: o.closed,
    }
}

/// The hairline of a popout built closed with its last segment along the edge it grows from:
/// the same path without that segment, open (the edge itself is the window's border).
pub fn rim(o: &Outline) -> Outline {
    let mut segs = o.segs.clone();
    segs.pop();
    Outline {
        start: o.start,
        segs,
        closed: false,
    }
}

/// Which way a side popout grows out of a window edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A panel growing out of a vertical window edge: `panel` is its rectangle, touching the edge on
/// the `side` it grows away from (Left: its right edge is the window's left edge). Outer corners
/// convex (`radius`), concave `fillet` joins above and below along the edge, like the rail
/// drawer. Closed; the last segment runs along the edge.
pub fn side_popout(panel: Bounds<Pixels>, radius: Pixels, fillet: Pixels, side: Side) -> Outline {
    match side {
        Side::Right => rail_drawer(panel, radius, fillet),
        Side::Left => {
            let edge = panel.origin.x + panel.size.width;
            let flipped = Bounds::new(point(edge, panel.origin.y), panel.size);
            mirror_x(&rail_drawer(flipped, radius, fillet), f(edge))
        }
    }
}

/// The hover half-ring in `b` (JOIN + DISC wide, twice that tall): concave `join` arcs leave the
/// edge at the top and bottom, a half disc between them. Grows out of `b`'s left edge for
/// `Side::Right`, its right edge for `Side::Left`. Closed; the last segment runs along the edge.
pub fn half_ring(b: Bounds<Pixels>, join: Pixels, side: Side) -> Outline {
    let b = bf(b);
    let (x0, y0, h, j) = (b.origin.x, b.origin.y, b.size.height, f(join));
    let r = (h - 2. * j) / 2.;
    // The half disc as two quarter arcs: one arc of exactly half a turn has no unique centre.
    let right = Outline {
        start: point(x0, y0),
        segs: vec![
            Seg::Arc {
                to: point(x0 + j, y0 + j),
                radius: j,
                sweep: false,
            },
            Seg::Arc {
                to: point(x0 + j + r, y0 + h / 2.),
                radius: r,
                sweep: true,
            },
            Seg::Arc {
                to: point(x0 + j, y0 + h - j),
                radius: r,
                sweep: true,
            },
            Seg::Arc {
                to: point(x0, y0 + h),
                radius: j,
                sweep: false,
            },
            Seg::Line(point(x0, y0)),
        ],
        closed: true,
    };
    match side {
        Side::Right => right,
        Side::Left => {
            // Built growing right from the box's right edge, then mirrored onto the box.
            let edge = x0 + b.size.width;
            let moved = Outline {
                start: point(right.start.x + b.size.width, right.start.y),
                segs: right
                    .segs
                    .iter()
                    .map(|s| match *s {
                        Seg::Line(p) => Seg::Line(point(p.x + b.size.width, p.y)),
                        Seg::Arc { to, radius, sweep } => Seg::Arc {
                            to: point(to.x + b.size.width, to.y),
                            radius,
                            sweep,
                        },
                    })
                    .collect(),
                closed: true,
            };
            mirror_x(&moved, edge)
        }
    }
}

/// Fill `o` with `fill`, then stroke its [`rim`] with `line` (`width`, 1 px floor).
pub fn paint_popout(window: &mut Window, o: Outline, fill: Hsla, line: Hsla, width: Pixels) {
    let edge = rim(&o);
    paint_outline(window, Some(o), None, fill);
    paint_outline(window, Some(edge), Some(hairline(width)), line);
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
    for [a, b] in dashes(points, dash, gap) {
        paint_boxy_line(window, &[a, b], px(0.), width, color);
    }
}

#[cfg(test)]
mod dash_tests {
    use super::*;

    #[test]
    fn dashes_keep_their_rhythm_round_a_corner() {
        let p = |x: f32, y: f32| point(px(x), px(y));
        let d = dashes(&[p(0., 0.), p(7., 0.), p(7., 10.)], 5., 5.);
        let flat: Vec<_> = d
            .iter()
            .map(|[a, b]| (f(a.x), f(a.y), f(b.x), f(b.y)))
            .collect();
        // 0-5 on the first leg; the gap runs 5-7 and 3 px down; the next dash at y 3..8.
        assert_eq!(flat, [(0., 0., 5., 0.), (7., 3., 7., 8.)]);
        assert!(dashes(&[p(0., 0.), p(10., 0.)], 0., 5.).is_empty());
        // Far from the origin f32 steps get coarse: the loop must still end (it used to stall
        // with zero-length dashes and grow without bound), a bounded number of pieces.
        let far = dashes(&[p(90_000., 0.), p(90_000., 5_000.)], 1.37, 4.11);
        assert!(far.len() < 2_000, "{}", far.len());
    }

    #[test]
    fn a_segment_past_f32_step_precision_still_ends() {
        // Review P3: past 2^18 px `t + 0.015 == t` in f32, so the 1e-2 px minimum step stalled
        // (in a gap: a hang; in a dash: endless pieces, the run-7 OOM). Both cases from the
        // review's simulation; they must end with a bounded number of pieces.
        let p = |x: f32| point(px(x), px(0.));
        for (pts, dash, gap) in [
            (vec![p(0.), p(3.3), p(300_003.3)], 5., 5.),
            (vec![p(0.), p(1.7), p(1_200_001.7)], 12.5, 12.5),
        ] {
            let d = dashes(&pts, dash, gap);
            assert!(d.len() <= MAX_DASH_PIECES, "{}", d.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let mut g = if h == 58. {
                TabGeom::reader(px(h))
            } else {
                TabGeom::for_height(px(h))
            };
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

    fn bx(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn the_half_ring_grows_out_of_its_edge_and_back() {
        // 66 x 132: 14 px joins, a 52 px disc (the preview's ring).
        let r = half_ring(bx(100., 0., 66., 132.), px(14.), Side::Right);
        let (lo, hi) = r.extent();
        assert!(
            (lo.x - 100.).abs() < 0.5 && (hi.x - 166.).abs() < 0.5,
            "{lo:?} {hi:?}"
        );
        assert!(lo.y.abs() < 0.5 && (hi.y - 132.).abs() < 0.5);
        // Both ends sit on the edge, so the rim (no last segment) leaves the edge open.
        assert_eq!(rim(&r).end(), point(100., 132.));
        // The left ring covers the box too, growing out of its right edge.
        let l = half_ring(bx(34., 0., 66., 132.), px(14.), Side::Left);
        let (lo, hi) = l.extent();
        assert!(
            (lo.x - 34.).abs() < 0.5 && (hi.x - 100.).abs() < 0.5,
            "{lo:?} {hi:?}"
        );
        assert_eq!(l.start, point(100., 0.));
    }

    #[test]
    fn a_left_popout_is_the_rail_drawer_mirrored_onto_its_rect() {
        let o = side_popout(bx(0., 20., 300., 100.), px(18.), px(20.), Side::Left);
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
