//! Docked branches (M52, M20; UX "Branches at a message"): a branch without a window of its own,
//! behind the counter of the message it was made at. The counter counts the chat's own line, then
//! those branches. The one picked stands in place, and it is live there: the window shows its own
//! chain down to the fork and goes on with the branch's messages, and what is typed goes to the
//! branch. A message of the branch can have a counter too, so what a window shows is a row of
//! [`Stretch`]es, the last of which is the line the user is in.

use super::*;
use clerse_theme::components::Attempts;

/// One docked branch and where it sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dock {
    /// The branch's window id (its head's first attempt).
    pub head: NodeId,
    /// The line whose message carries it: a window's own, or that of another docked branch.
    pub owner: NodeId,
    /// How many nodes of the owner's chain stay when it is shown: those above the fork.
    pub cut: usize,
    /// The message (its first attempt) whose counter counts the branch.
    pub on: NodeId,
    /// The branch takes the message's place (it was made at it). Otherwise it goes on from the
    /// reply under the message, which stays.
    pub replaces: bool,
}

/// A part of what a window shows: messages of one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stretch {
    /// The line they are of, by its window id.
    pub head: NodeId,
    /// Indices into the node list, top to bottom.
    pub nodes: Vec<usize>,
    /// The message this branch stands in the place of (its first attempt).
    pub instead_of: Option<NodeId>,
}

/// Where every drawn node is: (thread, place in its chain).
type Places = HashMap<NodeId, (usize, usize)>;

fn places(nodes: &[Node], threads: &[Thread]) -> Places {
    let mut out = HashMap::new();
    for (ti, t) in threads.iter().enumerate() {
        out.extend((t.nodes.iter().enumerate()).map(|(p, &i)| (nodes[i].id, (ti, p))));
    }
    out
}

/// Where branch `head` sits when it is docked. `None`: it is no branch, or the message it was made
/// at is not drawn (a retry of a message above it replaced it).
fn place(nodes: &[Node], map: &Threads, at_of: &Places, head: &Node) -> Option<Dock> {
    let dock = |ti: usize, cut: usize, on: NodeId, replaces: bool| {
        let owner = map.list[ti].head;
        (owner != head.id).then_some(Dock {
            head: head.id,
            owner,
            cut,
            on,
            replaces,
        })
    };
    if !head.is_branch() {
        return None;
    }
    // Made at a message: at the attempt of it that stands.
    let made_at = head.content.branch_of.and_then(|m| {
        let shown = map.stand_in.get(&m).copied().unwrap_or(m);
        let on = map.groups.origin(m);
        let &(ti, at) = at_of.get(&shown)?;
        (map.groups.origin(shown) == on).then_some((ti, at, on))
    });
    if let Some((ti, at, on)) = made_at {
        return dock(ti, at, on, true);
    }
    // Made at a reply nothing followed: at the message above it.
    let &(ti, at) = at_of.get(&head.parent_id?)?;
    let above = &map.list[ti].nodes[..=at];
    let msg = above.iter().rfind(|&&i| nodes[i].role == Role::User)?;
    dock(ti, at + 1, map.groups.origin(nodes[*msg].id), false)
}

/// The docked branches (`content.docked`) that have a place, oldest first. One without a place
/// keeps its window.
pub(crate) fn docks(nodes: &[Node], index: &HashMap<NodeId, usize>, map: &Threads) -> Vec<Dock> {
    let at_of = places(nodes, &map.list);
    let mut out: Vec<Dock> = (map.list.iter())
        .map(|t| &nodes[index[&t.head]])
        .filter(|head| head.content.docked)
        .filter_map(|head| place(nodes, map, &at_of, head))
        .collect();
    out.sort_by_key(|d| d.head);
    out
}

/// Branch `head` could be docked now: the message it was made at is there.
pub fn can_dock(nodes: &[Node], head: NodeId) -> bool {
    let map = thread_map(nodes);
    let at_of = places(nodes, &map.list);
    let head = nodes.iter().find(|n| n.id == head);
    head.is_some_and(|h| place(nodes, &map, &at_of, h).is_some())
}

/// The docks of message `on`, oldest branch first.
pub(crate) fn docks_on(docks: &[Dock], on: NodeId) -> Vec<&Dock> {
    docks.iter().filter(|d| d.on == on).collect()
}

/// The branch shown in place at message `on`, of those docked on it now.
pub(crate) fn picked(
    docks: &[Dock],
    picks: &HashMap<NodeId, NodeId>,
    on: NodeId,
) -> Option<NodeId> {
    let head = *picks.get(&on)?;
    let there = docks.iter().any(|d| d.on == on && d.head == head);
    there.then_some(head)
}

