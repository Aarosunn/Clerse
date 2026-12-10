//! Where the live camera goes on its own: bring the selected window into view when the selection
//! changes, keep it there while it grows, and centre a fresh project's "New chat" window.
//! Pure (no gpui): pan is a plain (x, y) in window px, as in `canvas::Camera`.

use clerse_protocol::{NodeId, ProjectId};

use super::fit::{BAR_DEPTH, CRUMB_DEPTH, MapAsk, initial_camera, popout_start, popouts};
use crate::canvas::scene::{Rect, WinId};

/// Gap kept between a revealed window and the canvas edge or a popout.
const MARGIN: f32 = 16.;

/// Pan step (dx, dy) that brings world rect `r` fully into the canvas's clear part: inside the
/// canvas `c`, below the crumb popout and above the bottom bar and the minimap where they overlap
/// it horizontally (at their fitted sizes, `fit::popouts`; `minimap` = asked for). (0, 0) when it
/// already is. A rect too big for that shows its top-left.
pub fn reveal(
    r: Rect,
    pan: (f32, f32),
    zoom: f32,
    c: Rect,
    minimap: bool,
    focus: bool,
) -> (f32, f32) {
    // Move [a, b] into [lo, hi]; the low end wins when it cannot fit.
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
    let p = popouts(c, focus, map);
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

/// Pan step that shows windows `a` and `b` together (a new branch and the window it forks from,
/// a new View and the selected window) when their union fits the canvas's clear part; else the
/// step for `alone` (one of them). Placement is not changed, only the camera.
#[allow(clippy::too_many_arguments)]
pub fn reveal_pair(
    a: Rect,
    b: Rect,
    alone: Rect,
    pan: (f32, f32),
    zoom: f32,
    c: Rect,
    minimap: bool,
    focus: bool,
) -> (f32, f32) {
    let (dx, dy) = reveal(
        crate::canvas::select::union(a, b),
        pan,
        zoom,
        c,
        minimap,
        focus,
    );
    let moved = (pan.0 + dx, pan.1 + dy);
    let shown = |r| reveal(r, moved, zoom, c, minimap, focus) == (0., 0.);
    if shown(a) && shown(b) {
        (dx, dy)
    } else {
        reveal(alone, pan, zoom, c, minimap, focus)
    }
}

/// The box the camera fits round a chat's section (artifact `fitChat`, and `C.tidy`): 16 px at
/// the sides and below, 40 px above for its frame's title.
pub fn chat_fit_box(section: Rect) -> Rect {
    Rect {
        x: section.x - 16.,
        y: section.y - 40.,
        w: section.w + 32.,
        h: section.h + 56.,
    }
}

/// How long the camera glides to a [`cam_fit`] (artifact `camFit`: 320 ms).
pub const CAM_FIT_MS: u64 = 320;

/// Camera (pan, zoom) that shows world rect `r` whole in canvas `c` (artifact `camFit`): centred
/// between the crumb notch (50 px) and the bottom bar (74 px), at least 32 px clear at the sides
/// and 24 at the ends, never zoomed in past 100 % nor out past 40 % (a fit stops there; only the
/// user zooms further out).
pub fn cam_fit(r: Rect, c: Rect) -> ((f32, f32), f32) {
    const TOP: f32 = 50.;
    const BOTTOM: f32 = 74.;
    const FIT_MIN: f32 = 0.4;
    let h = c.h - BOTTOM - TOP;
    let zoom = 1_f32
        .min((c.w - 64.) / r.w)
        .min((h - 48.) / r.h)
        .max(FIT_MIN);
    let pan = (
        c.x + c.w / 2. - (r.x + r.w / 2.) * zoom,
        c.y + TOP + h / 2. - (r.y + r.h / 2.) * zoom,
    );
    (pan, zoom)
}

/// The standard view: a little zoomed out, so some canvas shows round the home chat (preview v22).
pub const ZOOM_HOME: f32 = 0.9;
/// Home chat top: world px below the canvas top (its bottom then ends 78 above the canvas
/// bottom: the bar plus a gap).
const HOME_TOP: f32 = 122.;

/// A new chat's size in world px for the canvas `c` ([`crate::canvas::layout::default_chat_size`] at
/// `ZOOM_HOME`).
pub fn home_size(c: Rect) -> (f32, f32) {
    crate::canvas::layout::default_chat_size(c.w, c.h, ZOOM_HOME)
}

/// Pan that puts the home chat `win` (world rect) centred, `HOME_TOP` world px below the
/// canvas top, at `ZOOM_HOME`.
pub fn home_pan(win: Rect, c: Rect) -> (f32, f32) {
    (
        c.x + c.w / 2. - (win.x + win.w / 2.) * ZOOM_HOME,
        c.y + (HOME_TOP - win.y) * ZOOM_HOME,
    )
}

/// This frame's selected window, as the camera sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub project: Option<ProjectId>,
    /// `Model::selected`: j/k inside one window moves it too.
    pub node: Option<NodeId>,
    pub win: WinId,
    /// The empty project's "New chat" window.
    pub fresh: bool,
    pub rect: Rect,
    pub requests: usize,
}

