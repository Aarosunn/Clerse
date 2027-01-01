use gpui::{Context, Pixels, Point, Window, point};

use crate::app::chrome;
use crate::app::workbench::{Workbench, glide_ms};
use crate::canvas::camera::{self, Ease, Glide, zoom_snap};
use crate::canvas::fit::{self, FitZoom};
use crate::canvas::paint::{Camera, GRID_PHASE, picture_zoom, quantize_zoom, size_f};
use crate::canvas::placement;
use crate::canvas::scene::{Rect, WinId};
use crate::canvas::select::drawn_rects;

const ZOOM_REST_MS: u64 = 120;

impl Workbench {
    pub(crate) fn now_ms(&self) -> f64 {
        #[cfg(test)]
        if let Some(ms) = self.frozen_ms {
            return ms;
        }
        clerse_theme::motion::since(self.clock).as_secs_f64() * 1e3
    }

    pub(crate) fn drawn_camera(&self) -> Camera {
        let mut cam = self.camera;
        let ((x, y), _) =
            camera::gone_along(((cam.pan.x, cam.pan.y), cam.zoom), self.motion.view_lag());
        cam.pan = point(x, y);
        (self.last_canvas).map_or(cam, |c| cam.snapped(c))
    }

    pub(crate) fn selected_section(&self) -> Option<Rect> {
        let sel = self.scene.selected?;
        let id = (self.scene.windows.iter()).find(|w| w.id == sel)?.section?;
        let s = (self.scene.sections.iter()).find(|s| s.id == id)?;
        Some(self.at_home(Some(id), s.rect))
    }

    pub(crate) fn target_camera(&self) -> Camera {
        self.glide.map_or(self.camera, |g| Camera {
            pan: point(g.to.0.0, g.to.0.1),
            zoom: g.to.1,
        })
    }

    pub(crate) fn seen_on_canvas(&self) -> Option<Rect> {
        let cam = self.expanded.map_or(self.camera, |e| Camera {
            pan: point(e.camera.0.0, e.camera.0.1),
            zoom: e.camera.1,
        });
        Some(cam.visible(self.last_canvas?))
    }

    pub(crate) fn soon_on_canvas(&self) -> Option<Rect> {
        let (pan, zoom) = self.resting_camera();
        let pan = point(pan.0, pan.1);
        Some(Camera { pan, zoom }.visible(self.last_canvas?))
    }

    fn resting_camera(&self) -> ((f32, f32), f32) {
        let t = self.target_camera();
        (self.expanded).map_or(((t.pan.x, t.pan.y), t.zoom), |e| e.camera)
    }

    pub(crate) fn view_went_along(&self) -> bool {
        self.camera_by_places == Some(self.resting_camera())
    }

    fn camera_is_stored(&self) -> bool {
        let at = self.resting_camera();
        let saved = self.live_ref().and_then(|l| l.model.saved_layout());
        self.view_went_along()
            || saved.is_some_and(|s| !placement::camera_moved(s.camera.as_ref(), at.0, at.1))
    }

    fn camera_moved_by_places(&mut self, was_stored: bool) {
        self.camera_by_places = was_stored.then(|| self.resting_camera());
    }

    pub(crate) fn go_along(&mut self, by: (f32, f32)) {
        for s in [&mut self.left_slide, &mut self.side_view] {
            s.iter_mut().for_each(|s| s.go_along(by));
        }
        let stored = self.camera_is_stored();
        if let Some(e) = &mut self.expanded {
            e.camera = camera::gone_along(e.camera, by);
        } else {
            self.shift_camera(by);
        }
        self.camera_moved_by_places(stored);
    }

    fn shift_camera(&mut self, by: (f32, f32)) {
        let zoom = self.camera.zoom;
        let along = |pan| camera::gone_along((pan, zoom), by).0;
        let (x, y) = along((self.camera.pan.x, self.camera.pan.y));
        self.camera.pan = point(x, y);
        self.key_pan.goal = self.key_pan.goal.map(along);
        self.glide.iter_mut().for_each(|g| g.go_along(by));
    }

    pub(crate) fn camera_leaves_chat(&mut self) {
        let lag = self.motion.let_go_of_view();
        self.shift_camera(lag);
    }

