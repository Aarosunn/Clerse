//! C18: retry / edit / branch / copy under a message of yours, and its `‹ n/N ›` pill (ADR 0024).
//! Retry and a saved edit are `turn.resend` of the message, which replaces the turn (the daemon
//! keeps the old one) and runs on what the text box of the window shows; branch is `branch.create`
//! beside it; the pill flips between the chat's own line and the branches docked on the message (UI
//! state, `UiState::flip_version`).

use super::*;
use crate::chat::note_editor::{NoteEditor, NoteEvent};
use crate::chat::window::message_field;
use clerse_theme::components::{AttemptsHit, EditEnd, EditMode};

/// A message being edited in place: its window and node, what it said, its mode, and its editor.
/// The item it stands at is looked up per sync
/// (items before it may fold or arrive meanwhile).
pub(crate) struct MsgEdit {
    win: WinId,
    node: NodeId,
    old: String,
    mode: EditMode,
    pub(crate) editor: Entity<NoteEditor>,
    _sub: gpui::Subscription,
}

impl MsgEdit {
    pub(crate) fn focused(&self, window: &Window, cx: &App) -> bool {
        self.editor.read(cx).focus.is_focused(window)
    }

    /// What is typed, if it is not what the message says.
    pub(super) fn typed(&self, cx: &App) -> Option<String> {
        let typed = self.editor.read(cx).text();
        (typed.trim() != self.old.trim()).then(|| typed.to_string())
    }

    pub(crate) fn win(&self) -> WinId {
        self.win
    }

    pub(crate) fn node(&self) -> NodeId {
        self.node
    }

    pub(crate) fn mode(&self) -> EditMode {
        self.mode
    }
}

impl Live {
    /// What the editor of message `node` starts from.
    pub(super) fn editable(&self, node: NodeId, mode: EditMode) -> Option<String> {
        match mode {
            EditMode::Ask => self.model.message(node).map(|n| n.content.text.clone()),
            EditMode::ReplyEdit => self.reply_text(node),
        }
    }

    /// What reply `node` shows, once it is over.
    fn reply_text(&self, node: NodeId) -> Option<String> {
        let n = (self.model.message(node))
            .filter(|n| n.role == clerse_protocol::Role::Assistant)
            .filter(|n| n.status != clerse_protocol::NodeStatus::Streaming)?;
        let edited = (n.content.display_text.as_ref())
            .filter(|e| !e.is_empty() && !self.ui.reply_show_orig.contains(&n.id));
        Some(edited.unwrap_or(&n.content.text).clone())
    }
}

impl Workbench {
    /// The turn of window `win` runs, so nothing can replace a message of it: the status line says
    /// what to do then (`after`: "retry", "save").
    fn one_turn_at_a_time(&mut self, win: WinId, after: &str, cx: &mut Context<Self>) -> bool {
        let runs = self.running_reply(win).is_some();
        if runs && let Some(l) = self.live_mut() {
            l.model.status = format!("one turn at a time: {after} once this answer finishes");
            l.dirty = true;
            cx.notify();
        }
        runs
    }

    /// The retry button under message `item` of `win`: ask it again, unchanged.
    pub(crate) fn retry_message(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let node = |l: &Live| l.node_of_item.get(&(win, item)).copied();
        if let Some(node) = self.live_ref().and_then(node) {
            self.retry_node(win, node, cx);
        }
    }

    /// Asks message `node` of `win` again (`ask`), on what the text box of `win` shows. What that says
    /// of its next message goes with it, as with one that is sent.
    fn ask_again(
        &mut self,
        win: WinId,
        node: NodeId,
        ask: impl FnOnce(&mut crate::state::Model) -> Vec<clerse_protocol::Call>,
    ) {
        let line = self.live_ref().map_or(win, |l| l.line_in(win));
        let options = self.controls.options(line);
        let Some(l) = self.live_mut() else { return };
        l.model.turn_options = options;
        let calls = ask(&mut l.model);
        let out = !calls.is_empty() || l.model.turn_waits(node);
        l.send_all(calls);
        l.dirty = true;
        if out {
            self.controls.sent(line);
        }
    }

    /// Ask message `node` of `win` again, its text unchanged.
    pub(super) fn retry_node(&mut self, win: WinId, node: NodeId, cx: &mut Context<Self>) {
        if self.one_turn_at_a_time(win, "retry", cx) {
            return;
        }
        self.ask_again(win, node, |m| m.retry(node));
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
        self.open_editor((win, node), EditMode::Ask, old, None, window, cx);
    }

