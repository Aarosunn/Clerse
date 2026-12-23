//! Curved outlines of the section view (UX page `drawSect`, `fitTab`): a section's box and its
//! folder tab as one line, and the stretched tab of a tile. Both end their tab in the same long
//! tail. Pure geometry in design px from the shape's top-left corner; painting scales it.

use super::*;
use crate::tokens::{SECTION_RADIUS, SECTION_TAB};
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, point, px};

/// One piece of a [`CurvePath`]; the last point is where it ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Line(P),
    Quad(P, P),
    Cubic(P, P, P),
}

/// A closed path of lines and Bézier curves.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvePath {
    pub start: P,
    pub curves: Vec<Curve>,
}

/// The one line round a section `w` x `h` and its folder tab, [`SECTION_TAB`] tall above the
/// box: out of the top-left corner, the tab `tab_w` wide with its tail sloping into the top edge.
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
            // The tail's second half mirrors the first through its middle.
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

/// The most a high tab's curve is stretched sideways: its slope then takes no more than the room
/// right of the label (`WINDOW_TAB_TAIL`), down to where the label's letters end.
const TAB_STRETCH: f32 = 1.7;

/// The tab of a chat or branch that is no tile, `w` x `h` (UX page `.ctab-bg`: a 300 x 42 path
/// stretched to the tab), reaching `cover` px further down. A long name stretches the curve no
/// further than [`TAB_STRETCH`]: the label's room beside it stays the same, and the running time
/// would hang over it.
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

/// A tile's tab `w` x `h`, stretched up to the window's controls: its tail keeps its length
/// whatever the width. It reaches `cover` px further down, over the body's top border.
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

/// A tab in a stack's row (UX `.ag-tabs .tf-t` + `.tf-curve`): a body `w` wide with a 6 px
/// top-left corner, then the same curve [`card_tab_outline`] ends in, `tail` px long, out of the
/// body from 1 px inside its right edge. It reaches `cover` px down over the frame's border.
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

/// A View card's tab in a `w` x `h` box (UX `.tf-t.on` + `.tf-curve`): a 6 px top-left corner,
/// flat top, then the S-curve down to the card, drawn from the page's 36 x 34 path at 31 px wide.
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
    /// The shape filled, or with a pen its line, from the top-left of `bounds`, `k` px per design
    /// px. Its triangles are cut once.
    fn kept(
        &self,
        pen: Option<Pixels>,
        bounds: Bounds<Pixels>,
        k: f32,
    ) -> Option<gpui::Path<Pixels>> {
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

    fn path(&self, mut b: PathBuilder, at: Point<Pixels>, k: f32) -> Option<gpui::Path<Pixels>> {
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

/// What a kept curve's triangles depend on: its outline, the scale, the pen (`None`: filled).
type CurveKey = (CurvePath, f32, Option<Pixels>);

thread_local! {
    static CURVES: RefCell<Kept<CurveKey>> = const { RefCell::new(Kept::new()) };
}

/// Paint `shape` from the top-left of `bounds`, `k` px per design px: filled, then its line.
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

    /// UX page `drawSect` for a section 600 x 400 with a 200 px tab.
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

    /// UX page `.ctab-bg`: its 300 x 42 path, stretched both ways.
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

    /// F39: with a long name the time hung over the curve. The label ends [`WINDOW_TAB_TAIL`] before
    /// the tab does; there the tab still has the height of its letters, however wide it is.
    #[test]
    fn a_long_names_tab_keeps_its_label_inside_the_curve() {
        // The middle 16 px of the 42: a letter's top is 13 px down.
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
        // Up to there it is the page's.
        let o = window_tab_outline(510., 42., 2.);
        assert_eq!(o.curves[2], Curve::Line(point(510. - 64. * 1.7, 0.)));
    }

    /// The tail takes the same room in a narrow and a wide tile.
    #[test]
    fn a_tiles_tab_keeps_its_tail() {
        for w in [200., 900.] {
            let o = tile_tab_outline(w, 26., 2.);
            assert_eq!(o.curves[2], Curve::Line(point(w - 64., 0.)));
            assert_eq!(o.curves[5], Curve::Line(point(w - 10., 28.)));
        }
    }
}
