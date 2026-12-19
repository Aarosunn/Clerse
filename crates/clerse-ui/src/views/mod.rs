//! Views on the canvas (V010-SPEC 4): the mouse and key actions on View cards, sent to the
//! daemon (`viewer` builds the calls; answers and `view_updated` redraw). Impls on the
//! workbench.

mod pending;

pub(crate) use pending::PendingViews;

use clerse_protocol::{Call, NodeId, ViewId, ViewState, WindowKind, WindowPlacement};
use gpui::{Context, Window};

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench};
use crate::canvas::paint::size_f;
use crate::canvas::scene::{Rect, WinId};
use crate::canvas::{layout, placement};
use crate::state::Model;
use crate::viewer;

impl Workbench {
    /// A click on a tool line: its content opens as a View.
    pub(crate) fn open_tool(&mut self, node: NodeId, t: usize, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let calls = viewer::open_tool(&l.model, node, t);
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// `o` (or a margin icon) on a reply: each of its tools opens as a View; when every one of
    /// them is already open, those Views close instead (undoable).
    pub(crate) fn toggle_message_views(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(n) = l.model.index_of(node).map(|i| l.model.nodes[i].clone()) else {
            return;
        };
        let tools: Vec<usize> = (0..n.content.tools.len())
            .filter(|&t| viewer::item_for_tool(&n, t).is_some())
            .collect();
        let held: Vec<Option<ViewId>> = tools
            .iter()
            .map(|&t| viewer::find_tool(&l.model, node, t))
            .collect();
        let open = |v: ViewId| {
            l.model
                .views
                .iter()
                .any(|x| x.id == v && x.state == ViewState::Open)
        };
        if !held.is_empty() && held.iter().all(|h| h.is_some_and(open)) {
            let mut ids: Vec<ViewId> = held.into_iter().flatten().collect();
            ids.sort_unstable(); // dedup drops neighbours only: [V1, V2, V1] closed V1 twice
            ids.dedup();
            for v in ids {
                let calls = viewer::set_state(&mut l.model, v, ViewState::Closed, "close view");
                l.send_all(calls);
            }
        } else {
            let calls = tools
                .iter()
                .flat_map(|&t| viewer::open_tool(&l.model, node, t));
            let calls: Vec<Call> = calls.collect();
            l.send_all(calls);
        }
        l.dirty = true;
        cx.notify();
    }

    /// A press on a window: a View becomes the selected View (its tab lighter).
    pub(crate) fn pick_view(&mut self, id: WinId) {
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
            && l.ui.view_sel != Some(v)
        {
            l.ui.view_sel = Some(v);
            l.dirty = true;
        }
    }

    /// Own step `i` of View window `id`: tick or untick it.
    pub(crate) fn toggle_item(&mut self, id: WinId, i: usize, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
        {
            let calls = viewer::toggle_item(&l.model, v, i);
            l.send_all(calls);
            cx.notify();
        }
    }

    /// A note's editor changed: its text goes to the daemon after a quiet moment
    /// (`viewer::SAVE_AFTER_MS`), the last edit restarting the wait. Dropping the old timer
    /// cancels it.
    pub(crate) fn note_edited(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = viewer::view_of_win(win) else {
            return;
        };
        let Some(text) = self.note_text(win, cx) else {
            return;
        };
        let now = self.now_ms() as u64;
        self.note_saves.edit(view, text, now);
        self.arm_note_timer(viewer::SAVE_AFTER_MS, window, cx);
    }

    fn arm_note_timer(&mut self, wait_ms: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.note_timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(wait_ms))
                .await;
            this.update_in(cx, |t, w, cx| t.save_due_notes(w, cx)).ok();
        }));
    }

    /// A note editor lost focus: its unsaved text goes now.
    pub(crate) fn note_blurred(&mut self, win: WinId, cx: &mut Context<Self>) {
        if let Some(view) = viewer::view_of_win(win)
            && let Some(text) = self.note_saves.take(view)
        {
            self.save_notes(vec![(view, text)], cx);
        }
    }

    /// Flush every pending note edit now.
    pub(crate) fn flush_note_saves(&mut self, cx: &mut Context<Self>) {
        self.note_timer = None;
        let all = self.note_saves.take_all();
        self.save_notes(all, cx);
    }

    fn save_due_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now_ms() as u64;
        let due = self.note_saves.take_due(now);
        self.save_notes(due, cx);
        if let Some(wait) = self.note_saves.next_wait_ms(now) {
            self.arm_note_timer(wait.max(1), window, cx);
        } else {
            self.note_timer = None;
        }
    }

    fn save_notes(&mut self, edits: Vec<(ViewId, String)>, cx: &mut Context<Self>) {
        if edits.is_empty() {
            return;
        }
        if let Some(l) = self.live_mut() {
            let calls = viewer::apply_note_edits(&mut l.model, edits);
            if !calls.is_empty() {
                l.send_all(calls);
                cx.notify();
            }
        }
    }

    /// A window made its first note editor: if it is the new empty note, the keyboard goes there.
    pub(crate) fn note_made(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_note != Some(win) {
            return;
        }
        if let Some(focus) = self
            .windows
            .get(&win)
            .and_then(|w| w.read(cx).note_focus(cx))
        {
            self.focus_note = None;
            window.focus(&focus);
        }
    }

    /// A note editor has the keyboard: the canvas keys stay out of its way.
    pub(crate) fn note_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.windows
            .values()
            .any(|w| w.read(cx).note_focused(window, cx))
    }

    /// Whether `p` is on a note editor that shows there (exempt from canvas Shift-pan): the
    /// window drawn on top at `p` must be an unfolded note. The editors' own bounds are from
    /// their last paint, so a folded, hidden or covered note still has them.
    pub(crate) fn in_note_editor(&self, p: gpui::Point<gpui::Pixels>, cx: &gpui::App) -> bool {
        let cam = self.camera;
        let (x, y) = (
            (f32::from(p.x) - cam.pan.x) / cam.zoom,
            (f32::from(p.y) - cam.pan.y) / cam.zoom,
        );
        shown_at(&self.scene, &self.hidden, x, y)
            .and_then(|id| self.windows.get(&id))
            .is_some_and(|w| w.read(cx).in_note_editor(p, cx))
    }

    /// The text in the editor of note window `win`.
    fn note_text(&self, win: WinId, cx: &Context<Self>) -> Option<String> {
        self.windows.get(&win)?.read(cx).note_text(cx)
    }

    /// The selected chat's one progress card, shown or made. The Add drawer no longer has the
    /// row; C25u reaches it from the chat.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn add_progress(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(node) = l.model.live_selected() else {
            l.model.status = "progress: select a chat first".into();
            l.dirty = true;
            return cx.notify();
        };
        let (calls, view) = viewer::open_progress(&l.model, node);
        l.ui.view_sel = view.or(l.ui.view_sel);
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// A View's x: it closes (kept in the collection; `u` reopens it).
    pub(crate) fn close_view(&mut self, id: WinId, cx: &mut Context<Self>) {
        self.flush_note_saves(cx);
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
        {
            let calls = viewer::set_state(&mut l.model, v, ViewState::Closed, "close view");
            l.send_all(calls);
            l.dirty = true;
            cx.notify();
        }
    }

    /// A View from the Add menu (artifact `addView`): `make` builds its calls from the model and
    /// the selected chat. It is not linked, and once the daemon has made it, it is saved at the
    /// screen centre (the nearest clear spot, `placement::centre_spot`).
    pub(crate) fn add_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        make: impl FnOnce(&Model, Option<NodeId>) -> Result<Vec<Call>, String>,
    ) {
        let (w, h) = size_f(window.viewport_size());
        // Spots still waiting for their View (earlier files of one pick) count as taken.
        let taken: Vec<Rect> = self
            .scene
            .windows
            .iter()
            .map(|w| w.rect)
            .chain(self.new_view_at.spots().map(|(x, y)| Rect {
                x,
                y,
                w: layout::VIEW_W,
                h: layout::VIEW_H,
            }))
            .collect();
        let (x, y) = placement::centre_spot(
            (self.camera.pan.x, self.camera.pan.y),
            self.camera.zoom,
            chrome::canvas_rect(w, h),
            (layout::VIEW_W, layout::VIEW_H),
            &taken,
        );
        let Source::Live(l) = &mut self.source else {
            return;
        };
        match make(&l.model, l.model.live_selected()) {
            Ok(calls) => {
                if calls.iter().any(|c| matches!(c, Call::ViewCreate { .. })) {
                    let newest = l.model.views.iter().map(|v| v.id).max().unwrap_or(0);
                    self.new_view_at.push(newest, x, y);
                }
                l.send_all(calls);
            }
            Err(e) => l.model.set_error(e),
        }
        l.dirty = true;
        cx.notify();
    }

    /// Before a derive: a View made by the Add menu has arrived, so save it where it was put.
    pub(crate) fn place_new_view(&mut self) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        self.new_view_at
            .refused(std::mem::take(&mut l.model.views_refused));
        // A new empty note takes the keyboard (artifact `vwNewNote`: focus when empty), on the
        // frame it comes in, before its editor is made (`note_made`), placed yet or not.
        for id in self.new_view_at.fresh(l.model.views.iter().map(|v| v.id)) {
            if l.model.views.iter().any(|v| {
                v.id == id
                    && v.item.kind == clerse_protocol::ViewKind::Note
                    && v.item.text.as_deref().is_none_or(str::is_empty)
            }) {
                self.focus_note = Some(viewer::view_win(id));
            }
        }
        // Not before the saved canvas loaded (`Model::set_layout` would save nothing): the spot
        // waits until it has.
        let Some(mut layout) = l.model.layout.clone() else {
            return;
        };
        let arrived = self.new_view_at.arrived(l.model.views.iter().map(|v| v.id));
        if arrived.is_empty() {
            return;
        }
        for (id, x, y) in arrived {
            layout.windows.push(WindowPlacement {
                kind: WindowKind::View,
                id,
                x: x as f64,
                y: y as f64,
                w: 0.,
                h: 0.,
            });
        }
        let calls = l.model.set_layout(layout, None);
        l.send_all(calls);
    }
}

