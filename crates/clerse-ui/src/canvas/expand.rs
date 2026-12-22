//! Full screen (artifact `#win-max`, `fullBox`, `refill`): a chat's arrows control pins it to
//! the screen between the top crumb and the bottom bar, 8 px from the canvas's sides, and the
//! arrows again put it back exactly.
//!
//! Its place is that screen area in canvas px ([`pinned`]), worked out again whenever the camera
//! or the app's size changes ([`Workbench::pin_expanded`]): a zoom only changes the size of what
//! is inside, a pan does nothing (`canvas::glide` refuses it), a resize refits it. It opens at
//! 80% zoom round the chat's centre, so the camera has the shortest way to go; while that glide
//! runs the window waits at its end place. Its own rect (`Win::rect`, from the layout) never
//! changes, so putting it back is dropping the full-screen rect and gliding to the camera from
//! before ([`Expand::camera`]). Nothing is sent to the daemon either way: no `canvas.set`, no undo
//! step, and the camera is not saved while a chat is expanded.
//!
//! Nothing else of the canvas is drawn meanwhile: no section, line, View, other chat or minimap
//! ([`Workbench::world_scene`], `select::drawn_rects`). Its fold control is gone and folding it
//! is refused with the artifact's line; its head does not move its section; nothing fits or
//! follows. The left popups shut on expand; the btw and tool panels open inside the chat, the
//! Views list stays shut. Selecting another window (or the window going away) puts it back first.

use std::borrow::Cow;

use gpui::{Context, point};

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench};
use crate::canvas::camera::Ease;
use crate::canvas::paint::{Camera, size_f};
use crate::canvas::scene::{Expanded, Rect, Scene, WinId};

/// The zoom full screen opens at.
pub const ZOOM: f32 = 0.8;
/// Screen px between the full-screen window and the canvas's left and right edges ...
pub const SIDE: f32 = 8.;
/// ... the top of its tab, just under the crumb's edge, and the canvas top (artifact `fullBox`) ...
pub const TOP: f32 = 37.;
/// ... and its bottom and the canvas bottom, where the bottom bar is.
pub const BAR: f32 = 62.;

/// The status line on expand, on putting back, and on a refused fold (artifact `say`).
pub const SAY_EXPANDED: &str =
    "full screen at 80%: zoom changes the text size; the arrows put it back";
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
    /// The camera is still gliding there: the window waits at its end place. A zoom key ends that:
    /// its glide goes elsewhere.
    pub(crate) arriving: bool,
}

/// Where full screen is on the canvas `c` (window px) under `camera` (the drawn one), in canvas px:
/// the canvas less [`SIDE`] on the left and right, [`TOP`] and [`BAR`] above and below.
pub fn pinned(c: Rect, camera: Camera) -> Rect {
    let z = camera.zoom;
    Rect {
        x: (c.x + SIDE - camera.pan.x) / z,
        y: (c.y + TOP - camera.pan.y) / z,
        w: (c.w - 2. * SIDE) / z,
        h: (c.h - TOP - BAR) / z,
    }
}

