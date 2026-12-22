//! Draws a [`Motion`]'s frame into a gpui window. The only gpui code of the engine.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use clerse_theme::fonts::{MONO_FAMILY, UI_FAMILY};
use clerse_theme::tokens::color;
use gpui::{
    App, BorderStyle, Bounds, ContentMask, FontWeight, Hsla, PathBuilder, Pixels, Point,
    SharedString, TextRun, Window, WindowTextSystem, point, px, quad, size, transparent_black,
};

use crate::lang::num;
use crate::motion::{Drawn, along, length};
use crate::node::{Font, Kind, Measure, P, Weight};

fn run(len: usize, f: Font, color: Hsla) -> TextRun {
    let mut font = gpui::font(if f.mono { MONO_FAMILY } else { UI_FAMILY });
    font.weight = match f.weight {
        Weight::Regular => FontWeight::NORMAL,
        Weight::Medium => FontWeight::MEDIUM,
        Weight::Semibold => FontWeight::SEMIBOLD,
    };
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

type Seen = HashMap<(String, u32, Weight, bool), f32>;

/// Real text widths, remembered: the same words are measured on every delta.
pub struct Ruler {
    text: Arc<WindowTextSystem>,
    seen: RefCell<Seen>,
}

impl Ruler {
    pub fn new(window: &Window) -> Self {
        Self {
            text: window.text_system().clone(),
            seen: RefCell::default(),
        }
    }
}

impl Measure for Ruler {
    fn width(&self, text: &str, f: Font) -> f32 {
        let key = (text.to_string(), f.size.to_bits(), f.weight, f.mono);
        if let Some(w) = self.seen.borrow().get(&key) {
            return *w;
        }
        let flat = text.replace('\n', " ");
        let runs = [run(flat.len(), f, transparent_black())];
        let w = f32::from(self.text.layout_line(&flat, px(f.size), &runs, None).width);
        self.seen.borrow_mut().insert(key, w);
        w
    }
}

fn fade(c: u32, a: f32) -> Hsla {
    let mut c = color(c);
    c.a *= a.clamp(0., 1.);
    c
}

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(x), px(y)),
        size: size(px(w), px(h)),
    }
}

/// Draw `frame` with its origin at `at`, only what falls inside `view`. `pulse` (0..1) breathes
/// in the skeletons.
pub fn paint(
    frame: &[Drawn],
    at: P,
    view: Bounds<Pixels>,
    pulse: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let (top, bottom) = (f32::from(view.top()) - 40., f32::from(view.bottom()) + 40.);
    for d in frame {
        // A line's own box is empty: its points say where it is.
        let line = matches!(d.kind, Kind::Line { .. } | Kind::Poly { .. });
        if d.alpha <= 0.004 || (!line && (d.y + d.h + at.1 < top || d.y + at.1 > bottom)) {
            continue;
        }
        let mask = d.clip.map(|c| ContentMask {
            bounds: bounds(c[0] + at.0, c[1] + at.1, c[2], c[3]),
        });
        window.with_content_mask(mask, |window| one(d, at, pulse, window, cx));
    }
}

