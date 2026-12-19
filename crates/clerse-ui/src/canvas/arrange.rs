//! Arranging windows: minimise, drag, tidy.

use gpui::{Context, Pixels, Point, Window};

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench, follow_target};
use crate::canvas::paint::size_f;
use crate::canvas::scene::{Rect, WinId};
use crate::canvas::{camera, drag, tidy};

impl Workbench {
    /// A card's `-`: a View leaves the canvas until the Views list brings it back (the daemon's
    /// state, undoable); a pinned file folds to tab + base and back (UI state).
    pub(crate) fn minimise(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            match crate::viewer::view_of_win(id) {
                Some(v) => {
                    let calls = crate::viewer::set_state(
                        &mut l.model,
                        v,
                        clerse_protocol::ViewState::Minimised,
                        "minimise view",
                    );
                    l.send_all(calls);
                }
                None if !l.ui.win_min.remove(&id) => {
                    l.ui.win_min.insert(id);
                }
                None => {}
            }
            l.dirty = true;
            cx.notify();
        }
    }

    /// Drag the grabbed Viewer to the pointer: the override is its rect's top-left plus the
    /// pointer's move in canvas px (screen px / zoom).
    pub(crate) fn drag_window(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((id, from)) = self.win_drag else {
            return;
        };
        self.win_drag = Some((id, to));
        let d = (to - from) / self.camera.zoom;
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.rect)
        else {
            return;
        };
        if let Some(l) = self.live_mut() {
            let at = l.ui.win_pos.entry(id).or_insert((r.x, r.y));
            at.0 += f32::from(d.x);
            at.1 += f32::from(d.y);
            l.dirty = true;
            cx.notify();
        }
    }

    /// Forget every dragged Viewer position (Tidy, zoom reset): the derived layout again.
    pub(crate) fn clear_positions(&mut self) {
        self.win_drag = None;
        self.cancel_hold();
        if let Some(l) = self.live_mut()
            && !(l.ui.win_pos.is_empty() && l.ui.win_size.is_empty())
        {
            l.ui.win_pos.clear();
            l.ui.win_size.clear();
            l.dirty = true;
        }
    }

    /// Tidy (bottom bar; artifact `C.tidy`, `canvas::tidy`): the selected chat's open Views tile
    /// beside it, its branches go back to the corner placement, other chats yield; one
    /// `canvas.set`, one undo step "tidy". Then the camera fits the chat's section, eased
    /// (artifact `camFit`). Nothing while a chat is in full screen (artifact: `box.before`) or
    /// no chat is selected. A fixture has nothing to save: its camera fits the section as it is.
    pub(crate) fn tidy(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.on_canvas() || self.scene.is_expanded() {
            return;
        }
        self.win_drag = None;
        self.cancel_hold();
        let section = match &mut self.source {
            Source::Live(l) => {
                // Nothing to save into before the saved canvas loads (`tidy::save` would send
                // nothing): no window moves and the camera stays.
                if l.model.layout.is_none() {
                    return;
                }
                let Some(chat) = tidy::chat_of_selection(&self.scene) else {
                    return;
                };
                let t = tidy::tidy(
                    &self.scene,
                    chat,
                    |w| drag::owner_in(&l.model, &l.win_of_node, w),
                    |w| drag::has_spot_in(&l.model, w),
                );
                let Some(t) = t else {
                    return;
                };
                for (id, _) in &t.moved {
                    l.ui.win_pos.remove(id);
                    l.ui.win_size.remove(id);
                }
                // Pinned files are not saved: a drag of one is only this session's.
                l.ui.win_pos
                    .retain(|id, _| id & crate::derive::pinned_win(0) == 0);
                let calls = tidy::save(&mut l.model, &self.scene.windows, &t);
                l.send_all(calls);
                l.dirty = true;
                // The selected window's new rect is Tidy's doing, not one to chase: the camera
                // fits the section below (a tile takes its tile size, the rest keep theirs).
                if let Some(sel) = self.scene.selected
                    && let Some(&(_, to)) = t.moved.iter().find(|(id, _)| *id == sel)
                    && let Some(w) = self.scene.windows.iter().find(|w| w.id == sel)
                {
                    let r = if t.tiled.contains(&sel) {
                        to
                    } else {
                        Rect {
                            w: w.rect.w,
                            h: w.rect.h,
                            ..to
                        }
                    };
                    l.follow.track(follow_target(l, sel, w.footprint_at(r)));
                }
                Some(t.section)
            }
            // A mockup's sections are its own, not chat rows: the selected window's.
            _ => {
                let sel = self.scene.selected;
                let s = (self.scene.windows.iter())
                    .find(|w| Some(w.id) == sel)
                    .and_then(|w| w.section);
                s.and_then(|s| tidy::section_box(&self.scene.windows, s, &[]))
            }
        };
        if let Some(b) = section {
            let (w, h) = size_f(window.viewport_size());
            let c = chrome::canvas_rect(w, h);
            let (pan, zoom) = camera::cam_fit(camera::chat_fit_box(b), c);
            let ratio = zoom / self.camera.zoom;
            self.glide_to(pan, zoom, camera::CAM_FIT_MS);
            if self.glide.is_none() {
                self.rescale_scrolls(ratio, cx);
            }
            // Not the composition's fit: a resize keeps this view (recentred), not refits.
            self.camera_auto = false;
        }
        cx.notify();
    }
}
