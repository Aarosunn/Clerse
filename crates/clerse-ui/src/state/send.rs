//! Sending: attachments, submit, send, retry, edit-resend, branch and new root chats.

use super::*;

impl Model {
    /// The model, effort and permission mode the nearest user turn at or above `from` asked for,
    /// per field: what a thread (a fork head especially) shows and resends (ADR 0006).
    pub fn inherited_options(&self, from: NodeId) -> clerse_protocol::TurnOptions {
        let mut out = clerse_protocol::TurnOptions::default();
        let mut cur = Some(from);
        while let Some(id) = cur {
            let Some(n) = self.nodes.iter().find(|n| n.id == id) else {
                break;
            };
            if n.role == Role::User {
                let c = &n.content;
                out.model = out.model.or_else(|| c.model.clone());
                out.effort = out.effort.or(c.effort);
                out.permission_mode = out.permission_mode.or(c.permission_mode);
            }
            cur = n.parent_id;
        }
        out
    }

    /// Put one more chip above the text box; the next turn carries it. A copy of one already
    /// there (same name and size) is not added.
    pub fn attach(&mut self, a: AttachmentInput) {
        let name = a.name.clone();
        match crate::chat::attach::push(&mut self.attachments, a) {
            Ok(true) => self.status = format!("attached {name}"),
            Ok(false) => self.status = format!("{name} is already attached"),
            Err(e) => self.set_error(e),
        }
    }

    /// A picked or dropped file as a chip; with `images_only`, a file that is not an image is
    /// refused.
    pub fn attach_path(&mut self, path: &std::path::Path, images_only: bool) {
        if images_only && !crate::chat::attach::is_image(path) {
            let name = path.file_name().unwrap_or(path.as_os_str());
            return self.set_error(format!("{}: not an image", name.to_string_lossy()));
        }
        match crate::chat::attach::read_file(path) {
            Ok(a) => self.attach(a),
            Err(e) => self.set_error(e),
        }
    }

    pub fn remove_attachment(&mut self, i: usize) {
        if i < self.attachments.len() {
            self.attachments.remove(i);
        }
    }

    /// The composer's Enter: send `text` to the selected thread (Continue), or start a root in an
    /// empty project. A refused prompt stays in `prompt` for the view to put back.
    pub fn submit(&mut self, text: &str) -> Vec<Call> {
        self.prompt.set(text);
        self.send()
    }

    /// Send `text` as a turn on `node`, not on the selection (a held message, once the reply
    /// it waited for is done). Offline, the text comes back as the prompt.
    pub fn submit_to(&mut self, node: NodeId, text: &str) -> Vec<Call> {
        if !self.connected {
            self.restore_prompt(text);
            return vec![];
        }
        vec![Call::TurnSend {
            node_id: node,
            prompt: text.into(),
            options: self.turn_options.clone(),
            attachments: vec![],
        }]
    }

