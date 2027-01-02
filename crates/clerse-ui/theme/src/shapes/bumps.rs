use super::*;
use crate::tokens::{FAN_BUMP_DISC, FAN_BUMP_INSET, FAN_BUMP_JOIN};
use gpui::{Bounds, point};

const BUMP_EDGE_IN: f32 = 1.;

pub fn arc_bump(anchor: P, k: f32) -> Outline {
    let (disc, join) = (FAN_BUMP_DISC * k, FAN_BUMP_JOIN * k);
    let edge = anchor.x + BUMP_EDGE_IN * k;
    let disc_c = point(anchor.x + FAN_BUMP_INSET * k, anchor.y);
    let join_cx = edge - join;
    let dx = join_cx - disc_c.x;
    let dy = ((disc + join).powi(2) - dx * dx).max(0.).sqrt();
    let s = disc / (disc + join);
    let touch = |sign: f32| point(disc_c.x + dx * s, disc_c.y + sign * dy * s);
    Outline {
        start: point(edge, anchor.y - dy),
        segs: vec![
            Seg::Arc {
                to: touch(-1.),
                radius: join,
                sweep: true,
            },
            Seg::Arc {
                to: touch(1.),
                radius: disc,
                sweep: false,
            },
            Seg::Arc {
                to: point(edge, anchor.y + dy),
                radius: join,
                sweep: true,
            },
            Seg::Line(point(edge, anchor.y - dy)),
        ],
        closed: true,
    }
}

pub fn arc_bump_half_h(k: f32) -> f32 {
    let dx = FAN_BUMP_INSET - BUMP_EDGE_IN + FAN_BUMP_JOIN;
    ((FAN_BUMP_DISC + FAN_BUMP_JOIN).powi(2) - dx * dx).sqrt() * k
}

