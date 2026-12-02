//! The canvas frame with its notches, the rail drawer and the side popouts.

use super::*;
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Window, point, size};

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

pub(super) fn bf(b: Bounds<Pixels>) -> Bounds<f32> {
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
