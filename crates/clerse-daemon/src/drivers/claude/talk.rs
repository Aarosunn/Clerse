use super::lines::{self, Line};
use super::parser::parse_line;
use super::remote::RemoteTalk;
use super::translate::{OpenAsk, Out, Translator};
use crate::drivers::event::{AskId, DriverEvent, End, TurnEnd};
use crate::drivers::remote::{Remote, Switch};
use crate::drivers::{Question, Stop};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

pub(super) const STOP_LIMIT: Duration = Duration::from_secs(3);
const DUE_LIMIT: Duration = Duration::from_secs(1);

pub(super) struct Talk {
    translator: Translator,
    pub remote: RemoteTalk,
    pub events: VecDeque<DriverEvent>,
    pub lines: Vec<Line>,
    waiting: Option<Line>,
    given_up: bool,
    stopped: Option<bool>,
    own_ends_by: Option<Instant>,
    last_end: Instant,
    interrupts: u64,
}

impl Talk {
    pub(super) fn new(ask_context: bool, remote: Remote, now: Instant) -> Self {
        Self {
            translator: Translator::new(ask_context),
            remote: RemoteTalk::new(remote),
            events: VecDeque::new(),
            lines: vec![],
            waiting: None,
            given_up: false,
            stopped: None,
            own_ends_by: None,
            last_end: now,
            interrupts: 0,
        }
    }

    pub(super) fn read(&mut self, line: &str, now: Instant) {
        let mut out = Out::default();
        for ev in parse_line(line) {
            self.remote.read(&ev, now, &mut out.lines);
            self.translator.push(ev, &mut out);
        }
        let ends = |e: &DriverEvent| {
            matches!(
                e,
                DriverEvent::TurnEnd(_) | DriverEvent::OwnTurn { .. } | DriverEvent::Background(_)
            )
        };
        if out.events.iter().any(ends) {
            self.last_end = now;
        }
        for e in &out.events {
            match e {
                DriverEvent::OwnTurn { .. } => self.stopped = self.stopped.map(|_| true),
                DriverEvent::TurnEnd(_) => self.stopped = None,
                _ => {}
            }
        }
        if self.stopped == Some(true) && self.translator.can_interrupt() {
            self.interrupt_line();
            self.stopped = Some(false);
        }
        self.events.append(&mut out.events);
        self.lines.append(&mut out.lines);
        if out.interrupt {
            self.interrupt_line();
            self.own_ends_by = Some(now + STOP_LIMIT);
        } else if !self.translator.own_turn() {
            self.own_ends_by = None;
        }
        if self.given_up && !self.translator.own_turn() {
            self.given_up = false;
            self.translator.hold(false);
            self.events.push_back(unsent(End::Interrupted));
        }
        self.send_waiting(now);
    }

    pub(super) fn send(&mut self, message: Line, now: Instant) {
        let mut own = self.translator.told_own_turn();
        for e in &mut self.events {
            if let DriverEvent::TurnEnd(t) = e {
                *e = DriverEvent::OwnTurn { cost: t.cost_turn };
                own = true;
            }
        }
        self.events.retain(|e| {
            let of_none = matches!(
                e,
                DriverEvent::Limits(_)
                    | DriverEvent::Commands(_)
                    | DriverEvent::Background(_)
                    | DriverEvent::OwnTurn { .. }
                    | DriverEvent::YesNotSaid { .. }
                    | DriverEvent::Ask(_)
                    | DriverEvent::AskGone(_)
                    | DriverEvent::Agent(_)
                    | DriverEvent::Warning(_)
                    | DriverEvent::Notice(_)
            );
            let of_the_own_turn = matches!(e, DriverEvent::Context(_) | DriverEvent::Opened { .. });
            of_none || own && !of_the_own_turn
        });
        self.translator.hold(true);
        self.waiting = Some(message);
        self.send_waiting(now);
    }

    fn send_waiting(&mut self, now: Instant) {
        let due = self.translator.own_turn_due() && now < self.last_end + DUE_LIMIT;
        if self.translator.own_turn() || due {
            return;
        }
        if let Some(message) = self.waiting.take() {
            self.translator.forget_due();
            self.translator.begin();
            self.stopped = None;
            self.lines.push(message);
        }
    }

    pub(super) fn wake_at(&self) -> Option<Instant> {
        let waits = self.waiting.is_some() && !self.translator.own_turn()
            || self.translator.waits_for_own_turn();
        let turn = (self.own_ends_by).or_else(|| waits.then(|| self.last_end + DUE_LIMIT));
        turn.into_iter().chain(self.remote.wake_at()).min()
    }

    pub(super) fn wake(&mut self, now: Instant) -> bool {
        self.remote.wake(now, &mut self.lines);
        if self.own_ends_by.is_some_and(|by| by <= now) {
            self.own_ends_by = None;
            return false;
        }
        self.send_waiting(now);
        if self.translator.waits_for_own_turn() && now >= self.last_end + DUE_LIMIT {
            self.translator.own_turn_is_late();
            self.events.push_back(DriverEvent::OwnTurn { cost: None });
        }
        true
    }

    pub(super) fn never_sent(&mut self) -> Option<DriverEvent> {
        self.waiting.take().map(|_| unsent(End::SessionGone))
    }

    pub(super) fn agents_open(&self) -> bool {
        self.translator.agents_open() || self.translator.report_comes()
    }

    pub(super) fn report_due(&self) -> bool {
        let woken = |e: &DriverEvent| matches!(e, DriverEvent::Woken(_));
        self.translator.report_comes() || self.events.iter().any(woken)
    }

    pub(super) fn owes_turn(&self) -> bool {
        self.translator.own_turn() || self.translator.own_turn_due()
    }

    pub(super) fn untold(&self) -> Vec<String> {
        self.translator.untold()
    }

    pub(super) fn interrupt(&mut self, now: Instant) -> Stop {
        if self.waiting.take().is_some() {
            if self.translator.told_own_turn() || self.translator.own_turn_begun() {
                self.interrupt_line();
                self.translator.stopped(true);
                self.given_up = true;
            } else {
                self.translator.stopped(false);
                self.translator.hold(false);
                self.events.push_back(unsent(End::Interrupted));
            }
        } else if self.translator.can_interrupt() {
            self.interrupt_line();
            self.translator.stopped(true);
            self.stopped = Some(false);
        } else if self.translator.idle() && self.agents_open() {
            self.interrupt_line();
            self.translator.stopped(true);
            if self.translator.own_turn() {
                self.own_ends_by = Some(now + STOP_LIMIT);
            }
        } else {
            return Stop::MustKill;
        }
        Stop::Asked(STOP_LIMIT)
    }

    pub(super) fn switch_remote(&mut self, to: Switch, now: Instant) {
        self.remote.switch(to, now, &mut self.lines);
    }

    pub(super) fn ask(&mut self, question: Question) {
        let line = self.translator.ask(question);
        self.lines.push(line);
    }

    fn interrupt_line(&mut self) {
        self.interrupts += 1;
        self.lines.push(lines::interrupt_line(self.interrupts));
    }

    pub(super) fn close_ask(&mut self, ask: AskId, yes: bool) -> Option<OpenAsk> {
        self.translator.close_ask(ask, yes)
    }
}

fn unsent(end: End) -> DriverEvent {
    DriverEvent::TurnEnd(TurnEnd {
        end,
        text: String::new(),
        session_id: None,
        usage: serde_json::Value::Null,
        denied: 0,
        cost_turn: None,
        cost_session: None,
        context_follows: false,
        unsent: true,
    })
}

#[cfg(test)]
mod tests;