/// The window on top at canvas point `(x, y)` (`windows` in paint order, last on top), unless it
/// is folded: a folded window draws nothing but its tab.
/// The unfolded window drawn on top at canvas point (`x`, `y`): a hidden window, or one a full
/// screen chat hides, is not drawn (`select::drawn_rects`, back to front).
fn shown_at(
    scene: &crate::canvas::scene::Scene,
    hidden: &std::collections::HashSet<WinId>,
    x: f32,
    y: f32,
) -> Option<WinId> {
    let folded = |id: WinId| scene.windows.iter().any(|w| w.id == id && w.folded);
    let drawn = crate::canvas::select::drawn_rects(scene, hidden);
    topmost_unfolded(drawn.into_iter().map(|(id, r)| (id, r, folded(id))), x, y)
}

fn topmost_unfolded(
    windows: impl DoubleEndedIterator<Item = (WinId, Rect, bool)>,
    x: f32,
    y: f32,
) -> Option<WinId> {
    windows
        .rev()
        .find(|(_, r, _)| r.x <= x && x < r.x + r.w && r.y <= y && y < r.y + r.h)
        .and_then(|(id, _, folded)| (!folded).then_some(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, w: f32) -> Rect {
        Rect {
            x,
            y: 0.,
            w,
            h: 100.,
        }
    }

    #[test]
    fn the_window_on_top_owns_the_point_and_a_folded_one_owns_nothing() {
        let wins = [
            (1, rect(0., 100.), false),
            (2, rect(50., 100.), false),
            (3, rect(200., 100.), true),
        ];
        assert_eq!(topmost_unfolded(wins.into_iter(), 10., 10.), Some(1));
        assert_eq!(
            topmost_unfolded(wins.into_iter(), 60., 10.),
            Some(2),
            "a window over another covers its note"
        );
        assert_eq!(topmost_unfolded(wins.into_iter(), 210., 10.), None);
        assert_eq!(topmost_unfolded(wins.into_iter(), 400., 10.), None);
    }

    /// R-C3: a hidden window, or every View while a chat is full screen, is not drawn, so it
    /// owns no point (it used to block Shift-select in a note under it, or count as a note over
    /// the full screen chat).
    #[test]
    fn a_window_that_is_not_drawn_owns_no_point() {
        use crate::canvas::scene::{Expanded, WinKind};
        let mut scene = crate::fixtures::load("canvas-1").unwrap();
        let none = std::collections::HashSet::new();
        let center = |r: Rect| (r.x + r.w / 2., r.y + r.h / 2.);
        let view = (scene.windows.iter())
            .filter(|w| w.kind != WinKind::Thread)
            .find(|w| {
                let (x, y) = center(w.rect);
                shown_at(&scene, &none, x, y) == Some(w.id)
            })
            .expect("a View on top at its centre")
            .clone();
        let (x, y) = center(view.rect);
        let hidden = std::collections::HashSet::from([view.id]);
        assert_ne!(shown_at(&scene, &hidden, x, y), Some(view.id), "hidden");
        let thread = (scene.windows.iter())
            .find(|w| w.kind == WinKind::Thread)
            .unwrap()
            .id;
        scene.expanded = Some(Expanded {
            win: thread,
            rect: Rect {
                x: -10_000.,
                y: -10_000.,
                w: 1.,
                h: 1.,
            },
        });
        assert_ne!(
            shown_at(&scene, &none, x, y),
            Some(view.id),
            "a chat is full screen"
        );
    }
}
