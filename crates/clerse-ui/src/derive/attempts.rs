//! Attempts at one message (ADR 0024) and its versions.
//!
//! A retry or an edit is a sibling user node with `content.resend_of` = the first attempt. The
//! window draws the one that stands (`content.replaced` marks the others) and nothing of the
//! rest. The `‹ n/N ›` pill beside a message counts its versions: the chat's own line, then the
//! branches folded onto it (`docked`).

use super::docked::{self, docks_on};
use super::*;
use clerse_theme::components::AttemptsHit;

/// The artifact's words when a flip is asked for while that window's turn runs.
pub const FLIP_REFUSED: &str = "switch versions once this answer finishes";

/// Which nodes are attempts of the same message.
#[derive(Debug, Default)]
pub(crate) struct AttemptGroups {
    /// Every node that belongs to a message with two or more attempts: its first attempt.
    origin: HashMap<NodeId, NodeId>,
    /// Per first attempt: the attempts' indices into the node list, oldest (lowest id) first.
    members: HashMap<NodeId, Vec<usize>>,
}

impl AttemptGroups {
    /// Group `nodes` (`index`: id to position). An attempt whose first one is not loaded, or that
    /// is not beside it, counts as a message of its own.
    pub(crate) fn new(nodes: &[Node], index: &HashMap<NodeId, usize>) -> Self {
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

    /// The first attempt of the message `id` is an attempt of (`id` itself when it has no others).
    pub(crate) fn origin(&self, id: NodeId) -> NodeId {
        self.origin.get(&id).copied().unwrap_or(id)
    }

    /// The attempts of message `origin`, oldest first; empty for a message with one attempt.
    pub(crate) fn members(&self, origin: NodeId) -> &[usize] {
        self.members.get(&origin).map_or(&[], Vec::as_slice)
    }

    /// The index of the attempt that stands for the message of node `i`. Between two events of one
    /// change none or two may: then the newest.
    pub(crate) fn shown(&self, nodes: &[Node], i: usize) -> usize {
        let m = self.members(self.origin(nodes[i].id));
        let standing = m.iter().rfind(|&&j| !nodes[j].content.replaced);
        standing.or(m.last()).copied().unwrap_or(i)
    }
}

impl UiState {
    /// Flip the message whose shown attempt is user node `user` one version along `hit`: the
    /// chat's own line, then the branches docked on it (`docks`). Refused (`FLIP_REFUSED`) while
    /// `running` (that window's turn runs). `Ok` holds the status line (the artifact's `attGo`
    /// words); `Ok(None)` when there is nothing to flip to (an end, one version).
    pub fn flip_version(
        &mut self,
        nodes: &[Node],
        user: NodeId,
        hit: AttemptsHit,
        running: bool,
        docks: &[Dock],
    ) -> Result<Option<String>, &'static str> {
        let index: HashMap<NodeId, usize> =
            nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let origin = AttemptGroups::new(nodes, &index).origin(user);
        let on = docks_on(docks, origin);
        let pick = self
            .dock_pick
            .get(&origin)
            .filter(|p| on.iter().any(|d| d.head == p.head && d.tip == p.tip))
            .map(|p| p.head);
        let Some(pill) = docked::pill(false, &on, pick) else {
            return Ok(None);
        };
        let Some(to) = pill.step(hit) else {
            return Ok(None);
        };
        if running {
            return Err(FLIP_REFUSED);
        }
        let Some(d) = to.checked_sub(1).and_then(|k| on.get(k)) else {
            self.dock_pick.remove(&origin);
            return Ok(Some("back on the chat's own line".into()));
        };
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
        Ok(Some(format!(
            "version {} of {}: the folded branch \u{201c}{name}\u{201d}, shown in place (drag the counter out to open it as its own chat)",
            to + 1,
            pill.count
        )))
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

    /// 1 -> 2 -> {3, 5 (retry of 3), 7 (edit of 5)}, each answered (4, 6, 8); 7 stands.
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
        // Messages with one attempt are not grouped.
        assert_eq!((g.origin(1), g.members(1).len()), (1, 0));
    }

    #[test]
    fn a_malformed_link_is_not_followed() {
        let mut nodes = three_attempts();
        // 5 says it re-asks the newer 7 (never made by the daemon); 7 sits under another parent.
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
        // Between the events of one change: none stands yet, or two do.
        assert_eq!(shown([true, true, true]), 7);
        assert_eq!(shown([false, true, false]), 7);
        assert_eq!(g.shown(&nodes, 0), 0, "a message asked once");
    }

    #[test]
    fn a_retry_makes_no_version_to_flip_to() {
        let nodes = three_attempts();
        let mut ui = UiState::default();
        for hit in [AttemptsHit::Prev, AttemptsHit::Next] {
            assert_eq!(ui.flip_version(&nodes, 7, hit, false, &[]), Ok(None));
        }
    }

    #[test]
    fn flipping_steps_between_the_chats_line_and_its_docked_branches() {
        let nodes = three_attempts();
        let mut ui = UiState::default();
        let dock = Dock {
            head: 20,
            owner: 1,
            cut: 2,
            on: 3,
            msg: 6,
            replaces: true,
            tip: 8,
        };
        let docks = [dock];
        let mut flip = |hit, running| ui.flip_version(&nodes, 7, hit, running, &docks);
        assert_eq!(flip(AttemptsHit::Prev, false), Ok(None));
        assert_eq!(flip(AttemptsHit::Next, true), Err(FLIP_REFUSED));
        let said = flip(AttemptsHit::Next, false).unwrap().unwrap();
        assert!(
            said.starts_with("version 2 of 2: the folded branch"),
            "{said}"
        );
        assert_eq!(flip(AttemptsHit::Next, false), Ok(None));
        let said = flip(AttemptsHit::Prev, false);
        assert_eq!(said, Ok(Some("back on the chat's own line".into())));
        assert!(ui.dock_pick.is_empty());
    }
}