/// The counter of the message the branches `on` are docked on: the chat's own line, then those
/// (ADR 0024: a retry is no version). `pick` is the branch shown in place, if any. `None`: one
/// version only. The caller names the branches.
pub(crate) fn pill(on: &[&Dock], pick: Option<NodeId>) -> Option<Attempts> {
    if on.is_empty() {
        return None;
    }
    let shown = pick.and_then(|h| on.iter().position(|d| d.head == h));
    Some(Attempts {
        index: shown.map_or(0, |p| p + 1),
        count: on.len() + 1,
        names: vec![],
    })
}

/// The branch that comes out when the counter of message `on` is dragged: the one it shows, on the
/// chat's own line the first.
pub fn pull_out(docks: &[Dock], picks: &HashMap<NodeId, NodeId>, on: NodeId) -> Option<NodeId> {
    let first = || docks_on(docks, on).first().map(|d| d.head);
    picked(docks, picks, on).or_else(first)
}

/// What the window of thread `head` shows: its own chain down to the first message a branch is
/// picked on, then that branch's in the same way. `seen` says which nodes of a thread are drawn (a
/// `/clear` hides the ones before it): nothing stands in place at a message that is not.
pub(crate) fn line(
    docks: &[Dock],
    threads: &[Thread],
    picks: &HashMap<NodeId, NodeId>,
    head: NodeId,
    seen: impl Fn(&Thread) -> Vec<usize>,
) -> Vec<Stretch> {
    let mut out = vec![];
    let mut at = Some((head, None));
    while let Some((head, instead_of)) = at.take() {
        let Some(t) = threads.iter().find(|t| t.head == head) else {
            break;
        };
        let mut nodes = seen(t);
        // The topmost: what is below it is not on screen.
        let next = (docks.iter())
            .filter(|d| d.owner == head && picks.get(&d.on) == Some(&d.head))
            .filter(|d| {
                // The message itself, or the reply the branch goes on from.
                let fork = if d.replaces { d.cut } else { d.cut - 1 };
                t.nodes.get(fork).is_some_and(|i| nodes.contains(i))
            })
            .min_by_key(|d| (d.cut, d.replaces));
        if let Some(d) = next {
            let kept = &t.nodes[..d.cut];
            nodes.retain(|i| kept.contains(i));
            at = Some((d.head, d.replaces.then_some(d.on)));
        }
        out.push(Stretch {
            head,
            nodes,
            instead_of,
        });
    }
    out
}

impl UiState {
    /// What branch `head` is called: the name it was given, else its first message.
    pub(crate) fn branch_name(&self, head: &Node) -> String {
        let given = self.titles.get(&TitleKey::Branch(head.id as WinId));
        let named = given.or(head.content.title.as_ref()).cloned();
        named.unwrap_or_else(|| match title_of(&head.content.text) {
            t if t.is_empty() => "New branch".into(),
            t => t,
        })
    }

    /// Flip the counters node `id` is behind, so that it is drawn (UX `reveal`): the branches it is
    /// in stand in place, and nothing stands in the place of what is around it in its own line.
    /// `line`: the line it is in, by its window id. True when something changed.
    pub(crate) fn reveal(&mut self, docks: &[Dock], line: NodeId) -> bool {
        let before = self.dock_pick.clone();
        self.dock_pick
            .retain(|on, _| !docks.iter().any(|d| d.owner == line && d.on == *on));
        let mut at = line;
        while let Some(d) = docks.iter().find(|d| d.head == at) {
            self.dock_pick
                .retain(|on, _| !docks.iter().any(|o| o.owner == d.owner && o.on == *on));
            self.dock_pick.insert(d.on, d.head);
            at = d.owner;
        }
        self.dock_pick != before
    }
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

    fn docked(nodes: &[Node]) -> (Threads, Vec<Dock>) {
        let index = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let map = thread_map(nodes);
        let d = docks(nodes, &index, &map);
        (map, d)
    }

    fn dock_of(d: &[Dock], head: NodeId) -> Dock {
        *d.iter().find(|d| d.head == head).expect("it is docked")
    }

    /// `nodes(true)` with branch 5 made at message 3, as the branch button makes it.
    fn at_message() -> Vec<Node> {
        let mut n = nodes(true);
        n[4].content.branch_of = Some(3);
        n
    }

    #[test]
    fn a_branch_that_is_not_docked_has_no_dock() {
        assert!(docked(&nodes(false)).1.is_empty());
    }

    #[test]
    fn a_branch_made_at_a_message_is_a_version_of_it() {
        let (_, d) = docked(&at_message());
        let five = dock_of(&d, 5);
        assert_eq!((five.owner, five.on, five.cut), (1, 3, 2));
        assert!(five.replaces);
    }

