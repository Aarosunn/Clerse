use std::collections::{HashMap, HashSet};

use clerse_protocol::{
    AccountId, Call, ChatMessage, ErrorCode, NodeId, RpcError, Schedule, ScheduleId, When,
};
use serde_json::Value;

use super::Model;
use super::inbox::Scheduled;
use crate::app::later::{Moment, Reset};

pub(crate) const NO_ANSWER: &str = "Not set: the daemon did not answer";
const MAY_BE_OUT: &str = "It may have gone out while the connection was lost: look in the chat";
const OUT_BEFORE: &str = "Not changed: the message went out before";
const COMES_SOON_MS: i64 = 10_000;
const AT_ONCE_MS: i64 = 2_000;
const AFTER_RESET_MS: i64 = 5_000;

#[derive(Debug, Default)]
pub(crate) struct Schedules {
    pub(crate) list: Vec<Schedule>,
    left: HashMap<ScheduleId, Schedule>,
    asked: Option<Asked>,
    told: Vec<Told>,
    removed: Vec<Removed>,
    sending: HashSet<ScheduleId>,
    late: HashSet<ScheduleId>,
    replaced: Vec<Replaced>,
    sent: HashMap<NodeId, i64>,
    sent_asked: HashSet<NodeId>,
}

#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    chat: NodeId,
    text: String,
    when: When,
    known: HashSet<ScheduleId>,
}

impl Wanted {
    fn is_of(&self, call: &Call) -> bool {
        matches!(call, Call::ScheduleAdd { node_id, text, when }
            if (*node_id, text, *when) == (self.chat, &self.text, self.when))
    }

    fn is(&self, s: &Schedule) -> bool {
        (s.node_id, &s.text, s.when) == (self.chat, &self.text, self.when)
            && !self.known.contains(&s.id)
    }

    fn call(&self) -> Call {
        Call::ScheduleAdd {
            node_id: self.chat,
            text: self.text.clone(),
            when: self.when,
        }
    }
}

#[derive(Debug)]
struct Asked {
    wanted: Wanted,
    instead_of: Option<ScheduleId>,
    lost: bool,
}

#[derive(Debug)]
struct Replaced {
    old: ScheduleId,
    new: Schedule,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Told {
    Set { new: Schedule, edited: bool },
    Not { chat: NodeId, why: String },
}

#[derive(Debug)]
struct Removed {
    row: Row,
    held: bool,
    undo: Option<Wanted>,
    over: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stand {
    Set,
    Missed,
    Waits,
    Removed,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub of: Schedule,
    pub stand: Stand,
    pub in_box: bool,
}

impl Model {
    pub(crate) fn moment(&self) -> Moment {
        Moment {
            ms: (self.clock)(),
            tz: self.tz.0.clone(),
            habits: self.habits,
        }
    }

