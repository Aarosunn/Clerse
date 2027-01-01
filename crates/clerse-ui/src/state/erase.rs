use super::wipe::{Came, Wipe};
use super::wiped_text::WipedText;
use super::*;
use crate::canvas::scene::WinId;
use clerse_protocol::{ErasedNow, SessionStays, WhyStays, WipeId};

const SESSION_CAN_STAY: &str = "erased, but a session file with its words can still be on the disk";
const NEEDED: &str = "erased, but its session file stays: another chat or branch still needs it";
const TRASH_ON_OTHER_DISK: &str =
    "erased, but its session file stays: the trash is on another disk";
const IN_USE: &str = "erased, but its session file stays: it is still in use";
const TRACES: &str = "erased, but traces of it can stay on the disk until Clerse has cleaned up";
const NOTHING_LEFT: &str =
    "erased, no undo: cards, branches, the trash and copies elsewhere can still hold its words";
const UNKNOWN: &str = "wiped, but it cannot be told whether it is erased for good";
const ERASE: &str = "erase a chat";

#[derive(Debug, Clone)]
pub(crate) struct Parts {
    pub project: ProjectId,
    pub head: NodeId,
    pub sent: HashSet<String>,
    pub typed_here: bool,
    pub(super) made: HashMap<NodeId, Option<i64>>,
    cards: HashSet<ViewId>,
    asides: HashSet<AsideId>,
    wipes_before: HashMap<WipeId, NodeId>,
    ran_on: BTreeSet<Driver>,
    is_branch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Answer,
    Lost,
    Nodes,
    List,
    Undone,
}

#[derive(Debug)]
struct Check {
    parts: Parts,
    wipe: Option<Wipe>,
    now: bool,
    stage: Stage,
}

#[derive(Debug)]
struct Erased {
    chat: NodeId,
    wipe: Option<Wipe>,
}

#[derive(Debug)]
struct Unread {
    erased: Parts,
    missing: Option<Deleted>,
}

type Deleted = HashMap<NodeId, NodeId>;

#[derive(Default)]
pub(super) struct Erasing {
    checks: Vec<Check>,
    lists_for_checks: u32,
    erased: Vec<Erased>,
    unread: Vec<Unread>,
    said: Vec<(NodeId, String)>,
    to_forget: Vec<Parts>,
    typed_stays: Option<(String, String)>,
    pub(super) texts: WipedText,
    nodes_gone: Deleted,
    cards_seen: HashMap<ViewId, OwnersOfCard>,
    asides_seen: HashMap<AsideId, OwnersOfAside>,
}

type OwnersOfCard = [Option<NodeId>; 3];
type OwnersOfAside = (Option<NodeId>, Option<ViewId>);

fn owners_of_card(v: &clerse_protocol::View) -> OwnersOfCard {
    [v.node_id, v.linked_id, v.item.node_id]
}

impl Parts {
    pub(crate) fn has(&self, node: NodeId) -> bool {
        self.made.contains_key(&node)
    }

    pub(crate) fn has_window(&self, win: WinId) -> bool {
        self.has(win as NodeId)
    }

    pub(crate) fn has_text(&self, u: &unsent::Unsent) -> bool {
        let same = |n: unsent::Made| {
            let made = self.made.get(&n.id);
            made.is_some_and(|at| at.is_none_or(|at| at == n.at))
        };
        !u.on_card() && u.node.is_some_and(same)
    }

    pub(crate) fn ends_wipe(&self, call: &Call) -> bool {
        match call {
            Call::ChatUnwipe { wipe_id } => self.wipes_before.contains_key(wipe_id),
            Call::ChatWipe { node_id, .. } => {
                self.has(*node_id) || self.wipes_before.values().any(|chat| chat == node_id)
            }
            _ => false,
        }
    }

