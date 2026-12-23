//! A chat's description row above its messages. The field is an editor the workbench owns
//! (`app::workbench::about`), as the rename field is.

use super::*;
use crate::chat::note_editor::{Enter, Field, NoteEditor};
use crate::state::DESCRIPTION_MAX;

const KEYS: &str = "Enter saves, Shift+Enter newline, Esc cancels";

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
    /// `None` for a window with no such row or no description yet.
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

    pub(super) fn ensure_about(&mut self, cx: &mut Context<Self>) {
        if self.win.about.is_some() && self.about_focus.is_none() {
            self.about_focus = Some(cx.focus_handle());
        }
    }

    pub fn set_about_edit(&mut self, edit: Option<Entity<NoteEditor>>) -> bool {
        let same =
            self.about_edit.as_ref().map(Entity::entity_id) == edit.as_ref().map(Entity::entity_id);
        if !same {
            self.about_edit = edit;
        }
        !same
    }

    #[cfg(test)]
    pub fn about_focus(&self) -> Option<gpui::FocusHandle> {
        self.about_focus.clone()
    }
}

pub const ABOUT_CONTEXT: &str = "AboutRow";
