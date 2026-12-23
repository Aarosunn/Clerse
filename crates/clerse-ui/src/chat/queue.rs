//! Messages held while a window's turn runs (the queue tray), per window: the daemon takes one turn
//! at a time, so a send during a turn waits here until the turn ends. The daemon knows nothing of
//! them; `app::unsent` keeps them over the end of the app.

use std::collections::{HashMap, HashSet};

use clerse_protocol::{AttachmentInput, NodeId, NodeStatus, ProjectId};
use serde::{Deserialize, Serialize};

use crate::canvas::scene::WinId;

/// A message that is not sent yet, or was not: its text and the files on it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<AttachmentInput>,
}

impl From<String> for Message {
    fn from(text: String) -> Self {
        Self {
            text,
            files: vec![],
        }
    }
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Message {
            text: text.into(),
            files: vec![],
        }
    }
}

impl Message {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty()
    }

    /// Several as one, split by a blank line, with all their files.
    pub fn whole(paragraphs: Vec<Message>) -> Message {
        let texts: Vec<&str> = paragraphs.iter().map(|m| m.text.as_str()).collect();
        Message {
            text: texts.join("\n\n"),
            files: paragraphs.into_iter().flat_map(|m| m.files).collect(),
        }
    }

    /// Put `other` in front, its files too.
    pub fn push_front(&mut self, other: Message) {
        self.text = Message::in_front(&other.text, &self.text);
        self.files.splice(0..0, other.files);
    }

    /// `text` in front of what is `typed`, as a paragraph of its own (artifact `queueBack`).
    pub fn in_front(text: &str, typed: &str) -> String {
        match (text.is_empty(), typed.trim().is_empty()) {
            (true, _) => typed.into(),
            (_, true) => text.into(),
            _ => format!("{text}\n\n{typed}"),
        }
    }
}

#[derive(Default)]
pub struct Queue {
    held: HashMap<WinId, Held>,
    /// Streaming replies the user told to stop. The stop takes a moment, and what is sent
    /// meanwhile is meant for after it.
    stopped: HashSet<NodeId>,
}

/// What one window holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub project: ProjectId,
    /// The streaming reply being waited on.
    pub node: NodeId,
    /// Oldest first.
    pub paragraphs: Vec<Message>,
    /// Held after the stop: sent however the reply ends.
    pub after_stop: bool,
}

impl Held {
    /// All of it as one message, paragraphs split by a blank line, with all their files.
    pub fn whole(self) -> Message {
        Message::whole(self.paragraphs)
    }
}

impl Queue {
    /// Hold `message` for `win` until `node` (its running reply, in `project`) ends. Later sends add a
    /// paragraph.
    pub fn hold(
        &mut self,
        win: WinId,
        project: ProjectId,
        node: NodeId,
        message: impl Into<Message>,
    ) {
        let held = self.held.entry(win).or_insert(Held {
            project,
            node,
            paragraphs: vec![],
            after_stop: self.stopped.contains(&node),
        });
        let Message { text, files } = message.into();
        let text = text.trim().to_string();
        held.paragraphs.push(Message { text, files });
    }

    /// The user stopped `node`: what waited for its normal end leaves the queue, `(win, message)`.
    /// What is held from now on goes out once the turn is over.
    pub fn stop(&mut self, node: NodeId) -> Vec<(WinId, Message)> {
        self.stopped.insert(node);
        let wins: Vec<WinId> = (self.held.iter())
            .filter(|(_, h)| h.node == node)
            .map(|(w, _)| *w)
            .collect();
        (wins.into_iter())
            .filter_map(|w| self.take(w).map(|t| (w, t)))
            .collect()
    }

    /// Everything held, with the window it waits in.
    pub fn all(&self) -> impl Iterator<Item = (WinId, &Held)> {
        self.held.iter().map(|(win, held)| (*win, held))
    }

    /// What an app that ended had held for `win`.
    pub fn hold_again(&mut self, win: WinId, held: Held) {
        if held.after_stop {
            self.stopped.insert(held.node);
        }
        for message in held.paragraphs {
            self.hold(win, held.project, held.node, message);
        }
    }

    /// The texts held for `win`, oldest first.
    pub fn paragraphs(&self, win: WinId) -> Vec<String> {
        let held = self.held.get(&win);
        held.map_or_else(Vec::new, |h| {
            h.paragraphs.iter().map(|m| m.text.clone()).collect()
        })
    }

    /// Take everything held for `win` as one message.
    pub fn take(&mut self, win: WinId) -> Option<Message> {
        self.clear(win).map(Held::whole)
    }

    /// Take everything held for `win` as it is.
    pub fn clear(&mut self, win: WinId) -> Option<Held> {
        self.held.remove(&win)
    }

    /// Put `was` back in front of what `win` holds by now. False: its reply was stopped since, and
    /// what waited for its end does not go out.
    pub fn put_back(&mut self, win: WinId, was: Held) -> bool {
        if self.stopped.contains(&was.node) && !was.after_stop {
            return false;
        }
        let since = self.clear(win);
        for held in std::iter::once(was).chain(since) {
            self.hold_again(win, held);
        }
        true
    }

    /// Take `was` away again, if it still stands in front of the queue of `win`.
    pub fn clear_again(&mut self, win: WinId, was: &Held) -> bool {
        let Some(h) = self.held.get_mut(&win) else {
            return false;
        };
        if !h.paragraphs.starts_with(&was.paragraphs) {
            return false;
        }
        h.paragraphs.drain(..was.paragraphs.len());
        if h.paragraphs.is_empty() {
            self.held.remove(&win);
        }
        true
    }

