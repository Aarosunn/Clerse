use super::*;
use lost::Of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Line {
    /// The window's id: its first message's first attempt.
    pub head: NodeId,
    pub tip: NodeId,
}

impl Model {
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
        self.select_named(self.nodes[shown[next]].id);
    }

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
                let ours = n.content.shell_id.is_some() || n.content.woken;
                (!off && !ours).then_some(i)
            })
            .collect()
    }

    /// Where a prompt, `b` or a btw goes. A selection in a closed chat or on a deleted node is
    /// `None`, so nothing is sent where it cannot be seen.
    pub fn live_selected(&self) -> Option<NodeId> {
        self.selected
            .filter(|&id| self.index_of(id).is_some() && !self.is_off_canvas(id))
    }

    /// Puts a closed chat back on the canvas.
    pub(super) fn open_node(&mut self, id: NodeId) -> Vec<Call> {
        self.select_named(id);
        match self.root_of(id) {
            Some(root) if self.is_off_canvas(id) => self.reopen_chat(root),
            _ => vec![],
        }
    }

    pub fn select(&mut self, id: Option<NodeId>) {
        if let Some(id) = id {
            if let Some(edited) = self.resend
                && !self.same_window(edited, id)
            {
                self.resend = None;
                self.status = "edit cancelled: you moved to another thread".into();
            }
            self.selected = Some(id);
            self.opened_on = Default::default();
            self.followed = None;
            self.named = None;
            self.front_moved();
            self.left_new();
        }
    }

    /// [`Self::select`], and the window scrolls to `id`.
    pub(super) fn select_named(&mut self, id: NodeId) {
        self.select(Some(id));
        self.named = Some(id);
    }

    pub(super) fn follow_turn(&mut self, id: NodeId) {
        self.select(Some(id));
        self.followed = Some(id);
    }

    /// Follows reply `id` in the window the user is in; any other window streams on its own and
    /// does not take the selection.
    pub(super) fn turn_started(&mut self, id: NodeId) {
        if self.live_selected().is_none_or(|s| self.same_window(s, id)) {
            self.follow_turn(id);
            self.status.clear();
        }
    }

    /// The line a message typed at `id` goes on: a docked branch's where one stands in place; of a
    /// replaced attempt, the line that shows its message.
    pub(crate) fn line_of(&self, id: NodeId) -> Option<Line> {
        self.line(id, true)
    }

    /// The line message `id` itself is on, shown or behind a counter.
    pub(crate) fn own_line(&self, id: NodeId) -> Option<Line> {
        self.line(id, false)
    }

    fn line(&self, id: NodeId, shown: bool) -> Option<Line> {
        let map = crate::derive::KeptThreads::of(&self.threads, &self.nodes);
        let id = map.stand_in.get(&id).copied().unwrap_or(id);
        let at = self.index_of(id)?;
        let own = map.list.iter().find(|t| t.nodes.contains(&at))?;
        let goes_on = (self.in_place.get(&own.head).filter(|_| shown))
            .and_then(|h| map.list.iter().find(|t| t.head == *h));
        let t = goes_on.unwrap_or(own);
        Some(Line {
            head: t.head,
            tip: self.nodes[*t.nodes.last()?].id,
        })
    }

    /// What is typed at `a` goes on the line `b` is on.
    pub(super) fn same_window(&self, a: NodeId, b: NodeId) -> bool {
        let to = self.line_of(a).map(|l| l.head);
        to.is_some() && to == self.own_line(b).map(|l| l.head)
    }

    /// Leaving the composer: drop what it was armed for.
    pub(super) fn disarm(&mut self) {
        self.coming.leave();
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
        if mode == Mode::Normal {
            self.sync_modal();
        }
    }

    /// Out of the text box by a click: the selection stays where it is, also when another chat
    /// waits.
    fn box_left(&mut self) {
        self.disarm();
        self.mode = Mode::Normal;
        self.front_moved();
        if self.oldest_request().is_some() {
            self.enter_modal();
        }
    }

    /// The composer takes the keys, even over a waiting request (ADR 0012, "a letter typed as
    /// text").
    pub(super) fn focus_composer_over_card(&mut self) {
        self.leave_modal();
        self.enter_mode(Mode::Insert);
        self.keys_to_box = true;
    }

    /// By a click: the mode follows the keys (`typing`: to the text box). An armed edit keeps its
    /// box: only Esc or sending ends it.
    pub fn keys_moved(&mut self, typing: bool) {
        let armed = self.resend.is_some() || self.btw_armed || self.desc_armed.is_some();
        match (self.mode, typing) {
            (Mode::Normal, true) => self.mode = Mode::Insert,
            (Mode::Insert, false) if !armed => self.box_left(),
            (Mode::Modal, true) => self.prev_mode = Mode::Insert,
            (Mode::Modal, false) if !armed && self.prev_mode == Mode::Insert => {
                self.prev_mode = Mode::Normal;
            }
            _ => {}
        }
    }

    /// A click took the keys from the text box. A card that waits gets the keys, not an answer.
    pub fn leave_box(&mut self) {
        match self.mode {
            Mode::Insert | Mode::AddProject => self.box_left(),
            Mode::Modal if self.prev_mode != Mode::Normal => {
                self.prev_mode = Mode::Normal;
                self.disarm();
            }
            Mode::Modal | Mode::Normal => {}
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

    pub(super) fn drop_permission(&mut self, request_id: &str) -> Option<PermissionRequest> {
        let i = self
            .permissions
            .iter()
            .position(|p| p.request_id == request_id)?;
        let req = self.permissions.remove(i);
        self.give_words_back(&req);
        if self.answers_of.as_deref() == Some(request_id) {
            self.reset_question();
        }
        self.picked_card.take_if(|id| id == request_id);
        self.front_moved();
        if self.oldest_request().is_none() {
            self.leave_modal();
        }
        self.settle_lost_answers();
        Some(req)
    }

    /// `req` is in the daemon's list of what waits. One that is here already stays as it is, with what
    /// was picked and typed for it, but for its time: that may have changed while nobody listened.
    pub(super) fn request_waits(&mut self, req: PermissionRequest) {
        self.drop_namesake(&req);
        let mut here = self.permissions.iter_mut();
        match here.find(|p| p.request_id == req.request_id) {
            Some(p) => (p.deadline_ms, p.counts_from) = (req.deadline_ms, req.counts_from),
            None => self.push_permission(req),
        }
    }

    pub(super) fn push_permission(&mut self, req: PermissionRequest) {
        self.drop_namesake(&req);
        if self
            .permissions
            .iter()
            .any(|p| p.request_id == req.request_id)
        {
            return;
        }
        let (id, owner) = (req.request_id.clone(), req.node_id);
        let reads_another = self.front().is_some();
        self.permissions.push(req);
        if self.oldest_request().is_none() {
            return;
        }
        let mode = match self.mode {
            Mode::Modal => self.prev_mode,
            mode => mode,
        };
        let typing = matches!(mode, Mode::Insert | Mode::AddProject);
        let drawn = self.drawn_requests().any(|p| p.request_id == id);
        if !typing && !reads_another && drawn {
            self.select_named(owner);
        }
        self.enter_modal();
    }

    /// Selects the message of the card the keys answer or, where the selected chat waits for
    /// nothing, of the one that waits longest.
    pub(super) fn show_front(&mut self) {
        let owner = (self.front().or(self.oldest_request())).map(|p| p.node_id);
        let typing = self.coming.typing().is_some();
        if self.mode == Mode::Modal
            && !typing
            && let Some(owner) = owner
        {
            self.select_named(owner);
        }
    }

    /// False when the request does not wait any more.
    pub fn pick_card(&mut self, id: &str) -> bool {
        let owner = self.drawn_requests().find(|p| p.request_id == id);
        let Some(owner) = owner.map(|p| p.node_id) else {
            return false;
        };
        self.picked_card = Some(id.into());
        if self.front_request() != Some(id) {
            self.select(Some(owner));
        }
        self.front_moved();
        self.front_request() == Some(id)
    }

    /// Not from the path field: that one keeps them, and gives them to the card when it closes.
    pub(super) fn enter_modal(&mut self) {
        if !matches!(self.mode, Mode::Modal | Mode::AddProject) {
            self.prev_mode = self.mode;
            self.mode = Mode::Modal;
        }
        self.front_moved();
    }

    pub(super) fn leave_modal(&mut self) {
        if self.mode == Mode::Modal {
            self.mode = self.prev_mode;
        }
    }

    pub(super) fn reset_question(&mut self) {
        self.option_cursor = 0;
        self.ticked = Ticks::default();
        self.answers.clear();
        self.answers_of = None;
    }

    /// The answers so far wait for their card, which goes.
    pub(super) fn keep_answers_so_far(&mut self) {
        if let Some(id) = self.answers_of.take() {
            let answers = std::mem::take(&mut self.answers);
            let ticked = std::mem::take(&mut self.ticked);
            (self.answers_kept).insert(id, (self.option_cursor, answers, ticked));
        }
    }

    /// The answers so far are of one card. When another one comes to the front, they wait for
    /// theirs to be there again.
    pub(super) fn front_moved(&mut self) {
        if self.answers_of.as_deref() == self.front_request() {
            return;
        }
        let now = self.front_request().map(str::to_owned);
        let (cursor, answers, ticked) = (now.as_ref())
            .and_then(|id| self.answers_kept.remove(id))
            .unwrap_or_default();
        let cursor = std::mem::replace(&mut self.option_cursor, cursor);
        let answers = std::mem::replace(&mut self.answers, answers);
        let ticked = std::mem::replace(&mut self.ticked, ticked);
        if let Some(was) = std::mem::replace(&mut self.answers_of, now)
            && self.permissions.iter().any(|p| p.request_id == was)
        {
            self.answers_kept.insert(was, (cursor, answers, ticked));
        }
    }

    pub(super) fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        (self.nodes.iter_mut())
            .chain(self.agent_chats.nodes_mut())
            .find(|n| n.id == id)
    }

    /// A new version of a message under the same parent stays where it is: a reply sends many, and
    /// an order costs a look at every message.
    pub(super) fn upsert(&mut self, node: Node) {
        let id = node.id;
        match self.index_of(id) {
            Some(i) if self.nodes[i].parent_id == node.parent_id => {
                self.nodes[i] = node;
                self.heard_of(|of| matches!(of, Of::Chat(n, _) if *n == id));
                self.sync_modal();
                return;
            }
            Some(i) => self.nodes[i] = node,
            None => self.nodes.push(node),
        }
        self.heard_of(|of| matches!(of, Of::Chat(n, _) if *n == id));
        self.reorder();
    }

    pub(super) fn reorder(&mut self) {
        let order = preorder(&self.nodes);
        let mut old: Vec<Option<Node>> = std::mem::take(&mut self.nodes)
            .into_iter()
            .map(Some)
            .collect();
        self.depth = order.iter().map(|&(_, d)| d).collect();
        self.nodes = Vec::with_capacity(old.len() + 16);
        (self.nodes).extend(order.iter().filter_map(|&(i, _)| old[i].take()));
        self.sync_modal();
    }

    /// The node set changed: request mode follows whether a card is drawn.
    pub(super) fn sync_modal(&mut self) {
        self.front_moved();
        match (self.oldest_request().is_some(), self.mode) {
            (true, Mode::Normal) => {
                self.enter_modal();
                self.show_front();
            }
            (false, Mode::Modal) => self.leave_modal(),
            _ => {}
        }
    }
}
