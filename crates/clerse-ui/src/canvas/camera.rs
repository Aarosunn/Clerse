use clerse_protocol::{NodeId, ProjectId};
use std::ops::RangeInclusive;

use super::fit::{BAR_DEPTH, CRUMB_DEPTH, MapAsk, initial_camera, popout_start, popouts};
use crate::canvas::scene::{Rect, WinId};
use crate::canvas::section;
use crate::canvas::select::union;

pub(super) const MARGIN: f32 = 16.;

pub const REVEAL_SPARE: (f32, f32) = (2. * MARGIN, 2. * MARGIN + CRUMB_DEPTH + BAR_DEPTH);

pub fn reveal(r: Rect, pan: (f32, f32), zoom: f32, c: Rect, minimap: bool) -> (f32, f32) {
    let fit = |a: f32, b: f32, lo: f32, hi: f32| {
        if a < lo {
            lo - a
        } else if b > hi {
            (hi - b).max(lo - a)
        } else {
            0.
        }
    };
    let (x0, y0) = (pan.0 + r.x * zoom, pan.1 + r.y * zoom);
    let (x1, y1) = (x0 + r.w * zoom, y0 + r.h * zoom);
    let dx = fit(x0, x1, c.x + MARGIN, c.x + c.w - MARGIN);
    let under = |start: f32, len: f32| x0 + dx < c.x + start + len && c.x + start < x1 + dx;
    let map = if minimap {
        MapAsk::Open
    } else {
        MapAsk::Folded
    };
    let p = popouts(c, map);
    let mut top = c.y + MARGIN;
    if under(popout_start(c, p.crumb_len), p.crumb_len) {
        top = c.y + CRUMB_DEPTH + MARGIN;
    }
    let mut bottom = c.y + c.h - MARGIN;
    if under(popout_start(c, p.bar_len), p.bar_len) {
        bottom = bottom.min(c.y + c.h - BAR_DEPTH - MARGIN);
    }
    if let Some((w, h)) = p.minimap.size()
        && under(c.w - w, w)
    {
        bottom = bottom.min(c.y + c.h - h - MARGIN);
    }
    (dx, fit(y0, y1, top, bottom))
}

pub fn chat_fit_box(section: Rect) -> Rect {
    Rect {
        x: section.x - 16.,
        y: section.y - 40.,
        w: section.w + 32.,
        h: section.h + 56.,
    }
}

pub const CAM_FIT_KEEP_MIN: f32 = 0.7;

pub fn gone_along(cam: ((f32, f32), f32), by: (f32, f32)) -> ((f32, f32), f32) {
    let ((x, y), zoom) = cam;
    ((x - by.0 * zoom, y - by.1 * zoom), zoom)
}

pub fn cam_fit(r: Rect, c: Rect) -> ((f32, f32), f32) {
    cam_fit_with(r, c, None)
}

pub fn cam_fit_keep(r: Rect, c: Rect, current_zoom: f32) -> ((f32, f32), f32) {
    cam_fit_with(r, c, Some(current_zoom))
}

pub fn show_chosen(
    chosen: Rect,
    group: Rect,
    (pan, zoom): ((f32, f32), f32),
    c: Rect,
    minimap: bool,
) -> (f32, f32) {
    let (dx, dy) = reveal(chosen, pan, zoom, c, minimap);
    let move_by = |over: bool, by: f32| if over { by } else { 0. };
    (
        pan.0 + move_by(group.w * zoom > c.w, dx),
        pan.1 + move_by(group.h * zoom > c.h, dy),
    )
}

pub fn in_the_middle(chosen: Rect, section: Rect, c: Rect, zoom: f32, minimap: bool) -> (f32, f32) {
    let around = chat_fit_box(section);
    show_chosen(chosen, around, cam_fit_at(around, c, zoom), c, minimap)
}

const FIT_TOP: f32 = 50.;
const FIT_BOTTOM: f32 = 74.;

fn cam_fit_with(r: Rect, c: Rect, keep_zoom: Option<f32>) -> ((f32, f32), f32) {
    const FIT_MIN: f32 = 0.4;
    let h = c.h - FIT_BOTTOM - FIT_TOP;
    let zoom = match keep_zoom {
        Some(z) if z >= CAM_FIT_KEEP_MIN => z,
        _ => 1_f32
            .min((c.w - 64.) / r.w)
            .min((h - 48.) / r.h)
            .max(FIT_MIN),
    };
    cam_fit_at(r, c, zoom)
}

pub fn cam_fit_at(r: Rect, c: Rect, zoom: f32) -> ((f32, f32), f32) {
    let h = c.h - FIT_BOTTOM - FIT_TOP;
    let pan = (
        c.x + c.w / 2. - (r.x + r.w / 2.) * zoom,
        c.y + FIT_TOP + h / 2. - (r.y + r.h / 2.) * zoom,
    );
    (pan, zoom)
}

pub const ALL_ZOOM_MIN: f32 = 0.1;
pub const ALL_SPARE: f32 = 20.;
const NAMES_BEGIN: f32 = 40.;
const NAMES_WHOLE: f32 = 30.;

pub fn names_shown(zoom: f32) -> f32 {
    ((NAMES_BEGIN - (zoom * 100.).round()) / (NAMES_BEGIN - NAMES_WHOLE)).clamp(0., 1.)
}

struct AllChats {
    around: Rect,
    canvas: Rect,
}

impl AllChats {
    fn centred(&self, percent: u32) -> ((f32, f32), f32) {
        let zoom = percent as f32 / 100.;
        (cam_centred_on(middle(self.around), self.canvas, zoom), zoom)
    }

    fn spare(&self, zoom: f32) -> (f32, f32) {
        let (all, c) = (self.around, self.canvas);
        let on = |canvas: f32, size: f32| ((canvas - size * zoom) / 2. - ALL_SPARE).max(0.);
        (on(c.w, all.w), on(c.h, all.h))
    }

