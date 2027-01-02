use std::collections::HashMap;

use clerse_protocol::{
    Call, Can, DaemonVersion, ErrorCode, MachineId, NodeId, Once, PermissionRequest, Place,
    Request, Resumed, RpcError, encode,
};
use serde::Deserialize;
use serde_json::Value;

use super::Conn;
use crate::chat::live::Live;
use crate::state::unsent::What;
use crate::state::{same_request, sets_a_value};

#[derive(Debug)]
pub struct Open {
    pub id: u64,
    pub call: Call,
    line: Call,
    pub written: bool,
    since: Option<Place>,
    only_asks: bool,
    is_renewed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterALoss {
    Never,
    Again,
    IfStillAsked,
    OnlyAsks,
}

fn after_a_loss(call: &Call, holds_words: bool) -> AfterALoss {
    match call {
        Call::ProjectList {}
        | Call::CollectionList {}
        | Call::NodeList { .. }
        | Call::ChatNodes { .. }
        | Call::AsideList { .. }
        | Call::CanvasGet { .. }
        | Call::CanvasChats { .. }
        | Call::CanvasShow { .. }
        | Call::RepoList { .. }
        | Call::MessageInbox { .. }
        | Call::MessageWaiting {}
        | Call::MessageSent { .. }
        | Call::ScheduleList {}
        | Call::ViewList { .. }
        | Call::AttachmentGet { .. }
        | Call::ContextUsage { .. }
        | Call::ContextRefresh { .. }
        | Call::PlanGet { .. }
        | Call::EventsSubscribe { .. }
        | Call::EventsResume { .. }
        | Call::InboxList { .. }
        | Call::InboxListSaved { .. }
        | Call::AllowRuleList {}
        | Call::FolderGet { .. }
        | Call::FolderList {}
        | Call::SettingsGet { .. }
        | Call::AccountList {}
        | Call::AccountModels { .. }
        | Call::UsageLimits {}
        | Call::UsageRefresh { .. }
        | Call::UsageCost { .. }
        | Call::ChatCommands { .. }
        | Call::ChatGetMode { .. }
        | Call::ChatGetRemoteControl { .. }
        | Call::DaemonVersion { .. }
        | Call::DaemonStop { .. }
        | Call::AgentList { .. }
        | Call::AgentNodes { .. }
        | Call::AgentWaiting {}
        | Call::ShellList { .. }
        | Call::ShellRunning {}
        | Call::ShellOutput { .. }
        | Call::ToolOutput { .. }
        | Call::ProjectFiles { .. }
        | Call::CopyList { .. }
        | Call::CopyDiff { .. }
        | Call::SessionList { .. }
        | Call::SessionLine { .. }
        | Call::SessionElsewhere { .. }
        | Call::WipeList {}
        | Call::PictureRead { .. }
        | Call::DirList { .. }
        | Call::FileRead { .. }
        | Call::UploadBegin { .. }
        | Call::UploadPiece { .. }
        | Call::UploadDrop { .. }
        | Call::TerminalList { .. }
        | Call::TerminalRead { .. }
        | Call::TerminalWrite { .. }
        | Call::TerminalResize { .. } => AfterALoss::Never,
        Call::TurnSend { .. }
        | Call::TurnResend { .. }
        | Call::AsideAsk { .. }
        | Call::ReplyUpdate {
            display_text: Some(_),
            ..
        }
        | Call::ChatUpdate { .. }
        | Call::ChatCanvas { .. }
        | Call::BranchDock { .. }
        | Call::ProjectUpdateMany { .. }
        | Call::CollectionAdd { .. }
        | Call::CanvasSet { .. }
        | Call::ViewUpdate { item: Some(_), .. }
        | Call::FileSave { .. }
        | Call::MessagePost { .. }
        | Call::InboxSave { .. }
        | Call::InboxUpdate { .. }
        | Call::ScheduleAdd { .. }
        | Call::ScheduleChange { .. } => AfterALoss::Again,
        Call::BranchCreate { .. } | Call::ViewCreate { .. } if holds_words => AfterALoss::Again,
        Call::ProjectUpdate { rules_go: None, .. }
        | Call::SettingsSet { .. }
        | Call::AccountUpdate { .. }
            if sets_a_value(call) =>
        {
            AfterALoss::Again
        }
        Call::PermissionRespond { .. } => AfterALoss::IfStillAsked,
        Call::BranchCreate { .. }
        | Call::ViewCreate { .. }
        | Call::ViewUpdate { .. }
        | Call::ViewDelete { .. }
        | Call::ViewRestore { .. }
        | Call::ReplyUpdate { .. }
        | Call::CanvasPin { .. }
        | Call::RepoAdd { .. }
        | Call::RepoRemove { .. }
        | Call::CopyMerge { .. }
        | Call::MessageDelete { .. }
        | Call::MessageGoOn { .. }
        | Call::MessageReceive { .. }
        | Call::ScheduleDelete { .. }
        | Call::ScheduleSend { .. }
        | Call::ProjectAdd { .. }
        | Call::ProjectCreate { .. }
        | Call::ProjectUpdate { .. }
        | Call::CollectionMove { .. }
        | Call::CollectionDelete { .. }
        | Call::CollectionRestore { .. }
        | Call::AccountAdd { .. }
        | Call::AccountUpdate { .. }
        | Call::SettingsSet { .. }
        | Call::ChatSetMode { .. }
        | Call::ChatRemoteControl { .. }
        | Call::ChatClear { .. }
        | Call::ChatWipe { .. }
        | Call::ChatUnwipe { .. }
        | Call::ChatDescribe { .. }
        | Call::SessionOpen { .. }
        | Call::AllowRuleDelete { .. }
        | Call::AllowRuleRestore { .. }
        | Call::FolderAnswer { .. }
        | Call::TurnCancel { .. }
        | Call::TurnRestore { .. }
        | Call::NodeDelete { .. }
        | Call::NodeRestore { .. }
        | Call::AsideCancel { .. }
        | Call::AsideDelete { .. }
        | Call::AsideRestore { .. }
        | Call::AsideBranch { .. }
        | Call::InboxMove { .. }
        | Call::InboxDelete { .. }
        | Call::InboxRestore { .. }
        | Call::InboxSend { .. }
        | Call::ShellStop { .. }
        | Call::ShellTell { .. }
        | Call::TerminalOpen { .. }
        | Call::TerminalStart { .. }
        | Call::TerminalRename { .. }
        | Call::TerminalClose { .. } => AfterALoss::OnlyAsks,
    }
}

pub(super) fn place_of(version: &DaemonVersion) -> Option<Place> {
    let once = version.can.contains(&Can::Once);
    version.at.clone().filter(|_| once)
}

impl Open {
    pub(super) fn line(&self) -> String {
        let drop = self.only_asks;
        encode(&Request {
            id: self.id,
            call: self.line.clone(),
            once: (self.since.clone()).map(|since| Once { since, drop }),
        })
    }
}

impl Conn {
    pub(super) fn open(&mut self, call: Call, line: Call) -> Open {
        loop {
            self.next_id += 1;
            if !self.pending.contains_key(&self.next_id) {
                break;
            }
        }
        let counts = after_a_loss(&call, false) != AfterALoss::Never;
        Open {
            id: self.next_id,
            call,
            line,
            written: false,
            since: self.place.clone().filter(|_| counts),
            only_asks: false,
            is_renewed: false,
        }
    }

