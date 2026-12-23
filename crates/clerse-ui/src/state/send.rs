use super::*;

impl Model {
    /// What the nearest user turn at or above `from` ran with (ADR 0006). The first account is the
    /// daemon's default and is not named. Never the permission mode: that is the chat's own
    /// (`chat.get_mode`).
    pub fn inherited_options(&self, from: NodeId) -> TurnOptions {
        inherited_options(from, |id| self.index_of(id).map(|i| &self.nodes[i]))
    }

    /// A copy of one already there is not added.
    pub fn attach(&mut self, a: AttachmentInput) {
        if let Err(why) = self.add_chip(a) {
            self.set_error(why);
        }
    }

    fn add_chip(&mut self, a: AttachmentInput) -> Result<(), String> {
        let name = a.name.clone();
        match crate::chat::attach::push(&mut self.attachments, a)? {
            true => self.status.clear(),
            false => self.status = format!("{name} is already attached"),
        }
        Ok(())
    }

    /// With `images_only`, a file that is not an image is refused.
    pub fn attach_path(&mut self, path: &std::path::Path, images_only: bool) -> Result<(), String> {
        if images_only && !crate::chat::attach::is_image(path) {
            let name = path.file_name().unwrap_or(path.as_os_str());
            return Err(format!("{}: not an image", name.to_string_lossy()));
        }
        self.add_chip(crate::chat::attach::read_file(path)?)
    }

    pub fn remove_attachment(&mut self, i: usize) {
        if i < self.attachments.len() {
            self.attachments.remove(i);
        }
    }

    /// A refused prompt stays in `prompt` for the view to put back.
    pub fn submit(&mut self, text: &str) -> Vec<Call> {
        self.prompt.set(text);
        self.send()
    }

    /// To `node`, not to the selection. Offline, it goes back to the box of its window.
    pub fn submit_to(&mut self, node: NodeId, message: impl Into<Message>) -> Vec<Call> {
        let message = message.into();
        if !self.connected {
            self.returned.push((node, message));
            return vec![];
        }
        self.turn(Call::TurnSend {
            node_id: node,
            prompt: message.text,
            options: self.turn_options.clone(),
            attachments: message.files,
        })
    }

