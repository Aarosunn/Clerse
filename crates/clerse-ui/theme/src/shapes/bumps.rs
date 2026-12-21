//! C0: shapes that bulge out of a window edge: the hover radial's arc bump (artifact `.rhub`,
//! index.html 3202) and the composer's suggestion bulge (`.cpop.csug`, 1047-1052). Both are
//! closed with their last segment along the edge they grow from, so [`rim`] strokes the rest.

use super::*;
use crate::tokens::{FAN_BUMP_DISC, FAN_BUMP_INSET, FAN_BUMP_JOIN};
use gpui::{Bounds, point};

/// How far inside the window's outer edge the bump starts: the centre of its 2 px border
/// (the artifact's path starts at x = -1).
const BUMP_EDGE_IN: f32 = 1.;

/// The radial's bump at `anchor` (the middle of the window's outer edge on `side`), `k` px per
/// design px: concave `FAN_BUMP_JOIN` joins leave the edge, then a cap of a `FAN_BUMP_DISC`
/// radius disc centred `FAN_BUMP_INSET` inside the window. At zoom 1 that is the artifact's
/// `M-1 0 A10 10 0 0 0 5.2 9.25 A40 40 0 0 1 5.2 83.25 A10 10 0 0 0 -1 92.5` around y = 46.25.
pub fn arc_bump(anchor: P, side: Side, k: f32) -> Outline {
    let (disc, join) = (FAN_BUMP_DISC * k, FAN_BUMP_JOIN * k);
    // Built for Side::Right (growing to +x), then mirrored for Left.
    let edge = anchor.x - BUMP_EDGE_IN * k;
    let disc_c = point(anchor.x - FAN_BUMP_INSET * k, anchor.y);
    // A join circle touches the edge line and the disc from outside.
    let join_cx = edge + join;
    let dx = join_cx - disc_c.x;
    let dy = ((disc + join).powi(2) - dx * dx).max(0.).sqrt();
    let s = disc / (disc + join);
    let touch = |sign: f32| point(disc_c.x + dx * s, disc_c.y + sign * dy * s);
    let right = Outline {
        start: point(edge, anchor.y - dy),
        segs: vec![
            Seg::Arc {
                to: touch(-1.),
                radius: join,
                sweep: false,
            },
            Seg::Arc {
                to: touch(1.),
                radius: disc,
                sweep: true,
            },
            Seg::Arc {
                to: point(edge, anchor.y + dy),
                radius: join,
                sweep: false,
            },
            Seg::Line(point(edge, anchor.y - dy)),
        ],
        closed: true,
    };
    match side {
        Side::Right => right,
        Side::Left => mirror_x(&right, anchor.x),
    }
}

/// Half the height of [`arc_bump`] (where its joins leave the edge), design px times `k`.
pub fn arc_bump_half_h(k: f32) -> f32 {
    let dx = FAN_BUMP_INSET - BUMP_EDGE_IN + FAN_BUMP_JOIN;
    ((FAN_BUMP_DISC + FAN_BUMP_JOIN).powi(2) - dx * dx).sqrt() * k
}