    pub(crate) fn is_named_by(&self, call: &Call) -> bool {
        let node = |id: &Option<NodeId>| id.is_some_and(|id| self.has(id));
        match call {
            Call::ChatUpdate { node_id, .. }
            | Call::ChatCanvas { node_id, .. }
            | Call::ChatClear { node_id }
            | Call::ChatWipe { node_id, .. }
            | Call::ReplyUpdate { node_id, .. }
            | Call::NodeDelete { node_id }
            | Call::NodeRestore { node_id }
            | Call::BranchDock { node_id, .. }
            | Call::CanvasShow { node_id, .. }
            | Call::CanvasPin { node_id, .. }
            | Call::TurnRestore { node_id } => self.has(*node_id),
            Call::AsideDelete { aside_id } | Call::AsideRestore { aside_id } => {
                self.asides.contains(aside_id)
            }
            Call::ViewCreate {
                node_id,
                linked_id,
                item,
                ..
            } => node(node_id) || node(linked_id) || node(&item.node_id),
            Call::ViewUpdate {
                view_id,
                linked_id,
                item,
                ..
            } => {
                self.cards.contains(view_id)
                    || node(linked_id)
                    || item.as_ref().is_some_and(|item| node(&item.node_id))
            }
            Call::ViewDelete { view_id } | Call::ViewRestore { view_id } => {
                self.cards.contains(view_id)
            }
            _ => false,
        }
    }

    fn what(&self) -> &'static str {
        match self.is_branch {
            true => "branch",
            false => "chat",
        }
    }

    fn line(&self, words: &str) -> String {
        let copies = wipe::own_copies(&self.ran_on);
        format!("{} {words}{copies}", self.what())
    }

    fn line_of(&self, told: Option<ErasedNow>) -> String {
        let stays = told.as_ref().and_then(own_session_stays);
        self.line(match (&stays, told) {
            (Some(stays), _) => stays,
            (None, Some(e)) if e.log_emptied && e.old_words_gone => NOTHING_LEFT,
            _ => TRACES,
        })
    }
}

fn own_session_stays(told: &ErasedNow) -> Option<String> {
    let is_own = |s: &&SessionStays| s.why != WhyStays::OtherCli;
    let own = told.stays.iter().filter(is_own);
    let of_other_clis = told.stays.len() - own.clone().count();
    if told.sessions_left as usize <= of_other_clis {
        return None;
    }
    let told_of = own.min_by_key(|s| (s.tried_again, s.why));
    let line = match told_of.map(|s| s.why) {
        Some(WhyStays::Needed) => NEEDED,
        Some(WhyStays::TrashOnOtherDisk) => TRASH_ON_OTHER_DISK,
        Some(WhyStays::InUse) => IN_USE,
        Some(WhyStays::OtherCli | WhyStays::Other) | None => SESSION_CAN_STAY,
    };
    Some(match told_of.is_some_and(|s| s.tried_again) {
        true => format!("{line}; Clerse tries again every hour"),
        false => line.into(),
    })
}

impl Check {
    fn holds_the_window(&self) -> bool {
        match self.stage {
            Stage::Answer => self.now,
            Stage::Lost | Stage::Nodes | Stage::List => true,
            Stage::Undone => false,
        }
    }
}

fn nodes_of_window(nodes: &[Node], head: NodeId) -> HashMap<NodeId, Option<i64>> {
    let at = |id| nodes.iter().find(|n| n.id == id);
    let is_fork = |n: &Node| {
        let first = n.content.resend_of.and_then(at);
        first.unwrap_or(n).is_branch()
    };
    let attempts = crate::derive::attempts_of(nodes, head).into_iter();
    let mut own: HashMap<NodeId, Option<i64>> = attempts
        .map(|id| (id, at(id).map(|n| n.created_at)))
        .collect();
    for n in nodes {
        if n.parent_id.is_some_and(|up| own.contains_key(&up)) && !is_fork(n) {
            own.insert(n.id, Some(n.created_at));
        }
    }
    own
}

impl Model {
    pub(super) fn parts_of(&self, project: ProjectId, head: NodeId, typed_here: bool) -> Parts {
        let mut lists = std::iter::once(&self.nodes).chain(self.menu_nodes.values());
        let nodes = lists.find(|all| all.iter().any(|n| n.id == head));
        let nodes = nodes.map_or(&[][..], Vec::as_slice);
        let made = match nodes.is_empty() {
            true => HashMap::from([(head, None)]),
            false => nodes_of_window(nodes, head),
        };
        let own = || nodes.iter().filter(|n| made.contains_key(&n.id));
        let cli = |account| self.cli_of(account).0;
        let of_own = |id: Option<NodeId>| id.is_some_and(|id| made.contains_key(&id));
        let asides = || self.asides.iter().filter(|a| of_own(a.node_id));
        let ran = own()
            .filter(|n| n.role == Role::Assistant)
            .map(|n| n.account_id);
        let asked = asides().map(|a| a.account_id);
        let (cards, asides) = self.things_of(&made);
        Parts {
            project,
            head,
            typed_here,
            sent: own()
                .filter(|n| n.role == Role::User)
                .map(|n| n.content.text.trim().to_owned())
                .collect(),
            cards,
            asides,
            wipes_before: self.wipes_that_left(|heir| made.contains_key(&heir)),
            ran_on: ran.chain(asked).map(cli).collect(),
            is_branch: self.any_node(head).is_some_and(Node::is_branch),
            made,
        }
    }