    pub(crate) fn hand_takes_camera(&mut self) {
        self.camera_leaves_chat();
        self.leave_see_all();
        (self.glide, self.camera_auto) = (None, false);
    }

    pub(crate) fn glide_along(&mut self, by: (f32, f32)) {
        let t = self.target_camera();
        let (pan, zoom) = camera::gone_along(((t.pan.x, t.pan.y), t.zoom), by);
        self.glide_eased(pan, zoom, clerse_theme::motion::CAM_FIT.ms, Ease::Glide);
    }

    pub(crate) fn glide_to(&mut self, pan: (f32, f32), zoom: f32, ms: u64) {
        self.glide_eased(pan, zoom, ms, Ease::Standard);
    }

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

    pub(crate) fn fit_section(&mut self, c: Rect, cx: &mut Context<Self>) {
        let Some(fit) = self.section_fit.take() else {
            return;
        };
        if !self.on_canvas() || self.scene.is_expanded() || self.win_hold.is_some() {
            return;
        }
        let glide = (clerse_theme::motion::CAM_FIT.ms, Ease::Glide);
        self.fit_frame(fit.frame, fit.zoom, glide, c, cx);
    }

    pub(crate) fn view_goes_to(&mut self, line: WinId) {
        self.leave_see_all();
        self.goes_to = Some(line);
    }

    fn workspace_still_opens(&self) -> bool {
        self.live_ref().is_some_and(|l| {
            let view_comes = l.model.opened_at_chat && !l.follow.restored();
            l.model.nodes_of != l.model.project || view_comes
        })
    }

    pub(crate) fn fit_chat_gone_to(&mut self, c: Rect, cx: &mut Context<Self>) {
        if self.workspace_still_opens() {
            return;
        }
        let Some(line) = self.goes_to.take() else {
            return;
        };
        let win = self.live_ref().map_or(line, |l| l.win_of_line(line));
        let there = self.scene.selected == Some(win) && !self.scene.is_expanded();
        if let Some(frame) = self.selected_section().filter(|_| there) {
            let glide = (clerse_theme::motion::CHAT_SWAP.ms, Ease::CubicInOut);
            self.fit_frame(frame, FitZoom::KeepsReadable, glide, c, cx);
        }
    }

    pub(crate) fn go_to_selected_if_hardly_seen(&mut self) {
        let sel = self.scene.selected;
        let chosen = (self.scene.windows.iter()).find(|w| Some(w.id) == sel);
        if let (Some(w), Some(c)) = (chosen, self.last_canvas)
            && placement::hardly_seen(self.at_home(w.section, w.rect), self.resting_camera(), c)
        {
            self.goes_to = sel;
        }
    }

    fn fit_frame(
        &mut self,
        frame: Rect,
        zoom: FitZoom,
        (ms, ease): (u64, Ease),
        c: Rect,
        cx: &mut Context<Self>,
    ) {
        let around = camera::chat_fit_box(frame);
        let before = self.zoom_before_all();
        let held = before.unwrap_or(self.glide.map_or(self.camera.zoom, |g| g.to.1));
        let (pan, zoom) = match (zoom, self.live_mut()) {
            (FitZoom::StartsChat, Some(l)) => l.follow.start(frame, c, Some(held)),
            (FitZoom::ShowsAll, _) => camera::cam_fit(around, c),
            _ if before.is_some() => camera::cam_fit_at(around, c, held),
            _ => camera::cam_fit_keep(around, c, held),
        };
        let chosen = (self.scene.windows.iter()).find(|w| Some(w.id) == self.scene.selected);
        let pan = chosen.map_or(pan, |w| {
            let home = self.at_home(w.section, w.rect);
            let aside = self.at_rest(w.section, w.rect).x - home.x;
            let pan = camera::show_chosen(home, around, (pan, zoom), c, self.scene.minimap);
            camera::gone_along((pan, zoom), (aside, 0.)).0
        });
        let from = self.camera.zoom;
        let was = crate::popups::cam_of(self.target_camera());
        self.glide_eased(pan, zoom, ms, ease);
        self.hold_side_view(was);
        if self.glide.is_none() {
            self.rescale_scrolls(from, zoom, cx);
        }
        self.camera_auto = false;
    }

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

