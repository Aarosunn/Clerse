use super::*;
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Window, point, size};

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notch {
    Edge {
        edge: Edge,
        start: Pixels,
        length: Pixels,
        depth: Pixels,
        corner: Pixels,
        fillet: Pixels,
    },
    Corner {
        corner: Corner,
        width: Pixels,
        height: Pixels,
        radius: Pixels,
        fillet: Pixels,
    },
}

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
    let order = [
        (Corner::TopLeft, Edge::Top),
        (Corner::TopRight, Edge::Right),
        (Corner::BottomRight, Edge::Bottom),
        (Corner::BottomLeft, Edge::Left),
    ];
    for (c, e) in order {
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

thread_local! {
    static FRAME: RefCell<Kept<(Bounds<Pixels>, Outline)>> = const { RefCell::new(Kept::new()) };
}

pub fn paint_frame(
    window: &mut Window,
    window_bounds: Bounds<Pixels>,
    canvas: &Outline,
    color: Hsla,
) {
    let path = FRAME.with_borrow_mut(|kept| {
        let cut = || {
            let mut b = PathBuilder::fill();
            let o = window_bounds.origin;
            let s = window_bounds.size;
            b.move_to(o);
            b.line_to(point(o.x, o.y + s.height));
            b.line_to(point(o.x + s.width, o.y + s.height));
            b.line_to(point(o.x + s.width, o.y));
            b.close();
            canvas.add_to(&mut b);
            Some(((window_bounds, canvas.clone()), b.build().ok()?))
        };
        let path = kept.path(|(w, c)| *w == window_bounds && c == canvas, cut);
        path.cloned()
    });
    if let Some(path) = path {
        window.paint_path(path, color);
    }
}

pub fn rail_drawer(panel: Bounds<Pixels>, radius: Pixels, fillet: Pixels) -> Outline {
    drawer(panel, radius, fillet, fillet)
}

fn drawer(panel: Bounds<Pixels>, radius: Pixels, fillet: Pixels, edge_left: Pixels) -> Outline {
    let b = bf(panel);
    let (x0, y0, x1, y1) = (
        b.origin.x,
        b.origin.y,
        b.origin.x + b.size.width,
        b.origin.y + b.size.height,
    );
    let (r, fl) = (f(radius), f(fillet));
    let foot = f(edge_left).clamp(-r, fl);
    let mut o = Outline {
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
            Seg::Line(point(x0 + foot.abs(), y1)),
            Seg::Arc {
                to: point(x0, y1 + foot),
                radius: foot.abs(),
                sweep: foot < 0.,
            },
        ],
        closed: true,
    };
    if f(edge_left) < foot {
        o.segs.push(Seg::Line(point(x0, y1 + f(edge_left))));
    }
    o.segs.push(Seg::Line(o.start));
    o
}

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

pub fn rim(o: &Outline) -> Outline {
    let mut segs = o.segs.clone();
    segs.pop();
    Outline {
        start: o.start,
        segs,
        closed: false,
    }
}

pub fn side_popout(
    panel: Bounds<Pixels>,
    radius: Pixels,
    fillet: Pixels,
    edge_left: Pixels,
) -> Outline {
    let edge = panel.origin.x + panel.size.width;
    let flipped = Bounds::new(point(edge, panel.origin.y), panel.size);
    mirror_x(&drawer(flipped, radius, fillet, edge_left), f(edge))
}

pub fn paint_popout(window: &mut Window, o: Outline, fill: Hsla, line: Hsla, width: Pixels) {
    let edge = rim(&o);
    paint_outline(window, Some(o), None, fill);
    paint_outline(window, Some(edge), Some(hairline(width)), line);
}