    fn largest_off_the_map(
        &self,
        map: Rect,
        percents: RangeInclusive<u32>,
        what: impl Fn(f32) -> Vec<Rect>,
    ) -> Option<((f32, f32), f32)> {
        let off = |percent: u32, gap: u32| {
            let (pan, zoom) = self.centred(percent);
            let over = what(zoom).into_iter().map(|r| {
                let right = pan.0 + (r.x + r.w) * zoom;
                let bottom = pan.1 + (r.y + r.h) * zoom;
                (right + gap as f32 - map.x, bottom + gap as f32 - map.y)
            });
            let (left, up) = shortest_way_off(&over.collect::<Vec<_>>(), self.spare(zoom))?;
            Some(((pan.0 - left, pan.1 - up), zoom))
        };
        let percent = percents.rev().find(|percent| off(*percent, 0).is_some())?;
        let gaps = 0..=ALL_SPARE as u32;
        gaps.rev().find_map(|gap| off(percent, gap))
    }

    fn farthest_from_the_map(&self, percent: u32) -> ((f32, f32), f32) {
        let (pan, zoom) = self.centred(percent);
        let (left, up) = self.spare(zoom);
        ((pan.0 - left, pan.1 - up), zoom)
    }
}

pub fn cam_fit_all(
    chats: &[Rect],
    c: Rect,
    map: Option<Rect>,
    names_at: impl Fn(f32) -> Vec<Rect>,
) -> Option<((f32, f32), f32)> {
    let around = chats.iter().copied().reduce(union)?;
    let all = AllChats { around, canvas: c };
    let room = ((c.w - 2. * ALL_SPARE) / around.w).min((c.h - 2. * ALL_SPARE) / around.h);
    let least = (ALL_ZOOM_MIN * 100.) as u32;
    let most = ((room * 100.) as u32).clamp(least, NAMES_WHOLE as u32);
    let Some(map) = map else {
        return Some(all.centred(most));
    };
    let whole_chats = all.largest_off_the_map(map, least..=most, |_| chats.to_vec());
    let names = || all.largest_off_the_map(map, least..=most, names_at);
    let off = whole_chats.or_else(names);
    Some(off.unwrap_or_else(|| all.farthest_from_the_map(least)))
}

fn shortest_way_off(over: &[(f32, f32)], spare: (f32, f32)) -> Option<(f32, f32)> {
    let up_after = |left: f32| {
        let still_over = over.iter().filter(|o| o.0 > left);
        still_over.map(|o| o.1).fold(0., f32::max)
    };
    std::iter::once(0.)
        .chain(over.iter().map(|o| o.0.max(0.)))
        .map(|left| (left, up_after(left)))
        .filter(|(left, up)| *left <= spare.0 && *up <= spare.1)
        .min_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)))
}

pub fn cam_centred_on(at: (f32, f32), c: Rect, zoom: f32) -> (f32, f32) {
    let (x, y) = middle(c);
    (x - at.0 * zoom, y - at.1 * zoom)
}

pub fn middle(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2., r.y + r.h / 2.)
}

pub fn opened_camera(
    saved: Option<((f32, f32), f32)>,
    section: Option<Rect>,
    c: Rect,
) -> Option<((f32, f32), f32)> {
    let Some(b) = section.map(chat_fit_box) else {
        return saved;
    };
    let fit = cam_fit(b, c);
    let keeps = |cam: &((f32, f32), f32)| cam.1 <= fit.1 + 1e-4 || holds(b, *cam, c);
    Some(saved.filter(keeps).unwrap_or(fit))
}

fn holds(b: Rect, (pan, zoom): ((f32, f32), f32), c: Rect) -> bool {
    let (x0, y0) = (pan.0 + b.x * zoom, pan.1 + b.y * zoom);
    let (x1, y1) = (x0 + b.w * zoom, y0 + b.h * zoom);
    x0 >= c.x - 0.5 && y0 >= c.y - 0.5 && x1 <= c.x + c.w + 0.5 && y1 <= c.y + c.h + 0.5
}

pub fn same_camera(a: ((f32, f32), f32), b: ((f32, f32), f32)) -> bool {
    (a.0.0 - b.0.0).abs() < 1. && (a.0.1 - b.0.1).abs() < 1. && (a.1 - b.1).abs() < 1e-3
}

pub fn resized(
    cam: ((f32, f32), f32),
    section: Option<Rect>,
    old: Rect,
    new: Rect,
) -> ((f32, f32), f32) {
    let kept = (super::fit::recentre(cam.0, old, new), cam.1);
    let Some(s) = section else {
        return kept;
    };
    let b = chat_fit_box(s);
    if same_camera(cam, cam_fit(b, old)) || (holds(b, cam, old) && !holds(b, kept, new)) {
        cam_fit(b, new)
    } else {
        kept
    }
}

pub const ZOOM_HOME: f32 = 0.9;
pub const ZOOM_MIN: f32 = 0.2;
pub const ZOOM_MAX: f32 = 2.0;
pub const WHEEL_ZOOM_SENS: f32 = 0.003;

/// To whole percents: gpui (`TextSystem::raster_bounds`) keeps every font size it ever drew, so
/// there must be few (ADR 0002).
pub fn quantize_rem(rem_px: f32) -> f32 {
    const PCT_PX: f32 = 16. / 100.;
    let pct = (rem_px / PCT_PX)
        .round()
        .clamp(ALL_ZOOM_MIN * 100., ZOOM_MAX * 100.);
    pct * PCT_PX
}

pub fn quantize_zoom(zoom: f32) -> f32 {
    quantize_rem(zoom * 16.0) / 16.0
}

pub fn zoom_by_hand(from: f32, to: f32) -> f32 {
    to.clamp(ZOOM_MIN.min(from), ZOOM_MAX)
}

/// `dy` as gpui gives it: positive is up, which zooms in.
pub fn wheel_zoom(zoom: f32, dy: f32) -> f32 {
    zoom_by_hand(zoom, zoom * (dy * WHEEL_ZOOM_SENS).exp())
}
/// `delta` as `gpui::PinchEvent` has it: the spread of the fingers grew by that part.
pub fn pinch_zoom(zoom: f32, delta: f32) -> f32 {
    zoom_by_hand(zoom, zoom * (1. + delta).max(0.01))
}
const HOME_TOP: f32 = 122.;
const HOME_BOTTOM: f32 = 78.;
const HEAD_ROOM: f32 = HOME_TOP - CRUMB_DEPTH / ZOOM_HOME;
const FOOT_ROOM: f32 = HOME_BOTTOM - BAR_DEPTH / ZOOM_HOME;
const SIDE_ROOM: f32 = 28.;

fn between_bars(c: Rect) -> f32 {
    c.h - CRUMB_DEPTH - BAR_DEPTH
}

