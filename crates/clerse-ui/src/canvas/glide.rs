//! Camera: glide, zoom, pan, fit and the minimap jump.

use gpui::{Context, Pixels, Point, Window, point};

use crate::app::chrome;
use crate::app::workbench::{Workbench, glide_ms, stream_on};
use crate::canvas::camera::{self, Ease, Glide, zoom_snap};
use crate::canvas::fit;
use crate::canvas::paint::{Camera, GRID_PHASE, picture_zoom, quantize_zoom, size_f};
use crate::canvas::scene::Rect;
use crate::canvas::select::drawn_rects;

/// How long after the last step of a wheel or a pinch the zoom counts as at rest.
const ZOOM_REST_MS: u64 = 120;

impl Workbench {
    pub(crate) fn now_ms(&self) -> f64 {
        #[cfg(test)]
        if let Some(ms) = self.frozen_ms {
            return ms;
        }
        clerse_theme::motion::since(self.clock).as_secs_f64() * 1e3
    }

    /// The camera the canvas is drawn with ([`Camera::snapped`]): the one to turn a pointer
    /// position or a pointer's move into canvas px with, and a canvas rect into window px.
    pub(crate) fn drawn_camera(&self) -> Camera {
        (self.last_canvas).map_or(self.camera, |c| self.camera.snapped(c))
    }

    /// The section the selected window is in, or that window where the chat stands alone in it
    /// (`section::footprint`, world px): what the camera fits on opening and keeps fitted across a resize (`camera::opened_camera`,
    /// `camera::resized`). None for a window standing free.
    pub(crate) fn selected_section(&self) -> Option<Rect> {
        let sel = self.scene.selected?;
        let id = (self.scene.windows.iter()).find(|w| w.id == sel)?.section?;
        let s = (self.scene.sections.iter()).find(|s| s.id == id)?;
        Some(s.tiled.as_ref().and_then(|t| t.alone).unwrap_or(s.rect))
    }

    /// Where the camera is going (a running glide's end), else where it is.
    pub(crate) fn target_camera(&self) -> Camera {
        self.glide.map_or(self.camera, |g| Camera {
            pan: point(g.to.0.0, g.to.0.1),
            zoom: g.to.1,
        })
    }

    /// Move the camera by itself to (pan, zoom), eased over `ms` (at once with motion off).
    pub(crate) fn glide_to(&mut self, pan: (f32, f32), zoom: f32, ms: u64) {
        self.glide_eased(pan, zoom, ms, Ease::Standard);
    }

    /// [`Self::glide_to`] along the curve `ease`.
    pub(crate) fn glide_eased(&mut self, pan: (f32, f32), zoom: f32, ms: u64, ease: Ease) {
        let shown = ((self.camera.pan.x, self.camera.pan.y), self.camera.zoom);
        let now = self.now_ms();
        let g =
            Glide::retarget(self.glide.as_ref(), shown, (pan, zoom), now, glide_ms(ms)).eased(ease);
        if g.done(now) {
            self.glide = None;
            self.camera = Camera {
                pan: point(pan.0, pan.1),
                zoom,
            };
        } else {
            self.glide = Some(g);
        }
    }

    /// The selected chat's section is to be shown whole (`section_fit`): a tile came or went in
    /// it, or a chat was made, reopened or closed, which keeps a zoom of 0.7 or more. The camera
    /// glides there in canvas `c` (UX page `camFit`). Not in full screen, where the camera stays
    /// where the expand put it.
    pub(crate) fn fit_section(&mut self, c: Rect, cx: &mut Context<Self>) {
        let Some((frame, keep)) = self.section_fit.take() else {
            return;
        };
        if !self.on_canvas() || self.scene.is_expanded() || self.win_hold.is_some() {
            return;
        }
        let around = camera::chat_fit_box(frame);
        let (pan, zoom) = if keep {
            let held = self.glide.map_or(self.camera.zoom, |g| g.to.1);
            camera::cam_fit_keep(around, c, held)
        } else {
            camera::cam_fit(around, c)
        };
        let from = self.camera.zoom;
        let was = crate::popups::cam_of(self.target_camera());
        self.glide_eased(pan, zoom, clerse_theme::motion::CAM_FIT.ms, Ease::Glide);
        self.hold_side_view(was);
        if self.glide.is_none() {
            self.rescale_scrolls(from, zoom, cx);
        }
        self.camera_auto = false;
    }

