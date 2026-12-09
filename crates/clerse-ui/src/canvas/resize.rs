//! Resizing a chat or branch by its handles (C6; artifact `.rs-r` / `.rs-b` / `.rs-c`, chat
//! index.html 2292-2295, branch 3010-3014): the right edge changes the width, the bottom edge
//! the height, the corner both, by the pointer's move over the zoom. While the button is held
//! the new size is a session override (`UiState::win_size`); the release saves it once as the
//! window's placement (`canvas.set` w / h). Not undoable: the artifact has no undo for a resize.
//! Impls on the workbench, plus the pure size arithmetic.

use std::collections::HashMap;

use clerse_theme::components::HitZone;
use gpui::{Context, Pixels, Point};

use crate::app::workbench::{Source, Workbench};
use crate::canvas::layout::{CHAT_MIN_H, CHAT_MIN_W};
use crate::canvas::placement;
use crate::canvas::scene::{Rect, Win, WinId, WinKind};

/// A branch's smallest size (artifact `Math.max(320, …)` / `Math.max(240, …)`, index.html 3013).
/// A chat's is `place()`'s 390 x 250 (index.html 2268), the layout's `CHAT_MIN_W` / `CHAT_MIN_H`.
pub const BRANCH_MIN_W: f32 = 320.;
pub const BRANCH_MIN_H: f32 = 240.;

/// A resize in progress: which window, by which handle, the pointer where it was pressed, and
/// the window's size then (canvas px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    pub id: WinId,
    pub zone: HitZone,
    pub from: Point<Pixels>,
    pub start: (f32, f32),
    /// The smallest size this window may take (a chat's or a branch's).
    pub min: (f32, f32),
}

/// The size a window `start` (canvas px) takes when the pointer moved `delta` screen px from
/// the press on handle `zone` at camera `zoom`: the right edge changes only the width, the
/// bottom only the height, the corner both; never below `min`.
pub fn resized(
    start: (f32, f32),
    delta: (f32, f32),
    zoom: f32,
    zone: HitZone,
    min: (f32, f32),
) -> (f32, f32) {
    let (w, h) = (start.0 + delta.0 / zoom, start.1 + delta.1 / zoom);
    match zone {
        HitZone::Right => (w.max(min.0), start.1),
        HitZone::Bottom => (start.0, h.max(min.1)),
        HitZone::Corner => (w.max(min.0), h.max(min.1)),
        HitZone::Head => start,
    }
}

/// Whether window `w` shows resize handles: an open chat or branch window that is a real
/// thread (not the empty project's "New chat", which has no node to save a size for). A
/// folded (parked) window has no edges. The guard point for full screen (C12): an expanded
/// window does not resize (artifact `box.before`), so its check belongs here.
pub fn resizable(w: &Win) -> bool {
    w.kind == WinKind::Thread && !w.folded && w.id != crate::derive::EMPTY_WIN
}

impl Workbench {
    /// A press on a handle of window `id`: the resize starts from its drawn size.
    pub(crate) fn start_resize(&mut self, id: WinId, zone: HitZone, at: Point<Pixels>) {
        let Some(w) = self.scene.windows.iter().find(|w| w.id == id) else {
            return;
        };
        if !resizable(w) || zone == HitZone::Head {
            return;
        }
        let Some(l) = self.live_ref() else {
            return;
        };
        let root = l
            .model
            .nodes
            .iter()
            .any(|n| n.id as WinId == id && n.parent_id.is_none());
        let min = if root {
            (CHAT_MIN_W, CHAT_MIN_H)
        } else {
            (BRANCH_MIN_W, BRANCH_MIN_H)
        };
        self.win_resize = Some(Resize {
            id,
            zone,
            from: at,
            start: (w.rect.w, w.rect.h),
            min,
        });
    }

    /// The held pointer moved to `to`: the window takes its new size now (a session override).
    pub(crate) fn resize_window(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(r) = self.win_resize else {
            return;
        };
        let d = to - r.from;
        let size = resized(
            r.start,
            (f32::from(d.x), f32::from(d.y)),
            self.camera.zoom,
            r.zone,
            r.min,
        );
        if let Some(l) = self.live_mut() {
            l.ui.win_size.insert(r.id, size);
            l.dirty = true;
            cx.notify();
        }
    }

    /// The button came up: a resize that changed the size is saved once as the window's
    /// placement (where it is drawn, at its new size); the override goes. True when one ended.
    pub(crate) fn end_resize(&mut self) -> bool {
        let Some(r) = self.win_resize.take() else {
            return false;
        };
        let Source::Live(l) = &mut self.source else {
            return true;
        };
        let Some((w, h)) = l.ui.win_size.remove(&r.id) else {
            return true; // a press without a move
        };
        l.dirty = true;
        let Some(at) = self.scene.windows.iter().find(|w| w.id == r.id) else {
            return true;
        };
        let rects = HashMap::from([(r.id, Rect { w, h, ..at.rect })]);
        let saved = l.model.layout.clone().unwrap_or_default();
        let nodes = &l.model.nodes;
        let is_root = |w: WinId| {
            nodes
                .iter()
                .any(|n| n.id as WinId == w && n.parent_id.is_none())
        };
        let layout = placement::place(&saved, &self.scene.windows, &rects, is_root);
        if layout.windows != saved.windows {
            let calls = l.model.set_layout(layout, None);
            l.send_all(calls);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: (f32, f32) = (390., 250.);

    #[test]
    fn the_right_edge_changes_only_the_width_by_the_move_over_the_zoom() {
        assert_eq!(
            resized((600., 500.), (40., 90.), 0.8, HitZone::Right, MIN),
            (650., 500.)
        );
    }

    #[test]
    fn the_bottom_edge_changes_only_the_height() {
        assert_eq!(
            resized((600., 500.), (40., -60.), 2., HitZone::Bottom, MIN),
            (600., 470.)
        );
    }

    #[test]
    fn the_corner_changes_both() {
        assert_eq!(
            resized((600., 500.), (100., 50.), 0.5, HitZone::Corner, MIN),
            (800., 600.)
        );
    }

    #[test]
    fn no_handle_shrinks_a_window_below_its_minimum() {
        assert_eq!(
            resized((600., 500.), (-900., -900.), 1., HitZone::Corner, MIN),
            MIN
        );
        let branch = (BRANCH_MIN_W, BRANCH_MIN_H);
        assert_eq!(
            resized((600., 500.), (-900., 0.), 1., HitZone::Right, branch),
            (320., 500.)
        );
        assert_eq!(
            resized((600., 500.), (0., -900.), 1., HitZone::Bottom, branch),
            (600., 240.)
        );
    }

    #[test]
    fn the_head_is_no_resize() {
        assert_eq!(
            resized((600., 500.), (10., 10.), 1., HitZone::Head, MIN),
            (600., 500.)
        );
    }
}