    /// An editor in the place of message `node` of `win`, which says `old`: with the caret at its end,
    /// or with `back`, a changed text that did not get to the daemon.
    fn open_editor(
        &mut self,
        (win, node): (WinId, NodeId),
        mode: EditMode,
        old: String,
        back: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = back.as_ref().unwrap_or(&old);
        let editor = cx.new(|cx| NoteEditor::field(text, message_field(mode), window, cx));
        let _sub = cx.subscribe_in(&editor, window, |t, _, ev: &NoteEvent, w, cx| match ev {
            NoteEvent::Submitted => t.finish_msg_edit(EditEnd::Save, w, cx),
            NoteEvent::Cancelled => t.finish_msg_edit(EditEnd::Cancel, w, cx),
            // The artifact keeps the bubble open when it loses focus: Cancel or Esc closes it.
            NoteEvent::Blurred => {}
            NoteEvent::Edited => t.kept.changed = true,
        });
        // One that comes back by itself leaves the keys where the user types.
        if back.is_none() {
            window.focus(&editor.read(cx).focus);
        }
        self.msg_edit = Some(MsgEdit {
            win,
            node,
            old,
            mode,
            editor,
            _sub,
        });
        // A reply is drawn whole while it is edited (`UiState::reply_editing`).
        if mode == EditMode::ReplyEdit
            && let Some(l) = self.live_mut()
        {
            l.dirty = true;
        }
        self.sync(cx);
    }

