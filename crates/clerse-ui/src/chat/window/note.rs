use gpui::{AnyElement, Context, Entity, IntoElement, Subscription, Window, div, prelude::*};

use super::{ThreadWindow, WinEvent};
use crate::canvas::scene::Body;
use crate::chat::note_editor::{NoteEditor, NoteEvent};

pub(super) struct NoteSlot {
    editor: Entity<NoteEditor>,
    agreed: String,
    _sub: Subscription,
}

impl ThreadWindow {
    pub fn note_text(&self, cx: &gpui::App) -> Option<String> {
        Some(self.note.as_ref()?.editor.read(cx).text().to_string())
    }

    pub(crate) fn note_edit(&self, cx: &gpui::App) -> Option<(String, String)> {
        let s = self.note.as_ref()?;
        Some((s.agreed.clone(), s.editor.read(cx).text().to_string()))
    }

    pub(crate) fn follow_note(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(s) = &mut self.note else {
            return;
        };
        let shown = s.editor.read(cx).text();
        if s.agreed == text || (shown != text && shown != s.agreed) {
            return;
        }
        s.agreed = text.into();
        s.editor.update(cx, |e, cx| e.set_text(text, cx));
    }

    pub fn note_focus(&self, cx: &gpui::App) -> Option<gpui::FocusHandle> {
        Some(self.note.as_ref()?.editor.read(cx).focus.clone())
    }

    pub fn fill_note(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.note {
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
        self.note.get_or_insert_with(|| {
            let editor = cx.new(|cx| NoteEditor::new(&text, Some(scroll), window, cx));
            let _sub = cx.subscribe_in(&editor, window, move |_, _, ev, w, cx| {
                let event = match ev {
                    NoteEvent::Edited => WinEvent::NoteEdited(win),
                    NoteEvent::Blurred => WinEvent::NoteBlurred(win),
                    NoteEvent::Submitted | NoteEvent::Cancelled => return,
                };
                let on = on.clone();
                w.defer(cx, move |w, cx| on(event, w, cx));
            });
            NoteSlot {
                editor,
                agreed: text,
                _sub,
            }
        });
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
