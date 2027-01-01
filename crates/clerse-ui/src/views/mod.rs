mod copy;
pub(crate) mod docked;
pub(crate) mod drag;
mod files;
pub(crate) mod window;

use clerse_protocol::{Call, NodeId, ViewId, ViewState};
use gpui::{Context, Window};

use crate::app::workbench::{BoxAt, Source, Workbench};
use crate::canvas::scene::{Rect, WinId};
use crate::chat::queue::Message;
use crate::state::Model;
use crate::viewer;

impl Workbench {
    pub(crate) fn open_tool(&mut self, node: NodeId, t: usize, cx: &mut Context<Self>) {
        let Some(l) = self.live_ref() else {
            return;
        };
        let calls = viewer::open_tool(&l.model, node, t);
        let (held, win) = (
            viewer::find_tool(&l.model, node, t),
            l.win_of_node.get(&l.model.in_chat(node)).copied(),
        );
        let has_card = held.is_some() || !calls.is_empty();
        if has_card {
            self.leave_full_screen(cx);
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        l.send_all(calls);
        if let Some(v) = held {
            window::reveal(l, v);
        }
        l.dirty = true;
        if let (Some(v), Some(win)) = (held, win) {
            self.show_abroad(v, win, cx);
        }
        cx.notify();
    }

    pub(crate) fn toggle_message_views(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(n) = l.model.message(node).cloned() else {
            return;
        };
        let tools: Vec<usize> = (0..n.content.tools.len())
            .filter(|&t| viewer::item_for_tool(&n, t).is_some())
            .collect();
        let held: Vec<Option<ViewId>> = tools
            .iter()
            .map(|&t| viewer::find_tool(&l.model, node, t))
            .collect();
        let win = l.win_of_node.get(&l.model.in_chat(node)).copied();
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
            ids.sort_unstable();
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

    pub(crate) fn toggle_item(&mut self, id: WinId, i: usize, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && let Some(v) = viewer::view_of_win(id)
        {
            let calls = viewer::toggle_item(&mut l.model, v, i);
            l.send_all(calls);
            cx.notify();
        }
    }

    pub(crate) fn note_edited(&mut self, win: WinId, cx: &mut Context<Self>) {
        let Some(view) = viewer::view_of_win(win) else {
            return;
        };
        let Some(note) = self.windows.get(&win).cloned() else {
            return;
        };
        let Some((base, text)) = note.read(cx).note_edit(cx) else {
            return;
        };
        let now = self.now_ms() as u64;
        self.kept.changed = true;
        let file = note.read(cx).win.live_file.clone();
        if let Some(l) = self.live_mut() {
            let calls = match &file {
                Some(path) => l.model.type_in_file(view, path, &base, &text),
                None => l.model.wrote_over(view, &base, &text),
            };
            l.send_all(calls);
            if file.is_some() && l.model.typed_in_file(view).is_none() {
                return;
            }
        }
        self.follow_notes(cx);
        self.note_saves.edit(view, text, now);
        self.arm_note_timer(viewer::SAVE_AFTER_MS, cx);
    }

    pub(crate) fn follow_notes(&self, cx: &mut Context<Self>) {
        let Some(l) = self.live_ref() else {
            return;
        };
        for (&win, w) in &self.windows {
            let Some(card) = viewer::view_of_win(win) else {
                continue;
            };
            if w.read(cx).win.live_file.is_some() {
                let typed = l.model.typed_in_file(card);
                w.update(cx, |w, cx| w.follow_typed(typed, cx));
            } else if let Some(text) = l.model.note_text(card) {
                w.update(cx, |w, cx| w.follow_note(text, cx));
            }
        }
    }

    fn arm_note_timer(&mut self, wait_ms: u64, cx: &mut Context<Self>) {
        self.note_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(wait_ms))
                .await;
            this.update(cx, super::app::workbench::Workbench::save_due_notes)
                .ok();
        }));
    }

    pub(crate) fn note_blurred(&mut self, win: WinId, cx: &mut Context<Self>) {
        if let Some(view) = viewer::view_of_win(win)
            && let Some(text) = self.note_saves.take(view)
        {
            self.save_notes(vec![(view, text)], cx);
        }
    }

    pub(crate) fn flush_note_saves(&mut self, cx: &mut Context<Self>) {
        self.note_timer = None;
        let all = self.note_saves.take_all();
        self.save_notes(all, cx);
    }

    fn save_due_notes(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms() as u64;
        let due = self.note_saves.take_due(now);
        self.save_notes(due, cx);
        self.arm_for_next_save(cx);
    }

    fn arm_for_next_save(&mut self, cx: &mut Context<Self>) {
        let now = self.now_ms() as u64;
        match self.note_saves.next_wait_ms(now) {
            Some(wait) => self.arm_note_timer(wait.max(1), cx),
            None => self.note_timer = None,
        }
    }

    fn save_notes(&mut self, edits: Vec<(ViewId, String)>, cx: &mut Context<Self>) {
        if edits.is_empty() {
            return;
        }
        if let Some(l) = self.live_mut() {
            let (files, notes) = l.model.files_and_notes(edits);
            let calls = viewer::apply_note_edits(&mut l.model, notes);
            if !calls.is_empty() {
                l.send_all(calls);
                cx.notify();
            }
            files.into_iter().for_each(|card| self.save_file(card, cx));
        }
        self.keep_now(cx);
    }

    pub(crate) fn note_waits_for_keys(
        &mut self,
        win: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = self.windows.get(&win) else {
            return;
        };
        if note.read(cx).note_focus(cx).is_none() {
            return self.show_note_not_drawn(win);
        }
        cx.defer_in(window, move |t, w, cx| t.note_made(win, w, cx));
    }

    pub(crate) fn note_made(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        let note = (self.windows.get(&win)).filter(|_| self.focus_note == Some(win));
        let Some((note, focus)) = note.and_then(|n| Some((n.clone(), n.read(cx).note_focus(cx)?)))
        else {
            return;
        };
        self.focus_note = None;
        let view = viewer::view_of_win(win);
        let waited = (self.live_mut()).and_then(|l| l.model.coming.take_note(view?));
        if let Some(c) = waited {
            let words = self.take_words(&c, None, cx);
            if let Some(l) = self.live_mut() {
                l.model.keys_moved(false);
                l.model.coming.leave();
                l.dirty = true;
            }
            if !words.text.is_empty() {
                note.update(cx, |w, cx| w.fill_note(words.text, cx));
                self.note_edited(win, cx);
            }
            self.files_back(&c, words.files, cx);
            cx.notify();
        }
        window.focus(&focus, cx);
        window.defer(cx, draw_so_that_letters_go_to_the_focused_field);
    }

    fn show_note_not_drawn(&mut self, win: WinId) {
        let note = self.scene.windows.iter().find(|w| w.id == win);
        if let (Some(r), Some(canvas)) = (note.map(|w| w.rect), self.last_canvas)
            && self.section_fit.is_none()
        {
            self.bring_into_view(r, canvas);
        }
    }

    pub(crate) fn turn_note(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.windows.get(&win).cloned() else {
            return;
        };
        if note.read(cx).note_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        note.update(cx, |w, cx| w.turn_note(window, cx));
    }

    fn files_back(
        &mut self,
        c: &crate::state::coming::Coming,
        files: Vec<clerse_protocol::AttachmentInput>,
        cx: &mut Context<Self>,
    ) {
        let home = self.home_of(c);
        let now = BoxAt {
            line: Some(home),
            project: c.project,
        };
        self.box_becomes(c.line, c.project, now);
        if !files.is_empty() {
            let text = String::new();
            self.return_to_box(home, Message { text, files }, cx);
        }
    }

    pub(crate) fn note_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.windows
            .values()
            .any(|w| w.read(cx).note_focused(window, cx))
    }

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

    pub(crate) fn add_view(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
        make: impl FnOnce(&Model, Option<NodeId>) -> Result<Vec<Call>, String>,
    ) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let mut asked = false;
        match make(&l.model, l.model.live_selected()) {
            Ok(calls) => {
                let is_note =
                    |c: &Call| matches!(c, Call::ViewCreate { item, .. } if empty_note(item));
                for call in calls {
                    let calls = match is_note(&call) {
                        true => l.model.go_to_new(call, String::new()),
                        false => vec![call],
                    };
                    asked |= !calls.is_empty();
                    l.send_all(calls);
                }
            }
            Err(e) => l.model.set_error(e),
        }
        l.dirty = true;
        if asked {
            self.leave_full_screen(cx);
        }
        cx.notify();
    }

    pub(crate) fn place_new_view(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        for v in std::mem::take(&mut l.model.views_made) {
            window::reveal(l, v);
        }
        let views = &l.model.views;
        let left = l.model.coming.take_left_notes(views);
        self.focus_note = (l.model.coming.typed_note())
            .filter(|id| views.iter().any(|v| v.id == *id))
            .map(viewer::view_win);
        for (id, c) in left {
            let words = self.take_words(&c, None, cx);
            if !words.text.is_empty() {
                self.save_notes(vec![(id, words.text)], cx);
            }
            self.files_back(&c, words.files, cx);
        }
    }
}

fn draw_so_that_letters_go_to_the_focused_field(window: &mut Window, cx: &mut gpui::App) {
    window.draw(cx).clear(cx);
}

fn empty_note(item: &clerse_protocol::ViewItem) -> bool {
    item.kind == clerse_protocol::ViewKind::Note && item.text.as_deref().is_none_or(str::is_empty)
}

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
