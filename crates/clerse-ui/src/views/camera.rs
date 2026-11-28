//! Where the live camera goes on its own: bring the selected window into view when the selection
//! changes, keep it there while it grows, and centre a fresh project's "New thread" window.
//! Pure (no gpui): pan is a plain (x, y) in window px, as in `canvas::Camera`.

use clerse_protocol::{NodeId, ProjectId};

use super::fit::{BAR_DEPTH, CRUMB_DEPTH, MAP_H, MAP_W, initial_camera, popout_start, popouts};
use crate::scene::{Rect, WinId};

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
    let p = popouts(c, focus, minimap);
    let mut top = c.y + MARGIN;
    if under(popout_start(c, p.crumb_len), p.crumb_len) {
        top = c.y + CRUMB_DEPTH + MARGIN;
    }
    let mut bottom = c.y + c.h - MARGIN;
    if under(popout_start(c, p.bar_len), p.bar_len) {
        bottom = bottom.min(c.y + c.h - BAR_DEPTH - MARGIN);
    }
    if p.minimap && under(c.w - MAP_W, MAP_W) {
        bottom = bottom.min(c.y + c.h - MAP_H - MARGIN);
    }
    (dx, fit(y0, y1, top, bottom))
}

/// This frame's selected window, as the camera sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub project: Option<ProjectId>,
    /// `Model::selected`: j/k inside one window moves it too.
    pub node: Option<NodeId>,
    pub win: WinId,
    /// The empty project's "New thread" window.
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
}

impl Follow {
    /// The camera (pan, zoom) for this frame, or None to leave it alone.
    /// - A project just opened: the composition fitted to the canvas (`fit::initial_camera`).
    /// - A fresh project: zoom 1, its "New thread" window centred horizontally (once).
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
            (pan, zoom) = initial_camera(c);
            moved = (pan, zoom) != (start, start_zoom);
        }
        if t.fresh && self.centred != t.project {
            self.centred = t.project;
            // Its own placement: a resize keeps it centred instead of fitting again.
            self.fitted = false;
            zoom = 1.;
            pan.0 = c.x + c.w / 2. - (t.rect.x + t.rect.w / 2.);
            moved = true;
        }
        let key = (t.node, t.win, t.requests);
        let in_view = |r: Rect| reveal(r, pan, zoom, c, minimap, focus) == (0., 0.);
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

#[cfg(test)]
mod tests {
    use super::*;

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
        // Without the minimap only the canvas edge counts.
        let (_, dy) = reveal(low, (0., 0.), 1., C, false, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - MARGIN);
        // One reaching under the bottom bar stops above the bar.
        let (_, dy) = reveal(Rect { x: 960., ..low }, (0., 0.), 1., C, false, false);
        assert_eq!(900. + 300. + dy, C.y + C.h - BAR_DEPTH - MARGIN);
        // Above the viewport and under the crumb: down to just below the crumb.
        let (_, dy) = reveal(MAIN, (0., -400.), 1., C, true, false);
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
    fn opening_a_project_fits_it_once() {
        let small = crate::views::fit::canvas_rect(1000., 640.);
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
    fn a_fresh_project_is_centred_at_zoom_1_once() {
        let mut f = Follow::default();
        let t = Target {
            node: None,
            win: 0,
            fresh: true,
            ..target(0, MAIN)
        };
        let (pan, zoom) = f.step(t, (0., 0.), 0.5, C, true, false).unwrap();
        assert_eq!(zoom, 1.);
        assert_eq!(pan.0 + MAIN.x + MAIN.w / 2., C.x + C.w / 2.);
        // Panned by hand afterwards: not centred again.
        assert_eq!(f.step(t, (pan.0 - 300., pan.1), 1., C, true, false), None);
    }
}
