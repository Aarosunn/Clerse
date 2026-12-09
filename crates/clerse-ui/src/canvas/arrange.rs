//! Arranging windows: minimise, drag, tidy.

use clerse_protocol::NodeId;
use clerse_theme::motion;
use gpui::{Context, Pixels, Point, Window};

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench};
use crate::canvas::fit;
use crate::canvas::paint::size_f;
use crate::canvas::scene::{WinId, WinKind};

impl Workbench {
    /// A Viewer's `-` / its folded tab: fold it to tab + base, or restore it (live only). A
    /// View's state is the daemon's; a pinned file's is UI state.
    pub(crate) fn minimise(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            match crate::viewer::view_of_win(id) {
                Some(v) => {
                    let calls = crate::viewer::toggle_min(&l.model, v);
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

    /// Tidy (V010 §4): only the selected chat or branch and everything below it go back to the
    /// row layout: the branches under it lose their saved spots (a selected branch too; a chat
    /// stays put). Views stay where they are (Tile arranges them). One undo step; then the
    /// composition is fitted again, eased.
    pub(crate) fn tidy(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Nothing to tidy round a chat in full screen (artifact `C.tidy`, index.html 4570).
        if !self.on_canvas() || self.scene.is_expanded() {
            return;
        }
        self.win_drag = None;
        self.cancel_hold();
        let scope = self.tidy_scope();
        if let Source::Live(l) = &mut self.source {
            for id in &scope {
                l.ui.win_pos.remove(id);
                l.ui.win_size.remove(id);
            }
            // Pinned files are not saved: a drag of one is only this session's.
            l.ui.win_pos
                .retain(|id, _| id & crate::derive::pinned_win(0) == 0);
            let saved = l.model.layout.clone().unwrap_or_default();
            let mut layout = saved.clone();
            layout.windows.retain(|p| {
                p.kind == clerse_protocol::WindowKind::View || !scope.contains(&(p.id as WinId))
            });
            if layout.windows != saved.windows {
                let calls = l.model.set_layout(layout, Some("tidy"));
                l.send_all(calls);
            }
            l.dirty = true;
        }
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let (pan, zoom) = fit::initial_camera(c);
        let ratio = zoom / self.camera.zoom;
        self.glide_to(pan, zoom, motion::SLOW_MS);
        if self.glide.is_none() {
            self.rescale_scrolls(ratio, cx);
        }
        self.camera_auto = true;
        cx.notify();
    }

    /// The thread windows Tidy resets: the selected one when it is a branch, and every branch
    /// that hangs off it, at any depth. Nothing selected: every branch.
    pub(crate) fn tidy_scope(&self) -> Vec<WinId> {
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        let parent = |w: WinId| {
            l.model
                .index_of(w as NodeId)
                .and_then(|i| l.model.nodes[i].parent_id)
                .and_then(|p| l.win_of_node.get(&p).copied())
        };
        let sel = self.scene.selected;
        let mut out = vec![];
        for w in self
            .scene
            .windows
            .iter()
            .filter(|w| w.kind == WinKind::Thread)
        {
            let Some(mut up) = parent(w.id) else {
                continue; // a chat: it stays put
            };
            if sel.is_none() || sel == Some(w.id) {
                out.push(w.id);
                continue;
            }
            loop {
                if Some(up) == sel {
                    out.push(w.id);
                    break;
                }
                match parent(up) {
                    Some(p) => up = p,
                    None => break,
                }
            }
        }
        out
    }
}
