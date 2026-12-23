//! A note View's editor: the window keeps it, so the caret and undo survive a redraw.

use gpui::{AnyElement, Context, Entity, IntoElement, Subscription, Window, div, prelude::*};

use super::{ThreadWindow, WinEvent};
use crate::canvas::scene::Body;
use crate::chat::note_editor::{NoteEditor, NoteEvent};

pub(super) struct NoteSlot {
    editor: Entity<NoteEditor>,
    /// Edited here and not yet the daemon's copy: its echoes (older text) must not overwrite it.
    unsaved: bool,
    _sub: Subscription,
}

impl ThreadWindow {
    pub fn note_text(&self, cx: &gpui::App) -> Option<String> {
        Some(self.note.as_ref()?.editor.read(cx).text().to_string())
    }

    pub fn note_focus(&self, cx: &gpui::App) -> Option<gpui::FocusHandle> {
        Some(self.note.as_ref()?.editor.read(cx).focus.clone())
    }

    pub fn fill_note(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.note {
            s.unsaved = true;
            s.editor.update(cx, |e, cx| {
                e.fill(text);
                cx.notify();
            });
        }
    }

    pub fn note_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.note
            .as_ref()
            .is_some_and(|s| s.editor.read(cx).focus.is_focused(window))
            || self
                .step_input
                .as_ref()
                .is_some_and(|s| s.focus.is_focused(window))
    }

    pub fn in_note_editor(
        &self,
        p: gpui::Point<gpui::Pixels>,
        window: &Window,
        cx: &gpui::App,
    ) -> bool {
        matches!(self.win.body, Body::Note { .. })
            && self
                .note
                .as_ref()
                .is_some_and(|s| s.editor.read(cx).on_screen(window).contains(&p))
    }

    /// Shows the stored text (`Body::Note`) unless the user has edits on their way: also one with
    /// the keyboard shows what another window wrote, or the next key would write over it.
    pub(super) fn ensure_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Note { text } = &self.win.body else {
            return;
        };
        let text = text.clone();
        let win = self.win.id;
        let on = self.on_event.clone();
        if self.note.is_none() {
            let on = on.clone();
            window.defer(cx, move |w, cx| on(WinEvent::NoteMade(win), w, cx));
        }
        let scroll = self.scroll.clone();
        let slot = self.note.get_or_insert_with(|| {
            let editor = cx.new(|cx| NoteEditor::new(&text, Some(scroll), window, cx));
            let _sub = cx.subscribe_in(&editor, window, move |t, _, ev, w, cx| {
                let event = match ev {
                    NoteEvent::Edited => {
                        if let Some(s) = t.note.as_mut() {
                            s.unsaved = true;
                        }
                        WinEvent::NoteEdited(win)
                    }
                    NoteEvent::Blurred => WinEvent::NoteBlurred(win),
                    NoteEvent::Submitted | NoteEvent::Cancelled => return,
                };
                // The workbench reads this window's editor text: after this update ends.
                let on = on.clone();
                w.defer(cx, move |w, cx| on(event, w, cx));
            });
            NoteSlot {
                editor,
                unsaved: false,
                _sub,
            }
        });
        if slot.unsaved && slot.editor.read(cx).text() == text {
            slot.unsaved = false;
        }
        if !slot.unsaved {
            slot.editor.update(cx, |e, cx| e.set_text(&text, cx));
        }
    }

    pub(super) fn note_body(&self) -> AnyElement {
        div()
            .id(("note", self.win.id as usize))
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(self.note.as_ref().map(|s| s.editor.clone()))
            .into_any_element()
    }
}
