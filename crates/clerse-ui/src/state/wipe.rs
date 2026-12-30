use super::*;
use crate::chat::slash::WIPE;
use crate::derive::NO_CHAT;
use crate::undo::Carried;
use clerse_protocol::{Agent, Shell, WaitingWipe, WipeId, Wiped};

const GONE_FOR_GOOD: &str = "wiped: gone for good in 24 hours";
const WIPE_OF_UNKNOWN: &str = "wipe";

#[derive(Debug, Clone, Copy, PartialEq)]
struct Wipe {
    id: WipeId,
    project: ProjectId,
    chat: NodeId,
    heir: NodeId,
}

#[derive(Debug)]
pub(super) struct Out {
    call: Call,
    project: ProjectId,
    head: Option<NodeId>,
    again: bool,
    heard_later: bool,
}

#[derive(Debug)]
struct Rename {
    wipe: Wipe,
    undone: bool,
    own: bool,
    waits: Vec<Call>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Renamed {
    pub project: ProjectId,
    pub from: NodeId,
    pub to: NodeId,
    pub undone: bool,
}

#[derive(Default)]
pub(super) struct Wipes {
    asked: bool,
    waiting: Option<Vec<Wipe>>,
    followed: Vec<Wipe>,
    out: Vec<Out>,
    open: Vec<Rename>,
    replaced: Vec<(HashSet<NodeId>, Vec<Node>)>,
    renamed: Vec<Renamed>,
    refused: Option<(NodeId, String)>,
    said: String,
}

impl Rename {
    fn numbers(&self) -> Renamed {
        let Wipe {
            project,
            chat,
            heir,
            ..
        } = self.wipe;
        let (from, to) = if self.undone {
            (heir, chat)
        } else {
            (chat, heir)
        };
        Renamed {
            project,
            from,
            to,
            undone: self.undone,
        }
    }
}

impl From<WaitingWipe> for Wipe {
    fn from(w: WaitingWipe) -> Self {
        Wipe {
            id: w.wipe_id,
            project: w.project_id,
            chat: w.node_id,
            heir: w.heir_id,
        }
    }
}

impl Wipe {
    fn unwipe(&self) -> Call {
        Call::ChatUnwipe { wipe_id: self.id }
    }

    fn call(&self, undone: bool) -> Call {
        match undone {
            true => self.unwipe(),
            false => wipe_of(self.chat),
        }
    }
}

fn wipe_of(node_id: NodeId) -> Call {
    Call::ChatWipe {
        node_id,
        keep_window: true,
        now: false,
    }
}

fn is_wipe(call: &Call) -> bool {
    matches!(call, Call::ChatWipe { .. } | Call::ChatUnwipe { .. })
}

pub(crate) fn renumber(layout: &mut CanvasLayout, from: NodeId, to: NodeId) {
    let mut without = layout.clone();
    without.swap(from, NO_CHAT);
    if without != *layout {
        layout.swap(from, to);
    }
}

pub(crate) fn renumber_section(section: &mut SectionLayout, from: NodeId, to: NodeId) {
    let mut alone = CanvasLayout {
        sections: vec![section.clone()],
        ..Default::default()
    };
    renumber(&mut alone, from, to);
    if let Some(now) = alone.sections.pop() {
        *section = now;
    }
}

impl Model {
    pub(crate) fn wipes_request(&mut self) -> Option<Call> {
        let asks = self.listens() && !std::mem::replace(&mut self.wipes.asked, true);
        asks.then_some(Call::WipeList {})
    }

    pub(super) fn ask_for_wipes_again(&mut self) {
        self.wipes.asked = false;
    }

    pub(super) fn ask_for_missing_wipes(&mut self) {
        if self.wipes.waiting.is_none() {
            self.ask_for_wipes_again();
        }
    }

    pub(crate) fn wipe(&mut self, win: NodeId) -> Vec<Call> {
        let head = self.own_line(win).map(|l| l.head);
        let Some(node_id) = head.filter(|head| !self.wipe_waits(*head)) else {
            return vec![];
        };
        let calls = vec![wipe_of(node_id)];
        self.wipe_goes_out(&calls, false);
        calls
    }