    pub fn set_zoom(&mut self, zoom: f32, at: Point<f32>, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        self.hand_takes_camera();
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

    pub(crate) fn picture_zoom(&self) -> f32 {
        let glide = self.glide.map(|g| (g.from.1, g.to.1));
        picture_zoom(self.drawn_camera().zoom, glide, self.zooming.is_some())
    }

    pub(crate) fn zoom_step(&mut self, dir: f32, window: &Window, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        if dir == 0. && self.expanded.is_none() {
            self.cancel_hold();
        }
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        self.camera_leaves_chat();
        self.leave_see_all();
        let mut t = self.target_camera();
        let base = self.scene.zoom_percent as f32 / 100.;
        let zoom = if dir == 0. {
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
            self.rescale_scrolls(from, t.zoom, cx);
        }
        cx.notify();
    }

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
        self.hand_takes_camera();
        self.camera.pan = point(pan.0, pan.1);
        cx.notify();
    }

    pub(crate) fn pans(&self) -> bool {
        self.on_canvas() && self.expanded.is_none()
    }

    pub(crate) fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if !self.pans() {
            return;
        }
        self.hand_takes_camera();
        self.camera.pan_drawn(dx, dy);
        cx.notify();
    }

    pub(crate) fn pan_key(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if !self.pans() {
            return;
        }
        self.hand_takes_camera();
        self.key_pan
            .shift((self.camera.pan.x, self.camera.pan.y), (dx, dy));
        cx.notify();
    }

    pub(crate) fn pan_zone(&self, at: Point<Pixels>, window: &Window) -> bool {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let pop = fit::popouts(c, self.scene.map_ask());
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        c.x <= x && x < c.x + c.w && c.y <= y && y < c.y + c.h && !fit::on_popout(c, pop, x, y)
    }

    pub(crate) fn stream_point(&self, at: Point<Pixels>, window: &Window) -> Option<(f32, f32)> {
        if clerse_theme::motion::disabled() || !self.on_canvas() {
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

    pub(crate) fn fit_camera(&mut self, c: Rect, window: &Window, cx: &mut Context<Self>) {
        let fixture = self.live_ref().is_none();
        if self.last_canvas.is_none() && fixture {
            self.camera_auto = true;
        }
        let stored = self.camera_is_stored();
        let (pan, zoom) = match self.last_canvas {
            Some(old) if old == c => {
                self.last_canvas = Some(c);
                return;
            }
            Some(old) if self.expanded.is_some() => {
                let was = self.expanded.as_ref().map(|e| e.camera);
                let now = was.map(|cam| self.camera_resized(cam, old, c));
                if let (Some(e), Some(now)) = (&mut self.expanded, now) {
                    e.camera = now;
                }
                self.last_canvas = Some(c);
                self.camera_moved_by_places(stored);
                return;
            }
            _ if self.camera_auto && fixture => fit::initial_camera(c),
            Some(_) if self.sees_all() => {
                let t = self.target_camera();
                (self.all_in_view(c, window)).unwrap_or(((t.pan.x, t.pan.y), t.zoom))
            }
            Some(old) => {
                let t = self.target_camera();
                self.camera_resized(((t.pan.x, t.pan.y), t.zoom), old, c)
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
        self.camera_moved_by_places(stored);
    }

    fn camera_resized(
        &mut self,
        cam: ((f32, f32), f32),
        old: Rect,
        new: Rect,
    ) -> ((f32, f32), f32) {
        let section = self.selected_section();
        match self.live_mut() {
            Some(l) => l.follow.resized(cam, section, old, new),
            None => camera::resized(cam, section, old, new),
        }
    }

    pub(crate) fn rescale_scrolls(&self, from: f32, to: f32, cx: &mut Context<Self>) {
        let ratio = quantize_zoom(to) / quantize_zoom(from);
        if ratio == 1. {
            return;
        }
        for e in self.windows.values() {
            let s = &e.read(cx).scroll;
            s.set_offset(s.offset() * ratio);
            if e.read(cx).holds_thumb() {
                e.update(cx, |_, cx| cx.notify());
            }
        }
    }
}
