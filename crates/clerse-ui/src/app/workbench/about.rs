use super::*;
use crate::chat::note_editor::{NoteEditor, NoteEvent};
use crate::chat::window::about_field;
use crate::derive::TitleKey;
use crate::state::unsent::{Made, Unsent, What};

pub(crate) struct AboutEdit {
    win: WinId,
    of: Option<(Made, Made)>,
    was: String,
    typed_on: Option<String>,
    pub(crate) editor: Entity<NoteEditor>,
    _sub: gpui::Subscription,
}

impl AboutEdit {
    pub(crate) fn win(&self) -> WinId {
        self.win
    }

    pub(super) fn chat(&self) -> Option<NodeId> {
        self.of.map(|(_, chat)| chat.id)
    }

    fn is_changed(&self, cx: &App) -> bool {
        self.editor.read(cx).text().trim() != self.was.trim()
    }

    pub(super) fn unsent(&self, cx: &App) -> Option<Unsent> {
        let (project, chat) = self.of.filter(|_| self.is_changed(cx))?;
        let text = self.editor.read(cx).text().to_string();
        Some(Unsent {
            project: Some(project),
            node: Some(chat),
            what: What::About {
                text,
                typed_on: self.typed_on.clone(),
            },
            wiped: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AboutEnd {
    Save,
    Cancel,
    Hand,
}

impl Workbench {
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
        let live = self.live_ref();
        let of = live.and_then(|l| match l.title_key.get(&win)? {
            TitleKey::Chat(head) | TitleKey::Branch(head) => l.model.made(*head),
            _ => None,
        });
        let typed_on =
            (live.zip(of)).and_then(|(l, (_, head))| l.model.description_confirmed(head.id));
        let editor = cx.new(|cx| NoteEditor::field(&text, about_field(), window, cx));
        let _sub = cx.subscribe_in(&editor, window, |t, _, ev: &NoteEvent, w, cx| match ev {
            NoteEvent::Submitted | NoteEvent::Blurred => t.finish_about_edit(AboutEnd::Save, w, cx),
            NoteEvent::Cancelled => t.finish_about_edit(AboutEnd::Cancel, w, cx),
            NoteEvent::Edited => t.kept.changed = true,
        });
        window.focus(&editor.read(cx).focus.clone(), cx);
        self.about_edit = Some(AboutEdit {
            win,
            of,
            was: text,
            typed_on,
            editor,
            _sub,
        });
        self.sync(cx);
    }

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

    pub(crate) fn finish_about_edit(
        &mut self,
        end: AboutEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.about_edit.take() else {
            return;
        };
        let changed = edit.is_changed(cx);
        if end == AboutEnd::Save
            && changed
            && let Some(l) = self.live_mut()
            && !l.model.connected
        {
            l.model.status = "not connected — description not saved".into();
            l.dirty = true;
            self.about_edit = Some(edit);
            return self.sync(cx);
        }
        if end == AboutEnd::Save {
            self.place_about(&edit, cx);
        }
        if let Some(l) = self.live_mut() {
            if let Some(root) = edit.chat().filter(|_| end == AboutEnd::Hand)
                && l.model.heads_chat(root)
            {
                let calls = l.model.describe(root);
                l.send_all(calls);
            }
            l.dirty = true;
        }
        self.restore_focus(window, cx);
        self.sync(cx);
    }
}
