//! Attempts at one message and its versions (ADR 0024). The `‹ n/N ›` pill counts versions: the
//! chat's own line, then the branches folded onto it (`docked`).

use super::docked::{self, docks_on};
use super::*;
use clerse_theme::components::AttemptsHit;

pub const FLIP_REFUSED: &str = "once this answer finishes";

#[derive(Debug, Clone, Default)]
pub(crate) struct AttemptGroups {
    /// Every node that belongs to a message with two or more attempts: its first attempt.
    origin: HashMap<NodeId, NodeId>,
    /// Per first attempt: indices into the node list, oldest (lowest id) first.
    members: HashMap<NodeId, Vec<usize>>,
}

impl AttemptGroups {
    /// `index`: id to position. An attempt whose first one is not loaded, or that is not beside it,
    /// counts as a message of its own.
    pub(crate) fn new(nodes: &[Node], index: &IdMap<NodeId, usize>) -> Self {
        let mut members: HashMap<NodeId, Vec<usize>> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            let first = (n.content.resend_of)
                .and_then(|r| index.get(&r).copied())
                .filter(|&j| nodes[j].parent_id == n.parent_id && nodes[j].id < n.id);
            if let Some(j) = first {
                let m = members.entry(nodes[j].id).or_insert_with(|| vec![j]);
                m.push(i);
            }
        }
        let mut origin = HashMap::new();
        for (&o, m) in &mut members {
            m.sort_by_key(|&i| nodes[i].id);
            origin.extend(m.iter().map(|&i| (nodes[i].id, o)));
        }
        AttemptGroups { origin, members }
    }

    /// `id` itself when it has no others.
    pub(crate) fn origin(&self, id: NodeId) -> NodeId {
        self.origin.get(&id).copied().unwrap_or(id)
    }

    /// Oldest first; empty for a message with one attempt.
    pub(crate) fn members(&self, origin: NodeId) -> &[usize] {
        self.members.get(&origin).map_or(&[], Vec::as_slice)
    }

    /// Between two events of one change none or two attempts may stand: then the newest.
    pub(crate) fn shown(&self, nodes: &[Node], i: usize) -> usize {
        let m = self.members(self.origin(nodes[i].id));
        let standing = m.iter().rfind(|&&j| !nodes[j].content.replaced);
        standing.or(m.last()).copied().unwrap_or(i)
    }
}

impl UiState {
    /// One version along `hit`. Refused (`FLIP_REFUSED`) while `running`. `Ok`: what is shown now,
    /// a branch or the own line (`None`); also `None` when there is nothing to flip to.
    pub fn flip_version(
        &mut self,
        on: NodeId,
        hit: AttemptsHit,
        running: bool,
        docks: &[Dock],
    ) -> Result<Option<Option<NodeId>>, &'static str> {
        let there = docks_on(docks, on);
        let pick = docked::picked(docks, &self.dock_pick, on);
        let Some(to) = docked::pill(&there, pick).and_then(|p| p.step(hit)) else {
            return Ok(None);
        };
        if running {
            return Err(FLIP_REFUSED);
        }
        let head = to.checked_sub(1).map(|k| there[k].head);
        match head {
            Some(h) => self.dock_pick.insert(on, h),
            None => self.dock_pick.remove(&on),
        };
        Ok(Some(head))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::NodeContent;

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

    fn three_attempts() -> Vec<Node> {
        let mut v = vec![
            node(1, None, Role::User, None),
            node(2, Some(1), Role::Assistant, None),
        ];
        for (u, of) in [(3, None), (5, Some(3)), (7, Some(3))] {
            let mut ask = node(u, Some(2), Role::User, of);
            ask.content.replaced = u != 7;
            v.push(ask);
            v.push(node(u + 1, Some(u), Role::Assistant, None));
        }
        v
    }

    fn groups(nodes: &[Node]) -> AttemptGroups {
        let index = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        AttemptGroups::new(nodes, &index)
    }

    #[test]
    fn every_attempt_belongs_to_the_first_one() {
        let nodes = three_attempts();
        let g = groups(&nodes);
        assert_eq!([g.origin(3), g.origin(5), g.origin(7)], [3, 3, 3]);
        let ids: Vec<NodeId> = g.members(3).iter().map(|&i| nodes[i].id).collect();
        assert_eq!(ids, [3, 5, 7]);
        assert_eq!((g.origin(1), g.members(1).len()), (1, 0));
    }

    #[test]
    fn a_malformed_link_is_not_followed() {
        let mut nodes = three_attempts();
        nodes[4].content.resend_of = Some(7);
        nodes[6].parent_id = Some(4);
        let g = groups(&nodes);
        assert_eq!([g.origin(3), g.origin(5), g.origin(7)], [3, 5, 7]);
        assert_eq!(g.members(3).len(), 0);
    }

    #[test]
    fn the_attempt_that_stands_is_shown() {
        let mut nodes = three_attempts();
        let g = groups(&nodes);
        let mut shown = |replaced: [bool; 3]| {
            for (i, r) in [2, 4, 6].into_iter().zip(replaced) {
                nodes[i].content.replaced = r;
            }
            nodes[g.shown(&nodes, 2)].id
        };
        assert_eq!(shown([true, true, false]), 7);
        assert_eq!(shown([true, false, true]), 5, "after an undo");
        assert_eq!(shown([true, true, true]), 7);
        assert_eq!(shown([false, true, false]), 7);
        assert_eq!(g.shown(&nodes, 0), 0, "a message asked once");
    }

    #[test]
    fn flipping_steps_between_the_chats_line_and_its_docked_branches() {
        let mut ui = UiState::default();
        let docks = [Dock {
            head: 20,
            owner: 1,
            cut: 2,
            on: 3,
            replaces: true,
        }];
        let mut flip = |hit, running| ui.flip_version(3, hit, running, &docks);
        assert_eq!(flip(AttemptsHit::Prev, false), Ok(None));
        assert_eq!(flip(AttemptsHit::Next, true), Err(FLIP_REFUSED));
        assert_eq!(flip(AttemptsHit::Next, false), Ok(Some(Some(20))));
        assert_eq!(flip(AttemptsHit::Next, false), Ok(None));
        assert_eq!(flip(AttemptsHit::Prev, false), Ok(Some(None)));
        assert!(ui.dock_pick.is_empty());
        for hit in [AttemptsHit::Prev, AttemptsHit::Next] {
            let one = ui.flip_version(7, hit, false, &docks);
            assert_eq!(one, Ok(None), "a message with one version");
        }
    }
}
