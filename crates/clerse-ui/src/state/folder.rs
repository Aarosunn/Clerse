//! The question about a folder's own Claude settings (ADR 0032): the daemon refuses a send with
//! `folder_question`, the send waits here while its window shows the card, and goes out again with
//! the answer. "Not now" and a lost connection give it back to its text box: never sent twice.

use std::sync::Arc;

use clerse_protocol::{FolderChoice, FolderSettings};

use super::daemon::turn_from;
use super::*;
use crate::canvas::scene::FolderCard;

/// One folder's question, with the sends that wait for it.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderAsk {
    /// `turn.send` and `turn.resend` calls, oldest first.
    kept: Vec<Call>,
    /// What the folder holds, as the card shows it. None until the daemon has read it.
    card: Option<Arc<FolderCard>>,
    /// The answer is on its way.
    answering: bool,
}

impl Model {
    /// `call` was refused with `folder_question`: keep it, and ask what the folder holds. None:
    /// not a turn of a loaded chat, so nothing could show the card.
    pub(super) fn keep_for_folder(&mut self, call: &Call) -> Option<Vec<Call>> {
        let from = turn_from(call)?;
        let project_id = self.project_of(from)?;
        self.status.clear(); // the card says it
        if let Some(ask) = self.folder_asks.get_mut(&project_id) {
            ask.keep(call.clone());
            return Some(vec![]);
        }
        let ask = FolderAsk {
            kept: vec![call.clone()],
            card: None,
            answering: false,
        };
        self.folder_asks.insert(project_id, ask);
        Some(vec![Call::FolderGet { project_id }])
    }

    fn project_of(&self, node: NodeId) -> Option<ProjectId> {
        let others = self.menu_nodes.values().flatten();
        let n = self.nodes.iter().chain(others).find(|n| n.id == node)?;
        Some(n.project_id)
    }

    /// The card for a window that shows `nodes`, with the node its first kept send goes from.
    pub fn folder_card(
        &self,
        shows: impl Fn(NodeId) -> bool,
    ) -> Option<(NodeId, &Arc<FolderCard>)> {
        let ask = self.folder_asks.get(&self.project?)?;
        let from = ask.kept.iter().filter_map(turn_from).find(|&n| shows(n))?;
        Some((from, ask.card.as_ref()?))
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
        }
        vec![]
    }

    /// A click on the card's Yes or No.
    pub fn answer_folder(&mut self, claude: FolderChoice) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        match self.folder_asks.get_mut(&project_id) {
            Some(ask) if !ask.answering => ask.answering = true,
            _ => return vec![],
        }
        vec![Call::FolderAnswer { project_id, claude }]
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
        let here = |c: &Call| turn_from(c).is_some_and(&shows);
        let (back, kept): (Vec<_>, Vec<_>) = ask.kept.drain(..).partition(here);
        ask.kept = kept;
        if ask.kept.is_empty() {
            self.folder_asks.remove(&project_id);
        }
        let any = !back.is_empty();
        self.give_back(back);
        any
    }

    /// There will be no answer for this folder: all that waited goes back.
    pub(super) fn drop_folder_ask(&mut self, project_id: ProjectId) {
        if let Some(ask) = self.folder_asks.remove(&project_id) {
            self.give_back(ask.kept);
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