    fn repeat(&mut self, open: Open) {
        let _comes_back_as_lost = self.write(&open);
        self.pending.insert(open.id, (self.sent, open));
    }

    pub(crate) fn heard(&mut self, n: Option<u64>) {
        if let (Some(place), Some(n)) = (&mut self.place, n) {
            place.n = place.n.max(n);
        }
    }

    fn answers(&self, request: &str) -> bool {
        let mut calls = self.unanswered().map(|(_, call)| call);
        calls.any(
            |c| matches!(c, Call::PermissionRespond { request_id, .. } if request_id == request),
        )
    }
}

#[derive(Debug, PartialEq)]
pub enum Settled {
    ByTheList,
    ByTheAnswer,
}

#[derive(Default)]
pub struct Unsettled {
    held: Vec<Open>,
    answers: Vec<(Open, PermissionRequest)>,
    stops: HashMap<u64, NodeId>,
    stops_lost: Vec<(Call, NodeId)>,
    machine: Option<MachineId>,
}

fn waiting_in(call: &Call, answer: &Value) -> Option<Vec<PermissionRequest>> {
    match call {
        Call::EventsSubscribe { .. } => Vec::deserialize(answer).ok(),
        Call::EventsResume {
            project_id: Some(_),
            ..
        } => Some(Resumed::deserialize(answer).ok()?.permissions),
        _ => None,
    }
}

impl Live {
    pub fn connected(&mut self, mut conn: Conn) {
        let held = std::mem::take(&mut self.unsettled.held);
        let knows_them = conn.place.is_some() && conn.told.machine == self.unsettled.machine;
        if knows_them {
            held.into_iter().for_each(|open| conn.repeat(open));
        } else if !held.is_empty() {
            held.iter().for_each(|open| self.is_lost(open));
            self.model.in_flight_ends(&[]);
        }
        if let (Some(was), Some(is)) = (&self.unsettled.machine, &conn.told.machine)
            && was != is
        {
            self.model.forgets_values_set();
        }
        if !knows_them {
            self.unsettled = Unsettled::default();
        }
        let told = conn.told.clone();
        self.conn = Some(conn);
        let calls = self.model.connects(told);
        self.send_all(calls);
    }

