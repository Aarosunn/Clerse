//! The workspace's saved canvas: a free window's drop is saved to the daemon
//! (`canvas.set`) as an undoable action (a card's: `views::drag`) (sections: `canvas::drag`); the camera is saved a moment
//! after it comes to rest and put back when the workspace opens. Impls on the workbench.

use std::time::Duration;

use gpui::Context;

use crate::app::workbench::{Source, Workbench};
use crate::canvas::scene::Rect;
use crate::canvas::{camera, placement};

/// How long the camera has to rest before it is saved.
const CAMERA_SAVE_MS: u64 = 1000;

impl Workbench {
    /// A window drag ended: a card lands (`Workbench::drop_card`); any other window's spot (a
    /// branch of a parked chat) becomes a saved placement (`u` puts the layout back).
    pub(crate) fn commit_drag(&mut self) {
        let Some((id, _)) = self.win_drag else {
            return;
        };
        if crate::viewer::view_of_win(id).is_some() {
            return self.drop_card(id);
        }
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
        let Some(saved) = &l.model.layout else {
            return;
        };
        // It keeps the size it was given; one never resized keeps its derived size (0).
        let (w, h) = placement::find(saved, id).map_or((0., 0.), |p| (p.w as f32, p.h as f32));
        let layout = placement::place_free(saved, id, Some(Rect { x, y, w, h }));
        if layout != *saved {
            let calls = l.model.set_layout(layout, Some("move window"));
            l.send_all(calls);
        }
    }

    /// Opening a workspace: once its layout has loaded, glide to the camera it saved (`c`: the
    /// canvas area), raised to a readable zoom (`placement::camera_restored`), unless the selected
    /// chat's section would not fit the window at that zoom: then, and when nothing was saved,
    /// to the section fitted (`camera::opened_camera`, the page's `camFit`).
    pub(crate) fn restore_camera(&mut self, c: Rect) {
        let section = self.selected_section();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let saved = l.model.layout.as_ref().map(|s| {
            s.camera
                .as_ref()
                .map(|cam| placement::camera_restored(cam, c))
        });
        let Some(saved) = l.follow.restore(saved) else {
            return;
        };
        if let Some((pan, zoom)) = camera::opened_camera(saved, section, c) {
            self.camera_auto = false;
            self.glide_eased(
                pan,
                zoom,
                clerse_theme::motion::CAM_FIT.ms,
                camera::Ease::Glide,
            );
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
        // So did a left popup that slid the view.
        if self.agents_pans.holding((pan.0, pan.1, zoom))
            || (self.left_slide).is_some_and(|s| s.back((pan, zoom)).is_some())
        {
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
