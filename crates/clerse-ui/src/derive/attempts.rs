//! Retry / edit attempts of one message (ADR 0016; artifact `attNew`, `attGo`, `attDraw`).
//!
//! A retry or an edit-and-resend is a sibling user node with `content.resend_of` (ADR 0005).
//! The original and every resend of it, transitively, are the attempts of one message: the
//! window draws one of them (the newest unless the user flipped) with a `‹ n/N ›` pill under it.

use super::docked::{self, docks_on};
use super::*;
use clerse_theme::components::{Attempts, AttemptsHit};

/// The attempt the user flipped to, kept by the message's first attempt (`AttemptGroups::origin`).
/// UI state, never saved. It holds only while `newest` is still the newest attempt: a retry or
/// an edit after the flip shows the new attempt (ADR 0016).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptPick {
    pub shown: NodeId,
    /// The newest attempt when the pick was made.
    pub newest: NodeId,
}

/// The artifact's words when a flip is asked for while that window's turn runs.
pub const FLIP_REFUSED: &str = "switch attempts once this answer finishes";

/// Which nodes are attempts of the same message.
#[derive(Debug, Default)]
pub(crate) struct AttemptGroups {
    /// Every node that belongs to a message with two or more attempts: its first attempt.
    origin: HashMap<NodeId, NodeId>,
    /// Per first attempt: the attempts' indices into the node list, oldest (lowest id) first.
    members: HashMap<NodeId, Vec<usize>>,
}

impl AttemptGroups {
    /// Group `nodes` (`index`: id to position). A `resend_of` link is followed only to a sibling
    /// (same parent), and never past a fork head: a fork head is the first attempt of its own
    /// message, so retrying a branch's first message stays in that branch. It is followed only to
    /// an older node (a resend is always newer than what it re-asks), so the walk ends and a
    /// malformed cycle of links is one message led by its oldest node, whatever the map order.
    pub(crate) fn new(
        nodes: &[Node],
        index: &HashMap<NodeId, usize>,
        fork_heads: &BTreeSet<NodeId>,
    ) -> Self {
        let mut members: HashMap<NodeId, Vec<usize>> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            if n.content.resend_of.is_none() {
                continue;
            }
            let mut cur = n;
            while !fork_heads.contains(&cur.id) {
                match cur.content.resend_of.and_then(|r| index.get(&r)) {
                    Some(&j) if nodes[j].parent_id == cur.parent_id && nodes[j].id < cur.id => {
                        cur = &nodes[j]
                    }
                    _ => break,
                }
            }
            if cur.id != n.id {
                let m = members.entry(cur.id).or_default();
                if m.is_empty() {
                    m.push(index[&cur.id]);
                }
                m.push(i);
            }
        }
        let mut origin = HashMap::new();
        for (&o, m) in &mut members {
            m.sort_by_key(|&i| nodes[i].id);
            m.dedup();
            for &i in m.iter() {
                origin.insert(nodes[i].id, o);
            }
        }
        AttemptGroups { origin, members }
    }

    /// The first attempt of the message `id` is an attempt of (`id` itself when it has no others).
    pub(crate) fn origin(&self, id: NodeId) -> NodeId {
        self.origin.get(&id).copied().unwrap_or(id)
    }

    /// The attempts of message `origin`, oldest first; empty for a message with one attempt.
    pub(crate) fn members(&self, origin: NodeId) -> &[usize] {
        self.members.get(&origin).map_or(&[], Vec::as_slice)
    }

    /// The index of the attempt shown for the message of node `i`: the pick while it is a current
    /// one (an attempt of this message, and no newer attempt since), else the newest.
    pub(crate) fn shown(
        &self,
        nodes: &[Node],
        i: usize,
        picks: &HashMap<NodeId, AttemptPick>,
    ) -> usize {
        let origin = self.origin(nodes[i].id);
        let m = self.members(origin);
        let Some(&newest) = m.last() else {
            return i;
        };
        picks
            .get(&origin)
            .filter(|p| p.newest == nodes[newest].id)
            .and_then(|p| m.iter().copied().find(|&j| nodes[j].id == p.shown))
            .unwrap_or(newest)
    }

    /// The pill of the shown attempt `i` (`None`: the message has one attempt). `ran_tools`: its
    /// reply used a tool.
    pub(crate) fn pill(&self, nodes: &[Node], i: usize, ran_tools: bool) -> Option<Attempts> {
        let m = self.members(self.origin(nodes[i].id));
        let index = m.iter().position(|&j| j == i)?;
        Some(Attempts {
            index,
            count: m.len(),
            ran_tools,
            branch: false,
        })
    }
}