    /// The daemon names no message for it: there was none after the reply.
    #[test]
    fn a_branch_made_at_a_reply_sits_at_the_message_above_and_goes_on_below() {
        let (_, d) = docked(&nodes(true));
        let seven = dock_of(&d, 7);
        assert_eq!((seven.owner, seven.on, seven.cut), (1, 3, 4));
        assert!(!seven.replaces);
        // Messages that came after it move nothing.
        let five = dock_of(&d, 5);
        assert_eq!((five.on, five.cut, five.replaces), (1, 2, false));
    }

    /// Such a branch is a root of its own: nothing of the chat stays above it.
    #[test]
    fn a_branch_at_the_chats_first_message_is_a_version_of_it() {
        let mut n = nodes(true);
        let mut nine = node(9, None, Role::User, true);
        nine.content.branch_head = true;
        nine.content.branch_of = Some(1);
        n.push(nine);
        let nine = dock_of(&docked(&n).1, 9);
        assert_eq!((nine.owner, nine.on, nine.cut), (1, 1, 0));
        assert!(nine.replaces);
    }

    /// A retry of message 1 replaced message 3 with all that followed: branch 5 has nowhere to be
    /// docked, so it keeps its window. A retry of message 3 itself keeps its counter.
    #[test]
    fn a_branch_keeps_its_place_only_while_its_message_is_there() {
        let again = |of: NodeId, parent| {
            let mut n = at_message();
            n.iter_mut().find(|n| n.id == of).unwrap().content.replaced = true;
            let mut r = node(20, parent, Role::User, false);
            r.content.resend_of = Some(of);
            n.push(r);
            n
        };
        let n = again(1, None);
        assert!(docked(&n).1.is_empty() && !can_dock(&n, 5));
        let n = again(3, Some(2));
        let five = dock_of(&docked(&n).1, 5);
        assert_eq!((five.on, five.cut), (3, 2));
        assert!(can_dock(&n, 5) && !can_dock(&n, 1));
    }

    #[test]
    fn the_counter_counts_the_chats_line_then_its_docked_branches() {
        let (_, d) = docked(&at_message());
        let on = docks_on(&d, 3);
        let own = pill(&on, None).unwrap();
        assert_eq!((own.index, own.count), (0, 3));
        let seven = pill(&on, Some(7)).unwrap();
        assert_eq!((seven.index, seven.count), (2, 3));
        assert!(pill(&docks_on(&d, 1), None).is_none(), "no counter at 1/1");
    }

