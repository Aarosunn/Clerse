//! The order of things between us and one `claude`: what may be written when. Pure: the time is given,
//! the lines to write are left in [`Talk::lines`].
//!
//! A turn the CLI starts by itself for a shell is interrupted at once and ends within 0.1 s (recorded
//! 2026-12-22, CLI 2.1.355); all that runs in the background goes on. A message that comes while such a
//! turn runs, or is due, waits for its end.
//!
//! One with an agent's report, and any while an agent works in the background, is not interrupted but
//! told ([`DriverEvent::Woken`]); a message waits for its end just the same, and a Stop then ends it, and
//! the reports that were still to come.

use super::lines::{self, Line};
use super::parser::parse_line;
use super::translate::{OpenAsk, Out, Translator};
use crate::drivers::event::{AskId, DriverEvent, End, TurnEnd};
use crate::drivers::{Question, Stop};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

/// How long an interrupted turn may take to end: recorded 0.01 to 0.1 s, on a machine at rest.
pub(super) const STOP_LIMIT: Duration = Duration::from_secs(3);
/// How long after the end of a task, or of a turn, the CLI may take to start its own turn: recorded
/// 0.02 to 0.1 s.
const DUE_LIMIT: Duration = Duration::from_secs(1);

pub(super) struct Talk {
    translator: Translator,
    /// What was said and nobody has taken yet.
    pub events: VecDeque<DriverEvent>,
    /// To write now, in this order.
    pub lines: Vec<Line>,
    /// A message that waits for the end of a turn of the CLI's own.
    waiting: Option<Line>,
    /// A message was given up while the CLI's own turn ran: its end is told after that one's.
    given_up: bool,
    /// A Stop was written in a turn; `true`: a turn of the CLI's own took it, so it is due again.
    stopped: Option<bool>,
    /// When the CLI's own turn, interrupted, must have ended.
    own_ends_by: Option<Instant>,
    /// Something in the background, or a turn, last ended then.
    last_end: Instant,
    interrupts: u64,
}

impl Talk {
    pub(super) fn new(ask_context: bool, now: Instant) -> Self {
        Self {
            translator: Translator::new(ask_context),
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

    /// The CLI printed `line`.
    pub(super) fn read(&mut self, line: &str, now: Instant) {
        let mut out = Out::default();
        for ev in parse_line(line) {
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

    /// Starts a turn with `message`, now or as soon as the CLI is free for it.
    pub(super) fn send(&mut self, message: Line, now: Instant) {
        // A turn of the CLI's own that nobody has read to its end is told as the start of this one.
        let mut own = self.translator.told_own_turn();
        for e in &mut self.events {
            if let DriverEvent::TurnEnd(t) = e {
                *e = DriverEvent::OwnTurn { cost: t.cost_turn };
                own = true;
            }
        }
        // Otherwise not a late answer about the turn before. What is of the background still has to be
        // said: a request nobody hears of is never answered.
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
            of_none || own && !matches!(e, DriverEvent::Context(_))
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

    /// When [`Self::wake`] has something to do.
    pub(super) fn wake_at(&self) -> Option<Instant> {
        let waits = self.waiting.is_some() && !self.translator.own_turn()
            || self.translator.waits_for_report();
        (self.own_ends_by).or_else(|| waits.then(|| self.last_end + DUE_LIMIT))
    }

    /// It is [`Self::wake_at`]. False: the CLI does not end its own turn, and has to be killed; a
    /// message that waited was never sent.
    pub(super) fn wake(&mut self, now: Instant) -> bool {
        if self.own_ends_by.is_some_and(|by| by <= now) {
            self.own_ends_by = None;
            return false;
        }
        self.send_waiting(now);
        if self.translator.waits_for_report() && now >= self.last_end + DUE_LIMIT {
            self.translator.report_is_late();
            self.events.push_back(DriverEvent::OwnTurn { cost: None });
        }
        true
    }

    /// The process is over: the end of the turn whose message still waited.
    pub(super) fn never_sent(&mut self) -> Option<DriverEvent> {
        self.waiting.take().map(|_| unsent(End::SessionGone))
    }

    /// An agent works in the background, or its report is still to come.
    pub(super) fn agents_open(&self) -> bool {
        self.translator.agents_open() || self.translator.report_comes()
    }

    /// The turn with an agent's report is to come, or has come and nobody has heard of it.
    pub(super) fn report_due(&self) -> bool {
        let woken = |e: &DriverEvent| matches!(e, DriverEvent::Woken(_));
        self.translator.report_comes() || self.events.iter().any(woken)
    }

    /// See [`Translator::untold`].
    pub(super) fn untold(&self) -> Vec<String> {
        self.translator.untold()
    }

    /// Between turns it ends the agents that work, and the CLI says that at once, without a turn (recorded
    /// 2026-12-22, CLI 2.1.356).
    pub(super) fn interrupt(&mut self, now: Instant) -> Stop {
        if self.waiting.take().is_some() {
            // The CLI never heard of it.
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
                self.own_ends_by = Some(now + STOP_LIMIT); // one had just begun
            }
        } else {
            return Stop::MustKill;
        }
        Stop::Asked(STOP_LIMIT)
    }

    /// The CLI answers beside whatever else it does, so this waits for nothing.
    pub(super) fn ask(&mut self, question: Question) {
        let line = self.translator.ask(question);
        self.lines.push(line);
    }

    fn interrupt_line(&mut self) {
        self.interrupts += 1;
        self.lines.push(lines::interrupt_line(self.interrupts));
    }

    /// See [`Translator::close_ask`].
    pub(super) fn close_ask(&mut self, ask: AskId, yes: bool) -> Option<OpenAsk> {
        self.translator.close_ask(ask, yes)
    }
}

/// The end of a turn whose message was not sent.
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