    fn things_of(
        &self,
        made: &HashMap<NodeId, Option<i64>>,
    ) -> (HashSet<ViewId>, HashSet<AsideId>) {
        let of_own = |id: &Option<NodeId>| id.is_some_and(|id| made.contains_key(&id));
        let mut cards = self.erasing.cards_seen.clone();
        cards.extend(self.views.iter().map(|v| (v.id, owners_of_card(v))));
        cards.retain(|_, owners| owners.iter().any(of_own));
        let card_is_gone =
            |id: ViewId| cards.contains_key(&id) && !self.views.iter().any(|v| v.id == id);
        let mut asides = self.erasing.asides_seen.clone();
        asides.retain(|_, (node, card)| of_own(node) || card.is_some_and(card_is_gone));
        (cards.into_keys().collect(), asides.into_keys().collect())
    }

    fn missing_nodes(&mut self) -> Deleted {
        let mut missing = std::mem::take(&mut self.erasing.nodes_gone);
        missing.retain(|id, _| self.any_node(*id).is_none());
        self.erasing.nodes_gone.clone_from(&missing);
        missing
    }

    fn deleted_from(
        &self,
        erased: &Parts,
        missing: &Deleted,
        waiting: &HashSet<NodeId>,
    ) -> HashMap<NodeId, Option<i64>> {
        let mut missing = missing.clone();
        missing.retain(|id, _| !waiting.contains(id) && !erased.has(*id));
        let mut deleted = HashMap::new();
        loop {
            let under = missing.extract_if(|_, up| erased.has(*up) || deleted.contains_key(up));
            let under: Vec<_> = under.map(|(id, _)| (id, None)).collect();
            if under.is_empty() {
                return deleted;
            }
            deleted.extend(under);
        }
    }

    fn add_nodes(&self, parts: &mut Parts, nodes: HashMap<NodeId, Option<i64>>) {
        parts.made.extend(nodes);
        let (cards, asides) = self.things_of(&parts.made);
        parts.cards.extend(cards);
        parts.asides.extend(asides);
        let before = self.wipes_that_left(|heir| parts.has(heir));
        parts.wipes_before.extend(before);
    }

    fn look_for_deleted_later(&mut self, erased: Parts, missing: Option<Deleted>) {
        let project_id = erased.project;
        if missing.is_none() && self.project != Some(project_id) {
            self.view_calls.push(Call::NodeList { project_id });
        }
        self.erasing.unread.push(Unread { erased, missing });
    }

    pub(super) fn nodes_listed(&mut self, project: ProjectId) {
        let of = |u: &Unread| u.erased.project == project;
        if !self.erasing.unread.iter().any(of) {
            return;
        }
        let missing = self.missing_nodes();
        for unread in self.erasing.unread.iter_mut().filter(|u| of(u)) {
            unread.missing = Some(missing.clone());
        }
        let list = self.list_for_a_check();
        self.view_calls.push(list);
    }

    pub(super) fn list_for_a_check(&mut self) -> Call {
        self.erasing.lists_for_checks += 1;
        Call::WipeList {}
    }

    pub(super) fn forget_deleted(&mut self) {
        let Some(waiting) = self.waiting_chats() else {
            return;
        };
        let read = |u: &mut Unread| u.missing.is_some();
        let read: Vec<Unread> = self.erasing.unread.extract_if(.., read).collect();
        for Unread { erased, missing } in read {
            let missing = missing.unwrap_or_default();
            let deleted = self.deleted_from(&erased, &missing, &waiting);
            if deleted.is_empty() {
                continue;
            }
            let mut gone = Parts {
                sent: HashSet::new(),
                typed_here: false,
                made: HashMap::new(),
                cards: HashSet::new(),
                asides: HashSet::new(),
                wipes_before: HashMap::new(),
                ..erased
            };
            self.add_nodes(&mut gone, deleted);
            self.forget(gone);
        }
    }

    pub(super) fn forget(&mut self, gone: Parts) {
        self.undo.forget(&gone);
        self.forget_words(&gone);
        self.erasing.to_forget.push(gone);
    }

