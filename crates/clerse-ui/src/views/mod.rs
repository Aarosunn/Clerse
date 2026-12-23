//! Views on the canvas: the mouse and key actions on View cards, sent to the
//! daemon (`viewer` builds the calls; answers and `view_updated` redraw). Impls on the
//! workbench.

pub(crate) mod drag;
mod pending;
pub(crate) mod window;

pub(crate) use pending::PendingViews;

use clerse_protocol::{Call, NodeId, ViewId, ViewState};
use gpui::{Context, Window};

use crate::app::workbench::{Source, Workbench};
use crate::canvas::scene::{Rect, WinId};
use crate::chat::queue::Message;
use crate::derive::attach_kind;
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
        let (held, win) = (
            viewer::find_tool(&l.model, node, t),
            l.win_of_node.get(&node).copied(),
        );
        if let Some(v) = held {
            window::reveal(l, v);
        }
        l.dirty = true;
        if let (Some(v), Some(win)) = (held, win) {
            self.show_abroad(v, win, cx);
        }
        cx.notify();
    }

    /// `o` on a reply: each of its tools opens as a View, brought back when its window is
    /// minimised or behind another tab; when every one of them is already there to see, those
    /// Views close instead (undoable). A margin icon (`icon`, counted over the tools that have
    /// one) does the same for its own tool alone.
    pub(crate) fn toggle_message_views(
        &mut self,
        node: NodeId,
        icon: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(n) = l.model.index_of(node).map(|i| l.model.nodes[i].clone()) else {
            return;
        };
        let tools: Vec<usize> = (0..n.content.tools.len())
            .filter(|&t| attach_kind(n.content.tools[t].kind).is_some())
            .enumerate()
            .filter(|&(k, _)| icon.is_none_or(|icon| icon == k))
            .map(|(_, t)| t)
            .filter(|&t| viewer::item_for_tool(&n, t).is_some())
            .collect();
        let held: Vec<Option<ViewId>> = tools
            .iter()
            .map(|&t| viewer::find_tool(&l.model, node, t))
            .collect();
        // One in another chat's section is not here to see: the camera goes to it.
        let win = l.win_of_node.get(&node).copied();
        let away =
            |v: ViewId| win.is_some_and(|w| viewer::abroad(&l.model, &l.sections, v, w).is_some());
        let far = held.iter().flatten().copied().find(|v| away(*v));
        let open = |v: ViewId| {
            l.model
                .views
                .iter()
                .any(|x| x.id == v && x.state == ViewState::Open)
                && window::unseen(l, v).is_none()
                && !away(v)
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
            for v in held.into_iter().flatten() {
                window::reveal(l, v);
            }
        }
        l.dirty = true;
        if let (Some(v), Some(win)) = (far, win) {
            self.show_abroad(v, win, cx);
        }
        cx.notify();
    }

    /// A press on a window: a View becomes the selected View (its tab lighter), and the Views
    /// window it is tiled in takes the colour.
    pub(crate) fn pick_view(&mut self, id: WinId, cx: &mut Context<Self>) {
        let Some(v) = viewer::view_of_win(id) else {
            return;
        };
        let Some(l) = self.live_mut() else {
            return;
        };
        if l.ui.view_sel != Some(v) {
            l.ui.view_sel = Some(v);
            l.dirty = true;
        }
        let tiled = (l.model.views.iter()).any(|x| x.id == v && x.place.is_none());
        if let Some(key) = window::window_of(l, v).filter(|_| tiled) {
            self.select_views(key, cx);
        }
    }

    /// Own step `i` of View window `id`: tick or untick it.
    pub(crate) fn toggle_item(&mut self, id: WinId, i: usize, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
        {
            let calls = viewer::toggle_item(&mut l.model, v, i);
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
        self.kept.changed = true;
        if let Some(l) = self.live_mut() {
            l.model.wrote(view, &text);
        }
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
        // The next app knows a note's text as ours by what is in the kept file: after a crash it would
        // take one that is not there for another window's.
        self.keep_now(cx);
    }

    /// A window made its first note editor: if it is the new empty note, the keyboard goes there.
    pub(crate) fn note_made(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self
            .windows
            .get(&win)
            .filter(|_| self.focus_note == Some(win))
        else {
            return;
        };
        let (note, Some(focus)) = (note.clone(), note.read(cx).note_focus(cx)) else {
            return;
        };
        self.focus_note = None;
        // What was typed since it was asked for is in the text box until now.
        if let Some(c) = self.live_mut().and_then(|l| l.model.coming.take_note()) {
            let words = self.take_words(&c, None, cx);
            if let Some(l) = self.live_mut() {
                l.model.keys_moved(false);
                l.model.coming.leave();
                l.dirty = true;
            }
            if !words.text.is_empty() {
                note.update(cx, |w, cx| w.fill_note(words.text, cx));
                self.note_edited(win, window, cx);
            }
            self.files_back(&c, words.files, cx);
            cx.notify();
        }
        window.focus(&focus);
    }

    /// A note takes no files: those put in the box for `c` are in the one the user came from.
    fn files_back(
        &mut self,
        c: &crate::state::coming::Coming,
        files: Vec<clerse_protocol::AttachmentInput>,
        cx: &mut Context<Self>,
    ) {
        if !files.is_empty() {
            let text = String::new();
            self.return_to_box(self.home_of(c), Message { text, files }, cx);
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
    pub(crate) fn in_note_editor(
        &self,
        p: gpui::Point<gpui::Pixels>,
        window: &gpui::Window,
        cx: &gpui::App,
    ) -> bool {
        let (x, y) = self.drawn_camera().world(p);
        shown_at(&self.scene, &self.hidden, x, y)
            .and_then(|id| self.windows.get(&id))
            .is_some_and(|w| w.read(cx).in_note_editor(p, window, cx))
    }

    /// The text in the editor of note window `win`.
    fn note_text(&self, win: WinId, cx: &Context<Self>) -> Option<String> {
        self.windows.get(&win)?.read(cx).note_text(cx)
    }

    /// A View's x: it closes (kept in the collection; `u` reopens it).
    pub(crate) fn close_view(&mut self, id: WinId, cx: &mut Context<Self>) {
        self.flush_note_saves(cx);
        self.pick_view(id, cx);
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
        {
            let calls = viewer::set_state(&mut l.model, v, ViewState::Closed, "close view");
            l.send_all(calls);
            l.dirty = true;
            cx.notify();
        }
    }

    /// A View made from a menu (a Views window's +, the composer's New note): `make` builds its
    /// calls from the model and the selected chat. It tiles into its chat's Views window; a new
    /// empty note takes the keyboard once the daemon has made it.
    pub(crate) fn add_view(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
        make: impl FnOnce(&Model, Option<NodeId>) -> Result<Vec<Call>, String>,
    ) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        match make(&l.model, l.model.live_selected()) {
            Ok(calls) => {
                if calls.iter().any(|c| matches!(c, Call::ViewCreate { .. })) {
                    let newest = l.model.views.iter().map(|v| v.id).max().unwrap_or(0);
                    self.new_view_at.push(newest);
                }
                // The user writes in a new note at once.
                let is_note =
                    |c: &Call| matches!(c, Call::ViewCreate { item, .. } if empty_note(item));
                for call in calls {
                    let calls = match is_note(&call) {
                        true => l.model.go_to_new(call, String::new()),
                        false => vec![call],
                    };
                    l.send_all(calls);
                }
            }
            Err(e) => l.model.set_error(e),
        }
        l.dirty = true;
        cx.notify();
    }

    /// Before a derive: the Views asked for have arrived. One the daemon had already (a later edit
    /// of its file) comes to sight (artifact `cardShow`); a new empty note made from a menu takes
    /// the keyboard (artifact `vwNewNote`: focus when empty), on the frame it comes in, before its
    /// editor is made (`note_made`).
    pub(crate) fn place_new_view(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        for v in std::mem::take(&mut l.model.views_made) {
            window::reveal(l, v);
        }
        self.new_view_at
            .refused(std::mem::take(&mut l.model.views_refused));
        let mut left = vec![];
        for id in self.new_view_at.arrived(l.model.views.iter().map(|v| v.id)) {
            if !(l.model.views.iter()).any(|v| v.id == id && empty_note(&v.item)) {
                continue;
            }
            // The user went elsewhere since: it takes the words typed for it, not the keys.
            match l.model.coming.take_left_note() {
                Some(c) => left.push((id, c)),
                None => self.focus_note = Some(viewer::view_win(id)),
            }
        }
        for (id, c) in left {
            let words = self.take_words(&c, None, cx);
            if !words.text.is_empty() {
                self.save_notes(vec![(id, words.text)], cx);
            }
            self.files_back(&c, words.files, cx);
        }
    }
}

fn empty_note(item: &clerse_protocol::ViewItem) -> bool {
    item.kind == clerse_protocol::ViewKind::Note && item.text.as_deref().is_none_or(str::is_empty)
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
