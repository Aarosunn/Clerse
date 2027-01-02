//! Full screen: the window keeps its own `Win::rect`, so nothing is sent, and putting it back is
//! dropping the full-screen rect.

use std::borrow::Cow;

use clerse_protocol::NodeId;
use gpui::{Context, point};

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench};
use crate::canvas::camera::Ease;
use crate::canvas::paint::{Camera, size_f};
use crate::canvas::scene::{Expanded, Rect, Scene, WinId};
use crate::derive::EMPTY_WIN;

pub const ZOOM: f32 = 0.8;
pub const SIDE: f32 = 8.;
pub const TOP: f32 = 37.;
pub const BAR: f32 = 62.;

pub const SAY_EXPANDED: &str = "full screen: zoom changes the text size; the arrows put it back";
pub const SAY_BACK: &str = "back to its own size, and the view back where it was";
pub const SAY_NO_FOLD: &str = "an expanded window does not fold: put it back first";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expand {
    pub win: WinId,
    pub rect: Rect,
    pub camera: ((f32, f32), f32),
    pub(crate) arriving: bool,
}

pub fn pinned(c: Rect, camera: Camera) -> Rect {
    let z = camera.zoom;
    Rect {
        x: (c.x + SIDE - camera.pan.x) / z,
        y: (c.y + TOP - camera.pan.y) / z,
        w: (c.w - 2. * SIDE) / z,
        h: (c.h - TOP - BAR) / z,
    }
}

fn opening(own: Rect, c: Rect) -> Camera {
    let mid = (c.x + c.w / 2., c.y + TOP + (c.h - TOP - BAR) / 2.);
    let (x, y) = (own.x + own.w / 2., own.y + own.h / 2.);
    Camera {
        pan: point(mid.0 - x * ZOOM, mid.1 - y * ZOOM),
        zoom: ZOOM,
    }
}

impl Workbench {
    pub(crate) fn expanded_win(&self) -> Option<WinId> {
        self.expanded.map(|e| e.win)
    }

    pub fn show_expanded(&mut self) {
        self.expand_on_open = true;
    }

    pub(crate) fn expand_opened(&mut self, c: Rect, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.expand_on_open)
            && let Some(id) = self.scene.selected
        {
            self.expand(id, c, cx);
        }
    }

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
        if btw_open && self.btw.panel.is_none() {
            window.focus(&self.focus, cx);
        }
    }

    pub(crate) fn expand(&mut self, id: WinId, c: Rect, cx: &mut Context<Self>) {
        if self.scene.selected != Some(id) {
            self.click_window(id, None, cx);
            self.refresh(cx);
        }
        self.unfold_chat(id, cx);
        let own = (self.scene.windows.iter())
            .find(|w| w.id == id && w.is_chat() && !w.folded)
            .map(|w| w.rect);
        let Some(own) = own.filter(|_| self.scene.selected == Some(id)) else {
            return;
        };
        if (self.live_ref()).is_some_and(|l| l.model.coming.typing_note()) {
            self.leave_coming(cx);
        }
        self.carry_home(cx);
        self.cancel_hold();
        let there = opening(own, c);
        let camera = self.view_before_sides();
        self.motion.finish();
        self.expanded = Some(Expand {
            win: id,
            rect: pinned(c, there.snapped(c)),
            camera,
            arriving: true,
        });
        self.shut_left_popups();
        self.hint(SAY_EXPANDED);
        self.glide_camera((there.pan.x, there.pan.y), ZOOM, cx);
        self.sync(cx);
    }

    pub(crate) fn put_back(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.expanded.take() else {
            return;
        };
        self.hint(SAY_BACK);
        if let Some(l) = self.live_mut() {
            let chat = Some(e.win).filter(|win| *win != EMPTY_WIN);
            l.model.scope_status(chat.map(|win| win as NodeId));
        }
        self.close_side_list(cx);
        self.glide_camera(e.camera.0, e.camera.1, cx);
        self.sync(cx);
    }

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

    pub(crate) fn world_scene(&self) -> Cow<'_, Scene> {
        if !self.scene.is_expanded() {
            return Cow::Borrowed(&self.scene);
        }
        Cow::Owned(Scene {
            crumb: vec![],
            sections: vec![],
            windows: vec![],
            links: vec![],
            selected: self.scene.selected,
            zoom_percent: self.scene.zoom_percent,
            inbox: self.scene.inbox,
            numbers: vec![],
            minimap: self.scene.minimap,
            sample_data: self.scene.sample_data,
            focus: self.scene.focus,
            expanded: self.scene.expanded,
            views_lit: self.scene.views_lit,
        })
    }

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
                self.glide_camera(e.camera.0, e.camera.1, cx);
            }
        }
        self.drop_old_line();
        self.scene.expanded = self.expanded.map(|e| Expanded {
            win: e.win,
            rect: e.rect,
        });
    }

    fn drop_old_line(&mut self) {
        let (full, chosen) = (self.expanded.is_some(), self.scene.selected);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let of = l.model.status_scope().map_or(EMPTY_WIN, |n| n as WinId);
        let holds = match l.model.status.as_str() {
            SAY_EXPANDED | SAY_NO_FOLD => full,
            SAY_BACK => chosen == Some(of),
            _ => true,
        };
        if !holds {
            l.model.status.clear();
        }
    }

    pub(crate) fn glide_camera(&mut self, pan: (f32, f32), zoom: f32, cx: &mut Context<Self>) {
        let clock = (clerse_theme::motion::CAM_GO.ms, Ease::Cubic);
        self.glide_camera_by(pan, zoom, clock, cx);
    }

    pub(crate) fn glide_camera_by(
        &mut self,
        pan: (f32, f32),
        zoom: f32,
        (ms, ease): (u64, Ease),
        cx: &mut Context<Self>,
    ) {
        self.camera_auto = false;
        let from = self.camera.zoom;
        self.glide_eased(pan, zoom, ms, ease);
        if self.glide.is_none() {
            self.rescale_scrolls(from, zoom, cx);
        }
        cx.notify();
    }

    fn hint(&mut self, text: &str) {
        let sign = self.live_ref().and_then(|l| l.model.box_sign());
        self.say(if sign.is_some() { "" } else { text });
    }

    fn say(&mut self, text: &str) {
        if let Source::Live(l) = &mut self.source {
            l.model.status = text.into();
            l.dirty = true;
        }
    }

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

    fn full(own: Rect) -> Rect {
        let c = chrome::canvas_rect(1600., 1000.);
        pinned(c, opening(own, c))
    }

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
        exp.expanded = None;
        assert_eq!(
            drawn_rects(&exp, &HashSet::new()),
            drawn_rects(&plain, &HashSet::new())
        );
    }
}
