//! A permission mode the user picked comes before the message it was picked for. No turn leaves
//! while its chat's `chat.set_mode` is unanswered; when that fails, the message goes back into the
//! text box instead of running in the mode the chat had.

use clerse_protocol::{
    AccountId, AttachmentInput, Call, Driver, Node, NodeId, NodeStatus, PermissionMode, ProjectId,
    TurnOptions,
};

use super::{Model, daemon::turn_from};
use crate::chat::window::PillClick;

/// A message typed in an empty project: sent once `branch.create` has made its chat.
#[derive(Debug, Clone)]
pub(super) struct FirstMessage {
    pub project: ProjectId,
    pub prompt: String,
    pub options: TurnOptions,
    pub attachments: Vec<AttachmentInput>,
}

/// A mode, and the account whose CLI it was picked for (`chat.set_mode`).
type Pick = (PermissionMode, Option<AccountId>);

#[derive(Debug, Clone, Default)]
pub(super) struct Picked {
    /// Picked in an empty project's window: for the chat its first message makes (`branch.create`
    /// has no field for one).
    first: Option<(ProjectId, Pick)>,
    /// Picked for a new chat (its root) and not set in the daemon yet: what its pill shows, and
    /// what is set before its next turn.
    due: std::collections::HashMap<NodeId, Pick>,
    /// The nodes named by each `chat.set_mode` on its way.
    asked: Vec<NodeId>,
    /// The turns that wait for one of those, at most one of a window, each with the node it was
    /// asked for: known also when the workspace is not loaded any more.
    held: Vec<(NodeId, Call)>,
}

impl Model {
    /// The mode the first chat of this (empty) project will get.
    pub fn first_mode(&self) -> PermissionMode {
        let of = (self.picked_mode.first).filter(|(p, _)| Some(*p) == self.project);
        of.map(|(_, (mode, _))| mode).unwrap_or_default()
    }

    /// The user picked `mode` in this (empty) project's window, for the CLI of `account`.
    pub fn set_first_mode(
        &mut self,
        _by: &PillClick,
        mode: PermissionMode,
        account: Option<AccountId>,
    ) {
        self.picked_mode.first = self.project.map(|p| (p, (mode, account)));
    }

    /// The first chat of this (empty) project will be in Auto.
    pub fn leave_first_bypass(&mut self) {
        self.picked_mode.first = None;
    }

    /// The mode of window `head`: the one picked for it that is still to be set, else the stored
    /// one (`auto` until the daemon says otherwise).
    pub fn permission_mode(&self, head: NodeId) -> PermissionMode {
        let due = self.picked_mode.due.get(&head).map(|&(mode, _)| mode);
        due.or_else(|| self.known_mode(head)).unwrap_or_default()
    }

    /// [`Self::permission_mode`] for a turn on `cli`: a Bypass picked for another CLI (in another
    /// app: here the pick of an account ends it) is none there.
    pub fn mode_on(&self, head: NodeId, cli: Driver) -> PermissionMode {
        let due = self.picked_mode.due.contains_key(&head);
        match self.modes.get(&head) {
            Some((PermissionMode::Bypass, Some(of))) if !due && *of != cli => PermissionMode::Auto,
            _ => self.permission_mode(head),
        }
    }

    /// The mode that the reply `tip` runs in and its account, while it runs: that of its start,
    /// whatever was picked since. `None` from a daemon that does not say it.
    pub fn runs_in(&self, tip: NodeId) -> Option<(PermissionMode, AccountId)> {
        let reply = (self.message(tip)).filter(|n| n.status == NodeStatus::Streaming)?;
        let asked = self.message(reply.parent_id?)?;
        Some((asked.content.permission_mode?, reply.account_id))
    }

    /// The user picked `mode` for the window of `node`, for the CLI of `account_id` (absent: of its
    /// last message). Its next turn waits for the answer.
    pub fn pick_mode(
        &mut self,
        _by: &PillClick,
        node_id: NodeId,
        mode: PermissionMode,
        account_id: Option<AccountId>,
    ) -> Vec<Call> {
        self.send_mode(node_id, mode, account_id)
    }

    /// The window of `node` goes to Auto without a pick: its next turn is another CLI's.
    pub fn leave_bypass(&mut self, node_id: NodeId) -> Vec<Call> {
        self.send_mode(node_id, PermissionMode::Auto, None)
    }

    /// The only place that sends a mode: a pick, Auto, or a pick that was still to be set.
    fn send_mode(
        &mut self,
        node_id: NodeId,
        mode: PermissionMode,
        account_id: Option<AccountId>,
    ) -> Vec<Call> {
        // What is still to be set is the newest: else a Bypass that was ended would be set after all
        // if this call is lost.
        let due = self.picked_mode.due.keys().copied();
        if let Some(head) = due.into_iter().find(|h| self.one_window(*h, node_id)) {
            self.picked_mode.due.insert(head, (mode, account_id));
        }
        self.picked_mode.asked.push(node_id);
        // A turn that waits for an older pick of this window waits for this one.
        let mut held = std::mem::take(&mut self.picked_mode.held);
        for (asked, _) in &mut held {
            if self.one_window(*asked, node_id) {
                *asked = node_id;
            }
        }
        self.picked_mode.held = held;
        vec![Call::ChatSetMode {
            node_id,
            mode,
            account_id,
        }]
    }