/// The camera full screen opens with on canvas `c`: at [`ZOOM`], the centre of the chat at `own`
/// (canvas px) in the middle of the window.
fn opening(own: Rect, c: Rect) -> Camera {
    let mid = (c.x + c.w / 2., c.y + TOP + (c.h - TOP - BAR) / 2.);
    let (x, y) = (own.x + own.w / 2., own.y + own.h / 2.);
    Camera {
        pan: point(mid.0 - x * ZOOM, mid.1 - y * ZOOM),
        zoom: ZOOM,
    }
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
            .find(|w| w.id == id && w.is_chat() && !w.folded)
            .map(|w| w.rect);
        let Some(own) = own.filter(|_| self.scene.selected == Some(id)) else {
            return;
        };
        self.win_drag = None;
        self.carry_home(cx);
        self.cancel_hold();
        let mut to = self.target_camera();
        // An open subagent directory moved the camera to show itself: undo that first (artifact
        // `agQuiet(true)`), so putting back returns to the view from before it opened.
        to.pan.y -= self.take_agents_pan();
        let there = opening(own, c);
        self.expanded = Some(Expand {
            win: id,
            rect: pinned(c, there.snapped(c)),
            camera: ((to.pan.x, to.pan.y), to.zoom),
            arriving: true,
        });
        self.shut_left_popups();
        self.say(SAY_EXPANDED);
        self.glide_camera((there.pan.x, there.pan.y), ZOOM, cx);
        self.sync(cx);
    }

    /// Full screen ends: the window is drawn at its own rect again and the camera glides back to
    /// where it was on expand.
    pub(crate) fn put_back(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.expanded.take() else {
            return;
        };
        self.say(SAY_BACK);
        self.close_side_list(cx);
        self.glide_camera(e.camera.0, e.camera.1, cx);
        self.sync(cx);
    }

    /// Every frame, once the camera is where this frame draws it: the full-screen window keeps its
    /// place on the screen of canvas `c`.
    pub(crate) fn pin_expanded(&mut self, c: Rect, cx: &mut Context<Self>) {
        let (gliding, camera) = (self.glide.is_some(), self.drawn_camera());
        let Some(e) = &mut self.expanded else {
            return;
        };
        e.arriving &= gliding;
        let rect = pinned(c, camera);
        if e.arriving || e.rect == rect {
            return;
        }
        e.rect = rect;
        let win = e.win;
        self.scene.expanded = Some(Expanded { win, rect });
        if let Some(w) = self.windows.get(&win) {
            w.update(cx, |w, cx| {
                w.expanded = Some(rect);
                cx.notify();
            });
        }
    }

    /// What the canvas draws round and between the windows: nothing in full screen.
    pub(crate) fn world_scene(&self) -> Cow<'_, Scene> {
        if !self.scene.is_expanded() {
            return Cow::Borrowed(&self.scene);
        }
        // Empty lists take no memory: this costs nothing per frame.
        Cow::Owned(Scene {
            crumb: vec![],
            sections: vec![],
            windows: vec![],
            links: vec![],
            selected: self.scene.selected,
            zoom_percent: self.scene.zoom_percent,
            inbox: self.scene.inbox,
            minimap: self.scene.minimap,
            sample_data: self.scene.sample_data,
            focus: self.scene.focus,
            expanded: self.scene.expanded,
            views_lit: self.scene.views_lit,
        })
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
                self.close_side_list(cx);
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

    /// A camera move to a place: no fit or follow after it; scroll offsets follow the zoom
    /// at once when the glide landed at once (motion off).
    pub(crate) fn glide_camera(&mut self, pan: (f32, f32), zoom: f32, cx: &mut Context<Self>) {
        self.camera_auto = false;
        let from = self.camera.zoom;
        self.glide_eased(pan, zoom, clerse_theme::motion::CAM_GO.ms, Ease::Cubic);
        if self.glide.is_none() {
            self.rescale_scrolls(from, zoom, cx);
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
    use crate::canvas::fit::MapAsk;
    use crate::canvas::scene::Scene;
    use crate::canvas::select::drawn_rects;
    use std::collections::HashSet;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    /// Where `r` is on the screen under `cam`: (left, top, right, bottom).
    fn on_screen(r: Rect, cam: Camera) -> [f32; 4] {
        let at = |v: f32, pan: f32| pan + v * cam.zoom;
        [
            at(r.x, cam.pan.x),
            at(r.y, cam.pan.y),
            at(r.x + r.w, cam.pan.x),
            at(r.y + r.h, cam.pan.y),
        ]
    }

    #[test]
    fn full_screen_is_the_same_place_on_the_screen_at_any_zoom_and_pan() {
        // The 1600 x 1000 output: canvas x 72, y 18, 1510 x 964. 8 px from its sides, 37 below its
        // top, 62 above its bottom (artifact `fullBox`).
        let c = chrome::canvas_rect(1600., 1000.);
        let want = [c.x + 8., c.y + 37., c.x + c.w - 8., c.y + c.h - 62.];
        for (zoom, pan) in [
            (0.38, (0., 0.)),
            (0.8, (-900., 40.)),
            (1.69, (3000., -700.)),
        ] {
            let cam = Camera {
                pan: point(pan.0, pan.1),
                zoom,
            };
            let got = on_screen(pinned(c, cam), cam);
            let near = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.01);
            assert!(near, "at {zoom}: {got:?}, not {want:?}");
        }
    }

    #[test]
    fn it_opens_at_80_round_the_chats_centre() {
        let c = chrome::canvas_rect(1600., 1000.);
        let cam = opening(r(100., 200., 600., 400.), c);
        let full = pinned(c, cam);
        assert_eq!(cam.zoom, 0.8);
        assert!((full.x + full.w / 2. - 400.).abs() < 1e-2, "{full:?}");
        assert!((full.y + full.h / 2. - 400.).abs() < 1e-2, "{full:?}");
    }

    /// Full screen of a chat at `own` on the 1600 x 1000 output.
    fn full(own: Rect) -> Rect {
        let c = chrome::canvas_rect(1600., 1000.);
        pinned(c, opening(own, c))
    }

    /// canvas-push (chats 1 and 3) with chat 1 in full screen.
    fn expanded_push() -> (Scene, Scene) {
        let plain = crate::fixtures::load("canvas-push").unwrap();
        let mut exp = plain.clone();
        let own = exp.windows.iter().find(|w| w.id == 1).unwrap().rect;
        exp.expanded = Some(Expanded {
            win: 1,
            rect: full(own),
        });
        (plain, exp)
    }

    /// The sections and every window keep their own rects in full screen (a push and a carry
    /// work on those); only the drawn list has the big one, alone.
    #[test]
    fn layout_keeps_the_expanded_chats_own_rect() {
        let (plain, exp) = expanded_push();
        assert_eq!(exp.windows, plain.windows);
        assert_eq!(exp.sections, plain.sections);
        let drawn = drawn_rects(&exp, &HashSet::new());
        let big = exp.expanded.unwrap().rect;
        assert_eq!(drawn, [(1, big)], "and nothing else is drawn");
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
            rect: full(own),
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
}
