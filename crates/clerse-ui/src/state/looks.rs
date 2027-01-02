//! When the daemon is told to ask again for what goes old by itself: an account's usage, a chat's
//! context (ADR 0033), why a repo has no link and what agents may do.

use crate::hub::live::AgentSetting;
use clerse_protocol::{Call, NodeId, ProjectId};

const EVERY_MS: u64 = 5 * 60_000;
const SHOWN_EVERY_MS: u64 = 5_000;

#[derive(Default)]
pub struct Looks {
    usage: Option<u64>,
    context: Option<(NodeId, u64)>,
    links: Vec<(ProjectId, u64)>,
    agents: Option<u64>,
}

impl Looks {
    pub fn links(&mut self, shown: Vec<ProjectId>, now_ms: u64) -> Vec<Call> {
        self.links
            .retain(|(id, at)| shown.contains(id) && now_ms.saturating_sub(*at) < SHOWN_EVERY_MS);
        let is_due = |id: &ProjectId| self.links.iter().all(|(asked, _)| asked != id);
        let due: Vec<ProjectId> = shown.into_iter().filter(is_due).collect();
        self.links.extend(due.iter().map(|&id| (id, now_ms)));
        due.into_iter()
            .map(|project_id| Call::RepoList { project_id })
            .collect()
    }

    pub fn agents(&mut self, shown: bool, now_ms: u64) -> Vec<Call> {
        let stays = |at: &u64| now_ms.saturating_sub(*at) < SHOWN_EVERY_MS;
        let mut calls = vec![];
        self.agents = shown.then(|| {
            self.agents.filter(stays).unwrap_or_else(|| {
                calls.extend(AgentSetting::keys().map(|key| Call::SettingsGet {
                    scope: "global".into(),
                    key: key.into(),
                }));
                now_ms
            })
        });
        calls
    }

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
        assert_eq!(looks.due(true, None, false, min(30)), []);
        assert_eq!(looks.due(true, None, true, min(31)), [USAGE]);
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

    #[test]
    fn why_a_repo_has_no_link_is_asked_for_at_once_and_every_five_seconds() {
        let mut looks = Looks::default();
        let list = |project_id| Call::RepoList { project_id };
        assert_eq!(looks.links(vec![], 0), []);
        assert_eq!(looks.links(vec![1], 1_000), [list(1)]);
        assert_eq!(looks.links(vec![1, 2], 3_000), [list(2)]);
        assert_eq!(looks.links(vec![1, 2], 5_999), []);
        assert_eq!(looks.links(vec![1, 2], 6_000), [list(1)]);
        assert_eq!(looks.links(vec![1, 2], 8_000), [list(2)]);
        assert_eq!(looks.links(vec![], 8_500), []);
        assert_eq!(looks.links(vec![1, 2], 9_000), [list(1), list(2)]);
    }
}
