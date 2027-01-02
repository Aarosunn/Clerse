//! The question about what a folder brings along for Claude (ADR 0032) or Antigravity (ADR 0035).
//! The daemon refuses what would start a turn with `folder_question`; the call waits here while its
//! window shows the card, and goes out again with the answer or when the folder leaves its chat.
//! "Not now" and a lost connection give a message back to its text box.

use std::sync::Arc;

use clerse_protocol::{Agent, Driver, FolderChoice, FolderSettings};

use super::daemon::turn_from;
use super::*;
use crate::canvas::scene::FolderCard;

const ASKED: [Driver; 2] = [Driver::Claude, Driver::Antigravity];

pub(crate) type AskedFolder = (Driver, String);

#[derive(Debug, Clone, PartialEq)]
pub(super) struct FolderAsk {
    project_id: ProjectId,
    real_path: Option<String>,
    kept: Vec<Kept>,
    added: Vec<Added>,
    reading: bool,
    card: Option<Arc<FolderCard>>,
    shown: Option<Shown>,
    seen: Option<String>,
    answering: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Kept {
    project_id: ProjectId,
    call: Call,
}

/// A repo that was just put into the chat of `node`: its question comes before any message.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Added {
    project_id: ProjectId,
    node: NodeId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderWait {
    Message,
    Agent,
    Inbox,
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    project_id: ProjectId,
    since_ms: u64,
}

impl Model {
    pub(super) fn keep_for_folder(&mut self, call: &Call, why: &RpcError) -> Option<Vec<Call>> {
        let driver = why.driver.filter(|cli| ASKED.contains(cli))?;
        let from = self.waits_at(call)?;
        let project_id = self.any_node(from)?.project_id;
        let path = (why.path.clone()).or_else(|| self.path_of(project_id))?;
        self.status.clear();
        let about = (driver, path);
        let ask = self.folder_asks.entry(about.clone());
        let ask = ask.or_insert_with(|| FolderAsk::new(project_id));
        ask.keep(project_id, call.clone());
        let next = ask.read(about);
        if let Some(node) = turn_from(call) {
            self.canvas_not_sent_in(canvas::SentBy::Turn(node));
        }
        Some(next)
    }

    pub(super) fn ask_about_added(&mut self, node: NodeId, path: String) -> Vec<Call> {
        let project_id = self.any_node(node).map(|n| n.project_id);
        let driver = self.own_line(node).map(|line| self.driver_of(line.tip));
        let (Some(project_id), Some(driver)) = (project_id, driver.filter(|d| ASKED.contains(d)))
        else {
            return vec![];
        };
        let about = (driver, path);
        let ask = self.folder_asks.entry(about.clone());
        let ask = ask.or_insert_with(|| FolderAsk::new(project_id));
        let added = Added { project_id, node };
        if !ask.added.contains(&added) {
            ask.added.push(added);
        }
        ask.read(about)
    }

    pub(super) fn settle_left_repos(&mut self) {
        let mut asks = std::mem::take(&mut self.folder_asks);
        let mut free = vec![];
        for ((_, path), ask) in &mut asks {
            ask.added.retain(|a| !self.has_left(a.node, path));
            let is_free = |k: &mut Kept| {
                let from = self.waits_at(&k.call);
                from.is_some_and(|node| self.has_left(node, path))
            };
            free.extend(ask.kept.extract_if(.., is_free));
        }
        self.folder_asks = asks;
        for kept in free {
            let calls = self.turn(kept.call);
            self.view_calls.extend(calls);
        }
    }

    fn has_left(&self, node: NodeId, path: &str) -> bool {
        let home = self.current_project().and_then(|p| p.home.as_deref());
        let repos = self.repos_of(node).filter(|_| home != Some(path));
        repos.is_some_and(|repos| repos.iter().all(|r| r.path != path))
    }

    fn path_of(&self, project: ProjectId) -> Option<String> {
        let project = self.projects.iter().find(|p| p.id == project)?;
        Some(project.path.clone())
    }

    fn asked_by(&self, agent: &Agent) -> Option<AskedFolder> {
        match agent.asks_about.clone() {
            Some(asked) => Some((asked.driver, asked.path)),
            None => Some((Driver::Claude, self.path_of(agent.project_id)?)),
        }
    }

