//! The workspace's saved canvas (V010-SPEC 1, 3): a free window's drop is saved to the daemon
//! (`canvas.set`) as an undoable action (sections: `canvas::drag`); the camera is saved a moment
//! after it comes to rest and put back when the workspace opens. Impls on the workbench.

use std::time::Duration;

use gpui::Context;

use crate::app::workbench::{Source, Workbench};
use crate::canvas::placement;
use crate::canvas::scene::Rect;

/// How long the camera has to rest before it is saved.
const CAMERA_SAVE_MS: u64 = 1000;

impl Workbench {
    /// A window drag ended: its spot becomes a saved placement (`u` puts the layout back). A View
    /// dropped with its centre on its own chat's section goes back into it instead.
    pub(crate) fn commit_drag(&mut self) {
        let Some((id, _)) = self.win_drag else {
            return;
        };
        // A pinned file is not in the layout (it is not kept across launches): its drag stays.
        if id & crate::derive::pinned_win(0) != 0 {
            return;
        }
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some((x, y)) = l.ui.win_pos.remove(&id) else {
            return; // a click, not a drag
        };
        l.dirty = true;
        let (Some(saved), Some(w)) = (
            &l.model.layout,
            self.scene.windows.iter().find(|w| w.id == id),
        ) else {
            return;
        };
        let home = (l.sections.iter().find(|s| s.views.contains(&id))).map(|s| s.frame());
        let (cx, cy) = (x + w.rect.w / 2., y + w.rect.h / 2.);
        let back =
            home.is_some_and(|f| (f.x..f.x + f.w).contains(&cx) && (f.y..f.y + f.h).contains(&cy));
        // It keeps the size it was given; one never resized keeps its derived size (0).
        let (w, h) = placement::find(saved, id).map_or((0., 0.), |p| (p.w as f32, p.h as f32));
        let layout = placement::place_free(saved, id, (!back).then_some(Rect { x, y, w, h }));
        if layout != *saved {
            let calls = l.model.set_layout(layout, Some("move window"));
            l.send_all(calls);
        }
    }

    /// Opening a workspace: once its layout has loaded, glide to the camera it saved (`c`: the
    /// canvas area), raised to a readable zoom (`placement::camera_restored`).
    pub(crate) fn restore_camera(&mut self, c: Rect) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let saved = l.model.layout.as_ref().map(|s| {
            s.camera
                .as_ref()
                .map(|cam| placement::camera_restored(cam, c))
        });
        if let Some((pan, zoom)) = l.follow.restore(saved) {
            self.camera_auto = false;
            self.glide_to(pan, zoom, clerse_theme::motion::BASE_MS);
        }
    }

    /// Each canvas frame: when the camera rests somewhere the layout does not have, save it
    /// `CAMERA_SAVE_MS` later unless it moved again meanwhile.
    pub(crate) fn save_camera_later(&mut self, cx: &mut Context<Self>) {
        // Only a camera on this workspace's canvas, after its saved one had its chance, and not
        // full screen's (putting it back returns to the camera worth keeping).
        let settled = self.live_ref().is_some_and(|l| l.follow.restored());
        if !self.on_canvas()
            || !settled
            || self.scene.is_expanded()
            || self.glide.is_some()
            || self.drag.is_some()
            || self.mid_drag.is_some()
        {
            return;
        }
        let (pan, zoom) = ((self.camera.pan.x, self.camera.pan.y), self.camera.zoom);
        // An open subagent panel moved the camera for itself: the one worth keeping is before it.
        if self.agents_pans.holding((pan.0, pan.1, zoom)) {
            self.cam_pending = None;
            return;
        }
        let Some(saved) = self.live_ref().and_then(|l| l.model.layout.as_ref()) else {
            return;
        };
        if !placement::camera_moved(saved.camera.as_ref(), pan, zoom) {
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

    fn save_camera_now(&mut self, at: (f32, f32, f32), cx: &mut Context<Self>) {
        if self.cam_pending != Some(at) {
            return; // moved again: a newer timer saves
        }
        self.cam_pending = None;
        if (self.camera.pan.x, self.camera.pan.y, self.camera.zoom) != at || self.glide.is_some() {
            cx.notify();
            return;
        }
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(mut layout) = l.model.layout.clone() else {
            return;
        };
        layout.camera = Some(placement::camera_out((at.0, at.1), at.2));
        let calls = l.model.set_layout(layout, None);
        l.send_all(calls);
    }
}