    pub(super) fn erase_goes_out(&mut self, project: ProjectId, head: NodeId) {
        let parts = self.parts_of(project, head, true);
        self.erasing.checks.push(Check {
            parts,
            wipe: None,
            now: true,
            stage: Stage::Answer,
        });
    }

    pub(super) fn wipe_heard(&mut self, wipe: Wipe, ours: Option<Came>, typed_here: bool) {
        if self.has_erased(wipe.chat) {
            return;
        }
        self.erasing.said.retain(|(chat, _)| *chat != wipe.chat);
        let mut checks = self.erasing.checks.iter_mut();
        if let Some(check) = checks.find(|c| c.parts.has(wipe.chat)) {
            check.wipe = Some(wipe);
            return;
        }
        let stage = match ours {
            Some(Came::Answer) => return,
            Some(Came::Nothing | Came::Event) => Stage::Answer,
            None => Stage::Nodes,
        };
        let parts = self.parts_of(wipe.project, wipe.chat, typed_here);
        self.erasing.checks.push(Check {
            parts,
            wipe: Some(wipe),
            now: false,
            stage,
        });
        if stage == Stage::Nodes {
            let node_id = wipe.chat;
            self.view_calls.push(Call::ChatNodes { node_id });
        }
    }

    pub(super) fn wipe_undone(&mut self, wipe: Wipe) {
        let erasing = &mut self.erasing;
        erasing.nodes_gone.remove(&wipe.chat);
        for missing in erasing.unread.iter_mut().filter_map(|u| u.missing.as_mut()) {
            missing.remove(&wipe.chat);
        }
        erasing.said.retain(|(chat, _)| *chat != wipe.chat);
        let its = |c: &Check| c.wipe.is_some_and(|w| w.id == wipe.id);
        (erasing.checks).retain(|c| !its(c) || c.stage == Stage::Nodes);
        for check in erasing.checks.iter_mut().filter(|c| its(c)) {
            check.stage = Stage::Undone;
        }
    }

    fn take_check(&mut self, is: impl Fn(&Check) -> bool) -> Option<Check> {
        let i = self.erasing.checks.iter().position(is)?;
        Some(self.erasing.checks.remove(i))
    }

    fn take_unanswered(&mut self, node: NodeId) -> Option<Check> {
        self.take_check(|c| c.stage == Stage::Answer && c.parts.has(node))
    }

    pub(super) fn wipe_told(&mut self, node: NodeId, wipe: Wipe, erased: Option<ErasedNow>) {
        let Some(mut check) = self.take_unanswered(node) else {
            return;
        };
        check.wipe = Some(wipe);
        match erased {
            Some(_) => self.is_erased(check, erased),
            None if check.now => self.look_whether_it_stands(check),
            None => {}
        }
    }

    pub(super) fn wipe_not_told(&mut self, node: NodeId) {
        if let Some(check) = self.take_unanswered(node) {
            self.look_whether_it_stands(check);
        }
    }

    pub(super) fn wipe_not_done(&mut self, node: NodeId) {
        let of = |c: &Check| matches!(c.stage, Stage::Answer | Stage::Lost) && c.parts.has(node);
        if let Some(mut check) = self.take_check(of).filter(|c| c.wipe.is_some()) {
            check.now = false;
            self.look_whether_it_stands(check);
        }
    }

    fn look_whether_it_stands(&mut self, mut check: Check) {
        check.stage = match self.connected {
            true => Stage::Nodes,
            false => Stage::Lost,
        };
        if self.connected {
            let node_id = check.parts.head;
            self.view_calls.push(Call::ChatNodes { node_id });
        }
        self.erasing.checks.push(check);
    }

    pub(super) fn checks_lost(&mut self) {
        let erasing = &mut self.erasing;
        erasing.lists_for_checks = 0;
        erasing.texts.connection_lost();
        erasing.checks.retain(|c| c.stage != Stage::Undone);
        for check in &mut erasing.checks {
            check.stage = Stage::Lost;
        }
        for unread in &mut erasing.unread {
            unread.missing = None;
        }
    }

    pub(super) fn checks_again(&mut self) -> Vec<Call> {
        let lost = self.erasing.checks.iter_mut();
        lost.filter(|c| c.stage == Stage::Lost)
            .map(|check| {
                check.stage = Stage::Nodes;
                Call::ChatNodes {
                    node_id: check.parts.head,
                }
            })
            .collect()
    }

