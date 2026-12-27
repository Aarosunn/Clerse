//! The question about what a folder brings along for Claude (ADR 0032) or Antigravity (ADR 0035).
//! The daemon refuses what would start a turn with `folder_question`; the call waits here while its
//! window shows the card, and goes out again with the answer. "Not now" and a lost connection give
//! a message back to its text box.

use std::sync::Arc;

use clerse_protocol::{Driver, FolderChoice, FolderSettings};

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
        Some(ask.read(about))
    }

    fn path_of(&self, project: ProjectId) -> Option<String> {
        let project = self.projects.iter().find(|p| p.id == project)?;
        Some(project.path.clone())
    }

    fn folder_ask(&mut self, path: Option<&str>, driver: Driver) -> Option<&mut FolderAsk> {
        self.folder_asks.get_mut(&(driver, path?.to_owned()))
    }

    fn waits_at(&self, call: &Call) -> Option<NodeId> {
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
        let agents_wait = self.agents.ask_folder(open).next().is_some();
        if self.folder_asks.is_empty() && !agents_wait {
            return None;
        }
        let of_agents = self.path_of(open).filter(|_| agents_wait);
        let of_agents = of_agents.map(|path| (Driver::Claude, path));
        for (about, ask) in &mut self.folder_asks {
            let is_shown = ask.waits_in(open) || Some(about) == of_agents.as_ref();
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
        self.folder_asks.retain(|about, ask| {
            !ask.kept.is_empty() || ask.answering || Some(about) == of_agents.as_ref()
        });
        let about = of_agents.filter(|about| !self.folder_asks.contains_key(about))?;
        let mut ask = FolderAsk::new(open);
        let read = ask.read(about.clone()).pop();
        self.folder_asks.insert(about, ask);
        read
    }

    pub(super) fn folder_wait(&mut self, agent: &clerse_protocol::Agent) {
        self.folder_waits.retain(|a| a.id != agent.id);
        if agent.asks_folder && agent.status == clerse_protocol::AgentStatus::Running {
            self.folder_waits.push(agent.clone());
            self.folder_waits.sort_by_key(|a| (a.started_at, a.id));
        }
    }

    pub fn waiting_count(&self) -> usize {
        crate::hub::live::waiting(&self.permissions, &self.menu).count()
            + crate::hub::live::folders_asked(&self.folder_waits).count()
    }

    pub(super) fn any_node(&self, node: NodeId) -> Option<&Node> {
        let others = self.menu_nodes.values().flatten();
        self.nodes.iter().chain(others).find(|n| n.id == node)
    }

    pub fn folder_card(
        &self,
        shows: impl Fn(NodeId) -> bool,
    ) -> Option<(NodeId, &Arc<FolderCard>, bool)> {
        let open = self.project?;
        if self.folder_asks.is_empty() {
            return None;
        }
        for ask in self.folder_asks.values() {
            let kept = ask.kept.iter().filter(|k| k.project_id == open);
            let mut from = kept.filter_map(|k| self.waits_at(&k.call));
            if let (Some(card), Some(from)) = (&ask.card, from.find(|&n| shows(n))) {
                return Some((from, card, true));
            }
        }
        let about = (Driver::Claude, self.path_of(open)?);
        let card = self.folder_asks.get(&about)?.card.as_ref()?;
        let mut agents = self.agents.ask_folder(open);
        let from = agents.find(|a| shows(a.parent_node_id))?.parent_node_id;
        Some((from, card, false))
    }

    pub(super) fn folder_read(
        &mut self,
        project_id: ProjectId,
        path: Option<&str>,
        record: &FolderSettings,
    ) -> Vec<Call> {
        let driver = record.driver;
        if let Some(answer) = record.answer {
            return self.folder_answered(FolderAnswered {
                project_id,
                path: path.map(str::to_owned),
                driver,
                answer,
            });
        }
        if let Some(path) = path
            && let Some(ask) = self.folder_ask(Some(path), driver)
        {
            ask.card = Some(Arc::new(crate::derive::folder_card(path, record)));
            ask.seen = Some(record.seen.clone());
            ask.real_path.clone_from(&record.path);
            ask.shown = None;
            (ask.reading, ask.answering) = (false, false);
        }
        vec![]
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
        vec![Call::FolderAnswer {
            project_id,
            path: Some(path),
            driver,
            answer,
            seen,
        }]
    }

    pub fn folder_answered(&mut self, a: FolderAnswered) -> Vec<Call> {
        let is_there = |path: &String| a.path.as_ref() == Some(path);
        let by_path = self.projects.iter().filter(|p| is_there(&p.path));
        let by_row = (self.folders.iter()).filter(|f| f.path.as_ref().is_some_and(is_there));
        let whose: BTreeSet<ProjectId> = (by_path.map(|p| p.id))
            .chain(by_row.map(|f| f.project_id))
            .chain(a.path.is_none().then_some(a.project_id))
            .collect();
        for &project_id in &whose {
            let its = FolderAnswered {
                project_id,
                ..a.clone()
            };
            match (self.folders.iter_mut())
                .find(|f| (f.project_id, f.driver) == (project_id, a.driver))
            {
                Some(f) => *f = its,
                None => self.folders.push(its),
            }
            if a.driver == Driver::Claude {
                self.agents.folder_answered(project_id);
                self.folder_waits.retain(|w| w.project_id != project_id);
            }
        }
        self.folders.sort_by_key(|f| f.project_id);
        let its_paths: Vec<&String> = (self.projects.iter())
            .filter(|p| whose.contains(&p.id))
            .map(|p| &p.path)
            .chain(&a.path)
            .collect();
        let mut kept = vec![];
        self.folder_asks.retain(|(driver, path), ask| {
            let is_there = |path: &String| its_paths.contains(&path);
            let is_answered = *driver == a.driver
                && (is_there(path) || ask.real_path.as_ref().is_some_and(is_there));
            if is_answered {
                kept.append(&mut ask.kept);
            }
            !is_answered
        });
        kept.into_iter().flat_map(|k| self.turn(k.call)).collect()
    }

    pub(super) fn folder_answer_failed(&mut self, path: Option<&str>, driver: Driver) {
        if let Some(ask) = self.folder_ask(path, driver) {
            ask.answering = false;
        }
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
        let all = std::mem::take(&mut ask.kept);
        let here = |k: &Kept| k.project_id == open && self.waits_at(&k.call).is_some_and(shows);
        let (back, kept): (Vec<_>, Vec<_>) = all.into_iter().partition(here);
        let any = !back.is_empty();
        let agents = about.0 == Driver::Claude
            && self.path_of(open).as_ref() == Some(&about.1)
            && self.agents.ask_folder(open).next().is_some();
        if any && kept.is_empty() && !agents {
            self.folder_asks.remove(about);
        } else if let Some(ask) = self.folder_asks.get_mut(about) {
            ask.kept = kept;
        }
        self.give_back(back.into_iter().map(|k| k.call).collect());
        any
    }

    pub(super) fn drop_folder_ask(&mut self, path: Option<&str>, driver: Driver) {
        if let Some(ask) = self.folder_ask(path, driver) {
            ask.reading = false;
            let kept = std::mem::take(&mut ask.kept);
            self.give_back(kept.into_iter().map(|k| k.call).collect());
        }
    }

    pub(super) fn folder_asks_again(&self) -> Vec<Call> {
        (self.folder_asks.iter())
            .filter(|(_, ask)| ask.card.is_some())
            .map(|(about, ask)| ask.get(about.clone()))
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

impl FolderAsk {
    fn new(project_id: ProjectId) -> Self {
        Self {
            project_id,
            real_path: None,
            kept: vec![],
            reading: false,
            card: None,
            shown: None,
            seen: None,
            answering: false,
        }
    }

    fn waits_in(&self, project: ProjectId) -> bool {
        self.kept.iter().any(|k| k.project_id == project)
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
