//! The background shells in the model (`chat::shells::Book`), and the question asked before a
//! branch with running shells is deleted.

use super::*;
use crate::chat::shells::Output;
use clerse_protocol::{Shell, ShellId, ShellStatus};

/// Shells still run in the branch it deletes, and nothing stops them by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellAsk {
    pub shells: Vec<ShellId>,
    /// An undo, not a redo.
    pub back: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellAnswer {
    Stop,
    Leave,
    Cancel,
}

impl Model {
    pub fn shells_of(&self, root: NodeId) -> &[Shell] {
        self.shells.of(root)
    }

    pub fn shells_by_reply(&self) -> HashMap<NodeId, Vec<&Shell>> {
        let mut by: HashMap<NodeId, Vec<&Shell>> = HashMap::new();
        for s in self.shells.all() {
            by.entry(s.parent_node_id).or_default().push(s);
        }
        by
    }

    pub fn shell(&self, id: ShellId) -> Option<&Shell> {
        self.shells.find(id)
    }

    pub fn shell_of_call(&self, node: NodeId, call: &str) -> Option<&Shell> {
        (self.shells.all()).find(|s| s.parent_node_id == node && s.tool_call_id == call)
    }

    pub fn shell_output(&self, id: ShellId) -> Option<&Output> {
        self.shells.output(id)
    }

    /// It failed, and its tab was not shown since.
    pub fn shell_unseen(&self, s: &Shell) -> bool {
        s.status == ShellStatus::Failed && !self.shells.seen(s.id)
    }

    /// A node says so, or will once its turn begins.
    pub fn shell_told_by_user(&self, s: &Shell) -> bool {
        let node = |n: &Node| n.content.shell_id == Some(s.id);
        s.told && (self.shells.told_here(s.id) || self.nodes.iter().any(node))
    }

    /// True until the accounts are known.
    pub fn has_shells(&self, node: NodeId) -> bool {
        self.account_of(node).is_none_or(|a| a.capabilities.shells)
    }

    pub fn shells_request(&mut self, win: NodeId) -> Option<Call> {
        let root = self.root_of(win)?;
        self.shells.request(root, self.listens())
    }

    /// `open`: shells with a tab; the output of those of `shown` is read on.
    pub fn shells_shown(&mut self, open: &[ShellId], shown: &[ShellId]) -> Vec<Call> {
        self.shells.keep_output(open);
        for &id in shown {
            self.shells.look(id);
        }
        let first: Vec<ShellId> = (shown.iter().copied())
            .filter(|&id| !self.shells.follows(id))
            .collect();
        self.shells_read(&first)
    }

    pub fn shells_read(&mut self, shown: &[ShellId]) -> Vec<Call> {
        let connected = self.connected;
        (shown.iter())
            .filter_map(|&id| self.shells.output_request(id, connected))
            .collect()
    }

    pub fn stop_shell(&mut self, id: ShellId) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let known = (self.shell(id)).or(self.running_shells.iter().find(|s| s.id == id));
        if let Some(s) = known {
            self.status = format!("stopping {}", crate::derive::command_line(s));
        }
        vec![Call::ShellStop { shell_id: id }]
    }

    pub fn tell_shell(&mut self, id: ShellId) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        self.shells.tell(id);
        vec![Call::ShellTell { shell_id: id }]
    }

    /// No event tells of other projects' shells, so the Hub's page asks.
    pub fn wants_running_shells(&self) -> bool {
        use crate::hub::live::Layer;
        use crate::hub::model::Section;
        self.connected
            && self.view == View::Menu
            && self.menu.layer == Layer::Settings
            && self.menu.sheet.section == Section::Daemon
    }

    fn shells_deleted_by(&self, calls: &[Call]) -> Vec<ShellId> {
        let gone: Vec<NodeId> = (calls.iter())
            .filter_map(|c| match c {
                Call::NodeDelete { node_id } => Some(*node_id),
                _ => None,
            })
            .collect();
        if gone.is_empty() {
            return vec![];
        }
        let inside = |mut at: NodeId| loop {
            if gone.contains(&at) {
                return true;
            }
            match self.index_of(at).and_then(|i| self.nodes[i].parent_id) {
                Some(p) => at = p,
                None => return false,
            }
        };
        (self.shells.all())
            .filter(|s| s.status == ShellStatus::Running && inside(s.parent_node_id))
            .map(|s| s.id)
            .collect()
    }

    /// Then the step waits for [`Self::answer_shells`].
    pub(super) fn asks_about_shells(&mut self, calls: &[Call], back: bool) -> bool {
        let shells = self.shells_deleted_by(calls);
        let asks = !shells.is_empty();
        self.shell_ask = asks.then_some(ShellAsk { shells, back });
        asks
    }

    pub fn answer_shells(&mut self, answer: ShellAnswer) -> Vec<Call> {
        let Some(ask) = self.shell_ask.take() else {
            return vec![];
        };
        if answer == ShellAnswer::Cancel {
            return vec![];
        }
        let step = self.step_now(ask.back);
        if step.is_empty() || answer == ShellAnswer::Leave {
            return step;
        }
        let stop = ask
            .shells
            .iter()
            .map(|&id| Call::ShellStop { shell_id: id });
        stop.chain(step).collect()
    }
}