/// What the camera last followed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Follow {
    key: Option<(Option<NodeId>, WinId, usize)>,
    rect: Option<Rect>,
    centred: Option<ProjectId>,
    /// The project the camera last fitted (`fit::initial_camera`) on opening it.
    opened: Option<Option<ProjectId>>,
    /// The last step fitted a project it just opened (the view keeps fitting it on resize
    /// until the camera moves for another reason).
    pub fitted: bool,
    /// The saved camera of the project opened last was put back (`restore`).
    restored: bool,
}

impl Follow {
    /// The rect it follows now (tests).
    #[cfg(test)]
    pub(crate) fn followed(&self) -> Option<Rect> {
        self.rect
    }

    /// The camera (pan, zoom) for this frame, or None to leave it alone.
    /// - A project just opened: the composition fitted to the canvas (`fit::initial_camera`).
    /// - A fresh project: zoom `ZOOM_HOME`, its "New chat" window placed by `home_pan` (once).
    /// - The selection or the pending requests changed: pan just enough to show the window.
    /// - Only the window's rect changed (it grew, or one above it did): keep showing it, but
    ///   only if it was fully in view at its old rect, so a manual pan away is not undone.
    pub fn step(
        &mut self,
        t: Target,
        pan: (f32, f32),
        zoom: f32,
        c: Rect,
        minimap: bool,
        focus: bool,
    ) -> Option<((f32, f32), f32)> {
        let (start, start_zoom) = (pan, zoom);
        let (mut pan, mut zoom) = (pan, zoom);
        let mut moved = false;
        self.fitted = self.opened != Some(t.project);
        if self.fitted {
            self.opened = Some(t.project);
            self.restored = false;
            (pan, zoom) = initial_camera(c);
            moved = (pan, zoom) != (start, start_zoom);
        }
        if t.fresh && self.centred != t.project {
            self.centred = t.project;
            // Its own placement: a resize keeps it centred instead of fitting again.
            self.fitted = false;
            zoom = ZOOM_HOME;
            pan = home_pan(t.rect, c);
            moved = true;
        }
        let key = (t.node, t.win, t.requests);
        // Half a px of slack: a window revealed to the edge must still count as in view after
        // float rounding at a zoom like 0.9, or the camera stops following it as it grows.
        let in_view = |r: Rect| {
            let (dx, dy) = reveal(r, pan, zoom, c, minimap, focus);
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
            let (dx, dy) = reveal(t.rect, pan, zoom, c, minimap, focus);
            pan = (pan.0 + dx, pan.1 + dy);
            moved |= (dx, dy) != (0., 0.);
        }
        moved.then_some((pan, zoom))
    }
}

impl Follow {
    /// While a window is held (moved or resized by the pointer) the camera stays put: note `t`
    /// as followed without moving, so neither the press's new selection nor the rect the drag
    /// left is chased afterwards (a glide under a held window would slide it off the pointer).
    pub fn track(&mut self, t: Target) {
        self.key = Some((t.node, t.win, t.requests));
        self.rect = Some(t.rect);
    }

    /// The open project's saved camera was put back (or it had none): the camera may be saved.
    pub fn restored(&self) -> bool {
        self.restored
    }

    /// The workspace's saved camera (V010-SPEC 1), once per opening of a project, as soon as its
    /// layout has loaded (`saved`: `None` while `canvas.get` has not answered, `Some(None)` when
    /// nothing was saved). Call after `step`, so it wins over the fit on opening.
    pub fn restore(
        &mut self,
        saved: Option<Option<((f32, f32), f32)>>,
    ) -> Option<((f32, f32), f32)> {
        let s = saved?;
        if self.restored || self.opened.is_none() {
            return None;
        }
        self.restored = true;
        if s.is_some() {
            self.fitted = false;
        }
        s
    }
}

