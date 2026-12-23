//! What the user wrote and the daemon does not have (yet), as it is kept over the end of the app
//! (`app::unsent` puts it on disk, `workbench::unsent` collects it and puts it back).

use super::*;
use serde::{Deserialize, Serialize};

pub use super::lost::Of;

/// A workspace or a message, by its id and when it was made: ids are used again after a purge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub id: i64,
    pub at: i64,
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

impl From<&Project> for Made {
    fn from(p: &Project) -> Self {
        Made {
            id: p.id,
            at: p.created_at,
        }
    }
}

/// One text and where it was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unsent {
    /// None: no workspace was open yet.
    pub project: Option<Made>,
    /// The message it is about, or any of the line it was typed in. None: the "New chat" of a
    /// workspace without a chat.
    pub node: Option<Made>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum What {
    /// In the text box of a line, with what was picked there.
    Draft {
        message: Message,
        options: TurnOptions,
        /// The newest message there was then ([`Model::sent_since`]).
        #[serde(default)]
        newest: Option<NodeId>,
    },
    /// Picked for the next message of a line, or of a workspace's "New chat".
    Pick {
        options: TurnOptions,
        /// The newest message there was then ([`Model::spoken_since`]).
        newest: Option<NodeId>,
    },
    /// In the queue of a line, until `reply` ends.
    Held {
        reply: Made,
        messages: Vec<Message>,
        after_stop: bool,
        options: TurnOptions,
    },
    /// In the editor of a message, or of what a reply shows.
    Edit { reply: bool, text: String },
    /// A side question in the btw panel of a line. `open`: the panel was.
    Question { text: String, open: bool },
    /// In the description field of a chat, or saved there and not confirmed.
    About { text: String },
    /// The same in the text box (`E`), where only Enter saves it.
    AboutInBox { text: String },
    /// On a card, and not confirmed (`state::notes`).
    Note {
        view: Made,
        text: String,
        known: Vec<u64>,
    },
    /// In the "Add a step" line of a card.
    Step { view: Made, text: String },
    /// In a rename field.
    Name { of: Named, text: String },
    /// A name that was saved, and not confirmed (`state::lost`).
    Again {
        of: Of,
        value: Value,
        known: Vec<Value>,
    },
    /// Sent, and nobody knows whether it arrived ([`Model::sent_before`]).
    Sent {
        call: Call,
        request: u64,
        stood: Option<NodeId>,
        newest: NodeId,
    },
}

/// Whose name, or new step, a rename field holds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Named {
    /// `tab`: in its own tab, not its section's.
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
    /// It belongs to a card, not to a message.
    pub(crate) fn on_card(&self) -> bool {
        use Named::{Card, Step};
        matches!(
            self.what,
            What::Note { .. }
                | What::Step { .. }
                | What::Name {
                    of: Card { .. } | Step { .. },
                    ..
                }
        )
    }

    /// The attachments in it.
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

/// The node a call with words of the user goes from.
fn says_from(call: &Call) -> Option<NodeId> {
    match call {
        Call::AsideAsk { node_id, .. }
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
    /// Message `id` and its workspace, if they are loaded.
    pub(crate) fn made(&self, id: NodeId) -> Option<(Made, Made)> {
        let node = self.any_node(id)?;
        let project = self.projects.iter().find(|p| p.id == node.project_id)?;
        Some((project.into(), node.into()))
    }

    /// `m` is loaded, and no other message that got its id.
    pub(crate) fn has(&self, m: Made) -> bool {
        (self.index_of(m.id)).is_some_and(|i| self.nodes[i].created_at == m.at)
    }

    /// The words that went out and may have arrived, each with the node they went from. `wire`: the
    /// connection's calls without an answer, by request id.
    pub(crate) fn sent_unanswered<'a>(
        &self,
        wire: impl Iterator<Item = (u64, &'a Call)>,
    ) -> Vec<(NodeId, What)> {
        let wire = wire.filter_map(|(request, call)| {
            let from = says_from(call)?;
            let out = match call {
                Call::AsideAsk { .. } => &self.asks_out,
                _ => &self.turns_out,
            };
            let out = *out.iter().find(|o| o.from == from)?;
            Some((TurnOut { request, ..out }, call))
        });
        let lost = self.lost_sends.iter().map(|(out, call)| (*out, call));
        (wire.chain(lost))
            .filter_map(|(out, call)| {
                let what = What::Sent {
                    call: call.clone(),
                    request: out.request,
                    stood: out.stood,
                    newest: out.newest,
                };
                Some((says_from(call)?, what))
            })
            .collect()
    }

    /// The newest message that is known, before the text in the box of `line` is sent.
    pub(crate) fn newest_before(&self, line: NodeId) -> Option<NodeId> {
        // A branch that has no message yet: its first one takes that node.
        if (self.any_node(line)).is_some_and(|n| n.status == NodeStatus::Draft) {
            return Some(line - 1);
        }
        let all = self.nodes.iter().chain(self.menu_nodes.values().flatten());
        all.map(|n| n.id).max()
    }

    /// The user said something in `line` after message `newest`.
    pub(crate) fn spoken_since(&self, line: NodeId, newest: Option<NodeId>) -> bool {
        self.nodes.iter().any(|n| {
            n.role == Role::User
                && n.status != NodeStatus::Draft
                && newest.is_some_and(|newest| n.id > newest)
                && self.own_line(n.id).is_some_and(|l| l.head == line)
        })
    }

    /// The box of `line` held `text` when an app ended. It was sent after all: by `request`, if that
    /// is known, else a message came to the line since (after `newest`) that says this and what was
    /// typed in the last second.
    pub(crate) fn sent_since(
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

    /// The app that sent `call` ended before the answer came: the daemon's lists tell whether it
    /// arrived, as after a lost connection. The open workspace's messages are loaded.
    pub(crate) fn sent_before(
        &mut self,
        call: Call,
        request: u64,
        stood: Option<NodeId>,
        newest: NodeId,
    ) {
        let (Some(from), Some(project_id)) = (says_from(&call), self.project) else {
            return;
        };
        let ask = matches!(call, Call::AsideAsk { .. });
        let out = TurnOut {
            from,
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

    /// Messages that wait inside the model: for their chat's mode, for the answer about the folder's
    /// files, or for their workspace to be open.
    pub(crate) fn never_sent(&self) -> Vec<Call> {
        let kept = self.turns_kept().chain(self.folder_kept()).cloned();
        let returned = self.returned.iter().map(|(node_id, m)| Call::TurnSend {
            node_id: *node_id,
            prompt: m.text.clone(),
            options: TurnOptions::default(),
            attachments: m.files.clone(),
        });
        kept.chain(returned).collect()
    }

    /// First messages of workspaces whose chat is not made yet.
    pub(crate) fn first_unsent(&self) -> Vec<(ProjectId, Message, TurnOptions)> {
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

    /// Edits of what a reply shows that the daemon has not confirmed.
    pub(crate) fn shown_edits_unsaved(&self) -> impl Iterator<Item = &(NodeId, String)> {
        self.shown_edits_out.iter().chain(&self.shown_edits_back)
    }
}