/// The reply that answers user node `user` (its lowest-id assistant child) used a tool.
fn ran_tools(nodes: &[Node], user: NodeId) -> bool {
    nodes
        .iter()
        .filter(|n| n.parent_id == Some(user) && n.role == Role::Assistant)
        .min_by_key(|n| n.id)
        .is_some_and(|n| !n.content.tools.is_empty())
}

impl UiState {
    /// Flip the message whose shown attempt is user node `user` one version along `hit`: its
    /// attempts, then the branches docked on it (`docks`). Refused (`FLIP_REFUSED`) while
    /// `running` (that window's turn runs). `Ok` holds the status line (the artifact's `attGo`
    /// words); `Ok(None)` when there is nothing to flip to (an end, one version).
    pub fn flip_attempt(
        &mut self,
        nodes: &[Node],
        user: NodeId,
        hit: AttemptsHit,
        running: bool,
        docks: &[Dock],
    ) -> Result<Option<String>, &'static str> {
        let index: HashMap<NodeId, usize> =
            nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let Some(&i) = index.get(&user) else {
            return Ok(None);
        };
        let groups = AttemptGroups::new(nodes, &index, &self.fork_heads);
        let shown = groups.shown(nodes, i, &self.attempt_pick);
        let origin = groups.origin(user);
        let on = docks_on(docks, origin);
        let pick = self
            .dock_pick
            .get(&origin)
            .filter(|p| on.iter().any(|d| d.head == p.head && d.tip == p.tip))
            .map(|p| p.head);
        let Some(pill) = docked::pill(&groups, nodes, shown, false, &on, pick) else {
            return Ok(None);
        };
        let Some(to) = pill.step(hit) else {
            return Ok(None);
        };
        if running {
            return Err(FLIP_REFUSED);
        }
        let attempts = pill.count - on.len();
        if let Some(d) = to.checked_sub(attempts).and_then(|k| on.get(k)) {
            self.dock_pick.insert(
                origin,
                DockPick {
                    head: d.head,
                    tip: d.tip,
                },
            );
            let name = index
                .get(&d.head)
                .map_or_else(String::new, |&h| title_of(&nodes[h].content.text));
            return Ok(Some(format!(
                "version {} of {}: the folded branch \u{201c}{name}\u{201d}, shown in place (drag the counter out to open it as its own chat)",
                to + 1,
                pill.count
            )));
        }
        self.dock_pick.remove(&origin);
        let m = groups.members(origin);
        let (Some(&next), Some(&newest)) = (m.get(to), m.last()) else {
            return Ok(Some("back on the chat's own line".into()));
        };
        let (next, newest) = (nodes[next].id, nodes[newest].id);
        self.attempt_pick.insert(
            origin,
            AttemptPick {
                shown: next,
                newest,
            },
        );
        let tools = if ran_tools(nodes, next) {
            ": it ran tools; switching away does not undo them"
        } else {
            ""
        };
        Ok(Some(format!("attempt {} of {}{tools}", to + 1, attempts)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{NodeContent, ToolCall};

    fn node(id: NodeId, parent: Option<NodeId>, role: Role, resend_of: Option<NodeId>) -> Node {
        Node {
            id,
            project_id: 1,
            parent_id: parent,
            role,
            status: NodeStatus::Done,
            content: NodeContent {
                text: format!("text {id}"),
                resend_of,
                ..Default::default()
            },
            account_id: 1,
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: 0,
        }
    }

    /// 1 -> 2 -> {3, 5 (resend of 3), 7 (resend of 5)}, each answered (4, 6, 8); 6 ran a tool.
    fn three_attempts() -> Vec<Node> {
        let mut v = vec![
            node(1, None, Role::User, None),
            node(2, Some(1), Role::Assistant, None),
        ];
        for (u, of) in [(3, None), (5, Some(3)), (7, Some(5))] {
            v.push(node(u, Some(2), Role::User, of));
            v.push(node(u + 1, Some(u), Role::Assistant, None));
        }
        let tool: ToolCall =
            serde_json::from_value(serde_json::json!({"id": "t", "name": "Bash", "input": {}}))
                .unwrap();
        v[5].content.tools.push(tool);
        v
    }

    fn groups(nodes: &[Node], forks: &[NodeId]) -> AttemptGroups {
        let index = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        AttemptGroups::new(nodes, &index, &forks.iter().copied().collect())
    }

    #[test]
    fn a_resend_of_a_resend_is_an_attempt_of_the_same_message() {
        let nodes = three_attempts();
        let g = groups(&nodes, &[]);
        assert_eq!([g.origin(3), g.origin(5), g.origin(7)], [3, 3, 3]);
        let ids: Vec<NodeId> = g.members(3).iter().map(|&i| nodes[i].id).collect();
        assert_eq!(ids, [3, 5, 7]);
        // Messages with one attempt are not grouped.
        assert_eq!((g.origin(1), g.members(1).len()), (1, 0));
    }

    #[test]
    fn a_malformed_cycle_of_links_is_one_message_led_by_its_oldest_attempt() {
        // R-A7 minor: 5 says it re-asks 7 and 7 says it re-asks 5 (never made by the daemon: a
        // resend is always newer than what it re-asks). One message, first attempt 5, whatever
        // the map order.
        let mut nodes = three_attempts();
        nodes[4].content.resend_of = Some(7);
        nodes[6].content.resend_of = Some(5);
        let g = groups(&nodes, &[]);
        assert_eq!([g.origin(5), g.origin(7)], [5, 5]);
        let ids: Vec<NodeId> = g.members(5).iter().map(|&i| nodes[i].id).collect();
        assert_eq!(ids, [5, 7]);
        assert!(g.members(7).is_empty());
    }

    #[test]
    fn a_fork_head_starts_its_own_message_and_links_stay_among_siblings() {
        let mut nodes = three_attempts();
        // 5 is a fork head: 7 (its resend) is its message's second attempt, 3 is alone.
        let g = groups(&nodes, &[5]);
        assert_eq!([g.origin(3), g.origin(5), g.origin(7)], [3, 5, 5]);
        // A link to a node under another parent is not followed: 5 (moved under 4) and 7 (its
        // resend, still under 2) are single attempts, and so is 3.
        nodes[4].parent_id = Some(4);
        let g = groups(&nodes, &[]);
        assert_eq!([g.origin(3), g.origin(5), g.origin(7)], [3, 5, 7]);
        assert_eq!(g.members(3).len(), 0);
    }

    #[test]
    fn the_newest_attempt_is_shown_until_a_current_pick_says_otherwise() {
        let nodes = three_attempts();
        let g = groups(&nodes, &[]);
        let id = |i: usize| nodes[i].id;
        let mut picks = HashMap::new();
        assert_eq!(id(g.shown(&nodes, 2, &picks)), 7);
        picks.insert(
            3,
            AttemptPick {
                shown: 5,
                newest: 7,
            },
        );
        assert_eq!(id(g.shown(&nodes, 2, &picks)), 5);
        // A pick made before the newest attempt existed no longer holds.
        picks.insert(
            3,
            AttemptPick {
                shown: 3,
                newest: 5,
            },
        );
        assert_eq!(id(g.shown(&nodes, 2, &picks)), 7);
    }

    #[test]
    fn flipping_steps_one_attempt_and_says_which_and_whether_it_ran_tools() {
        let nodes = three_attempts();
        let mut ui = UiState::default();
        // At the newest end, `›` has nowhere to go.
        assert_eq!(
            ui.flip_attempt(&nodes, 7, AttemptsHit::Next, false, &[]),
            Ok(None)
        );
        let said = ui.flip_attempt(&nodes, 7, AttemptsHit::Prev, false, &[]);
        assert_eq!(
            said,
            Ok(Some(
                "attempt 2 of 3: it ran tools; switching away does not undo them".into()
            ))
        );
        assert_eq!(
            ui.attempt_pick[&3],
            AttemptPick {
                shown: 5,
                newest: 7
            }
        );
        let said = ui.flip_attempt(&nodes, 5, AttemptsHit::Prev, false, &[]);
        assert_eq!(said, Ok(Some("attempt 1 of 3".into())));
        assert_eq!(
            ui.flip_attempt(&nodes, 3, AttemptsHit::Prev, false, &[]),
            Ok(None)
        );
        // A message with one attempt has no pill to flip.
        assert_eq!(
            ui.flip_attempt(&nodes, 1, AttemptsHit::Prev, false, &[]),
            Ok(None)
        );
    }

    #[test]
    fn a_flip_is_refused_while_the_windows_turn_runs() {
        let nodes = three_attempts();
        let mut ui = UiState::default();
        assert_eq!(
            ui.flip_attempt(&nodes, 7, AttemptsHit::Prev, true, &[]),
            Err(FLIP_REFUSED)
        );
        assert!(ui.attempt_pick.is_empty());
    }

    #[test]
    fn the_pill_counts_attempts_oldest_first() {
        let nodes = three_attempts();
        let g = groups(&nodes, &[]);
        let pill = g.pill(&nodes, 4, true).unwrap();
        assert_eq!((pill.index, pill.count, pill.ran_tools), (1, 3, true));
        assert_eq!(g.pill(&nodes, 0, false), None);
    }
}
