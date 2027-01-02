use super::*;
use crate::canvas::scene::WinId;
use crate::chat::slash::sessions::{OtherChat, OtherChats};
use crate::chat::slash::{Said, WIPE, WIPE_NOW, Work, words_of};
use crate::derive::NO_CHAT;
use crate::undo::Carried;
use clerse_protocol::{Agent, AgentStatus, Shell, ShellStatus, WaitingWipe, WipeId, Wiped};
use std::collections::VecDeque;

const GONE_FOR_GOOD: &str = "wiped: gone for good in 24 hours";
const WIPE_OF_UNKNOWN: &str = "wipe";
const NOT_KNOWN_YET: &str = "it is not known yet whether this chat is erased";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Wipe {
    pub id: WipeId,
    pub project: ProjectId,
    pub chat: NodeId,
    pub heir: NodeId,
}

#[derive(Debug)]
pub(super) struct Out {
    call: Call,
    project: ProjectId,
    head: Option<NodeId>,
    by: By,
    came: Came,
    asked_during: Option<Work>,
}

#[derive(Debug, Clone)]
enum By {
    Own,
    Step,
    Go(Target),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Came {
    Nothing,
    Answer,
    Event,
}

#[derive(Debug, Clone)]
struct Target {
    chat: NodeId,
    keep_window: bool,
    label: &'static str,
    name: Name,
}

#[derive(Debug, Clone, Default)]
struct Name {
    title: String,
    ran_on: BTreeSet<Driver>,
}

#[derive(Debug)]
struct Go {
    project: ProjectId,
    asker: Option<WinId>,
    step: Option<u64>,
    several: bool,
    left: VecDeque<Target>,
    done: Vec<(Target, WipeId)>,
    refused: Vec<Said>,
}

#[derive(Debug)]
pub struct Refused {
    pub asker: Option<WinId>,
    pub said: Vec<Said>,
    pub in_status: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Heir {
    Stands,
    Gone,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Asked {
    Elsewhere,
    Here,
    ByGo,
}

#[derive(Debug)]
struct Rename {
    wipe: Wipe,
    undone: bool,
    asked: Asked,
    name: Name,
    waits: Vec<Call>,
}

#[derive(Debug, Clone, Copy)]
pub struct Renamed {
    pub project: ProjectId,
    pub from: NodeId,
    pub to: NodeId,
    pub undone: bool,
}

#[derive(Default)]
pub(super) struct Wipes {
    asked: bool,
    waiting: Option<Vec<Wipe>>,
    followed: Vec<(Wipe, Heir)>,
    out: Vec<Out>,
    gos: VecDeque<Go>,
    open: Vec<Rename>,
    replaced: Vec<(HashSet<NodeId>, Vec<Node>)>,
    renamed: Vec<Renamed>,
    gone: Vec<NodeId>,
    refused: Option<(NodeId, Said)>,
    others_refused: Vec<Refused>,
    said: String,
}

impl Rename {
    fn numbers(&self) -> Renamed {
        self.wipe.numbers(self.undone)
    }
}

impl From<&WaitingWipe> for Wipe {
    fn from(w: &WaitingWipe) -> Self {
        Wipe {
            id: w.wipe_id,
            project: w.project_id,
            chat: w.node_id,
            heir: w.heir_id,
        }
    }
}

impl Wipe {
    fn numbers(&self, undone: bool) -> Renamed {
        let Wipe {
            project,
            chat,
            heir,
            ..
        } = *self;
        let (from, to) = if undone { (heir, chat) } else { (chat, heir) };
        Renamed {
            project,
            from,
            to,
            undone,
        }
    }

    fn unwipe(&self) -> Call {
        Call::ChatUnwipe { wipe_id: self.id }
    }

    fn is_asked_by(&self, call: &Call, undone: bool) -> bool {
        match call {
            Call::ChatUnwipe { wipe_id } => undone && *wipe_id == self.id,
            Call::ChatWipe { node_id, .. } => !undone && *node_id == self.chat,
            _ => false,
        }
    }
}

fn wipe_of(node_id: NodeId, keep_window: bool) -> Call {
    Call::ChatWipe {
        node_id,
        keep_window,
        now: false,
    }
}

pub(crate) fn label_of_wipes(chats: usize) -> String {
    match chats {
        1 => WIPE_OF_UNKNOWN.into(),
        all => format!("wipe {all} chats"),
    }
}

fn command_of(now: bool) -> &'static str {
    match now {
        true => WIPE_NOW,
        false => WIPE,
    }
}

pub(super) fn own_copies(ran_on: &BTreeSet<Driver>) -> &'static str {
    let on = |driver| ran_on.contains(&driver);
    match (on(Driver::Codex), on(Driver::Antigravity)) {
        (true, true) => ". Codex and Antigravity keep their own copies",
        (true, false) => ". Codex keeps its own copy",
        (false, true) => ". Antigravity keeps its own copy",
        (false, false) => "",
    }
}

impl Target {
    fn call(&self) -> Call {
        wipe_of(self.chat, self.keep_window)
    }
}

impl Name {
    fn quoted(&self) -> String {
        format!("\"{}\"", self.title)
    }
}

impl Go {
    fn line(&self) -> String {
        let what = match (&self.done[..], self.several) {
            ([(one, _)], false) => one.name.quoted(),
            ([_], true) => "1 chat".into(),
            (all, _) => format!("{} chats", all.len()),
        };
        let ran_on = self.done.iter().flat_map(|(t, _)| &t.name.ran_on);
        let copies = own_copies(&ran_on.copied().collect());
        format!("{what} {GONE_FOR_GOOD} (u undoes){copies}")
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
    pub fn wipes_request(&mut self) -> Option<Call> {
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

    pub fn wipe(&mut self, win: NodeId, now: bool) -> Vec<Call> {
        let head = self.own_line(win).map(|l| l.head);
        let Some(node_id) = head.filter(|head| !self.wipe_waits(*head)) else {
            if head.is_some_and(|head| self.is_looked_up(head)) {
                self.notice(NOT_KNOWN_YET.into());
            }
            return vec![];
        };
        let calls = vec![Call::ChatWipe {
            node_id,
            keep_window: true,
            now,
        }];
        self.wipe_goes_out(&calls, &By::Own);
        if let Some(project) = self.project.filter(|_| now) {
            self.erase_goes_out(project, node_id);
        }
        calls
    }

    pub fn other_chats(&self, typed_in: &[NodeId]) -> OtherChats {
        let map = crate::derive::KeptThreads::of(&self.threads, &self.nodes);
        let own = typed_in.iter().filter_map(|id| self.own_line(*id));
        let own: Vec<NodeId> = own.map(|l| l.head).collect();
        let mut sessions: HashMap<NodeId, Vec<String>> = HashMap::new();
        for n in &self.nodes {
            if let Some(session) = &n.claude_session_id {
                let shown = map.stand_in.get(&n.id).copied().unwrap_or(n.id);
                sessions.entry(shown).or_default().push(session.clone());
            }
        }
        let mut all = OtherChats::default();
        for t in &map.list {
            let nodes = || t.nodes.iter().map(|&i| &self.nodes[i]);
            let of_chat: BTreeSet<String> = (nodes())
                .filter_map(|n| sessions.remove(&n.id))
                .flatten()
                .collect();
            if own.contains(&t.head) {
                all.own_sessions.extend(of_chat);
                continue;
            }
            let messages = nodes().filter(|n| n.status != NodeStatus::Draft).count();
            let root = self.root_of(t.head).and_then(|id| self.index_of(id));
            let of_agent = root.is_none_or(|i| self.nodes[i].content.agent_id.is_some());
            if messages == 0 || of_agent || self.wipe_waits(t.head) {
                continue;
            }
            all.list.push(OtherChat {
                chat: t.head,
                title: crate::derive::name_of_window(self, t),
                last_used: nodes().map(|n| n.created_at).max().unwrap_or(0),
                messages: messages as u32,
                sessions: of_chat.into_iter().collect(),
            });
        }
        (all.list).sort_by_key(|c| std::cmp::Reverse((c.last_used, c.chat)));
        all
    }

    fn name_of(&self, head: NodeId) -> Name {
        let map = crate::derive::KeptThreads::of(&self.threads, &self.nodes);
        let Some(t) = map.list.iter().find(|t| t.head == head) else {
            return Name::default();
        };
        let nodes = t.nodes.iter().map(|&i| &self.nodes[i]);
        let replies = nodes.filter(|n| n.role == Role::Assistant);
        Name {
            title: crate::derive::name_of_window(self, t),
            ran_on: replies.map(|n| self.cli_of(n.account_id).0).collect(),
        }
    }

    pub fn wipe_others(&mut self, asker: Option<WinId>, chats: &[NodeId]) -> Vec<Call> {
        let mut chats: Vec<NodeId> = chats.to_vec();
        chats.retain(|chat| !self.wipe_waits(*chat));
        chats.sort_by_key(|chat| std::cmp::Reverse(self.windows_above(*chat)));
        let chats = chats.into_iter().map(|chat| (chat, false));
        self.wipe_in_turn(asker, None, chats.collect())
    }

    fn windows_above(&self, head: NodeId) -> usize {
        let above = |head: &NodeId| {
            let n = self.any_node(*head)?;
            let up = n.toward_chat().or(n.content.detached_from)?;
            self.own_line(up).map(|l| l.head)
        };
        std::iter::successors(Some(head), above).count()
    }

    pub(super) fn wipe_again(&mut self, step: u64, calls: &[Call]) -> Vec<Call> {
        let chats = calls.iter().filter_map(|call| match call {
            Call::ChatWipe {
                node_id,
                keep_window,
                ..
            } => Some((*node_id, *keep_window)),
            _ => None,
        });
        self.wipe_in_turn(None, Some(step), chats.collect())
    }

    fn wipe_in_turn(
        &mut self,
        asker: Option<WinId>,
        step: Option<u64>,
        chats: Vec<(NodeId, bool)>,
    ) -> Vec<Call> {
        let Some(project) = self.project else {
            return vec![];
        };
        let targets = chats.into_iter().map(|(chat, keep_window)| Target {
            chat,
            keep_window,
            label: self.wipe_label(chat),
            name: self.name_of(chat),
        });
        let left: VecDeque<Target> = targets.collect();
        self.wipes.gos.push_back(Go {
            project,
            asker,
            step,
            several: left.len() > 1,
            left,
            done: vec![],
            refused: vec![],
        });
        self.next_wipe_once_none_is_out().into_iter().collect()
    }

    fn next_wipe_once_none_is_out(&mut self) -> Option<Call> {
        let one_is_out = self.wipes.out.iter().any(|o| matches!(o.by, By::Go(_)));
        if one_is_out || !self.wipe_is_read() {
            return None;
        }
        while let Some(mut go) = self.wipes.gos.pop_front() {
            let Some(target) = go.left.pop_front() else {
                self.go_is_over(go);
                continue;
            };
            let call = target.call();
            self.wipes.out.push(Out {
                call: call.clone(),
                project: go.project,
                head: Some(target.chat),
                by: By::Go(target),
                came: Came::Nothing,
                asked_during: None,
            });
            self.wipes.gos.push_front(go);
            return Some(call);
        }
        None
    }

    pub(super) fn go_on_wiping(&mut self) {
        let next = self.next_wipe_once_none_is_out();
        self.view_calls.extend(next);
    }

    fn go_is_over(&mut self, go: Go) {
        let undo: Vec<Call> = (go.done.iter().rev())
            .map(|(_, wipe_id)| Call::ChatUnwipe { wipe_id: *wipe_id })
            .collect();
        let redo: Vec<Call> = go.done.iter().map(|(t, _)| t.call()).collect();
        for call in &undo {
            self.undo.drop_others(call, go.step);
        }
        let label = match &go.done[..] {
            [(one, _)] => one.label.into(),
            all => label_of_wipes(all.len()),
        };
        match go.step {
            Some(step) if undo.is_empty() => self.undo.drop_entry(step),
            Some(step) => {
                if let Some(e) = self.undo.entry_mut(step) {
                    (e.label, e.undo, e.redo) = (label, undo, redo);
                }
            }
            None if undo.is_empty() => {}
            None => {
                let step = Entry::new(label, undo, redo);
                (self.undo).push_doing(Surface::Canvas(go.project), step, &[]);
            }
        }
        let line = (Some(go.project) == self.project && !go.done.is_empty()).then(|| go.line());
        if let Some(line) = &line {
            self.say_wiped(line.clone(), None);
        }
        let again = |g: &&mut Go| go.asker.is_some() && g.asker == go.asker;
        if let Some(next) = self.wipes.gos.iter_mut().find(again) {
            next.refused.splice(0..0, go.refused);
        } else {
            self.tell_refused(go, line);
        }
    }

    fn tell_refused(&mut self, go: Go, line: Option<String>) {
        if go.refused.is_empty() {
            return;
        }
        let words = words_of(&go.refused);
        self.wipes.others_refused.push(Refused {
            asker: go.asker,
            in_status: match line {
                Some(line) => format!("{line}. {words}"),
                None => words,
            },
            said: go.refused,
        });
    }

    pub fn take_others_refused(&mut self) -> Vec<Refused> {
        std::mem::take(&mut self.wipes.others_refused)
    }

    pub(super) fn say_wiped(&mut self, words: String, scope: Option<NodeId>) {
        self.wipes.said.clone_from(&words);
        self.status = words;
        self.scope_status(scope);
    }

    pub fn is_empty_chat(&self, line: NodeId) -> bool {
        let tip = self.own_line(line).and_then(|l| self.any_node(l.tip));
        tip.is_some_and(|n| n.status == NodeStatus::Draft)
    }

    pub(super) fn step_goes_out(&mut self, calls: &[Call]) {
        self.wipe_goes_out(calls, &By::Step);
    }

    fn wipe_goes_out(&mut self, calls: &[Call], by: &By) {
        let Some(project) = self.project else { return };
        for call in calls.iter().filter(|c| is_wipe(c)) {
            let head = self.wiped_head(call);
            let erased_at_once = match call {
                Call::ChatWipe { node_id, now, .. } => now.then_some(*node_id),
                _ => None,
            };
            let asked_during = erased_at_once.and_then(|chat| self.work_in(chat));
            self.wipes.out.push(Out {
                call: call.clone(),
                project,
                head,
                by: by.clone(),
                came: Came::Nothing,
                asked_during,
            });
        }
    }

    fn wiped_head(&self, call: &Call) -> Option<NodeId> {
        match call {
            Call::ChatWipe { node_id, .. } => Some(*node_id),
            Call::ChatUnwipe { wipe_id } => self.undoable_wipe(*wipe_id).map(|w| w.heir),
            _ => None,
        }
    }

    pub(super) fn wipe_over(&mut self, call: &Call) -> Option<Out> {
        let i = self.wipes.out.iter().position(|o| o.call == *call)?;
        Some(self.wipes.out.remove(i))
    }

    fn wipe_waits(&self, head: NodeId) -> bool {
        let Wipes { out, open, gos, .. } = &self.wipes;
        out.iter().any(|o| o.head == Some(head))
            || open.iter().any(|r| r.numbers().from == head)
            || self.is_looked_up(head)
            || self.has_erased(head)
            || (gos.iter().flat_map(|g| &g.left)).any(|t| t.chat == head)
    }

    pub fn window_is_wiped(&self, node: NodeId) -> bool {
        let Wipes { out, open, .. } = &self.wipes;
        let any = !out.is_empty() || !open.is_empty() || self.erases_or_did();
        let waits = || (self.own_line(node)).is_some_and(|l| self.wipe_waits(l.head));
        any && (self.is_looked_up(node) || waits())
    }

    pub fn wipe_is_read(&self) -> bool {
        self.wipes.open.is_empty()
    }

    pub(super) fn wipe_unsettled(&self) -> bool {
        let mut out = self.wipes.out.iter();
        !self.wipe_is_read()
            || self.looks_up_a_wipe()
            || out.any(|o| Some(o.project) == self.project)
            || (self.wipes.gos.iter()).any(|g| Some(g.project) == self.project)
    }

    pub fn take_wipe_refused(&mut self) -> Option<(NodeId, Said)> {
        self.wipes.refused.take()
    }

    fn work_in(&self, chat: NodeId) -> Option<Work> {
        let mut all = [Work::Reply, Work::Agent, Work::Shell].into_iter();
        all.find(|work| self.still_works(chat, *work))
    }

    pub fn still_works(&self, chat: NodeId, work: Work) -> bool {
        let here = |reply| self.one_window(reply, chat);
        match work {
            Work::Reply => self.waits_for(chat).is_some(),
            Work::Agent => (self.agents.all())
                .filter(|a| a.status == AgentStatus::Running)
                .any(|a| self.reply_whose_cli_runs(a).is_some_and(here)),
            Work::Shell => (self.shells.all())
                .any(|s| s.status == ShellStatus::Running && here(s.parent_node_id)),
        }
    }

    fn reply_whose_cli_runs(&self, agent: &Agent) -> Option<NodeId> {
        let in_one_cli = self.up_from(agent).all(|a| a.account_id.is_none());
        let outermost = self.up_from(agent).last().filter(|_| in_one_cli)?;
        Some(outermost.parent_node_id)
    }

    pub(super) fn wipe_refused(&mut self, call: &Call, e: &RpcError) -> bool {
        if let Call::ChatWipe { node_id, .. } = call {
            self.wipe_not_done(*node_id);
        }
        let Some(out) = self.wipe_over(call) else {
            return false;
        };
        let busy = out.head.filter(|_| e.code == ErrorCode::Busy);
        let until_over =
            busy.and_then(|chat| Some((chat, self.work_in(chat).or(out.asked_during)?)));
        let refused = |words| Said { words, until_over };
        match (call, out.by) {
            (Call::ChatWipe { node_id, now, .. }, By::Own) => {
                self.wipes.refused = Some((*node_id, refused(sentence(&e.message))));
                self.returned.push((*node_id, command_of(*now).into()));
                true
            }
            (_, By::Go(target)) => {
                let why = format!("{}: {}", target.name.quoted(), sentence(&e.message));
                if let Some(go) = self.wipes.gos.front_mut() {
                    go.refused.push(refused(why));
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn wipe_back(&mut self, call: &Call) {
        let Some(out) = self.wipe_over(call) else {
            return;
        };
        if let Call::ChatWipe { node_id, now, .. } = call {
            self.wipe_not_done(*node_id);
            if matches!(out.by, By::Own) {
                self.returned.push((*node_id, command_of(*now).into()));
            }
        }
    }

    pub(super) fn wipe_answered(&mut self, call: &Call, value: Value, carried: Option<Carried>) {
        let Some(mut out) = self.wipe_over(call) else {
            return;
        };
        if let Call::ChatWipe { node_id, now, .. } = call {
            let Some(Wiped {
                wipe_id,
                heir_id,
                erased,
            }) = parse(value)
            else {
                self.wipe_not_told(*node_id);
                return self.unread(call);
            };
            let wipe = Wipe {
                id: wipe_id,
                project: out.project,
                chat: *node_id,
                heir: heir_id,
            };
            self.wipe_told(*node_id, wipe, erased);
            match (&out.by, self.wipes.gos.front_mut()) {
                _ if *now => {}
                (By::Go(target), Some(go)) => go.done.push((target.clone(), wipe_id)),
                _ => self.wipe_is_a_step(&out, wipe_id, heir_id, carried),
            }
        }
        if out.came != Came::Event {
            out.came = Came::Answer;
            self.wipes.out.push(out);
        }
    }

    fn undoable_wipe(&self, id: WipeId) -> Option<&Wipe> {
        let followed = self.wipes.followed.iter().map(|(w, _)| w);
        let mut all = followed.chain(self.wipes.waiting.iter().flatten());
        all.find(|w| w.id == id)
    }

    fn heir_stood(&self, id: WipeId) -> bool {
        let mut followed = self.wipes.followed.iter();
        followed.any(|(w, heir)| w.id == id && *heir == Heir::Stands)
    }

    fn wipe_is_heard(&self, id: WipeId) -> bool {
        let followed = self.wipes.followed.iter().map(|(w, _)| w);
        let mut all = followed.chain(self.wipes.open.iter().map(|r| &r.wipe));
        all.any(|w| w.id == id)
    }

    pub(super) fn redo_keeps_windows_that_stand_now(&mut self, step: &Entry) {
        let of_undo = step.undo.iter().filter_map(|call| match call {
            Call::ChatUnwipe { wipe_id } => self.undoable_wipe(*wipe_id),
            _ => None,
        });
        let window_stands: HashMap<NodeId, bool> = of_undo
            .map(|w| (w.chat, self.any_node(w.heir).is_some()))
            .collect();
        if window_stands.is_empty() {
            return;
        }
        let redo = self.undo.entry_mut(step.id()).map(|e| &mut e.redo);
        for call in redo.into_iter().flatten() {
            if let Call::ChatWipe {
                node_id,
                keep_window,
                ..
            } = call
                && let Some(stands) = window_stands.get(node_id)
            {
                *keep_window = *stands;
            }
        }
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

    fn wipe_to_name(&self, s: Surface, back: bool) -> Option<(&Entry, &Call)> {
        let step = self.undo.next(s, back)?;
        let calls = if back { &step.undo } else { &step.redo };
        let call = calls.iter().find(|c| is_wipe(c))?;
        (!back || step.label == WIPE_OF_UNKNOWN).then_some((step, call))
    }

    pub(super) fn wipe_name_is_unread(&self, s: Surface, back: bool) -> bool {
        self.wipe_to_name(s, back).is_some_and(|(_, call)| {
            let no_heir = self.wiped_head(call).is_none() && self.wipes.waiting.is_none();
            no_heir || self.nodes_of != self.project
        })
    }

    pub(super) fn name_wipe_step(&mut self, s: Surface, back: bool) {
        let one = |(step, _): &(&Entry, &Call)| step.redo.len() == 1;
        let Some((step, call)) = self.wipe_to_name(s, back).filter(one) else {
            return;
        };
        let id = step.id();
        if let Some(head) = self.wiped_head(call) {
            let label = match back {
                true => self.label_by_heir(head),
                false => self.wipe_label(head),
            };
            self.undo.rename(id, label);
        }
    }

    pub(super) fn wipe_waits_no_more(&mut self, erased: impl Fn(NodeId) -> bool) {
        if let Some(waiting) = &mut self.wipes.waiting {
            waiting.retain(|w| !erased(w.chat));
        }
    }

    pub(super) fn wipes_that_left(
        &self,
        is_heir: impl Fn(NodeId) -> bool,
    ) -> HashMap<WipeId, NodeId> {
        let followed = self.wipes.followed.iter().map(|(w, _)| w);
        let all = followed.chain(self.wipes.waiting.iter().flatten());
        let left = all.filter(|w| is_heir(w.heir));
        left.map(|w| (w.id, w.chat)).collect()
    }

    pub(super) fn wipes_listed(&mut self, all: Vec<WaitingWipe>) {
        let listed = all;
        let all: Vec<Wipe> = listed.iter().map(Wipe::from).collect();
        self.wipes.waiting = Some(all.clone());
        self.wipes_tell(&all);
        self.forget_deleted();
        self.wiped_text_listed(&listed);
        self.follow_missed_wipes();
        if self.list_is_for_a_check() {
            return;
        }
        let here = |w: &&Wipe| Some(w.project) == self.project && !self.has_erased(w.heir);
        let here: Vec<Wipe> = all.iter().rev().filter(here).copied().collect();
        for w in here {
            let redo = vec![wipe_of(w.chat, true)];
            let step = Entry::new(WIPE_OF_UNKNOWN, vec![w.unwipe()], redo);
            self.undo.put_below(Surface::Canvas(w.project), step);
        }
    }

    pub(super) fn follow_missed_wipes(&mut self) {
        let Some(waiting) = self.wipes.waiting.as_ref().filter(|_| self.wipe_is_read()) else {
            return;
        };
        let here = |id| self.any_node(id).is_some();
        let followed = &self.wipes.followed;
        let is_new = |w: &&Wipe| followed.iter().all(|(f, _)| f.id != w.id);
        let wiped = (waiting.iter().chain(self.erased_wipes()))
            .filter(|w| is_new(w) && here(w.heir) && !here(w.chat))
            .map(|w| (*w, Heir::Stands, false));
        let comes = |chat| here(chat) || waiting.iter().any(|w| w.chat == chat);
        let back = (followed.iter())
            .filter(|(w, _)| waiting.iter().all(|o| o.id != w.id))
            .filter(|(w, _)| comes(w.chat) && !here(w.heir))
            .map(|(w, heir)| (*w, *heir, true));
        let missed: Vec<_> = back.chain(wiped).collect();
        for (wipe, heir, undone) in missed {
            if heir == Heir::Stands {
                let Renamed { from, to, .. } = wipe.numbers(undone);
                self.undo.renumber(from, to);
            }
            self.wipe_followed(wipe, undone, heir);
        }
    }

    pub(super) fn listed_wipe(&self, call: &Call) -> bool {
        let mut waiting = self.wipes.waiting.iter().flatten();
        waiting.any(|w| w.is_asked_by(call, false) || w.is_asked_by(call, true))
    }

    pub(super) fn waiting_chats(&self) -> Option<HashSet<NodeId>> {
        let waiting = self.wipes.waiting.as_ref()?;
        Some(waiting.iter().map(|w| w.chat).collect())
    }

    pub fn may_come_back(&self, project: ProjectId, node: NodeId) -> bool {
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
        let (mut ours, mut typed_here) = (None, false);
        let mut out = self.wipes.out.iter_mut();
        let asked = match out.find(|o| wipe.is_asked_by(&o.call, undone)) {
            Some(out) => {
                ours = Some(out.came);
                if out.came == Came::Nothing {
                    out.came = Came::Event;
                }
                typed_here = matches!(out.by, By::Own);
                match out.by {
                    By::Go(_) => Asked::ByGo,
                    By::Own | By::Step => Asked::Here,
                }
            }
            None if (self.undo).takes_back(Surface::Canvas(project), &wipe.unwipe()) => {
                ours = Some(Came::Answer);
                Asked::Here
            }
            None => Asked::Elsewhere,
        };
        match undone {
            true => self.wipe_undone(wipe),
            false if self.wipe_is_heard(id) => {}
            false => self.wipe_heard(wipe, ours, typed_here),
        }
        match undone {
            true => self.erasing.texts.chat_is_back(chat),
            false if self.has_erased(chat) => {}
            false => self.text_waits_with(project, chat),
        }
        (self.wipes.out).retain(|o| o.came != Came::Answer || !wipe.is_asked_by(&o.call, undone));
        let heard = self.wipe_is_heard(id);
        if Some(project) != self.project || (!undone && heard) {
            return self.go_on_wiping();
        }
        if undone && !heard && self.any_node(heir).is_some() {
            self.wipes.followed.push((wipe, Heir::Stands));
        }
        if !undone {
            self.forget_who_left();
        }
        let mut rename = Rename {
            wipe,
            undone,
            asked,
            name: self.name_of(chat),
            waits: vec![],
        };
        let Renamed { from, to, .. } = rename.numbers();
        self.undo.renumber(from, to);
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

    pub fn says_wiped(&self) -> bool {
        !self.status.is_empty() && self.status == self.wipes.said
    }

    pub(super) fn replaced_for_wipe(&mut self, chat: HashSet<NodeId>, was: Vec<Node>) {
        self.wipes.replaced.push((chat, was));
    }

    pub(super) fn settle_wipes(&mut self) {
        let open = &self.wipes.open;
        let waits =
            |r: &Rename| !r.waits.is_empty() || (!r.undone && self.is_looked_up(r.wipe.chat));
        if open.is_empty() || open.iter().any(waits) {
            return;
        }
        let all = std::mem::take(&mut self.wipes.open);
        self.wipes.replaced.clear();
        for (i, r) in all.iter().enumerate() {
            let Renamed { from, to, .. } = r.numbers();
            let later = || all[i + 1..].iter().map(Rename::numbers);
            let stands = match r.undone {
                true => self.heir_stood(r.wipe.id),
                false => self.any_node(to).is_some() || later().any(|l| l.from == to),
            };
            let heir = if stands { Heir::Stands } else { Heir::Gone };
            if heir == Heir::Gone && !r.undone {
                self.undo.renumber(to, from);
                self.renumber_canvas(to, from);
            }
            if !later().any(|l| l.to == from) {
                self.window_leaves(r, heir);
            }
            self.wipe_followed(r.wipe, r.undone, heir);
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

    fn window_leaves(&mut self, r: &Rename, heir: Heir) {
        let Renamed { from, to, .. } = r.numbers();
        let head_at = |m: &Model| m.selected.and_then(|at| m.own_line(at)).map(|l| l.head);
        let tip = self.own_line(to).map(|l| l.tip);
        let tells = !r.undone && r.asked != Asked::ByGo;
        let words = tells.then(|| self.words_of_wipe(r, heir));
        let said_there = self.status_scope() == Some(from);
        if tip.is_some() && head_at(self) == Some(from) {
            self.select(tip);
        }
        self.drop_subtree(from);
        if heir == Heir::Gone && !r.undone {
            self.wipes.gone.push(from);
        }
        let closed = head_at(self).and_then(|head| self.any_node(head));
        if closed.is_some_and(|n| n.content.off_canvas && n.content.detached_from == Some(to)) {
            self.select(tip);
        }
        if self.live_selected().is_none() {
            self.select_shown(None);
        }
        match words {
            Some(words) => self.say_wiped(words, (heir == Heir::Stands).then_some(to)),
            None if said_there => self.status.clear(),
            None => {}
        }
    }

    fn words_of_wipe(&self, r: &Rename, heir: Heir) -> String {
        if let Some(said) = self.said_of_wiped(r.wipe.chat) {
            return said;
        }
        let what = match (heir, self.is_wiped_branch(r.wipe.chat)) {
            (Heir::Gone, _) => r.name.quoted(),
            (Heir::Stands, true) => "branch".into(),
            (Heir::Stands, false) => "chat".into(),
        };
        let undo = match r.asked {
            Asked::Elsewhere => "",
            Asked::Here | Asked::ByGo => " (u undoes)",
        };
        format!("{what} {GONE_FOR_GOOD}{undo}{}", own_copies(&r.name.ran_on))
    }

    fn wipe_followed(&mut self, wipe: Wipe, undone: bool, heir: Heir) {
        self.wipes.followed.retain(|(w, _)| w.id != wipe.id);
        if !undone {
            self.wipes.followed.push((wipe, heir));
        }
        if heir == Heir::Stands {
            self.wipes.renamed.push(wipe.numbers(undone));
        }
    }

    pub fn wiped_windows(&self) -> impl Iterator<Item = NodeId> {
        let wiped = self.wipes.renamed.iter().filter(|r| !r.undone);
        wiped.map(|r| r.from).chain(self.wipes.gone.iter().copied())
    }

    pub fn take_gone(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.wipes.gone)
    }

    pub fn take_renamed(&mut self) -> Vec<Renamed> {
        std::mem::take(&mut self.wipes.renamed)
    }

    fn take_renames_to_swap_back(&mut self) -> Vec<Renamed> {
        let mut open = std::mem::take(&mut self.wipes.open);
        open.retain(|r| !r.undone || self.heir_stood(r.wipe.id));
        open.iter().map(Rename::numbers).collect()
    }

    pub(super) fn leave_wipes(&mut self) {
        for Renamed { from, to, .. } in self.take_renames_to_swap_back().into_iter().rev() {
            self.undo.renumber(to, from);
        }
        self.wipes.replaced.clear();
    }

    pub(super) fn wipes_are_open(&self) -> bool {
        let w = &self.wipes;
        !(w.out.is_empty() && w.gos.is_empty() && w.open.is_empty() && w.replaced.is_empty())
    }

    pub(super) fn wipes_lost(&mut self) {
        for Renamed { from, to, .. } in self.take_renames_to_swap_back().into_iter().rev() {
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
        for go in std::mem::take(&mut self.wipes.gos) {
            if let Some(step) = go.step {
                self.undo.drop_entry(step);
            }
            for target in &go.left {
                self.lost_click(&target.call(), false);
            }
            self.tell_refused(go, None);
        }
        self.wipe_reads_lost();
    }

    pub(super) fn wipe_reads_lost(&mut self) {
        self.checks_lost();
        (self.wipes.asked, self.wipes.waiting) = (false, None);
    }
}
