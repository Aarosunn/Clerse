//! Sending: attachments, submit, send, retry, edit-resend, branch and new root chats.

use super::*;

impl Model {
    /// The account, model and effort the nearest user turn at or above `from` ran with, the last
    /// two per field: what a thread (a fork especially) shows and resends (ADR 0006). A model or an
    /// effort of another account means nothing to this one, so the walk ends where the account
    /// changes. The first account is what the daemon takes when none is named, so it is not named:
    /// a chat nobody chose for sends nothing. Never the permission mode: that is the chat's own
    /// (`chat.get_mode`).
    pub fn inherited_options(&self, from: NodeId) -> TurnOptions {
        // (Asked on each frame of a reply: not a search of the whole chat per message.)
        inherited_options(from, |id| self.index_of(id).map(|i| &self.nodes[i]))
    }

    /// Put one more chip above the text box; the next turn carries it. A copy of one already
    /// there (same name and size) is not added.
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

    /// A picked, dropped or pasted file as a chip, or why it is none; with `images_only`, a file
    /// that is not an image is refused.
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

    /// The composer's Enter: send `text` to the selected thread (Continue), or start a root in an
    /// empty project. A refused prompt stays in `prompt` for the view to put back.
    pub fn submit(&mut self, text: &str) -> Vec<Call> {
        self.prompt.set(text);
        self.send()
    }

    /// Send `message` as a turn on `node`, not on the selection (a held message, once the reply
    /// it waited for is done). Offline, it goes back to the box of its window.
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
        // A description: the composer text, possibly empty (clears it), saved as the owner's.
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
        // Editing a sent message: the text goes in its place (ADR 0024).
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
        // The text box keeps the keys, as in the artifact: what is typed next is text. On the
        // canvas its letters would be keys, and `y` allows what a request card asks for.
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
                // Empty project: make a root first, send when it exists.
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
                    options, // the chat keeps them if the message has to come back
                }]
            }
        }
    }

    /// Where a prompt typed while `id` is selected goes: the end of its window's line, whichever
    /// message of it that is. Sent from an older reply it would make a branch, and only the
    /// user's own branch actions do that. The daemon goes on from a reply or fills a draft.
    pub(super) fn send_target(&self, id: NodeId) -> Option<NodeId> {
        let tip = self.line_of(id)?.tip;
        let node = &self.nodes[self.index_of(tip)?];
        (node.role == Role::Assistant || node.status == NodeStatus::Draft).then_some(tip)
    }

    /// The attempt that stands in the place of sent message `id`; `id` when none is loaded.
    pub(super) fn standing(&self, id: NodeId) -> NodeId {
        self.attempts(id)
            .filter(|n| !n.content.replaced)
            .map(|n| n.id)
            .max()
            .unwrap_or(id)
    }

    /// Every attempt at the message `id` is an attempt at.
    fn attempts(&self, id: NodeId) -> impl Iterator<Item = &Node> {
        let first = self.first_attempt(id);
        (self.nodes.iter()).filter(move |n| n.content.resend_of.unwrap_or(n.id) == first)
    }

    fn first_attempt(&self, id: NodeId) -> NodeId {
        let n = self.index_of(id).map(|i| &self.nodes[i]);
        n.and_then(|n| n.content.resend_of).unwrap_or(id)
    }

    /// Attempt `id` stands in its message's place now, the others do not.
    pub(super) fn set_standing(&mut self, id: NodeId) {
        let first = self.first_attempt(id);
        for n in &mut self.nodes {
            if n.content.resend_of.unwrap_or(n.id) == first {
                n.content.replaced = n.id != id;
            }
        }
    }

    /// The daemon put `new` in the place of attempt `old`: one undo step of `new`'s canvas,
    /// wherever the user is by now. Undo and redo choose which one stands; nothing runs again.
    pub(super) fn replaced_turn(&mut self, new: &Node, old: NodeId, edited: bool) {
        let label = if edited {
            "edit a message"
        } else {
            "retry a message"
        };
        let stand = |node_id| vec![Call::TurnRestore { node_id }];
        let entry = Entry::new(label, stand(old), stand(new.id));
        // It is done already: nothing goes out for it.
        (self.undo).push_doing(Surface::Canvas(new.project_id), entry, &[]);
    }

    /// Message `node_id` once more, on what the text box of its window shows (`turn_options`). That does
    /// not name the account of the window's last message: it is named here for a message that ran on
    /// another, whose own the daemon would take.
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

    /// Retry: ask the sent user message `user_node` again, its text unchanged; the new turn takes its
    /// place.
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

    /// Edit-and-resend from the bubble's own editor (C18): `text` goes in the place of the
    /// sent user message `id` (ADR 0024). Nothing for a node that is not a sent user message.
    /// Refused by the daemon (`busy`), the text comes back in the box as an armed edit (`resend`).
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

    /// The branch button: a new branch beside the sent user message `id`, which starts with
    /// `options` and with that message's text in its box (`branch_made`). Nothing for a node that
    /// is not a sent user message.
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

    /// The daemon made branch `head`: one undo step of its canvas, wherever the user is by now.
    pub(super) fn branch_made(&mut self, head: &Node) {
        let node_id = head.id;
        let entry = Entry::new(
            "branch from a message",
            vec![Call::NodeDelete { node_id }],
            vec![Call::NodeRestore { node_id }],
        );
        // It is done already: nothing goes out for it.
        (self.undo).push_doing(Surface::Canvas(head.project_id), entry, &[]);
    }

    /// A new root chat in this project (the bar's "New chat"): a root draft, then Insert mode.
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

/// [`Model::inherited_options`] with the caller's way to a message.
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
            out.model = out.model.or_else(|| c.model.clone());
            out.effort = out.effort.or_else(|| c.effort.clone());
            if out.model.is_some() && out.effort.is_some() {
                break;
            }
        }
        cur = n.parent_id.and_then(&node);
    }
    out.account_id = account.filter(|&a| a != clerse_protocol::FIRST_ACCOUNT);
    out
}
