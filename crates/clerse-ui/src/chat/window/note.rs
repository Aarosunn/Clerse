//! A View's note tab: the window keeps one editor per note tab it has shown (so the caret and
//! undo survive tab switches) and tells the workbench when one changes or loses focus.

use gpui::{AnyElement, Context, Entity, IntoElement, Subscription, Window, div, prelude::*};

use clerse_theme::tokens::u;

use super::{ThreadWindow, WinEvent};
use crate::canvas::scene::{Body, WinId};
use crate::chat::note_editor::{NoteEditor, NoteEvent};

/// One note tab's editor and what the window knows of its text's trip to the daemon.
pub(super) struct NoteSlot {
    editor: Entity<NoteEditor>,
    /// Edited here and not yet the daemon's copy: its echoes (older text) must not overwrite it.
    unsaved: bool,
    _sub: Subscription,
}

impl ThreadWindow {
    /// The shown note tab's id: the active tab's chip, or the window itself without chips.
    fn note_tab(&self) -> WinId {
        self.win
            .tabs
            .iter()
            .find(|t| t.active)
            .map_or(self.win.id, |t| t.id)
    }

    /// The text of note tab `tab`'s editor, if this window has made one.
    pub fn note_text(&self, tab: WinId, cx: &gpui::App) -> Option<String> {
        Some(self.notes.get(&tab)?.editor.read(cx).text().to_string())
    }

    /// The focus handle of the shown note tab's editor.
    pub fn note_focus(&self, cx: &gpui::App) -> Option<gpui::FocusHandle> {
        Some(
            self.notes
                .get(&self.note_tab())?
                .editor
                .read(cx)
                .focus
                .clone(),
        )
    }

    /// Whether one of this window's note editors (or its progress step input) has the keyboard.
    pub fn note_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.notes
            .values()
            .any(|s| s.editor.read(cx).focus.is_focused(window))
            || self
                .step_input
                .as_ref()
                .is_some_and(|s| s.focus.is_focused(window))
    }

    /// Whether `p` is inside this window's active note editor (exempt from canvas Shift-pan).
    pub fn in_note_editor(&self, p: gpui::Point<gpui::Pixels>, cx: &gpui::App) -> bool {
        matches!(self.win.body, Body::Note { .. })
            && self
                .notes
                .get(&self.note_tab())
                .is_some_and(|s| s.editor.read(cx).bounds.contains(&p))
    }

    /// Make the shown note tab's editor on first sight, and keep it showing the stored text
    /// (`Body::Note`) unless the user is in the middle of editing or has edits on their way.
    pub(super) fn ensure_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Note { text } = &self.win.body else {
            return;
        };
        let text = text.clone();
        let tab = self.note_tab();
        let on = self.on_event.clone();
        if !self.notes.contains_key(&tab) {
            // Tell the workbench (after this update) so it can hand the keyboard to a new note.
            let (on, win) = (on.clone(), self.win.id);
            window.defer(cx, move |w, cx| on(WinEvent::NoteMade(win), w, cx));
        }
        let scroll = self.scroll.clone();
        let slot = self.notes.entry(tab).or_insert_with(|| {
            let editor = cx.new(|cx| NoteEditor::new(&text, Some(scroll), window, cx));
            let _sub = cx.subscribe_in(&editor, window, move |t, _, ev, w, cx| {
                let event = match ev {
                    NoteEvent::Edited => {
                        if let Some(s) = t.notes.get_mut(&tab) {
                            s.unsaved = true;
                        }
                        WinEvent::NoteEdited(tab)
                    }
                    NoteEvent::Blurred => WinEvent::NoteBlurred(tab),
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
        let focused = slot.editor.read(cx).focus.is_focused(window);
        if slot.unsaved && slot.editor.read(cx).text() == text {
            slot.unsaved = false;
        }
        if !slot.unsaved && !focused {
            slot.editor.update(cx, |e, cx| e.set_text(&text, cx));
        }
    }

    /// The note tab's body: the editor in a scrolling page with the artifact's padding.
    pub(super) fn note_body(&self) -> AnyElement {
        div()
            .id(("note", self.win.id as usize))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(u(16.))
            .py(u(14.))
            .children(self.notes.get(&self.note_tab()).map(|s| s.editor.clone()))
            .into_any_element()
    }
}
