//! Full screen (C12; artifact `#win-max`, index.html 2309-2322, CSS 413-420; V010-SPEC "Full
//! screen (was Expand)"): a chat's arrows control fills the canvas with it at 80% zoom, and the
//! arrows again put it back exactly.
//!
//! Expanding remembers the camera ([`Expand::camera`]) and draws the chat at its full-screen rect
//! ([`full_screen`]: the canvas between the top crumb and the bottom bar, 8 px sides, in canvas
//! px at zoom 0.8, round the chat's centre) while the camera glides there (320 ms, ease-out
//! cubic). Its own rect (`Win::rect`, from the layout) never changes, so layout, C10's push, C9's
//! carry and the section frame keep using it and nothing else moves (artifact `lay()`). Putting
//! it back is dropping the full-screen rect and gliding to the remembered camera. Nothing is sent
//! to the daemon either way: no `canvas.set`, no undo step, and the camera is not saved while a
//! chat is expanded.
//!
//! While expanded (artifact `box.before` guards): Views, View links and the minimap are hidden
//! (`Scene::is_expanded`, `select::drawn_rects`); its fold control is gone and folding it is
//! refused with the artifact's line; its head does not move it, a double-click on a handle does
//! not reset it, Tidy does nothing; a resize drag ends full screen, the dragged size becoming its
//! own (saved like any resize). The left popups close on expand and do not open; selecting
//! another window (or the window going away) puts it back first. Zoom reset ends it where the
//! camera goes home. The artifact's bottom-bar rule (`.maxed-view .pzoom`) is never switched on
//! there (no `maxed-view` class is set), so the bar stays.
//!
//! Not ported: the artifact opens a left popup over the window's left side while expanded
//! (`posSide` / `posPanel` `inside`); here the left popups stay shut (owner plan). The window's
//! own glide between the two rects (`.cwin.anim`): Rust windows do not glide; the camera does.

use gpui::Context;

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench};
use crate::canvas::camera::Ease;
use crate::canvas::fit::{BAR_DEPTH, CRUMB_DEPTH};
use crate::canvas::paint::size_f;
use crate::canvas::scene::{Expanded, Rect, WinId};

/// The camera's zoom in full screen.
pub const ZOOM: f32 = 0.8;
/// Screen px between the full-screen window and the canvas's left and right edges ...
pub const SIDE: f32 = 8.;
/// ... its top and the canvas top (below the crumb, artifact `TOP = 58`) ...
pub const TOP: f32 = CRUMB_DEPTH + SIDE;
/// ... and its bottom and the canvas bottom (above the bottom bar, artifact `BAR = 62`).
pub const BAR: f32 = BAR_DEPTH + SIDE;
/// How long the camera glides there and back (artifact `camGo`).
pub const GLIDE_MS: u64 = 320;

/// The status line on expand, on putting back, and on a refused fold (artifact `say`).
pub const SAY_EXPANDED: &str =
    "full screen at 80%: nothing else moves and Views hide until the arrows put it back";
pub const SAY_BACK: &str = "back to its own size, and the view back where it was";
pub const SAY_NO_FOLD: &str = "an expanded window does not fold: put it back first";

/// Full screen in force.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expand {
    /// The chat window.
    pub win: WinId,
    /// Where it is drawn (canvas px).
    pub rect: Rect,
    /// The camera (pan, zoom) to go back to: where it was, or was going, on expand.
    pub camera: ((f32, f32), f32),
}

/// The rect a chat at `own` (canvas px) fills in full screen on the canvas `c` (window px), and
/// the camera pan that shows it there at [`ZOOM`]: the canvas less [`SIDE`] on the left and
/// right, [`TOP`] and [`BAR`] above and below, divided by the zoom, centred on the chat's centre.
pub fn full_screen(own: Rect, c: Rect) -> (Rect, (f32, f32)) {
    let (w, h) = ((c.w - 2. * SIDE) / ZOOM, (c.h - TOP - BAR) / ZOOM);
    let (cx, cy) = (own.x + own.w / 2., own.y + own.h / 2.);
    let rect = Rect {
        x: cx - w / 2.,
        y: cy - h / 2.,
        w,
        h,
    };
    let pan = (c.x + SIDE - rect.x * ZOOM, c.y + TOP - rect.y * ZOOM);
    (rect, pan)
}

