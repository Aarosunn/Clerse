//! Docked branches (M52, M20; UX `dockB`, `attEnter`): a branch folded onto the version switcher
//! of the message it forks. The branch has no tile; its message counts it as one more version
//! after its attempts. Shown in place, the window keeps its own chain up to the node the branch
//! forks and carries on with the branch's messages, read only: sending still goes to the chat's
//! own line.

use super::*;
use clerse_theme::components::Attempts;

/// One docked branch and where it sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dock {
    /// The branch's window id (its head's first attempt).
    pub head: NodeId,
    /// The window whose message carries it.
    pub owner: NodeId,
    /// Index in the owner's chain of the node the branch forks: what stays when it is shown.
    pub at: usize,
    /// The message (its first attempt) whose switcher counts the branch.
    pub on: NodeId,
    /// The message's shown attempt: an index into the node list.
    pub msg: usize,
    /// The message comes after `at`: showing the branch replaces it (a version of that message).
    /// Otherwise it is the message `at` answers, and stays.
    pub replaces: bool,
    /// The owner's last node. A pick holds only while that is still the tip (sending goes to the
    /// chat's own line, so the view returns to it).
    pub tip: NodeId,
}

/// The branch picked on message `on`'s switcher, by its window id, and the owner's tip then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockPick {
    pub head: NodeId,
    pub tip: NodeId,
}

/// What a picked branch does to its owner's window: the first `cut` nodes of its chain stay, the
/// branch's own chain (indices into the node list) follows as copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Swap {
    pub cut: usize,
    pub copies: Vec<usize>,
    /// The message's shown attempt: where the version pill goes.
    pub msg: usize,
    pub replaces: bool,
}

/// The docked branches among `threads`. A branch is docked when its head node says so
/// (`content.docked`) and the message it forks is drawn in some thread.
pub(crate) fn docks(
    nodes: &[Node],
    index: &HashMap<NodeId, usize>,
    threads: &[Thread],
    groups: &AttemptGroups,
    stand_in: &HashMap<NodeId, NodeId>,
) -> Vec<Dock> {
    let mut at_of: HashMap<NodeId, (usize, usize)> = HashMap::new();
    for (ti, t) in threads.iter().enumerate() {
        for (p, &i) in t.nodes.iter().enumerate() {
            at_of.insert(nodes[i].id, (ti, p));
        }
    }
    let mut out: Vec<Dock> = threads
        .iter()
        .filter_map(|t| {
            let head = &nodes[*index.get(&t.head)?];
            if !head.content.docked {
                return None;
            }
            let forked = head.parent_id?;
            let forked = stand_in.get(&forked).copied().unwrap_or(forked);
            let &(ti, at) = at_of.get(&forked)?;
            let owner = &threads[ti];
            if owner.head == t.head {
                return None;
            }
            let user = |p: usize| {
                owner
                    .nodes
                    .get(p)
                    .copied()
                    .filter(|&i| nodes[i].role == Role::User)
            };
            let (msg, replaces) = match (user(at + 1), user(at), at.checked_sub(1).and_then(user)) {
                (Some(i), _, _) => (i, true),
                (None, Some(i), _) | (None, None, Some(i)) => (i, false),
                _ => return None,
            };
            Some(Dock {
                head: t.head,
                owner: owner.head,
                at,
                on: groups.origin(nodes[msg].id),
                msg,
                replaces,
                tip: nodes[*owner.nodes.last()?].id,
            })
        })
        .collect();
    out.sort_by_key(|d| d.head);
    out
}

/// The docks of message `on`, oldest branch first.
pub(crate) fn docks_on(docks: &[Dock], on: NodeId) -> Vec<&Dock> {
    docks.iter().filter(|d| d.on == on).collect()
}

/// The pill of message `i` (its shown attempt): its attempts, then its docked branches. `pick`
/// is the branch shown in place, if any. `None`: one version only.
pub(crate) fn pill(
    groups: &AttemptGroups,
    nodes: &[Node],
    i: usize,
    ran_tools: bool,
    on: &[&Dock],
    pick: Option<NodeId>,
) -> Option<Attempts> {
    let own = groups.pill(nodes, i, ran_tools);
    if on.is_empty() {
        return own;
    }
    let (attempts, at) = own.map_or((1, 0), |p| (p.count, p.index));
    let docked = pick.and_then(|h| on.iter().position(|d| d.head == h));
    Some(Attempts {
        index: docked.map_or(at, |p| attempts + p),
        count: attempts + on.len(),
        ran_tools: ran_tools && docked.is_none(),
        branch: docked.is_some(),
    })
}

