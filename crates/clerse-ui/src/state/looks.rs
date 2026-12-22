//! The numbers on screen that go old by themselves, an account's usage and a chat's context: when
//! the daemon is told to ask for them again (ADR 0033). Pure: the time is given.

use clerse_protocol::{Call, NodeId};

/// How often a number that stays on screen is asked for.
const EVERY_MS: u64 = 5 * 60_000;

/// What is on screen, and when each was last asked for.
#[derive(Default)]
pub struct Looks {
    usage: Option<u64>,
    context: Option<(NodeId, u64)>,
}

impl Looks {
    /// The calls for what is on screen now: the accounts' `usage`, the `context` after a reply. What
    /// was not there the last time is asked for at once; what was, every five minutes, and only
    /// while the window is in `front`.
    pub fn due(
        &mut self,
        usage: bool,
        context: Option<NodeId>,
        front: bool,
        now_ms: u64,
    ) -> Vec<Call> {
        let stays = |at: &u64| !front || now_ms.saturating_sub(*at) < EVERY_MS;
        let mut calls = vec![];
        self.usage = usage.then(|| {
            self.usage.filter(stays).unwrap_or_else(|| {
                calls.push(Call::UsageRefresh { account_id: None });
                now_ms
            })
        });
        self.context = context.map(|node_id| {
            let asked = self.context.filter(|(of, at)| *of == node_id && stays(at));
            asked.unwrap_or_else(|| {
                calls.push(Call::ContextRefresh { node_id });
                (node_id, now_ms)
            })
        });
        calls
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USAGE: Call = Call::UsageRefresh { account_id: None };

    #[test]
    fn a_number_is_asked_for_when_it_appears_and_every_five_minutes_in_front() {
        let mut looks = Looks::default();
        let min = |m: u64| m * 60_000;
        assert_eq!(looks.due(false, None, true, 0), []);
        assert_eq!(looks.due(true, None, true, min(1)), [USAGE]);
        assert_eq!(looks.due(true, None, true, min(6) - 1), []);
        assert_eq!(looks.due(true, None, true, min(6)), [USAGE]);
        // Behind other windows nothing is asked for; back in front, at once.
        assert_eq!(looks.due(true, None, false, min(30)), []);
        assert_eq!(looks.due(true, None, true, min(31)), [USAGE]);
        // Shut and opened again: the daemon knows whether its number is new enough.
        assert_eq!(looks.due(false, None, true, min(31)), []);
        assert_eq!(looks.due(true, None, true, min(31)), [USAGE]);
    }

    #[test]
    fn the_context_is_asked_for_again_with_each_reply() {
        let mut looks = Looks::default();
        let context = |node_id| Call::ContextRefresh { node_id };
        assert_eq!(looks.due(false, Some(3), true, 0), [context(3)]);
        assert_eq!(looks.due(false, Some(3), true, 1_000), []);
        assert_eq!(looks.due(false, Some(5), true, 2_000), [context(5)]);
        assert_eq!(looks.due(false, Some(5), true, 302_000), [context(5)]);
    }
}