impl Workbench {
    /// The chat window in full screen, if any.
    pub(crate) fn expanded_win(&self) -> Option<WinId> {
        self.expanded.map(|e| e.win)
    }

    /// `--fixture canvas-expanded`: the selected chat goes full screen on the first canvas frame
    /// (once the canvas has its size and the fixture its fitted camera).
    pub fn show_expanded(&mut self) {
        self.expand_on_open = true;
    }

    /// The first canvas frame of `--fixture canvas-expanded`, on canvas `c`.
    pub(crate) fn expand_opened(&mut self, c: Rect, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.expand_on_open)
            && let Some(id) = self.scene.selected
        {
            self.expand(id, c, cx);
        }
    }

    /// The arrows of chat `id` (a click): full screen, or back from it.
    pub(crate) fn toggle_expand(
        &mut self,
        id: WinId,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.on_canvas() {
            return;
        }
        if self.expanded_win() == Some(id) {
            self.put_back(cx);
            return;
        }
        let (w, h) = size_f(window.viewport_size());
        let btw_open = self.btw.panel.is_some();
        self.expand(id, chrome::canvas_rect(w, h), cx);
        // The btw panel shut with its box focused: the canvas takes the keys back (`close_btw`).
        if btw_open && self.btw.panel.is_none() {
            window.focus(&self.focus);
        }
    }

    /// Chat `id` goes full screen on canvas `c`. Its arrows act without selecting it (the
    /// control keeps its press), so an unselected chat is selected first; one that cannot be
    /// (a live window with no message yet) stays as it is.
    pub(crate) fn expand(&mut self, id: WinId, c: Rect, cx: &mut Context<Self>) {
        if self.scene.selected != Some(id) {
            self.click_window(id, None, cx);
            self.refresh(cx);
        }
        let own = (self.scene.windows.iter())
            .find(|w| w.id == id && w.chat && !w.folded)
            .map(|w| w.rect);
        let Some(own) = own.filter(|_| self.scene.selected == Some(id)) else {
            return;
        };
        self.win_drag = None;
        self.cancel_hold();
        let mut to = self.target_camera();
        // An open subagent directory moved the camera to show itself: undo that first (artifact
        // `agQuiet(true)`), so putting back returns to the view from before it opened.
        to.pan.y -= self.take_agents_pan();
        let (rect, pan) = full_screen(own, c);
        self.expanded = Some(Expand {
            win: id,
            rect,
            camera: ((to.pan.x, to.pan.y), to.zoom),
        });
        self.shut_left_popups();
        self.say(SAY_EXPANDED);
        self.glide_camera(pan, ZOOM, cx);
        self.sync(cx);
    }

    /// Full screen ends: the window is drawn at its own rect again and the camera glides back to
    /// where it was on expand.
    pub(crate) fn put_back(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.expanded.take() else {
            return;
        };
        self.say(SAY_BACK);
        self.glide_camera(e.camera.0, e.camera.1, cx);
        self.sync(cx);
    }

    /// Full screen ends with the camera left where it is (a resize drag kept the size, zoom
    /// reset sends the camera home): what it was, if anything.
    pub(crate) fn end_expand(&mut self) -> Option<Expand> {
        let e = self.expanded.take()?;
        self.scene.expanded = None;
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        Some(e)
    }

    /// Every sync: put the full-screen chat back when the selection left it or it is gone (a
    /// closed chat, another project), then copy what is in force onto the scene.
    pub(crate) fn settle_expanded(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = self.expanded {
            let here = self
                .scene
                .windows
                .iter()
                .any(|w| w.id == e.win && !w.folded);
            if !here || self.scene.selected != Some(e.win) {
                self.expanded = None;
                if here {
                    self.say(SAY_BACK);
                }
                self.glide_camera(e.camera.0, e.camera.1, cx);
            }
        }
        self.scene.expanded = self.expanded.map(|e| Expanded {
            win: e.win,
            rect: e.rect,
        });
    }

    /// A camera move of full screen's: no fit or follow after it; scroll offsets follow the zoom
    /// at once when the glide landed at once (motion off).
    fn glide_camera(&mut self, pan: (f32, f32), zoom: f32, cx: &mut Context<Self>) {
        self.camera_auto = false;
        let ratio = zoom / self.camera.zoom;
        self.glide_eased(pan, zoom, GLIDE_MS, Ease::Cubic);
        if self.glide.is_none() {
            self.rescale_scrolls(ratio, cx);
        }
        cx.notify();
    }

    /// The status line (live mode; fixtures have none).
    fn say(&mut self, text: &str) {
        if let Source::Live(l) = &mut self.source {
            l.model.status = text.into();
            l.dirty = true;
        }
    }

    /// Fold (`p`, the `-`) of window `win`: refused while it is in full screen, with the
    /// artifact's line. True when refused.
    pub(crate) fn fold_refused(&mut self, win: Option<WinId>) -> bool {
        let refused = win.is_some() && win == self.expanded_win();
        if refused {
            self.say(SAY_NO_FOLD);
        }
        refused
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::drag::{carried, with_pushes};
    use crate::canvas::fit::MapAsk;
    use crate::canvas::relax::Mover;
    use crate::canvas::scene::{Scene, Win};
    use crate::canvas::select::drawn_rects;
    use std::collections::HashSet;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn full_screen_fills_the_canvas_between_crumb_and_bar_at_80_round_the_chats_centre() {
        // The 1600 x 1000 output: canvas x 72, y 18, 1510 x 964.
        let c = chrome::canvas_rect(1600., 1000.);
        let own = r(100., 200., 600., 400.);
        let (rect, pan) = full_screen(own, c);
        assert_eq!(
            (rect.w, rect.h),
            ((c.w - 16.) / 0.8, (c.h - 58. - 62.) / 0.8)
        );
        // Centre kept.
        assert!((rect.x + rect.w / 2. - 400.).abs() < 1e-3);
        assert!((rect.y + rect.h / 2. - 400.).abs() < 1e-3);
        // On screen at zoom 0.8: 8 px from the canvas sides, 58 below its top, 62 above its bottom.
        let screen = |x: f32, y: f32| (pan.0 + x * ZOOM, pan.1 + y * ZOOM);
        let (l, t) = screen(rect.x, rect.y);
        let (rr, b) = screen(rect.x + rect.w, rect.y + rect.h);
        assert!((l - (c.x + 8.)).abs() < 1e-3 && (rr - (c.x + c.w - 8.)).abs() < 1e-3);
        assert!((t - (c.y + 58.)).abs() < 1e-3 && (b - (c.y + c.h - 62.)).abs() < 1e-3);
    }

    /// canvas-push (chats 1 and 3) with chat 1 in full screen.
    fn expanded_push() -> (Scene, Scene) {
        let plain = crate::fixtures::load("canvas-push").unwrap();
        let mut exp = plain.clone();
        let own = exp.windows.iter().find(|w| w.id == 1).unwrap().rect;
        let (rect, _) = full_screen(own, chrome::canvas_rect(1600., 1000.));
        exp.expanded = Some(Expanded { win: 1, rect });
        (plain, exp)
    }

    #[test]
    fn layout_push_and_carry_use_the_expanded_chats_own_rect() {
        let (plain, exp) = expanded_push();
        // The scene's windows keep the chat's own rect; only the drawn list has the big one.
        assert_eq!(exp.windows, plain.windows);
        let drawn = drawn_rects(&exp, &HashSet::new());
        assert_eq!(
            drawn.last().map(|d| d.0),
            Some(1),
            "drawn last, over everything"
        );
        assert_eq!(drawn.last().map(|d| d.1), exp.expanded.map(|e| e.rect));
        // Chat 3 dropped onto chat 1's own spot pushes chat 1's section as without full screen.
        let at = |s: &Scene, id: WinId| s.windows.iter().find(|w| w.id == id).unwrap().clone();
        let (one, three) = (at(&plain, 1), at(&plain, 3));
        let to = vec![(3, (one.rect.x, one.rect.y))];
        let m = Some(Mover {
            section: three.section.unwrap(),
            dir: None,
        });
        // canvas-push has no branches.
        let push = |w: &[Win]| with_pushes(w, to.clone(), m, &[], |_| false, |_| false);
        let pushed = push(&plain.windows);
        assert!(
            pushed.iter().any(|(id, _)| *id == 1),
            "chat 1 is pushed: {pushed:?}"
        );
        assert_eq!(push(&exp.windows), pushed);
        // A carry takes the same windows.
        assert_eq!(
            carried(&exp.windows, 1, true, |_| None),
            carried(&plain.windows, 1, true, |_| None)
        );
    }

    #[test]
    fn views_and_the_minimap_are_not_drawn_while_a_chat_is_expanded() {
        let plain = crate::fixtures::load("canvas-1").unwrap();
        let views: Vec<WinId> = (plain.windows.iter())
            .filter(|w| w.kind != crate::canvas::scene::WinKind::Thread)
            .map(|w| w.id)
            .collect();
        assert!(!views.is_empty() && plain.map_ask() == MapAsk::Open);
        let mut exp = plain.clone();
        let own = exp.windows.iter().find(|w| w.id == 1).unwrap().rect;
        exp.expanded = Some(Expanded {
            win: 1,
            rect: full_screen(own, chrome::canvas_rect(1600., 1000.)).0,
        });
        let drawn = drawn_rects(&exp, &HashSet::new());
        assert!(drawn.iter().all(|(id, _)| !views.contains(id)), "{drawn:?}");
        assert!(
            exp.map_ask() == MapAsk::Hidden && exp.minimap,
            "hidden, not switched off"
        );
        // Back: every window is drawn where it was.
        exp.expanded = None;
        assert_eq!(
            drawn_rects(&exp, &HashSet::new()),
            drawn_rects(&plain, &HashSet::new())
        );
    }

    /// C13: placement and nudge use the expanded chat's own rect. canvas-branches (chat 1,
    /// branches 5 and 7 at its corner, 9 off 5) with chat 1 in full screen: the windows are
    /// where they are without it, and dropping 7 on 5 nudges 5 the same way.
    #[test]
    fn a_nudge_in_full_screen_uses_the_chats_own_rect() {
        let plain = crate::fixtures::load("canvas-branches").unwrap();
        let mut exp = plain.clone();
        let rect = |id: WinId| plain.windows.iter().find(|w| w.id == id).unwrap().rect;
        let (full, _) = full_screen(rect(1), chrome::canvas_rect(1600., 1000.));
        exp.expanded = Some(Expanded { win: 1, rect: full });
        let five = rect(5);
        let to = vec![(7, (five.x, five.y))];
        let m = Some(Mover {
            section: plain.windows[0].section.unwrap(),
            dir: Some(crate::canvas::relax::Dir::Up),
        });
        let push =
            |s: &Scene| with_pushes(&s.windows, to.clone(), m, &[7], |id| id != 1, |_| false);
        let nudged = push(&plain);
        let moved = nudged.iter().find(|(id, _)| *id == 5).map(|&(_, at)| at);
        assert!(moved.is_some_and(|at| at != (five.x, five.y)), "{nudged:?}");
        assert_eq!(push(&exp), nudged);
    }
}