    /// This frame's step of a running glide; scroll offsets (px) follow the zoom.
    pub(crate) fn step_glide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.glide else { return };
        let now = self.now_ms();
        let (pan, zoom) = g.at(now);
        self.rescale_scrolls(self.camera.zoom, zoom, cx);
        self.camera = Camera {
            pan: point(pan.0, pan.1),
            zoom,
        };
        if g.done(now) {
            self.glide = None;
        } else {
            window.request_animation_frame();
        }
    }

    /// Zoom keeping what is drawn at the screen point `at` there. Scroll offsets are px, so rescale them too.
    pub fn set_zoom(&mut self, zoom: f32, at: Point<f32>, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        self.camera_auto = false;
        self.glide = None;
        let from = self.camera.zoom;
        match self.last_canvas {
            Some(c) => self.camera.zoom_drawn_about(zoom, at, c),
            None => {
                self.camera.zoom_about(zoom, at);
            }
        }
        self.rescale_scrolls(from, self.camera.zoom, cx);
        self.zooming = Some(cx.spawn(async move |this, cx| {
            let rest = std::time::Duration::from_millis(ZOOM_REST_MS);
            cx.background_executor().timer(rest).await;
            this.update(cx, |t, cx| {
                t.zooming = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// [`picture_zoom`] for the frame about to be drawn.
    pub(crate) fn picture_zoom(&self) -> f32 {
        let glide = self.glide.map(|g| (g.from.1, g.to.1));
        picture_zoom(self.drawn_camera().zoom, glide, self.zooming.is_some())
    }

    /// Zoom keys `+` / `-` / `0` (and the bottom bar): zoom about the canvas centre, eased;
    /// repeated presses compound on where the camera is going. `dir` > 0 is in, < 0 out, 0 back to 100%.
    /// In and out go to the next multiple of 10% of the bottom bar's label (87% → 90% or 80%).
    pub(crate) fn zoom_step(&mut self, dir: f32, window: &Window, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        // In full screen the zoom is the size of the text and nothing else.
        if dir == 0. && self.expanded.is_none() {
            self.clear_positions();
        }
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let mut t = self.target_camera();
        // The label is `zoom_percent * zoom` (`chrome::zoom_label`); 100 in the live app.
        let base = self.scene.zoom_percent as f32 / 100.;
        let zoom = if dir == 0. {
            // "Back to 100%" (UX page `zoomTo(1)`), not the 90% a new workspace opens at.
            1.
        } else {
            zoom_snap(t.zoom * base, dir > 0.) / base
        };
        t.zoom_about(zoom, point(c.x + c.w / 2., c.y + c.h / 2.));
        self.camera_auto = false;
        if let Some(e) = &mut self.expanded {
            e.arriving = false;
        }
        let from = self.camera.zoom;
        self.glide_eased(
            (t.pan.x, t.pan.y),
            t.zoom,
            clerse_theme::motion::CAM_ZOOM.ms,
            Ease::Glide,
        );
        if self.glide.is_none() {
            // Landed at once (motion off): scroll offsets follow the zoom now.
            self.rescale_scrolls(from, t.zoom, cx);
        }
        cx.notify();
    }

    /// A click or drag on the minimap: centre the canvas on that point (at once: the user's own).
    pub(crate) fn minimap_to(
        &mut self,
        at: Point<Pixels>,
        proj: chrome::MapProjection,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let pan = proj.pan_to(c, self.camera.zoom, (at.x.into(), at.y.into()));
        self.glide = None;
        self.camera_auto = false;
        self.camera.pan = point(pan.0, pan.1);
        cx.notify();
    }

    /// The user can move the canvas: it is shown, and no chat is pinned over it (full screen).
    pub(crate) fn pans(&self) -> bool {
        self.on_canvas() && self.expanded.is_none()
    }

    /// Pan the canvas as drawn by (`dx`, `dy`) screen px, so it stays under a dragging pointer.
    pub(crate) fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if !self.pans() {
            return;
        }
        self.camera_auto = false;
        self.glide = None;
        self.camera.pan_drawn(dx, dy);
        cx.notify();
    }

    /// A pan key: the canvas eases (`KeyPan`) toward `(dx, dy)` px further on.
    pub(crate) fn pan_key(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if !self.pans() {
            return;
        }
        self.camera_auto = false;
        self.glide = None;
        self.key_pan
            .shift((self.camera.pan.x, self.camera.pan.y), (dx, dy));
        cx.notify();
    }

    /// The pointer at `at` (window px) as the dot stream sees it, in grid space: None when the
    /// effect is off, another view is shown, or the pointer is not on bare canvas (outside the
    /// canvas, on a popout, or over a window: the stream never plays there).
    /// A point where a shift-press may start a pan: inside the canvas, off the popouts.
    pub(crate) fn pan_zone(&self, at: Point<Pixels>, window: &Window) -> bool {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let pop = fit::popouts(c, self.scene.map_ask());
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        c.x <= x && x < c.x + c.w && c.y <= y && y < c.y + c.h && !fit::on_popout(c, pop, x, y)
    }

    pub(crate) fn stream_point(&self, at: Point<Pixels>, window: &Window) -> Option<(f32, f32)> {
        if !stream_on() || !self.on_canvas() {
            return None;
        }
        let inside =
            |r: Rect, x: f32, y: f32| r.x <= x && x < r.x + r.w && r.y <= y && y < r.y + r.h;
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let pop = fit::popouts(c, self.scene.map_ask());
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let (wx, wy) = self.drawn_camera().world(at);
        let bare = inside(c, x, y)
            && !fit::on_popout(c, pop, x, y)
            && !drawn_rects(&self.scene, &self.hidden)
                .iter()
                .any(|(_, r)| inside(*r, wx, wy));
        bare.then_some((wx - GRID_PHASE.0, wy - GRID_PHASE.1))
    }

    /// The pointer moved: the stream follows it on bare canvas and lets go elsewhere. The notify
    /// starts the frames; `canvas_frame` keeps them coming only while a dot is lit.
    pub(crate) fn stream_move(
        &mut self,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match self.stream_point(at, window) {
            Some(p) => {
                self.stream.aim(p, self.now_ms() / 1e3);
                cx.notify();
            }
            None => self.stream.leave(),
        }
    }

    /// A fixture's first frame, or a resize while nobody has moved a fixture's camera: fit the
    /// composition to the canvas. Any other resize goes by `camera::resized`: a camera fitted to
    /// the selected chat's section fits it again (a smaller window zooms out), any other keeps
    /// the world point at the canvas centre. A running glide lands first, at its end.
    pub(crate) fn fit_camera(&mut self, c: Rect, cx: &mut Context<Self>) {
        let fixture = self.live_ref().is_none();
        if self.last_canvas.is_none() && fixture {
            self.camera_auto = true;
        }
        let (pan, zoom) = match self.last_canvas {
            Some(old) if old == c => {
                self.last_canvas = Some(c);
                return;
            }
            // Full screen keeps its zoom and is pinned anew; the view to go back to is refitted.
            Some(old) if self.expanded.is_some() => {
                let section = self.selected_section();
                if let Some(e) = &mut self.expanded {
                    e.camera = camera::resized(e.camera, section, old, c);
                }
                self.last_canvas = Some(c);
                return;
            }
            _ if self.camera_auto && fixture => fit::initial_camera(c),
            Some(old) => {
                let t = self.target_camera();
                camera::resized(
                    ((t.pan.x, t.pan.y), t.zoom),
                    self.selected_section(),
                    old,
                    c,
                )
            }
            None => {
                self.last_canvas = Some(c);
                return;
            }
        };
        self.glide = None;
        self.rescale_scrolls(self.camera.zoom, zoom, cx);
        self.camera = Camera {
            pan: point(pan.0, pan.1),
            zoom,
        };
        self.last_canvas = Some(c);
    }

    /// Window scroll offsets are px of the drawn content: a zoom `from` one level `to` another
    /// scales them by as much as it scales what is drawn (`quantize_zoom`).
    pub(crate) fn rescale_scrolls(&self, from: f32, to: f32, cx: &mut Context<Self>) {
        let ratio = quantize_zoom(to) / quantize_zoom(from);
        if ratio == 1. {
            return;
        }
        for e in self.windows.values() {
            let s = &e.read(cx).scroll;
            s.set_offset(s.offset() * ratio);
            // A held thumb turns the pointer's way into px of the scale it was drawn at.
            if e.read(cx).holds_thumb() {
                e.update(cx, |_, cx| cx.notify());
            }
        }
    }
}
