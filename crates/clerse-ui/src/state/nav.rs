//! Selection, stepping, modes, the permission queue and node upsert / reorder.

use super::*;

impl Model {
    /// `j` / `k`: the next / previous node drawn on the canvas (closed chats are skipped).
    pub(super) fn step(&mut self, delta: i64) {
        let shown = self.shown();
        if shown.is_empty() {
            return;
        }
        let sel = self.selected_index();
        let at = shown
            .iter()
            .position(|&i| Some(i) == sel)
            .map_or(-1, |p| p as i64);
        let next = (at + delta).clamp(0, shown.len() as i64 - 1) as usize;
        self.select(Some(self.nodes[shown[next]].id));
    }

    /// Indices into `nodes` of the nodes in chats on the canvas (not closed), in preorder.
    pub(super) fn shown(&self) -> Vec<usize> {
        let mut off = false;
        self.nodes
            .iter()
            .zip(&self.depth)
            .enumerate()
            .filter_map(|(i, (n, d))| {
                if *d == 0 {
                    off = n.content.off_canvas;
                }
                (!off).then_some(i)
            })
            .collect()
    }

    /// Where a prompt, `b` or a btw goes: the selection, only while it is a loaded node in a
    /// chat on the canvas. A selection left in a closed chat or on a deleted node is `None`
    /// (the canvas shows the "New chat" window then), so nothing is sent where it cannot be seen.
    pub fn live_selected(&self) -> Option<NodeId> {
        self.selected
            .filter(|&id| self.index_of(id).is_some() && !self.is_off_canvas(id))
    }

    /// Opening `id` (Hub, inbox): select it and, if its chat was closed, put the
    /// chat back on the canvas (V010-SPEC 2 "reopening restores ...").
    pub(super) fn open_node(&mut self, id: NodeId) -> Vec<Call> {
        self.select(Some(id));
        match self.root_of(id) {
            Some(root) if self.is_off_canvas(id) => self.reopen_chat(root),
            _ => vec![],
        }
    }

    /// Move the selection (keys, clicks on a window, a request's owning thread).
    pub fn select(&mut self, id: Option<NodeId>) {
        if let Some(id) = id {
            // An armed edit belongs to its thread: another branch's click must not receive it.
            if let Some(edited) = self.resend
                && !self.on_one_chain(edited, id)
            {
                self.resend = None;
                self.status = "edit cancelled: you moved to another thread".into();
            }
            self.selected = Some(id);
            self.followed = None;
        }
    }

    /// The selection follows a turn that just started onto its streaming reply `id`; the view
    /// follows the stream from there (`followed`).
    pub(super) fn follow_turn(&mut self, id: NodeId) {
        self.select(Some(id));
        self.followed = Some(id);
    }

    /// `a` is `b` or an ancestor of it, or the other way round.
    pub(super) fn on_one_chain(&self, a: NodeId, b: NodeId) -> bool {
        let above = |from: NodeId, target: NodeId| {
            let mut cur = Some(from);
            while let Some(id) = cur {
                if id == target {
                    return true;
                }
                cur = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .and_then(|n| n.parent_id);
            }
            false
        };
        above(a, b) || above(b, a)
    }

    /// Leaving the composer: drop what it was armed for. A description loaded by `E` is cleared
    /// from the box too, so Esc does not leave it behind as a draft prompt (review-6 #3).
    pub(super) fn disarm(&mut self) {
        self.resend = None;
        self.btw_armed = false;
        if self.desc_armed.take().is_some() {
            self.prompt.take();
        }
    }

    pub(super) fn set_mode(&mut self, mode: Mode) {
        if mode == Mode::Normal {
            self.disarm();
        }
        self.mode = mode;
        // Out of a new chat's composer (`focus_composer_over_card`): a waiting card takes the keys back.
        if mode == Mode::Normal {
            self.sync_modal();
        }
    }

    /// The user made a new chat or branch, or pressed Enter: the composer takes the keys, even
    /// over a waiting request, so what they type is text, never y / a / n for a card (F verify4
    /// t2: a stray `a` became "always allow"). The card keeps its buttons and takes the keys back once the
    /// composer is left (`set_mode` / `enter_mode` to Normal).
    pub(super) fn focus_composer_over_card(&mut self) {
        self.leave_modal();
        self.enter_mode(Mode::Insert);
    }

