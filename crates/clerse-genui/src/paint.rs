use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use clerse_theme::components::AgentLook;
use clerse_theme::fonts::{MONO_FAMILY, UI_FAMILY};
use clerse_theme::tokens::{CHAT_BOX, CHAT_LINE, FIGURE_PANEL, Grey, color};
use gpui::{
    App, BorderStyle, Bounds, ContentMask, FontWeight, Hsla, PathBuilder, Pixels, Point,
    SharedString, TextAlign, TextRun, Window, WindowTextSystem, point, px, quad, size,
    transparent_black,
};

use crate::lang::num;
use crate::motion::{Drawn, along, cut, length};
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

pub struct Ruler {
    text: Rc<WindowTextSystem>,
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub at: P,
    pub scale: f32,
}

impl Place {
    fn len(self, v: f32) -> Pixels {
        px(v * self.scale)
    }

    fn point(self, p: P) -> Point<Pixels> {
        let (x, y) = (self.at.0 + p.0 * self.scale, self.at.1 + p.1 * self.scale);
        point(px(x), px(y))
    }

    fn bounds(self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: self.point((x, y)),
            size: size(self.len(w), self.len(h)),
        }
    }

    fn straight(self, a: P, b: P, width: f32, dots: f32) -> Bounds<Pixels> {
        let (l, t) = (a.0.min(b.0), a.1.min(b.1));
        let (w, h) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        let width = width.max(1. / (self.scale * dots));
        if h < 0.01 {
            self.bounds(l, t - width / 2., w, width)
        } else {
            self.bounds(l - width / 2., t, width, h)
        }
    }
}

pub fn paint(
    frame: &[Drawn],
    place: Place,
    view: Bounds<Pixels>,
    (pulse, agent): (f32, AgentLook),
    window: &mut Window,
    cx: &mut App,
) {
    let inside = |y: Pixels| (f32::from(y) - place.at.1) / place.scale;
    let (top, bottom) = (inside(view.top()) - 40., inside(view.bottom()) + 40.);
    for d in frame {
        let line = matches!(d.kind, Kind::Line { .. } | Kind::Poly { .. });
        if d.alpha <= 0.004 || (!line && (d.y + d.h < top || d.y > bottom)) {
            continue;
        }
        let mask = d.clip.map(|c| ContentMask {
            bounds: place.bounds(c[0], c[1], c[2], c[3]),
        });
        window.with_content_mask(mask, |window| one(d, place, (pulse, agent), window, cx));
    }
}

fn one(
    d: &Drawn,
    place: Place,
    (pulse, agent): (f32, AgentLook),
    window: &mut Window,
    cx: &mut App,
) {
    let fade = |of: Grey, alpha: f32| fade(agent.grey(of), alpha);
    let (x, y) = (d.x, d.y);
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
                place.bounds(x, y, d.w, d.h),
                place.len(r),
                fill.map_or(transparent_black(), |c| fade(c, d.alpha)),
                place.len(stroke.map_or(0., |s| s.1)),
                stroke.map_or(transparent_black(), |s| fade(s.0, d.alpha)),
                BorderStyle::Solid,
            ));
        }
        Kind::Skeleton => window.paint_quad(quad(
            place.bounds(x, y, d.w, d.h),
            place.len(12.),
            fade(FIGURE_PANEL, d.alpha * (0.45 + 0.4 * pulse)),
            px(0.),
            transparent_black(),
            BorderStyle::Solid,
        )),
        Kind::Outline => {
            let a = d.alpha * (0.55 + 0.45 * pulse);
            window.paint_quad(quad(
                place.bounds(x, y, d.w, d.h),
                place.len(12f32.min(d.h / 2.)),
                fade(CHAT_BOX, a * 0.6),
                place.len(1.),
                fade(CHAT_LINE, a),
                BorderStyle::Solid,
            ));
        }
        Kind::Text { text, font, color } => {
            words(
                text,
                *font,
                fade(*color, d.alpha),
                (x, y),
                place,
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
            words(
                &s,
                *font,
                fade(*color, d.alpha),
                (x + d.w, y),
                place,
                (font.size * 1.4).round(),
                *center,
                window,
                cx,
            );
        }
        Kind::Poly { pts, color, alpha } => {
            let mut b = PathBuilder::fill();
            let v: Vec<Point<Pixels>> = pts.iter().map(|p| place.point(*p)).collect();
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
                let dots = window.scale_factor();
                let q = place.straight(a, along(pts, shown), *width, dots);
                window.paint_quad(gpui::fill(q, ink));
                return;
            }
            let head = 7.;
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
            stroke(&cut(pts, start, end), *radius, *width, place, ink, window);
            if *arrow {
                tip(
                    along(pts, (shown - head).max(0.)),
                    along(pts, shown),
                    place,
                    ink,
                    window,
                );
            }
            if *arrow_back {
                tip(along(pts, head.min(shown)), pts[0], place, ink, window);
            }
        }
    }
}

