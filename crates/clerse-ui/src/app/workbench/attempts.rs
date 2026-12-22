//! C18: retry / edit / branch / copy under a message of yours, and its `‹ n/N ›` pill (ADR 0024).
//! Retry and a saved edit are `turn.resend` of the message, which replaces the turn (the daemon
//! keeps the old one); branch is `branch.create` beside it; the pill flips between the chat's own
//! line and the branches folded onto the message (UI state, `UiState::flip_version`).

use super::*;
use crate::chat::note_editor::{NoteEditor, NoteEvent};
use crate::chat::window::{branch_message_field, message_field};
use clerse_theme::components::{AttemptsHit, EditEnd, EditMode};

/// A message being edited in place (or receiving a new version via the branch button): its window
/// and node, what it said, its mode, and its editor. The item it stands at is looked up per sync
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

    /// Ask message `node` of `win` again, unchanged.
    pub(super) fn retry_node(&mut self, win: WinId, node: NodeId, cx: &mut Context<Self>) {
        if self.one_turn_at_a_time(win, "retry", cx) {
            return;
        }
        let Source::Live(l) = &mut self.source else {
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
            mode: EditMode::Ask,
            editor,
            _sub,
        });
        self.sync(cx);
    }

    /// The branch button under message `item` of `win`: opens an empty new-version box in place
    /// with placeholder "New message: the current one is kept" and a pending `‹ N/N ›` pill.
    /// Refused while the window's turn runs.
    pub(crate) fn start_branch_edit(
        &mut self,
        win: WinId,
        item: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.msg_edit.is_some() {
            return;
        }
        let running = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == win)
            .is_some_and(|w| w.turn_time.is_some());
        if running {
            if let Some(l) = self.live_mut() {
                l.model.status = "branch once this answer finishes".into();
                l.dirty = true;
                cx.notify();
            }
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
        let editor = cx.new(|cx| NoteEditor::field("", branch_message_field(), window, cx));
        let _sub = cx.subscribe_in(&editor, window, |t, _, ev: &NoteEvent, w, cx| match ev {
            NoteEvent::Submitted => t.finish_msg_edit(EditEnd::Save, w, cx),
            NoteEvent::Cancelled => t.finish_msg_edit(EditEnd::Cancel, w, cx),
            NoteEvent::Blurred | NoteEvent::Edited => {}
        });
        window.focus(&editor.read(cx).focus);
        self.msg_edit = Some(MsgEdit {
            win,
            node,
            old,
            mode: EditMode::BranchNew,
            editor,
            _sub,
        });
        self.sync(cx);
    }

    /// Close the message editor. Save of changed text sends it in the message's place, Send of a
    /// branch's text in a branch beside it; Cancel, or Save/Send of unchanged or empty text, sends
    /// nothing. While the window's turn runs a changed text cannot be saved: the editor stays open.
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
        let replaces = edit.mode == EditMode::Ask
            && end == EditEnd::Save
            && !typed.is_empty()
            && typed != edit.old.trim();
        if replaces && self.one_turn_at_a_time(edit.win, "save", cx) {
            return;
        }
        let Some(edit) = self.msg_edit.take() else {
            return;
        };
        if let Some(l) = self.live_mut() {
            match edit.mode {
                EditMode::BranchNew => {
                    if end == EditEnd::Save && !typed.is_empty() {
                        let calls = l.model.branch_beside(edit.node, &typed);
                        l.send_all(calls);
                    } else {
                        l.model.status = "branch cancelled".into();
                    }
                }
                EditMode::Ask => {
                    if replaces {
                        let calls = l.model.resend_edited(edit.node, &typed);
                        l.send_all(calls);
                    } else {
                        l.model.status = "edit cancelled".into();
                    }
                }
                EditMode::ReplyEdit => {
                    if end == EditEnd::Save && !typed.is_empty() && typed != edit.old.trim() {
                        let prev = l
                            .model
                            .nodes
                            .iter()
                            .find(|n| n.id == edit.node)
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
        let Some((node, cur)) = l
            .node_of_item
            .get(&(win, item))
            .and_then(|&id| l.model.nodes.iter().find(|n| n.id == id))
            .filter(|n| n.role == clerse_protocol::Role::Assistant)
            .filter(|n| n.status != clerse_protocol::NodeStatus::Streaming)
            .map(|n| {
                let shown = match n.content.display_text.as_deref() {
                    Some(e) if !e.is_empty() && !l.ui.reply_show_orig.contains(&n.id) => {
                        e.to_string()
                    }
                    _ => n.content.text.clone(),
                };
                (n.id, shown)
            })
        else {
            return;
        };
        let editor = cx.new(|cx| NoteEditor::field(&cur, message_field(), window, cx));
        let _sub = cx.subscribe_in(&editor, window, |t, _, ev: &NoteEvent, w, cx| match ev {
            NoteEvent::Submitted => t.finish_msg_edit(EditEnd::Save, w, cx),
            NoteEvent::Cancelled => t.finish_msg_edit(EditEnd::Cancel, w, cx),
            NoteEvent::Blurred | NoteEvent::Edited => {}
        });
        window.focus(&editor.read(cx).focus);
        self.msg_edit = Some(MsgEdit {
            win,
            node,
            old: cur,
            mode: EditMode::ReplyEdit,
            editor,
            _sub,
        });
        // The reply is drawn whole while it is edited (`UiState::reply_editing`).
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        self.sync(cx);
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
            .is_some_and(|e| e.editor.read(cx).focus.is_focused(window))
    }

    /// An arrow of the pill under message `item` of `win`: show the version beside the shown one,
    /// unless that window's turn runs (then the status line says to wait). When the window is the
    /// selected one, its selection moves to the newly shown chain's tip, so the next prompt
    /// continues the version on screen.
    pub(crate) fn step_version(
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
        if hit == AttemptsHit::Open {
            return self.pull_version(win, item, cx);
        }
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&user) = (l.attempt_node.get(&(win, item))).or(l.node_of_item.get(&(win, item)))
        else {
            return;
        };
        let docks = l.docks.clone();
        let flipped = match l
            .ui
            .flip_version(&l.model.nodes, user, hit, running, &docks)
        {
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
