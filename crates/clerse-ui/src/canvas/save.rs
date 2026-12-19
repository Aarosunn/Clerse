//! The workspace's saved canvas (V010-SPEC 1, 3): window moves and Tidy are saved to the
//! daemon (`canvas.set`) as undoable actions; the camera is saved a moment after it comes to
//! rest and put back when the workspace opens. Impls on the workbench.

use std::collections::HashMap;
use std::time::Duration;

use clerse_protocol::CanvasLayout;
use gpui::Context;

use crate::app::workbench::{Source, Workbench};
use crate::canvas::relax::{Dir, Mover};
use crate::canvas::scene::{Rect, WinId};
use crate::canvas::{drag, layout, placement};

/// How long the camera has to rest before it is saved.
const CAMERA_SAVE_MS: u64 = 1000;

impl Workbench {
    /// A window drag ended: its spot becomes a saved placement (`u` puts the layout back).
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
        let saved = l.model.layout.clone().unwrap_or_default();
        // A tiled window keeps its tile size; anything else keeps its derived size (0).
        let (w, h) = placement::find(&saved, id).map_or((0., 0.), |p| (p.w as f32, p.h as f32));
        let rects = HashMap::from([(id, Rect { x, y, w, h })]);
        let nodes = &l.model.nodes;
        let is_root = |w: WinId| {
            nodes
                .iter()
                .any(|n| n.id as WinId == w && n.parent_id.is_none())
        };
        let layout = placement::place(&saved, &self.scene.windows, &rects, is_root);
        let calls = l.model.set_layout(layout, Some("move window"));
        l.send_all(calls);
        l.dirty = true;
    }

    /// A branch this client just made shows (`Model::unplaced_branch`): its spot (derived at its
    /// parent's corner, `canvas::branches`) is saved at once, and whatever was there yields, as
    /// after a drop of it (artifact `makeBwin`: the new branch is the mover). No undo step: the
    /// artifact's new branch is not one either. Once saved it is not placed again.
    pub(crate) fn place_new_branch(&mut self) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(id) = l.model.unplaced_branch.map(|b| b as WinId) else {
            return;
        };
        // Not before the saved canvas loaded and the window is drawn (it stays pending till
        // then), and only once: a saved spot is kept.
        let Some(saved) = &l.model.layout else {
            return;
        };
        let Some(w) = self.scene.windows.iter().find(|w| w.id == id) else {
            return;
        };
        l.model.unplaced_branch = None;
        if placement::find(saved, id).is_some() {
            return;
        }
        let mover = w
            .section
            .filter(|&s| s >= layout::MAIN)
            .map(|section| Mover {
                section,
                dir: Some(Dir::Down),
            });
        let to = vec![(id, (w.rect.x, w.rect.y))];
        let to = drag::with_pushes_in(&l.model, &self.scene.windows, to, mover, &[id]);
        let calls = drag::save_move(&mut l.model, &self.scene.windows, &to, None);
        l.send_all(calls);
    }

    /// After Tidy or a zoom reset: the saved placements become exactly what it set (its tiles,
    /// or none). One undo step; nothing is sent when nothing changed.
    pub(crate) fn save_positions(&mut self, label: &str) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let rects: HashMap<WinId, Rect> =
            l.ui.win_pos
                .iter()
                .map(|(id, &(x, y))| {
                    let (w, h) = l.ui.win_size.get(id).copied().unwrap_or((0., 0.));
                    (*id, Rect { x, y, w, h })
                })
                .collect();
        let saved = l.model.layout.clone().unwrap_or_default();
        let fresh = CanvasLayout {
            sections: vec![],
            camera: saved.camera,
            windows: vec![],
        };
        let nodes = &l.model.nodes;
        let is_root = |w: WinId| {
            nodes
                .iter()
                .any(|n| n.id as WinId == w && n.parent_id.is_none())
        };
        let layout = placement::place(&fresh, &self.scene.windows, &rects, is_root);
        l.ui.win_pos.clear();
        l.ui.win_size.clear();
        l.dirty = true;
        if layout.windows != saved.windows {
            let calls = l.model.set_layout(layout, Some(label));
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
