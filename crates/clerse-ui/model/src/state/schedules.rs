use std::collections::{HashMap, HashSet};

use clerse_protocol::{
    AccountId, Call, ChatMessage, ErrorCode, Node, NodeId, ProjectId, Role, RpcError, Schedule,
    ScheduleId, When,
};
use serde_json::Value;

use super::Model;
use super::canvas::SentBy;
use super::inbox::Scheduled;
use super::unsent::Made;
use crate::app::later::{Moment, Reset};
use crate::derive::NO_CHAT;

pub(crate) const NO_ANSWER: &str = "Not set: the daemon did not answer";
const FIRST_ON_ITS_WAY: &str = "Not set: the message before this one is still on its way";
const MAY_BE_OUT: &str = "It may have gone out while the connection was lost: look in the chat";
const OUT_BEFORE: &str = "Not changed: the message went out before";
const NOT_UNDONE: &str = "Not undone: the message went out before";
const COMES_SOON_MS: i64 = 10_000;
const AT_ONCE_MS: i64 = 2_000;
const AFTER_RESET_MS: i64 = 5_000;

#[derive(Debug, Default)]
pub(crate) struct Schedules {
    pub(crate) list: Vec<Schedule>,
    is_read: bool,
    left: HashMap<ScheduleId, Schedule>,
    asked: Option<Asked>,
    told: Vec<Told>,
    removed: Vec<Removed>,
    last_removal: RemovalId,
    sending: HashSet<ScheduleId>,
    late: HashSet<ScheduleId>,
    sent: HashSet<NodeId>,
    sent_asked: HashSet<NodeId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Of {
    First(ProjectId),
    Chat(NodeId),
    Old(NodeId, ScheduleId),
}

impl Of {
    fn chat(self) -> NodeId {
        match self {
            Of::First(_) => NO_CHAT,
            Of::Chat(chat) | Of::Old(chat, _) => chat,
        }
    }

