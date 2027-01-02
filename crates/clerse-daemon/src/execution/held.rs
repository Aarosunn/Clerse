//! An agent of ours or a side question whose turn ends while agents of its CLI work in the background
//! has not answered yet: the CLI starts a turn when one has ended (ADR 0009), and the end of the last
//! of these turns is the answer (ADR 0031). Until then the end of the turn before is held back here.

use crate::drivers::AnySession;
use crate::drivers::event::{End, TurnEnd};
use crate::execution::pool::DEFAULT_IDLE_SECS;
use crate::execution::turn::per_turn_cost;
use clerse_protocol::EndReason;
use serde_json::Value;
use std::time::Duration;

pub(crate) const SILENT_FOR: Duration = Duration::from_secs(DEFAULT_IDLE_SECS);
const NO_REPORT: &str = "An agent it had left work to in the background ended without a report, so \
                         this is not its whole answer.";
const SILENT: &str = "It and the agents it had left work to in the background gave no sign for an \
                      hour, so it was ended and this is not its whole answer.";

#[derive(Default)]
pub(crate) struct Held {
    end: Option<TurnEnd>,
    in_turn: bool,
    cost: Option<f64>,
    usage: Value,
    denied: usize,
}

impl Held {
    pub(crate) fn turn_over(
        &mut self,
        mut turn: TurnEnd,
        session: &AnySession,
        base: &mut Option<f64>,
    ) -> Option<TurnEnd> {
        self.in_turn = false;
        if turn.end != End::Completed || !session.agents_open() {
            if turn.end == End::Completed && !session.untold().is_empty() {
                turn.end = failed(NO_REPORT);
            }
            return Some(self.whole(turn, *base));
        }
        self.add_cost(per_turn_cost(turn.cost_turn, turn.cost_session, *base));
        *base = turn.cost_session.or(*base);
        add_usage(&mut self.usage, &turn.usage);
        self.denied += turn.denied;
        self.end = Some(TurnEnd {
            cost_turn: None,
            usage: Value::Null,
            denied: 0,
            ..turn
        });
        None
    }

    pub(crate) fn next_turn(&mut self) {
        self.in_turn = true;
    }

    pub(crate) fn has_end(&self) -> bool {
        self.end.is_some()
    }

    pub(crate) fn waits(&self) -> bool {
        self.has_end() && !self.in_turn
    }

    pub(crate) fn left_alone(
        &mut self,
        session: &AnySession,
        stopped: bool,
        base: Option<f64>,
    ) -> Option<TurnEnd> {
        if !self.waits() || session.agents_open() {
            return None;
        }
        let how = match stopped {
            true => End::Interrupted,
            false => failed(NO_REPORT),
        };
        self.end_as(how, base)
    }

    pub(crate) fn silent(&mut self, base: Option<f64>) -> Option<TurnEnd> {
        self.end_as(failed(SILENT), base)
    }

    fn end_as(&mut self, how: End, base: Option<f64>) -> Option<TurnEnd> {
        let turn = self.end.take()?;
        Some(self.whole(TurnEnd { end: how, ..turn }, base))
    }

    pub(crate) fn add_cost(&mut self, cost: Option<f64>) {
        self.cost = match (self.cost, cost) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
    }

    pub(crate) fn take_cost(&mut self) -> Option<f64> {
        self.cost.take()
    }

    fn whole(&mut self, mut turn: TurnEnd, base: Option<f64>) -> TurnEnd {
        self.add_cost(per_turn_cost(turn.cost_turn, turn.cost_session, base));
        turn.cost_turn = self.take_cost();
        add_usage(&mut turn.usage, &std::mem::take(&mut self.usage));
        turn.denied += std::mem::take(&mut self.denied);
        turn
    }
}

fn failed(why: &'static str) -> End {
    eprintln!("clerse-daemon: warn: {why}");
    End::Failed {
        reason: EndReason::CliError,
        api_status: None,
        message: why.into(),
        log: None,
    }
}

fn add_usage(to: &mut Value, more: &Value) {
    for key in [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
        "output_tokens",
    ] {
        if let Some(n) = more[key].as_u64() {
            to[key] = (to[key].as_u64().unwrap_or(0) + n).into();
        }
    }
}