    fn asked_by_others(&self, project: ProjectId) -> Vec<AskedFolder> {
        let agents = self.agents.ask_folder(project);
        let chats = self.chats_asking(project).map(asked_by_chat);
        (agents.filter_map(|a| self.asked_by(a)))
            .chain(chats)
            .collect()
    }

    fn chats_asking(&self, project: ProjectId) -> impl Iterator<Item = &AskingChat> {
        let all = self.asking_chats().iter();
        all.filter(move |a| a.project == project)
    }

    fn asks_about(
        &mut self,
        path: Option<&str>,
        driver: Driver,
    ) -> impl Iterator<Item = (&String, &mut FolderAsk)> {
        let its = move |at: &str| Some(at) == path;
        (self.folder_asks.iter_mut())
            .filter(move |((cli, _), _)| *cli == driver)
            .filter(move |((_, at), ask)| its(at) || ask.real_path.as_deref().is_some_and(its))
            .map(|((_, at), ask)| (at, ask))
    }

    pub(super) fn waits_at(&self, call: &Call) -> Option<NodeId> {
        match call {
            Call::ShellTell { shell_id } => Some(self.shell(*shell_id)?.parent_node_id),
            Call::AsideBranch { aside_id } => {
                self.asides.iter().find(|a| a.id == *aside_id)?.node_id
            }
            _ => turn_from(call),
        }
    }

    pub fn folder_request(&mut self, now_ms: u64) -> Option<Call> {
        let open = self.project?;
        let of_others = self.asked_by_others(open);
        if self.folder_asks.is_empty() && of_others.is_empty() {
            return None;
        }
        for (about, ask) in &mut self.folder_asks {
            let is_shown = ask.waits_in(open) || of_others.contains(about);
            if is_shown && ask.card.is_some() && ask.shown.is_none_or(|s| s.project_id != open) {
                ask.shown = Some(Shown {
                    project_id: open,
                    since_ms: now_ms,
                });
            }
        }
        if !self.connected {
            return None;
        }
        self.folder_asks
            .retain(|about, ask| ask.is_waited_for() || ask.answering || of_others.contains(about));
        let is_new = |about: &AskedFolder| !self.folder_asks.contains_key(about);
        let about = of_others.into_iter().find(is_new)?;
        let mut ask = FolderAsk::new(open);
        let read = ask.read(about.clone()).pop();
        self.folder_asks.insert(about, ask);
        read
    }

    pub(super) fn folder_wait(&mut self, agent: &Agent) {
        self.folder_waits.retain(|a| a.id != agent.id);
        if agent.asks_folder && agent.status == clerse_protocol::AgentStatus::Running {
            self.folder_waits.push(agent.clone());
            self.folder_waits.sort_by_key(|a| (a.started_at, a.id));
        }
    }

    pub fn waiting_count(&self) -> usize {
        crate::hub::live::waiting(&self.permissions, &self.menu).count()
            + crate::hub::live::folders_asked(&self.folder_waits, self.asking_chats()).len()
    }

    pub(super) fn any_node(&self, node: NodeId) -> Option<&Node> {
        let others = self.menu_nodes.values().flatten();
        self.nodes.iter().chain(others).find(|n| n.id == node)
    }

    pub fn folder_card(
        &self,
        shows: impl Fn(NodeId) -> bool,
    ) -> Option<(NodeId, &Arc<FolderCard>, FolderWait)> {
        self.folder_card_in_window(&shows, &shows)
    }

