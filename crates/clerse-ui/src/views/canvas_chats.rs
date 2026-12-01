//! Chats on the canvas (V010-SPEC 2, 3, 6): a chat window's x closes the chat (off the canvas,
//! kept in the Hub), a branch window's bin deletes the branch. No confirm: `u` takes either back
//! (the model records them, `Model::close_chat` / `delete_branch`). A child module of the
//! workbench.

use clerse_protocol::NodeId;
use gpui::{Context, Window};

use super::Workbench;
use crate::scene::WinId;

impl Workbench {
    /// The x / bin of thread window `id` (its head node).
    pub(super) fn close_window(&mut self, id: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| {
            let m = &mut l.model;
            let node = id as NodeId;
            let root_of = |mut n: NodeId| {
                while let Some(p) = m.nodes.iter().find(|x| x.id == n).and_then(|x| x.parent_id) {
                    n = p;
                }
                n
            };
            let is_chat = m
                .nodes
                .iter()
                .any(|n| n.id == node && n.parent_id.is_none());
            let calls = if is_chat {
                // The selection moves to the chat before it, so something stays selected.
                if m.selected.map(root_of) == Some(node) && m.chat_roots().len() > 1 {
                    m.cycle_chat(-1);
                }
                m.close_chat(node)
            } else {
                // `node_deleted` moves a selection inside the branch to its parent.
                m.delete_branch(node)
            };
            l.send_all(calls);
            l.dirty = true;
        });
        cx.notify();
    }
}