    /// Chat `id` is made for the first message of `project`, whatever else appeared there: the
    /// mode picked for that message is this chat's.
    pub(super) fn first_mode_to(&mut self, project: ProjectId, id: NodeId) {
        if let Some((_, pick)) = self.picked_mode.first.take_if(|(p, _)| *p == project)
            && pick.0 != PermissionMode::default()
        {
            self.picked_mode.due.insert(id, pick);
        }
    }

    /// The empty project's window gave way to chats while no message of it was on its way. What was
    /// picked in it is for the one chat without a message (made here, by another client, or by a
    /// `branch.create` whose answer was lost), and for no chat that has messages.
    pub(super) fn first_mode_moves(&mut self) {
        let Some(project) = self.project else { return };
        if self.first_message.is_some() || self.nodes.is_empty() {
            return;
        }
        let empty = |n: &&Node| n.parent_id.is_none() && n.status == NodeStatus::Draft;
        let mut empty = self.nodes.iter().filter(empty).map(|n| n.id);
        match (empty.next(), empty.next()) {
            (Some(id), None) => self.first_mode_to(project, id),
            _ => self.picked_mode.first = None,
        }
    }

    /// The mode still to be set for the new chat `id`, on its way now.
    pub(super) fn set_due_mode(&mut self, id: NodeId) -> Vec<Call> {
        match self.picked_mode.due.get(&id) {
            Some(&(mode, account)) => self.send_mode(id, mode, account),
            None => vec![],
        }
    }

    /// Nothing is left to set for window `head`: the daemon said which mode it is in, or a turn
    /// already ran there in the stored one. Nor for a node just made (ids are used again after a
    /// purge).
    pub(super) fn mode_not_due(&mut self, head: NodeId) {
        self.picked_mode.due.remove(&head);
    }

    /// Every `turn.send` and `turn.resend` leaves through here: at once, or once its chat is in the
    /// mode picked for it. One that comes while another waits there goes back into the box.
    pub(super) fn turn(&mut self, call: Call) -> Vec<Call> {
        let p = &self.picked_mode;
        let Some(node) = turn_from(&call).filter(|_| !p.asked.is_empty() || !p.due.is_empty())
        else {
            return vec![call];
        };
        if self.turn_waits(node) {
            self.on_send_failed(&call);
            self.status = "the message before this one is still on its way".into();
            return vec![];
        }
        if let Some(asked) = self.mode_asked(node) {
            self.picked_mode.held.push((asked, call));
            return vec![];
        }
        let due = (self.picked_mode.due.iter()).find(|(h, _)| self.one_window(**h, node));
        let Some((_, &(mode, account))) = due else {
            return vec![call];
        };
        self.picked_mode.held.push((node, call));
        self.send_mode(node, mode, account)
    }

    /// The turns that wait for their chat's mode.
    pub(super) fn turns_kept(&self) -> impl Iterator<Item = &Call> {
        self.picked_mode.held.iter().map(|(_, call)| call)
    }

    /// A turn of `node`'s window waits for its mode.
    pub(crate) fn turn_waits(&self, node: NodeId) -> bool {
        let held = self.picked_mode.held.iter();
        let mut from = held.filter_map(|(_, call)| turn_from(call));
        from.any(|n| self.one_window(n, node))
    }

    /// The newest pick on its way for `node`'s window, by the node it named.
    fn mode_asked(&self, node: NodeId) -> Option<NodeId> {
        let mut asked = self.picked_mode.asked.iter().rev().copied();
        asked.find(|&n| self.one_window(n, node))
    }

    fn one_window(&self, a: NodeId, b: NodeId) -> bool {
        let head = |n| self.own_line(n).map(|l| l.head);
        a == b || head(a).is_some_and(|h| Some(h) == head(b))
    }

    /// The `chat.set_mode` that named `node` is answered: the turn that waited for it, unless a
    /// newer pick for that window is still on its way.
    pub(super) fn mode_set(&mut self, node: NodeId) -> Vec<Call> {
        self.mode_answered(node);
        if self.mode_asked(node).is_some() {
            return vec![];
        }
        self.take_held(node)
    }

    /// It was refused, or never got there: the turn that waited for it did not happen.
    pub(super) fn mode_not_set(&mut self, node: NodeId) {
        self.mode_answered(node);
        let held = self.take_held(node);
        self.give_back(held);
    }

    /// The socket closed: no answer comes any more.
    pub(super) fn modes_lost(&mut self) {
        self.picked_mode.asked.clear();
        let held = std::mem::take(&mut self.picked_mode.held);
        self.give_back(held.into_iter().map(|(_, call)| call).collect());
    }

    fn mode_answered(&mut self, node: NodeId) {
        let asked = &mut self.picked_mode.asked;
        if let Some(i) = asked.iter().position(|&n| n == node) {
            asked.remove(i);
        }
    }

    fn take_held(&mut self, node: NodeId) -> Vec<Call> {
        let held = std::mem::take(&mut self.picked_mode.held);
        let (out, rest): (Vec<_>, _) =
            (held.into_iter()).partition(|(asked, _)| self.one_window(*asked, node));
        self.picked_mode.held = rest;
        out.into_iter().map(|(_, call)| call).collect()
    }
}