    pub(super) fn tells_whether_it_stands(
        &mut self,
        node: NodeId,
        result: &Result<Value, RpcError>,
    ) -> bool {
        let asked = |c: &Check| matches!(c.stage, Stage::Nodes | Stage::Undone);
        let Some(mut check) = self.take_check(|c| asked(c) && c.parts.head == node) else {
            return false;
        };
        match result {
            _ if check.stage == Stage::Undone => {}
            Ok(_) if check.now => self.not_erased(),
            Ok(_) => {}
            Err(e) if e.code == ErrorCode::NotFound => {
                check.stage = Stage::List;
                self.erasing.checks.push(check);
                let list = self.list_for_a_check();
                self.view_calls.push(list);
            }
            Err(_) => self.cannot_be_told(&check),
        }
        true
    }

    fn not_erased(&mut self) {
        self.lost_said.retain(|said| *said != (ERASE, false));
        self.not_done(ERASE, true);
    }

    fn cannot_be_told(&mut self, check: &Check) {
        let line = check.parts.line(UNKNOWN);
        let chat = check.wipe.map_or(check.parts.head, |w| w.chat);
        if check.now {
            self.say_wiped(line.clone(), None);
        }
        self.erasing.said.push((chat, line));
    }

    fn take_listed_checks(&mut self) -> Vec<Check> {
        let listed = |c: &mut Check| c.stage == Stage::List;
        self.erasing.checks.extract_if(.., listed).collect()
    }

    pub(super) fn list_is_for_a_check(&mut self) -> bool {
        let lists = &mut self.erasing.lists_for_checks;
        let is = *lists > 0;
        *lists -= u32::from(is);
        is
    }

    pub(super) fn wipes_tell(&mut self, waiting: &[Wipe]) {
        for check in self.take_listed_checks() {
            match waiting.iter().any(|w| check.parts.has(w.chat)) {
                false => self.is_erased(check, None),
                true if check.now => self.not_erased(),
                true => {}
            }
        }
    }

    pub(super) fn wipes_tell_nothing(&mut self) -> bool {
        let for_a_check = self.list_is_for_a_check();
        self.erasing.texts.list_failed();
        let checks = self.take_listed_checks();
        for check in &checks {
            self.cannot_be_told(check);
        }
        for_a_check && checks.is_empty()
    }

    pub(super) fn add_deleted(&mut self, parts: &mut Parts, chat: NodeId) {
        let missing = (self.has_read_nodes_of(parts.project)).then(|| self.missing_nodes());
        let deleted = match (&missing, self.waiting_chats()) {
            (Some(missing), Some(waiting)) => self.deleted_from(parts, missing, &waiting),
            _ => {
                let erased = Parts {
                    head: chat,
                    ..parts.clone()
                };
                self.look_for_deleted_later(erased, missing);
                HashMap::new()
            }
        };
        self.add_nodes(parts, deleted);
    }

    fn is_erased(&mut self, check: Check, told: Option<ErasedNow>) {
        let Check {
            mut parts,
            wipe,
            now,
            ..
        } = check;
        let chat = wipe.map_or(parts.head, |w| w.chat);
        self.add_deleted(&mut parts, chat);
        self.erasing.texts.is_forgotten(&parts);
        let line = parts.line_of(told);
        if now {
            self.lost_said.retain(|said| *said != (ERASE, false));
        }
        if now || Some(parts.project) == self.project {
            self.say_wiped(line.clone(), None);
        }
        self.wipe_waits_no_more(|chat| parts.has(chat));
        self.erasing.said.push((chat, line));
        self.erasing.erased.push(Erased { chat, wipe });
        self.forget(parts);
    }

    pub(crate) fn take_erased(&mut self) -> Vec<Parts> {
        std::mem::take(&mut self.erasing.to_forget)
    }

    pub(crate) fn heir_is_known(&self, gone: &Parts) -> bool {
        let mut erased = self.erasing.erased.iter();
        erased.any(|e| gone.has(e.chat) && e.wipe.is_some())
    }

    pub(crate) fn typed_stays(&mut self, gone: &Parts, why: &str) {
        let whole = gone.line(NOTHING_LEFT);
        let now = gone.line(&format!(
            "erased, but what was typed in it is still on the disk: {why}"
        ));
        let of = |chat| gone.head == chat || gone.has(chat);
        let mut said = self.erasing.said.iter_mut();
        if let Some((_, line)) = said.find(|(chat, line)| of(*chat) && *line == whole) {
            line.clone_from(&now);
            self.erasing.typed_stays = Some((now.clone(), whole.clone()));
            if self.status == whole {
                let scope = self.status_scope();
                self.say_wiped(now, scope);
            }
        }
    }

