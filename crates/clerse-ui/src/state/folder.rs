//! The question about what a folder brings along for Claude (ADR 0032) or Antigravity (ADR 0035), each with
//! a card and an answer of its own: the daemon refuses what would start a
//! turn with `folder_question`, the call waits here while its window shows the card, and goes out again
//! with the answer. "Not now" and a lost connection give a message back to its text box: never sent
//! twice. An agent waits in the daemon ([`Agent::asks_folder`]); its card is in the window that started
//! it.

use std::sync::Arc;

use clerse_protocol::{Driver, FolderChoice, FolderSettings};

use super::daemon::turn_from;
use super::*;
use crate::canvas::scene::FolderCard;

/// The CLIs a folder is asked about, in the order their cards come up in one window.
const ASKED: [Driver; 2] = [Driver::Claude, Driver::Antigravity];

/// One folder's question about one CLI, with the calls that wait for it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderAsk {
    /// Those that were refused, oldest first ([`Model::waits_at`]). None: only agents wait.
    kept: Vec<Call>,
    /// The daemon is reading the folder.
    reading: bool,
    /// What the folder holds, as the card shows it. None until the daemon has read it.
    card: Option<Arc<FolderCard>>,
    /// Since when the window shows it (ms). `None`: not drawn yet.
    shown_ms: Option<u64>,
    /// [`FolderSettings::seen`] of that.
    seen: Option<String>,
    /// The answer is on its way.
    answering: bool,
}

impl Model {
    /// `call` was refused with `folder_question`: keep it, and ask what the folder holds. None:
    /// nothing of a loaded chat, so no window could show the card.
    pub(super) fn keep_for_folder(&mut self, call: &Call) -> Option<Vec<Call>> {
        let from = self.waits_at(call)?;
        let n = self.any_node(from)?;
        let (project_id, account) = (n.project_id, n.account_id);
        // As the daemon does: the account picked for the message, new or asked again, else
        // the one of the node it names.
        let account = match call {
            Call::TurnSend { options, .. } | Call::TurnResend { options, .. } => {
                options.account_id.unwrap_or(account)
            }
            _ => account,
        };
        let on = self.accounts.iter().find(|a| a.id == account);
        let driver = on.map_or(Driver::Claude, |a| a.driver);
        self.status.clear(); // the card says it
        let ask = self.folder_asks.entry((project_id, driver)).or_default();
        ask.keep(call.clone());
        Some(ask.read(project_id, driver))
    }

    /// The node whose window shows the card while `call` waits.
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
    /// windows are drawn from the model: from then on the card can be read.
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
        // Antigravity runs no agents.
        let key = (project_id, Driver::Claude);
        let waits = self.agents.ask_folder(project_id).next().is_some();
        if waits {
            let is_new = !self.folder_asks.contains_key(&key);
            let ask = self.folder_asks.entry(key).or_default();
            // After a failed read not at once again: the next send tries.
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

    pub(super) fn any_node(&self, node: NodeId) -> Option<&Node> {
        let others = self.menu_nodes.values().flatten();
        self.nodes.iter().chain(others).find(|n| n.id == node)
    }

    /// The card for a window that `shows` a node something waits at, with that node. True: a call
    /// waits there, which "Not now" can take back.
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

    /// `folder.get` answered. Another client may have answered the question meanwhile.
    pub(super) fn folder_read(&mut self, record: &FolderSettings) -> Vec<Call> {
        if let Some(claude) = record.claude {
            return self.folder_answered(FolderAnswered {
                project_id: record.project_id,
                driver: record.driver,
                claude,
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

    /// A click on the Yes or No of the card about `driver`. None counts before the card could be read.
    pub fn answer_folder(
        &mut self,
        driver: Driver,
        claude: FolderChoice,
        now_ms: u64,
    ) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        // The second click of a double click must not answer a card that has just replaced the first.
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
            claude,
            seen,
        }]
    }

    /// The question has an answer, from here or another client: what waited for it goes out.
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
        }
        let ask = self.folder_asks.remove(&(a.project_id, a.driver));
        // A mode picked while they waited comes first (`Model::turn`).
        let kept = ask.map_or(vec![], |ask| ask.kept);
        kept.into_iter().flat_map(|c| self.turn(c)).collect()
    }

    /// The answer did not reach the daemon: the card can be clicked again.
    pub(super) fn folder_answer_failed(&mut self, project_id: ProjectId, driver: Driver) {
        if let Some(ask) = self.folder_asks.get_mut(&(project_id, driver)) {
            ask.answering = false;
        }
    }

    /// The sends that wait for an answer about a folder.
    pub(super) fn folder_kept(&self) -> impl Iterator<Item = &Call> {
        self.folder_asks.values().flat_map(|ask| &ask.kept)
    }

    /// "Not now", for the sends of this workspace that go from a node in `shows`: they go back to
    /// their text box, and the next send asks again. False when none waits there.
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

    /// The folder could not be read, so there is no card: all that waited goes back.
    pub(super) fn drop_folder_ask(&mut self, project_id: ProjectId, driver: Driver) {
        if let Some(ask) = self.folder_asks.get_mut(&(project_id, driver)) {
            ask.reading = false;
            let kept = std::mem::take(&mut ask.kept);
            self.give_back(kept);
        }
    }

    /// The connection is new: a question that shows may have its answer by now.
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

    /// None of these was sent.
    pub(super) fn give_back(&mut self, calls: Vec<Call>) {
        for call in calls {
            self.on_send_failed(&call);
        }
    }
}

impl FolderAsk {
    /// The read of what the card shows, unless it is there or on its way.
    fn read(&mut self, project_id: ProjectId, driver: Driver) -> Vec<Call> {
        if self.card.is_some() || std::mem::replace(&mut self.reading, true) {
            return vec![];
        }
        vec![Call::FolderGet { project_id, driver }]
    }

    /// One more send. A message for the same place joins the one that waits there, as held
    /// messages do: sent after it, it would find the window busy.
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