fn one(d: &Drawn, at: P, pulse: f32, window: &mut Window, cx: &mut App) {
    let (x, y) = (d.x + at.0, d.y + at.1);
    match &d.kind {
        Kind::Group => {}
        Kind::Rect {
            fill,
            stroke,
            radius,
        } => {
            if d.w <= 0. || d.h <= 0. {
                return;
            }
            let r = radius.min(d.w / 2.).min(d.h / 2.);
            window.paint_quad(quad(
                bounds(x, y, d.w, d.h),
                px(r),
                fill.map_or(transparent_black(), |c| fade(c, d.alpha)),
                px(stroke.map_or(0., |s| s.1)),
                stroke.map_or(transparent_black(), |s| fade(s.0, d.alpha)),
                BorderStyle::Solid,
            ));
        }
        Kind::Skeleton => window.paint_quad(quad(
            bounds(x, y, d.w, d.h),
            px(12.),
            fade(
                clerse_theme::tokens::MENU_CARD,
                d.alpha * (0.45 + 0.4 * pulse),
            ),
            px(0.),
            transparent_black(),
            BorderStyle::Solid,
        )),
        Kind::Outline => {
            let a = d.alpha * (0.55 + 0.45 * pulse);
            window.paint_quad(quad(
                bounds(x, y, d.w, d.h),
                px(12f32.min(d.h / 2.)),
                fade(clerse_theme::tokens::PILL, a * 0.6),
                px(1.),
                fade(clerse_theme::tokens::WINDOW_HAIRLINE, a),
                BorderStyle::Solid,
            ));
        }
        Kind::Text { text, font, color } => {
            words(
                text,
                *font,
                fade(*color, d.alpha),
                (x, y),
                d.h,
                false,
                window,
                cx,
            );
        }
        Kind::Num {
            value,
            decimals,
            unit,
            font,
            color,
            center,
        } => {
            let k = 10f64.powi(*decimals as i32);
            let s = format!("{}{}{}", unit.0, num((value * k).round() / k), unit.1);
            // At its box's right edge: a label beside a growing bar rides on its tip.
            words(
                &s,
                *font,
                fade(*color, d.alpha),
                (x + d.w, y),
                (font.size * 1.4).round(),
                *center,
                window,
                cx,
            );
        }
        Kind::Poly { pts, color, alpha } => {
            let mut b = PathBuilder::fill();
            let v: Vec<Point<Pixels>> = pts.iter().map(|p| to(*p, at)).collect();
            b.add_polygon(&v, true);
            if let Ok(p) = b.build() {
                window.paint_path(p, fade(*color, d.alpha * alpha));
            }
        }
        Kind::Line {
            pts,
            color,
            width,
            radius,
            arrow,
            arrow_back,
        } => {
            let total = length(pts);
            if total < 0.1 {
                return;
            }
            // Drawn from its start; it is solid early so the drawing is what one sees.
            let ink = fade(
                *color,
                if d.show < 1. {
                    (d.alpha * 2.).min(1.)
                } else {
                    d.alpha
                },
            );
            let shown = total * d.show;
            if let [a, b] = pts[..]
                && !arrow
                && !arrow_back
                && ((a.0 - b.0).abs() < 0.01 || (a.1 - b.1).abs() < 0.01)
            {
                // Straight along an axis: a crisp quad.
                let e = along(pts, shown);
                let (l, t) = (a.0.min(e.0) + at.0, a.1.min(e.1) + at.1);
                let (w, h) = ((a.0 - e.0).abs(), (a.1 - e.1).abs());
                let q = if h < 0.01 {
                    bounds(l, t - width / 2., w, *width)
                } else {
                    bounds(l - width / 2., t, *width, h)
                };
                window.paint_quad(gpui::fill(q, ink));
                return;
            }
            let head = 7.;
            // The line stops inside its arrow head, so the tip stays sharp.
            let end = if *arrow {
                (shown - head * 0.7).max(0.)
            } else {
                shown
            };
            let start = if *arrow_back {
                (head * 0.7).min(end)
            } else {
                0.
            };
            stroke(&cut(pts, start, end), *radius, *width, at, ink, window);
            if *arrow {
                tip(
                    along(pts, (shown - head).max(0.)),
                    along(pts, shown),
                    at,
                    ink,
                    window,
                );
            }
            if *arrow_back {
                tip(along(pts, head.min(shown)), pts[0], at, ink, window);
            }
        }
    }
}

fn to(p: P, at: P) -> Point<Pixels> {
    point(px(p.0 + at.0), px(p.1 + at.1))
}

/// The part of a polyline between two distances.
fn cut(pts: &[P], from: f32, till: f32) -> Vec<P> {
    let mut out = vec![along(pts, from)];
    let mut d = 0.;
    for w in pts.windows(2) {
        d += length(w);
        if d > from && d < till {
            out.push(w[1]);
        }
    }
    out.push(along(pts, till));
    out
}

fn stroke(pts: &[P], radius: f32, width: f32, at: P, ink: Hsla, window: &mut Window) {
    let mut b = PathBuilder::stroke(px(width));
    b.move_to(to(pts[0], at));
    for i in 1..pts.len() {
        let p = pts[i];
        let Some(next) = pts.get(i + 1).filter(|_| radius > 0.) else {
            b.line_to(to(p, at));
            continue;
        };
        let (la, lb) = (length(&pts[i - 1..=i]), length(&pts[i..=i + 1]));
        let r = radius.min(la / 2.).min(lb / 2.);
        if r < 0.3 {
            b.line_to(to(p, at));
            continue;
        }
        let near = |q: P, l: f32| (p.0 + (q.0 - p.0) * r / l, p.1 + (q.1 - p.1) * r / l);
        b.line_to(to(near(pts[i - 1], la), at));
        b.curve_to(to(near(*next, lb), at), to(p, at));
    }
    if let Ok(p) = b.build() {
        window.paint_path(p, ink);
    }
}

/// An arrow head from `a` to its point `b`.
fn tip(a: P, b: P, at: P, ink: Hsla, window: &mut Window) {
    let l = (b.0 - a.0).hypot(b.1 - a.1);
    if l < 0.5 {
        return;
    }
    let (ux, uy) = ((b.0 - a.0) / l, (b.1 - a.1) / l);
    let base = (b.0 - ux * 7., b.1 - uy * 7.);
    let mut p = PathBuilder::fill();
    p.add_polygon(
        &[
            to(b, at),
            to((base.0 - uy * 3.6, base.1 + ux * 3.6), at),
            to((base.0 + uy * 3.6, base.1 - ux * 3.6), at),
        ],
        true,
    );
    if let Ok(p) = p.build() {
        window.paint_path(p, ink);
    }
}

#[allow(clippy::too_many_arguments)]
fn words(
    s: &str,
    f: Font,
    ink: Hsla,
    at: P,
    h: f32,
    center: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if s.is_empty() {
        return;
    }
    let s: SharedString = s.replace('\n', " ").into();
    let line =
        window
            .text_system()
            .shape_line(s.clone(), px(f.size), &[run(s.len(), f, ink)], None);
    let x = if center {
        at.0 - f32::from(line.width) / 2.
    } else {
        at.0
    };
    let _ = line.paint(point(px(x), px(at.1)), px(h), window, cx);
}