    #[test]
    fn the_counter_gives_the_branch_shown_and_on_the_own_line_the_first() {
        let (_, d) = docked(&at_message());
        let mut picks = HashMap::new();
        assert_eq!(pull_out(&d, &picks, 3), Some(5));
        picks.insert(3, 7);
        assert_eq!(pull_out(&d, &picks, 3), Some(7));
        assert_eq!(pull_out(&d, &picks, 1), None, "no counter there");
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

    fn counters(items: &[Item], i: usize) -> Vec<(usize, usize)> {
        let Item::User { attempts, .. } = &items[i] else {
            panic!("not a message of yours: {:?}", items[i])
        };
        attempts.iter().map(|a| (a.index + 1, a.count)).collect()
    }

    /// The node of each item of window 1, top to bottom.
    fn shown(d: &Derived) -> Vec<NodeId> {
        let n = thread_items(d, 1).len();
        (0..n)
            .filter_map(|i| d.node_of_item.get(&(1, i)).copied())
            .collect()
    }

    #[test]
    fn a_docked_branch_has_no_tile_and_its_message_counts_it() {
        let n = at_message();
        let d = derive(&live(&n), &UiState::default(), 0);
        let threads: Vec<WinId> = (d.scene.windows.iter())
            .filter(|w| w.kind == WinKind::Thread)
            .map(|w| w.id)
            .collect();
        assert_eq!(threads, [1], "no tile for a docked branch");
        // Ask 3 is the third item of the chat: its own line + 2 docked branches.
        let items = thread_items(&d, 1);
        assert_eq!(counters(items, 2), [(1, 3)]);
        let Item::User { attempts, .. } = &items[2] else {
            unreachable!()
        };
        let texts = [&n[4], &n[6]].map(|n| n.content.text.clone());
        assert_eq!(attempts[0].names, texts, "named by their first messages");
        // A selection inside a docked branch belongs to the chat window.
        assert_eq!(d.win_of_node[&6], 1);
        assert!(d.hidden.contains(&6));
    }

    /// The branch's own messages stand there, so every action names them, and the window goes on
    /// from the branch's end.
    #[test]
    fn a_picked_branch_shows_in_place_and_is_live_there() {
        let m = live(&at_message());
        let mut ui = UiState::default();
        ui.dock_pick.insert(3, 5);
        let d = derive(&m, &ui, 0);
        assert_eq!(shown(&d), [1, 2, 5, 6], "ask 5 in the place of ask 3");
        assert_eq!(counters(thread_items(&d, 1), 2), [(2, 3)]);
        assert_eq!(d.counters_of[&(1, 2)], [3], "the counter is message 3's");
        let w = d.daemon_window[&1];
        assert_eq!((w.tip, w.line, w.own_head), (6, 5, 1));
        assert_eq!(d.in_place, [(1, 5)].into());
        assert!(d.hidden.contains(&4) && !d.hidden.contains(&6));
        // One made at the reply goes on below it: the message stays, with its counter.
        ui.dock_pick.insert(3, 7);
        let d = derive(&m, &ui, 0);
        assert_eq!(shown(&d), [1, 2, 3, 4, 7, 8]);
        assert_eq!(counters(thread_items(&d, 1), 2), [(3, 3)]);
        assert_eq!(d.daemon_window[&1].tip, 8);
        // Not docked any more: the window shows its own line, whatever was picked.
        let mut n = at_message();
        (n[4].content.docked, n[6].content.docked) = (false, false);
        let d = derive(&live(&n), &ui, 0);
        assert_eq!(shown(&d), [1, 2, 3, 4]);
    }

    /// `at_message` with branch 9 made at branch 5's first message.
    fn nested() -> Vec<Node> {
        let mut n = at_message();
        let mut nine = node(9, Some(2), Role::User, true);
        nine.content.branch_head = true;
        nine.content.branch_of = Some(5);
        n.push(nine);
        n.push(node(10, Some(9), Role::Assistant, false));
        n
    }

    #[test]
    fn counters_nest_the_outer_one_first() {
        let m = live(&nested());
        let mut ui = UiState::default();
        ui.dock_pick.insert(3, 5);
        let d = derive(&m, &ui, 0);
        assert_eq!(shown(&d), [1, 2, 5, 6]);
        assert_eq!(counters(thread_items(&d, 1), 2), [(2, 3), (1, 2)]);
        assert_eq!(d.counters_of[&(1, 2)], [3, 5]);
        ui.dock_pick.insert(5, 9);
        let d = derive(&m, &ui, 0);
        assert_eq!(shown(&d), [1, 2, 9, 10]);
        assert_eq!(counters(thread_items(&d, 1), 2), [(2, 3), (2, 2)]);
        assert_eq!(d.daemon_window[&1].line, 9);
        assert_eq!(d.win_of_node[&10], 1, "drawn in the chat's window");
        // The outer one back on the own line: the inner one is not on screen.
        ui.dock_pick.remove(&3);
        let d = derive(&m, &ui, 0);
        assert_eq!(shown(&d), [1, 2, 3, 4]);
    }

    #[test]
    fn a_node_behind_counters_is_brought_on_screen() {
        let (_, d) = docked(&nested());
        let mut ui = UiState::default();
        assert!(ui.reveal(&d, 9));
        assert_eq!(ui.dock_pick, [(3, 5), (5, 9)].into());
        assert!(!ui.reveal(&d, 9), "it is there");
        assert!(ui.reveal(&d, 5));
        assert_eq!(ui.dock_pick, [(3, 5)].into());
        assert!(ui.reveal(&d, 1));
        assert!(ui.dock_pick.is_empty());
    }

    /// Nothing sent there yet: its text stands where the message was, and is not Claude's to see.
    #[test]
    fn an_unsent_branch_shows_the_text_of_its_box() {
        let mut n = at_message();
        n.truncate(5);
        n[4].status = NodeStatus::Draft;
        n[4].content.text.clear();
        let m = live(&n);
        let mut ui = UiState::default();
        ui.dock_pick.insert(3, 5);
        let said = |ui: &UiState| {
            let d = derive(&m, ui, 0);
            assert_eq!(shown(&d), [1, 2, 5]);
            let items = thread_items(&d, 1);
            assert_eq!(counters(items, 2), [(2, 2)]);
            let Item::User { blocks, unsent, .. } = &items[2] else {
                panic!("a message")
            };
            assert!(*unsent);
            blocks.clone()
        };
        let text = |t: &str| crate::canvas::scene::Blocks::from(crate::markdown::parse(t, false));
        assert_eq!(said(&ui), text("text 3"), "the message it was made at");
        ui.unsent.insert(5, "another way".into());
        assert_eq!(said(&ui), text("another way"));
    }
}