fn room_zoom(chat: Rect, c: Rect) -> f32 {
    let h = between_bars(c);
    ((c.w - 2. * MARGIN) / (chat.w + 2. * SIDE_ROOM))
        .min(h / (HEAD_ROOM + chat.h + FOOT_ROOM))
        .min((h - MARGIN) / (HEAD_ROOM + chat.h))
        .max(ZOOM_MIN)
}

fn centred(chat: Rect, c: Rect, zoom: f32) -> ((f32, f32), f32) {
    let (head, foot) = (HEAD_ROOM * zoom, (FOOT_ROOM * zoom).max(MARGIN));
    let spare = between_bars(c) - head - chat.h * zoom - foot;
    let top = c.y + CRUMB_DEPTH + spare / 2. + head;
    let pan = (
        c.x + c.w / 2. - (chat.x + chat.w / 2.) * zoom,
        top - chat.y * zoom,
    );
    (pan, zoom)
}

pub fn start_camera(section: Rect, c: Rect, held_zoom: Option<f32>) -> ((f32, f32), f32) {
    let chat = section::inside(section);
    let room = room_zoom(chat, c);
    let held = held_zoom.filter(|z| *z >= CAM_FIT_KEEP_MIN);
    if room < ZOOM_HOME - 1e-3 {
        return centred(chat, c, held.map_or(room, |z| z.min(room)));
    }
    let whole = |z: f32| chat.w * z <= c.w - 2. * MARGIN && chat.h * z <= between_bars(c);
    match held {
        Some(z) if whole(z) => cam_fit_keep(chat_fit_box(chat), c, z),
        _ => centred(chat, c, ZOOM_HOME),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Start {
    camera: ((f32, f32), f32),
    at: (f32, f32),
    held_zoom: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub project: Option<ProjectId>,
    pub node: Option<NodeId>,
    pub win: WinId,
    pub fresh: bool,
    pub rect: Rect,
    pub requests: usize,
    pub section: Option<Rect>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Follow {
    key: Option<(Option<NodeId>, WinId, usize)>,
    rect: Option<Rect>,
    centred: Option<ProjectId>,
    opened: Option<Option<ProjectId>>,
    pub fitted: bool,
    restored: bool,
    start: Option<Start>,
}

impl Follow {
    pub fn start(&mut self, section: Rect, c: Rect, held_zoom: Option<f32>) -> ((f32, f32), f32) {
        let camera = start_camera(section, c, held_zoom);
        let at = (section.x, section.y);
        self.start = Some(Start {
            camera,
            at,
            held_zoom,
        });
        camera
    }

    pub fn found_at_start(&mut self, camera: ((f32, f32), f32), section: Rect, c: Rect) {
        if same_camera(camera, start_camera(section, c, None)) {
            self.start(section, c, None);
        }
    }

    pub fn resized(
        &mut self,
        cam: ((f32, f32), f32),
        section: Option<Rect>,
        old: Rect,
        new: Rect,
    ) -> ((f32, f32), f32) {
        let still = |s: &Start, r: Rect| same_camera(s.camera, cam) && s.at == (r.x, r.y);
        match (self.start, section) {
            (Some(s), Some(r)) if still(&s, r) => self.start(r, new, s.held_zoom),
            _ => resized(cam, section, old, new),
        }
    }

    pub fn step(
        &mut self,
        t: Target,
        pan: (f32, f32),
        zoom: f32,
        c: Rect,
        minimap: bool,
    ) -> Option<((f32, f32), f32)> {
        let (start, start_zoom) = (pan, zoom);
        let (mut pan, mut zoom) = (pan, zoom);
        let mut moved = false;
        self.fitted = self.opened != Some(t.project);
        if self.fitted {
            self.opened = Some(t.project);
            self.restored = false;
            (pan, zoom) = match t.section {
                Some(s) => cam_fit(chat_fit_box(s), c),
                None => initial_camera(c),
            };
            moved = (pan, zoom) != (start, start_zoom);
        }
        if t.fresh
            && let Some(section) = t.section
            && (self.fitted || self.centred != t.project)
        {
            self.centred = t.project;
            self.fitted = false;
            (pan, zoom) = self.start(section, c, None);
            moved = true;
        }
        let key = (t.node, t.win, t.requests);
        let in_view = |r: Rect| {
            let (dx, dy) = reveal(r, pan, zoom, c, minimap);
            dx.abs() < 0.5 && dy.abs() < 0.5
        };
        let reveal_now = if self.key != Some(key) {
            true
        } else if self.rect != Some(t.rect) {
            self.rect.is_some_and(in_view)
        } else {
            false
        };
        self.key = Some(key);
        self.rect = Some(t.rect);
        if reveal_now {
            let (dx, dy) = reveal(t.rect, pan, zoom, c, minimap);
            pan = (pan.0 + dx, pan.1 + dy);
            moved |= (dx, dy) != (0., 0.);
        }
        moved.then_some((pan, zoom))
    }
}

impl Follow {
    pub fn go_along(&mut self, by: (f32, f32)) {
        if let Some(r) = &mut self.rect {
            *r = r.moved(by);
        }
        if let Some(s) = &mut self.start {
            s.camera = gone_along(s.camera, by);
            s.at = (s.at.0 + by.0, s.at.1 + by.1);
        }
    }

    pub fn renumber(&mut self, from: WinId, to: WinId, node: Option<NodeId>) {
        if let Some((at, win, _)) = self.key.as_mut().filter(|(_, win, _)| *win == from) {
            (*at, *win) = (node, to);
        }
    }

    pub fn track(&mut self, t: Target) {
        self.key = Some((t.node, t.win, t.requests));
        self.rect = Some(t.rect);
    }

    pub fn restored(&self) -> bool {
        self.restored
    }

    pub fn restore(
        &mut self,
        saved: Option<Option<((f32, f32), f32)>>,
    ) -> Option<Option<((f32, f32), f32)>> {
        let s = saved?;
        if self.restored || self.opened.is_none() {
            return None;
        }
        self.restored = true;
        if s.is_some() {
            self.fitted = false;
        }
        Some(s)
    }
}

pub fn zoom_snap(zoom: f32, up: bool) -> f32 {
    // 0.8 is not exact in f32: without the nudge it snaps to itself.
    let t = zoom * 10.;
    let n = if up {
        (t + 1e-3).floor() + 1.
    } else {
        (t - 1e-3).ceil() - 1.
    };
    n / 10.
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    pub from: ((f32, f32), f32),
    pub to: ((f32, f32), f32),
    pub start_ms: f64,
    pub dur_ms: f64,
    pub ease: Ease,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ease {
    #[default]
    Standard,
    Cubic,
    CubicInOut,
    Glide,
}

impl Ease {
    pub fn at(self, t: f32) -> f32 {
        match self {
            Ease::Standard => clerse_theme::motion::ease_out_quint(t),
            Ease::Cubic => clerse_theme::motion::ease_out_cubic(t),
            Ease::CubicInOut => clerse_theme::motion::ease_in_out_cubic(t),
            Ease::Glide => clerse_theme::motion::ease_glide(t),
        }
    }
}

impl Glide {
    pub fn at(&self, now_ms: f64) -> ((f32, f32), f32) {
        if self.dur_ms <= 0. || now_ms >= self.start_ms + self.dur_ms {
            return self.to;
        }
        let t = self
            .ease
            .at(((now_ms - self.start_ms) / self.dur_ms).max(0.) as f32);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let ((fx, fy), fz) = self.from;
        let ((tx, ty), tz) = self.to;
        ((lerp(fx, tx), lerp(fy, ty)), lerp(fz, tz))
    }
    pub fn go_along(&mut self, by: (f32, f32)) {
        self.from = gone_along(self.from, by);
        self.to = gone_along(self.to, by);
    }
    pub fn done(&self, now_ms: f64) -> bool {
        now_ms >= self.start_ms + self.dur_ms
    }
    pub fn retarget(
        current: Option<&Glide>,
        shown: ((f32, f32), f32),
        to: ((f32, f32), f32),
        now_ms: f64,
        dur_ms: f64,
    ) -> Glide {
        Glide {
            from: current.map_or(shown, |g| g.at(now_ms)),
            to,
            start_ms: now_ms,
            dur_ms,
            ease: Ease::Standard,
        }
    }

    pub fn eased(self, ease: Ease) -> Glide {
        Glide { ease, ..self }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KeyPan {
    pub(crate) goal: Option<(f32, f32)>,
}

impl KeyPan {
    pub const PRESS_FRAC: f32 = 0.25;
    pub const HELD_FRAC: f32 = 0.12;
    pub const EASE: f32 = 0.22;
    pub const EPS: f32 = 0.5;

    pub fn active(&self) -> bool {
        self.goal.is_some()
    }

    pub fn cancel(&mut self) {
        self.goal = None;
    }

    pub fn nudge(&mut self, pan: (f32, f32), dir: (f32, f32), view: (f32, f32), held: bool) {
        let f = if held {
            Self::HELD_FRAC
        } else {
            Self::PRESS_FRAC
        };
        let (gx, gy) = self.goal.unwrap_or(pan);
        self.goal = Some((gx + dir.0 * view.0 * f, gy + dir.1 * view.1 * f));
    }

    pub fn shift(&mut self, pan: (f32, f32), (dx, dy): (f32, f32)) {
        let (gx, gy) = self.goal.unwrap_or(pan);
        self.goal = Some((gx + dx, gy + dy));
    }

    pub fn step(&mut self, pan: (f32, f32), reduced_motion: bool) -> Option<((f32, f32), bool)> {
        let (gx, gy) = self.goal?;
        let (dx, dy) = (gx - pan.0, gy - pan.1);
        if reduced_motion || (dx.abs() < Self::EPS && dy.abs() < Self::EPS) {
            self.goal = None;
            Some(((gx, gy), false))
        } else {
            Some(((pan.0 + dx * Self::EASE, pan.1 + dy * Self::EASE), true))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::fit::{MAP_H, MAP_TAB_H};

    #[test]
    fn a_key_pan_step_eases_toward_the_goal_and_piles_up() {
        let mut k = KeyPan::default();
        k.shift((0., 0.), (80., 0.));
        k.shift((10., 0.), (80., 0.));
        assert_eq!(k.goal, Some((160., 0.)));
        let ((x, _), running) = k.step((0., 0.), false).unwrap();
        assert!(running && (x - 160. * KeyPan::EASE).abs() < 1e-3);
    }

    #[test]
    fn cam_fit_centres_the_box_at_most_at_full_size() {
        let c = Rect {
            x: 0.,
            y: 0.,
            w: 1600.,
            h: 1000.,
        };
        let r = |x, y, w, h| Rect { x, y, w, h };
        assert_eq!(cam_fit(r(100., 50., 1000., 600.), c), ((200., 138.), 1.));
        assert_eq!(cam_fit(r(0., 0., 3072., 1656.), c), ((32., 74.), 0.5));
        assert_eq!(cam_fit(r(0., 0., 10000., 600.), c).1, 0.4);
        assert_eq!(
            chat_fit_box(r(100., 50., 1000., 600.)),
            r(84., 10., 1032., 656.)
        );
    }

    #[test]
    fn cam_fit_keep_preserves_zoom_at_or_above_point_seven() {
        let c = Rect {
            x: 0.,
            y: 0.,
            w: 1600.,
            h: 1000.,
        };
        let r = Rect {
            x: 100.,
            y: 50.,
            w: 1000.,
            h: 600.,
        };
        let (pan, z) = cam_fit_keep(r, c, 0.8);
        assert_eq!(z, 0.8);
        assert_eq!(pan, (800. - 600. * 0.8, 50. + 438. - 350. * 0.8));
        assert_eq!(cam_fit_keep(r, c, 0.5), cam_fit(r, c));
        assert_eq!(cam_fit_keep(r, c, 0.7).1, 0.7);
    }

    #[test]
    fn all_chats_fit_with_room_round_them_or_as_much_as_the_least_zoom_shows() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        let c = r(72., 12., 1518., 976.);
        let side = |all: Rect| {
            let ((x, y), zoom) = cam_fit_all(&[all], c, None, |_| vec![]).unwrap();
            assert_eq!((zoom * 100.).round() / 100., zoom, "a whole percent");
            let left = x + all.x * zoom - c.x;
            let top = y + all.y * zoom - c.y;
            let right = c.w - left - all.w * zoom;
            let bottom = c.h - top - all.h * zoom;
            assert!((left - right).abs() < 0.1 && (top - bottom).abs() < 0.1);
            (zoom, left.min(top))
        };
        let (zoom, spare) = side(r(-3000., -2200., 7000., 4700.));
        assert!(zoom < 0.3 && spare >= ALL_SPARE, "{zoom} {spare}");
        let (zoom, spare) = side(r(50., 60., 1200., 800.));
        assert!(zoom == 0.3 && spare > ALL_SPARE, "the names show");
        let (zoom, spare) = side(r(0., 0., 40_000., 5000.));
        assert!(zoom == ALL_ZOOM_MIN && spare < 0., "{zoom} {spare}");
    }

    #[test]
    fn all_chats_move_the_shorter_way_off_the_map_and_shrink_only_when_they_must() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        let c = r(50., 10., 800., 500.);
        let map = r(600., 360., 250., 150.);
        let fit = |chats: &[Rect]| cam_fit_all(chats, c, Some(map), |_| vec![]).unwrap();
        let middle = |chats: &[Rect]| cam_fit_all(chats, c, None, |_| vec![]).unwrap();
        let moved = |chats: &[Rect]| {
            let ((a, b), (x, y)) = (middle(chats), fit(chats).0);
            assert_eq!(fit(chats).1, b, "{chats:?}");
            (
                ((a.0 - x) * 10.).round() / 10.,
                ((a.1 - y) * 10.).round() / 10.,
            )
        };

        let empty_corner = [r(0., 0., 1000., 400.), r(0., 0., 400., 1500.)];
        assert_eq!(moved(&empty_corner), (0., 0.));
        let wide = [r(0., 0., 2400., 600.)];
        assert_eq!(moved(&wide), (0., 10.), "up is shorter");
        let tall = [r(0., 0., 1000., 1500.)];
        assert_eq!(moved(&tall), (20., 0.), "left is shorter");
        let wide_and_cut_off = [r(0., 0., 8000., 2500.)];
        assert_eq!(moved(&wide_and_cut_off), (0., 45.), "cut off evenly");

        let full = [r(0., 0., 3800., 2300.)];
        assert_eq!((middle(&full).1, fit(&full).1), (0.2, 0.14));
        let ((x, y), zoom) = fit(&full);
        assert!(x + 3800. * zoom <= 850. - ALL_SPARE && x >= 50. + ALL_SPARE);
        assert!(y + 2300. * zoom <= 360. && y >= 10. + ALL_SPARE - 0.1);
        let one_goes_left_and_one_up = [r(0., 0., 5000., 2680.), r(0., 0., 4080., 3600.)];
        assert_eq!(moved(&one_goes_left_and_one_up), (47.6, 13.6));
        let larger_than_any_room = [r(0., 0., 9000., 6000.)];
        assert_eq!(moved(&larger_than_any_room), (0., 0.));
        assert_eq!(cam_fit_all(&[], c, Some(map), |_| vec![]), None);
    }

    #[test]
    fn chats_too_large_for_the_room_beside_the_map_keep_their_names_off_it() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        let c = r(50., 10., 800., 500.);
        let map = r(600., 360., 250., 150.);
        let chat = [r(0., 0., 6000., 3500.)];
        let fit = |x: f32, y: f32| {
            let words = |zoom: f32| {
                let (w, h) = (60. / zoom, 40. / zoom);
                vec![r(x - w / 2., y - h / 2., w, h)]
            };
            let ((x, y), zoom) = cam_fit_all(&chat, c, Some(map), words).unwrap();
            (x.round(), y.round(), zoom)
        };
        assert_eq!(fit(3000., 1750.), (90., 50., 0.12), "in the middle");
        assert_eq!(fit(5000., 2600.), (120., 34., 0.11), "20 px above the map");
        assert_eq!(fit(5900., 3450.), (70., 30., 0.1), "as far as it goes");
    }

    #[test]
    fn names_take_the_place_of_text_between_40_and_30_percent() {
        for (zoom, shown) in [(2., 0.), (0.4, 0.), (0.35, 0.5), (0.3, 1.), (0.1, 1.)] {
            assert_eq!(names_shown(zoom), shown, "{zoom}");
        }
    }

    #[test]
    fn by_hand_the_zoom_stops_at_20_percent_and_from_below_never_jumps() {
        assert_eq!(wheel_zoom(0.25, -500.), ZOOM_MIN);
        assert_eq!(wheel_zoom(0.13, -500.), 0.13);
        assert_eq!(pinch_zoom(0.13, -0.5), 0.13);
        let in_a_bit = wheel_zoom(0.13, 20.);
        assert!(0.13 < in_a_bit && in_a_bit < 0.15, "{in_a_bit}");
    }

    #[test]
    fn a_group_wider_than_the_canvas_shows_the_chosen_window() {
        let group = Rect {
            x: 0.,
            y: 0.,
            w: 2400.,
            h: 600.,
        };
        let window = |x: f32, w: f32| Rect {
            x,
            y: 40.,
            w,
            h: 500.,
        };
        let fit = cam_fit_keep(group, C, 1.);
        let shown = |r: Rect| {
            let pan = show_chosen(r, group, fit, C, false);
            assert_eq!(pan.1, fit.0.1, "its height fits");
            (pan.0 + r.x - C.x, pan.0 + r.x + r.w - C.x)
        };
        assert_eq!(shown(window(0., 800.)).0, MARGIN);
        assert_eq!(shown(window(1600., 800.)).1, C.w - MARGIN);
        assert_eq!(shown(window(100., C.w + 200.)).0, MARGIN);
        let small = Rect { w: 900., ..group };
        let fit = cam_fit_keep(small, C, 1.);
        assert_eq!(show_chosen(window(0., 300.), small, fit, C, false), fit.0);
    }

    #[test]
    fn wheel_zoom_exponential_and_clamped() {
        assert_eq!(ZOOM_HOME, 0.9);
        let z = wheel_zoom(1.0, 100.);
        assert!((z - (0.3_f32).exp()).abs() < 1e-6, "{z}");
        let z_out = wheel_zoom(1.0, -100.);
        assert!((z_out - (-0.3_f32).exp()).abs() < 1e-6, "{z_out}");
        assert_eq!(wheel_zoom(0.25, -500.), ZOOM_MIN);
        assert_eq!(wheel_zoom(1.8, 500.), ZOOM_MAX);
    }

    #[test]
    fn key_pan_nudges_quarter_screen_and_eases_by_0_22() {
        let mut kp = KeyPan::default();
        assert!(!kp.active());
        kp.nudge((0., 0.), (1., 0.), (1600., 1000.), false);
        assert_eq!(kp.goal, Some((400., 0.)));
        let (p1, running) = kp.step((0., 0.), false).unwrap();
        assert!(running);
        assert!((p1.0 - 88.).abs() < 1e-4 && p1.1 == 0.);
        kp.nudge(p1, (1., 0.), (1600., 1000.), true);
        assert_eq!(kp.goal, Some((592., 0.)));
        let mut cur = p1;
        let mut steps = 0;
        while let Some((next, more)) = kp.step(cur, false) {
            cur = next;
            steps += 1;
            if !more {
                break;
            }
            assert!(steps < 200);
        }
        assert_eq!(cur, (592., 0.));
        assert!(!kp.active());
        kp.nudge((10., 20.), (0., -1.), (1600., 1000.), false);
        assert_eq!(kp.step((10., 20.), true), Some(((10., -230.), false)));
        assert!(!kp.active());
    }

    fn new_chat() -> Rect {
        let size = crate::canvas::layout::NEW_CHAT;
        let home = section::Home::new(size, false);
        section::frame(&home.layout(1, (368., 112.)))
    }

    fn sees_new_chat(frame: Rect, (pan, zoom): ((f32, f32), f32), c: Rect) {
        let (x0, y0) = (pan.0 + frame.x * zoom, pan.1 + frame.y * zoom);
        let (x1, y1) = (x0 + frame.w * zoom, y0 + frame.h * zoom);
        let title = clerse_theme::tokens::SECTION_TAB * zoom;
        assert!(x0 >= c.x + MARGIN - 0.01, "left {x0}");
        assert!(x1 <= c.x + c.w - MARGIN + 0.01, "right {x1}");
        assert!(y0 - title >= c.y + CRUMB_DEPTH - 0.01, "top {y0}");
        assert!(y1 <= c.y + c.h - BAR_DEPTH + 0.01, "bottom {y1}");
        assert!((x0 + x1 - 2. * c.x - c.w).abs() < 0.01, "centred");
        let chat = section::inside(frame);
        assert_eq!(reveal(chat, pan, zoom, c, false), (0., 0.));
    }

    const WINDOWS: [(f32, f32, f32); 6] = [
        (896., 561., 0.447),
        (896., 1136., 0.854),
        (1600., 1000., 0.886),
        (1900., 1130., 0.9),
        (760., 552., 0.438),
        (640., 400., 0.282),
    ];

    #[test]
    fn a_new_chat_is_seen_whole_at_the_start_in_every_window() {
        for (w, h, want) in WINDOWS {
            let (c, chat) = (canvas_of(w, h), new_chat());
            let cam = start_camera(chat, c, None);
            assert!((cam.1 - want).abs() < 1e-3, "{w}x{h}: {}", cam.1);
            sees_new_chat(chat, cam, c);
        }
    }

    #[test]
    fn the_start_follows_the_window_to_another_size_and_back() {
        for (w, h, ..) in WINDOWS {
            let (large, small) = (canvas_of(1900., 1130.), canvas_of(w, h));
            let (mut f, chat) = (Follow::default(), new_chat());
            let first = f.start(chat, large, None);
            let cam = f.resized(first, Some(chat), large, small);
            assert_eq!(cam, start_camera(chat, small, None));
            sees_new_chat(chat, cam, small);
            assert_eq!(f.resized(cam, Some(chat), small, large), first);
        }
    }

    #[test]
    fn a_start_that_was_panned_away_is_not_brought_back() {
        let (large, small) = (canvas_of(1900., 1130.), canvas_of(896., 561.));
        let mut f = Follow::default();
        let chat = new_chat();
        let ((x, y), zoom) = f.start(chat, large, None);
        let moved = ((x + 400., y), zoom);
        assert_eq!(
            f.resized(moved, Some(chat), large, small),
            resized(moved, Some(chat), large, small)
        );
    }

    #[test]
    fn a_chat_added_at_a_held_zoom_keeps_it_while_it_is_seen_whole() {
        let zoom = |w: f32, h: f32, held: f32| {
            let c = canvas_of(w, h);
            start_camera(new_chat(), c, Some(held)).1
        };
        assert_eq!(zoom(1600., 1000., 0.8), 0.8);
        assert_eq!(zoom(1900., 1130., 1.), 1.);
        assert_eq!(zoom(1900., 1130., 1.5), ZOOM_HOME);
        assert_eq!(zoom(1900., 1130., 0.5), ZOOM_HOME);
        let room = zoom(896., 561., 0.9);
        assert!((room - 0.447).abs() < 1e-3, "{room}");
        assert_eq!(zoom(896., 561., room), room);
        assert_eq!(zoom(896., 561., 0.3), room);
        assert_eq!(zoom(896., 1136., 0.75), 0.75);
    }

    #[test]
    fn a_saved_camera_that_shows_the_section_whole_is_kept() {
        let c = canvas_of(896., 561.);
        let chat = new_chat();
        let start = start_camera(chat, c, None);
        assert!(start.1 > cam_fit(chat_fit_box(chat), c).1);
        assert_eq!(opened_camera(Some(start), Some(chat), c), Some(start));
    }

    #[test]
    fn a_saved_camera_comes_back_once_per_opening_after_the_layout_loads() {
        let mut f = Follow::default();
        let c = C;
        let saved = Some(((10., 20.), 0.5));
        f.step(target(1, MAIN), (0., 0.), 1., c, false);
        assert_eq!(f.restore(None), None, "not loaded yet");
        assert_eq!(f.restore(Some(saved)), Some(saved));
        assert!(!f.fitted);
        assert_eq!(f.restore(Some(saved)), None, "once");
        let mut t = target(1, MAIN);
        t.project = Some(2);
        f.step(t, (0., 0.), 1., c, false);
        assert_eq!(f.restore(Some(None)), Some(None), "nothing saved: once too");
        f.step(target(1, MAIN), (0., 0.), 1., c, false);
        assert_eq!(f.restore(Some(saved)), Some(saved));
    }

    #[test]
    fn zoom_keys_snap_to_the_next_multiple_of_ten_percent() {
        assert_eq!(zoom_snap(0.87, false), 0.8);
        assert_eq!(zoom_snap(0.87, true), 0.9);
        let mut z = 0.3_f32;
        for i in 4..=30 {
            z = zoom_snap(z, true);
            assert_eq!(z, i as f32 / 10.);
        }
        for i in (3..30).rev() {
            z = zoom_snap(z, false);
            assert_eq!(z, i as f32 / 10.);
        }
        assert_eq!(zoom_snap(0.25, true), 0.3);
        assert_eq!(zoom_snap(0.25, false), 0.2);
    }

    #[test]
    fn a_cubic_glide_is_the_artifacts_ease_out_cubic() {
        let g = Glide {
            from: ((0., 0.), 1.),
            to: ((100., 0.), 1.),
            start_ms: 0.,
            dur_ms: 320.,
            ease: Ease::Cubic,
        };
        let ((x, _), _) = g.at(160.);
        assert!((x - 87.5).abs() < 1e-3, "{x}");
        assert_eq!(g.at(320.), g.to);
    }

    #[test]
    fn a_glide_eases_from_start_to_end_and_retargets_from_where_it_is() {
        let g = Glide {
            from: ((0., 0.), 1.),
            to: ((100., -50.), 2.),
            start_ms: 1000.,
            dur_ms: 200.,
            ease: Ease::Standard,
        };
        assert_eq!(g.at(1000.), ((0., 0.), 1.), "start");
        let ((x, y), z) = g.at(1100.);
        assert!(
            x > 50. && x < 100. && y < -25. && z > 1.5 && z < 2.,
            "{x} {y} {z}"
        );
        assert_eq!(g.at(1200.), g.to, "end");
        assert!(g.done(1200.) && !g.done(1199.));
        let r = Glide::retarget(Some(&g), ((9., 9.), 9.), ((0., 0.), 1.), 1100., 200.);
        assert_eq!(r.from, g.at(1100.));
        assert_eq!(r.at(1100.), g.at(1100.), "no jump");
        assert_eq!(r.to, ((0., 0.), 1.));
        let n = Glide::retarget(None, ((5., 5.), 1.), ((7., 7.), 1.), 0., 0.);
        assert_eq!((n.from, n.at(0.)), (((5., 5.), 1.), ((7., 7.), 1.)));
    }

    const C: Rect = Rect {
        x: 64.,
        y: 12.,
        w: 1518.,
        h: 976.,
    };
    const MAIN: Rect = Rect {
        x: 382.,
        y: 124.,
        w: 511.,
        h: 773.,
    };

    #[test]
    fn reveal_moves_only_what_is_out_of_view() {
        assert_eq!(reveal(MAIN, (0., 0.), 1., C, true), (0., 0.));
        let low = Rect {
            x: 1100.,
            y: 900.,
            w: 420.,
            h: 300.,
        };
        let (dx, dy) = reveal(low, (0., 0.), 1., C, true);
        assert_eq!(dx, 0.);
        assert_eq!(900. + 300. + dy, C.y + C.h - MAP_H - MARGIN);
        let (_, dy) = reveal(low, (0., 0.), 1., C, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - MAP_TAB_H - MARGIN);
        let (_, dy) = reveal(Rect { w: 300., ..low }, (0., 0.), 1., C, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - MARGIN);
        let (_, dy) = reveal(Rect { x: 960., ..low }, (0., 0.), 1., C, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - BAR_DEPTH - MARGIN);
        let (_, dy) = reveal(MAIN, (0., -400.), 1., C, true);
        assert_eq!(124. - 400. + dy, C.y + CRUMB_DEPTH + MARGIN);
    }

    fn target(node: NodeId, rect: Rect) -> Target {
        Target {
            project: Some(1),
            node: Some(node),
            win: 7,
            fresh: false,
            rect,
            requests: 0,
            section: None,
        }
    }

    #[test]
    fn a_growing_window_is_followed_only_while_it_is_in_view() {
        let mut f = Follow::default();
        let r = Rect {
            x: 960.,
            y: 500.,
            w: 588.,
            h: 220.,
        };
        assert_eq!(f.step(target(5, r), (0., 0.), 1., C, true), None);
        let taller = Rect { h: 400., ..r };
        let (pan, _) = f.step(target(5, taller), (0., 0.), 1., C, true).unwrap();
        assert_eq!(reveal(taller, pan, 1., C, true), (0., 0.));
        let away = (pan.0, pan.1 + 900.);
        let taller2 = Rect { h: 420., ..r };
        assert_eq!(f.step(target(5, taller2), away, 1., C, true), None);
        assert_eq!(f.step(target(5, taller2), away, 1., C, true), None);
        assert!(f.step(target(6, taller2), away, 1., C, true).is_some());
    }

    #[test]
    fn a_held_window_is_tracked_not_followed() {
        let mut f = Follow::default();
        let r = Rect {
            x: 960.,
            y: 500.,
            w: 588.,
            h: 220.,
        };
        assert_eq!(f.step(target(5, r), (0., 0.), 1., C, true), None);
        let low = Rect { y: 900., ..r };
        let mut untracked = f.clone();
        assert!(
            untracked
                .step(target(6, low), (0., 0.), 1., C, true)
                .is_some(),
            "followed without the hold"
        );
        f.track(target(6, low));
        assert_eq!(
            f.step(target(6, low), (0., 0.), 1., C, true),
            None,
            "released: the camera stays where it was"
        );
    }

    #[test]
    fn a_chat_the_camera_went_along_with_is_not_followed_again() {
        let mut f = Follow::default();
        let mut pan = (0., -600.);
        f.track(target(5, MAIN));
        f.opened = Some(Some(1));
        let up = Rect {
            y: MAIN.y - 600.,
            ..MAIN
        };
        assert!(
            f.clone().step(target(5, up), pan, 1., C, false).is_none(),
            "out of view before it moved"
        );
        (pan, _) = gone_along((pan, 1.), (0., -600.));
        assert!(
            f.clone().step(target(5, up), pan, 1., C, false).is_some(),
            "its old place is in view now"
        );
        f.go_along((0., -600.));
        assert_eq!(f.step(target(5, up), pan, 1., C, false), None);
    }

    #[test]
    fn a_start_that_went_along_still_follows_the_window_to_another_size() {
        let (large, small) = (canvas_of(1900., 1130.), canvas_of(896., 561.));
        let (mut f, chat) = (Follow::default(), new_chat());
        let cam = gone_along(f.start(chat, large, None), (0., -950.));
        f.go_along((0., -950.));
        let up = Rect {
            y: chat.y - 950.,
            ..chat
        };
        assert_eq!(
            f.resized(cam, Some(up), large, small),
            start_camera(up, small, None)
        );
    }

    #[test]
    fn opening_a_project_fits_it_once() {
        let small = crate::canvas::fit::canvas_rect(1000., 640.);
        let mut f = Follow::default();
        let (pan, zoom) = f
            .step(target(5, MAIN), (300., 300.), 1., small, true)
            .unwrap();
        assert!(f.fitted);
        assert!(zoom < 1.);
        assert_eq!(reveal(MAIN, pan, zoom, small, true), (0., 0.));
        assert_eq!(f.step(target(5, MAIN), pan, 1., small, true), None);
        assert!(!f.fitted);
        let other = Target {
            project: Some(2),
            ..target(5, MAIN)
        };
        assert!(f.step(other, (0., 0.), 1., small, true).is_some());
        assert!(f.fitted);
    }

    #[test]
    fn a_fresh_project_is_centred_at_home_zoom_once() {
        let mut f = Follow::default();
        let t = Target {
            node: None,
            win: 0,
            fresh: true,
            section: Some(MAIN),
            ..target(0, MAIN)
        };
        let (pan, zoom) = f.step(t, (0., 0.), 0.5, C, true).unwrap();
        assert_eq!(zoom, ZOOM_HOME);
        let k = ZOOM_HOME;
        assert!((pan.0 + (MAIN.x + MAIN.w / 2.) * k - (C.x + C.w / 2.)).abs() < 1e-3);
        sees_new_chat(MAIN, (pan, zoom), C);
        assert_eq!(f.step(t, (pan.0 - 300., pan.1), 1., C, true), None);
    }

    #[test]
    fn a_window_revealed_to_the_edge_still_follows_at_90_percent() {
        let mut f = Follow::default();
        let r = Rect {
            x: 960.,
            y: 500.,
            w: 588.,
            h: 220.,
        };
        let (mut pan, z) = ((0., 0.), ZOOM_HOME);
        if let Some((p, _)) = f.step(target(5, r), pan, z, C, true) {
            pan = p;
        }
        for i in 1..6 {
            let g = Rect {
                h: r.h + 80. * i as f32,
                ..r
            };
            if let Some((p, _)) = f.step(target(5, g), pan, z, C, true) {
                pan = p;
            }
            assert!(reveal(g, pan, z, C, true).1.abs() < 0.5, "step {i}");
        }
    }

    const SECTION: Rect = Rect {
        x: 40.,
        y: 60.,
        w: 1660.,
        h: 1040.,
    };

    fn canvas_of(w: f32, h: f32) -> Rect {
        crate::canvas::fit::canvas_rect(w, h)
    }

    fn shows_whole(cam: ((f32, f32), f32), c: Rect) -> bool {
        let b = chat_fit_box(SECTION);
        let ((px, py), z) = cam;
        px + b.x * z >= c.x - 0.5
            && py + b.y * z >= c.y - 0.5
            && px + (b.x + b.w) * z <= c.x + c.w + 0.5
            && py + (b.y + b.h) * z <= c.y + c.h + 0.5
    }

    #[test]
    fn opening_in_a_small_window_fits_the_section() {
        let small = canvas_of(900., 620.);
        let cam = opened_camera(None, Some(SECTION), small).unwrap();
        assert!(cam.1 < 0.6, "zoomed out: {}", cam.1);
        assert!(shows_whole(cam, small));
        let big_saved = ((-20., -30.), 1.);
        assert_eq!(
            opened_camera(Some(big_saved), Some(SECTION), small),
            Some(cam)
        );
        let far = ((10., 10.), 0.3);
        assert_eq!(opened_camera(Some(far), Some(SECTION), small), Some(far));
        assert_eq!(opened_camera(Some(big_saved), None, small), Some(big_saved));
        assert_eq!(opened_camera(None, None, small), None);
        let mut f = Follow::default();
        let t = Target {
            section: Some(SECTION),
            ..target(5, MAIN)
        };
        assert_eq!(f.step(t, (0., 0.), 1., small, false), Some(cam));
    }

    #[test]
    fn a_resize_refits_a_fitted_section() {
        let (big, small) = (canvas_of(1900., 1150.), canvas_of(900., 620.));
        let at_big = cam_fit(chat_fit_box(SECTION), big);
        let at_small = resized(at_big, Some(SECTION), big, small);
        assert_eq!(at_small, cam_fit(chat_fit_box(SECTION), small));
        assert!(at_small.1 < at_big.1);
        assert_eq!(resized(at_small, Some(SECTION), small, big), at_big);
        let moved = ((at_big.0.0 + 5., at_big.0.1), at_big.1);
        assert!(shows_whole(moved, big));
        assert_eq!(resized(moved, Some(SECTION), big, small), at_small);
        let close = ((-400., -300.), 1.5);
        let kept = resized(close, Some(SECTION), big, small);
        assert_eq!(
            kept,
            (crate::canvas::fit::recentre(close.0, big, small), 1.5)
        );
        assert_eq!(resized(at_big, None, big, small).1, at_big.1);
    }

    #[test]
    fn a_zoom_glide_moves_the_drawn_canvas_on_almost_every_frame() {
        let g = Glide {
            from: ((0., 0.), 0.9),
            to: ((0., 0.), 1.),
            start_ms: 0.,
            dur_ms: clerse_theme::motion::CAM_ZOOM.ms as f64,
            ease: Ease::Glide,
        };
        let frames: Vec<f32> = (0..=14)
            .map(|i| quantize_zoom(g.at(i as f64 * 1000. / 60.).1))
            .collect();
        let steps: Vec<f32> = frames.windows(2).map(|w| w[1] - w[0]).collect();
        let moved = steps.iter().filter(|d| **d > 1e-4).count();
        assert!(
            moved >= 9,
            "drawn zoom moved on {moved} of 14 frames: {frames:?}"
        );
        assert!(steps.iter().all(|d| *d <= 0.02 + 1e-4), "{frames:?}");
        assert!((frames[14] - 1.).abs() < 1e-5);
        assert!((Ease::Glide.at(0.5) - 0.5).abs() < 1e-6);
    }
}