/// The zoom one `+` (`up`) or `-` press away: the next multiple of 10% above or below (0.87 →
/// 0.9 or 0.8; 0.9 → 1.0 or 0.8). Not clamped: `Camera::zoom_about` does that.
pub fn zoom_snap(zoom: f32, up: bool) -> f32 {
    // In tenths. The nudge makes a zoom that already sits on a multiple (0.8 is not exact in
    // f32) step a whole 10% instead of "snapping" to itself.
    let t = zoom * 10.;
    let n = if up {
        (t + 1e-3).floor() + 1.
    } else {
        (t - 1e-3).ceil() - 1.
    };
    n / 10.
}

/// An eased camera move the app makes by itself (follow, fit on open, zoom keys, Tidy). The view
/// draws `at(now)` each frame until `done`; a new target starts a new glide from wherever the
/// camera is drawn now, so a retarget never jumps. User drags and wheels cancel it instead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    pub from: ((f32, f32), f32),
    /// Where the camera is going: what keys and follow act on while it moves.
    pub to: ((f32, f32), f32),
    pub start_ms: f64,
    pub dur_ms: f64,
    pub ease: Ease,
}

/// The curve a glide follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ease {
    /// The theme's one ease-out (`motion::ease`, quintic).
    #[default]
    Standard,
    /// Ease-out cubic, `1 - (1 - t)³`: full screen's camera (artifact `camGo`, index.html 2313).
    Cubic,
}

impl Ease {
    /// Eased progress for time `t` (0..1).
    pub fn at(self, t: f32) -> f32 {
        match self {
            Ease::Standard => clerse_theme::motion::ease(t),
            Ease::Cubic => 1. - (1. - t.clamp(0., 1.)).powi(3),
        }
    }
}

impl Glide {
    /// (pan, zoom) at `now_ms`, eased with `ease`; `to` once the time is up.
    pub fn at(&self, now_ms: f64) -> ((f32, f32), f32) {
        if self.dur_ms <= 0. || now_ms >= self.start_ms + self.dur_ms {
            return self.to;
        }
        let t = self
            .ease
            .at(((now_ms - self.start_ms) / self.dur_ms) as f32);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let ((fx, fy), fz) = self.from;
        let ((tx, ty), tz) = self.to;
        ((lerp(fx, tx), lerp(fy, ty)), lerp(fz, tz))
    }
    pub fn done(&self, now_ms: f64) -> bool {
        now_ms >= self.start_ms + self.dur_ms
    }
    /// A new target: start from where the camera is drawn at `now_ms` (the standard curve; see
    /// [`Glide::eased`]).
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