    pub(super) fn send(&mut self) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected — prompt kept".into();
            return vec![];
        }
        if !self.prompt.text.trim().is_empty() && self.send_when_there() {
            return vec![];
        }
        if let Some(node_id) = self.desc_armed.take() {
            if self.prompt.text.trim().chars().count() > super::about::DESCRIPTION_MAX {
                self.desc_armed = Some(node_id);
                self.status = "a description has at most 200 characters".into();
                return vec![];
            }
            let text = self.prompt.take();
            let sent = (text.trim().to_owned(), false);
            self.abouts.insert(node_id, sent);
            self.enter_mode(Mode::Normal);
            return vec![Call::ChatUpdate {
                node_id,
                title: None,
                tab_named: None,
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
        if self.btw_armed {
            let Some(node_id) = self.live_selected() else {
                self.status = "select a message to ask about".into();
                return vec![];
            };
            let prompt = self.prompt.take();
            self.enter_mode(Mode::Normal);
            return vec![Call::AsideAsk { node_id, prompt }];
        }
        // ADR 0024.
        if let Some(node_id) = self.resend.take() {
            let prompt = Some(self.prompt.take());
            self.enter_mode(Mode::Normal);
            return self.ask_again(node_id, prompt);
        }
        let target = self.live_selected().map(|id| self.send_target(id));
        if let Some(None) = target {
            self.status = "the last message has no reply yet: retry it first".into();
            return vec![];
        }
        let prompt = self.prompt.take();
        match target.flatten() {
            Some(node_id) => {
                let call = Call::TurnSend {
                    node_id,
                    prompt,
                    options: self.turn_options.clone(),
                    attachments: std::mem::take(&mut self.attachments),
                };
                self.turn(call)
            }
            None => {
                let Some(project_id) = self.project else {
                    self.prompt.set(&prompt);
                    self.status = "add a project first: ctrl-n".into();
                    return vec![];
                };
                if self.first_message.is_some() {
                    self.prompt.set(&prompt);
                    self.status = "the message before this one is still on its way".into();
                    return vec![];
                }
                let options = self.turn_options.clone();
                self.first_message = Some(picked_mode::FirstMessage {
                    project: project_id,
                    prompt,
                    options: options.clone(),
                    attachments: std::mem::take(&mut self.attachments),
                });
                vec![Call::BranchCreate {
                    project_id,
                    parent_id: None,
                    message_id: None,
                    options,
                }]
            }
        }
    }

    /// The end of its window's line, whichever message of it `id` is: sent from an older reply it
    /// would make a branch, and only the user's own branch actions do that.
    pub(super) fn send_target(&self, id: NodeId) -> Option<NodeId> {
        let tip = self.line_of(id)?.tip;
        let node = &self.nodes[self.index_of(tip)?];
        (node.role == Role::Assistant || node.status == NodeStatus::Draft).then_some(tip)
    }

    /// `id` when none is loaded.
    pub(super) fn standing(&self, id: NodeId) -> NodeId {
        self.attempts(id)
            .filter(|n| !n.content.replaced)
            .map(|n| n.id)
            .max()
            .unwrap_or(id)
    }

    fn attempts(&self, id: NodeId) -> impl Iterator<Item = &Node> {
        let first = self.first_attempt(id);
        (self.nodes.iter()).filter(move |n| n.content.resend_of.unwrap_or(n.id) == first)
    }

    fn first_attempt(&self, id: NodeId) -> NodeId {
        let n = self.index_of(id).map(|i| &self.nodes[i]);
        n.and_then(|n| n.content.resend_of).unwrap_or(id)
    }

    pub(super) fn set_standing(&mut self, id: NodeId) {
        let first = self.first_attempt(id);
        for n in &mut self.nodes {
            if n.content.resend_of.unwrap_or(n.id) == first {
                n.content.replaced = n.id != id;
            }
        }
    }

    /// One undo step of `new`'s canvas, wherever the user is by now. Undo and redo choose which
    /// attempt stands; nothing runs again (ADR 0024).
    pub(super) fn replaced_turn(&mut self, new: &Node, old: NodeId, edited: bool) {
        let label = if edited {
            "edit a message"
        } else {
            "retry a message"
        };
        let stand = |node_id| vec![Call::TurnRestore { node_id }];
        let entry = Entry::new(label, stand(old), stand(new.id));
        (self.undo).push_doing(Surface::Canvas(new.project_id), entry, &[]);
    }

    /// On what the text box of its window shows (ADR 0024).
    fn ask_again(&mut self, node_id: NodeId, prompt: Option<String>) -> Vec<Call> {
        let mut options = self.turn_options.clone();
        if options.account_id.is_none() {
            let on = |id| self.index_of(id).map(|i| self.nodes[i].account_id);
            let now = self.line_of(node_id).and_then(|l| on(l.tip));
            options.account_id = now.filter(|_| now != on(node_id));
        }
        self.turn(Call::TurnResend {
            node_id,
            prompt,
            options,
        })
    }

    pub fn retry(&mut self, user_node: NodeId) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let asked = self.index_of(user_node).map(|i| &self.nodes[i]);
        if asked.is_some_and(|n| n.content.woken) {
            self.status = "Claude went on by itself there: write a message instead".into();
            return vec![];
        }
        self.status.clear();
        self.ask_again(user_node, None)
    }

    /// Nothing for a node that is not a sent user message. Refused (`busy`), the text comes back in
    /// the box as an armed edit (`resend`).
    pub fn resend_edited(&mut self, id: NodeId, text: &str) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        if !self.is_sent_message(id) {
            return vec![];
        }
        self.status.clear();
        self.ask_again(id, Some(text.into()))
    }

    pub(crate) fn is_sent_message(&self, id: NodeId) -> bool {
        (self.nodes.iter())
            .any(|n| n.id == id && n.role == Role::User && n.status != NodeStatus::Draft)
    }

    /// Starts with `options` and with the message's text in its box ([`Self::branch_made`]).
    pub fn branch_beside(&mut self, id: NodeId, options: TurnOptions) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let Some(project_id) = self.project.filter(|_| self.is_sent_message(id)) else {
            return vec![];
        };
        let text = self
            .index_of(id)
            .map(|i| self.nodes[i].content.text.clone());
        let call = Call::BranchCreate {
            project_id,
            parent_id: None,
            message_id: Some(id),
            options,
        };
        self.go_to_new(call, text.unwrap_or_default())
    }

    /// One undo step of `head`'s canvas, wherever the user is by now.
    pub(super) fn branch_made(&mut self, head: &Node) {
        let node_id = head.id;
        let entry = Entry::new(
            "branch from a message",
            vec![Call::NodeDelete { node_id }],
            vec![Call::NodeRestore { node_id }],
        );
        (self.undo).push_doing(Surface::Canvas(head.project_id), entry, &[]);
    }

    pub fn new_root_chat(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project else {
            self.status = "add a project first: ctrl-n".into();
            return vec![];
        };
        let call = Call::BranchCreate {
            project_id,
            parent_id: None,
            message_id: None,
            options: Default::default(),
        };
        self.go_to_new(call, String::new())
    }

    /// Or back into an empty draft there.
    pub fn branch(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project else {
            self.status = "add a project first: ctrl-n".into();
            return vec![];
        };
        let sel = self.live_selected();
        let draft = sel.and_then(|sel| {
            self.nodes.iter().find(|n| {
                n.status == NodeStatus::Draft
                    && (n.id == sel || (n.parent_id == Some(sel) && n.content.text.is_empty()))
            })
        });
        if let Some(id) = draft.map(|n| n.id) {
            self.select(Some(id));
            self.focus_composer_over_card();
            return vec![];
        }
        let call = Call::BranchCreate {
            project_id,
            parent_id: sel,
            message_id: None,
            options: sel.map(|_| self.turn_options.clone()).unwrap_or_default(),
        };
        self.go_to_new(call, String::new())
    }
}

/// What the nearest message at or above `from` that names a model or a level was sent with: where it
/// names only one, the other was the CLI's own choice.
pub(crate) fn inherited_options<'a>(
    from: NodeId,
    node: impl Fn(NodeId) -> Option<&'a Node>,
) -> TurnOptions {
    let mut out = TurnOptions::default();
    let mut account = None;
    let mut cur = node(from);
    while let Some(n) = cur {
        if n.role == Role::User {
            if *account.get_or_insert(n.account_id) != n.account_id {
                break;
            }
            let c = &n.content;
            if c.model.is_some() || c.effort.is_some() {
                (out.model, out.effort) = (c.model.clone(), c.effort.clone());
                break;
            }
        }
        cur = n.parent_id.and_then(&node);
    }
    out.account_id = account.filter(|&a| a != clerse_protocol::FIRST_ACCOUNT);
    out
}
