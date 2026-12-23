//! A note View's editor: the window keeps it (so the caret and undo survive a redraw) and tells
//! the workbench when it changes or loses focus.

use gpui::{AnyElement, Context, Entity, IntoElement, Subscription, Window, div, prelude::*};

use clerse_theme::tokens::u;

use super::{ThreadWindow, WinEvent};
use crate::canvas::scene::Body;
use crate::chat::note_editor::{NoteEditor, NoteEvent};

/// A note's editor and what the window knows of its text's trip to the daemon.
pub(super) struct NoteSlot {
    editor: Entity<NoteEditor>,
    /// Edited here and not yet the daemon's copy: its echoes (older text) must not overwrite it.
    unsaved: bool,
    _sub: Subscription,
}

impl ThreadWindow {
    /// The text of the note editor, if this window has made one.
    pub fn note_text(&self, cx: &gpui::App) -> Option<String> {
        Some(self.note.as_ref()?.editor.read(cx).text().to_string())
    }

    /// The focus handle of the note editor.
    pub fn note_focus(&self, cx: &gpui::App) -> Option<gpui::FocusHandle> {
        Some(self.note.as_ref()?.editor.read(cx).focus.clone())
    }

    /// What was typed before the note was there; the caret is behind it.
    pub fn fill_note(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.note {
            s.unsaved = true;
            s.editor.update(cx, |e, cx| {
                e.fill(text);
                cx.notify();
            });
        }
    }

    /// Whether this window's note editor (or its progress step input) has the keyboard.
    pub fn note_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.note
            .as_ref()
            .is_some_and(|s| s.editor.read(cx).focus.is_focused(window))
            || self
                .step_input
                .as_ref()
                .is_some_and(|s| s.focus.is_focused(window))
    }

    /// Whether `p` is inside this window's note editor (exempt from canvas Shift-pan).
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

    /// Make the note's editor on first sight, and keep it showing the stored text
    /// (`Body::Note`) unless the user has edits on their way: also one with the keyboard shows what
    /// another window wrote, or the next key would write over it.
    pub(super) fn ensure_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Note { text } = &self.win.body else {
            return;
        };
        let text = text.clone();
        let win = self.win.id;
        let on = self.on_event.clone();
        if self.note.is_none() {
            // Tell the workbench (after this update) so it can hand the keyboard to a new note.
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
                    // A field's keys; a note editor is never one.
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

    /// The note card's body: the editor in a scrolling page with the artifact's padding.
    pub(super) fn note_body(&self) -> AnyElement {
        div()
            .id(("note", self.win.id as usize))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(u(16.))
            .py(u(14.))
            .children(self.note.as_ref().map(|s| s.editor.clone()))
            .into_any_element()
    }
}
