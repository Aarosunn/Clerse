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

/// How long its CLI may say nothing at all: as long as an idle process is kept.
pub(crate) const SILENT_FOR: Duration = Duration::from_secs(DEFAULT_IDLE_SECS);
const NO_REPORT: &str = "An agent it had left work to in the background ended without a report, so \
                         this is not its whole answer.";
const SILENT: &str = "An agent it had left work to in the background gave no sign for an hour and was \
                      ended, so this is not its whole answer.";

/// Its cost, usage and denials are those of the turns that are over and not told yet.
#[derive(Default)]
pub(crate) struct Held {
    /// Of the last turn. `None`: one runs.
    end: Option<TurnEnd>,
    cost: Option<f64>,
    usage: Value,
    denied: usize,
}

impl Held {
    /// `None`: it is held back. `base`: what the session had cost before the turn.
    pub(crate) fn turn_over(
        &mut self,
        turn: TurnEnd,
        session: &AnySession,
        base: &mut Option<f64>,
    ) -> Option<TurnEnd> {
        if turn.end != End::Completed || !session.agents_open() {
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
        self.end = None;
    }

    pub(crate) fn waits(&self) -> bool {
        self.end.is_some()
    }

    /// The end to tell when no further turn comes. `None`: one can come, or runs.
    pub(crate) fn left_alone(
        &mut self,
        session: &AnySession,
        stopped: bool,
        base: Option<f64>,
    ) -> Option<TurnEnd> {
        if session.agents_open() {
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

    /// Once: for a run that ends without the end of a turn.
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

fn failed(why: &str) -> End {
    End::Failed {
        reason: EndReason::CliError,
        api_status: None,
        message: why.into(),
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