    pub(crate) fn is_empty_chat(&self, line: NodeId) -> bool {
        let tip = self.own_line(line).and_then(|l| self.any_node(l.tip));
        tip.is_some_and(|n| n.status == NodeStatus::Draft)
    }

    pub(super) fn wipe_goes_out(&mut self, calls: &[Call], again: bool) {
        let Some(project) = self.project else { return };
        for call in calls.iter().filter(|c| is_wipe(c)) {
            let head = self.wiped_head(call);
            self.wipes.out.push(Out {
                call: call.clone(),
                project,
                head,
                again,
                heard_later: false,
            });
        }
    }

    fn wiped_head(&self, call: &Call) -> Option<NodeId> {
        match call {
            Call::ChatWipe { node_id, .. } => Some(*node_id),
            Call::ChatUnwipe { wipe_id } => {
                let mut undoable = self.undoable_wipes();
                undoable.find(|w| w.id == *wipe_id).map(|w| w.heir)
            }
            _ => None,
        }
    }

    pub(super) fn wipe_over(&mut self, call: &Call) -> Option<Out> {
        let i = self.wipes.out.iter().position(|o| o.call == *call)?;
        Some(self.wipes.out.remove(i))
    }

    fn wipe_waits(&self, head: NodeId) -> bool {
        let Wipes { out, open, .. } = &self.wipes;
        out.iter().any(|o| o.head == Some(head)) || open.iter().any(|r| r.numbers().from == head)
    }

    pub(crate) fn window_is_wiped(&self, node: NodeId) -> bool {
        let Wipes { out, open, .. } = &self.wipes;
        let any = !out.is_empty() || !open.is_empty();
        any && (self.own_line(node)).is_some_and(|l| self.wipe_waits(l.head))
    }

    pub(crate) fn wipe_is_read(&self) -> bool {
        self.wipes.open.is_empty()
    }

    pub(super) fn wipe_unsettled(&self) -> bool {
        let mut out = self.wipes.out.iter();
        !self.wipe_is_read() || out.any(|o| Some(o.project) == self.project)
    }

    pub(crate) fn take_wipe_refused(&mut self) -> Option<(NodeId, String)> {
        self.wipes.refused.take()
    }

    pub(super) fn wipe_refused(&mut self, call: &Call, e: &RpcError) -> bool {
        let out = self.wipe_over(call);
        let (Call::ChatWipe { node_id, .. }, Some(Out { again: false, .. })) = (call, out) else {
            return false;
        };
        self.wipes.refused = Some((*node_id, sentence(&e.message)));
        self.returned.push((*node_id, WIPE.into()));
        true
    }

    pub(super) fn wipe_back(&mut self, call: &Call) {
        if let (Call::ChatWipe { node_id, .. }, Some(Out { again: false, .. })) =
            (call, self.wipe_over(call))
        {
            self.returned.push((*node_id, WIPE.into()));
        }
    }

    pub(super) fn wipe_answered(&mut self, call: &Call, value: Value, carried: Option<Carried>) {
        let Some(mut out) = self.wipe_over(call) else {
            return;
        };
        let heard = match call {
            Call::ChatUnwipe { wipe_id } => {
                let opens = |r: &Rename| r.undone && r.wipe.id == *wipe_id;
                self.wipes.open.iter().any(opens) || self.undoable_wipes().all(|w| w.id != *wipe_id)
            }
            _ => {
                let Some(Wiped {
                    wipe_id, heir_id, ..
                }) = parse(value)
                else {
                    return self.unread(call);
                };
                self.wipe_is_a_step(&out, wipe_id, heir_id, carried);
                self.wipe_is_heard(wipe_id)
            }
        };
        if !heard {
            out.heard_later = true;
            self.wipes.out.push(out);
        }
    }

    fn undoable_wipes(&self) -> impl Iterator<Item = &Wipe> {
        (self.wipes.followed.iter()).chain(self.wipes.waiting.iter().flatten())
    }

    fn wipe_is_heard(&self, id: WipeId) -> bool {
        let open = self.wipes.open.iter().map(|r| &r.wipe);
        self.wipes.followed.iter().chain(open).any(|w| w.id == id)
    }