    /// Pop the most recently queued paragraph for `win` (M70: Up in an empty box edits the last queued).
    pub fn pop_last(&mut self, win: WinId) -> Option<Message> {
        let h = self.held.get_mut(&win)?;
        let last = h.paragraphs.pop()?;
        if h.paragraphs.is_empty() {
            self.held.remove(&win);
        }
        Some(last)
    }

    /// Remove the held paragraph `i` (the tray's x on a line); the last one empties the window.
    pub fn remove(&mut self, win: WinId, i: usize) {
        if let Some(h) = self.held.get_mut(&win) {
            if i < h.paragraphs.len() {
                h.paragraphs.remove(i);
            }
            if h.paragraphs.is_empty() {
                self.held.remove(&win);
            }
        }
    }

    /// Windows whose awaited reply is no longer streaming: `(win, node, message, send)`, taken out
    /// of the queue. `send` is true for a reply that finished normally, and for one the user had
    /// stopped before the text was held; not for one that failed or is gone. A reply `status` does not know is gone only if `known` says that its
    /// workspace is loaded; else nothing is known of it, and its text waits.
    pub fn ended(
        &mut self,
        status: impl Fn(NodeId) -> Option<NodeStatus>,
        known: impl Fn(ProjectId) -> bool,
    ) -> Vec<(WinId, NodeId, Message, bool)> {
        let wins: Vec<WinId> = (self.held.iter())
            .filter(|(_, h)| match status(h.node) {
                Some(s) => s != NodeStatus::Streaming,
                None => known(h.project),
            })
            .map(|(w, _)| *w)
            .collect();
        self.stopped
            .retain(|n| status(*n) == Some(NodeStatus::Streaming));
        wins.into_iter()
            .filter_map(|w| {
                let Held {
                    node, after_stop, ..
                } = self.held[&w];
                let send = match status(node) {
                    Some(NodeStatus::Done) => true,
                    Some(_) => after_stop,
                    None => false,
                };
                self.take(w).map(|t| (w, node, t, send))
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
        q.hold(1, 1, 7, " first ");
        q.hold(1, 1, 7, "second");
        assert_eq!(q.paragraphs(1), ["first", "second"]);
        assert_eq!(q.take(1), Some("first\n\nsecond".into()));
        assert!(q.paragraphs(1).is_empty());
    }

    #[test]
    fn remove_drops_one_line_and_the_last_one_empties_the_window() {
        let mut q = Queue::default();
        q.hold(1, 1, 7, "a");
        q.hold(1, 1, 7, "b");
        q.remove(1, 0);
        assert_eq!(q.paragraphs(1), ["b"]);
        q.remove(1, 0);
        assert!(q.take(1).is_none());
    }

    #[test]
    fn nothing_leaves_while_the_reply_streams() {
        let mut q = Queue::default();
        q.hold(1, 1, 7, "a");
        assert!(
            q.ended(|_| Some(NodeStatus::Streaming), |_| true)
                .is_empty()
        );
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
            q.hold(1, 1, 7, "a");
            assert_eq!(q.ended(|_| st, |_| true), vec![(1, 7, "a".into(), done)]);
            assert!(q.paragraphs(1).is_empty());
        }
    }

    #[test]
    fn a_reply_of_a_workspace_that_is_not_loaded_is_waited_for() {
        let mut q = Queue::default();
        q.hold(1, 1, 7, "a");
        assert!(q.ended(|_| None, |project| project == 2).is_empty());
        assert_eq!(q.paragraphs(1), ["a"]);
    }

    #[test]
    fn a_stop_gives_back_what_was_held_before_it_and_sends_what_came_after() {
        let streams = |_| Some(NodeStatus::Streaming);
        let failed = |_| Some(NodeStatus::Error);
        let mut q = Queue::default();
        q.hold(1, 1, 7, "before");
        q.hold(2, 1, 8, "other");
        assert_eq!(q.stop(7), [(1, "before".into())]);
        assert_eq!(q.paragraphs(2), ["other"]);
        q.take(2);
        q.hold(1, 1, 7, "after");
        assert!(q.ended(streams, |_| true).is_empty());
        assert_eq!(q.ended(failed, |_| true), [(1, 7, "after".into(), true)]);
        // The stop is over with its turn; a reply that is gone has nothing to send to.
        q.hold(1, 1, 7, "later");
        assert_eq!(q.ended(failed, |_| true), [(1, 7, "later".into(), false)]);
        q.stop(7);
        q.hold(1, 1, 7, "gone");
        assert_eq!(q.ended(|_| None, |_| true), [(1, 7, "gone".into(), false)]);
    }

    #[test]
    fn windows_are_independent() {
        let mut q = Queue::default();
        q.hold(1, 1, 7, "a");
        q.hold(2, 1, 8, "b");
        let status = |n| match n {
            7 => Some(NodeStatus::Done),
            _ => Some(NodeStatus::Streaming),
        };
        let out = q.ended(status, |_| true);
        assert_eq!(out, vec![(1, 7, "a".into(), true)]);
        assert_eq!(q.paragraphs(2), ["b"]);
    }

    #[test]
    fn pop_last_edits_only_the_last_queued_paragraph() {
        let mut q = Queue::default();
        q.hold(1, 1, 7, "first");
        q.hold(1, 1, 7, "second");
        assert_eq!(q.pop_last(1), Some("second".into()));
        assert_eq!(q.paragraphs(1), ["first"]);
        assert_eq!(q.pop_last(1), Some("first".into()));
        assert!(q.paragraphs(1).is_empty());
        assert_eq!(q.pop_last(1), None);
    }
}
