//! The question about a folder's own Claude settings (ADR 0032): the daemon refuses what would start a
//! turn with `folder_question`, the call waits here while its window shows the card, and goes out again
//! with the answer. "Not now" and a lost connection give a message back to its text box: never sent
//! twice. An agent waits in the daemon ([`Agent::asks_folder`]); its card is in the window that started
//! it.

use std::sync::Arc;

use clerse_protocol::{FolderChoice, FolderSettings};

use super::daemon::turn_from;
use super::*;
use crate::canvas::scene::FolderCard;

/// One folder's question, with the calls that wait for it.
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
        let project_id = self.project_of(from)?;
        self.status.clear(); // the card says it
        let ask = self.folder_asks.entry(project_id).or_default();
        ask.keep(call.clone());
        Some(ask.read(project_id))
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
        if let Some(ask) = self.project.and_then(|id| self.folder_asks.get_mut(&id))
            && ask.card.is_some()
        {
            ask.shown_ms.get_or_insert(now_ms);
        }
        let project_id = self.project.filter(|_| self.connected)?;
        let waits = self.agents.ask_folder(project_id).next().is_some();
        if waits {
            let is_new = !self.folder_asks.contains_key(&project_id);
            let ask = self.folder_asks.entry(project_id).or_default();
            // After a failed read not at once again: the next send tries.
            return is_new
                .then(|| ask.read(project_id))
                .and_then(|mut c| c.pop());
        }
        let over = |ask: &FolderAsk| ask.kept.is_empty() && !ask.answering;
        if self.folder_asks.get(&project_id).is_some_and(over) {
            self.folder_asks.remove(&project_id);
        }
        None
    }

    fn project_of(&self, node: NodeId) -> Option<ProjectId> {
        let others = self.menu_nodes.values().flatten();
        let n = self.nodes.iter().chain(others).find(|n| n.id == node)?;
        Some(n.project_id)
    }

    /// The card for a window that `shows` a node something waits at, with that node. True: a call
    /// waits there, which "Not now" can take back.
    pub fn folder_card(
        &self,
        shows: impl Fn(NodeId) -> bool,
    ) -> Option<(NodeId, &Arc<FolderCard>, bool)> {
        let project_id = self.project?;
        let ask = self.folder_asks.get(&project_id)?;
        let card = ask.card.as_ref()?;
        let kept = ask.kept.iter().filter_map(|c| self.waits_at(c));
        if let Some(from) = kept.into_iter().find(|&n| shows(n)) {
            return Some((from, card, true));
        }
        let mut agents = self.agents.ask_folder(project_id);
        let from = agents.find(|a| shows(a.parent_node_id))?.parent_node_id;
        Some((from, card, false))
    }

    /// `folder.get` answered. Another client may have answered the question meanwhile.
    pub(super) fn folder_read(&mut self, record: &FolderSettings) -> Vec<Call> {
        if let Some(claude) = record.claude {
            return self.folder_answered(FolderAnswered {
                project_id: record.project_id,
                claude,
            });
        }
        if let Some(ask) = self.folder_asks.get_mut(&record.project_id) {
            ask.card = Some(Arc::new(crate::derive::folder_card(record)));
            ask.seen = Some(record.seen.clone());
            ask.shown_ms = None;
            (ask.reading, ask.answering) = (false, false);
        }
        vec![]
    }

    /// A click on the card's Yes or No. None counts before the card could be read.
    pub fn answer_folder(&mut self, claude: FolderChoice, now_ms: u64) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        // The second click of a double click must not answer a card that has just replaced the first.
        let is_read = |ask: &&mut FolderAsk| {
            let since = ask.shown_ms.map(|at| now_ms.saturating_sub(at));
            !ask.answering && since.is_some_and(|ms| ms >= MODAL_GRACE_MS)
        };
        let Some(ask) = self.folder_asks.get_mut(&project_id).filter(is_read) else {
            return vec![];
        };
        ask.answering = true;
        let seen = ask.seen.clone();
        vec![Call::FolderAnswer {
            project_id,
            claude,
            seen,
        }]
    }

    /// The question has an answer, from here or another client: what waited for it goes out.
    pub fn folder_answered(&mut self, a: FolderAnswered) -> Vec<Call> {
        match self
            .folders
            .iter_mut()
            .find(|f| f.project_id == a.project_id)
        {
            Some(f) => *f = a,
            None => self.folders.push(a),
        }
        self.folders.sort_by_key(|f| f.project_id);
        self.agents.folder_answered(a.project_id);
        let ask = self.folder_asks.remove(&a.project_id);
        // A mode picked while they waited comes first (`Model::turn`).
        let kept = ask.map_or(vec![], |ask| ask.kept);
        kept.into_iter().flat_map(|c| self.turn(c)).collect()
    }

    /// The answer did not reach the daemon: the card can be clicked again.
    pub(super) fn folder_answer_failed(&mut self, project_id: ProjectId) {
        if let Some(ask) = self.folder_asks.get_mut(&project_id) {
            ask.answering = false;
        }
    }

    /// "Not now", for the sends of this workspace that go from a node in `shows`: they go back to
    /// their text box, and the next send asks again. False when none waits there.
    pub fn folder_not_now(&mut self, shows: impl Fn(NodeId) -> bool) -> bool {
        let Some(project_id) = self.project else {
            return false;
        };
        let Some(ask) = self.folder_asks.get_mut(&project_id) else {
            return false;
        };
        // An answer on its way sends them: given back as well, they would be there twice.
        if ask.answering {
            return false;
        }
        let all = std::mem::take(&mut ask.kept);
        let here = |c: &Call| self.waits_at(c).is_some_and(&shows);
        let (back, kept): (Vec<_>, Vec<_>) = all.into_iter().partition(here);
        let agents = self.agents.ask_folder(project_id).next().is_some();
        if kept.is_empty() && !agents {
            self.folder_asks.remove(&project_id);
        } else if let Some(ask) = self.folder_asks.get_mut(&project_id) {
            ask.kept = kept;
        }
        let any = !back.is_empty();
        self.give_back(back);
        any
    }

    /// The folder could not be read, so there is no card: all that waited goes back.
    pub(super) fn drop_folder_ask(&mut self, project_id: ProjectId) {
        if let Some(ask) = self.folder_asks.get_mut(&project_id) {
            ask.reading = false;
            let kept = std::mem::take(&mut ask.kept);
            self.give_back(kept);
        }
    }

    pub(super) fn drop_folder_asks(&mut self) {
        for (_, ask) in std::mem::take(&mut self.folder_asks) {
            self.give_back(ask.kept);
        }
    }

    /// Each text goes to the box of its own window ([`Self::returned`]); an edit is an armed edit
    /// again, as after any refusal, while the box has room for one.
    pub(super) fn give_back(&mut self, calls: Vec<Call>) {
        for call in calls {
            match call {
                Call::TurnSend {
                    node_id,
                    prompt,
                    attachments,
                    ..
                } => {
                    if !self.unanswer(node_id, &prompt) {
                        self.returned.push((node_id, prompt));
                    }
                    self.attachments.extend(attachments);
                }
                Call::TurnResend {
                    node_id,
                    prompt: Some(prompt),
                } if self.resend.is_some() || !self.prompt.text.is_empty() => {
                    self.returned.push((node_id, prompt));
                }
                other => self.on_send_failed(&other),
            }
        }
    }
}

impl FolderAsk {
    /// The read of what the card shows, unless it is there or on its way.
    fn read(&mut self, project_id: ProjectId) -> Vec<Call> {
        if self.card.is_some() || std::mem::replace(&mut self.reading, true) {
            return vec![];
        }
        vec![Call::FolderGet { project_id }]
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