fn stroke(pts: &[P], radius: f32, width: f32, place: Place, ink: Hsla, window: &mut Window) {
    let mut b = PathBuilder::stroke(place.len(width));
    b.move_to(place.point(pts[0]));
    for i in 1..pts.len() {
        let p = pts[i];
        let Some(next) = pts.get(i + 1).filter(|_| radius > 0.) else {
            b.line_to(place.point(p));
            continue;
        };
        let (la, lb) = (length(&pts[i - 1..=i]), length(&pts[i..=i + 1]));
        let r = radius.min(la / 2.).min(lb / 2.);
        if r < 0.3 {
            b.line_to(place.point(p));
            continue;
        }
        let near = |q: P, l: f32| (p.0 + (q.0 - p.0) * r / l, p.1 + (q.1 - p.1) * r / l);
        b.line_to(place.point(near(pts[i - 1], la)));
        b.curve_to(place.point(near(*next, lb)), place.point(p));
    }
    if let Ok(p) = b.build() {
        window.paint_path(p, ink);
    }
}

fn tip(a: P, b: P, place: Place, ink: Hsla, window: &mut Window) {
    let l = (b.0 - a.0).hypot(b.1 - a.1);
    if l < 0.5 {
        return;
    }
    let (ux, uy) = ((b.0 - a.0) / l, (b.1 - a.1) / l);
    let base = (b.0 - ux * 7., b.1 - uy * 7.);
    let mut p = PathBuilder::fill();
    p.add_polygon(
        &[
            place.point(b),
            place.point((base.0 - uy * 3.6, base.1 + ux * 3.6)),
            place.point((base.0 + uy * 3.6, base.1 - ux * 3.6)),
        ],
        true,
    );
    if let Ok(p) = p.build() {
        window.paint_path(p, ink);
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "each is one plain coordinate or style"
)]
fn words(
    s: &str,
    f: Font,
    ink: Hsla,
    at: P,
    place: Place,
    h: f32,
    center: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if s.is_empty() {
        return;
    }
    let s: SharedString = s.replace('\n', " ").into();
    let line = window.text_system().shape_line(
        s.clone(),
        place.len(f.size),
        &[run(s.len(), f, ink)],
        None,
    );
    let mut from = place.point(at);
    if center {
        from.x -= line.width / 2.;
    }
    let _ = line.paint(from, place.len(h), TextAlign::Left, None, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thin_line_covers_a_dot_of_the_screen_wherever_it_lies() {
        for (scale, dots) in [(0.2, 1.), (0.45, 1.), (0.45, 2.), (1., 1.), (2., 1.)] {
            for i in 0..100 {
                let at = (i as f32 * 0.37, i as f32 * 0.61);
                let place = Place { at, scale };
                let covered = |from: Pixels, long: Pixels| {
                    let (from, to) = (from * dots, (from + long) * dots);
                    (f32::from(to) - 0.499).ceil() - (f32::from(from) - 0.501).ceil()
                };
                let down = place.straight((3., 5.), (3., 90.), 1., dots);
                let across = place.straight((3., 5.), (90., 5.), 1., dots);
                let down = covered(down.origin.x, down.size.width);
                let across = covered(across.origin.y, across.size.height);
                assert!(down >= 1. && across >= 1., "{scale} {dots} {at:?}");
            }
        }
    }
}
