//! Windows that stand free of every section and just follow the pointer (a parked chat's branch,
//! a pinned file), and a card's `-`. Impls on the workbench.

use gpui::{Context, Pixels, Point};

use crate::app::workbench::Workbench;
use crate::canvas::scene::WinId;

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

    /// Drag the grabbed window (a pinned file, a branch of a parked chat) to the pointer: the override is its rect's top-left plus the
    /// pointer's move in canvas px (screen px / zoom).
    pub(crate) fn drag_window(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((id, from)) = self.win_drag else {
            return;
        };
        self.win_drag = Some((id, to));
        let d = (to - from) / self.drawn_camera().zoom;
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

    /// A zoom reset drops what the pointer holds and puts pinned files back in their column. Saved
    /// places stay.
    pub(crate) fn clear_positions(&mut self) {
        self.win_drag = None;
        self.cancel_hold();
        if let Some(l) = self.live_mut()
            && !l.ui.win_pos.is_empty()
        {
            l.ui.win_pos.clear();
            l.dirty = true;
        }
    }
}