pub fn top_bulge(body: Bounds<f32>, radius: f32, join: f32) -> Outline {
    let (x0, y0) = (body.origin.x, body.origin.y);
    let (x1, y1) = (x0 + body.size.width, y0 + body.size.height);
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardSide {
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub radius: f32,
}

const POPOUT_OVERLAP: f32 = 1.;

pub fn card_popout(card: CardSide, popout: Bounds<f32>, radius: f32, join: f32) -> Outline {
    let (top, bottom) = (popout.top(), popout.bottom());
    let right = popout.right();
    let above = join_to_card(top - card.top, card.radius, join)
        .map(|p| point(card.right + p.x, card.top + p.y));
    let below = join_to_card(card.bottom - bottom, card.radius, join)
        .map(|p| point(card.right + p.x, card.bottom - p.y));
    let straight_from = above[0].y.max(card.top + card.radius);
    let straight_to = below[0].y.min(card.bottom - card.radius);
    let inside = card.right - POPOUT_OVERLAP;
    let arc = |to, radius, sweep| Seg::Arc { to, radius, sweep };
    Outline {
        start: above[0],
        segs: vec![
            arc(above[1], join, false),
            Seg::Line(above[2]),
            arc(above[3], join, true),
            Seg::Line(point(right - radius, top)),
            arc(point(right, top + radius), radius, true),
            Seg::Line(point(right, bottom - radius)),
            arc(point(right - radius, bottom), radius, true),
            Seg::Line(below[3]),
            arc(below[2], join, true),
            Seg::Line(below[1]),
            arc(below[0], join, false),
            Seg::Line(point(card.right, straight_to)),
            Seg::Line(point(inside, straight_to)),
            Seg::Line(point(inside, straight_from)),
            Seg::Line(point(card.right, straight_from)),
            Seg::Line(above[0]),
        ],
        closed: true,
    }
}

fn join_to_card(below_corner: f32, card_radius: f32, join: f32) -> [P; 4] {
    let reach = card_radius + join;
    let over = (reach - below_corner).clamp(0., reach);
    let along = (reach * reach - over * over).sqrt();
    let level = below_corner.max(0.);
    let center = point(along - card_radius, level - join);
    let step = (-below_corner / 2.).clamp(0., join);
    let side = (join * join - (join - step).powi(2)).sqrt();
    [
        point(
            center.x - join * along / reach,
            center.y + join * over / reach,
        ),
        point(center.x + side, level - step),
        point(center.x + side, below_corner + step),
        point(center.x + 2. * side, below_corner),
    ]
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
        let o = arc_bump(point(0., 0.), 1.);
        assert!(close(o.start, 1., -46.25), "{:?}", o.start);
        let tos: Vec<P> = o.segs.iter().map(Seg::to).collect();
        assert!(close(tos[0], -5.2, -37.), "{:?}", tos[0]);
        assert!(close(tos[1], -5.2, 37.), "{:?}", tos[1]);
        assert!(close(tos[2], 1., 46.25), "{:?}", tos[2]);
        let (lo, _) = o.extent();
        assert!((lo.x + 30.).abs() < 0.2, "{lo:?}");
        assert!((arc_bump_half_h(1.) - 46.25).abs() < 0.01);
    }

    #[test]
    fn the_bump_scales_with_zoom() {
        let o = arc_bump(point(0., 0.), 0.5);
        assert!(close(o.start, 0.5, -23.125), "{:?}", o.start);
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
        let tos: Vec<P> = o.segs.iter().map(Seg::to).collect();
        assert!(close(tos[0], 100., 86.));
        assert!(close(tos[6], 414., 100.));
    }

    const CARD: CardSide = CardSide {
        right: 56.,
        top: 100.,
        bottom: 316.,
        radius: 14.,
    };

    fn popout(top: f32) -> Outline {
        let b = Bounds::new(point(CARD.right, top), size(188., 52.));
        card_popout(CARD, b, 12., 11.)
    }

    fn whole(o: &Outline) -> bool {
        let points = o.flatten();
        o.to_path(None).is_some() && points.iter().all(|p| p.x.is_finite() && p.y.is_finite())
    }

    #[test]
    fn a_popout_beside_the_straight_side_has_a_concave_corner_above_and_below() {
        let o = popout(150.);
        assert!(whole(&o));
        assert!(close(o.start, 56., 139.), "{:?}", o.start);
        assert!(close(o.segs[0].to(), 67., 150.), "{:?}", o.segs[0]);
        assert!(close(o.segs[9].to(), 67., 202.), "{:?}", o.segs[9]);
        assert!(close(o.segs[10].to(), 56., 213.), "{:?}", o.segs[10]);
        let (lo, hi) = o.extent();
        assert!(
            close(lo, 55., 139.) && close(hi, 244., 213.),
            "{lo:?} {hi:?}"
        );
    }

    #[test]
    fn a_popout_over_a_round_corner_starts_where_the_cards_edge_is_still_flat() {
        for over in [0., 2., 5.] {
            let o = popout(CARD.top - over);
            assert!(whole(&o), "{over}");
            assert!(close(o.start, 42., 100.), "{over}: {:?}", o.start);
            let (lo, _) = o.extent();
            assert!(close(lo, 42., 100. - over), "{over}: {lo:?}");
            let o = popout(CARD.bottom + over - 52.);
            assert!(
                close(o.segs[10].to(), 42., 316.),
                "{over}: {:?}",
                o.segs[10]
            );
            let (lo, hi) = o.extent();
            assert!((lo.x - 42.).abs() < 0.05, "{over}: {lo:?}");
            assert!((hi.y - 316. - over).abs() < 0.05, "{over}: {hi:?}");
        }
    }

    #[test]
    fn a_popout_that_glides_over_a_round_corner_touches_it_all_the_way() {
        let center = point(CARD.right - CARD.radius, CARD.top + CARD.radius);
        for top in 101..125 {
            let o = popout(top as f32);
            let off = sub(o.start, center);
            assert!(
                (len(off) - CARD.radius).abs() < 0.01,
                "{top}: {:?}",
                o.start
            );
            assert!(whole(&o), "{top}");
        }
    }

    #[test]
    fn a_popout_far_past_its_card_still_has_a_shape() {
        for top in [0., 50., 300., 400.] {
            assert!(whole(&popout(top)), "{top}");
        }
    }

    #[test]
    fn a_bulge_lower_than_its_joins_shrinks_them_and_stays_inside_its_body() {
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
            assert!(close(o.start, 100. - h, 40. + h), "h {h}: {:?}", o.start);
        }
    }
}
