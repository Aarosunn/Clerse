//! What the user wrote and the daemon does not have (yet), as it is kept over the end of the app
//! (ADR 0036). `app::unsent` puts it on disk, `workbench::unsent` collects it and puts it back.

use super::*;
use clerse_protocol::{Place, Schedule};
use serde::{Deserialize, Serialize};

pub use super::files::TypedInFile;
pub use super::lost::Of;
pub use super::lost_answers::LostAnswer;
pub use super::notes::OtherText;
pub use super::own_words::OwnWords;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Made {
    pub id: i64,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Card {
    pub project: Made,
    pub view: Made,
}

impl From<&Node> for Made {
    fn from(n: &Node) -> Self {
        Made {
            id: n.id,
            at: n.created_at,
        }
    }
}

impl From<&clerse_protocol::View> for Made {
    fn from(v: &clerse_protocol::View) -> Self {
        Made {
            id: v.id,
            at: v.created_at,
        }
    }
}

impl From<&Schedule> for Made {
    fn from(s: &Schedule) -> Self {
        Made {
            id: s.id,
            at: s.created_at,
        }
    }
}

impl From<&Project> for Made {
    fn from(p: &Project) -> Self {
        Made {
            id: p.id,
            at: p.created_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unsent {
    pub project: Option<Made>,
    pub node: Option<Made>,
    pub what: What,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wiped: Option<Made>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum What {
    Draft {
        message: Message,
        options: TurnOptions,
        #[serde(default)]
        newest: Option<NodeId>,
    },
    Pick {
        options: TurnOptions,
        newest: Option<NodeId>,
    },
    Held {
        reply: Made,
        messages: Vec<Message>,
        after_stop: bool,
        options: TurnOptions,
    },
    Edit {
        reply: bool,
        text: String,
    },
    Question {
        text: String,
        open: bool,
        #[serde(default)]
        view: Option<Made>,
    },
    About {
        text: String,
        #[serde(default)]
        typed_on: Option<String>,
    },
    AboutInBox {
        text: String,
    },
    Later {
        schedule: Made,
        text: String,
    },
    Note {
        view: Made,
        text: String,
        known: Vec<u64>,
    },
    OtherText(OtherText),
    File(TypedInFile),
    Step {
        view: Made,
        text: String,
    },
    Name {
        of: Named,
        text: String,
    },
    Again {
        of: Of,
        value: Value,
        known: Vec<Value>,
    },
    Sent {
        call: Call,
        request: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<Place>,
        stood: Option<NodeId>,
        newest: NodeId,
        #[serde(default)]
        card: Option<Card>,
    },
    Answer {
        request: String,
        lost: LostAnswer,
        field: Option<String>,
        so_far: HalfGiven,
    },
    OwnWords(OwnWords),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Named {
    Chat {
        tab: bool,
    },
    Branch,
    Views {
        window: clerse_protocol::ViewsWindowId,
    },
    Card {
        view: Made,
    },
    Step {
        view: Made,
    },
}

impl Unsent {
    pub fn on_card(&self) -> bool {
        use Named::{Card, Step};
        matches!(
            self.what,
            What::Note { .. }
                | What::OtherText(_)
                | What::File(_)
                | What::Question { view: Some(_), .. }
                | What::Step { .. }
                | What::Name {
                    of: Card { .. } | Step { .. },
                    ..
                }
        )
    }

    pub fn files_mut(&mut self) -> Vec<&mut Vec<AttachmentInput>> {
        match &mut self.what {
            What::Draft { message, .. } => vec![&mut message.files],
            What::Held { messages, .. } => messages.iter_mut().map(|m| &mut m.files).collect(),
            What::Sent {
                call: Call::TurnSend { attachments, .. },
                ..
            } => vec![attachments],
            _ => vec![],
        }
    }
}

pub(super) fn says_from(call: &Call) -> Option<NodeId> {
    match call {
        Call::AsideAsk {
            node_id,
            formula: None,
            ..
        }
        | Call::TurnSend { node_id, .. }
        | Call::TurnResend {
            node_id,
            prompt: Some(_),
            ..
        } => Some(*node_id),
        _ => None,
    }
}

impl Model {
    pub fn made(&self, id: NodeId) -> Option<(Made, Made)> {
        let node = self.any_node(id)?;
        let project = self.projects.iter().find(|p| p.id == node.project_id)?;
        Some((project.into(), node.into()))
    }

    pub fn figure_card(&self, view: ViewId) -> Option<Card> {
        let view = self.figure(view)?;
        let project = self.projects.iter().find(|p| p.id == view.project_id)?;
        Some(Card {
            project: project.into(),
            view: view.into(),
        })
    }

    pub fn has(&self, m: Made) -> bool {
        (self.index_of(m.id)).is_some_and(|i| self.nodes[i].created_at == m.at)
    }

    pub fn sent_unanswered<'a>(
        &self,
        wire: impl Iterator<Item = (u64, &'a Call)>,
    ) -> Vec<(NodeId, What)> {
        let wire = wire.filter_map(|(request, call)| {
            let from = says_from(call)?;
            let (out, view) = match call {
                Call::AsideAsk { view_id, .. } => (&self.asks_out, *view_id),
                _ => (&self.turns_out, None),
            };
            let out = *out.iter().find(|o| o.from == from && o.view == view)?;
            Some((TurnOut { request, ..out }, call))
        });
        let lost = self.lost_sends.iter().map(|(out, call)| (*out, call));
        (wire.chain(lost))
            .filter_map(|(out, call)| {
                let what = What::Sent {
                    call: call.clone(),
                    request: out.request,
                    since: None,
                    stood: out.stood,
                    newest: out.newest,
                    card: out.card,
                };
                Some((says_from(call)?, what))
            })
            .collect()
    }

    pub fn newest_before(&self, line: NodeId) -> Option<NodeId> {
        if (self.any_node(line)).is_some_and(|n| n.status == NodeStatus::Draft) {
            return Some(line - 1);
        }
        let all = self.nodes.iter().chain(self.menu_nodes.values().flatten());
        all.map(|n| n.id).max()
    }

    pub fn spoken_since(&self, line: NodeId, newest: Option<NodeId>) -> bool {
        self.nodes.iter().any(|n| {
            n.role == Role::User
                && n.status != NodeStatus::Draft
                && newest.is_some_and(|newest| n.id > newest)
                && self.own_line(n.id).is_some_and(|l| l.head == line)
        })
    }

    pub fn sent_since(
        &self,
        line: NodeId,
        text: &str,
        newest: Option<NodeId>,
        request: Option<u64>,
    ) -> bool {
        let text = text.trim();
        self.nodes.iter().any(|n| {
            if n.role != Role::User || n.status == NodeStatus::Draft {
                return false;
            }
            if let (Some(id), Some(request)) = (n.content.send_id, request) {
                return id == request;
            }
            newest.is_some_and(|newest| n.id > newest)
                && !text.is_empty()
                && n.content.text.trim().starts_with(text)
                && self.own_line(n.id).is_some_and(|l| l.head == line)
        })
    }

    pub fn sent_before(
        &mut self,
        call: Call,
        request: u64,
        stood: Option<NodeId>,
        newest: NodeId,
        card: Option<Card>,
    ) {
        let (Some(from), Some(project_id)) = (says_from(&call), self.project) else {
            return;
        };
        let (ask, view) = match call {
            Call::AsideAsk { view_id, .. } => (true, view_id),
            _ => (false, None),
        };
        let out = TurnOut {
            from,
            view,
            card,
            stood,
            newest,
            request,
        };
        self.lost_sends.push((out, call));
        if !ask {
            self.settle_lost_sends(project_id);
        } else if self.listed.contains(&Call::AsideList { project_id }) {
            self.settle_lost_asks();
        }
    }

    pub(crate) fn sent_by_an_older_app(
        &mut self,
        call: &Call,
        stood: Option<NodeId>,
        newest: NodeId,
        card: Option<Card>,
    ) {
        let Some(from) = says_from(call) else { return };
        let (all, view) = match call {
            Call::AsideAsk { view_id, .. } => (&mut self.asks_out, *view_id),
            _ => (&mut self.turns_out, None),
        };
        all.push(TurnOut {
            from,
            view,
            card,
            stood,
            newest,
            request: 0,
        });
    }

    pub fn never_sent(&self) -> Vec<Call> {
        let kept = self.turns_kept().chain(self.folder_kept()).cloned();
        let back = self.returned.iter().chain(&self.went_on);
        let returned = back.map(|(node_id, m)| Call::TurnSend {
            node_id: *node_id,
            prompt: m.text.clone(),
            options: TurnOptions::default(),
            attachments: m.files.clone(),
            goes_on: true,
        });
        kept.chain(returned).collect()
    }

    pub fn first_unsent(&self) -> Vec<(ProjectId, Message, TurnOptions)> {
        (self.first_message.iter().chain(&self.first_returned))
            .map(|m| {
                let message = Message {
                    text: m.prompt.clone(),
                    files: m.attachments.clone(),
                };
                (m.project, message, m.options.clone())
            })
            .collect()
    }

    pub fn shown_edits_unsaved(&self) -> impl Iterator<Item = &(NodeId, String)> {
        self.shown_edits_out.iter().chain(&self.shown_edits_back)
    }
}
