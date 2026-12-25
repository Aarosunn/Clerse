use std::collections::{HashMap, HashSet};

use clerse_protocol::{NodeId, NodeStatus, ProjectId};
use serde::{Deserialize, Serialize};

use super::files::Files;
use crate::canvas::scene::WinId;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub text: String,
    #[serde(default, skip_serializing_if = "Files::is_empty")]
    pub files: Files,
}

impl From<String> for Message {
    fn from(text: String) -> Self {
        Self {
            text,
            files: Files::default(),
        }
    }
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Message {
            text: text.into(),
            files: Files::default(),
        }
    }
}

impl Message {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty()
    }

    pub fn whole(paragraphs: Vec<Message>) -> Message {
        let texts: Vec<&str> = paragraphs.iter().map(|m| m.text.as_str()).collect();
        let text = texts.join("\n\n");
        let mut files = Files::default();
        for m in paragraphs {
            files.append(m.files);
        }
        Message { text, files }
    }

    pub fn push_front(&mut self, other: Message) {
        self.text = Message::in_front(&other.text, &self.text);
        self.files.push_front(other.files);
    }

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
    stopped: HashSet<NodeId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub project: ProjectId,
    pub node: NodeId,
    pub until: Until,
    pub paragraphs: Vec<Message>,
    pub after_stop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    ReplyEnds,
    SendIsAnswered,
    MoreIsHeard,
    FilesAreRead,
}

pub enum Next {
    Wait,
    Follow(NodeId),
    GiveBack,
}

impl Held {
    pub fn whole(self) -> Message {
        Message::whole(self.paragraphs)
    }

    fn next_turn(&mut self) -> Vec<Message> {
        let is_command = |m: &Message| crate::chat::slash::is_command(&m.text);
        let until = match self.paragraphs.iter().position(is_command) {
            Some(0) => 1,
            Some(command) => command,
            None => self.paragraphs.len(),
        };
        let all_read = self.paragraphs.iter().take_while(|m| m.files.all_read());
        let until = until.min(all_read.count());
        self.paragraphs.drain(..until).collect()
    }

    fn is_over(&self, reply: Option<NodeStatus>, known: bool) -> bool {
        match (self.until, reply) {
            (Until::ReplyEnds | Until::FilesAreRead, None) => known,
            (Until::ReplyEnds, Some(status)) => status != NodeStatus::Streaming,
            (Until::FilesAreRead, Some(_)) => true,
            (Until::SendIsAnswered | Until::MoreIsHeard, _) => false,
        }
    }

    fn may_go(&self, reply: Option<NodeStatus>) -> bool {
        match (self.until, reply) {
            (_, None) => false,
            (Until::FilesAreRead, _) | (_, Some(NodeStatus::Done)) => true,
            (_, Some(_)) => self.after_stop,
        }
    }

    fn next_is_read(&self) -> bool {
        self.paragraphs.first().is_some_and(|m| m.files.all_read())
    }
}

impl Queue {
    pub fn hold(
        &mut self,
        win: WinId,
        project: ProjectId,
        node: NodeId,
        message: impl Into<Message>,
    ) {
        self.hold_until(win, project, (node, Until::ReplyEnds), message);
    }

    pub fn hold_until(
        &mut self,
        win: WinId,
        project: ProjectId,
        (node, until): (NodeId, Until),
        message: impl Into<Message>,
    ) {
        let held = self.held.entry(win).or_insert(Held {
            project,
            node,
            until,
            paragraphs: vec![],
            after_stop: self.stopped.contains(&node),
        });
        let Message { text, files } = message.into();
        let text = text.trim().to_string();
        held.paragraphs.push(Message { text, files });
    }

    pub fn went_on(&mut self, win: WinId, project: ProjectId, node: NodeId, message: Message) {
        let after = self.clear(win).map_or(vec![], |h| h.paragraphs);
        for message in std::iter::once(message).chain(after) {
            self.hold_until(win, project, (node, Until::MoreIsHeard), message);
        }
    }

    pub fn waits(&self, win: WinId) -> Option<(NodeId, Until)> {
        self.held.get(&win).map(|h| (h.node, h.until))
    }

    pub fn settle(&mut self) -> Vec<(WinId, Message, String)> {
        let mut refused = vec![];
        for (&win, held) in &mut self.held {
            let reports = held.paragraphs.iter_mut().map(|m| m.files.settle());
            let all: Vec<_> = reports.filter_map(|r| r?.refusal()).collect();
            refused.extend(all.into_iter().next().map(|why| (win, why)));
        }
        (refused.into_iter())
            .filter_map(|(win, why)| Some((win, self.take(win)?, why)))
            .collect()
    }

