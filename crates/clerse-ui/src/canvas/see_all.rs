use clerse_protocol::NodeId;
use clerse_theme::{components as ui, motion, tokens::*};
use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, Window, div, prelude::*, px};
use std::collections::HashMap;

use crate::app::workbench::Workbench;
use crate::canvas::camera::{self, Ease, names_shown};
use crate::canvas::fit::{self, FitZoom, SectionFit};
use crate::canvas::paint::{Camera, intersects};
use crate::canvas::scene::{Rect, Section, SectionId, WinId};
use crate::chat::window::WinEvent;

#[derive(Debug, Clone, Copy)]
pub(crate) struct SeeAll {
    chat: Option<NodeId>,
    before: Option<Before>,
    pub(crate) holds: bool,
    pub(crate) chat_opened: bool,
}

#[derive(Debug, Clone, Copy)]
struct Before {
    zoom: f32,
    middle: (f32, f32),
}

const CLOCK: (u64, Ease) = (motion::CHAT_SWAP.ms, Ease::CubicInOut);

pub(crate) struct Drawn<'a> {
    pub(crate) canvas: Rect,
    pub(crate) camera: Camera,
    pub(crate) frames: &'a HashMap<SectionId, Rect>,
    pub(crate) fades: &'a HashMap<SectionId, f32>,
    pub(crate) stage: f32,
}

impl Workbench {
    pub(crate) fn sees_all(&self) -> bool {
        self.see_all.is_some_and(|s| s.holds)
    }

    pub(crate) fn zoom_before_all(&self) -> Option<f32> {
        Some(self.see_all?.before?.zoom)
    }

    pub(crate) fn leave_see_all(&mut self) {
        if let Some(s) = &mut self.see_all {
            s.holds = false;
        }
    }

    fn numbered_here(&self) -> Option<NodeId> {
        self.scene.numbers.iter().find(|n| n.here).map(|n| n.id)
    }

    fn section_of_chat(&self, chat: NodeId) -> Option<&Section> {
        (self.scene.sections.iter()).find(|s| s.tiled.as_ref().is_some_and(|t| t.chat == chat))
    }

    fn chat_at_home(&self, chat: NodeId) -> Option<Rect> {
        let s = self.section_of_chat(chat)?;
        Some(self.at_home(Some(s.id), s.rect))
    }

    pub(crate) fn all_in_view(&self, c: Rect, window: &Window) -> Option<((f32, f32), f32)> {
        let home = |s: &Section| with_title(self.at_home(Some(s.id), s.rect));
        let homes: Vec<Rect> = self.scene.sections.iter().map(home).collect();
        let names_at = |zoom: f32| {
            let words = self.scene.numbers.iter().filter_map(|n| {
                let home = home(self.section_of_chat(n.id)?);
                let (w, h) = ui::far_words(n, (home.w * zoom, home.h * zoom), window);
                let (x, y) = camera::middle(home);
                let (w, h) = (w / zoom, h / zoom);
                let (x, y) = (x - w / 2., y - h / 2.);
                Some(Rect { x, y, w, h })
            });
            words.collect()
        };
        let map = fit::open_map(c, self.scene.map_ask());
        camera::cam_fit_all(&homes, c, map, names_at)
    }

