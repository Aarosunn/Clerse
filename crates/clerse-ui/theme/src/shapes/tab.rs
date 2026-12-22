//! The folder tab: geometry, outline, fill, stroke and painters.

use super::*;
use gpui::{Bounds, Corners, Edges, Hsla, Pixels, Point, Window, point, px, quad, size};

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
    /// The body's shadow falls on its foot ([`shaded`]), at this canvas zoom.
    pub shade: Option<f32>,
    pub outline: Option<Hsla>,
    pub outline_width: Pixels,
}

impl TabStyle {
    /// Selected window: solid brick, no outline (UX page `.bwin.sel .ctab-bg path { fill:
    /// var(--brick) }`). `zoom` scales the 1 px outline a caller adds (a waiting window's).
    pub fn selected(zoom: f32) -> Self {
        use crate::tokens::*;
        TabStyle {
            fill: color(TAB_SELECTED_FILL),
            shade: None,
            outline: None,
            outline_width: hairline(px(zoom)),
        }
    }
    /// Every other window: the grey tab, no outline (UX page `.bwin .ctab-bg path { fill:
    /// #3A3533 }`).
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
    /// What fills a tab `h` high that reaches `cover` further down.
    pub fn background(&self, h: Pixels, cover: Pixels) -> gpui::Background {
        match self.shade {
            Some(k) => shaded(self.fill, h, cover, k),
            None => self.fill.into(),
        }
    }
}

/// Paint a folder tab in `bounds` (tab top to body top). The folded shapes below paint it after
/// their body strip, so its fill covers the strip's top border; an open window's frame paints
/// its tab before the body instead (UX page order: the body's shadow falls over the tab's foot).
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

/// How dark the window body's shadow makes a point `e` px above the body's top edge, at zoom `k`
/// (design px per px): the shadow's alpha times the share of its Gaussian blur that reaches
/// there (CSS: sigma = blur / 2; the shadow's box starts [`BODY_SHADOW_Y`] below the edge).
pub fn body_shade(e: f32, k: f32) -> f32 {
    use crate::tokens::*;
    let sigma = BODY_SHADOW_BLUR * k / 2.;
    let x = (BODY_SHADOW_Y * k + e) / sigma;
    color_a(WINDOW_SHADOW_A).a * 0.5 * erfc(x / std::f32::consts::SQRT_2)
}

/// The complementary error function (Abramowitz and Stegun 7.1.26, error under 1.5e-7), x >= 0.
fn erfc(x: f32) -> f32 {
    let t = 1. / (1. + 0.327_591_1 * x);
    let p = t
        * (0.254_829_6
            + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152_1 + t * 1.061_405_4))));
    p * (-x * x).exp()
}

/// How far up a tab the body's shadow is seen, design px.
const SHADE_REACH: f32 = 16.;

/// The fill of a tab `h` high that reaches `cover` further down, with the open window body's shadow
/// on its foot (UX page: `.cwin-head` paints before `.cwin-body`, whose `0 10px 28px` shadow darkens
/// the tab towards the body by up to ~10%). gpui orders a shadow by its box, not its blur, so the
/// body's own shadow paints under the tab. A straight line for the shadow's curve: within 1.5 % of
/// [`body_shade`], and no more to draw than the plain tab. `k`: the canvas zoom.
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

#[cfg(test)]
mod shade_tests {
    use super::*;

    /// The straight line [`shaded`] draws for the shadow's curve.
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