    fn is_lost(&mut self, open: &Open) {
        match open.written {
            true => self.model.on_lost(open.id, &open.call),
            false => self.model.on_never_written(open.id, &open.call),
        }
    }

    pub(crate) fn loses_the_connection(&mut self, why: &str) {
        let mut open = vec![];
        if let Some(mut conn) = self.conn.take() {
            self.unsettled.machine = conn.told.machine.take();
            open = conn.drain();
        }
        for open in open {
            let after = after_a_loss(&open.call, self.model.holds_words(&open.call));
            let is_ours = open.since.is_some() && !self.model.goes_out_anew(open.id, &open.call);
            match after {
                AfterALoss::Again if is_ours => self.unsettled.held.push(open),
                AfterALoss::OnlyAsks if is_ours => self.unsettled.held.push(Open {
                    only_asks: true,
                    ..open
                }),
                AfterALoss::IfStillAsked if is_ours => {
                    let asked = self.model.asked_in(&open.call).cloned();
                    self.is_lost(&open);
                    if let Some(asked) = asked {
                        let answers = &mut self.unsettled.answers;
                        answers.retain(|(_, older)| older.request_id != asked.request_id);
                        answers.push((open, asked));
                    }
                }
                _ => self.is_lost(&open),
            }
        }
        let held = self.unsettled.held.iter();
        let held: Vec<_> = held.map(|open| (open.id, &open.call)).collect();
        self.model.closes(why);
        self.model.in_flight_ends(&held);
    }

    pub(crate) fn is_answered_anew(&mut self, call: &Call) {
        if let Call::PermissionRespond { request_id, .. } = call {
            let answers = &mut self.unsettled.answers;
            answers.retain(|(_, asked)| asked.request_id != *request_id);
            let in_the_hub = &mut self.model.menu.answered_anew;
            in_the_hub.retain(|id| id != request_id);
        }
    }

    pub fn takes_back_answers(&mut self, typing_on: Option<&str>) {
        let menu = &self.model.menu;
        let is_typed = |id: &str| typing_on == Some(id) || menu.answers(id);
        let answers = &mut self.unsettled.answers;
        answers.retain(|(_, asked)| !is_typed(&asked.request_id));
    }

    pub(crate) fn was_sent(&mut self, id: u64, call: &Call) {
        if let Some(reply) = self.model.reply_to_stop(call) {
            self.unsettled.stops.insert(id, reply);
        }
    }