    fn old(self) -> Option<ScheduleId> {
        match self {
            Of::First(_) | Of::Chat(_) => None,
            Of::Old(_, id) => Some(id),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    of: Of,
    text: String,
    when: When,
    known: HashSet<ScheduleId>,
}

impl Wanted {
    fn is(&self, s: &Schedule) -> bool {
        let same = match self.of {
            Of::First(_) => false,
            Of::Chat(chat) => s.node_id == chat && !self.known.contains(&s.id),
            Of::Old(_, id) => s.id == id,
        };
        same && (&s.text, s.when) == (&self.text, self.when)
    }

    fn call(&self) -> Option<Call> {
        let (text, when) = (self.text.clone(), self.when);
        Some(match self.of {
            Of::First(_) => return None,
            Of::Chat(node_id) => Call::ScheduleAdd {
                node_id,
                text,
                when,
            },
            Of::Old(_, schedule_id) => Call::ScheduleChange {
                schedule_id,
                text,
                when,
            },
        })
    }

    fn is_of(&self, call: &Call) -> bool {
        match (self.of, call) {
            (Of::First(project), Call::BranchCreate { project_id, .. }) => project == *project_id,
            _ => self.call().as_ref() == Some(call),
        }
    }
}

#[derive(Debug)]
struct Asked {
    wanted: Wanted,
    lost: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    Set {
        new: Schedule,
        edited: bool,
    },
    Not {
        chat: NodeId,
        why: String,
        old: Option<ScheduleId>,
    },
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RemovalId(u64);

#[derive(Debug)]
struct Removed {
    id: RemovalId,
    row: Row,
    gone: Gone,
    undo: Undo,
    over: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Gone {
    Held,
    Asked(Box<Call>),
    Yes,
    Unsure,
}

#[derive(Debug, Clone, PartialEq)]
enum Undo {
    No,
    Waits,
    Asked(Wanted),
}

impl Removed {
    fn undone_by(&self, call: &Call) -> bool {
        matches!(&self.undo, Undo::Asked(wanted) if wanted.is_of(call))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stand {
    Set,
    Missed,
    Waits,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordsSet<'a> {
    Unknown,
    Are(&'a str),
    Gone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub of: Schedule,
    pub stand: Stand,
    pub in_box: bool,
}

impl Model {
    pub fn moment(&self) -> Moment {
        Moment {
            ms: (self.clock)(),
            tz: self.tz.0.clone(),
            habits: self.habits,
        }
    }

    pub fn limit_reset(&self, account: AccountId) -> Option<Reset> {
        let usage = self.usage.iter().find(|u| u.account_id == account)?;
        let full = usage.windows.iter().filter(|w| w.used >= 1.);
        let resets: Vec<Option<_>> = full.map(|w| Some((w.resets_at?, w.id.as_str()))).collect();
        let resets = resets.into_iter().collect::<Option<Vec<_>>>()?;
        let (at, window) = resets.into_iter().max()?;
        (at > (self.clock)()).then_some(Reset {
            account,
            at: at + AFTER_RESET_MS,
            of: match window {
                "five_hour" => "session ",
                "seven_day" => "weekly ",
                _ => "",
            },
        })
    }

    fn schedule(&self, id: ScheduleId) -> Option<&Schedule> {
        self.schedules.list.iter().find(|s| s.id == id)
    }

    fn known_schedules(&self) -> HashSet<ScheduleId> {
        self.schedules.list.iter().map(|s| s.id).collect()
    }

    fn waiting_of(&self, id: ScheduleId) -> Option<&Scheduled> {
        self.scheduled_waits()
            .find(|(_, w)| w.schedule == id)
            .map(|(_, w)| w)
    }

    pub fn schedule_rows(&self, chat: NodeId) -> Vec<Row> {
        let of = &self.schedules;
        let removed = |id| of.removed.iter().any(|r| r.row.of.id == id);
        let listed = of.list.iter().filter(|s| s.node_id == chat);
        let waits = self.scheduled_waits().filter(|(head, _)| *head == chat);
        let waits = waits.filter(|(_, w)| self.schedule(w.schedule).is_none());
        let waits = waits.map(|(_, w)| match of.left.get(&w.schedule) {
            Some(known) => known.clone(),
            None => w.as_schedule(chat),
        });
        let on_the_way = of.sending.iter().filter(|id| self.schedule(**id).is_none());
        let on_the_way = on_the_way
            .filter(|id| self.waiting_of(**id).is_none())
            .filter_map(|id| of.left.get(id).filter(|s| s.node_id == chat).cloned());
        let mut rows: Vec<Row> = (listed.cloned().chain(waits).chain(on_the_way))
            .filter(|s| !removed(s.id))
            .map(|s| self.schedule_row(s))
            .collect();
        let gone = of
            .removed
            .iter()
            .filter(|r| r.row.of.node_id == chat && !r.over);
        rows.extend(gone.map(|r| match r.undo {
            Undo::Waits | Undo::Asked(_) => r.row.clone(),
            Undo::No => Row {
                stand: Stand::Removed,
                ..r.row.clone()
            },
        }));
        rows.sort_by_key(|r| (r.of.next_at.or(r.of.missed_at), r.of.id));
        rows
    }

    fn schedule_row(&self, of: Schedule) -> Row {
        let waits = self.schedules.sending.contains(&of.id) || self.waiting_of(of.id).is_some();
        let stand = match (waits, of.missed_at) {
            (true, _) => Stand::Waits,
            (false, Some(_)) => Stand::Missed,
            (false, None) => Stand::Set,
        };
        let late = self.schedules.late.contains(&of.id);
        Row {
            in_box: stand == Stand::Missed || (waits && late),
            stand,
            of,
        }
    }

    pub fn is_setting_time(&self) -> bool {
        self.schedules.asked.is_some()
    }

    pub fn take_told(&mut self) -> Vec<Told> {
        std::mem::take(&mut self.schedules.told)
    }

    fn tell(&mut self, of: Of, why: impl Into<String>) {
        self.schedules.told.push(Told::Not {
            chat: of.chat(),
            why: why.into(),
            old: of.old(),
        });
    }

    pub fn words_set(&self, made: Made) -> WordsSet<'_> {
        let waits = self.waiting_of(made.id).map(|w| &*w.text);
        let listed = self.schedule(made.id).filter(|s| Made::from(*s) == made);
        match listed.map(|s| &*s.text).or(waits) {
            _ if !self.schedules.is_read => WordsSet::Unknown,
            Some(text) => WordsSet::Are(text),
            None => WordsSet::Gone,
        }
    }

    pub fn set_time(
        &mut self,
        chat: NodeId,
        text: String,
        when: When,
        instead_of: Option<ScheduleId>,
    ) -> Vec<Call> {
        if self.is_setting_time() {
            return vec![];
        }
        let of = match (instead_of, self.project) {
            (Some(old), _) => Of::Old(chat, old),
            (None, Some(project)) if chat == NO_CHAT => Of::First(project),
            (None, None) if chat == NO_CHAT => return vec![],
            (None, _) => Of::Chat(chat),
        };
        if !self.connected {
            self.tell(of, NO_ANSWER);
            return vec![];
        }
        if instead_of.is_some_and(|old| self.schedule(old).is_none()) {
            self.tell(of, OUT_BEFORE);
            return vec![];
        }
        if matches!(of, Of::First(_)) && self.first_message.is_some() {
            self.tell(of, FIRST_ON_ITS_WAY);
            return vec![];
        }
        let wanted = Wanted {
            of,
            text,
            when,
            known: self.known_schedules(),
        };
        let call = match of {
            Of::First(project_id) => Some(Call::BranchCreate {
                project_id,
                parent_id: None,
                message_id: None,
                options: self.turn_options.clone(),
                repos: self.picked_paths(),
            }),
            _ => wanted.call(),
        };
        self.schedules.asked = Some(Asked {
            wanted,
            lost: false,
        });
        call.into_iter().collect()
    }

    pub(super) fn sets_time_in_first(&self) -> bool {
        let asked = self.schedules.asked.as_ref();
        asked.is_some_and(|a| matches!(a.wanted.of, Of::First(_)))
    }

    pub(super) fn first_chat_is(&mut self, project: ProjectId, chat: NodeId) -> Option<Call> {
        let asked = self.schedules.asked.as_mut()?;
        if asked.wanted.of != Of::First(project) {
            return None;
        }
        asked.wanted.of = Of::Chat(chat);
        asked.wanted.call()
    }

    pub(super) fn first_chat_refused(&mut self, call: &Call, e: &RpcError) -> bool {
        let refused = (self.schedules.asked).take_if(|a| a.wanted.is_of(call));
        if let Some(asked) = &refused {
            self.tell(asked.wanted.of, format!("Not set: {}", e.message));
        }
        refused.is_some()
    }

    fn time_is_set(&mut self, new: Schedule) {
        if let Some(asked) = self.schedules.asked.take() {
            let edited = matches!(asked.wanted.of, Of::Old(..));
            self.schedules.told.push(Told::Set { new, edited });
        }
    }

    fn may_be_out(&self, when: When) -> bool {
        match when {
            When::Once { at } => at <= (self.clock)(),
            When::Limit { account_id } => self.limit_reset(account_id).is_none(),
            _ => false,
        }
    }

    pub fn remove_schedule(
        &mut self,
        chat: NodeId,
        id: ScheduleId,
    ) -> Option<(RemovalId, Vec<Call>)> {
        let rows = self.schedule_rows(chat);
        let row = rows.into_iter().find(|r| r.of.id == id)?;
        let waiting = self.waiting_of(id).map(|w| w.message);
        let now = (self.clock)();
        let soon = row.of.next_at.is_some_and(|at| at <= now + COMES_SOON_MS);
        let held = row.stand == Stand::Missed && !soon;
        let calls: Vec<Call> = match row.stand {
            Stand::Removed => return None,
            Stand::Waits if waiting.is_none() => return None,
            _ if held => vec![],
            _ => {
                let listed = self
                    .schedule(id)
                    .map(|_| Call::ScheduleDelete { schedule_id: id });
                let message = waiting.map(|message_id| Call::MessageDelete { message_id });
                message.into_iter().chain(listed).collect()
            }
        };
        self.schedules.last_removal.0 += 1;
        let removal = self.schedules.last_removal;
        self.schedules.removed.push(Removed {
            id: removal,
            row,
            gone: calls
                .last()
                .map_or(Gone::Held, |c| Gone::Asked(Box::new(c.clone()))),
            undo: Undo::No,
            over: false,
        });
        Some((removal, calls))
    }

    pub fn undo_removal(&mut self, id: ScheduleId) -> Vec<Call> {
        let removed = &mut self.schedules.removed;
        let Some(i) = removed.iter().position(|r| r.row.of.id == id && !r.over) else {
            return vec![];
        };
        if removed[i].undo != Undo::No {
            return vec![];
        }
        match removed[i].gone {
            Gone::Held => drop(removed.remove(i)),
            Gone::Asked(_) => removed[i].undo = Undo::Waits,
            Gone::Yes => return self.add_again(i).into_iter().collect(),
            Gone::Unsure => {
                let chat = removed.remove(i).row.of.node_id;
                self.tell(Of::Chat(chat), MAY_BE_OUT);
            }
        }
        vec![]
    }

    fn add_again(&mut self, i: usize) -> Option<Call> {
        let (now, known) = ((self.clock)(), self.known_schedules());
        let was = &mut self.schedules.removed[i];
        let when = match was.row.of.when {
            When::Once { at } if at <= now + AT_ONCE_MS => When::Once {
                at: now + AT_ONCE_MS,
            },
            when => when,
        };
        let wanted = Wanted {
            of: Of::Chat(was.row.of.node_id),
            text: was.row.of.text.clone(),
            when,
            known,
        };
        let call = wanted.call();
        was.undo = Undo::Asked(wanted);
        call
    }

    pub(super) fn removal_answered(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
    ) -> Vec<Call> {
        let asked = |r: &Removed| matches!(&r.gone, Gone::Asked(by) if **by == *call);
        let Some(i) = self.schedules.removed.iter().position(asked) else {
            return vec![];
        };
        let waits = self.schedules.removed[i].undo == Undo::Waits;
        match result {
            Ok(_) => {
                self.schedules.removed[i].gone = Gone::Yes;
                let again = waits.then(|| self.add_again(i)).flatten();
                return again.into_iter().collect();
            }
            Err(e) => {
                let chat = self.schedules.removed.remove(i).row.of.node_id;
                let went =
                    matches!(call, Call::MessageDelete { .. }) && e.code == ErrorCode::BadRequest;
                if waits && (went || e.code == ErrorCode::NotFound) {
                    self.tell(Of::Chat(chat), NOT_UNDONE);
                }
            }
        }
        vec![]
    }

    pub fn removal_over(&mut self, removal: RemovalId) -> Vec<Call> {
        let over = |r: &Removed| r.id == removal && r.undo == Undo::No;
        let Some(i) = self.schedules.removed.iter().position(over) else {
            return vec![];
        };
        let id = self.schedules.removed[i].row.of.id;
        let listed = self.schedule_listed(id);
        let removed = &mut self.schedules.removed;
        if !listed {
            removed.remove(i);
            return vec![];
        }
        removed[i].over = true;
        if removed[i].gone != Gone::Held {
            return vec![];
        }
        let delete = Call::ScheduleDelete { schedule_id: id };
        removed[i].gone = Gone::Asked(Box::new(delete.clone()));
        vec![delete]
    }

    pub fn send_schedule(&mut self, chat: NodeId, id: ScheduleId) -> Vec<Call> {
        let rows = self.schedule_rows(chat);
        let Some(row) = rows.iter().find(|r| r.of.id == id) else {
            return vec![];
        };
        match row.stand {
            Stand::Waits | Stand::Removed => return vec![],
            Stand::Missed => drop(self.schedules.late.insert(id)),
            Stand::Set => {}
        }
        self.schedules.sending.insert(id);
        self.goes_out(chat, true);
        self.canvas_sent_in(chat, SentBy::Schedule(id));
        vec![Call::ScheduleSend { schedule_id: id }]
    }

    pub(super) fn schedules_are(&mut self, list: Vec<Schedule>) {
        let stays: HashSet<ScheduleId> = list.iter().map(|s| s.id).collect();
        let waits: HashSet<ScheduleId> = self.scheduled_waits().map(|(_, w)| w.schedule).collect();
        let of = &mut self.schedules;
        of.is_read = true;
        of.left
            .retain(|id, _| waits.contains(id) || of.sending.contains(id));
        let old = std::mem::replace(&mut of.list, list);
        let went = old.into_iter().filter(|s| !stays.contains(&s.id));
        of.left.extend(went.map(|s| (s.id, s)));
        let (list, late) = (&of.list, &mut of.late);
        of.removed.retain(|r| {
            let back = match &r.undo {
                Undo::Asked(wanted) => list.iter().find(|s| wanted.is(s)),
                _ => None,
            };
            if let Some(back) = back.filter(|_| r.row.in_box) {
                late.insert(back.id);
            }
            back.is_none() && (!r.over || stays.contains(&r.row.of.id))
        });
    }

    pub(super) fn schedules_stand(&mut self) -> Vec<Call> {
        self.all_schedules(self.schedules.list.clone())
    }

    fn all_schedules(&mut self, list: Vec<Schedule>) -> Vec<Call> {
        self.schedules_are(list);
        let calls = self.removals_after_a_break();
        let Some(asked) = self.schedules.asked.take_if(|a| a.lost) else {
            return calls;
        };
        let list = &self.schedules.list;
        if let Some(new) = list.iter().find(|s| asked.wanted.is(s)).cloned() {
            self.schedules.asked = Some(asked);
            self.time_is_set(new);
            return calls;
        }
        let maybe = match asked.wanted.of {
            Of::First(_) => false,
            Of::Chat(_) => self.may_be_out(asked.wanted.when),
            Of::Old(_, id) => !self.schedule_listed(id),
        };
        let why = if maybe { MAY_BE_OUT } else { NO_ANSWER };
        self.tell(asked.wanted.of, why);
        calls
    }

    fn removals_after_a_break(&mut self) -> Vec<Call> {
        let mut calls = vec![];
        for mut r in std::mem::take(&mut self.schedules.removed) {
            let of = &r.row.of;
            if r.gone != Gone::Held && self.schedule_listed(of.id) {
                continue;
            }
            let (chat, when) = (of.node_id, of.when);
            if let Gone::Asked(_) = r.gone {
                r.gone = match self.may_be_out(when) {
                    true => Gone::Unsure,
                    false => Gone::Yes,
                };
            }
            let maybe = match &r.undo {
                Undo::No => false,
                Undo::Waits => r.gone == Gone::Unsure,
                Undo::Asked(wanted) => self.may_be_out(wanted.when),
            };
            if maybe {
                self.tell(Of::Chat(chat), MAY_BE_OUT);
                continue;
            }
            let again = std::mem::replace(&mut r.undo, Undo::No) == Undo::Waits;
            self.schedules.removed.push(r);
            if again {
                calls.extend(self.add_again(self.schedules.removed.len() - 1));
            }
        }
        calls
    }

    pub(super) fn schedules_grow_old(&mut self) {
        let of = &mut self.schedules;
        of.is_read = false;
        of.sending.clear();
        of.sent_asked.clear();
    }

    pub(super) fn schedules_in_flight_end(&mut self, still: &[(u64, &Call)]) {
        if let Some(asked) = &mut self.schedules.asked
            && !still.iter().any(|(_, call)| asked.wanted.is_of(call))
        {
            asked.lost = true;
        }
    }

    pub(super) fn schedule_call_lost(&mut self, call: &Call, arrived: bool) -> bool {
        let of = &mut self.schedules;
        if !arrived {
            for r in of.removed.iter_mut().filter(|r| r.undone_by(call)) {
                r.undo = Undo::No;
            }
            if let Call::ScheduleSend { schedule_id } = call {
                of.sending.remove(schedule_id);
                of.late.remove(schedule_id);
            }
        }
        if (of.asked.as_ref()).is_none_or(|a| !a.wanted.is_of(call)) {
            return false;
        }
        if !arrived && let Some(asked) = of.asked.take() {
            self.tell(asked.wanted.of, NO_ANSWER);
        }
        true
    }

    pub(super) fn has_schedule_like(&self, call: &Call) -> bool {
        let same = |s: &Schedule| match call {
            Call::ScheduleAdd {
                node_id,
                text,
                when,
            } => (s.node_id, &s.text, s.when) == (*node_id, text, *when),
            Call::ScheduleChange {
                schedule_id,
                text,
                when,
            } => (s.id, &s.text, s.when) == (*schedule_id, text, *when),
            _ => false,
        };
        self.schedules.list.iter().any(same)
    }

    pub(super) fn schedule_repeats(&self, id: ScheduleId) -> bool {
        let of = self.schedule(id);
        of.is_some_and(|s| !matches!(s.when, When::Once { .. } | When::Limit { .. }))
    }

    pub(super) fn schedule_listed(&self, id: ScheduleId) -> bool {
        self.schedule(id).is_some()
    }

    pub(super) fn scheduled_waits_changed(&mut self, chat: NodeId, before: &[Scheduled]) {
        let waits: HashSet<ScheduleId> = self.scheduled_waits().map(|(_, w)| w.schedule).collect();
        let of = &mut self.schedules;
        if before.iter().any(|w| !waits.contains(&w.schedule)) {
            of.sent_asked.remove(&chat);
        }
        let stays = |id: &ScheduleId| waits.contains(id) || of.sending.contains(id);
        of.late.retain(stays);
        let now = self.inbox(chat);
        let held: &[Scheduled] = match now {
            Some(inbox) if inbox.halted.is_some() || self.asks_about_folder(chat) => {
                &inbox.scheduled
            }
            _ => &[],
        };
        let gone = before.iter().filter(|w| !waits.contains(&w.schedule));
        let ended: Vec<_> = gone.chain(held).map(|w| w.schedule).collect();
        for id in ended {
            self.canvas_not_sent_in(SentBy::Schedule(id));
        }
    }

    pub fn sent_request(&mut self, head: NodeId) -> Option<Call> {
        let asks = self.listens() && self.schedules.sent_asked.insert(head);
        asks.then_some(Call::MessageSent { node_id: head })
    }

    pub fn went_out_at(&self, node: NodeId) -> Option<i64> {
        self.schedules.sent.get(&node)?;
        let reply = |n: &&Node| n.parent_id == Some(node) && n.role == Role::Assistant;
        let first = self.nodes.iter().filter(reply).map(|n| n.created_at).min();
        first.or_else(|| Some(self.message(node)?.created_at))
    }

    pub(super) fn schedule_answered(
        &mut self,
        call: &Call,
        result: &Result<Value, RpcError>,
    ) -> Option<Vec<Call>> {
        match (call, result) {
            (Call::ScheduleList {}, Ok(value)) => {
                let Ok(list) = serde_json::from_value(value.clone()) else {
                    self.unread(call);
                    return Some(vec![]);
                };
                Some(self.all_schedules(list))
            }
            (Call::MessageSent { .. }, Ok(value)) => {
                let Ok(all) = serde_json::from_value::<Vec<ChatMessage>>(value.clone()) else {
                    self.unread(call);
                    return Some(vec![]);
                };
                let timed = all.iter().filter(|m| m.schedule_id.is_some());
                let nodes = timed.filter_map(|m| m.sent_as);
                self.schedules.sent.extend(nodes);
                Some(vec![])
            }
            (Call::MessageSent { .. }, Err(_)) => Some(vec![]),
            (Call::ScheduleAdd { .. } | Call::ScheduleChange { .. }, _) => {
                Some(self.add_answered(call, result))
            }
            (Call::BranchCreate { .. }, Err(e))
                if !self.coming.waits_for(call) && self.first_chat_refused(call, e) =>
            {
                Some(vec![])
            }
            (Call::ScheduleDelete { .. }, Err(e)) => {
                if e.code != ErrorCode::NotFound {
                    self.notice(format!("Not removed: {}", e.message));
                }
                Some(vec![])
            }
            (Call::ScheduleDelete { .. }, Ok(_)) => Some(vec![]),
            (Call::ScheduleSend { schedule_id }, _) => {
                self.schedules.sending.remove(schedule_id);
                if let Err(e) = result {
                    self.schedules.late.remove(schedule_id);
                    self.canvas_not_sent_in(SentBy::Schedule(*schedule_id));
                    self.notice(format!("Not sent: {}", e.message));
                }
                Some(vec![])
            }
            _ => None,
        }
    }

    fn add_answered(&mut self, call: &Call, result: &Result<Value, RpcError>) -> Vec<Call> {
        let of = &mut self.schedules;
        if let Some(i) = of.removed.iter().position(|r| r.undone_by(call)) {
            if let Err(e) = result {
                of.removed[i].undo = Undo::No;
                let chat = of.removed[i].row.of.node_id;
                self.tell(Of::Chat(chat), format!("Not set: {}", e.message));
            } else {
                of.removed.remove(i);
            }
            return vec![];
        }
        let Some(asked) = of.asked.as_mut().filter(|a| a.wanted.is_of(call)) else {
            return vec![];
        };
        let wanted_of = asked.wanted.of;
        match result {
            Ok(value) => match serde_json::from_value::<Schedule>(value.clone()) {
                Ok(new) => self.time_is_set(new),
                Err(_) => {
                    asked.lost = true;
                    return vec![Call::ScheduleList {}];
                }
            },
            Err(e) => {
                of.asked = None;
                match wanted_of.old().is_some() && e.code == ErrorCode::NotFound {
                    true => self.tell(wanted_of, OUT_BEFORE),
                    false => self.tell(wanted_of, format!("Not set: {}", e.message)),
                }
            }
        }
        vec![]
    }
}

impl Scheduled {
    fn as_schedule(&self, chat: NodeId) -> Schedule {
        Schedule {
            id: self.schedule,
            node_id: chat,
            project_id: 0,
            text: self.text.clone(),
            when: When::Once { at: self.at },
            zone: None,
            next_at: Some(self.at),
            missed_at: None,
            created_at: self.at,
        }
    }
}
