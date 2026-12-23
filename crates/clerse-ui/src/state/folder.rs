//! The question about what a folder brings along for Claude (ADR 0032) or Antigravity (ADR 0035).
//! The daemon refuses what would start a turn with `folder_question`; the call waits here while its
//! window shows the card, and goes out again with the answer. "Not now" and a lost connection give
//! a message back to its text box.

use std::sync::Arc;

use clerse_protocol::{Driver, FolderChoice, FolderSettings};

use super::daemon::turn_from;
use super::*;
use crate::canvas::scene::FolderCard;

/// In the order their cards come up in one window.
const ASKED: [Driver; 2] = [Driver::Claude, Driver::Antigravity];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderAsk {
    /// Oldest first ([`Model::waits_at`]). None: only agents wait.
    kept: Vec<Call>,
    reading: bool,
    /// None until the daemon has read the folder.
    card: Option<Arc<FolderCard>>,
    /// Unix ms; `None`: not drawn yet.
    shown_ms: Option<u64>,
    seen: Option<String>,
    answering: bool,
}

impl Model {
    /// `None`: no window could show the card.
    pub(super) fn keep_for_folder(
        &mut self,
        call: &Call,
        cli: Option<Driver>,
    ) -> Option<Vec<Call>> {
        let driver = cli.filter(|cli| ASKED.contains(cli))?;
        let from = self.waits_at(call)?;
        let project_id = self.any_node(from)?.project_id;
        self.status.clear();
        let ask = self.folder_asks.entry((project_id, driver)).or_default();
        ask.keep(call.clone());
        Some(ask.read(project_id, driver))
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

    /// The read of the folder that agents of the open workspace wait for. To be called whenever the
    /// windows are drawn: from then on the card can be read.
    pub fn folder_request(&mut self, now_ms: u64) -> Option<Call> {
        let open = self.project;
        for (_, ask) in self
            .folder_asks
            .iter_mut()
            .filter(|(k, _)| Some(k.0) == open)
        {
            if ask.card.is_some() {
                ask.shown_ms.get_or_insert(now_ms);
            }
        }
        let project_id = self.project.filter(|_| self.connected)?;
        let key = (project_id, Driver::Claude);
        let waits = self.agents.ask_folder(project_id).next().is_some();
        if waits {
            let is_new = !self.folder_asks.contains_key(&key);
            let ask = self.folder_asks.entry(key).or_default();
            return is_new
                .then(|| ask.read(project_id, Driver::Claude))
                .and_then(|mut c| c.pop());
        }
        let over = |ask: &FolderAsk| ask.kept.is_empty() && !ask.answering;
        if self.folder_asks.get(&key).is_some_and(over) {
            self.folder_asks.remove(&key);
        }
        None
    }

    /// Of any workspace: `agent_updated` tells of one that waits, and when it no longer does.
    pub(super) fn folder_wait(&mut self, agent: &clerse_protocol::Agent) {
        self.folder_waits.retain(|a| a.id != agent.id);
        if agent.asks_folder && agent.status == clerse_protocol::AgentStatus::Running {
            self.folder_waits.push(agent.clone());
            self.folder_waits.sort_by_key(|a| (a.started_at, a.id));
        }
    }

    /// As many as the Hub's Waiting has rows.
    pub fn waiting_count(&self) -> usize {
        self.permissions.len() + crate::hub::live::folders_asked(&self.folder_waits).count()
    }

    pub(super) fn any_node(&self, node: NodeId) -> Option<&Node> {
        let others = self.menu_nodes.values().flatten();
        self.nodes.iter().chain(others).find(|n| n.id == node)
    }

    /// The node something waits at. True: a call waits there, which "Not now" can take back.
    pub fn folder_card(
        &self,
        shows: impl Fn(NodeId) -> bool,
    ) -> Option<(NodeId, &Arc<FolderCard>, bool)> {
        let project_id = self.project?;
        let ask = |driver| self.folder_asks.get(&(project_id, driver));
        for ask in ASKED.into_iter().filter_map(ask) {
            let kept = ask.kept.iter().filter_map(|c| self.waits_at(c));
            if let (Some(card), Some(from)) = (&ask.card, kept.into_iter().find(|&n| shows(n))) {
                return Some((from, card, true));
            }
        }
        let card = ask(Driver::Claude)?.card.as_ref()?;
        let mut agents = self.agents.ask_folder(project_id);
        let from = agents.find(|a| shows(a.parent_node_id))?.parent_node_id;
        Some((from, card, false))
    }

    pub(super) fn folder_read(&mut self, record: &FolderSettings) -> Vec<Call> {
        if let Some(claude) = record.answer {
            return self.folder_answered(FolderAnswered {
                project_id: record.project_id,
                driver: record.driver,
                answer: claude,
            });
        }
        if let Some(ask) = self
            .folder_asks
            .get_mut(&(record.project_id, record.driver))
        {
            ask.card = Some(Arc::new(crate::derive::folder_card(record)));
            ask.seen = Some(record.seen.clone());
            ask.shown_ms = None;
            (ask.reading, ask.answering) = (false, false);
        }
        vec![]
    }

    /// None counts before the card could be read.
    pub fn answer_folder(
        &mut self,
        driver: Driver,
        claude: FolderChoice,
        now_ms: u64,
    ) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        // The second click of a double click must not answer a card that has just replaced the
        // first.
        let is_read = |ask: &&mut FolderAsk| {
            let since = ask.shown_ms.map(|at| now_ms.saturating_sub(at));
            !ask.answering && since.is_some_and(|ms| ms >= MODAL_GRACE_MS)
        };
        let Some(ask) = (self.folder_asks.get_mut(&(project_id, driver))).filter(is_read) else {
            return vec![];
        };
        ask.answering = true;
        let seen = ask.seen.clone();
        vec![Call::FolderAnswer {
            project_id,
            driver,
            answer: claude,
            seen,
        }]
    }

