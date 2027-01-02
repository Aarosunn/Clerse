//! ADR 0024: retry, edit and branch under a message of yours, and its `‹ n/N ›`.

use super::*;
use crate::chat::note_editor::{NoteEditor, NoteEvent};
use crate::chat::queue::Message;
use crate::chat::window::message_field;
use clerse_theme::components::{AttemptsHit, BrokenFormula, EditEnd, EditMode, FormulaFix, Tone};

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
    pub(super) fn editable(&self, node: NodeId, mode: EditMode) -> Option<String> {
        match mode {
            EditMode::Ask => self.model.message(node).map(|n| n.content.text.clone()),
            EditMode::ReplyEdit => self.reply_text(node),
        }
    }

    fn reply_text(&self, node: NodeId) -> Option<String> {
        let n = (self.model.message(node))
            .filter(|n| n.role == clerse_protocol::Role::Assistant)
            .filter(|n| n.status != clerse_protocol::NodeStatus::Streaming)?;
        Some(super::versions::reply_text(n, &self.ui.reply_show_orig))
    }
}

impl Workbench {
    fn one_turn_at_a_time(&mut self, win: WinId, after: &str, cx: &mut Context<Self>) -> bool {
        let runs = self.running_reply(win).is_some();
        if runs && let Some(l) = self.live_mut() {
            l.model.status = format!("one turn at a time: {after} once this answer finishes");
            l.dirty = true;
            cx.notify();
        }
        runs
    }

    pub(crate) fn retry_message(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let node = |l: &Live| l.node_of_item.get(&(win, item)).copied();
        if let Some(node) = self.live_ref().and_then(node) {
            self.retry_node(win, node, cx);
        }
    }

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

    pub(super) fn retry_node(&mut self, win: WinId, node: NodeId, cx: &mut Context<Self>) {
        if self.one_turn_at_a_time(win, "retry", cx) {
            return;
        }
        self.ask_again(win, node, |m| m.retry(node));
        cx.notify();
    }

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
            NoteEvent::Blurred => {}
            NoteEvent::Edited => t.kept.changed = true,
        });
        if back.is_none() {
            window.focus(&editor.read(cx).focus.clone(), cx);
        }
        self.msg_edit = Some(MsgEdit {
            win,
            node,
            old,
            mode,
            editor,
            _sub,
        });
        if mode == EditMode::ReplyEdit
            && let Some(l) = self.live_mut()
        {
            l.dirty = true;
        }
        self.sync(cx);
    }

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

    pub(super) fn item_to_edit(&self, win: WinId, node: NodeId) -> Option<usize> {
        let l = self.live_ref()?;
        let w = self.scene.windows.iter().find(|w| w.id == win)?;
        let Body::Thread { items, .. } = &w.body else {
            return None;
        };
        (0..items.len()).rev().find(|&i| {
            matches!(items[i], Item::User { .. } | Item::Assistant { .. })
                && l.node_of_item.get(&(win, i)) == Some(&node)
        })
    }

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

    pub(crate) fn branch_from(
        &mut self,
        win: WinId,
        item: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.live_ref().map_or(win, |l| l.line_in(win));
        let options = self.controls.options(line);
        self.arriving = None;
        self.with_live(window, cx, |l| {
            if let Some(&node) = l.node_of_item.get(&(win, item)) {
                let calls = l.model.branch_beside(node, options);
                l.send_all(calls);
                l.dirty = true;
            }
        });
    }

    pub(super) fn sees_also_open(&self, cx: &App) -> bool {
        let win = self.input_win.and_then(|win| self.windows.get(&win));
        let status = win.and_then(|w| w.read(cx).status.as_ref());
        !self.slash.shows() && status.is_some_and(|(_, tone)| *tone == Tone::AlsoOpen)
    }

    pub(crate) fn branch_here(
        &mut self,
        line: WinId,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = self.controls.options(line);
        let goes = !text.trim().is_empty() && !self.box_waits_for_files();
        let Some(l) = self.live_mut() else { return };
        let calls = match l.last_reply(line, |s| s != clerse_protocol::NodeStatus::Streaming) {
            Some(reply) => l.model.branch_at(reply, options),
            None => {
                (l.model).notice("cannot branch before the first reply is finished".into());
                vec![]
            }
        };
        let m = &mut l.model;
        let Some(new) = m.coming.typing_mut().filter(|_| !calls.is_empty()) else {
            self.give_words(line, text.as_str().into(), None, cx);
            return self.with_live(window, cx, |l| l.dirty = true);
        };
        let files = std::mem::take(&mut m.attachments);
        let message = Message { text, files };
        if goes {
            new.sent.push(message);
        } else {
            let new = new.line;
            let (to, project) = (Some(new), self.workspace);
            self.box_becomes(line, project, BoxAt { line: to, project });
            self.drafts.insert(new, message);
        }
        self.with_live(window, cx, |l| l.send_all(calls));
        self.keep_now(cx);
    }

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

    pub(crate) fn click_formula(
        &mut self,
        win: WinId,
        item: usize,
        broken: &BrokenFormula,
        cx: &mut Context<Self>,
    ) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&node) = l.node_of_item.get(&(win, item)) else {
            return;
        };
        let of = (node, broken.source.to_string());
        let was_written = l.ui.formulas_as_written.remove(&of);
        if let Some(FormulaFix::Fixed { .. }) = l.model.formula_fix(node, &broken.source) {
            if !was_written {
                l.ui.formulas_as_written.insert(of);
            }
        } else {
            let calls = l.model.ask_formula_fix(node, broken);
            l.send_all(calls);
        }
        l.dirty = true;
        cx.notify();
    }

    pub(crate) fn msg_edit_focused(&self, window: &Window, cx: &App) -> bool {
        self.msg_edit
            .as_ref()
            .is_some_and(|e| e.focused(window, cx))
    }

    pub(crate) fn step_version(
        &mut self,
        win: WinId,
        item: usize,
        k: usize,
        hit: AttemptsHit,
        cx: &mut Context<Self>,
    ) {
        let running = self.running_reply(win);
        let selected = self.scene.selected == Some(win);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(&on) = l.counters_of.get(&(win, item)).and_then(|c| c.get(k)) else {
            return;
        };
        let flipped = l.ui.flip_version(on, hit, running.is_some(), &l.docks);
        let (line, about) = match flipped {
            Ok(None) => return,
            Err(refused) => (refused.into(), running),
            Ok(Some(None)) => ("the chat's own line".into(), Some(on)),
            Ok(Some(Some(head))) => {
                if let Some(text) = self.drafts.get(&(head as WinId)).map(|d| &d.text) {
                    l.ui.unsent.insert(head, text.trim().into());
                }
                let n = l.model.nodes.iter().find(|n| n.id == head);
                let name = n.map_or_default(crate::derive::branch_name);
                let line = format!("the branch \u{201c}{name}\u{201d}: what you type goes to it");
                (line, Some(head))
            }
        };
        l.model.status = line;
        l.model.scope_status(about);
        l.dirty = true;
        if flipped.is_ok() {
            self.refresh(cx);
            if selected {
                self.click_window(win, None, cx);
            }
        }
        cx.notify();
    }
}
