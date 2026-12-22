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
            outline: None,
            outline_width: hairline(px(zoom)),
        }
    }
}

/// Paint a folder tab in `bounds` (tab top to body top). The folded shapes below paint it after
/// their body strip, so its fill covers the strip's top border; an open window's frame paints
/// its tab before the body instead (UX page order: the body's shadow falls over the tab's foot).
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

/// The open window body's shadow where it falls over the tab's foot (UX page: `.cwin-head` paints
/// before `.cwin-body`, whose `0 10px 28px` shadow darkens the tab towards the body by up to
/// ~10%). gpui orders a shadow by its box, not its blur, so the body's own shadow paints under
/// the tab; this paints its part over the tab instead: the tab's fill again in bands up from its
/// foot, each a gradient between [`body_shade`] at its ends. `tab`: the filled tab; `k`: the canvas
/// zoom.
pub fn paint_tab_shade(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    tab: Option<gpui::Path<Pixels>>,
    k: f32,
) {
    use crate::tokens::*;
    let Some(tab) = tab else {
        return;
    };
    let foot = f(bounds.origin.y + bounds.size.height);
    let edges = [0., 5., 11., 19., 30.].map(|e: f32| e * k);
    for w in edges.windows(2) {
        let (low, high) = (w[0], w[1]);
        let band = Bounds::new(
            point(bounds.origin.x, px(foot - high)),
            size(bounds.size.width, px(high - low)),
        );
        let shade = |e: f32| Hsla {
            a: body_shade(e, k),
            ..color_a(WINDOW_SHADOW_A)
        };
        let fill = gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(shade(high), 0.),
            gpui::linear_color_stop(shade(low), 1.),
        );
        window.with_content_mask(Some(gpui::ContentMask { bounds: band }), |window| {
            window.paint_path(tab.clone(), fill);
        });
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
