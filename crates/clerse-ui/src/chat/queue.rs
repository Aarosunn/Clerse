//! Messages held while a window's turn runs (the queue tray). Per window, in memory only: the
//! daemon takes one turn at a time, so a send during a turn waits here until the turn ends.

use std::collections::HashMap;

use clerse_protocol::{NodeId, NodeStatus};

use crate::canvas::scene::WinId;

#[derive(Default)]
pub struct Queue {
    /// Per window: the streaming reply being waited on, and the held paragraphs, oldest first.
    held: HashMap<WinId, (NodeId, Vec<String>)>,
}

impl Queue {
    /// Hold `text` for `win` until `node` (its running reply) ends. Later sends add a paragraph.
    pub fn hold(&mut self, win: WinId, node: NodeId, text: &str) {
        self.held
            .entry(win)
            .or_insert((node, vec![]))
            .1
            .push(text.trim().to_string());
    }

    pub fn paragraphs(&self, win: WinId) -> &[String] {
        self.held.get(&win).map_or(&[], |h| &h.1)
    }

    /// Take everything held for `win` as one text (paragraphs split by a blank line).
    pub fn take(&mut self, win: WinId) -> Option<String> {
        self.held.remove(&win).map(|h| h.1.join("\n\n"))
    }

    /// Pop the most recently queued paragraph for `win` (M70: Up in an empty box edits the last queued).
    pub fn pop_last(&mut self, win: WinId) -> Option<String> {
        let h = self.held.get_mut(&win)?;
        let last = h.1.pop()?;
        if h.1.is_empty() {
            self.held.remove(&win);
        }
        Some(last)
    }

    /// Remove the held paragraph `i` (the tray's x on a line); the last one empties the window.
    pub fn remove(&mut self, win: WinId, i: usize) {
        if let Some(h) = self.held.get_mut(&win) {
            if i < h.1.len() {
                h.1.remove(i);
            }
            if h.1.is_empty() {
                self.held.remove(&win);
            }
        }
    }

    /// Windows whose awaited reply is no longer streaming: `(win, node, text, done)`, taken out
    /// of the queue. `done` is true only for a reply that finished normally (not stopped, not
    /// failed, not gone).
    pub fn ended(
        &mut self,
        status: impl Fn(NodeId) -> Option<NodeStatus>,
    ) -> Vec<(WinId, NodeId, String, bool)> {
        let wins: Vec<WinId> = (self.held.iter())
            .filter(|(_, (n, _))| status(*n) != Some(NodeStatus::Streaming))
            .map(|(w, _)| *w)
            .collect();
        wins.into_iter()
            .filter_map(|w| {
                let node = self.held[&w].0;
                let done = status(node) == Some(NodeStatus::Done);
                self.take(w).map(|t| (w, node, t, done))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_append_as_paragraphs_and_take_joins_them() {
        let mut q = Queue::default();
        q.hold(1, 7, " first ");
        q.hold(1, 7, "second");
        assert_eq!(q.paragraphs(1), ["first", "second"]);
        assert_eq!(q.take(1).as_deref(), Some("first\n\nsecond"));
        assert!(q.paragraphs(1).is_empty());
    }

    #[test]
    fn remove_drops_one_line_and_the_last_one_empties_the_window() {
        let mut q = Queue::default();
        q.hold(1, 7, "a");
        q.hold(1, 7, "b");
        q.remove(1, 0);
        assert_eq!(q.paragraphs(1), ["b"]);
        q.remove(1, 0);
        assert!(q.take(1).is_none());
    }

    #[test]
    fn nothing_leaves_while_the_reply_streams() {
        let mut q = Queue::default();
        q.hold(1, 7, "a");
        assert!(q.ended(|_| Some(NodeStatus::Streaming)).is_empty());
        assert_eq!(q.paragraphs(1), ["a"]);
    }

    #[test]
    fn done_is_sent_and_error_or_gone_is_not() {
        for (st, done) in [
            (Some(NodeStatus::Done), true),
            (Some(NodeStatus::Error), false),
            (None, false),
        ] {
            let mut q = Queue::default();
            q.hold(1, 7, "a");
            assert_eq!(q.ended(|_| st), vec![(1, 7, "a".to_string(), done)]);
            assert!(q.paragraphs(1).is_empty());
        }
    }

    #[test]
    fn windows_are_independent() {
        let mut q = Queue::default();
        q.hold(1, 7, "a");
        q.hold(2, 8, "b");
        let out = q.ended(|n| {
            Some(if n == 7 {
                NodeStatus::Done
            } else {
                NodeStatus::Streaming
            })
        });
        assert_eq!(out, vec![(1, 7, "a".to_string(), true)]);
        assert_eq!(q.paragraphs(2), ["b"]);
    }

    #[test]
    fn pop_last_edits_only_the_last_queued_paragraph() {
        let mut q = Queue::default();
        q.hold(1, 7, "first");
        q.hold(1, 7, "second");
        assert_eq!(q.pop_last(1).as_deref(), Some("second"));
        assert_eq!(q.paragraphs(1), ["first"]);
        assert_eq!(q.pop_last(1).as_deref(), Some("first"));
        assert!(q.paragraphs(1).is_empty());
        assert_eq!(q.pop_last(1), None);
    }
}
