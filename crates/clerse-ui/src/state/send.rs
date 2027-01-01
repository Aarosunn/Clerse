use super::daemon::turn_from;
use super::*;
use crate::chat::queue::{Held, Next, Until};

pub(crate) struct Answered {
    pub account: AccountId,
    pub model: String,
    pub asked: TurnOptions,
}

impl Model {
    /// What the nearest user turn at or above `from` ran with (ADR 0006). The first account is the
    /// daemon's default and is not named. Never the permission mode: that is the chat's own
    /// (`chat.get_mode`).
    pub fn inherited_options(&self, from: NodeId) -> TurnOptions {
        inherited_options(from, |id| self.index_of(id).map(|i| &self.nodes[i]))
    }

    pub(crate) fn answered_last(&self, head: NodeId, tip: NodeId) -> Option<Answered> {
        let node = |id| self.index_of(id).map(|i| &self.nodes[i]);
        let (head, tip) = (node(head)?, node(tip)?);
        let cleared_to = head.content.window_session_epoch.unwrap_or(0);
        let session = cleared_to.max(tip.content.session_epoch);
        std::iter::successors(Some(tip), |n| n.parent_id.and_then(node))
            .take_while(|n| n.content.session_epoch >= session)
            .find_map(|n| {
                let model = (n.content.model.clone()).filter(|_| n.role == Role::Assistant)?;
                Some(Answered {
                    account: n.account_id,
                    model,
                    asked: self.inherited_options(n.id),
                })
            })
    }

    pub fn attach(&mut self, a: AttachmentInput) {
        let name = a.name.clone();
        match crate::chat::attach::push(&mut self.attachments, a) {
            Ok(true) => self.status.clear(),
            Ok(false) => self.say_already_attached(&name),
            Err(why) => self.set_error(why),
        }
    }

    pub(crate) fn say_already_attached(&mut self, name: &str) {
        self.status = format!("{name} is already attached");
    }

    pub fn remove_attachment(&mut self, i: usize) {
        if i < self.attachments.len() {
            self.attachments.remove(i);
        }
    }

    pub fn submit(&mut self, text: &str) -> Vec<Call> {
        self.prompt.set(text);
        self.send()
    }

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
            goes_on: true,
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
        if let Some(node_id) = self.desc_armed {
            if self.prompt.text.trim().chars().count() > super::about::DESCRIPTION_MAX {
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
        if self.lacks_a_repo(self.resend.or(self.live_selected())) {
            return self.look_for_repos();
        }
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
                    goes_on: true,
                };
                self.his_turn(call)
            }
            None => {
                let Some(project_id) = self.project else {
                    self.prompt.set(&prompt);
                    self.status = "add a project first: ctrl-n".into();
                    return vec![];
                };
                if self.first_message.is_some() || self.sets_time_in_first() {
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
                    repos: self.picked_paths(),
                }]
            }
        }
    }

    pub(super) fn send_target(&self, id: NodeId) -> Option<NodeId> {
        let tip = self.line_of(id)?.tip;
        let node = &self.nodes[self.index_of(tip)?];
        (node.role == Role::Assistant || node.status == NodeStatus::Draft).then_some(tip)
    }

    pub(crate) fn waits_for(&self, at: NodeId) -> Option<(NodeId, Until)> {
        let tip = self.own_line(at)?.tip;
        let runs = (self.message(tip)).is_some_and(|n| n.status == NodeStatus::Streaming);
        if runs {
            return Some((tip, Until::ReplyEnds));
        }
        let sent = (self.turns_out.iter()).any(|o| self.one_window(o.from, at));
        (sent || self.turn_reads_cards(at)).then_some((tip, Until::SendIsAnswered))
    }

    pub(crate) fn next_of(&self, held: &Held) -> Next {
        if self.is_looked_up(held.node) {
            return Next::Wait;
        }
        let Some(line) = self.own_line(held.node) else {
            let gone = held.until != Until::ReplyEnds && self.nodes_of == Some(held.project);
            return if gone { Next::GiveBack } else { Next::Wait };
        };
        let on_its_way = || {
            let lost = self.lost_sends.iter().map(|(_, call)| call);
            let mut kept = self.turns_kept().chain(self.folder_kept()).chain(lost);
            self.turns_out
                .iter()
                .any(|o| self.one_window(o.from, held.node))
                || kept.any(|c| turn_from(c).is_some_and(|n| self.one_window(n, held.node)))
        };
        let is_over = |id| (self.message(id)).is_some_and(|n| n.status == NodeStatus::Done);
        match held.until {
            Until::ReplyEnds if !is_over(held.node) => return Next::Wait,
            Until::SendIsAnswered if on_its_way() => return Next::Wait,
            _ => {}
        }
        let replies = (self.message(line.tip)).is_some_and(|n| n.role == Role::Assistant);
        match held.until {
            _ if line.tip != held.node && replies => Next::Follow(line.tip),
            Until::SendIsAnswered => Next::GiveBack,
            Until::ReplyEnds | Until::MoreIsHeard => Next::Wait,
        }
    }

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

    pub(crate) fn lasting(&self, id: NodeId) -> NodeId {
        let n = self.index_of(id).map(|i| &self.nodes[i]);
        let asked = n.filter(|n| n.role != Role::User).and_then(|n| n.parent_id);
        self.first_attempt(asked.unwrap_or(id))
    }

    pub(super) fn set_standing(&mut self, id: NodeId) {
        let first = self.first_attempt(id);
        for n in &mut self.nodes {
            if n.content.resend_of.unwrap_or(n.id) == first {
                n.content.replaced = n.id != id;
            }
        }
    }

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

    fn ask_again(&mut self, node_id: NodeId, prompt: Option<String>) -> Vec<Call> {
        let mut options = self.turn_options.clone();
        if options.account_id.is_none() {
            let on = |id| self.index_of(id).map(|i| self.nodes[i].account_id);
            let now = self.line_of(node_id).and_then(|l| on(l.tip));
            options.account_id = now.filter(|_| now != on(node_id));
        }
        self.his_turn(Call::TurnResend {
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
            repos: None,
        };
        self.go_to_new(call, text.unwrap_or_default())
    }

    pub(crate) fn branch_at(&mut self, reply: NodeId, options: TurnOptions) -> Vec<Call> {
        let Some(project_id) = self.message(reply).map(|n| n.project_id) else {
            return vec![];
        };
        let call = Call::BranchCreate {
            project_id,
            parent_id: Some(reply),
            message_id: None,
            options,
            repos: None,
        };
        self.go_to_new(call, String::new())
    }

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
            repos: self.picked_paths(),
        };
        self.go_to_new(call, String::new())
    }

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
            options: sel.map_or_default(|_| self.turn_options.clone()),
            repos: self.picked_paths().filter(|_| sel.is_none()),
        };
        self.go_to_new(call, String::new())
    }
}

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