    pub(crate) fn toggle_see_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.last_canvas.filter(|_| self.pans()) else {
            return;
        };
        self.key_pan.cancel();
        if self.sees_all() {
            return self.leave_all_for_the_last_chat(c, window, cx);
        }
        let chat = self.numbered_here();
        let t = self.target_camera();
        let readable = names_shown(t.zoom) == 0.;
        let now = chat.and_then(|n| self.chat_at_home(n)).map(|home| {
            let seen = camera::middle(t.visible(c));
            Before {
                zoom: t.zoom,
                middle: (seen.0 - home.x, seen.1 - home.y),
            }
        });
        let kept = (self.see_all.filter(|s| s.chat == chat)).and_then(|s| s.before);
        self.see_all = Some(SeeAll {
            chat,
            before: if readable { now } else { kept },
            holds: true,
            chat_opened: false,
        });
        cx.notify();
    }

    fn leave_all_for_the_last_chat(
        &mut self,
        c: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_see_all();
        let last = self
            .see_all
            .and_then(|s| Some((s.before?, self.chat_at_home(s.chat?)?)));
        if let Some((before, home)) = last {
            let at = (home.x + before.middle.0, home.y + before.middle.1);
            let pan = camera::cam_centred_on(at, c, before.zoom);
            return self.glide_camera_by(pan, before.zoom, CLOCK, cx);
        }
        let first = self.scene.numbers.first().map(|n| n.id);
        if let Some(chat) = self.numbered_here().or(first) {
            self.go_to_chat(chat, window, cx);
        }
    }

    pub(crate) fn keep_all_in_view(&mut self, c: Rect, window: &Window, cx: &mut Context<Self>) {
        let Some(s) = self.see_all else { return };
        if !s.holds {
            if names_shown(self.target_camera().zoom) == 0. {
                self.see_all = None;
            }
            return;
        }
        let starts = |f: &SectionFit| matches!(f.zoom, FitZoom::StartsChat);
        if self.section_fit.as_ref().is_some_and(starts) || self.scene.numbers.is_empty() {
            return self.leave_see_all();
        }
        self.section_fit = None;
        let here = self.numbered_here();
        let went_on = here != s.chat && s.chat.is_some_and(|was| self.chat_at_home(was).is_some());
        if s.chat_opened || went_on {
            self.goes_to = self.scene.selected;
            return self.leave_see_all();
        }
        if here != s.chat {
            self.see_all = Some(SeeAll { chat: here, ..s });
        }
        let t = self.target_camera();
        if !self.scene.is_expanded()
            && let Some((pan, zoom)) = self.all_in_view(c, window)
            && !camera::same_camera(((t.pan.x, t.pan.y), t.zoom), (pan, zoom))
        {
            self.camera_leaves_chat();
            self.glide_camera_by(pan, zoom, CLOCK, cx);
        }
    }

    pub(crate) fn far_names(&self, d: &Drawn, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = names_shown(d.camera.zoom);
        if shown == 0. || self.scene.is_expanded() {
            return None;
        }
        let front = self.numbered_here();
        let zoom = d.camera.zoom;
        let names = self.scene.numbers.iter().filter_map(|n| {
            let s = self.section_of_chat(n.id)?;
            let at = with_title(d.frames.get(&s.id).copied().unwrap_or(s.rect));
            if !intersects(at, d.camera.visible(d.canvas)) {
                return None;
            }
            let fade = d.fades.get(&s.id).copied().unwrap_or(1.);
            let stage = if front == Some(n.id) { 1. } else { d.stage };
            let face = ui::far_chat(n, SECTION_TAB * zoom, SECTION_RADIUS * zoom);
            let face = if shown < 0.5 {
                face
            } else {
                self.far_name_pressed(face, n.id, cx)
            };
            Some(
                div()
                    .absolute()
                    .left(px(d.camera.pan.x + at.x * zoom - d.canvas.x))
                    .top(px(d.camera.pan.y + at.y * zoom - d.canvas.y))
                    .w(px(at.w * zoom))
                    .h(px(at.h * zoom))
                    .opacity(shown * fade * stage)
                    .child(face),
            )
        });
        let layer = (div().absolute())
            .left(px(d.canvas.x))
            .top(px(d.canvas.y))
            .w(px(d.canvas.w))
            .h(px(d.canvas.h))
            .overflow_hidden();
        Some(layer.children(names).into_any_element())
    }

    fn far_name_pressed(
        &self,
        face: gpui::Stateful<gpui::Div>,
        chat: NodeId,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        face.cursor_pointer()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |t, _: &gpui::ClickEvent, w, cx| {
                t.came_by_click = true;
                t.go_to_chat(chat, w, cx);
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|t, e: &MouseDownEvent, _, cx| t.middle_pressed(e.position, cx)),
            )
            .on_scroll(cx.listener(Self::on_wheel))
            .on_drop(cx.listener(move |t, files: &gpui::ExternalPaths, w, cx| {
                let paths = files.paths().to_vec();
                t.win_event(WinEvent::DropFiles(chat as WinId, paths), w, cx);
            }))
    }
}

fn with_title(section: Rect) -> Rect {
    Rect {
        y: section.y - SECTION_TAB,
        h: section.h + SECTION_TAB,
        ..section
    }
}
