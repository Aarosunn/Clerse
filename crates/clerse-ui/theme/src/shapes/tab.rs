use super::*;
use gpui::{Bounds, Hsla, Pixels, Window, point, px};

/// Proportions of a folder tab: build them with [`TabGeom::for_height`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabGeom {
    /// Horizontal run per px of height.
    pub slant: f32,
    pub corner: Pixels,
    /// Convex: where the top edge turns into the slant.
    pub shoulder: Pixels,
    /// Concave: where the slant lands on the body's top edge.
    pub foot: Pixels,
    /// How far the fill reaches below the tab's box, over the body's top border, so that there is
    /// no seam.
    pub cover: Pixels,
    /// Slanted on both sides; otherwise the left side is straight.
    pub two_sided: bool,
}

impl TabGeom {
    /// `height`: tab top to the body's top edge.
    pub fn for_height(height: Pixels) -> Self {
        let h = f(height);
        TabGeom {
            slant: 0.5,
            corner: px(h * 0.19),
            shoulder: px(h * 0.36),
            foot: px(h * 0.32),
            cover: px((2. * h / 42.).max(2.)),
            two_sided: false,
        }
    }

    /// The label has the rest.
    pub fn slant_width(&self, height: Pixels) -> Pixels {
        px(self.side_run(f(height)) + self.foot_tangent())
    }

    fn turn_tan(&self) -> f32 {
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

/// Vertices and radii, clockwise from the bottom-left. `low`: the y the left end starts at.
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

/// Open, clockwise from the bottom left. Its extent is exactly `bounds`.
#[cfg(test)]
pub(super) fn tab_outline(bounds: Bounds<Pixels>, g: &TabGeom) -> Option<Outline> {
    let b = bf(bounds);
    let (pts, rs) = tab_polygon(b, g, b.origin.y + b.size.height);
    round_corners(&pts, &rs, false)
}

/// Closed along the bottom, `cover` below the box.
pub fn tab_fill(bounds: Bounds<Pixels>, g: &TabGeom) -> Option<Outline> {
    let b = bf(bounds);
    let low = b.origin.y + b.size.height + f(g.cover);
    let (mut pts, mut rs) = tab_polygon(b, g, low);
    pts.push(point(b.origin.x + b.size.width, low));
    rs.push(0.);
    round_corners(&pts, &rs, true)
}

/// The stroke's centre line: the contour moved `width / 2` inward, so that the stroke sits inside
/// the box. On the left it runs down over the cover and meets the body's own border.
pub fn tab_stroke(bounds: Bounds<Pixels>, g: &TabGeom, width: Pixels) -> Option<Outline> {
    let b = bf(bounds);
    let low = b.origin.y + b.size.height + f(g.cover);
    let (pts, rs) = tab_polygon(b, g, low);
    let (pts, rs) = offset_right(&pts, &rs, f(width) / 2.);
    round_corners(&pts, &rs, false)
}

/// `outline`: `None` paints no stroke.
#[derive(Clone, Copy, Debug)]
pub struct TabStyle {
    pub fill: Hsla,
    /// The canvas zoom, if the body's shadow falls on its foot ([`shaded`]).
    pub shade: Option<f32>,
    pub outline: Option<Hsla>,
    pub outline_width: Pixels,
}

impl TabStyle {
    pub fn selected(zoom: f32) -> Self {
        use crate::tokens::*;
        TabStyle {
            fill: color(TAB_SELECTED_FILL),
            shade: None,
            outline: None,
            outline_width: hairline(px(zoom)),
        }
    }
    pub fn unselected(zoom: f32) -> Self {
        use crate::tokens::*;
        TabStyle {
            fill: color(TAB_UNSELECTED_FILL),
            shade: None,
            outline: None,
            outline_width: hairline(px(zoom)),
        }
    }
}

impl TabStyle {
    pub fn background(&self, h: Pixels, cover: Pixels) -> gpui::Background {
        match self.shade {
            Some(k) => shaded(self.fill, h, cover, k),
            None => self.fill.into(),
        }
    }
}

/// `bounds`: tab top to body top. Paint it before the body.
pub fn paint_tab(window: &mut Window, bounds: Bounds<Pixels>, g: &TabGeom, s: &TabStyle) {
    let fill = s.background(bounds.size.height, g.cover);
    paint_outline(window, tab_fill(bounds, g), None, fill);
    if let Some(c) = s.outline {
        paint_outline(
            window,
            tab_stroke(bounds, g, s.outline_width),
            Some(s.outline_width),
            c,
        );
    }
}

/// How dark the window body's shadow makes a point `e` px above the body's top edge, at `k` design
/// px per px (CSS: the Gaussian's sigma is half the blur).
pub fn body_shade(e: f32, k: f32) -> f32 {
    use crate::tokens::*;
    let sigma = BODY_SHADOW_BLUR * k / 2.;
    let x = (BODY_SHADOW_Y * k + e) / sigma;
    color_a(WINDOW_SHADOW_A).a * 0.5 * erfc(x / std::f32::consts::SQRT_2)
}

/// The complementary error function for x >= 0 (Abramowitz and Stegun 7.1.26, error under 1.5e-7).
fn erfc(x: f32) -> f32 {
    let t = 1. / (1. + 0.327_591_1 * x);
    let p = t
        * (0.254_829_6
            + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152_1 + t * 1.061_405_4))));
    p * (-x * x).exp()
}

const SHADE_REACH: f32 = 16.;

/// The window body's shadow on a tab's foot, as a straight line. gpui orders a shadow by its box,
/// not its blur: the body's own would paint under the tab.
fn shaded(fill: Hsla, h: Pixels, cover: Pixels, k: f32) -> gpui::Background {
    let (h, whole) = (f(h), f(h + cover));
    let dark = Hsla {
        a: body_shade(0., k),
        ..crate::tokens::color_a(crate::tokens::WINDOW_SHADOW_A)
    };
    gpui::linear_gradient(
        180.,
        gpui::linear_color_stop(fill, (h - SHADE_REACH * k).max(0.) / whole),
        gpui::linear_color_stop(fill.blend(dark), h / whole),
    )
}

#[cfg(test)]
mod shade_tests {
    use super::*;

    #[test]
    fn a_tabs_shade_follows_the_bodys_shadow() {
        for k in [0.4, 1.] {
            for e in 0..=20 {
                let e = e as f32;
                let drawn = body_shade(0., k) * (1. - e / SHADE_REACH).max(0.);
                let off = (drawn - body_shade(e * k, k)).abs();
                assert!(off < 0.015, "{off} at {e} px up");
            }
        }
    }
}
