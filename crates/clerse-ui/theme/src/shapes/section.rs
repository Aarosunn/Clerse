use super::*;
use crate::tokens::{OUTLINE_JOIN, SECTION_RADIUS, SECTION_TAB};
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, point, px};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Line(P),
    Quad(P, P),
    Cubic(P, P, P),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CurvePath {
    pub start: P,
    pub curves: Vec<Curve>,
}

pub fn section_outline(w: f32, h: f32, tab_w: f32) -> CurvePath {
    let (r, t) = (SECTION_RADIUS, -SECTION_TAB);
    let p = |x: f32, y: f32| point(x, y);
    CurvePath {
        start: p(0., h - r),
        curves: vec![
            Curve::Line(p(0., t + 6.)),
            Curve::Quad(p(0., t), p(6., t)),
            Curve::Line(p(tab_w - 60., t)),
            Curve::Cubic(
                p(tab_w - 46., t),
                p(tab_w - 41., t + 7.),
                p(tab_w - 36., t + 16.),
            ),
            Curve::Cubic(
                p(tab_w - 31., t + 25.),
                p(tab_w - 24., 0.),
                p(tab_w - 8., 0.),
            ),
            Curve::Line(p(w - r, 0.)),
            Curve::Quad(p(w, 0.), p(w, r)),
            Curve::Line(p(w, h - r)),
            Curve::Quad(p(w, h), p(w - r, h)),
            Curve::Line(p(r, h)),
            Curve::Quad(p(0., h), p(0., h - r)),
        ],
    }
}

pub fn plain_outline(w: f32, h: f32, half_line: f32) -> CurvePath {
    let (lo, r) = (point(half_line, half_line), SECTION_RADIUS);
    let hi = point(w - half_line, h - half_line);
    let mut curves = vec![];
    let mut to = |from: P, corner: P, end: P| {
        curves.extend([Curve::Line(from), quarter(from, corner, end)]);
    };
    to(point(lo.x, r), lo, point(r, lo.y));
    to(point(w - r, lo.y), point(hi.x, lo.y), point(hi.x, r));
    to(point(hi.x, h - r), hi, point(w - r, hi.y));
    to(point(r, hi.y), point(lo.x, hi.y), point(lo.x, h - r));
    CurvePath {
        start: point(lo.x, h - r),
        curves,
    }
}