    pub(crate) fn limit_reset(&self, account: AccountId) -> Option<Reset> {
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

    pub(crate) fn schedule_rows(&self, chat: NodeId) -> Vec<Row> {
        let of = &self.schedules;
        let removed = |id| of.removed.iter().any(|r| r.row.of.id == id);
        let replaced = |id| of.replaced.iter().any(|r| r.old == id);
        let listed = of
            .list
            .iter()
            .filter(|s| s.node_id == chat && !replaced(s.id));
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
            Some(_) => r.row.clone(),
            None => Row {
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

    pub(crate) fn is_setting_time(&self) -> bool {
        self.schedules.asked.is_some()
    }

    pub(crate) fn take_told(&mut self) -> Vec<Told> {
        std::mem::take(&mut self.schedules.told)
    }

    fn tell(&mut self, chat: NodeId, why: impl Into<String>) {
        let why = why.into();
        self.schedules.told.push(Told::Not { chat, why });
    }

    pub(crate) fn set_time(
        &mut self,
        chat: NodeId,
        text: String,
        when: When,
        instead_of: Option<ScheduleId>,
    ) -> Vec<Call> {
        if self.is_setting_time() {
            return vec![];
        }
        if !self.connected {
            self.tell(chat, NO_ANSWER);
            return vec![];
        }
        if instead_of.is_some_and(|old| self.schedule(old).is_none()) {
            self.tell(chat, OUT_BEFORE);
            return vec![];
        }
        let wanted = Wanted {
            chat,
            text,
            when,
            known: self.known_schedules(),
        };
        let call = wanted.call();
        self.schedules.asked = Some(Asked {
            wanted,
            instead_of,
            lost: false,
        });
        vec![call]
    }

    fn time_is_set(&mut self, new: Schedule) -> Vec<Call> {
        let Some(asked) = self.schedules.asked.take() else {
            return vec![];
        };
        let edited = asked.instead_of.is_some();
        let Some(old) = asked.instead_of else {
            self.schedules.told.push(Told::Set { new, edited });
            return vec![];
        };
        if self.schedule(old).is_none() {
            self.tell(new.node_id, OUT_BEFORE);
            return vec![Call::ScheduleDelete {
                schedule_id: new.id,
            }];
        }
        let replaced = Replaced {
            old,
            new: new.clone(),
        };
        self.schedules.replaced.push(replaced);
        self.schedules.told.push(Told::Set { new, edited });
        vec![Call::ScheduleDelete { schedule_id: old }]
    }

    pub(crate) fn remove_schedule(&mut self, chat: NodeId, id: ScheduleId) -> Vec<Call> {
        let rows = self.schedule_rows(chat);
        let Some(row) = rows.into_iter().find(|r| r.of.id == id) else {
            return vec![];
        };
        let waiting = self.waiting_of(id).map(|w| w.message);
        let now = (self.clock)();
        let soon = row.of.next_at.is_some_and(|at| at <= now + COMES_SOON_MS);
        let held = row.stand == Stand::Missed && !soon;
        let calls = match row.stand {
            Stand::Removed => return vec![],
            Stand::Waits if waiting.is_none() => return vec![],
            _ if held => vec![],
            _ => {
                let listed = self
                    .schedule(id)
                    .map(|_| Call::ScheduleDelete { schedule_id: id });
                let message = waiting.map(|message_id| Call::MessageDelete { message_id });
                message.into_iter().chain(listed).collect()
            }
        };
        self.schedules.removed.push(Removed {
            row,
            held,
            undo: None,
            over: false,
        });
        calls
    }

    pub(crate) fn undo_removal(&mut self, id: ScheduleId) -> Vec<Call> {
        let (now, known) = ((self.clock)(), self.known_schedules());
        let removed = &mut self.schedules.removed;
        let Some(i) = removed.iter().position(|r| r.row.of.id == id && !r.over) else {
            return vec![];
        };
        if removed[i].held {
            removed.remove(i);
            return vec![];
        }
        let was = &mut removed[i];
        if was.undo.is_some() {
            return vec![];
        }
        let when = match was.row.of.when {
            When::Once { at } if at <= now + AT_ONCE_MS => When::Once {
                at: now + AT_ONCE_MS,
            },
            when => when,
        };
        let wanted = Wanted {
            chat: was.row.of.node_id,
            text: was.row.of.text.clone(),
            when,
            known,
        };
        let call = wanted.call();
        was.undo = Some(wanted);
        vec![call]
    }

    pub(crate) fn removal_over(&mut self, id: ScheduleId) -> Vec<Call> {
        let listed = self.schedule(id).is_some();
        let removed = &mut self.schedules.removed;
        let Some(i) = (removed.iter()).position(|r| r.row.of.id == id && r.undo.is_none()) else {
            return vec![];
        };
        if !listed {
            removed.remove(i);
            return vec![];
        }
        removed[i].over = true;
        let held = std::mem::take(&mut removed[i].held);
        let delete = held.then_some(Call::ScheduleDelete { schedule_id: id });
        delete.into_iter().collect()
    }

    pub(crate) fn send_schedule(&mut self, chat: NodeId, id: ScheduleId) -> Vec<Call> {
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
        vec![Call::ScheduleSend { schedule_id: id }]
    }

    pub(super) fn schedules_are(&mut self, list: Vec<Schedule>) {
        let stays: HashSet<ScheduleId> = list.iter().map(|s| s.id).collect();
        let waits: HashSet<ScheduleId> = self.scheduled_waits().map(|(_, w)| w.schedule).collect();
        let of = &mut self.schedules;
        of.left
            .retain(|id, _| waits.contains(id) || of.sending.contains(id));
        let old = std::mem::replace(&mut of.list, list);
        let went = old.into_iter().filter(|s| !stays.contains(&s.id));
        of.left.extend(went.map(|s| (s.id, s)));
        of.replaced.retain(|r| stays.contains(&r.old));
        let (list, late) = (&of.list, &mut of.late);
        of.removed.retain(|r| {
            let back = (r.undo.as_ref()).and_then(|undo| list.iter().find(|s| undo.is(s)));
            if let Some(back) = back.filter(|_| r.row.in_box) {
                late.insert(back.id);
            }
            back.is_none() && (!r.over || stays.contains(&r.row.of.id))
        });
    }

    fn all_schedules(&mut self, list: Vec<Schedule>) -> Vec<Call> {
        self.schedules_are(list);
        let of = &mut self.schedules;
        let listed: HashSet<ScheduleId> = of.list.iter().map(|s| s.id).collect();
        of.removed.retain_mut(|r| {
            r.undo = None;
            r.held || !listed.contains(&r.row.of.id)
        });
        let again = of.replaced.iter().map(|r| r.old);
        let mut calls: Vec<Call> = again
            .map(|schedule_id| Call::ScheduleDelete { schedule_id })
            .collect();
        let Some(asked) = of.asked.take_if(|a| a.lost) else {
            return calls;
        };
        match of.list.iter().find(|s| asked.wanted.is(s)).cloned() {
            Some(new) => {
                of.asked = Some(asked);
                calls.extend(self.time_is_set(new));
            }
            None => {
                let why = match asked.wanted.when {
                    When::Once { at } if at <= (self.clock)() => MAY_BE_OUT,
                    When::Limit { account_id } if self.limit_reset(account_id).is_none() => {
                        MAY_BE_OUT
                    }
                    _ => NO_ANSWER,
                };
                self.tell(asked.wanted.chat, why);
            }
        }
        calls
    }

    pub(super) fn schedules_grow_old(&mut self) {
        let of = &mut self.schedules;
        of.sending.clear();
        of.sent_asked.clear();
        if let Some(asked) = &mut of.asked {
            asked.lost = true;
        }
    }

    pub(super) fn schedule_call_lost(&mut self, call: &Call, arrived: bool) -> bool {
        if let Call::ScheduleDelete { schedule_id } = call {
            return self
                .schedules
                .replaced
                .iter()
                .any(|r| r.old == *schedule_id);
        }
        let of = &mut self.schedules;
        if !arrived {
            for r in &mut of.removed {
                r.undo.take_if(|undo| undo.is_of(call));
            }
        }
        if (of.asked.as_ref()).is_none_or(|a| !a.wanted.is_of(call)) {
            return false;
        }
        if !arrived && let Some(asked) = of.asked.take() {
            self.tell(asked.wanted.chat, NO_ANSWER);
        }
        true
    }

    pub(super) fn has_schedule_like(&self, call: &Call) -> bool {
        let same = |s: &Schedule| {
            let add = Call::ScheduleAdd {
                node_id: s.node_id,
                text: s.text.clone(),
                when: s.when,
            };
            add == *call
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
    }

    pub(crate) fn sent_request(&mut self, head: NodeId) -> Option<Call> {
        let asks = self.listens() && self.schedules.sent_asked.insert(head);
        asks.then_some(Call::MessageSent { node_id: head })
    }

    pub(crate) fn went_out_at(&self, node: NodeId) -> Option<i64> {
        self.schedules.sent.get(&node).copied()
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
                let nodes = timed.filter_map(|m| Some((m.sent_as?, m.created_at)));
                self.schedules.sent.extend(nodes);
                Some(vec![])
            }
            (Call::MessageSent { .. }, Err(_)) => Some(vec![]),
            (Call::ScheduleAdd { .. }, _) => Some(self.add_answered(call, result)),
            (Call::ScheduleDelete { schedule_id }, Err(e)) => {
                Some(self.delete_refused(*schedule_id, e))
            }
            (Call::ScheduleDelete { .. }, Ok(_)) => Some(vec![]),
            (Call::ScheduleSend { schedule_id }, _) => {
                self.schedules.sending.remove(schedule_id);
                if let Err(e) = result {
                    self.schedules.late.remove(schedule_id);
                    self.notice(format!("Not sent: {}", e.message));
                }
                Some(vec![])
            }
            _ => None,
        }
    }

    fn add_answered(&mut self, call: &Call, result: &Result<Value, RpcError>) -> Vec<Call> {
        let of = &mut self.schedules;
        let mut undone = of.removed.iter_mut();
        let undone = undone.find(|r| r.undo.as_ref().is_some_and(|undo| undo.is_of(call)));
        if let Some(r) = undone {
            match result {
                Ok(_) => of.removed.retain(|r| {
                    let undo = r.undo.as_ref();
                    undo.is_none_or(|undo| !undo.is_of(call))
                }),
                Err(e) => {
                    r.undo = None;
                    let chat = r.row.of.node_id;
                    self.tell(chat, format!("Not set: {}", e.message));
                }
            }
            return vec![];
        }
        if (of.asked.as_ref()).is_none_or(|a| !a.wanted.is_of(call)) {
            return vec![];
        }
        match result {
            Ok(value) => match serde_json::from_value::<Schedule>(value.clone()) {
                Ok(new) => self.time_is_set(new),
                Err(_) => {
                    if let Some(asked) = &mut self.schedules.asked {
                        asked.lost = true;
                    }
                    vec![Call::ScheduleList {}]
                }
            },
            Err(e) => {
                let chat = of.asked.take().map(|a| a.wanted.chat);
                if let Some(chat) = chat {
                    self.tell(chat, format!("Not set: {}", e.message));
                }
                vec![]
            }
        }
    }

    fn delete_refused(&mut self, id: ScheduleId, e: &RpcError) -> Vec<Call> {
        let of = &mut self.schedules;
        let replaced = of.replaced.iter().position(|r| r.old == id);
        let gone = e.code == ErrorCode::NotFound;
        if let Some(i) = replaced {
            let new = of.replaced.remove(i).new;
            if gone {
                self.tell(new.node_id, OUT_BEFORE);
                return vec![Call::ScheduleDelete {
                    schedule_id: new.id,
                }];
            }
        } else {
            of.removed.retain(|r| r.row.of.id != id);
        }
        if !gone {
            self.notice(format!("Not removed: {}", e.message));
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
