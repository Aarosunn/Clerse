use std::time::Duration;

use clerse_protocol::NodeId;
use gpui::Context;

use crate::app::workbench::{Source, Workbench};
use crate::canvas::scene::{Rect, WinKind};
use crate::canvas::{camera, placement};
use crate::state::OpenedOn;

const CAMERA_SAVE_MS: u64 = 1000;

impl Workbench {
    pub(crate) fn restore_camera(&mut self, c: Rect) {
        let chosen = self.selected_section();
        let mut section = chosen;
        let sel = self.scene.selected;
        let chats = || (self.scene.windows.iter()).filter(|w| w.kind == WinKind::Thread);
        let mut chat = (self.scene.windows.iter()).find(|w| Some(w.id) == sel);
        let minimap = self.scene.minimap;
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let saved = l.model.layout.as_ref().map(|s| {
            s.camera
                .as_ref()
                .map(|cam| placement::camera_restored(cam, c))
        });
        let fresh = sel == Some(crate::derive::EMPTY_WIN);
        if fresh && l.model.nodes_of != l.model.project {
            return;
        }
        let Some(saved) = l.follow.restore(saved) else {
            return;
        };
        if fresh {
            return;
        }
        let opened_at_chat = l.model.opened_at_chat;
        if let (Some(cam), Some(r)) = (saved, chat.map(|w| w.rect))
            && !opened_at_chat
        {
            let seen = |r: Rect| placement::seen(r, cam, c);
            match l.model.opened_on {
                OpenedOn::Last => section = None,
                OpenedOn::Returned if !placement::hardly_seen(r, cam, c) => section = None,
                OpenedOn::Newest if seen(r) < r.w * r.h * cam.1 * cam.1 / 2. => {
                    let best = chats().max_by(|a, b| seen(a.rect).total_cmp(&seen(b.rect)));
                    if let Some(w) = best.filter(|w| seen(w.rect) > seen(r))
                        && l.model.select_window(w.id as NodeId)
                    {
                        section = None;
                        chat = Some(w);
                        l.dirty = true;
                        self.keep_camera = true;
                    }
                }
                _ => {}
            }
        }
        if let Some((mut pan, zoom)) = camera::opened_camera(saved, section, c) {
            let stays = l.model.opened_on == OpenedOn::Returned;
            if let Some(w) = chat {
                if !stays && placement::hardly_seen(w.rect, (pan, zoom), c) {
                    let own = (self.scene.sections.iter()).find(|s| Some(s.id) == w.section);
                    let around = own.map_or(w.rect, |s| s.rect);
                    pan = camera::in_the_middle(w.rect, around, c, zoom, minimap);
                } else if opened_at_chat {
                    let (dx, dy) = camera::reveal(w.rect, pan, zoom, c, minimap);
                    pan = (pan.0 + dx, pan.1 + dy);
                }
            }
            if let Some(r) = chosen {
                l.follow.found_at_start((pan, zoom), r, c);
            }
            self.camera_auto = false;
            let moved_by_itself = !opened_at_chat && saved.is_some_and(|s| s != (pan, zoom));
            self.camera_by_places = moved_by_itself.then_some((pan, zoom));
            self.glide_eased(
                pan,
                zoom,
                clerse_theme::motion::CAM_FIT.ms,
                camera::Ease::Glide,
            );
        }
    }

    fn selected_window(&self) -> Option<NodeId> {
        let l = self.live_ref()?;
        l.win_of_node.get(&l.model.selected?).map(|&w| w as NodeId)
    }

    pub(crate) fn save_camera_later(&mut self, cx: &mut Context<Self>) {
        let settled = self.live_ref().is_some_and(|l| l.follow.restored());
        if !self.on_canvas()
            || !settled
            || self.scene.is_expanded()
            || self.sees_all()
            || self.glide.is_some()
            || self.drag.is_some()
            || self.mid_drag.is_some()
        {
            return;
        }
        let (pan, zoom) = ((self.camera.pan.x, self.camera.pan.y), self.camera.zoom);
        if (self.left_slide.or(self.side_view)).is_some_and(|s| s.back((pan, zoom)).is_some()) {
            self.cam_pending = None;
            return;
        }
        let Some(saved) = self.live_ref().and_then(|l| l.model.saved_layout()) else {
            return;
        };
        let selected = self.selected_window();
        let moved = self.camera_by_places != Some((pan, zoom))
            && placement::camera_moved(saved.camera.as_ref(), pan, zoom);
        if !moved && (selected.is_none() || selected == saved.selected) {
            self.cam_pending = None;
            return;
        }
        let at = (pan.0, pan.1, zoom);
        if self.cam_pending == Some(at) {
            return;
        }
        self.cam_pending = Some(at);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(CAMERA_SAVE_MS))
                .await;
            this.update(cx, |t, cx| t.save_camera_now(at, cx)).ok();
        })
        .detach();
    }

    pub(crate) fn save_camera_at_end(&mut self, cx: &mut Context<Self>) {
        if let Some(at) = self.cam_pending {
            self.save_camera_now(at, cx);
        }
    }

    fn save_camera_now(&mut self, at: (f32, f32, f32), cx: &mut Context<Self>) {
        if self.cam_pending != Some(at) {
            return;
        }
        self.cam_pending = None;
        if (self.camera.pan.x, self.camera.pan.y, self.camera.zoom) != at || self.glide.is_some() {
            cx.notify();
            return;
        }
        let view = ((at.0, at.1), at.2);
        self.store_view((self.camera_by_places != Some(view)).then_some(view));
    }

    pub(crate) fn store_view_after_send(&mut self) {
        let settled = self.live_ref().is_some_and(|l| l.follow.restored());
        if !settled || self.sees_all() {
            return;
        }
        self.camera_by_places = None;
        let view = self.resting_camera();
        let slid = self.left_slide.or(self.side_view);
        self.store_view(slid.and_then(|s| s.back(view)).or(Some(view)));
    }

    fn store_view(&mut self, moved: Option<((f32, f32), f32)>) {
        let selected = self.selected_window();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(mut layout) = l.model.saved_layout().cloned() else {
            return;
        };
        if let Some((pan, zoom)) = moved {
            layout.camera = Some(placement::camera_out(pan, zoom));
        }
        layout.selected = selected.or(layout.selected);
        let calls = l.model.set_layout(layout, None);
        l.send_all(calls);
    }
}