fn quarter(from: P, corner: P, to: P) -> Curve {
    const KAPPA: f32 = 0.5523;
    let toward = |p: P| {
        point(
            p.x + (corner.x - p.x) * KAPPA,
            p.y + (corner.y - p.y) * KAPPA,
        )
    };
    Curve::Cubic(toward(from), toward(to), to)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bulge {
    pub top: f32,
    pub bottom: f32,
    pub out: f32,
    pub radius: f32,
}

const BULGE_MIN: f32 = 8.;

/// Where bulges overlap the deepest counts, and a gap too small for two joins is filled.
fn steps(bulges: &[Bulge], lo: f32, hi: f32) -> Vec<Bulge> {
    let mut all: Vec<Bulge> = (bulges.iter())
        .map(|b| Bulge {
            top: b.top.max(lo),
            bottom: b.bottom.min(hi),
            ..*b
        })
        .filter(|b| b.out > 0.5 && b.bottom - b.top >= BULGE_MIN)
        .collect();
    all.sort_by(|a, b| a.top.total_cmp(&b.top));
    let mut lowest = 0;
    for i in 1..all.len() {
        let (above, below) = (all[lowest], all[i]);
        let gap = below.top - above.bottom;
        if gap > 0. && gap < 2. * OUTLINE_JOIN {
            if above.out < below.out {
                all[lowest].bottom = below.top;
            } else {
                all[i].top = above.bottom;
            }
        }
        if below.bottom > above.bottom {
            lowest = i;
        }
    }
    let mut ys: Vec<f32> = all.iter().flat_map(|b| [b.top, b.bottom]).collect();
    ys.sort_by(f32::total_cmp);
    ys.dedup();
    let mut steps: Vec<Bulge> = vec![];
    for y in ys.windows(2) {
        let middle = (y[0] + y[1]) / 2.;
        let (out, radius) = (all.iter())
            .filter(|b| b.top <= middle && middle <= b.bottom)
            .max_by(|a, b| a.out.total_cmp(&b.out))
            .map_or((0., 0.), |b| (b.out, b.radius));
        match steps.last_mut() {
            Some(s) if (s.out - out).abs() < 0.5 => {
                s.bottom = y[1];
                s.radius = s.radius.min(radius);
            }
            _ => steps.push(Bulge {
                top: y[0],
                bottom: y[1],
                out,
                radius,
            }),
        }
    }
    steps
}

const TAB_STRETCH: f32 = 1.7;

pub fn window_tab_outline(w: f32, h: f32, cover: f32) -> CurvePath {
    let sx = (w / 300.).min(TAB_STRETCH);
    let p = |x: f32, y: f32| {
        let x = if x < 150. {
            x * sx
        } else {
            w - (300. - x) * sx
        };
        point(x, y * h / 42.)
    };
    let low = |x: f32| point(x, h + cover);
    CurvePath {
        start: low(0.),
        curves: vec![
            Curve::Line(p(0., 11.)),
            Curve::Quad(p(0., 0.), p(11., 0.)),
            Curve::Line(p(236., 0.)),
            Curve::Cubic(p(251., 0.), p(256., 9.), p(261., 21.)),
            Curve::Cubic(p(266., 33.), p(273., 42.), p(290., 42.)),
            Curve::Line(low(w - 10. * sx)),
        ],
    }
}

pub fn tile_tab_outline(w: f32, h: f32, cover: f32) -> CurvePath {
    let p = |x: f32, y: f32| point(x, y);
    CurvePath {
        start: p(0., h + cover),
        curves: vec![
            Curve::Line(p(0., 6.)),
            Curve::Quad(p(0., 0.), p(6., 0.)),
            Curve::Line(p(w - 64., 0.)),
            Curve::Cubic(p(w - 49., 0.), p(w - 44., h * 0.21), p(w - 39., h / 2.)),
            Curve::Cubic(p(w - 34., h * 0.79), p(w - 27., h), p(w - 10., h)),
            Curve::Line(p(w - 10., h + cover)),
        ],
    }
}

pub fn stack_tab_outline(w: f32, h: f32, tail: f32, cover: f32) -> CurvePath {
    let (sx, sy) = (tail / 36., h / 34.);
    let c = |x: f32, y: f32| point(w - 1. + x * sx, y * sy);
    CurvePath {
        start: point(0., h + cover),
        curves: vec![
            Curve::Line(point(0., 6.)),
            Curve::Quad(point(0., 0.), point(6., 0.)),
            Curve::Line(c(0., 0.)),
            Curve::Cubic(c(8.4, 0.), c(11.2, 7.3), c(14., 17.)),
            Curve::Cubic(c(16.8, 26.7), c(20.8, 34.), c(30.4, 34.)),
            Curve::Line(point(w - 1. + 30.4 * sx, h + cover)),
        ],
    }
}

pub fn card_tab_outline(w: f32, h: f32) -> CurvePath {
    let (sx, sy) = (31. / 36., h / 34.);
    let x0 = w - 30.4 * sx;
    let c = |x: f32, y: f32| point(x0 + x * sx, y * sy);
    CurvePath {
        start: point(0., h),
        curves: vec![
            Curve::Line(point(0., 6.)),
            Curve::Quad(point(0., 0.), point(6., 0.)),
            Curve::Line(c(0., 0.)),
            Curve::Cubic(c(8.4, 0.), c(11.2, 7.3), c(14., 17.)),
            Curve::Cubic(c(16.8, 26.7), c(20.8, 34.), c(30.4, 34.)),
        ],
    }
}

impl CurvePath {
    pub fn left_side_round(self, bulges: &[Bulge]) -> Self {
        let Some((&Curve::Line(top), rest)) = self.curves.split_first() else {
            return self;
        };
        let foot = self.start;
        let mut steps = steps(bulges, top.y.max(0.) + 6., foot.y - 4.);
        let Some(last) = steps.last().copied() else {
            return self;
        };
        steps.push(Bulge {
            top: last.bottom,
            out: 0.,
            ..last
        });
        let (mut points, mut radii) = (vec![top], vec![0.]);
        let mut above = Bulge { out: 0., ..last };
        for s in steps {
            let (near, far) = if s.out > above.out {
                (OUTLINE_JOIN, s.radius)
            } else {
                (above.radius, OUTLINE_JOIN)
            };
            let x = |out: f32| if out > 0. { -out } else { foot.x };
            points.extend([above.out, s.out].map(|out| point(x(out), s.top)));
            radii.extend([near, far]);
            above = s;
        }
        points.push(foot);
        radii.push(0.);
        points.reverse();
        radii.reverse();
        let Some(side) = round_corners(&points, &radii, false) else {
            return self;
        };
        let mut from = side.start;
        let side = side.segs.iter().map(|seg| {
            let to = seg.to();
            let curve = match *seg {
                Seg::Line(to) => Curve::Line(to),
                Seg::Arc { to, radius, sweep } => {
                    let c = arc_center(from, to, radius, sweep);
                    quarter(from, point(from.x + to.x - c.x, from.y + to.y - c.y), to)
                }
            };
            from = to;
            curve
        });
        CurvePath {
            start: foot,
            curves: side.chain(rest.iter().copied()).collect(),
        }
    }

    fn kept(&self, pen: Option<Pixels>, bounds: Bounds<Pixels>, k: f32) -> Option<gpui::Path> {
        CURVES.with_borrow_mut(|kept| {
            let cut = || {
                let b = pen.map_or_else(PathBuilder::fill, PathBuilder::stroke);
                let path = self.path(b, Point::default(), k)?;
                Some(((self.clone(), k, pen), path))
            };
            let path = kept.path(|(s, at, w)| *at == k && *w == pen && s == self, cut);
            path.map(|p| p.moved(bounds.origin))
        })
    }

    fn path(&self, mut b: PathBuilder, at: Point<Pixels>, k: f32) -> Option<gpui::Path> {
        let q = |p: P| at + point(px(p.x * k), px(p.y * k));
        b.move_to(q(self.start));
        for c in &self.curves {
            match *c {
                Curve::Line(to) => b.line_to(q(to)),
                Curve::Quad(c, to) => b.curve_to(q(to), q(c)),
                Curve::Cubic(a, c, to) => b.cubic_bezier_to(q(to), q(a), q(c)),
            }
        }
        b.close();
        b.build().ok()
    }
}

type CurveKey = (CurvePath, f32, Option<Pixels>);

thread_local! {
    static CURVES: RefCell<Kept<CurveKey>> = const { RefCell::new(Kept::new()) };
}

pub fn paint_curves(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    shape: &CurvePath,
    k: f32,
    fill: impl Into<gpui::Background>,
    line: Option<(f32, Hsla)>,
) {
    let mut paint = |pen: Option<Pixels>, color: gpui::Background| {
        if let Some(path) = shape.kept(pen, bounds, k) {
            window.paint_path(path, color);
        }
    };
    paint(None, fill.into());
    if let Some((w, c)) = line {
        paint(Some(hairline(px(w * k))), c.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sections_outline_is_the_pages_path() {
        let o = section_outline(600., 400., 200.);
        let ends: Vec<(f32, f32)> = (o.curves.iter())
            .map(|c| match *c {
                Curve::Line(p) | Curve::Quad(_, p) | Curve::Cubic(_, _, p) => (p.x, p.y),
            })
            .collect();
        assert_eq!((o.start.x, o.start.y), (0., 378.));
        assert_eq!(
            ends,
            [
                (0., -26.),
                (6., -32.),
                (140., -32.),
                (164., -16.),
                (192., 0.),
                (578., 0.),
                (600., 22.),
                (600., 378.),
                (578., 400.),
                (22., 400.),
                (0., 378.),
            ]
        );
    }

    #[test]
    fn a_windows_tab_is_the_pages_path_stretched() {
        let o = window_tab_outline(150., 84., 2.);
        assert_eq!(o.curves[2], Curve::Line(point(118., 0.)));
        assert_eq!(
            o.curves[4],
            Curve::Cubic(point(133., 66.), point(136.5, 84.), point(145., 84.))
        );
        assert_eq!(o.curves[5], Curve::Line(point(145., 86.)));
    }

    #[test]
    fn a_long_names_tab_keeps_its_label_inside_the_curve() {
        let letters = 13.;
        for w in [200., 300., 500., 700., 1200.] {
            let o = window_tab_outline(w, 42., 2.);
            let Curve::Line(from) = o.curves[2] else {
                panic!("a line along the top")
            };
            let Curve::Cubic(a, b, to) = o.curves[3] else {
                panic!("the slope")
            };
            let at = |t: f32| {
                let s = 1. - t;
                let mix = |p: f32, q: f32, r: f32, z: f32| {
                    s * s * s * p + 3. * s * s * t * q + 3. * s * t * t * r + t * t * t * z
                };
                (mix(from.x, a.x, b.x, to.x), mix(from.y, a.y, b.y, to.y))
            };
            let x = (0..=100)
                .map(|i| at(i as f32 / 100.))
                .find(|p| p.1 >= letters);
            let x = x.expect("it goes down").0;
            assert!(x >= w - crate::tokens::WINDOW_TAB_TAIL, "{w}: {x}");
            assert!(from.x < to.x && from.x > w / 2., "{w}");
        }
        let o = window_tab_outline(510., 42., 2.);
        assert_eq!(o.curves[2], Curve::Line(point(510. - 64. * 1.7, 0.)));
    }

    #[test]
    fn a_tiles_tab_keeps_its_tail() {
        for w in [200., 900.] {
            let o = tile_tab_outline(w, 26., 2.);
            assert_eq!(o.curves[2], Curve::Line(point(w - 64., 0.)));
            assert_eq!(o.curves[5], Curve::Line(point(w - 10., 28.)));
        }
    }

    fn bulge(top: f32, bottom: f32, out: f32, radius: f32) -> Bulge {
        Bulge {
            top,
            bottom,
            out,
            radius,
        }
    }

    fn left_side(bulges: &[Bulge]) -> Vec<(f32, f32)> {
        let plain = section_outline(600., 400., 200.);
        let round = plain.clone().left_side_round(bulges);
        let own = round.curves.len() + 1 - plain.curves.len();
        assert_eq!(round.start, plain.start);
        assert_eq!(round.curves[own..], plain.curves[1..], "the other sides");
        (round.curves[..own].iter())
            .map(|c| match *c {
                Curve::Line(p) | Curve::Quad(_, p) | Curve::Cubic(_, _, p) => (p.x, p.y),
            })
            .map(|(x, y)| ((x * 100.).round() / 100. + 0., (y * 100.).round() / 100.))
            .collect()
    }

    #[test]
    fn the_left_side_goes_round_a_popup_as_on_the_page() {
        assert_eq!(
            left_side(&[bulge(46., 214., 296., 32.)]),
            [
                (0., 232.),
                (-18., 214.),
                (-264., 214.),
                (-296., 182.),
                (-296., 78.),
                (-264., 46.),
                (-18., 46.),
                (0., 28.),
                (0., -26.),
            ]
        );
    }

    #[test]
    fn where_two_bulges_overlap_the_deeper_one_counts() {
        assert_eq!(
            left_side(&[bulge(100., 300., 73., 70.), bulge(46., 214., 296., 32.)]),
            [
                (0., 314.93),
                (-14.93, 300.),
                (-14.93, 300.),
                (-73., 241.93),
                (-73., 231.59),
                (-90.59, 214.),
                (-264., 214.),
                (-296., 182.),
                (-296., 78.),
                (-264., 46.),
                (-18., 46.),
                (0., 28.),
                (0., -26.),
            ]
        );
    }

    #[test]
    fn a_gap_under_36_px_is_filled_and_a_wider_one_is_not() {
        let filled = left_side(&[bulge(46., 150., 296., 32.), bulge(170., 300., 100., 32.)]);
        assert_eq!(
            filled,
            [
                (0., 318.),
                (-18., 300.),
                (-68., 300.),
                (-100., 268.),
                (-100., 168.),
                (-118., 150.),
                (-264., 150.),
                (-296., 118.),
                (-296., 78.),
                (-264., 46.),
                (-18., 46.),
                (0., 28.),
                (0., -26.),
            ]
        );
        let apart = left_side(&[bulge(46., 150., 296., 32.), bulge(186., 300., 100., 32.)]);
        assert_eq!(
            apart[4..10],
            [
                (-100., 218.),
                (-68., 186.),
                (-18., 186.),
                (0., 168.),
                (0., 168.),
                (-18., 150.),
            ]
        );
    }

    #[test]
    fn a_popup_too_low_for_its_corners_shares_the_edge_between_them() {
        assert_eq!(
            left_side(&[bulge(46., 86., 296., 32.)])[2..6],
            [(-276., 86.), (-296., 66.), (-296., 66.), (-276., 46.)]
        );
    }

    #[test]
    fn a_bulge_stays_between_the_corners_of_the_box() {
        let side = left_side(&[bulge(-40., 900., 296., 32.)]);
        let ys = |x: f32| side.iter().filter(move |p| p.0 == x).map(|p| p.1);
        assert_eq!(ys(-264.).collect::<Vec<_>>(), [374., 6.]);
        assert!(side.iter().all(|p| p.1 <= 378. && p.1 >= -26.), "{side:?}");
    }

    #[test]
    fn with_nothing_past_the_box_the_path_is_todays() {
        let today = section_outline(600., 400., 200.);
        for none in [
            vec![],
            vec![bulge(46., 214., -500., 32.)],
            vec![bulge(46., 52., 296., 32.)],
        ] {
            assert_eq!(today.clone().left_side_round(&none), today, "{none:?}");
        }
    }

    #[test]
    fn a_corner_is_the_arc_its_radius_says() {
        let side =
            section_outline(600., 400., 200.).left_side_round(&[bulge(46., 214., 296., 32.)]);
        let Curve::Cubic(a, b, to) = side.curves[3] else {
            panic!("a corner")
        };
        let from = point(-264., 214.);
        let mid = |p: f32, q: f32, r: f32, z: f32| (p + 3. * q + 3. * r + z) / 8.;
        let middle = (mid(from.x, a.x, b.x, to.x), mid(from.y, a.y, b.y, to.y));
        let far = (middle.0 + 264.).hypot(middle.1 - 182.);
        assert!((far - 32.).abs() < 0.05, "{far}");
    }

    #[test]
    fn a_plain_box_goes_round_the_same_way() {
        let plain = plain_outline(600., 400., 0.75);
        assert_eq!(plain.start, point(0.75, 378.));
        assert_eq!(plain.curves[0], Curve::Line(point(0.75, 22.)));
        assert_eq!(plain.curves.len(), 8);
        let round = plain
            .clone()
            .left_side_round(&[bulge(46., 214., 296., 32.)]);
        assert_eq!(
            round.curves[1],
            quarter(point(0.75, 232.), point(0.75, 214.), point(-17.25, 214.))
        );
        assert_eq!(round.curves[4], Curve::Line(point(-296., 78.)));
        assert_eq!(round.curves[9..], plain.curves[1..]);
    }
}
