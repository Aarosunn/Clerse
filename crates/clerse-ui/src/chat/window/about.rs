//! A chat's description row above its messages (artifact `.cdesc`): one line with the text, drawn
//! only once there is one; a click (or Enter on it) turns it into a field with "Let Claude write
//! it". The
//! field is an editor the workbench owns (`app::workbench::about`), as the rename field is.

use super::*;
use crate::chat::note_editor::{Enter, Field, NoteEditor};
use crate::state::DESCRIPTION_MAX;

/// What the field under the bar says of its keys.
const KEYS: &str = "Enter saves, Shift+Enter newline, Esc cancels";

/// The description field's editor: 200 characters, the row's type, two rows high.
pub fn about_field() -> Field {
    Field {
        max_chars: DESCRIPTION_MAX,
        hint: "What is this about?",
        size: ABOUT_SIZE,
        line: ABOUT_LINE,
        min_h: ui::about_field_min_h(),
        max_h: Some(ui::about_field_max_h()),
        enter: Enter::Save,
        caret: TEXT,
    }
}

impl ThreadWindow {
    /// The description row (or its field while it is written), above the messages; `None` for a
    /// window with no such row or no description yet. One line high, so what stacks above it later has a fixed place.
    pub(super) fn about(&self) -> Option<AnyElement> {
        let about = self.win.about.as_ref()?;
        let id = self.win.id;
        if let Some(editor) = &self.about_edit {
            return Some(
                ui::about_form(
                    editor.clone().into_any_element(),
                    KEYS,
                    &match about.describes {
                        true => format!("Let {} write it", about.agent),
                        false => format!("{} can't write it", about.agent),
                    },
                    Rc::new(self.emit_ring(WinEvent::AboutHand(id))),
                )
                .into_any_element(),
            );
        }
        let row = ui::about_row(about.shown()?.to_owned())
            .id(("about", id as usize))
            .on_click(self.emit_click(WinEvent::AboutEdit(id)));
        // Enter on the focused row edits it (a key the canvas would take for the composer).
        let row = match &self.about_focus {
            Some(focus) => {
                let on = self.on_event.clone();
                row.track_focus(focus).key_context(ABOUT_CONTEXT).on_action(
                    move |_: &crate::app::EditAbout, w, cx| on(WinEvent::AboutEdit(id), w, cx),
                )
            }
            None => row,
        };
        Some(row.into_any_element())
    }

    /// The row's focus handle, made on first sight of a row.
    pub(super) fn ensure_about(&mut self, cx: &mut Context<Self>) {
        if self.win.about.is_some() && self.about_focus.is_none() {
            self.about_focus = Some(cx.focus_handle());
        }
    }

    /// The editor of the field the workbench opened (or closed) on this window.
    pub fn set_about_edit(&mut self, edit: Option<Entity<NoteEditor>>) -> bool {
        let same =
            self.about_edit.as_ref().map(Entity::entity_id) == edit.as_ref().map(Entity::entity_id);
        if !same {
            self.about_edit = edit;
        }
        !same
    }

    /// The focus handle of the row (for Enter on it).
    #[cfg(test)]
    pub fn about_focus(&self) -> Option<gpui::FocusHandle> {
        self.about_focus.clone()
    }
}

/// Key context of the focused row: Enter edits it.
pub const ABOUT_CONTEXT: &str = "AboutRow";
