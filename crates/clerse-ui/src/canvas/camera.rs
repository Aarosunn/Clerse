use clerse_protocol::{NodeId, ProjectId};

use super::fit::{BAR_DEPTH, CRUMB_DEPTH, MapAsk, initial_camera, popout_start, popouts};
use crate::canvas::scene::{Rect, WinId};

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

pub fn cam_fit(r: Rect, c: Rect) -> ((f32, f32), f32) {
    cam_fit_with(r, c, None)
}

pub fn cam_fit_keep(r: Rect, c: Rect, current_zoom: f32) -> ((f32, f32), f32) {
    cam_fit_with(r, c, Some(current_zoom))
}

/// `pan` for a camera on `group`, so that of a group that is larger than the canvas the `chosen`
/// window in it is seen, a larger one from its top left.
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

fn cam_fit_with(r: Rect, c: Rect, keep_zoom: Option<f32>) -> ((f32, f32), f32) {
    const TOP: f32 = 50.;
    const BOTTOM: f32 = 74.;
    const FIT_MIN: f32 = 0.4;
    let h = c.h - BOTTOM - TOP;
    let zoom = match keep_zoom {
        Some(z) if z >= CAM_FIT_KEEP_MIN => z,
        _ => 1_f32
            .min((c.w - 64.) / r.w)
            .min((h - 48.) / r.h)
            .max(FIT_MIN),
    };
    let pan = (
        c.x + c.w / 2. - (r.x + r.w / 2.) * zoom,
        c.y + TOP + h / 2. - (r.y + r.h / 2.) * zoom,
    );
    (pan, zoom)
}

/// `None`: nothing to move to.
pub fn opened_camera(
    saved: Option<((f32, f32), f32)>,
    section: Option<Rect>,
    c: Rect,
) -> Option<((f32, f32), f32)> {
    let fit = section.map(|s| cam_fit(chat_fit_box(s), c));
    match (saved, fit) {
        (Some(s), Some(f)) if s.1 > f.1 + 1e-4 => Some(f),
        (Some(s), _) => Some(s),
        (None, f) => f,
    }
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
    let was = cam_fit(b, old);
    let fitted = (cam.0.0 - was.0.0).abs() < 1.
        && (cam.0.1 - was.0.1).abs() < 1.
        && (cam.1 - was.1).abs() < 1e-3;
    let whole = |(pan, zoom): ((f32, f32), f32), c: Rect| {
        let (x0, y0) = (pan.0 + b.x * zoom, pan.1 + b.y * zoom);
        let (x1, y1) = (x0 + b.w * zoom, y0 + b.h * zoom);
        x0 >= c.x - 0.5 && y0 >= c.y - 0.5 && x1 <= c.x + c.w + 0.5 && y1 <= c.y + c.h + 0.5
    };
    if fitted || (whole(cam, old) && !whole(kept, new)) {
        cam_fit(b, new)
    } else {
        kept
    }
}

pub const ZOOM_HOME: f32 = 0.9;
pub const ZOOM_MIN: f32 = 0.2;
pub const ZOOM_MAX: f32 = 2.0;
pub const WHEEL_ZOOM_SENS: f32 = 0.003;

/// `dy` as gpui gives it: positive is up, which zooms in.
pub fn wheel_zoom(zoom: f32, dy: f32) -> f32 {
    (zoom * (dy * WHEEL_ZOOM_SENS).exp()).clamp(ZOOM_MIN, ZOOM_MAX)
}
/// `delta` as `gpui::PinchEvent` has it: the spread of the fingers grew by that part.
pub fn pinch_zoom(zoom: f32, delta: f32) -> f32 {
    (zoom * (1. + delta).max(0.01)).clamp(ZOOM_MIN, ZOOM_MAX)
}
const HOME_TOP: f32 = 122.;

pub fn home_size(c: Rect) -> (f32, f32) {
    crate::canvas::layout::default_chat_size(c.w, c.h, ZOOM_HOME)
}