    pub fn folder_card_in_window(
        &self,
        shows: impl Fn(NodeId) -> bool,
        helper_here: impl Fn(NodeId) -> bool,
    ) -> Option<(NodeId, &Arc<FolderCard>, FolderWait)> {
        let open = self.project?;
        if self.folder_asks.is_empty() {
            return None;
        }
        for ask in self.folder_asks.values() {
            let kept = ask.kept.iter().filter(|k| k.project_id == open);
            let mut from = kept.filter_map(|k| self.waits_at(&k.call));
            if let (Some(card), Some(from)) = (&ask.card, from.find(|&n| shows(n))) {
                return Some((from, card, FolderWait::Message));
            }
        }
        let agents = self.agents.ask_folder(open);
        let mut here = agents.filter(|a| helper_here(a.parent_node_id));
        let of_agent = here.find_map(|a| {
            let card = self.folder_asks.get(&self.asked_by(a)?)?.card.as_ref()?;
            Some((a.parent_node_id, card, FolderWait::Agent))
        });
        let of_chat = || {
            let mut here = self.chats_asking(open).filter(|a| shows(a.chat));
            here.find_map(|a| {
                let card = self.folder_asks.get(&asked_by_chat(a))?.card.as_ref()?;
                Some((a.chat, card, FolderWait::Inbox))
            })
        };
        of_agent.or_else(of_chat).or_else(|| {
            self.folder_asks.values().find_map(|ask| {
                let mut at = ask.added.iter().filter_map(|a| self.added_at(a, open));
                let from = at.find(|&n| shows(n))?;
                Some((from, ask.card.as_ref()?, FolderWait::Nothing))
            })
        })
    }

    fn added_at(&self, added: &Added, open: ProjectId) -> Option<NodeId> {
        let line = self
            .own_line(added.node)
            .filter(|_| added.project_id == open);
        line.map(|line| line.tip)
    }

    pub(super) fn folder_read(
        &mut self,
        project_id: ProjectId,
        path: Option<&str>,
        record: &FolderSettings,
    ) -> Vec<Call> {
        let driver = record.driver;
        let real = (record.path.clone()).or_else(|| path.map(str::to_owned));
        let home = self.home.clone();
        for (at, ask) in self.asks_about(path, driver) {
            let card = crate::derive::folder_card(at, home.as_deref(), record);
            ask.card = Some(Arc::new(card));
            ask.seen = Some(record.seen.clone());
            ask.real_path.clone_from(&real);
            ask.shown = None;
            (ask.reading, ask.answering) = (false, false);
            if record.files.is_empty() {
                ask.added.clear();
            }
        }
        let Some(answer) = record.answer else {
            return vec![];
        };
        let its_own = path.is_none() || path == self.path_of(project_id).as_deref();
        let answered = |project_id| FolderAnswered {
            project_id,
            path: real,
            driver,
            answer,
        };
        match its_own {
            true => self.folder_answered(answered(project_id)),
            false => self.end_questions(&answered(0)),
        }
    }

    pub fn answer_folder(
        &mut self,
        about: AskedFolder,
        answer: FolderChoice,
        now_ms: u64,
    ) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        let is_read = |ask: &&mut FolderAsk| {
            let shown = ask.shown.filter(|s| s.project_id == project_id);
            let since = shown.map(|s| now_ms.saturating_sub(s.since_ms));
            !ask.answering && since.is_some_and(|ms| ms >= MODAL_GRACE_MS)
        };
        let Some(ask) = self.folder_asks.get_mut(&about).filter(is_read) else {
            return vec![];
        };
        ask.answering = true;
        let seen = ask.seen.clone();
        let (driver, path) = about;
        let path = ask.real_path.clone().unwrap_or(path);
        vec![Call::FolderAnswer {
            project_id,
            path: Some(path),
            driver,
            answer,
            seen,
        }]
    }

    pub fn folder_answered(&mut self, a: FolderAnswered) -> Vec<Call> {
        let sent = self.end_questions(&a);
        self.list_answer(a);
        sent
    }

    fn list_answer(&mut self, a: FolderAnswered) {
        let same_folder = |f: &FolderAnswered| f.path == a.path;
        self.folders.retain(|f| {
            let is_older = match (a.project_id, f.project_id) {
                (0, _) | (_, 0) => same_folder(f),
                (new, listed) => new == listed,
            };
            f.driver != a.driver || !is_older
        });
        self.folders.push(a);
        self.folders.sort_by(|a, b| {
            let place = |f: &FolderAnswered| (f.project_id == 0, f.project_id);
            (place(a), &a.path).cmp(&(place(b), &b.path))
        });
    }