    pub(super) fn send(&mut self) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected — prompt kept".into();
            return vec![];
        }
        // A description: the composer text, possibly empty (clears it), saved as the owner's.
        if let Some(node_id) = self.desc_armed.take() {
            let text = self.prompt.take();
            self.enter_mode(Mode::Normal);
            return vec![Call::ChatUpdate {
                node_id,
                title: None,
                description: Some(text.trim().to_owned()),
                by: clerse_protocol::Author::Owner,
                collection: None,
                state: None,
            }];
        }
        if self.prompt.text.trim().is_empty() {
            self.status = "empty prompt — type something, or Esc".into();
            return vec![];
        }
        // A side question: not a turn, not in the chat (ADR 0007).
        if self.btw_armed {
            let Some(node_id) = self.live_selected() else {
                self.status = "select a message to ask about".into();
                return vec![];
            };
            let prompt = self.prompt.take();
            self.enter_mode(Mode::Normal);
            return vec![Call::AsideAsk { node_id, prompt }];
        }
        // Editing a sent message: the text goes as a new sibling turn of it (ADR 0005).
        if let Some(node_id) = self.resend.take() {
            let prompt = Some(self.prompt.take());
            self.enter_mode(Mode::Normal);
            return vec![Call::TurnResend { node_id, prompt }];
        }
        // The daemon only continues from an assistant node or fills a draft.
        let target = self.live_selected().map(|id| self.send_target(id));
        if let Some(None) = target {
            self.status = "this prompt has no reply yet — select its reply, or b to branch".into();
            return vec![];
        }
        let prompt = self.prompt.take();
        self.enter_mode(Mode::Normal);
        match target.flatten() {
            Some(node_id) => vec![Call::TurnSend {
                node_id,
                prompt,
                options: self.turn_options.clone(),
                attachments: std::mem::take(&mut self.attachments),
            }],
            None => {
                // Empty project: make a root first, send when it exists.
                let Some(project_id) = self.project else {
                    self.prompt.set(&prompt);
                    self.status = "add a project first: ctrl-n".into();
                    return vec![];
                };
                self.queued_prompt = Some(prompt);
                self.queued_attachments = std::mem::take(&mut self.attachments);
                vec![Call::BranchCreate {
                    project_id,
                    parent_id: None,
                }]
            }
        }
    }

    /// Where a prompt typed on `id` goes: drafts and assistant nodes take it
    /// directly; an answered user node continues from its newest reply, if any.
    pub(super) fn send_target(&self, id: NodeId) -> Option<NodeId> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        if node.role == Role::Assistant || node.status == NodeStatus::Draft {
            return Some(id);
        }
        self.nodes
            .iter()
            .filter(|n| n.parent_id == Some(id) && n.role == Role::Assistant)
            .map(|n| n.id)
            .max()
    }

    /// Retry: ask the sent user message `user_node` again, unchanged, as a new sibling turn.
    pub fn retry(&mut self, user_node: NodeId) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        self.status = "retrying…".into();
        vec![Call::TurnResend {
            node_id: user_node,
            prompt: None,
        }]
    }

    /// Edit-and-resend from the bubble's own editor (C18): `text` goes as a new attempt of the
    /// sent user message `id` (ADR 0005, 0016). Nothing for a node that is not a sent user message.
    /// Refused by the daemon (`busy`), the text comes back in the box as an armed edit (`resend`).
    pub fn resend_edited(&mut self, id: NodeId, text: &str) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let sent = self
            .nodes
            .iter()
            .any(|n| n.id == id && n.role == Role::User && n.status != NodeStatus::Draft);
        if !sent {
            return vec![];
        }
        self.status = "sending the edit as a new attempt…".into();
        vec![Call::TurnResend {
            node_id: id,
            prompt: Some(text.into()),
        }]
    }

    /// Edit-and-resend: returns the sent message's text for the box and arms `resend`, so the
    /// next Enter sends the edited text as a new sibling turn (the original stays). Esc drops it.
    /// None (and nothing armed) unless `id` is a sent user message.
    pub fn edit_resend(&mut self, id: NodeId) -> Option<String> {
        let n = self.nodes.iter().find(|n| n.id == id)?;
        if n.role != Role::User || n.status == NodeStatus::Draft {
            return None;
        }
        let text = n.content.text.clone();
        self.resend = Some(id);
        self.enter_mode(Mode::Insert);
        self.status = "editing: Enter sends it as a new branch, Esc cancels".into();
        Some(text)
    }

    /// A new root chat in this project (the bar's "New chat"): a root draft, then Insert mode.
    pub fn new_root_chat(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project else {
            self.status = "add a project first: ctrl-n".into();
            return vec![];
        };
        vec![Call::BranchCreate {
            project_id,
            parent_id: None,
        }]
    }

    /// `b`: a new branch from the selected message (or back into an empty draft there).
    pub fn branch(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project else {
            self.status = "add a project first: ctrl-n".into();
            return vec![];
        };
        // Reuse an empty draft (the node itself, or a child of it) instead of piling up more.
        let sel = self.live_selected();
        let draft = sel.and_then(|sel| {
            self.nodes.iter().find(|n| {
                n.status == NodeStatus::Draft
                    && (n.id == sel || (n.parent_id == Some(sel) && n.content.text.is_empty()))
            })
        });
        if let Some(id) = draft.map(|n| n.id) {
            self.select(Some(id));
            // The ring's New branch can run while a request waits: the composer takes the keys.
            self.focus_new_composer();
            return vec![];
        }
        vec![Call::BranchCreate {
            project_id,
            parent_id: sel,
        }]
    }
}