pub fn home_pan(win: Rect, c: Rect) -> (f32, f32) {
    (
        c.x + c.w / 2. - (win.x + win.w / 2.) * ZOOM_HOME,
        c.y + (HOME_TOP - win.y) * ZOOM_HOME,
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub project: Option<ProjectId>,
    pub node: Option<NodeId>,
    pub win: WinId,
    /// The empty project's "New chat" window.
    pub fresh: bool,
    pub rect: Rect,
    pub requests: usize,
    /// `None`: a window standing free.
    pub section: Option<Rect>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Follow {
    key: Option<(Option<NodeId>, WinId, usize)>,
    rect: Option<Rect>,
    centred: Option<ProjectId>,
    opened: Option<Option<ProjectId>>,
    /// The view goes on fitting it on a resize until the camera moves for another reason.
    pub fitted: bool,
    restored: bool,
}

impl Follow {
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
        if t.fresh && self.centred != t.project {
            self.centred = t.project;
            self.fitted = false;
            zoom = ZOOM_HOME;
            pan = home_pan(t.rect, c);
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
    pub fn track(&mut self, t: Target) {
        self.key = Some((t.node, t.win, t.requests));
        self.rect = Some(t.rect);
    }

    pub fn restored(&self) -> bool {
        self.restored
    }

    /// `saved`: `None` until `canvas.get` has answered, `Some(None)` when nothing was saved.
    /// Call after `step`: it wins.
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
    Glide,
}

impl Ease {
    pub fn at(self, t: f32) -> f32 {
        match self {
            Ease::Standard => clerse_theme::motion::ease_out_quint(t),
            Ease::Cubic => clerse_theme::motion::ease_out_cubic(t),
            Ease::Glide => clerse_theme::motion::ease_glide(t),
        }
    }
}

impl Glide {
    /// (pan, zoom) at `now_ms`, eased with `ease`; `from` before it starts, `to` once the time is up.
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
    goal: Option<(f32, f32)>,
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

    pub fn goal(&self) -> Option<(f32, f32)> {
        self.goal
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
        assert_eq!(k.goal(), Some((160., 0.)));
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
        assert_eq!(kp.goal(), Some((400., 0.)));
        let (p1, running) = kp.step((0., 0.), false).unwrap();
        assert!(running);
        assert!((p1.0 - 88.).abs() < 1e-4 && p1.1 == 0.);
        kp.nudge(p1, (1., 0.), (1600., 1000.), true);
        assert_eq!(kp.goal(), Some((592., 0.)));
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

    #[test]
    fn home_size_and_pan_for_1600x1000_window() {
        let c = crate::canvas::fit::canvas_rect(1600., 1000.);
        let (w, h) = home_size(c);
        assert_eq!(w, 860.);
        assert!((h - (c.h / ZOOM_HOME - 200.)).abs() < 1e-3, "{h}");
        assert_eq!(
            home_size(Rect {
                x: 0.,
                y: 0.,
                w: 300.,
                h: 200.
            }),
            (390., 250.)
        );
        let win = Rect {
            x: 382.,
            y: 124.,
            w,
            h,
        };
        let (px, py) = home_pan(win, c);
        let screen_top = py + win.y * ZOOM_HOME;
        assert!((screen_top - (c.y + 122. * ZOOM_HOME)).abs() < 1e-3);
        let screen_center_x = px + (win.x + win.w / 2.) * ZOOM_HOME;
        assert!((screen_center_x - (c.x + c.w / 2.)).abs() < 1e-3);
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
            ..target(0, MAIN)
        };
        let (pan, zoom) = f.step(t, (0., 0.), 0.5, C, true).unwrap();
        assert_eq!(zoom, ZOOM_HOME);
        let k = ZOOM_HOME;
        assert!((pan.0 + (MAIN.x + MAIN.w / 2.) * k - (C.x + C.w / 2.)).abs() < 1e-3);
        assert!((pan.1 + MAIN.y * k - (C.y + HOME_TOP * k)).abs() < 1e-3);
        assert_eq!(f.step(t, (pan.0 - 300., pan.1), 1., C, true), None);
    }

    #[test]
    fn home_chat_numbers() {
        let (w, h) = home_size(C);
        assert_eq!(w, 860.);
        assert!((h - (976. / 0.9 - 200.)).abs() < 1e-3);
        let small = Rect {
            w: 900.,
            h: 600.,
            ..C
        };
        let (w, h) = home_size(small);
        assert!((w - (900. / 0.9 - 140.)).abs() < 1e-3 && (h - (600. / 0.9 - 200.)).abs() < 1e-3);
        let (_, h) = home_size(C);
        assert!((HOME_TOP + h - (C.h / ZOOM_HOME - 78.)).abs() < 1e-2);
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
        use crate::canvas::paint::quantize_zoom;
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