    fn end_questions(&mut self, a: &FolderAnswered) -> Vec<Call> {
        let project = self.projects.iter().find(|p| p.id == a.project_id);
        let its_path = project.map(|p| p.path.clone());
        let ends = |w: &Agent| match &w.asks_about {
            Some(asked) => (asked.driver, Some(&asked.path)) == (a.driver, a.path.as_ref()),
            None => (Driver::Claude, w.project_id) == (a.driver, a.project_id),
        };
        self.agents.folder_answered(ends);
        self.folder_waits.retain(|w| !ends(w));
        let (answered, asking) = (std::mem::take(&mut self.inboxes.asking).into_iter())
            .partition(|w| (w.about.driver, Some(&w.about.path)) == (a.driver, a.path.as_ref()));
        self.inboxes.asking = asking;
        let mut kept = vec![];
        self.folder_asks.retain(|(driver, path), ask| {
            let its = |at: &String| [&its_path, &a.path].iter().any(|p| p.as_ref() == Some(at));
            let is_answered =
                *driver == a.driver && (its(path) || ask.real_path.as_ref().is_some_and(its));
            if is_answered {
                kept.append(&mut ask.kept);
            }
            !is_answered
        });
        (kept.into_iter())
            .filter_map(|k| self.behind_the_inbox(k.call, &answered))
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|call| self.turn(call))
            .collect()
    }

    fn behind_the_inbox(&mut self, call: Call, goes_first: &[AskingChat]) -> Option<Call> {
        match call {
            Call::TurnSend {
                node_id,
                prompt: text,
                attachments: files,
                ..
            } if goes_first.iter().any(|w| self.one_window(w.chat, node_id)) => {
                self.went_on.push((node_id, Message { text, files }));
                None
            }
            call => Some(call),
        }
    }

    pub(super) fn folder_answer_failed(&mut self, path: Option<&str>, driver: Driver) {
        for (_, ask) in self.asks_about(path, driver) {
            ask.answering = false;
        }
    }

    pub(super) fn folder_forgets(&mut self, gone: &erase::Parts) {
        let mut asks = std::mem::take(&mut self.folder_asks);
        for ask in asks.values_mut() {
            let of_gone = |k: &Kept| self.waits_at(&k.call).is_some_and(|node| gone.has(node));
            ask.kept.retain(|k| !of_gone(k));
            ask.added.retain(|a| !gone.has(a.node));
        }
        self.folder_asks = asks;
    }

    pub(super) fn folder_kept(&self) -> impl Iterator<Item = &Call> {
        let kept = self.folder_asks.values().flat_map(|ask| &ask.kept);
        kept.map(|k| &k.call)
    }

    pub fn folder_waits(&self, shows: impl Fn(NodeId) -> bool) -> Vec<String> {
        let Some(open) = self.project else {
            return vec![];
        };
        (self.folder_asks.values().flat_map(|ask| &ask.kept))
            .filter(|k| k.project_id == open)
            .filter_map(|k| match &k.call {
                Call::TurnSend {
                    node_id, prompt, ..
                }
                | Call::TurnResend {
                    node_id,
                    prompt: Some(prompt),
                    ..
                } => Some((*node_id, prompt)),
                _ => None,
            })
            .filter(|(node, prompt)| shows(*node) && !prompt.is_empty())
            .map(|(_, prompt)| prompt.clone())
            .collect()
    }

    pub fn folder_not_now(&mut self, shows: impl Fn(NodeId) -> bool) -> bool {
        let (added, sent) = (self.added_not_now(&shows), self.take_back_kept(shows));
        added || sent
    }

    fn added_not_now(&mut self, shows: &impl Fn(NodeId) -> bool) -> bool {
        let Some(open) = self.project else {
            return false;
        };
        let mut any = false;
        let mut asks = std::mem::take(&mut self.folder_asks);
        asks.retain(|_, ask| {
            if ask.answering || ask.card.is_none() {
                return true;
            }
            let before = ask.added.len();
            (ask.added).retain(|a| !self.added_at(a, open).is_some_and(shows));
            let forgot = ask.added.len() < before;
            any |= forgot;
            !forgot || ask.is_waited_for()
        });
        self.folder_asks = asks;
        any
    }

    pub fn take_back_kept(&mut self, shows: impl Fn(NodeId) -> bool) -> bool {
        let Some(open) = self.project else {
            return false;
        };
        let asks: Vec<AskedFolder> = self.folder_asks.keys().cloned().collect();
        let mut any = false;
        for about in asks {
            any |= self.not_now_for(open, &about, &shows);
        }
        any
    }

    fn not_now_for(
        &mut self,
        open: ProjectId,
        about: &AskedFolder,
        shows: &impl Fn(NodeId) -> bool,
    ) -> bool {
        let Some(ask) = self.folder_asks.get_mut(about).filter(|a| !a.answering) else {
            return false;
        };
        let is_added = !ask.added.is_empty();
        let all = std::mem::take(&mut ask.kept);
        let here = |k: &Kept| k.project_id == open && self.waits_at(&k.call).is_some_and(shows);
        let (back, kept): (Vec<_>, Vec<_>) = all.into_iter().partition(here);
        let any = !back.is_empty();
        let others = is_added || self.asked_by_others(open).contains(about);
        if any && kept.is_empty() && !others {
            self.folder_asks.remove(about);
        } else if let Some(ask) = self.folder_asks.get_mut(about) {
            ask.kept = kept;
        }
        self.give_back(back.into_iter().map(|k| k.call).collect());
        any
    }

    pub(super) fn drop_folder_ask(&mut self, path: Option<&str>, driver: Driver) {
        let mut back = vec![];
        for (_, ask) in self.asks_about(path, driver) {
            ask.reading = false;
            back.append(&mut ask.kept);
            ask.added.clear();
        }
        self.give_back(back.into_iter().map(|k| k.call).collect());
    }

    pub(super) fn folder_asks_again(&mut self) -> Vec<Call> {
        (self.folder_asks.iter_mut())
            .map(|(about, ask)| {
                ask.reading = true;
                ask.get(about.clone())
            })
            .collect()
    }

    pub(super) fn drop_folder_asks(&mut self) {
        for (_, ask) in std::mem::take(&mut self.folder_asks) {
            self.give_back(ask.kept.into_iter().map(|k| k.call).collect());
        }
    }

    pub(super) fn give_back(&mut self, calls: Vec<Call>) {
        for call in calls {
            self.on_send_failed(&call);
        }
    }
}