    pub(crate) fn is_answered(&mut self, open: Open, result: Result<Value, RpcError>) -> Vec<Call> {
        let stops = self.unsettled.stops.remove(&open.id);
        let refused = result.as_ref().err().filter(|_| open.since.is_some());
        match refused.map(|e| e.code) {
            Some(ErrorCode::UsedId) if !open.only_asks && !open.is_renewed => {
                self.sends_with_a_new_id(open, stops);
                vec![]
            }
            Some(ErrorCode::Dropped | ErrorCode::UsedId) if open.only_asks => match stops {
                Some(reply) => {
                    self.unsettled.stops_lost.push((open.call, reply));
                    vec![]
                }
                None => self.model.did_not_arrive(open.id, &open.call),
            },
            Some(ErrorCode::Unsure) => {
                let is_click = after_a_loss(&open.call, self.model.holds_words(&open.call))
                    != AfterALoss::Again;
                self.model.cannot_tell(open.id, &open.call, is_click)
            }
            _ => {
                let go = result.as_ref().ok();
                let go = go.map_or_else(Vec::new, |answer| self.still_asked(&open.call, answer));
                let next = self.model.on_answer(open.id, &open.call, result);
                for answer in go {
                    self.model.answer_goes_again(&answer.call);
                    if let Some(conn) = &mut self.conn {
                        conn.repeat(answer);
                    }
                }
                next
            }
        }
    }

    fn sends_with_a_new_id(&mut self, open: Open, stops: Option<NodeId>) {
        let Some(conn) = &mut self.conn else { return };
        let new = Open {
            is_renewed: true,
            ..conn.open(open.call, open.line)
        };
        self.model.undo.sent_as(open.id, new.id);
        self.unsettled
            .stops
            .extend(stops.map(|reply| (new.id, reply)));
        conn.repeat(new);
    }

    fn still_asked(&mut self, call: &Call, answer: &Value) -> Vec<Open> {
        if self.unsettled.answers.is_empty() {
            return vec![];
        }
        let Some(waiting) = waiting_in(call, answer) else {
            return vec![];
        };
        let answers = std::mem::take(&mut self.unsettled.answers).into_iter();
        let still = answers.filter(|(_, asked)| {
            let id = &asked.request_id;
            let newer = self.model.menu.answered_anew.contains(id)
                || (self.conn.as_ref()).is_some_and(|conn| conn.answers(id));
            !newer && waiting.iter().any(|now| same_request(now, asked))
        });
        let still: Vec<Open> = still.map(|(open, _)| open).collect();
        for open in &still {
            self.model.answer_is_not_lost(&open.call);
        }
        still
    }

    pub(crate) fn stops_again(&mut self) {
        for (call, reply) in std::mem::take(&mut self.unsettled.stops_lost) {
            if self.unsettled.stops.values().any(|again| *again == reply) {
                continue;
            }
            match self.model.reply_runs(reply) {
                Some(true) => _ = self.ask(vec![call]),
                Some(false) => self.model.click_did_not_arrive(&call),
                None => self.unsettled.stops_lost.push((call, reply)),
            }
        }
    }

    pub fn unanswered(&self) -> impl Iterator<Item = (u64, &Call)> {
        self.opened().map(|open| (open.id, &open.call))
    }

    fn opened(&self) -> impl Iterator<Item = &Open> {
        let sent = self.conn.iter().flat_map(|c| c.pending.values());
        sent.map(|(_, open)| open).chain(&self.unsettled.held)
    }

    pub fn sent_unanswered(&self) -> Vec<(NodeId, What)> {
        let mut all = self.model.sent_unanswered(self.unanswered());
        for (_, what) in &mut all {
            if let What::Sent { request, since, .. } = what {
                let open = self.opened().find(|open| open.id == *request);
                *since = open.and_then(|open| open.since.clone());
            }
        }
        all
    }

    pub fn sent_before(&mut self, sent: What) -> Settled {
        let What::Sent {
            call,
            request,
            since,
            stood,
            newest,
            card,
        } = sent
        else {
            return Settled::ByTheList;
        };
        let conn = self.conn.as_mut().filter(|conn| conn.place.is_some());
        if let (Some(since), Some(conn)) = (since, conn) {
            self.model.sent_by_an_older_app(&call, stood, newest, card);
            conn.repeat(Open {
                id: request,
                line: call.clone(),
                call,
                written: true,
                since: Some(since),
                only_asks: true,
                is_renewed: false,
            });
            return Settled::ByTheAnswer;
        }
        self.model.sent_before(call, request, stood, newest, card);
        Settled::ByTheList
    }
}

#[cfg(test)]
mod tests;
