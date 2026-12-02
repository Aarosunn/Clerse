//! Views on the canvas (V010-SPEC 4): the mouse and key actions on View windows, sent to the
//! daemon (`viewer` builds the calls; answers and `view_updated` redraw). A child module of the
//! workbench.

use clerse_protocol::{NodeId, ViewId, ViewState, WindowKind, WindowPlacement};
use gpui::{Context, Pixels, Point};

use super::{Source, Workbench};
use crate::scene::{Rect, WinId};
use crate::state::View;
use crate::viewer;

impl Workbench {
    /// A click on a tool line: its content opens as a tab in a View.
    pub(super) fn open_tool(&mut self, node: NodeId, t: usize, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let (calls, show) = viewer::open_tool(&l.model, node, t);
        if let Some((v, i)) = show {
            l.ui.view_tab.insert(v, i);
        }
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// `o` (or a margin icon) on a reply: its tools open as tabs; when every one of them is
    /// already in an open View, those Views close instead (undoable).
    pub(super) fn toggle_message_views(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(n) = l.model.index_of(node).map(|i| l.model.nodes[i].clone()) else {
            return;
        };
        let tools: Vec<usize> = (0..n.content.tools.len())
            .filter(|&t| viewer::tab_for_tool(&n, t).is_some())
            .collect();
        let held: Vec<Option<(ViewId, usize)>> = tools
            .iter()
            .map(|&t| viewer::find_tool(&l.model, node, t))
            .collect();
        let open = |v: ViewId| {
            l.model
                .views
                .iter()
                .any(|x| x.id == v && x.state == ViewState::Open)
        };
        if !held.is_empty() && held.iter().all(|h| h.is_some_and(|(v, _)| open(v))) {
            let mut ids: Vec<ViewId> = held.into_iter().flatten().map(|(v, _)| v).collect();
            ids.sort_unstable(); // dedup drops neighbours only: [V1, V2, V1] closed V1 twice
            ids.dedup();
            for v in ids {
                let calls = viewer::set_state(&mut l.model, v, ViewState::Closed, "close view");
                l.send_all(calls);
            }
        } else if let Some(&t) = tools.first() {
            // One at a time: the first creates the View, the rest join it once it exists.
            // ponytail: only the first missing tool opens per press; press again for the next.
            let t = tools
                .iter()
                .zip(&held)
                .find(|(_, h)| h.is_none())
                .map_or(t, |(t, _)| *t);
            let (calls, show) = viewer::open_tool(&l.model, node, t);
            if let Some((v, i)) = show {
                l.ui.view_tab.insert(v, i);
            }
            l.send_all(calls);
        }
        l.dirty = true;
        cx.notify();
    }

    /// A press on a window: a View becomes the selected View (its tab lighter).
    pub(super) fn pick_view(&mut self, id: WinId) {
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
            && l.ui.view_sel != Some(v)
        {
            l.ui.view_sel = Some(v);
            l.dirty = true;
        }
    }

    /// Own item `i` of View window `id`'s progress tab: tick or untick it.
    pub(super) fn toggle_item(&mut self, id: WinId, i: usize, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
        {
            let calls = viewer::toggle_item(&l.model, v, i);
            l.send_all(calls);
            cx.notify();
        }
    }

    /// The Add drawer's Progress row: the selected chat's one progress tab, shown or made.
    pub(super) fn add_progress(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(node) = l.model.live_selected() else {
            l.model.status = "progress: select a chat first".into();
            l.dirty = true;
            return cx.notify();
        };
        let (calls, show) = viewer::open_progress(&l.model, node);
        if let Some((v, i)) = show {
            l.ui.view_tab.insert(v, i);
            l.ui.view_sel = Some(v);
        }
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// Show a View's tab (its chip in the strip).
    pub(super) fn show_tab(&mut self, tab: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && let Some((v, i)) = viewer::tab_of(tab)
        {
            l.ui.view_tab.insert(v, i);
            l.dirty = true;
            cx.notify();
        }
    }

    /// A View's x: it closes (kept in the collection; `u` reopens it).
    pub(super) fn close_view(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
        {
            let calls = viewer::set_state(&mut l.model, v, ViewState::Closed, "close view");
            l.send_all(calls);
            l.dirty = true;
            cx.notify();
        }
    }

    /// A tab chip released at screen point `to`: over another View it moves there; over its own
    /// View nothing; anywhere else it tears off into a View of its own, placed near the drop
    /// point once the daemon has made it. A View's only tab drags the View instead (window.rs).
    pub(super) fn drop_tab(&mut self, tab: WinId, to: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((from, i)) = viewer::tab_of(tab) else {
            return;
        };
        let cam = self.camera;
        let (x, y) = (
            (f32::from(to.x) - cam.pan.x) / cam.zoom,
            (f32::from(to.y) - cam.pan.y) / cam.zoom,
        );
        let under = self.scene.windows.iter().rev().find(|w| {
            let r = w.rect;
            r.x <= x && x < r.x + r.w && r.y <= y && y < r.y + r.h
        });
        let target = under.and_then(|w| viewer::view_of_win(w.id));
        let Some(l) = self.live_mut() else {
            return;
        };
        let calls = match target {
            Some(t) if t == from => return,
            Some(t) => {
                let n = l
                    .model
                    .views
                    .iter()
                    .find(|v| v.id == t)
                    .map(|v| v.tabs.len());
                if let Some(n) = n {
                    l.ui.view_tab.insert(t, n);
                }
                viewer::move_tab(&mut l.model, from, i, t)
            }
            None => {
                let calls = viewer::tear_off(&l.model, from, i);
                if !calls.is_empty() {
                    let newest = l.model.views.iter().map(|v| v.id).max().unwrap_or(0);
                    self.torn_off = Some((newest, x - 20., y - 8.));
                }
                calls
            }
        };
        let Some(l) = self.live_mut() else {
            return;
        };
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// A View's chain: unlink, or link to the closest chat or branch.
    pub(super) fn toggle_link(&mut self, id: WinId, cx: &mut Context<Self>) {
        let to = self.link_target(id);
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
        {
            let calls = viewer::toggle_link(&l.model, v, to.map(|w| w as NodeId));
            l.send_all(calls);
            l.dirty = true;
            cx.notify();
        }
    }

    /// The chat or branch an unlinked View's chain would link to: in read mode the thread being
    /// read (the View sits in its column; the canvas scene is stale there), else the closest
    /// thread window on the canvas.
    fn link_target(&self, id: WinId) -> Option<WinId> {
        if self.view() == View::Reader {
            let l = self.live_ref()?;
            return l
                .model
                .selected
                .and_then(|n| l.win_of_node.get(&n).copied());
        }
        let r = self.scene.windows.iter().find(|w| w.id == id)?.rect;
        viewer::closest(r, &self.scene.windows)
    }

    pub(super) fn link_hover(&mut self, id: WinId, on: bool, cx: &mut Context<Self>) {
        let next = on.then_some(id);
        if self.link_hover != next {
            self.link_hover = next;
            if let Some(l) = self.live_mut() {
                l.dirty = true;
            }
            cx.notify();
        }
    }

    /// After a derive: while the pointer is on an unlinked View's chain, a dashed line from the
    /// chat a click would link it to.
    pub(super) fn add_link_preview(&mut self) {
        let Some(id) = self.link_hover else {
            return;
        };
        if self.scene.windows.iter().any(|w| w.id == id && w.linked) {
            return;
        }
        let Some(to) = self.link_target(id) else {
            return;
        };
        let Some(l) = self.live_ref() else {
            return;
        };
        let Some(from_item) = l
            .node_of_item
            .keys()
            .filter(|k| k.0 == to)
            .map(|k| k.1)
            .max()
        else {
            return;
        };
        self.scene.links.push(crate::scene::Link {
            kind: crate::scene::LinkKind::Preview,
            from_win: to,
            from_item,
            from_attachment: None,
            to_win: id,
        });
    }

    /// Before a derive: a View made by a tear-off has arrived, so save it where it was dropped.
    pub(super) fn place_torn_off(&mut self) {
        let Some((newest, x, y)) = self.torn_off else {
            return;
        };
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(id) = l.model.views.iter().map(|v| v.id).find(|&v| v > newest) else {
            return;
        };
        self.torn_off = None;
        let mut layout = l.model.layout.clone().unwrap_or_default();
        layout.windows.push(WindowPlacement {
            kind: WindowKind::View,
            id,
            x: x as f64,
            y: y as f64,
            w: 0.,
            h: 0.,
        });
        let calls = l.model.set_layout(layout, None);
        l.send_all(calls);
    }

    /// Tile (V010 §4): the selected chat's open Views go to a dwindle grid beside it, newest in
    /// the big slot. A layout action like Tidy: their spots and sizes are saved (one undo step),
    /// and moving one afterwards floats it again (an ordinary drag).
    // ponytail: no drag-to-swap or double-click maximise inside the grid; add when asked.
    pub(super) fn tile(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.scene.selected else {
            return;
        };
        let Some(c) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == chat)
            .map(|w| w.rect)
        else {
            return;
        };
        let Some(l) = self.live_ref() else {
            return;
        };
        let root = viewer::root(&l.model, chat as NodeId);
        let mut ids: Vec<WinId> = self
            .scene
            .windows
            .iter()
            .filter(|w| !w.folded)
            .filter_map(|w| viewer::view_of_win(w.id).map(|v| (w.id, v)))
            .filter(|(_, v)| {
                l.model
                    .views
                    .iter()
                    .find(|x| x.id == *v)
                    .and_then(|x| x.node_id)
                    .is_some_and(|n| viewer::root(&l.model, n) == root)
            })
            .map(|(w, _)| w)
            .collect();
        if ids.is_empty() {
            if let Some(l) = self.live_mut() {
                l.model.status = "tile: no open Views to arrange".into();
                l.dirty = true;
            }
            return cx.notify();
        }
        ids.sort_by_key(|w| std::cmp::Reverse(*w)); // newest View first: the big slot
        let area = Rect {
            x: c.x + c.w + TILE_GAP,
            y: c.y,
            w: TILE_W,
            h: (c.h - 40.).max(260.),
        };
        let rects: std::collections::HashMap<WinId, Rect> = ids
            .iter()
            .copied()
            .zip(crate::layout::dwindle(area, ids.len(), 16.))
            .collect();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        for id in &ids {
            l.ui.win_pos.remove(id);
            l.ui.win_size.remove(id);
        }
        let saved = l.model.layout.clone().unwrap_or_default();
        let layout = crate::placement::place(&saved, &self.scene.windows, &rects, |_| false);
        let calls = l.model.set_layout(layout, Some("tile Views"));
        // Replaces an earlier "no open Views" (F verify4 36).
        let n = ids.len();
        l.model.status = format!("tiled {n} View{}", if n == 1 { "" } else { "s" });
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }
}

/// Gap between the chat and the Tile grid, and the grid's width (canvas px).
const TILE_GAP: f32 = 32.;
const TILE_W: f32 = 760.;
