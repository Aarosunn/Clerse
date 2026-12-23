use std::cell::RefCell;
use std::fmt::Write;

use crate::build::{Look, reply};
use crate::lang::{num, split};
use crate::motion::{Drawn, Motion, along, cut, length};
use crate::node::{Font, Kind, Measure, Node, P, Weight};
use crate::pace::Pace;
use crate::tokens::{MENU_CARD, PILL, WINDOW_HAIRLINE};

const HEAD: f32 = 7.;
const BREATH: f32 = 1.4;
const SEEN: f32 = 0.004;

#[link(wasm_import_module = "page")]
unsafe extern "C" {
    safe fn width(text: *const u8, len: usize, size: f32, weight: u32, mono: u32) -> f32;
}

struct Page;

impl Measure for Page {
    fn width(&self, text: &str, f: Font) -> f32 {
        let flat = text.replace('\n', " ");
        width(
            flat.as_ptr(),
            flat.len(),
            f.size,
            weight(f.weight),
            u32::from(f.mono),
        )
    }
}

fn weight(w: Weight) -> u32 {
    match w {
        Weight::Regular => 400,
        Weight::Medium => 500,
        Weight::Semibold => 600,
    }
}

#[derive(Default)]
struct Figure {
    text: String,
    ended: bool,
    edited: bool,
    width: f32,
    motion: Motion,
    clock: f32,
    waits: bool,
}

impl Figure {
    fn aim(&mut self) {
        let blocks = split(&self.text, self.ended);
        let mut tree = reply(&blocks, self.ended, &Page, self.width, Look::Drawn);
        if self.edited {
            at_once(&mut tree);
        }
        self.motion.aim(&tree);
    }
}

fn at_once(n: &mut Node) {
    n.children.retain(|c| !c.cue.is_some_and(|c| c.out));
    n.cue = None;
    n.children.iter_mut().for_each(at_once);
}

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<String> = const { RefCell::new(String::new()) };
    static FIGURES: RefCell<Vec<Option<Figure>>> = const { RefCell::new(Vec::new()) };
    static PACES: RefCell<Vec<Option<Pace>>> = const { RefCell::new(Vec::new()) };
}

fn add<T>(all: &mut Vec<Option<T>>, new: T) -> usize {
    let free = all.iter().position(Option::is_none);
    let at = free.unwrap_or(all.len());
    if at == all.len() {
        all.push(None);
    }
    all[at] = Some(new);
    at
}

fn figure<R: Default>(id: usize, f: impl FnOnce(&mut Figure) -> R) -> R {
    FIGURES.with_borrow_mut(|all| {
        all.get_mut(id)
            .and_then(Option::as_mut)
            .map(f)
            .unwrap_or_default()
    })
}

fn paced<R: Default>(id: usize, f: impl FnOnce(&mut Pace) -> R) -> R {
    PACES.with_borrow_mut(|all| {
        all.get_mut(id)
            .and_then(Option::as_mut)
            .map(f)
            .unwrap_or_default()
    })
}

fn input() -> String {
    INPUT.with_borrow(|b| String::from_utf8_lossy(b).into_owned())
}