/// A body `body` growing up out of a horizontal edge at its bottom (the composer's top edge):
/// convex `radius` top corners, concave `join` arcs at the bottom left and right that run out
/// along the edge. Closed; the last segment runs along the edge, `2 * join` wider than `body`.
pub fn top_bulge(body: Bounds<f32>, radius: f32, join: f32) -> Outline {
    let (x0, y0) = (body.origin.x, body.origin.y);
    let (x1, y1) = (x0 + body.size.width, y0 + body.size.height);
    // A body lower than its joins (an empty list) gets joins as tall as it, and square corners.
    let join = join.min(body.size.height.max(0.));
    let r = radius
        .min(body.size.width / 2.)
        .min(body.size.height - join)
        .max(0.);
    Outline {
        start: point(x0 - join, y1),
        segs: vec![
            Seg::Arc {
                to: point(x0, y1 - join),
                radius: join,
                sweep: false,
            },
            Seg::Line(point(x0, y0 + r)),
            Seg::Arc {
                to: point(x0 + r, y0),
                radius: r,
                sweep: true,
            },
            Seg::Line(point(x1 - r, y0)),
            Seg::Arc {
                to: point(x1, y0 + r),
                radius: r,
                sweep: true,
            },
            Seg::Line(point(x1, y1 - join)),
            Seg::Arc {
                to: point(x1 + join, y1),
                radius: join,
                sweep: false,
            },
            Seg::Line(point(x0 - join, y1)),
        ],
        closed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn close(a: P, x: f32, y: f32) -> bool {
        (a.x - x).abs() < 0.05 && (a.y - y).abs() < 0.05
    }

    #[test]
    fn the_bump_matches_the_artifact_path() {
        // The artifact's path, shifted so the anchor (edge middle) is the origin.
        let o = arc_bump(point(0., 0.), Side::Right, 1.);
        assert!(close(o.start, -1., -46.25), "{:?}", o.start);
        let tos: Vec<P> = o.segs.iter().map(Seg::to).collect();
        assert!(close(tos[0], 5.2, -37.), "{:?}", tos[0]);
        assert!(close(tos[1], 5.2, 37.), "{:?}", tos[1]);
        assert!(close(tos[2], -1., 46.25), "{:?}", tos[2]);
        // The cap reaches 30 px out: a 40 px disc centred 10 px inside the edge.
        let (_, hi) = o.extent();
        assert!((hi.x - 30.).abs() < 0.2, "{hi:?}");
        assert!((arc_bump_half_h(1.) - 46.25).abs() < 0.01);
    }

    #[test]
    fn the_left_bump_mirrors_the_right_one_about_the_anchor() {
        let o = arc_bump(point(100., 50.), Side::Left, 1.);
        assert!(close(o.start, 101., 3.75), "{:?}", o.start);
        let (lo, _) = o.extent();
        assert!((lo.x - 70.).abs() < 0.2, "{lo:?}");
    }

    #[test]
    fn the_bump_scales_with_zoom() {
        let o = arc_bump(point(0., 0.), Side::Right, 0.5);
        assert!(close(o.start, -0.5, -23.125), "{:?}", o.start);
        assert!((arc_bump_half_h(0.5) - 23.125).abs() < 0.01);
    }

    #[test]
    fn the_bulge_has_round_top_corners_and_joins_out_along_the_edge() {
        let body = Bounds::new(point(100., 40.), size(300., 60.));
        let o = top_bulge(body, 12., 14.);
        assert!(close(o.start, 86., 100.));
        assert!(close(o.end(), 86., 100.), "closed along the edge");
        let (lo, hi) = o.extent();
        assert!(close(lo, 86., 40.), "{lo:?}");
        assert!(close(hi, 414., 100.), "{hi:?}");
        // The joins meet the body's sides 14 px above the edge.
        let tos: Vec<P> = o.segs.iter().map(Seg::to).collect();
        assert!(close(tos[0], 100., 86.));
        assert!(close(tos[6], 414., 100.));
    }

    #[test]
    fn a_bulge_lower_than_its_joins_shrinks_them_and_stays_inside_its_body() {
        // An empty suggestion list: 10 tall (its padding), with 14 px joins and 12 px corners.
        for h in [10., 0.] {
            let body = Bounds::new(point(100., 40.), size(300., h));
            let o = top_bulge(body, 12., 14.);
            for seg in &o.segs {
                if let Seg::Arc { radius, .. } = seg {
                    assert!(*radius >= 0., "h {h}: radius {radius}");
                }
            }
            let (lo, hi) = o.extent();
            assert!(
                lo.y >= 40. - 0.01 && hi.y <= 40. + h + 0.01,
                "h {h}: {lo:?} {hi:?}"
            );
            // The joins shrink to the body's height.
            assert!(close(o.start, 100. - h, 40. + h), "h {h}: {:?}", o.start);
        }
    }
}
