use clerse_protocol::{
    AccountId, AttachmentInput, Call, Driver, Node, NodeId, NodeStatus, PermissionMode, ProjectId,
    TurnOptions,
};
use clerse_theme::components::PillClick;

use super::{Model, canvas::SentBy, daemon::turn_from};

#[derive(Debug, Clone)]
pub(super) struct FirstMessage {
    pub project: ProjectId,
    pub prompt: String,
    pub options: TurnOptions,
    pub attachments: Vec<AttachmentInput>,
}

type Pick = (PermissionMode, Option<AccountId>);

#[derive(Debug, Clone, Default)]
pub(super) struct Picked {
    first: Option<(ProjectId, Pick)>,
    due: std::collections::HashMap<NodeId, Pick>,
    asked: Vec<NodeId>,
    held: Vec<(NodeId, Call)>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Wrote {
    pub node: NodeId,
    pub own: bool,
}

impl Model {
    pub fn first_mode(&self) -> PermissionMode {
        let of = (self.picked_mode.first).filter(|(p, _)| Some(*p) == self.project);
        of.map_or_default(|(_, (mode, _))| mode)
    }

    pub fn set_first_mode(
        &mut self,
        _by: &PillClick,
        mode: PermissionMode,
        account: Option<AccountId>,
    ) {
        self.picked_mode.first = self.project.map(|p| (p, (mode, account)));
    }

    pub fn leave_first_bypass(&mut self) {
        self.picked_mode.first = None;
    }

    pub fn permission_mode(&self, head: NodeId) -> PermissionMode {
        let due = self.picked_mode.due.get(&head).map(|&(mode, _)| mode);
        due.or_else(|| self.known_mode(head)).unwrap_or_default()
    }

    pub fn mode_on(&self, head: NodeId, cli: Driver) -> PermissionMode {
        let due = self.picked_mode.due.contains_key(&head);
        match self.modes.get(&head) {
            Some((PermissionMode::Bypass, Some(of))) if !due && *of != cli => PermissionMode::Auto,
            _ => self.permission_mode(head),
        }
    }

    pub fn runs_in(&self, tip: NodeId) -> Option<(PermissionMode, AccountId)> {
        let reply = (self.message(tip)).filter(|n| n.status == NodeStatus::Streaming)?;
        let asked = self.message(reply.parent_id?)?;
        Some((asked.content.permission_mode?, reply.account_id))
    }

    /// `PillClick` is made only by a click on a drawn mode pill (`mode_pill.rs` of the theme): no mode
    /// is taken without it, so nothing else can ask for Bypass (ADR 0023).
    pub fn pick_mode(
        &mut self,
        _by: &PillClick,
        node_id: NodeId,
        mode: PermissionMode,
        account_id: Option<AccountId>,
    ) -> Vec<Call> {
        self.send_mode(node_id, mode, account_id)
    }

    pub fn leave_bypass(&mut self, node_id: NodeId) -> Vec<Call> {
        self.send_mode(node_id, PermissionMode::Auto, None)
    }

    fn send_mode(
        &mut self,
        node_id: NodeId,
        mode: PermissionMode,
        account_id: Option<AccountId>,
    ) -> Vec<Call> {
        let due = self.picked_mode.due.keys().copied();
        if let Some(head) = due.into_iter().find(|h| self.one_window(*h, node_id)) {
            self.picked_mode.due.insert(head, (mode, account_id));
        }
        self.picked_mode.asked.push(node_id);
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

    pub(super) fn first_mode_to(&mut self, project: ProjectId, id: NodeId) {
        if let Some((_, pick)) = self.picked_mode.first.take_if(|(p, _)| *p == project)
            && pick.0 != PermissionMode::default()
        {
            self.picked_mode.due.insert(id, pick);
        }
    }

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

    pub(super) fn set_due_mode(&mut self, id: NodeId) -> Vec<Call> {
        match self.picked_mode.due.get(&id) {
            Some(&(mode, account)) => self.send_mode(id, mode, account),
            None => vec![],
        }
    }

    pub(super) fn mode_not_due(&mut self, head: NodeId) {
        self.picked_mode.due.remove(&head);
    }

    pub(super) fn turn(&mut self, call: Call) -> Vec<Call> {
        if let Some(node) = turn_from(&call) {
            self.canvas_sent_in(node, SentBy::Turn(node));
        }
        let mut calls = match turn_from(&call) {
            Some(node) if self.lacks_a_repo(Some(node)) => self.look_for_repos(),
            _ => vec![],
        };
        calls.extend(self.turn_in_its_mode(call));
        calls
    }

    pub(super) fn his_turn(&mut self, call: Call) -> Vec<Call> {
        self.he_writes(&call);
        self.turn(call)
    }

    fn he_writes(&mut self, call: &Call) {
        let Some(node) = turn_from(call).filter(|n| !self.turn_waits(*n)) else {
            return;
        };
        let again = matches!(call, Call::TurnResend { prompt: None, .. });
        self.goes_out(node, !(again && self.is_of_a_chat(node)));
    }

    pub(crate) fn goes_out(&mut self, node: NodeId, own: bool) {
        self.wrote.push(Wrote { node, own });
    }

    pub(super) fn is_of_a_chat(&self, node: NodeId) -> bool {
        let by = (self.message(node)).and_then(|n| n.content.written_by.as_ref());
        by.is_some_and(|by| by.writer == clerse_protocol::Writer::Chat)
    }

    fn turn_in_its_mode(&mut self, call: Call) -> Vec<Call> {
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

    pub(super) fn held_for_mode_forgets(&mut self, gone: &super::erase::Parts) {
        self.picked_mode.held.retain(|(node, _)| !gone.has(*node));
    }

    pub(super) fn turns_kept(&self) -> impl Iterator<Item = &Call> {
        let held = self.picked_mode.held.iter().map(|(_, call)| call);
        held.chain(self.docked_turns_kept())
    }

    pub(crate) fn turn_waits(&self, node: NodeId) -> bool {
        let held = self.picked_mode.held.iter();
        let mut from = held.filter_map(|(_, call)| turn_from(call));
        from.any(|n| self.one_window(n, node))
    }

    fn mode_asked(&self, node: NodeId) -> Option<NodeId> {
        let mut asked = self.picked_mode.asked.iter().rev().copied();
        asked.find(|&n| self.one_window(n, node))
    }

    pub(super) fn one_window(&self, a: NodeId, b: NodeId) -> bool {
        let head = |n| self.own_line(n).map(|l| l.head);
        a == b || head(a).is_some_and(|h| Some(h) == head(b))
    }

    pub(super) fn mode_set(&mut self, node: NodeId) -> Vec<Call> {
        self.mode_answered(node);
        if self.mode_asked(node).is_some() {
            return vec![];
        }
        self.take_held(node)
    }

    pub(super) fn mode_not_set(&mut self, node: NodeId) {
        self.mode_answered(node);
        let held = self.take_held(node);
        self.give_back(held);
    }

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