    /// The same glide along the curve `ease`.
    pub fn eased(self, ease: Ease) -> Glide {
        Glide { ease, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::fit::{MAP_H, MAP_TAB_H};

    /// C14: Tidy's camera (artifact `camFit`): a section that fits shows at 100 %, centred
    /// between the crumb and the bar; a big one zooms out to fit, down to 40 % at most.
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
    fn a_saved_camera_comes_back_once_per_opening_after_the_layout_loads() {
        let mut f = Follow::default();
        let c = C;
        let saved = Some(((10., 20.), 0.5));
        f.step(target(1, MAIN), (0., 0.), 1., c, false, false);
        assert_eq!(f.restore(None), None, "not loaded yet");
        assert_eq!(f.restore(Some(saved)), saved);
        assert!(!f.fitted);
        assert_eq!(f.restore(Some(saved)), None, "once");
        // Another project, then this one again: it comes back again.
        let mut t = target(1, MAIN);
        t.project = Some(2);
        f.step(t, (0., 0.), 1., c, false, false);
        assert_eq!(f.restore(Some(None)), None, "nothing saved: the fit stays");
        f.step(target(1, MAIN), (0., 0.), 1., c, false, false);
        assert_eq!(f.restore(Some(saved)), saved);
    }

    #[test]
    fn zoom_keys_snap_to_the_next_multiple_of_ten_percent() {
        assert_eq!(zoom_snap(0.87, false), 0.8);
        assert_eq!(zoom_snap(0.87, true), 0.9);
        // On a multiple: a whole step, both ways, all along the clamp range.
        let mut z = 0.3_f32;
        for i in 4..=30 {
            z = zoom_snap(z, true);
            assert_eq!(z, i as f32 / 10.);
        }
        for i in (3..30).rev() {
            z = zoom_snap(z, false);
            assert_eq!(z, i as f32 / 10.);
        }
        // The clamp floor (0.25) is not a multiple: up leaves it for 0.3.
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
        // Half time: 1 - (1 - .5)^3 = .875 of the way (the standard quintic is at .96875).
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
        // Ease-out: past the linear midpoint at half time, not there yet.
        assert!(
            x > 50. && x < 100. && y < -25. && z > 1.5 && z < 2.,
            "{x} {y} {z}"
        );
        assert_eq!(g.at(1200.), g.to, "end");
        assert!(g.done(1200.) && !g.done(1199.));
        // Retarget mid-way: the new glide starts exactly where this one is drawn.
        let r = Glide::retarget(Some(&g), ((9., 9.), 9.), ((0., 0.), 1.), 1100., 200.);
        assert_eq!(r.from, g.at(1100.));
        assert_eq!(r.at(1100.), g.at(1100.), "no jump");
        assert_eq!(r.to, ((0., 0.), 1.));
        // No glide running: from the camera as shown; zero duration lands at once.
        let n = Glide::retarget(None, ((5., 5.), 1.), ((7., 7.), 1.), 0., 0.);
        assert_eq!((n.from, n.at(0.)), (((5., 5.), 1.), ((7., 7.), 1.)));
    }

    const C: Rect = Rect {
        x: 72.,
        y: 18.,
        w: 1510.,
        h: 964.,
    };
    const MAIN: Rect = Rect {
        x: 382.,
        y: 124.,
        w: 511.,
        h: 773.,
    };

    #[test]
    fn reveal_moves_only_what_is_out_of_view() {
        assert_eq!(reveal(MAIN, (0., 0.), 1., C, true, false), (0., 0.));
        // A window below the viewport, right of the bottom bar and under the minimap: its
        // bottom lands above the map.
        let low = Rect {
            x: 1100.,
            y: 900.,
            w: 420.,
            h: 300.,
        };
        let (dx, dy) = reveal(low, (0., 0.), 1., C, true, false);
        assert_eq!(dx, 0.);
        assert_eq!(900. + 300. + dy, C.y + C.h - MAP_H - MARGIN);
        // The map folded: its "Map +" tab still takes the corner, so the bottom lands above it.
        let (_, dy) = reveal(low, (0., 0.), 1., C, false, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - MAP_TAB_H - MARGIN);
        // Clear of the tab, only the canvas edge counts.
        let (_, dy) = reveal(Rect { w: 300., ..low }, (0., 0.), 1., C, false, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - MARGIN);
        // One reaching under the bottom bar stops above the bar.
        let (_, dy) = reveal(Rect { x: 960., ..low }, (0., 0.), 1., C, false, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - BAR_DEPTH - MARGIN);
        // Above the viewport and under the crumb: down to just below the crumb.
        let (_, dy) = reveal(MAIN, (0., -400.), 1., C, true, false);
        assert_eq!(124. - 400. + dy, C.y + CRUMB_DEPTH + MARGIN);
    }

    #[test]
    fn a_pair_is_shown_together_when_it_fits_else_one_alone() {
        // A View at the top right of the chat's row, the camera panned so the View is off
        // screen: the union fits, both come into view.
        let view = Rect {
            x: 1300.,
            y: 124.,
            w: 400.,
            h: 300.,
        };
        let pan = (100., 0.);
        assert_ne!(
            reveal(view, pan, 1., C, false, false),
            (0., 0.),
            "off screen at first"
        );
        let (dx, dy) = reveal_pair(MAIN, view, view, pan, 1., C, false, false);
        let shown = |r| reveal(r, (pan.0 + dx, pan.1 + dy), 1., C, false, false) == (0., 0.);
        assert!(shown(MAIN) && shown(view), "{dx} {dy}");
        // A branch below the chat's bottom edge: together they are too tall; the branch alone.
        let branch = Rect {
            x: 382.,
            y: 870.,
            w: 511.,
            h: 400.,
        };
        assert_eq!(
            reveal_pair(MAIN, branch, branch, (0., 0.), 1., C, false, false),
            reveal(branch, (0., 0.), 1., C, false, false)
        );
        // Zoomed out, they fit again.
        let (dx, dy) = reveal_pair(MAIN, branch, branch, (0., 0.), 0.5, C, false, false);
        let shown = |r| reveal(r, (dx, dy), 0.5, C, false, false) == (0., 0.);
        assert!(shown(MAIN) && shown(branch));
    }

    fn target(node: NodeId, rect: Rect) -> Target {
        Target {
            project: Some(1),
            node: Some(node),
            win: 7,
            fresh: false,
            rect,
            requests: 0,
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
        // Selected: already in view, no move.
        assert_eq!(f.step(target(5, r), (0., 0.), 1., C, true, false), None);
        // It grows past the bottom bar while in view: the camera keeps it shown.
        let taller = Rect { h: 400., ..r };
        let (pan, _) = f
            .step(target(5, taller), (0., 0.), 1., C, true, false)
            .unwrap();
        assert_eq!(reveal(taller, pan, 1., C, true, false), (0., 0.));
        // The user pans away; it grows again: the camera stays where the user put it.
        let away = (pan.0, pan.1 + 900.);
        let taller2 = Rect { h: 420., ..r };
        assert_eq!(f.step(target(5, taller2), away, 1., C, true, false), None);
        // Nothing changed: nothing moves.
        assert_eq!(f.step(target(5, taller2), away, 1., C, true, false), None);
        // A new selection (j/k) brings it back.
        assert!(
            f.step(target(6, taller2), away, 1., C, true, false)
                .is_some()
        );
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
        assert_eq!(f.step(target(5, r), (0., 0.), 1., C, true, false), None);
        // The press selected another window and the drag left it past the bottom bar.
        let low = Rect { y: 900., ..r };
        let mut untracked = f.clone();
        assert!(
            untracked
                .step(target(6, low), (0., 0.), 1., C, true, false)
                .is_some(),
            "followed without the hold"
        );
        f.track(target(6, low));
        assert_eq!(
            f.step(target(6, low), (0., 0.), 1., C, true, false),
            None,
            "released: the camera stays where it was"
        );
    }

    #[test]
    fn opening_a_project_fits_it_once() {
        let small = crate::canvas::fit::canvas_rect(1000., 640.);
        let mut f = Follow::default();
        let (pan, zoom) = f
            .step(target(5, MAIN), (300., 300.), 1., small, true, false)
            .unwrap();
        assert!(f.fitted);
        assert!(zoom < 1.);
        assert_eq!(reveal(MAIN, pan, zoom, small, true, false), (0., 0.));
        // Same project, the user zoomed back to 1: left alone.
        assert_eq!(f.step(target(5, MAIN), pan, 1., small, true, false), None);
        assert!(!f.fitted);
        // Another project: fitted again.
        let other = Target {
            project: Some(2),
            ..target(5, MAIN)
        };
        assert!(f.step(other, (0., 0.), 1., small, true, false).is_some());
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
        let (pan, zoom) = f.step(t, (0., 0.), 0.5, C, true, false).unwrap();
        assert_eq!(zoom, ZOOM_HOME);
        let k = ZOOM_HOME;
        assert!((pan.0 + (MAIN.x + MAIN.w / 2.) * k - (C.x + C.w / 2.)).abs() < 1e-3);
        assert!((pan.1 + MAIN.y * k - (C.y + HOME_TOP * k)).abs() < 1e-3);
        // Panned by hand afterwards: not centred again.
        assert_eq!(f.step(t, (pan.0 - 300., pan.1), 1., C, true, false), None);
    }

    #[test]
    fn home_chat_numbers() {
        // 1510x964 canvas at 90%: 860 wins the width, 871 (= 1071 - 200) the height.
        let (w, h) = home_size(C);
        assert_eq!(w, 860.);
        assert!((h - (964. / 0.9 - 200.)).abs() < 1e-3);
        let small = Rect {
            w: 900.,
            h: 600.,
            ..C
        };
        let (w, h) = home_size(small);
        assert!((w - (900. / 0.9 - 140.)).abs() < 1e-3 && (h - (600. / 0.9 - 200.)).abs() < 1e-3);
        // Bottom of the chat (top 122 + h) is 78 world px above the view bottom.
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
        if let Some((p, _)) = f.step(target(5, r), pan, z, C, true, false) {
            pan = p;
        }
        for i in 1..6 {
            let g = Rect {
                h: r.h + 80. * i as f32,
                ..r
            };
            if let Some((p, _)) = f.step(target(5, g), pan, z, C, true, false) {
                pan = p;
            }
            assert!(reveal(g, pan, z, C, true, false).1.abs() < 0.5, "step {i}");
        }
    }
}