/// What pulling a version out of message `user`'s switcher does (UX `attOut`, `verOut`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pull {
    /// The version shown is a docked branch: open it as a tile again.
    Undock { head: NodeId, on: NodeId },
    /// The version shown is an attempt of a message with others: it becomes a branch of its own.
    Promote(NodeId),
    /// The message has one version: it stays in the chat.
    OnlyVersion,
}

/// `user`: the node a version pill is on (its shown attempt). `picks`: the docked branches shown
/// in place.
pub fn pull_out(
    nodes: &[Node],
    fork_heads: &BTreeSet<NodeId>,
    docks: &[Dock],
    picks: &HashMap<NodeId, DockPick>,
    user: NodeId,
) -> Pull {
    let index: HashMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let groups = AttemptGroups::new(nodes, &index, fork_heads);
    let on = groups.origin(user);
    if let Some(p) = picks.get(&on)
        && docks
            .iter()
            .any(|d| d.on == on && d.head == p.head && d.tip == p.tip)
    {
        return Pull::Undock { head: p.head, on };
    }
    if groups.members(on).len() >= 2 {
        Pull::Promote(user)
    } else {
        Pull::OnlyVersion
    }
}

/// The picks that still hold: owner window to what its window shows.
pub(crate) fn swaps(
    docks: &[Dock],
    threads: &[Thread],
    picks: &HashMap<NodeId, DockPick>,
) -> HashMap<NodeId, Swap> {
    let mut out = HashMap::new();
    for d in docks {
        let held = picks
            .get(&d.on)
            .is_some_and(|p| p.head == d.head && p.tip == d.tip);
        let Some(t) = threads.iter().find(|t| t.head == d.head).filter(|_| held) else {
            continue;
        };
        out.entry(d.owner).or_insert(Swap {
            cut: d.at + 1,
            copies: t.nodes.clone(),
            msg: d.msg,
            replaces: d.replaces,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Model;
    use clerse_protocol::NodeContent;

    fn node(id: NodeId, parent: Option<NodeId>, role: Role, docked: bool) -> Node {
        Node {
            id,
            project_id: 1,
            parent_id: parent,
            role,
            status: NodeStatus::Done,
            content: NodeContent {
                text: format!("text {id}"),
                docked,
                ..Default::default()
            },
            account_id: 1,
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: 0,
        }
    }

    /// 1 ask, 2 reply, 3 ask, 4 reply; 5 forks reply 2 (a version of ask 3), 7 forks reply 4.
    fn nodes(docked: bool) -> Vec<Node> {
        vec![
            node(1, None, Role::User, false),
            node(2, Some(1), Role::Assistant, false),
            node(3, Some(2), Role::User, false),
            node(4, Some(3), Role::Assistant, false),
            node(5, Some(2), Role::User, docked),
            node(6, Some(5), Role::Assistant, false),
            node(7, Some(4), Role::User, docked),
            node(8, Some(7), Role::Assistant, false),
        ]
    }

    fn map(nodes: &[Node]) -> (Threads, HashMap<NodeId, usize>) {
        let forks: BTreeSet<NodeId> = [5, 7].into();
        let index = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        (thread_map(nodes, &forks, &HashMap::new()), index)
    }

    #[test]
    fn a_branch_that_is_not_docked_has_no_dock() {
        let n = nodes(false);
        let (t, index) = map(&n);
        assert!(docks(&n, &index, &t.list, &t.groups, &t.stand_in).is_empty());
    }

    #[test]
    fn a_branch_forking_a_reply_with_a_message_after_it_is_a_version_of_that_message() {
        let n = nodes(true);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let five = d.iter().find(|d| d.head == 5).unwrap();
        assert_eq!((five.owner, five.on, five.at), (1, 3, 1));
        assert!(five.replaces);
        assert_eq!(n[five.msg].id, 3);
    }

    #[test]
    fn a_branch_forking_the_last_reply_hangs_on_the_message_that_reply_answers() {
        let n = nodes(true);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let seven = d.iter().find(|d| d.head == 7).unwrap();
        assert_eq!((seven.owner, seven.on, seven.at, seven.tip), (1, 3, 3, 4));
        assert!(!seven.replaces);
    }

    #[test]
    fn the_pill_counts_docked_branches_after_the_attempts() {
        let n = nodes(true);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let on = docks_on(&d, 3);
        assert_eq!(on.len(), 2);
        let none = pill(&t.groups, &n, 2, false, &on, None).unwrap();
        assert_eq!((none.index, none.count, none.branch), (0, 3, false));
        let seven = pill(&t.groups, &n, 2, false, &on, Some(7)).unwrap();
        assert_eq!((seven.index, seven.count, seven.branch), (2, 3, true));
        assert!(pill(&t.groups, &n, 0, false, &docks_on(&d, 1), None).is_none());
    }

    #[test]
    fn pulling_out_a_docked_version_opens_it_and_a_lone_version_stays() {
        let n = nodes(true);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let forks: BTreeSet<NodeId> = [5, 7].into();
        let mut picks = HashMap::new();
        assert_eq!(pull_out(&n, &forks, &d, &picks, 3), Pull::OnlyVersion);
        picks.insert(3, DockPick { head: 5, tip: 4 });
        assert_eq!(
            pull_out(&n, &forks, &d, &picks, 3),
            Pull::Undock { head: 5, on: 3 }
        );
    }

    #[test]
    fn pulling_out_an_attempt_of_a_retried_message_promotes_it() {
        let mut n = nodes(false);
        let mut retry = node(9, Some(2), Role::User, false);
        retry.content.resend_of = Some(3);
        n.push(retry);
        let forks: BTreeSet<NodeId> = [5, 7].into();
        assert_eq!(
            pull_out(&n, &forks, &[], &HashMap::new(), 9),
            Pull::Promote(9)
        );
    }

    /// Project 1 holding `nodes`, both branches (5, 7) window heads.
    fn live(nodes: &[Node]) -> Model {
        use clerse_protocol::Call;
        let mut m = Model::new("/home/me");
        m.on_connected();
        let project = clerse_protocol::Project {
            id: 1,
            path: "/tmp/a".into(),
            name: "a".into(),
            ..Default::default()
        };
        m.on_response(&Call::ProjectList {}, Ok(serde_json::json!([project])));
        m.on_response(
            &Call::NodeList { project_id: 1 },
            Ok(serde_json::json!(nodes)),
        );
        m.fork_heads.extend([5, 7]);
        m
    }

    fn thread_items(d: &Derived, win: WinId) -> &[Item] {
        let w = d.scene.windows.iter().find(|w| w.id == win).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!("not a thread")
        };
        items
    }

    #[test]
    fn a_docked_branch_has_no_tile_and_its_message_counts_it() {
        let n = nodes(true);
        let m = live(&n);
        let ui = UiState {
            fork_heads: m.window_heads(),
            ..Default::default()
        };
        let d = derive(&m, &ui, 0);
        let threads: Vec<WinId> = (d.scene.windows.iter())
            .filter(|w| w.kind == WinKind::Thread)
            .map(|w| w.id)
            .collect();
        assert_eq!(threads, [1], "no tile for a docked branch");
        // Ask 3 is the third item of the chat: 1 attempt + 2 docked branches.
        let Item::User { attempts, .. } = &thread_items(&d, 1)[2] else {
            panic!("ask 3")
        };
        let a = attempts.unwrap();
        assert_eq!((a.index, a.count, a.branch), (0, 3, false));
        // A selection inside a docked branch belongs to the chat window.
        assert_eq!(d.win_of_node[&6], 1);
        assert!(d.hidden.contains(&6));
    }

    #[test]
    fn a_picked_branch_shows_in_place_read_only_and_sending_stays_on_the_chats_line() {
        let n = nodes(true);
        let m = live(&n);
        let mut ui = UiState {
            fork_heads: m.window_heads(),
            ..Default::default()
        };
        ui.dock_pick.insert(3, DockPick { head: 5, tip: 4 });
        let d = derive(&m, &ui, 0);
        let items = thread_items(&d, 1);
        // Ask 1, reply 2, then the branch's ask 5 (in place of ask 3) and its reply 6.
        assert_eq!(items.len(), 4);
        let Item::User { attempts, .. } = &items[2] else {
            panic!("the branch's ask")
        };
        let a = attempts.unwrap();
        assert_eq!((a.index, a.count, a.branch), (1, 3, true));
        // Only the chat's own nodes can be selected or sent from; the pill flips message 3.
        let mapped: BTreeSet<NodeId> = d.node_of_item.values().copied().collect();
        assert_eq!(mapped, [1, 2].into());
        assert_eq!(d.attempt_node[&(1, 2)], 3);
        assert_eq!(d.daemon_window[&1].tip, 4);
    }

    #[test]
    fn a_pick_holds_only_while_the_owner_is_at_the_same_tip() {
        let n = nodes(true);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let mut picks = HashMap::new();
        picks.insert(3, DockPick { head: 5, tip: 4 });
        let s = swaps(&d, &t.list, &picks);
        let swap = &s[&1];
        assert_eq!(swap.cut, 2);
        assert_eq!(swap.copies, vec![4, 5]);
        picks.insert(3, DockPick { head: 5, tip: 99 });
        assert!(swaps(&d, &t.list, &picks).is_empty(), "stale after a send");
    }
}
