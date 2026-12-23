//! A chat's description field (artifact `editDesc`): the row above its messages becomes an
//! editor. Enter or a click away saves, Esc cancels, "Let Claude write it" asks the daemon.
//! Nothing here changes the shown text: it comes back as the daemon's `node_updated`.

use super::*;
use crate::chat::note_editor::{NoteEditor, NoteEvent};
use crate::chat::window::about_field;

/// An open description field: whose it is, and the editor with the watch on it.
pub(crate) struct AboutEdit {
    win: WinId,
    /// The row's text when the field opened: closed with the same, nothing is saved (a branch cut
    /// loose shows a line nobody stored).
    pub(super) was: String,
    pub(crate) editor: Entity<NoteEditor>,
    _sub: gpui::Subscription,
}

impl AboutEdit {
    pub(crate) fn win(&self) -> WinId {
        self.win
    }
}

/// How the field was left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AboutEnd {
    /// Enter, or the focus went elsewhere: what is typed is the owner's description.
    Save,
    /// Esc: back to what was stored.
    Cancel,
    /// "Let Claude write it": what is typed is dropped and Claude is asked.
    Hand,
}

impl Workbench {
    /// Open window `win`'s description row as a field, with the stored text and the caret at its
    /// end. Nothing happens for a window without such a row, or while a field is open.
    pub(crate) fn start_about_edit(
        &mut self,
        win: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.about_edit.is_some() {
            return;
        }
        let Some(text) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == win)
            .and_then(|w| w.about.as_ref())
            .map(|a| a.text.clone())
        else {
            return;
        };
        let editor = cx.new(|cx| NoteEditor::field(&text, about_field(), window, cx));
        let _sub = cx.subscribe_in(&editor, window, |t, _, ev: &NoteEvent, w, cx| match ev {
            NoteEvent::Submitted | NoteEvent::Blurred => t.finish_about_edit(AboutEnd::Save, w, cx),
            NoteEvent::Cancelled => t.finish_about_edit(AboutEnd::Cancel, w, cx),
            NoteEvent::Edited => t.kept.changed = true,
        });
        window.focus(&editor.read(cx).focus);
        self.about_edit = Some(AboutEdit {
            win,
            was: text,
            editor,
            _sub,
        });
        self.sync(cx);
    }

    /// `--fixture canvas-description`: the field of the first chat whose row is empty is open.
    pub fn show_about_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let empty = self
            .scene
            .windows
            .iter()
            .find(|w| w.about.as_ref().is_some_and(|a| a.text.is_empty()))
            .map(|w| w.id);
        if let Some(win) = empty {
            self.start_about_edit(win, window, cx);
        }
    }

    /// Close the open field. A save of unchanged text sends nothing; "Let Claude write it"
    /// leaves the text as it was (artifact `fin("hand")`).
    pub(crate) fn finish_about_edit(
        &mut self,
        end: AboutEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.about_edit.take() else {
            return;
        };
        let typed = edit.editor.read(cx).text().to_string();
        // It cannot be saved now: the field stays, with what was typed.
        if end == AboutEnd::Save
            && typed.trim() != edit.was.trim()
            && let Some(l) = self.live_mut()
            && !l.model.connected
        {
            l.model.status = "not connected — description not saved".into();
            l.dirty = true;
            self.about_edit = Some(edit);
            return self.sync(cx);
        }
        let root = self
            .live_ref()
            .and_then(|l| match l.title_key.get(&edit.win) {
                Some(crate::derive::TitleKey::Chat(root)) => Some(*root),
                _ => None,
            });
        if let (Some(root), Some(l)) = (root, self.live_mut()) {
            let calls = match end {
                AboutEnd::Save if typed.trim() == edit.was => vec![],
                AboutEnd::Save => l.model.save_description(root, &typed),
                AboutEnd::Hand => l.model.describe(root),
                AboutEnd::Cancel => vec![],
            };
            l.send_all(calls);
            l.dirty = true;
        }
        self.restore_focus(window, cx);
        self.sync(cx);
    }
}