    fn wipe_is_a_step(&mut self, out: &Out, id: WipeId, heir: NodeId, carried: Option<Carried>) {
        let undo = Call::ChatUnwipe { wipe_id: id };
        let entry = carried.map(|k| k.entry);
        self.undo.drop_others(&undo, entry);
        match entry {
            Some(entry) => self.undo.amend(entry, vec![undo]),
            None => {
                let of = out.head.unwrap_or(heir);
                let step = Entry::new(self.wipe_label(of), vec![undo], vec![out.call.clone()]);
                (self.undo).push_doing(Surface::Canvas(out.project), step, &[]);
            }
        }
    }

    fn is_wiped_branch(&self, head: NodeId) -> bool {
        self.any_node(head).is_some_and(|n| self.heads_branch(n))
    }

    fn wipe_label(&self, head: NodeId) -> &'static str {
        match self.any_node(head).map(|n| self.heads_branch(n)) {
            Some(true) => "wipe branch",
            Some(false) => "wipe chat",
            None => WIPE_OF_UNKNOWN,
        }
    }

    fn label_by_heir(&self, heir: NodeId) -> &'static str {
        let cut_loose = |n: &Node| n.content.branch_head && !n.is_branch();
        match self.any_node(heir).is_some_and(cut_loose) {
            true => WIPE_OF_UNKNOWN,
            false => self.wipe_label(heir),
        }
    }

    fn wipe_to_name(&self, s: Surface, back: bool) -> Option<(u64, &Call)> {
        let step = self.undo.next(s, back)?;
        let calls = if back { &step.undo } else { &step.redo };
        let call = calls.iter().find(|c| is_wipe(c))?;
        (!back || step.label == WIPE_OF_UNKNOWN).then_some((step.id(), call))
    }

    pub(super) fn wipe_name_is_unread(&self, s: Surface, back: bool) -> bool {
        self.wipe_to_name(s, back).is_some_and(|(_, call)| {
            let no_heir = self.wiped_head(call).is_none() && self.wipes.waiting.is_none();
            no_heir || self.nodes_of != self.project
        })
    }

    pub(super) fn name_wipe_step(&mut self, s: Surface, back: bool) {
        let Some((id, call)) = self.wipe_to_name(s, back) else {
            return;
        };
        if let Some(head) = self.wiped_head(call) {
            let label = match back {
                true => self.label_by_heir(head),
                false => self.wipe_label(head),
            };
            self.undo.rename(id, label);
        }
    }

    pub(super) fn wipes_listed(&mut self, all: Vec<WaitingWipe>) {
        let all: Vec<Wipe> = all.into_iter().map(Wipe::from).collect();
        self.wipes.waiting = Some(all.clone());
        if self.wipe_is_read() {
            self.follow_missed_wipes(&all);
        }
        for w in all.iter().rev().filter(|w| Some(w.project) == self.project) {
            let step = Entry::new(WIPE_OF_UNKNOWN, vec![w.unwipe()], vec![w.call(false)]);
            self.undo.put_below(Surface::Canvas(w.project), step);
        }
    }

    fn follow_missed_wipes(&mut self, waiting: &[Wipe]) {
        let here = |id| self.any_node(id).is_some();
        let known = |of: &[Wipe], w: &Wipe| of.iter().any(|o| o.id == w.id);
        let followed = &self.wipes.followed;
        let wiped = (waiting.iter())
            .filter(|w| !known(followed, w) && here(w.heir) && !here(w.chat))
            .map(|w| (*w, false));
        let back = (followed.iter())
            .filter(|w| !known(waiting, w) && here(w.chat) && !here(w.heir))
            .map(|w| (*w, true));
        let missed: Vec<_> = wiped.chain(back).collect();
        for (wipe, undone) in missed {
            let rename = Rename {
                wipe,
                undone,
                own: false,
                waits: vec![],
            };
            let Renamed { from, to, .. } = rename.numbers();
            self.undo.renumber(from, to);
            self.wipe_followed(&rename);
        }
    }

    pub(super) fn listed_wipe(&self, call: &Call) -> bool {
        let mut waiting = self.wipes.waiting.iter().flatten();
        waiting.any(|w| *call == w.call(false) || *call == w.unwipe())
    }

    pub(crate) fn may_come_back(&self, project: ProjectId, node: NodeId) -> bool {
        let of = |w: &Wipe| w.project == project && (w.chat..w.heir).contains(&node);
        (self.wipes.waiting.as_ref()).is_none_or(|all| all.iter().any(of))
    }

    pub(super) fn chat_wiped(&mut self, event: Event) {
        let Event::ChatWiped {
            wipe_id: id,
            project_id: project,
            node_id: chat,
            heir_id: heir,
            undone,
            chats,
            ..
        } = event
        else {
            return;
        };
        let wipe = Wipe {
            id,
            project,
            chat,
            heir,
        };
        if let Some(waiting) = &mut self.wipes.waiting {
            waiting.retain(|w| w.id != id);
            if !undone {
                waiting.push(wipe);
            }
        }
        let call = wipe.call(undone);
        let of_this_app = self.wipes.out.iter().any(|o| o.call == call)
            || (self.undo).takes_back(Surface::Canvas(project), &wipe.unwipe());
        self.wipes.out.retain(|o| !o.heard_later || o.call != call);
        if !undone && self.wipe_is_heard(id) {
            return;
        }
        let mut rename = Rename {
            wipe,
            undone,
            own: of_this_app,
            waits: vec![],
        };
        let Renamed { from, to, .. } = rename.numbers();
        self.undo.renumber(from, to);
        if Some(project) != self.project {
            return self.wipe_followed(&rename);
        }
        self.renumber_canvas(from, to);
        self.layout_old = true;
        for &chat in &chats {
            self.agents.ask_again(chat);
            self.shells.ask_again(chat);
        }
        let chats = chats.into_iter().map(|node_id| Call::ChatNodes { node_id });
        rename.waits = [Call::CanvasGet {
            project_id: project,
        }]
        .into_iter()
        .chain(chats)
        .collect();
        self.view_calls.extend(rename.waits.iter().cloned());
        self.wipes.open.push(rename);
    }

    fn renumber_canvas(&mut self, from: NodeId, to: NodeId) {
        self.canvas.renumber(from, to);
        for layout in [&mut self.layout, &mut self.layout_stored]
            .into_iter()
            .flatten()
        {
            renumber(layout, from, to);
        }
        let derived = std::mem::take(&mut self.layout_derived).into_values();
        self.layout_derived = derived
            .map(|mut s| {
                renumber_section(&mut s, from, to);
                (s.root, s)
            })
            .collect();
    }

    pub(super) fn with_new_numbers(&self, layout: &mut CanvasLayout) {
        for Renamed { from, to, .. } in self.wipes.open.iter().map(Rename::numbers) {
            renumber(layout, from, to);
        }
    }

    pub(super) fn wipe_reads(&self, chat: NodeId) -> bool {
        let call = Call::ChatNodes { node_id: chat };
        self.wipes.open.iter().any(|r| r.waits.contains(&call))
    }

    pub(super) fn read_for_wipe(&mut self, call: &Call) -> Option<Renamed> {
        let mut open = self.wipes.open.iter_mut();
        let of = open.find(|r| r.waits.contains(call))?;
        of.waits.retain(|c| c != call);
        Some(of.numbers())
    }

    pub(crate) fn says_wiped(&self) -> bool {
        !self.status.is_empty() && self.status == self.wipes.said
    }

    pub(super) fn replaced_for_wipe(&mut self, chat: HashSet<NodeId>, was: Vec<Node>) {
        self.wipes.replaced.push((chat, was));
    }

    pub(super) fn settle_wipes(&mut self) {
        let open = &self.wipes.open;
        if open.is_empty() || open.iter().any(|r| !r.waits.is_empty()) {
            return;
        }
        let all = std::mem::take(&mut self.wipes.open);
        self.wipes.replaced.clear();
        for (i, r) in all.iter().enumerate() {
            let from = r.numbers().from;
            if !all[i + 1..].iter().any(|later| later.numbers().to == from) {
                self.window_leaves(r);
            }
            self.wipe_followed(r);
        }
        self.started_follow_their_replies();
        self.layout_came = true;
    }

    fn started_follow_their_replies(&mut self) {
        let shells = self.shells.all().filter_map(|s| {
            let chat_id = self.root_of(s.parent_node_id)?;
            (chat_id != s.chat_id).then(|| Shell {
                chat_id,
                ..s.clone()
            })
        });
        let agents = self.agents.all().filter_map(|a| {
            let chat_id = self.root_of(self.replies_above(a).last()?)?;
            (chat_id != a.chat_id).then(|| Agent {
                chat_id,
                ..a.clone()
            })
        });
        let (shells, agents): (Vec<_>, Vec<_>) = (shells.collect(), agents.collect());
        for shell in shells {
            self.shells.update(shell);
        }
        for agent in agents {
            self.agents.update(agent);
        }
    }

    fn window_leaves(&mut self, r: &Rename) {
        let Renamed { from, to, .. } = r.numbers();
        let head_at = |m: &Model| m.selected.and_then(|at| m.own_line(at)).map(|l| l.head);
        let tip = self.own_line(to).map(|l| l.tip);
        let words = (!r.undone).then(|| self.words_of_wipe(r));
        let said_there = self.status_scope() == Some(from);
        if tip.is_some() && head_at(self) == Some(from) {
            self.select(tip);
        }
        self.drop_subtree(from);
        let closed = head_at(self).and_then(|head| self.any_node(head));
        if closed.is_some_and(|n| n.content.off_canvas && n.content.detached_from == Some(to)) {
            self.select(tip);
        }
        if self.live_selected().is_none() {
            self.select_shown(None);
        }
        match words {
            Some(words) => {
                self.wipes.said.clone_from(&words);
                self.status = words;
                self.scope_status(Some(to));
            }
            None if said_there => self.status.clear(),
            None => {}
        }
    }

    fn words_of_wipe(&self, r: &Rename) -> String {
        let what = match self.is_wiped_branch(r.wipe.chat) {
            true => "branch",
            false => "chat",
        };
        let undo = if r.own { " (u undoes)" } else { "" };
        let map = crate::derive::KeptThreads::of(&self.threads, &self.nodes);
        let thread = map.list.iter().find(|t| t.head == r.wipe.chat);
        let replies = (thread.into_iter())
            .flat_map(|t| t.nodes.iter().map(|&i| &self.nodes[i]))
            .filter(|n| n.role == Role::Assistant);
        let ran_on: BTreeSet<AccountId> = replies.map(|n| n.account_id).collect();
        let on = |driver| ran_on.iter().any(|a| self.cli_of(*a).0 == driver);
        let copy = match (on(Driver::Codex), on(Driver::Antigravity)) {
            (true, true) => ". Codex and Antigravity keep their own copies",
            (true, false) => ". Codex keeps its own copy",
            (false, true) => ". Antigravity keeps its own copy",
            (false, false) => "",
        };
        format!("{what} {GONE_FOR_GOOD}{undo}{copy}")
    }

    fn wipe_followed(&mut self, r: &Rename) {
        self.wipes.followed.retain(|w| w.id != r.wipe.id);
        if !r.undone {
            self.wipes.followed.push(r.wipe);
        }
        self.wipes.renamed.push(r.numbers());
    }

    pub(crate) fn wiped_windows(&self) -> impl Iterator<Item = NodeId> {
        let wiped = self.wipes.renamed.iter().filter(|r| !r.undone);
        wiped.map(|r| r.from)
    }

    pub(crate) fn take_renamed(&mut self) -> Vec<Renamed> {
        std::mem::take(&mut self.wipes.renamed)
    }

    pub(super) fn leave_wipes(&mut self) {
        for r in std::mem::take(&mut self.wipes.open) {
            self.wipe_followed(&r);
        }
        self.wipes.replaced.clear();
    }

    pub(super) fn wipes_lost(&mut self) {
        for r in std::mem::take(&mut self.wipes.open).iter().rev() {
            let Renamed { from, to, .. } = r.numbers();
            self.undo.renumber(to, from);
            self.renumber_canvas(to, from);
        }
        let replaced = std::mem::take(&mut self.wipes.replaced);
        if !replaced.is_empty() {
            for (chat, was) in replaced.into_iter().rev() {
                self.nodes.retain(|n| !chat.contains(&n.id));
                self.nodes.extend(was);
            }
            self.reorder();
        }
        self.wipes.out.clear();
        (self.wipes.asked, self.wipes.waiting) = (false, None);
    }
}