    pub(crate) fn typed_is_gone(&mut self) {
        let Some((said, whole)) = self.erasing.typed_stays.take() else {
            return;
        };
        if self.status == said {
            let scope = self.status_scope();
            self.say_wiped(whole, scope);
        }
    }

    pub(crate) fn says_erased(&self) -> bool {
        self.erasing
            .said
            .iter()
            .any(|(_, line)| *line == self.status)
    }

    pub(super) fn said_of_wiped(&self, chat: NodeId) -> Option<String> {
        let mut said = self.erasing.said.iter();
        said.find(|(c, _)| *c == chat).map(|(_, line)| line.clone())
    }

    pub(super) fn has_erased(&self, chat: NodeId) -> bool {
        self.erasing.erased.iter().any(|e| e.chat == chat)
    }

    pub(super) fn erased_wipes(&self) -> impl Iterator<Item = &Wipe> {
        self.erasing.erased.iter().filter_map(|e| e.wipe.as_ref())
    }

    pub(crate) fn is_looked_up(&self, chat: NodeId) -> bool {
        let mut checks = self.erasing.checks.iter();
        checks.any(|c| c.holds_the_window() && c.parts.has(chat))
    }

    pub(super) fn looks_up_a_wipe(&self) -> bool {
        self.erasing.checks.iter().any(Check::holds_the_window)
    }

    pub(super) fn erases_or_did(&self) -> bool {
        self.looks_up_a_wipe() || !self.erasing.erased.is_empty()
    }

    pub(super) fn node_deleted(&mut self, id: NodeId) {
        let gone = self.subtree(id);
        self.nodes_go(self.project, |n| gone.contains(&n.id));
        self.drop_subtree(id);
    }

    pub(super) fn nodes_go(&mut self, project: Option<ProjectId>, goes: impl Fn(&Node) -> bool) {
        let nodes = match project {
            Some(p) if self.nodes_of != Some(p) => self.menu_nodes.get(&p),
            _ => Some(&self.nodes),
        };
        let gone = nodes.into_iter().flatten().filter(|n| goes(n));
        let gone = gone.filter_map(|n| Some((n.id, n.content.resend_of.or(n.toward_chat())?)));
        self.erasing.nodes_gone.extend(gone);
    }

    pub(super) fn card_seen(&mut self, v: &clerse_protocol::View) {
        self.erasing.cards_seen.insert(v.id, owners_of_card(v));
    }

    pub(super) fn aside_seen(&mut self, a: &Aside) {
        self.erasing
            .asides_seen
            .insert(a.id, (a.node_id, a.view_id));
    }

    fn forget_words(&mut self, gone: &Parts) {
        let has = |node: &NodeId| gone.has(*node);
        let asked = self.permissions.iter().filter(|p| gone.has(p.node_id));
        let asked: Vec<String> = asked.map(|p| p.request_id.clone()).collect();
        for id in &asked {
            self.drop_permission(id);
        }
        self.menu.forget_spill(|node| gone.has(node));
        self.forget_answers(gone);
        self.forget_names(gone);
        self.folder_forgets(gone);
        self.docked_turns_forget(gone);
        self.held_for_mode_forgets(gone);
        self.remotes.forget(|node| gone.has(node));
        self.asides.retain(|a| !a.node_id.as_ref().is_some_and(has));
        self.abouts.retain(|root, _| !has(root));
        self.shown_edits_out.retain(|(node, _)| !has(node));
        self.shown_edits_back.retain(|(node, _)| !has(node));
        self.names_back.retain(|(node, ..)| !has(node));
        self.first_texts.retain(|(node, _)| !has(node));
        self.reply_notes.retain(|(node, _)| !has(node));
        self.refused_asks
            .retain(|(node, card, _)| card.is_some() || !has(node));
        for out in [&mut self.turns_out, &mut self.asks_out] {
            out.retain(|o| o.view.is_some() || !has(&o.from));
        }
        (self.lost_sends).retain(|(o, _)| o.view.is_some() || !has(&o.from));
        self.set_aside.retain(|u| !gone.has_text(u));
        self.went_on.retain(|(node, _)| !has(node));
        self.returned.retain(|(node, _)| !has(node));
    }
}
