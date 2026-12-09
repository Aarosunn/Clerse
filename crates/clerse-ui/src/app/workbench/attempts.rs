//! C18: retry / edit / copy under a message of yours, and its `‹ n/N ›` pill (ADR 0016). Retry and
//! a saved edit are `turn.resend` of the message (a new attempt; the daemon keeps the old one);
//! the pill flips which attempt the window shows (UI state, `UiState::flip_attempt`).

use super::*;
use crate::chat::note_editor::{NoteEditor, NoteEvent};
use crate::chat::window::message_field;
use clerse_theme::components::{AttemptsHit, EditEnd};

/// A message being edited in place: its window and node, what it said, and its editor. The item
/// it stands at is looked up per sync (items before it may fold or arrive meanwhile).
pub(crate) struct MsgEdit {
    win: WinId,
    node: NodeId,
    old: String,
    pub(crate) editor: Entity<NoteEditor>,
    _sub: gpui::Subscription,
}

impl MsgEdit {
    pub(crate) fn win(&self) -> WinId {
        self.win
    }

    pub(crate) fn node(&self) -> NodeId {
        self.node
    }
}

impl Workbench {
    /// The retry button under message `item` of `win`: ask it again, unchanged.
    pub(crate) fn retry_message(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&node) = l.node_of_item.get(&(win, item)) else {
            return;
        };
        let calls = l.model.retry(node);
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// The edit button under message `item` of `win`: its bubble becomes an editor holding what
    /// was sent, the caret at the end. Live threads only; one editor at a time.
    pub(crate) fn start_msg_edit(
        &mut self,
        win: WinId,
        item: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.msg_edit.is_some() {
            return;
        }
        let Source::Live(l) = &self.source else {
            return;
        };
        let Some((node, old)) = l
            .node_of_item
            .get(&(win, item))
            .and_then(|&id| l.model.nodes.iter().find(|n| n.id == id))
            .filter(|n| n.role == clerse_protocol::Role::User)
            .filter(|n| n.status != clerse_protocol::NodeStatus::Draft)
            .map(|n| (n.id, n.content.text.clone()))
        else {
            return;
        };
        let editor = cx.new(|cx| NoteEditor::field(&old, message_field(), window, cx));
        let _sub = cx.subscribe_in(&editor, window, |t, _, ev: &NoteEvent, w, cx| match ev {
            NoteEvent::Submitted => t.finish_msg_edit(EditEnd::Save, w, cx),
            NoteEvent::Cancelled => t.finish_msg_edit(EditEnd::Cancel, w, cx),
            // The artifact keeps the bubble open when it loses focus: Cancel or Esc closes it.
            NoteEvent::Blurred | NoteEvent::Edited => {}
        });
        window.focus(&editor.read(cx).focus);
        self.msg_edit = Some(MsgEdit {
            win,
            node,
            old,
            editor,
            _sub,
        });
        self.sync(cx);
    }

    /// Close the message editor. Save of changed text sends it as a new attempt of the message;
    /// Cancel, or Save of unchanged or empty text, sends nothing ("edit cancelled").
    pub(crate) fn finish_msg_edit(
        &mut self,
        end: EditEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.msg_edit.take() else {
            return;
        };
        let typed = edit.editor.read(cx).text().trim().to_string();
        if let Some(l) = self.live_mut() {
            if end == EditEnd::Save && !typed.is_empty() && typed != edit.old.trim() {
                let calls = l.model.resend_edited(edit.node, &typed);
                l.send_all(calls);
            } else {
                l.model.status = "edit cancelled".into();
            }
            l.dirty = true;
        }
        self.restore_focus(window, cx);
        self.sync(cx);
    }

    /// The message editor has the keyboard (canvas keys stay out of its way).
    pub(crate) fn msg_edit_focused(&self, window: &Window, cx: &App) -> bool {
        self.msg_edit
            .as_ref()
            .is_some_and(|e| e.editor.read(cx).focus.is_focused(window))
    }

    /// An arrow of the pill under message `item` of `win`: show the attempt beside the shown one,
    /// unless that window's turn runs (then the status line says to wait). When the window is the
    /// selected one, its selection moves to the newly shown chain's tip, so the next prompt
    /// continues the attempt on screen.
    pub(crate) fn step_attempt(
        &mut self,
        win: WinId,
        item: usize,
        hit: AttemptsHit,
        cx: &mut Context<Self>,
    ) {
        let running = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == win)
            .is_some_and(|w| w.turn_time.is_some());
        let selected = self.scene.selected == Some(win);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&user) = l.node_of_item.get(&(win, item)) else {
            return;
        };
        let flipped = match l.ui.flip_attempt(&l.model.nodes, user, hit, running) {
            Ok(None) => return,
            Ok(Some(said)) => {
                l.model.status = said;
                true
            }
            Err(refused) => {
                l.model.status = refused.into();
                false
            }
        };
        l.dirty = true;
        if flipped && selected {
            self.refresh(cx);
            self.click_window(win, None, cx);
        }
        cx.notify();
    }
}