    /// A reply's shown text whose save was lost is in its editor again, once that reply is drawn and
    /// no other editor is open.
    pub(crate) fn shown_edit_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.msg_edit.is_some() {
            return;
        }
        let Some(l) = self.live_mut() else { return };
        let Some((node, text)) = l.model.shown_edit_back() else {
            return;
        };
        if self.editor_back(node, EditMode::ReplyEdit, text, window, cx)
            && let Some(l) = self.live_mut()
        {
            l.model.shown_edits_back.retain(|(n, _)| *n != node);
        }
    }

    /// Where in window `win` the text of message `node` is drawn: its bubble, not a `/clear` divider
    /// above it that belongs to the same node.
    pub(super) fn item_to_edit(&self, win: WinId, node: NodeId) -> Option<usize> {
        let l = self.live_ref()?;
        let w = self.scene.windows.iter().find(|w| w.id == win)?;
        let Body::Thread { items, .. } = &w.body else {
            return None;
        };
        // A reply in pieces: its last, where its whole text goes while edited.
        (0..items.len()).rev().find(|&i| {
            matches!(items[i], Item::User { .. } | Item::Assistant { .. })
                && l.node_of_item.get(&(win, i)) == Some(&node)
        })
    }

    /// Open the editor of message `node` again with `text`. False: another one is open, or the
    /// message is not drawn.
    pub(super) fn editor_back(
        &mut self,
        node: NodeId,
        mode: EditMode,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(l) = self.live_ref().filter(|_| self.msg_edit.is_none()) else {
            return false;
        };
        let mut drawn = l.node_of_item.iter().filter(|(_, n)| **n == node);
        let Some((&(win, _), _)) = drawn.find(|((w, _), _)| self.item_to_edit(*w, node).is_some())
        else {
            return false;
        };
        let old = l.editable(node, mode).unwrap_or_default();
        self.open_editor((win, node), mode, old, Some(text), window, cx);
        true
    }

    /// The branch button under message `item` of `win`: a new branch window beside the message, with
    /// its text in the box to change and send. Also while the window's turn runs: a branch has its
    /// own. It starts with the account, model and effort picked in `win`.
    pub(crate) fn branch_from(
        &mut self,
        win: WinId,
        item: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.live_ref().map_or(win, |l| l.line_in(win));
        let options = self.controls.options(line);
        // It opens where branches do, not where one that never came was let go.
        self.arriving = None;
        self.with_live(window, cx, |l| {
            if let Some(&node) = l.node_of_item.get(&(win, item)) {
                let calls = l.model.branch_beside(node, options);
                l.send_all(calls);
                l.dirty = true;
            }
        });
    }

    /// Close the message editor. Save of changed text sends it in the message's place; Cancel, or
    /// Save of unchanged or empty text, sends nothing. A changed text cannot be saved while the window's
    /// turn runs, or without a daemon: the editor stays open.
    pub(crate) fn finish_msg_edit(
        &mut self,
        end: EditEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = &self.msg_edit else {
            return;
        };
        let typed = edit.editor.read(cx).text().trim().to_string();
        let (win, mode) = (edit.win, edit.mode);
        let changed = end == EditEnd::Save && !typed.is_empty() && typed != edit.old.trim();
        if changed
            && let Some(l) = self.live_mut()
            && !l.model.connected
        {
            l.model.status = "not connected".into();
            l.dirty = true;
            cx.notify();
            return;
        }
        if changed && mode == EditMode::Ask && self.one_turn_at_a_time(win, "save", cx) {
            return;
        }
        let Some(edit) = self.msg_edit.take() else {
            return;
        };
        if changed && mode == EditMode::Ask {
            self.ask_again(win, edit.node, |m| m.resend_edited(edit.node, &typed));
        } else if let Some(l) = self.live_mut() {
            match edit.mode {
                EditMode::Ask => {
                    l.model.status = "edit cancelled".into();
                }
                EditMode::ReplyEdit => {
                    if changed {
                        let prev = l
                            .model
                            .message(edit.node)
                            .and_then(|n| n.content.display_text.clone());
                        l.ui.reply_show_orig.remove(&edit.node);
                        let calls = l.model.edit_reply_display(edit.node, prev, typed);
                        l.send_all(calls);
                    } else {
                        l.model.status = "reply edit cancelled".into();
                    }
                }
            }
            l.dirty = true;
        }
        self.restore_focus(window, cx);
        self.sync(cx);
    }

    /// The hide button under assistant reply `item` of `win` (M24, M25): calls `reply.update`
    /// with `hidden: true`, undoable with `u`.
    pub(crate) fn hide_reply(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&node) = l.node_of_item.get(&(win, item)) else {
            return;
        };
        let calls = l.model.set_reply_hidden(node, true);
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// Click on a hidden reply's 2 px line (M25): calls `reply.update` with `hidden: false`.
    pub(crate) fn unhide_reply(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&node) = l.node_of_item.get(&(win, item)) else {
            return;
        };
        let calls = l.model.set_reply_hidden(node, false);
        l.send_all(calls);
        l.dirty = true;
        cx.notify();
    }

    /// The edit button under assistant reply `item` of `win` (M24, M26): opens an in-place
    /// display-only editor whose Save sends `reply.update` with `display_text`.
    pub(crate) fn edit_reply(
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
        let node = l.node_of_item.get(&(win, item)).copied();
        let Some((node, shown)) = node.and_then(|n| Some((n, l.reply_text(n)?))) else {
            return;
        };
        self.open_editor((win, node), EditMode::ReplyEdit, shown, None, window, cx);
    }

    /// Toggle between display-edited text and the original reply (M26).
    pub(crate) fn toggle_reply_original(
        &mut self,
        win: WinId,
        item: usize,
        cx: &mut Context<Self>,
    ) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&node) = l.node_of_item.get(&(win, item)) else {
            return;
        };
        if !l.ui.reply_show_orig.remove(&node) {
            l.ui.reply_show_orig.insert(node);
        }
        l.dirty = true;
        cx.notify();
    }

    /// The message editor has the keyboard (canvas keys stay out of its way).
    pub(crate) fn msg_edit_focused(&self, window: &Window, cx: &App) -> bool {
        self.msg_edit
            .as_ref()
            .is_some_and(|e| e.focused(window, cx))
    }

    /// An arrow of counter `k` beside message `item` of `win`: show the version beside the shown one,
    /// unless that window's turn runs (then the status line says to wait). In the selected window
    /// the selection goes to the end of what is shown now; the text box is that line's.
    pub(crate) fn step_version(
        &mut self,
        win: WinId,
        item: usize,
        k: usize,
        hit: AttemptsHit,
        cx: &mut Context<Self>,
    ) {
        let running = self.running_reply(win).is_some();
        let selected = self.scene.selected == Some(win);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&on) = l.counters_of.get(&(win, item)).and_then(|c| c.get(k)) else {
            return;
        };
        let flipped = l.ui.flip_version(on, hit, running, &l.docks);
        l.model.status = match flipped {
            Ok(None) => return,
            Err(refused) => refused.into(),
            Ok(Some(None)) => "the chat's own line".into(),
            Ok(Some(Some(head))) => {
                if let Some(text) = self.drafts.get(&(head as WinId)).map(|d| &d.text) {
                    l.ui.unsent.insert(head, text.trim().into());
                }
                let n = l.model.nodes.iter().find(|n| n.id == head);
                let name = n.map(crate::derive::branch_name).unwrap_or_default();
                format!("the branch \u{201c}{name}\u{201d}: what you type goes to it")
            }
        };
        l.dirty = true;
        if flipped.is_ok() && selected {
            self.refresh(cx);
            self.click_window(win, None, cx);
        }
        cx.notify();
    }
}