#[unsafe(no_mangle)]
pub extern "C" fn input_of(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|b| {
        b.clear();
        b.resize(len, 0);
        b.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn output() -> *const u8 {
    OUTPUT.with_borrow(|s| s.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn pace_new() -> usize {
    PACES.with_borrow_mut(|all| add(all, Pace::default()))
}

#[unsafe(no_mangle)]
pub extern "C" fn pace_free(id: usize) {
    PACES.with_borrow_mut(|all| all[id] = None);
}

#[unsafe(no_mangle)]
pub extern "C" fn pace_push(id: usize, ms: f32) {
    let text = input();
    paced(id, |p| {
        p.until(ms);
        p.push(&text);
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pace_end(id: usize) {
    paced(id, Pace::end);
}

#[unsafe(no_mangle)]
pub extern "C" fn pace_until(id: usize, ms: f32) -> usize {
    paced(id, |p| {
        p.until(ms);
        p.text().len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pace_done(id: usize) -> bool {
    paced(id, |p| p.done())
}

#[unsafe(no_mangle)]
pub extern "C" fn figure_new(width: f32, still: bool) -> usize {
    let mut f = Figure {
        width,
        ..Figure::default()
    };
    f.motion.still = still;
    FIGURES.with_borrow_mut(|all| add(all, f))
}

#[unsafe(no_mangle)]
pub extern "C" fn figure_free(id: usize) {
    FIGURES.with_borrow_mut(|all| all[id] = None);
}

#[unsafe(no_mangle)]
pub extern "C" fn figure_text(id: usize, ended: bool, edited: bool) {
    let text = input();
    figure(id, |f| {
        (f.text, f.ended, f.edited) = (text, ended, edited);
        f.aim();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn figure_width(id: usize, width: f32) {
    figure(id, |f| {
        f.width = width;
        f.aim();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn figure_height(id: usize) -> f32 {
    figure(id, |f| f.motion.size.1)
}

#[unsafe(no_mangle)]
pub extern "C" fn figure_step(id: usize, seconds: f32) -> bool {
    figure(id, |f| {
        f.clock += seconds;
        f.motion.step(seconds) || f.waits
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn figure_frame(id: usize) -> usize {
    figure(id, |f| {
        let frame = f.motion.frame();
        f.waits = frame
            .iter()
            .any(|d| d.alpha > SEEN && matches!(d.kind, Kind::Outline | Kind::Skeleton));
        let turn = f.clock / BREATH * std::f32::consts::TAU;
        let page = page(&frame, 0.5 - 0.5 * turn.cos());
        let len = page.len();
        OUTPUT.with_borrow_mut(|o| *o = page);
        len
    })
}

struct Sheet {
    out: String,
    clips: Vec<[f32; 4]>,
}

impl Sheet {
    fn open(&mut self, kind: &str, d: &Drawn, part: &str, alpha: f32) {
        let clip = d.clip.map_or(-1, |c| {
            let at = self.clips.iter().position(|o| *o == c);
            at.unwrap_or_else(|| {
                self.clips.push(c);
                self.clips.len() - 1
            }) as i32
        });
        let comma = if self.out.is_empty() { "" } else { "," };
        let _ = write!(
            self.out,
            "{comma}[\"{kind}\",\"{:x}{part}\",{:.3},{clip}",
            d.id,
            alpha.clamp(0., 1.)
        );
    }

    fn path(&mut self, d: &Drawn, part: &str, alpha: f32, ink: Ink, shape: &str) {
        self.open("p", d, part, alpha);
        let (fill, width) = match ink {
            Ink::Fill(c) => (c, 0.),
            Ink::Stroke(c, w) => (c, w),
        };
        let _ = write!(self.out, ",{fill},{width},\"{shape}\"]");
    }

    fn rect(&mut self, d: &Drawn, alpha: f32, fill: i64, stroke: (i64, f32), radius: f32) {
        self.open("r", d, "", alpha);
        let _ = write!(
            self.out,
            ",{:.2},{:.2},{:.2},{:.2},{radius:.2},{fill},{},{}]",
            d.x, d.y, d.w, d.h, stroke.0, stroke.1
        );
    }

    fn words(
        &mut self,
        d: &Drawn,
        text: &str,
        font: Font,
        color: u32,
        at: P,
        h: f32,
        center: bool,
    ) {
        self.open("t", d, "", d.alpha);
        let _ = write!(
            self.out,
            ",{:.2},{:.2},{h:.2},{:.2},{},{},{color},{},\"",
            at.0,
            at.1,
            font.size,
            weight(font.weight),
            u8::from(font.mono),
            u8::from(center)
        );
        for c in text.chars() {
            match c {
                '"' => self.out.push_str("\\\""),
                '\\' => self.out.push_str("\\\\"),
                c if c < ' ' => self.out.push(' '),
                c => self.out.push(c),
            }
        }
        self.out.push_str("\"]");
    }
}

enum Ink {
    Fill(u32),
    Stroke(u32, f32),
}

fn page(frame: &[Drawn], pulse: f32) -> String {
    let mut s = Sheet {
        out: String::new(),
        clips: Vec::new(),
    };
    for d in frame.iter().filter(|d| d.alpha > SEEN) {
        one(&mut s, d, pulse);
    }
    let mut clips = String::new();
    for c in &s.clips {
        let comma = if clips.is_empty() { "" } else { "," };
        let _ = write!(
            clips,
            "{comma}[{:.2},{:.2},{:.2},{:.2}]",
            c[0], c[1], c[2], c[3]
        );
    }
    format!("{{\"clips\":[{clips}],\"parts\":[{}]}}", s.out)
}

fn one(s: &mut Sheet, d: &Drawn, pulse: f32) {
    let small = d.w <= 0. || d.h <= 0.;
    match &d.kind {
        Kind::Group => {}
        Kind::Rect {
            fill,
            stroke,
            radius,
        } => {
            if !small {
                let fill = fill.map_or(-1, i64::from);
                let stroke = stroke.map_or((-1, 0.), |(c, w)| (i64::from(c), w));
                let r = radius.min(d.w / 2.).min(d.h / 2.);
                s.rect(d, d.alpha, fill, stroke, r);
            }
        }
        Kind::Skeleton => {
            let alpha = d.alpha * (0.45 + 0.4 * pulse);
            s.rect(d, alpha, MENU_CARD.into(), (-1, 0.), 12.);
        }
        Kind::Outline => {
            let alpha = d.alpha * (0.55 + 0.45 * pulse);
            let line = (WINDOW_HAIRLINE.into(), 1.);
            s.rect(d, alpha, PILL.into(), line, 12f32.min(d.h / 2.));
        }
        Kind::Text { text, font, color } => {
            s.words(d, text, *font, *color, (d.x, d.y), d.h, false);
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
            let text = format!("{}{}{}", unit.0, num((value * k).round() / k), unit.1);
            let h = (font.size * 1.4).round();
            s.words(d, &text, *font, *color, (d.x + d.w, d.y), h, *center);
        }
        Kind::Poly { pts, color, alpha } => {
            s.path(d, "", d.alpha * alpha, Ink::Fill(*color), &polygon(pts));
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
            let alpha = if d.show < 1. { d.alpha * 2. } else { d.alpha };
            let shown = total * d.show;
            let end = if *arrow {
                (shown - HEAD * 0.7).max(0.)
            } else {
                shown
            };
            let start = if *arrow_back {
                (HEAD * 0.7).min(end)
            } else {
                0.
            };
            let line = stroke(&cut(pts, start, end), *radius);
            s.path(d, "", alpha, Ink::Stroke(*color, *width), &line);
            if *arrow {
                let from = along(pts, (shown - HEAD).max(0.));
                tip(s, d, "a", alpha, *color, from, along(pts, shown));
            }
            if *arrow_back {
                let from = along(pts, HEAD.min(shown));
                tip(s, d, "b", alpha, *color, from, pts[0]);
            }
        }
    }
}

fn polygon(pts: &[P]) -> String {
    let mut out = String::new();
    for (i, p) in pts.iter().enumerate() {
        let _ = write!(
            out,
            "{}{:.2} {:.2}",
            if i == 0 { 'M' } else { 'L' },
            p.0,
            p.1
        );
    }
    out + "Z"
}

fn stroke(pts: &[P], radius: f32) -> String {
    let mut out = format!("M{:.2} {:.2}", pts[0].0, pts[0].1);
    for i in 1..pts.len() {
        let p = pts[i];
        let next = pts.get(i + 1).filter(|_| radius > 0.);
        let bend = next.and_then(|next| {
            let (la, lb) = (length(&pts[i - 1..=i]), length(&pts[i..=i + 1]));
            let r = radius.min(la / 2.).min(lb / 2.);
            let near = |q: P, l: f32| (p.0 + (q.0 - p.0) * r / l, p.1 + (q.1 - p.1) * r / l);
            (r >= 0.3).then(|| (near(pts[i - 1], la), near(*next, lb)))
        });
        let _ = match bend {
            Some((a, b)) => write!(
                out,
                "L{:.2} {:.2}Q{:.2} {:.2} {:.2} {:.2}",
                a.0, a.1, p.0, p.1, b.0, b.1
            ),
            None => write!(out, "L{:.2} {:.2}", p.0, p.1),
        };
    }
    out
}

fn tip(s: &mut Sheet, d: &Drawn, part: &str, alpha: f32, color: u32, a: P, b: P) {
    let l = (b.0 - a.0).hypot(b.1 - a.1);
    if l < 0.5 {
        return;
    }
    let (ux, uy) = ((b.0 - a.0) / l, (b.1 - a.1) / l);
    let base = (b.0 - ux * HEAD, b.1 - uy * HEAD);
    let head = [
        b,
        (base.0 - uy * 3.6, base.1 + ux * 3.6),
        (base.0 + uy * 3.6, base.1 - ux * 3.6),
    ];
    s.path(d, part, alpha, Ink::Fill(color), &polygon(&head));
}
