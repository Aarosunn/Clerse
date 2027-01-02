use std::collections::{HashMap, HashSet};

use clerse_protocol::{
    Call, ChatInbox, ChatMessage, ErrorCode, FolderAsked, MessageId, Node, NodeId, Pause,
    ProjectId, RpcError, ScheduleId, Writer,
};
use serde_json::Value;

use super::Model;
use crate::canvas::scene::Sender;
use crate::derive::{KeptThreads, agent_look, name_of_window, tip_line, title_of};

#[derive(Debug, Default)]
pub(crate) struct Inboxes {
    of: HashMap<NodeId, Inbox>,
    pub(super) asking: Vec<AskingChat>,
    asked: HashSet<NodeId>,
    senders: HashMap<NodeId, Home>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AskingChat {
    pub chat: NodeId,
    pub project: ProjectId,
    pub about: FolderAsked,
    pub says: String,
    pub since: i64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Inbox {
    pub project: ProjectId,
    pub receives: Option<bool>,
    pub halted: Option<String>,
    pub waiting: Vec<Waiting>,
    pub(crate) scheduled: Vec<Scheduled>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Scheduled {
    pub message: MessageId,
    pub schedule: ScheduleId,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub id: MessageId,
    pub chat: Option<NodeId>,
    pub says: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Home {
    Asked,
    In(ProjectId),
    Gone,
}

impl From<&ChatInbox> for Inbox {
    fn from(inbox: &ChatInbox) -> Self {
        let held = inbox.waiting.iter().any(|m| !m.goes_along);
        let by_chats = inbox.waiting.iter().filter(|m| m.by.writer == Writer::Chat);
        Inbox {
            project: inbox.project_id,
            receives: Some(inbox.receives),
            halted: inbox.paused.filter(|_| held).map(|pause| why(pause, inbox)),
            waiting: by_chats.map(Waiting::from).collect(),
            scheduled: inbox.waiting.iter().filter_map(scheduled).collect(),
        }
    }
}

impl AskingChat {
    fn of(inbox: &ChatInbox) -> Option<Self> {
        let message = inbox.waiting.iter().find(|m| !m.goes_along)?;
        Some(AskingChat {
            chat: inbox.node_id,
            project: inbox.project_id,
            about: inbox.asks_about.clone()?,
            says: Waiting::from(message).says,
            since: message.created_at,
        })
    }
}

impl From<&ChatMessage> for Waiting {
    fn from(m: &ChatMessage) -> Self {
        let line = m.text.lines().find(|l| !l.trim().is_empty());
        let file = || m.attachments.first().map(|a| a.name.as_str());
        Waiting {
            id: m.id,
            chat: m.by.chat,
            says: tip_line(line.or_else(file).unwrap_or_default().trim()),
        }
    }
}

fn scheduled(m: &ChatMessage) -> Option<Scheduled> {
    Some(Scheduled {
        message: m.id,
        schedule: m.schedule_id?,
        text: m.text.clone(),
        at: m.created_at,
    })
}

fn why(pause: Pause, inbox: &ChatInbox) -> String {
    match pause {
        Pause::Row if inbox.in_row == 1 => "1 message without you".into(),
        Pause::Row => format!("{} messages without you", inbox.in_row),
        Pause::Stopped => "you pressed Stop".into(),
        Pause::Failed => match inbox.error.as_deref().map(str::trim) {
            Some(error) if !error.is_empty() => {
                let error: Vec<&str> = error.split_whitespace().collect();
                format!("the last reply failed. {}", tip_line(&error.join(" ")))
            }
            _ => "the last reply failed".into(),
        },
        Pause::Restart => "Clerse was restarted".into(),
        Pause::Unknown => "Clerse does not know why".into(),
    }
}

impl Model {
    pub fn inbox(&self, head: NodeId) -> Option<&Inbox> {
        self.inboxes.of.get(&head)
    }

    pub(crate) fn asking_chats(&self) -> &[AskingChat] {
        &self.inboxes.asking
    }

    pub fn asks_about_folder(&self, chat: NodeId) -> bool {
        self.asking_chats().iter().any(|a| a.chat == chat)
    }

    pub(super) fn inbox_is(&mut self, inbox: &ChatInbox) {
        let asking = &mut self.inboxes.asking;
        asking.retain(|a| a.chat != inbox.node_id);
        asking.extend(AskingChat::of(inbox));
        asking.sort_by_key(|a| (a.since, a.chat));
        let was = self.inboxes.of.insert(inbox.node_id, inbox.into());
        let before = was.map_or_default(|i| i.scheduled);
        self.scheduled_waits_changed(inbox.node_id, &before);
    }

    pub(super) fn scheduled_waits(&self) -> impl Iterator<Item = (NodeId, &Scheduled)> {
        let all = self.inboxes.of.iter();
        all.flat_map(|(chat, inbox)| inbox.scheduled.iter().map(|w| (*chat, w)))
    }

    pub(super) fn inboxes_grow_old(&mut self) {
        self.inboxes.asked.clear();
        self.inboxes.senders.clear();
        for inbox in self.inboxes.of.values_mut() {
            inbox.receives = None;
        }
    }

    pub(super) fn inbox_not_read(&mut self, head: NodeId) {
        self.inboxes.asked.remove(&head);
        let senders = &mut self.inboxes.senders;
        senders.retain(|id, home| *id != head || *home != Home::Asked);
    }

    pub fn inbox_request(&mut self, head: NodeId) -> Option<Call> {
        let known = self.inbox(head).is_some_and(|i| i.receives.is_some());
        let asks = !known && self.listens() && self.inboxes.asked.insert(head);
        asks.then_some(Call::MessageInbox { node_id: head })
    }

    pub fn switch_receiving(&self, head: NodeId) -> Option<Call> {
        let receives = self.inbox(head)?.receives?;
        Some(Call::MessageReceive {
            node_id: head,
            on: !receives,
        })
    }

    pub(super) fn inbox_answered(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
    ) -> Option<Vec<Call>> {
        match (call, result) {
            (Call::MessageWaiting {}, Ok(value)) => {
                let Ok(all) = serde_json::from_value::<Vec<ChatInbox>>(value.clone()) else {
                    self.unread(call);
                    return Some(vec![]);
                };
                for inbox in self.inboxes.of.values_mut() {
                    (inbox.halted, inbox.waiting) = (None, vec![]);
                    inbox.scheduled.clear();
                }
                self.inboxes.asking.clear();
                all.iter().for_each(|inbox| self.inbox_is(inbox));
                Some(vec![])
            }
            (Call::MessageInbox { node_id }, Ok(value)) => {
                let Ok(inbox) = serde_json::from_value::<ChatInbox>(value.clone()) else {
                    self.unread(call);
                    return Some(vec![]);
                };
                let found = self.sender_is(*node_id, Home::In(inbox.project_id));
                self.inbox_is(&inbox);
                let list = Call::NodeList {
                    project_id: inbox.project_id,
                };
                let elsewhere = Some(inbox.project_id) != self.project;
                Some((found && elsewhere).then_some(list).into_iter().collect())
            }
            (Call::MessageInbox { node_id }, Err(e)) if e.code == ErrorCode::NotFound => {
                self.sender_is(*node_id, Home::Gone);
                Some(vec![])
            }
            (Call::MessageDelete { .. }, Err(e))
                if matches!(e.code, ErrorCode::BadRequest | ErrorCode::NotFound) =>
            {
                Some(vec![])
            }
            _ => None,
        }
    }

    fn sender_is(&mut self, chat: NodeId, home: Home) -> bool {
        let sender = self.inboxes.senders.get_mut(&chat);
        sender.map(|at| *at = home).is_some()
    }

    pub(super) fn sender_deleted(&mut self, chat: NodeId) {
        self.inboxes.senders.insert(chat, Home::Gone);
    }

    pub(super) fn senders_listed(&mut self, project: ProjectId) {
        let mut senders = std::mem::take(&mut self.inboxes.senders);
        for (chat, home) in &mut senders {
            if *home == Home::In(project) && self.written_from(*chat).is_none() {
                *home = Home::Gone;
            }
        }
        self.inboxes.senders = senders;
    }

    fn written_from(&self, chat: NodeId) -> Option<&Node> {
        let here = self.index_of(chat).map(|i| &self.nodes[i]);
        here.or_else(|| {
            let mut others = self.menu_nodes.values().flatten();
            others.find(|n| n.id == chat)
        })
    }

    pub fn sender(&self, chat: Option<NodeId>) -> Sender {
        let Some(id) = chat else {
            return Sender::Gone;
        };
        let Some(head) = self.written_from(id) else {
            return match self.inboxes.senders.get(&id) {
                Some(Home::Gone) => Sender::Gone,
                _ => Sender::Unknown,
            };
        };
        let map = KeptThreads::of(&self.threads, &self.nodes);
        let thread = map.list.iter().find(|t| t.head == id);
        let tip = thread.and_then(|t| self.nodes.get(*t.nodes.last()?));
        let account = tip.unwrap_or(head).account_id;
        let agent = agent_look(self.cli_of(account).0);
        let name = head.content.title.clone().unwrap_or_else(|| {
            thread.map_or_else(|| title_of(&head.content.text), |t| name_of_window(self, t))
        });
        let project = head.project_id;
        Sender::Chat {
            id,
            project,
            name,
            agent,
        }
    }

    pub fn senders_request(&mut self) -> Vec<Call> {
        if !self.listens() || self.nodes_of != self.project {
            return vec![];
        }
        let here = (self.inboxes.of.values()).filter(|i| Some(i.project) == self.project);
        let waiting = here.flat_map(|i| &i.waiting).filter_map(|m| m.chat);
        let wrote = self.nodes.iter().filter_map(|n| n.content.written_by);
        let wrote = wrote.filter(|by| by.writer == Writer::Chat);
        let unknown: HashSet<NodeId> = (waiting.chain(wrote.filter_map(|by| by.chat)))
            .filter(|chat| !self.inboxes.senders.contains_key(chat))
            .filter(|chat| self.index_of(*chat).is_none())
            .collect();
        let mut asks = vec![];
        for node_id in unknown {
            let known = self.written_from(node_id).map(|n| Home::In(n.project_id));
            if known.is_none() {
                asks.push(Call::MessageInbox { node_id });
            }
            (self.inboxes.senders).insert(node_id, known.unwrap_or(Home::Asked));
        }
        asks
    }
}