    pub fn folder_answered(&mut self, a: FolderAnswered) -> Vec<Call> {
        match self
            .folders
            .iter_mut()
            .find(|f| (f.project_id, f.driver) == (a.project_id, a.driver))
        {
            Some(f) => *f = a,
            None => self.folders.push(a),
        }
        self.folders.sort_by_key(|f| f.project_id);
        if a.driver == Driver::Claude {
            self.agents.folder_answered(a.project_id);
            self.folder_waits.retain(|w| w.project_id != a.project_id);
        }
        let ask = self.folder_asks.remove(&(a.project_id, a.driver));
        let kept = ask.map_or(vec![], |ask| ask.kept);
        kept.into_iter().flat_map(|c| self.turn(c)).collect()
    }

    pub(super) fn folder_answer_failed(&mut self, project_id: ProjectId, driver: Driver) {
        if let Some(ask) = self.folder_asks.get_mut(&(project_id, driver)) {
            ask.answering = false;
        }
    }

    pub(super) fn folder_kept(&self) -> impl Iterator<Item = &Call> {
        self.folder_asks.values().flat_map(|ask| &ask.kept)
    }

    /// The words that wait for the answer in this workspace, sent from a node in `shows`.
    pub fn folder_waits(&self, shows: impl Fn(NodeId) -> bool) -> Vec<String> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        let asks = ASKED.map(|driver| self.folder_asks.get(&(project_id, driver)));
        (asks.into_iter().flatten().flat_map(|ask| &ask.kept))
            .filter_map(|call| match call {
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

    /// For the sends of this workspace from a node in `shows`. False when none waits there.
    pub fn folder_not_now(&mut self, shows: impl Fn(NodeId) -> bool) -> bool {
        let Some(project_id) = self.project else {
            return false;
        };
        let mut any = false;
        for driver in ASKED {
            any |= self.not_now_for((project_id, driver), &shows);
        }
        any
    }

    fn not_now_for(&mut self, key: (ProjectId, Driver), shows: &impl Fn(NodeId) -> bool) -> bool {
        let Some(ask) = self.folder_asks.get_mut(&key) else {
            return false;
        };
        // An answer on its way sends them: given back as well, they would be there twice.
        if ask.answering {
            return false;
        }
        let all = std::mem::take(&mut ask.kept);
        let here = |c: &Call| self.waits_at(c).is_some_and(shows);
        let (back, kept): (Vec<_>, Vec<_>) = all.into_iter().partition(here);
        let agents = key.1 == Driver::Claude && self.agents.ask_folder(key.0).next().is_some();
        if kept.is_empty() && !agents {
            self.folder_asks.remove(&key);
        } else if let Some(ask) = self.folder_asks.get_mut(&key) {
            ask.kept = kept;
        }
        let any = !back.is_empty();
        self.give_back(back);
        any
    }

    pub(super) fn drop_folder_ask(&mut self, project_id: ProjectId, driver: Driver) {
        if let Some(ask) = self.folder_asks.get_mut(&(project_id, driver)) {
            ask.reading = false;
            let kept = std::mem::take(&mut ask.kept);
            self.give_back(kept);
        }
    }

    /// Another client may have given the answer while there was no connection.
    pub(super) fn folder_asks_again(&self) -> Vec<Call> {
        (self.folder_asks.iter())
            .filter(|(_, ask)| ask.card.is_some())
            .map(|(&(project_id, driver), _)| Call::FolderGet { project_id, driver })
            .collect()
    }

    pub(super) fn drop_folder_asks(&mut self) {
        for (_, ask) in std::mem::take(&mut self.folder_asks) {
            self.give_back(ask.kept);
        }
    }

    pub(super) fn give_back(&mut self, calls: Vec<Call>) {
        for call in calls {
            self.on_send_failed(&call);
        }
    }
}

impl FolderAsk {
    fn read(&mut self, project_id: ProjectId, driver: Driver) -> Vec<Call> {
        if self.card.is_some() || std::mem::replace(&mut self.reading, true) {
            return vec![];
        }
        vec![Call::FolderGet { project_id, driver }]
    }

    /// A message for the same place joins the one that waits there: sent after it, it would find
    /// the window busy.
    fn keep(&mut self, call: Call) {
        let waits = self
            .kept
            .iter_mut()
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
            (_, call) => self.kept.push(call),
        }
    }
}