fn asked_by_chat(a: &AskingChat) -> AskedFolder {
    (a.about.driver, a.about.path.clone())
}

impl FolderAsk {
    fn new(project_id: ProjectId) -> Self {
        Self {
            project_id,
            real_path: None,
            kept: vec![],
            added: vec![],
            reading: false,
            card: None,
            shown: None,
            seen: None,
            answering: false,
        }
    }

    fn is_waited_for(&self) -> bool {
        !self.kept.is_empty() || !self.added.is_empty()
    }

    fn waits_in(&self, project: ProjectId) -> bool {
        let kept = self.kept.iter().map(|k| k.project_id);
        let mut all = kept.chain(self.added.iter().map(|a| a.project_id));
        all.any(|p| p == project)
    }

    fn get(&self, (driver, path): AskedFolder) -> Call {
        Call::FolderGet {
            project_id: self.project_id,
            path: Some(path),
            driver,
        }
    }

    fn read(&mut self, about: AskedFolder) -> Vec<Call> {
        if self.card.is_some() || std::mem::replace(&mut self.reading, true) {
            return vec![];
        }
        vec![self.get(about)]
    }

    fn keep(&mut self, project_id: ProjectId, call: Call) {
        let waits = (self.kept.iter_mut().map(|k| &mut k.call))
            .find(|c| matches!(c, Call::TurnSend { .. }) && turn_from(c) == turn_from(&call));
        match (waits, call) {
            (
                Some(Call::TurnSend {
                    prompt,
                    attachments,
                    ..
                }),
                Call::TurnSend {
                    prompt: more,
                    attachments: files,
                    ..
                },
            ) => {
                *prompt = format!("{prompt}\n\n{more}");
                attachments.extend(files);
            }
            (_, call) => self.kept.push(Kept { project_id, call }),
        }
    }
}
