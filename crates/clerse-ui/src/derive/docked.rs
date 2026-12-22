//! Docked branches (M52, M20; UX `dockB`, `attEnter`): a branch folded onto the version switcher
//! of the message it forks. The branch has no tile; its message counts it as one more version
//! after the chat's own line. Shown in place, the window keeps its own chain up to the node the branch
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
    /// How many nodes of the owner's chain stay when it is shown: those above the fork.
    pub cut: usize,
    /// The message (its first attempt) whose switcher counts the branch.
    pub on: NodeId,
    /// The message's shown attempt: an index into the node list.
    pub msg: usize,
    /// The message comes after the fork: showing the branch replaces it (a version of that
    /// message). Otherwise it is the message above the fork, and stays.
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
            let forked = head.toward_chat()?;
            let forked = stand_in.get(&forked).copied().unwrap_or(forked);
            let &(ti, at) = at_of.get(&forked)?;
            // Made at a chat's first message there is no reply above it: nothing stays.
            let cut = head.parent_id.map_or(at, |_| at + 1);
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
            let (msg, replaces) = match user(cut) {
                Some(i) => (i, true),
                None => (user(at).or_else(|| user(at.checked_sub(1)?))?, false),
            };
            Some(Dock {
                head: t.head,
                owner: owner.head,
                cut,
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

/// The pill of the message the branches `on` are docked on: the chat's own line, then those
/// (ADR 0024: a retry is no version). `pick` is the branch shown in place, if any; `ran_tools`:
/// the reply on the chat's own line used a tool. `None`: one version only. The caller names the
/// branches.
pub(crate) fn pill(ran_tools: bool, on: &[&Dock], pick: Option<NodeId>) -> Option<Attempts> {
    if on.is_empty() {
        return None;
    }
    let docked = pick.and_then(|h| on.iter().position(|d| d.head == h));
    Some(Attempts {
        index: docked.map_or(0, |p| p + 1),
        count: on.len() + 1,
        ran_tools: ran_tools && docked.is_none(),
        branch: docked.is_some(),
        names: vec![],
    })
}

/// What pulling a version out of message `user`'s switcher does (UX `attOut`, `verOut`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pull {
    /// The version shown is a docked branch: open it as a tile again.
    Undock { head: NodeId, on: NodeId },
    /// The version shown is the chat's own line: it stays in the chat.
    OnlyVersion,
}

/// `user`: the node a version pill is on (its shown attempt). `picks`: the docked branches shown
/// in place.
pub fn pull_out(
    nodes: &[Node],
    docks: &[Dock],
    picks: &HashMap<NodeId, DockPick>,
    user: NodeId,
) -> Pull {
    let index: HashMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let on = AttemptGroups::new(nodes, &index).origin(user);
    if let Some(p) = picks.get(&on)
        && docks
            .iter()
            .any(|d| d.on == on && d.head == p.head && d.tip == p.tip)
    {
        return Pull::Undock { head: p.head, on };
    }
    Pull::OnlyVersion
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
            cut: d.cut,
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
                branch_head: [5, 7].contains(&id),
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
        let index = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        (thread_map(nodes), index)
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
        assert_eq!((five.owner, five.on, five.cut), (1, 3, 2));
        assert!(five.replaces);
        assert_eq!(n[five.msg].id, 3);
    }

    #[test]
    fn a_branch_forking_the_last_reply_hangs_on_the_message_that_reply_answers() {
        let n = nodes(true);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let seven = d.iter().find(|d| d.head == 7).unwrap();
        assert_eq!((seven.owner, seven.on, seven.cut, seven.tip), (1, 3, 4, 4));
        assert!(!seven.replaces);
    }

    /// Such a branch is a root of its own: nothing of the chat stays above it.
    #[test]
    fn a_branch_at_the_chats_first_message_is_a_version_of_it() {
        let mut n = nodes(true);
        let mut nine = node(9, None, Role::User, true);
        nine.content.branch_head = true;
        nine.content.branch_of = Some(1);
        n.push(nine);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let nine = d.iter().find(|d| d.head == 9).unwrap();
        assert_eq!((nine.owner, nine.on, nine.cut), (1, 1, 0));
        assert!(nine.replaces);
    }

    #[test]
    fn the_pill_counts_the_chats_line_then_its_docked_branches() {
        let n = nodes(true);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let on = docks_on(&d, 3);
        assert_eq!(on.len(), 2);
        let none = pill(true, &on, None).unwrap();
        assert_eq!((none.index, none.count, none.branch), (0, 3, false));
        assert!(none.ran_tools);
        let seven = pill(true, &on, Some(7)).unwrap();
        assert_eq!((seven.index, seven.count, seven.branch), (2, 3, true));
        assert!(!seven.ran_tools);
        assert!(pill(false, &docks_on(&d, 1), None).is_none());
    }

    #[test]
    fn pulling_out_a_docked_version_opens_it_and_a_lone_version_stays() {
        let n = nodes(true);
        let (t, index) = map(&n);
        let d = docks(&n, &index, &t.list, &t.groups, &t.stand_in);
        let mut picks = HashMap::new();
        assert_eq!(pull_out(&n, &d, &picks, 3), Pull::OnlyVersion);
        picks.insert(3, DockPick { head: 5, tip: 4 });
        assert_eq!(pull_out(&n, &d, &picks, 3), Pull::Undock { head: 5, on: 3 });
    }

    /// Project 1 holding `nodes`.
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
            ..Default::default()
        };
        let d = derive(&m, &ui, 0);
        let threads: Vec<WinId> = (d.scene.windows.iter())
            .filter(|w| w.kind == WinKind::Thread)
            .map(|w| w.id)
            .collect();
        assert_eq!(threads, [1], "no tile for a docked branch");
        // Ask 3 is the third item of the chat: its own line + 2 docked branches.
        let Item::User { attempts, .. } = &thread_items(&d, 1)[2] else {
            panic!("ask 3")
        };
        let a = attempts.as_ref().unwrap();
        assert_eq!((a.index, a.count, a.branch), (0, 3, false));
        let texts = [&n[4], &n[6]].map(|n| n.content.text.clone());
        assert_eq!(a.names, texts, "named by their first messages");
        // A selection inside a docked branch belongs to the chat window.
        assert_eq!(d.win_of_node[&6], 1);
        assert!(d.hidden.contains(&6));
    }

    #[test]
    fn a_picked_branch_shows_in_place_read_only_and_sending_stays_on_the_chats_line() {
        let n = nodes(true);
        let m = live(&n);
        let mut ui = UiState {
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
        let a = attempts.as_ref().unwrap();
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