    /// The text box got the keys (`typing`) or the canvas did, by a click: the mode follows, so the
    /// next model step does not hand them back (`Workbench::after_model` puts the focus where the
    /// mode says). An armed edit keeps its box: only Esc or sending ends it.
    pub fn keys_moved(&mut self, typing: bool) {
        let armed = self.resend.is_some() || self.btw_armed || self.desc_armed.is_some();
        match (self.mode, typing) {
            (Mode::Normal, true) => self.mode = Mode::Insert,
            (Mode::Insert, false) if !armed => self.set_mode(Mode::Normal),
            // Over a waiting card: where the keys go once it is answered. The card stays in
            // request mode (its buttons still answer a click); Esc then only leaves the text box
            // (`key_modal`).
            (Mode::Modal, true) => self.prev_mode = Mode::Insert,
            (Mode::Modal, false) if !armed && self.prev_mode == Mode::Insert => {
                self.prev_mode = Mode::Normal;
            }
            _ => {}
        }
    }

    /// Like `set_mode`, but while a modal is up the mode takes effect when it closes.
    pub(super) fn enter_mode(&mut self, mode: Mode) {
        if mode == Mode::Normal {
            self.disarm();
        }
        if self.mode == Mode::Modal {
            self.prev_mode = mode;
        } else {
            self.mode = mode;
            if mode == Mode::Normal {
                self.sync_modal();
            }
        }
    }

    /// Remove a request from the queue (resolved event or our own reply).
    pub(super) fn drop_permission(&mut self, request_id: &str) -> Option<PermissionRequest> {
        let i = self
            .permissions
            .iter()
            .position(|p| p.request_id == request_id)?;
        let was_front = self.front_request() == Some(request_id);
        let req = self.permissions.remove(i);
        if was_front {
            self.reset_question();
        }
        if self.front().is_none() {
            self.leave_modal();
        }
        Some(req)
    }

    pub(super) fn push_permission(&mut self, req: PermissionRequest) {
        if self
            .permissions
            .iter()
            .any(|p| p.request_id == req.request_id)
        {
            return;
        }
        let owner = req.node_id;
        self.permissions.push(req);
        if self.front().is_none() {
            // No card can be drawn (another project, a closed chat, a node not loaded): inbox
            // badge only, keys stay where they are.
            return;
        }
        // Put the card on screen: select the thread that owns it, unless the user is typing
        // (the composer must not jump to another thread under their cursor).
        if !matches!(self.mode, Mode::Insert | Mode::AddProject) && self.index_of(owner).is_some() {
            self.select(Some(owner));
        }
        self.enter_modal();
    }

    /// In request mode, select the thread that owns the front request, so its card is the one
    /// on screen when the keys answer it.
    pub(super) fn show_front(&mut self) {
        let owner = self.front().map(|p| p.node_id);
        if self.mode == Mode::Modal && owner.is_some_and(|o| self.index_of(o).is_some()) {
            self.select(owner);
        }
    }

    pub(super) fn enter_modal(&mut self) {
        if self.mode != Mode::Modal {
            self.prev_mode = self.mode;
            self.mode = Mode::Modal;
            self.reset_question();
        }
    }

    pub(super) fn leave_modal(&mut self) {
        if self.mode == Mode::Modal {
            self.mode = self.prev_mode;
        }
    }

    pub(super) fn reset_question(&mut self) {
        self.option_cursor = 0;
        self.answers.clear();
    }

    pub(super) fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// Insert or replace a node, then restore preorder.
    pub(super) fn upsert(&mut self, node: Node) {
        match self.index_of(node.id) {
            Some(i) => self.nodes[i] = node,
            None => self.nodes.push(node),
        }
        self.reorder();
    }

    pub(super) fn reorder(&mut self) {
        let order = preorder(&self.nodes);
        let mut old: Vec<Option<Node>> = std::mem::take(&mut self.nodes)
            .into_iter()
            .map(Some)
            .collect();
        self.depth = order.iter().map(|&(_, d)| d).collect();
        self.nodes = order.iter().filter_map(|&(i, _)| old[i].take()).collect();
        self.sync_modal();
    }

    /// The node set changed (a chat closed or reopened, nodes loaded or deleted): request mode
    /// follows whether a card is drawn. A reopened chat's card takes the keys and comes on
    /// screen; when the drawn card's chat closes, the keys go back to the canvas.
    pub(super) fn sync_modal(&mut self) {
        match (self.front().is_some(), self.mode) {
            (true, Mode::Normal) => {
                self.enter_modal();
                self.show_front();
            }
            (false, Mode::Modal) => self.leave_modal(),
            _ => {}
        }
    }
}