    pub fn follow(&mut self, next: impl Fn(&Held) -> Next) -> Vec<(WinId, Message)> {
        let mut back = vec![];
        for (&win, held) in &mut self.held {
            match next(held) {
                Next::Wait => {}
                Next::Follow(node) => {
                    (held.node, held.until, held.after_stop) = (node, Until::ReplyEnds, false);
                }
                Next::GiveBack => back.push(win),
            }
        }
        (back.into_iter())
            .filter_map(|win| Some((win, self.take(win)?)))
            .collect()
    }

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

    pub fn all(&self) -> impl Iterator<Item = (WinId, &Held)> {
        self.held.iter().map(|(win, held)| (*win, held))
    }

    pub fn hold_again(&mut self, win: WinId, held: Held) {
        if held.after_stop {
            self.stopped.insert(held.node);
        }
        for message in held.paragraphs {
            self.hold_until(win, held.project, (held.node, held.until), message);
        }
    }

    pub fn paragraphs(&self, win: WinId) -> Vec<String> {
        let held = self.held.get(&win);
        held.map_or_else(Vec::new, |h| {
            h.paragraphs.iter().map(|m| m.text.clone()).collect()
        })
    }

    pub fn take(&mut self, win: WinId) -> Option<Message> {
        self.clear(win).map(Held::whole)
    }

    pub fn clear(&mut self, win: WinId) -> Option<Held> {
        self.held.remove(&win)
    }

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

    pub fn pop_last(&mut self, win: WinId) -> Option<Message> {
        let h = self.held.get_mut(&win)?;
        let last = h.paragraphs.pop()?;
        if h.paragraphs.is_empty() {
            self.held.remove(&win);
        }
        Some(last)
    }

    pub fn ended(
        &mut self,
        status: impl Fn(NodeId) -> Option<NodeStatus>,
        known: impl Fn(ProjectId) -> bool,
    ) -> Vec<(WinId, NodeId, Message, bool)> {
        let wins: Vec<WinId> = (self.held.iter())
            .filter(|(_, h)| h.is_over(status(h.node), known(h.project)))
            .filter(|(_, h)| h.next_is_read() || !h.may_go(status(h.node)))
            .map(|(w, _)| *w)
            .collect();
        self.stopped
            .retain(|n| status(*n) == Some(NodeStatus::Streaming));
        wins.into_iter()
            .filter_map(|w| {
                let mut held = self.clear(w)?;
                let node = held.node;
                let send = held.may_go(status(node));
                if !send {
                    return Some((w, node, held.whole(), send));
                }
                let next = Message::whole(held.next_turn());
                if !held.paragraphs.is_empty() {
                    (held.until, held.after_stop) = (Until::SendIsAnswered, false);
                    self.held.insert(w, held);
                }
                Some((w, node, next, send))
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
    fn a_command_is_a_turn_of_its_own_and_what_is_behind_it_waits_for_its_reply() {
        let mut q = Queue::default();
        let all = [
            "a",
            "/home/me is a path",
            "/compact",
            "/model opus",
            "b",
            "c",
        ];
        for text in all {
            q.hold(1, 1, 7, text);
        }
        let mut turns = vec![];
        for reply in 7..11 {
            let ended = q.ended(|_| Some(NodeStatus::Done), |_| true);
            turns.extend(
                ended
                    .into_iter()
                    .map(|(_, node, m, send)| (node, m.text, send)),
            );
            assert!(q.ended(|_| Some(NodeStatus::Done), |_| true).is_empty());
            assert!(q.follow(|_| Next::Follow(reply + 1)).is_empty());
        }
        let turn = |node, text: &str| (node, text.to_owned(), true);
        let first = "a\n\n/home/me is a path";
        let want = [
            turn(7, first),
            turn(8, "/compact"),
            turn(9, "/model opus"),
            turn(10, "b\n\nc"),
        ];
        assert_eq!(turns, want);
        assert_eq!(q.waits(1), None);
    }

    #[test]
    fn a_command_that_is_not_sent_comes_back_with_all_the_rest() {
        let mut q = Queue::default();
        q.hold(1, 1, 7, "/compact");
        q.hold(1, 1, 7, "b");
        let back = q.ended(|_| Some(NodeStatus::Error), |_| true);
        assert_eq!(back, [(1, 7, "/compact\n\nb".into(), false)]);
        assert_eq!(q.waits(1), None);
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
