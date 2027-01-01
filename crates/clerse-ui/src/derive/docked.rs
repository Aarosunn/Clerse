use super::*;
use clerse_theme::components::Attempts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dock {
    pub head: NodeId,
    pub owner: NodeId,
    pub cut: usize,
    pub on: NodeId,
    pub replaces: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stretch {
    pub head: NodeId,
    pub nodes: Vec<usize>,
    pub cleared: Vec<usize>,
    pub instead_of: Option<NodeId>,
}

type Places = HashMap<NodeId, (usize, usize)>;

fn places(nodes: &[Node], threads: &[Thread]) -> Places {
    let mut out = HashMap::new();
    for (ti, t) in threads.iter().enumerate() {
        out.extend((t.nodes.iter().enumerate()).map(|(p, &i)| (nodes[i].id, (ti, p))));
    }
    out
}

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
    let made_at = head.content.branch_of.and_then(|m| {
        let shown = map.stand_in.get(&m).copied().unwrap_or(m);
        let on = map.groups.origin(m);
        let &(ti, at) = at_of.get(&shown)?;
        let drawn = written(&nodes[map.list[ti].nodes[at]]);
        (drawn && map.groups.origin(shown) == on).then_some((ti, at, on))
    });
    if let Some((ti, at, on)) = made_at {
        return dock(ti, at, on, true);
    }
    let &(ti, at) = at_of.get(&head.parent_id?)?;
    let above = &map.list[ti].nodes[..=at];
    let msg = above.iter().rfind(|&&i| written(&nodes[i]))?;
    dock(ti, at + 1, map.groups.origin(nodes[*msg].id), false)
}

pub(crate) fn docks(nodes: &[Node], index: &IdMap<NodeId, usize>, map: &Threads) -> Vec<Dock> {
    let heads = map.list.iter().map(|t| &nodes[index[&t.head]]);
    let heads: Vec<&Node> = heads.filter(|head| head.content.docked).collect();
    if heads.is_empty() {
        return vec![];
    }
    let at_of = places(nodes, &map.list);
    let mut out: Vec<Dock> = (heads.into_iter())
        .filter_map(|head| place(nodes, map, &at_of, head))
        .collect();
    out.sort_by_key(|d| d.head);
    out
}

pub fn can_dock(nodes: &[Node], head: NodeId) -> bool {
    let map = thread_map(nodes);
    let at_of = places(nodes, &map.list);
    let head = nodes.iter().find(|n| n.id == head);
    head.is_some_and(|h| place(nodes, &map, &at_of, h).is_some())
}

pub(crate) fn docks_on(docks: &[Dock], on: NodeId) -> Vec<&Dock> {
    docks.iter().filter(|d| d.on == on).collect()
}

pub(crate) fn picked(
    docks: &[Dock],
    picks: &HashMap<NodeId, NodeId>,
    on: NodeId,
) -> Option<NodeId> {
    let head = *picks.get(&on)?;
    let there = docks.iter().any(|d| d.on == on && d.head == head);
    there.then_some(head)
}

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

pub fn pull_out(docks: &[Dock], picks: &HashMap<NodeId, NodeId>, on: NodeId) -> Option<NodeId> {
    let first = || docks_on(docks, on).first().map(|d| d.head);
    picked(docks, picks, on).or_else(first)
}

pub(crate) fn line(
    docks: &[Dock],
    threads: &[Thread],
    picks: &HashMap<NodeId, NodeId>,
    head: NodeId,
    seen_and_cleared: impl Fn(&Thread) -> (Vec<usize>, Vec<usize>),
) -> Vec<Stretch> {
    let mut out = vec![];
    let mut at = Some((head, None));
    while let Some((head, instead_of)) = at.take() {
        let Some(t) = threads.iter().find(|t| t.head == head) else {
            break;
        };
        let (mut nodes, cleared) = seen_and_cleared(t);
        let next = (docks.iter())
            .filter(|d| d.owner == head && picks.get(&d.on) == Some(&d.head))
            .filter(|d| {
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
            cleared,
            instead_of,
        });
    }
    out
}

pub(crate) fn branch_name(head: &Node) -> String {
    (head.content.title.clone()).unwrap_or_else(|| match title_of(&head.content.text) {
        t if t.is_empty() => "New branch".into(),
        t => t,
    })
}

impl UiState {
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
            created_at: 0,
        }
    }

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

    #[test]
    fn a_branch_made_at_a_reply_sits_at_the_message_above_and_goes_on_below() {
        let (_, d) = docked(&nodes(true));
        let seven = dock_of(&d, 7);
        assert_eq!((seven.owner, seven.on, seven.cut), (1, 3, 4));
        assert!(!seven.replaces);
        let five = dock_of(&d, 5);
        assert_eq!((five.on, five.cut, five.replaces), (1, 2, false));
    }

    #[test]
    fn a_branch_made_at_a_note_of_clerse_sits_at_the_message_above() {
        let mut n = at_message();
        n[2].content.written_by = Some(clerse_protocol::WrittenBy {
            writer: clerse_protocol::Writer::Clerse,
            chat: None,
            reply: None,
        });
        let five = dock_of(&docked(&n).1, 5);
        assert_eq!((five.owner, five.on, five.cut), (1, 1, 2));
        assert!(!five.replaces);
        let d = derive(&live(&n), &UiState::default(), 0);
        assert_eq!(counters(thread_items(&d, 1), 0), [(1, 3)]);
    }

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
        let items = thread_items(&d, 1);
        assert_eq!(counters(items, 2), [(1, 3)]);
        let Item::User { attempts, .. } = &items[2] else {
            unreachable!()
        };
        let texts = [&n[4], &n[6]].map(|n| n.content.text.clone());
        assert_eq!(attempts[0].names, texts, "named by their first messages");
        assert_eq!(d.win_of_node[&6], 1);
        assert!(d.hidden.contains(&6));
    }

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
        ui.dock_pick.insert(3, 7);
        let d = derive(&m, &ui, 0);
        assert_eq!(shown(&d), [1, 2, 3, 4, 7, 8]);
        assert_eq!(counters(thread_items(&d, 1), 2), [(3, 3)]);
        assert_eq!(d.daemon_window[&1].tip, 8);
        let mut n = at_message();
        (n[4].content.docked, n[6].content.docked) = (false, false);
        let d = derive(&live(&n), &ui, 0);
        assert_eq!(shown(&d), [1, 2, 3, 4]);
    }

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

    fn only_a_picture(n: &mut Node) -> clerse_protocol::AttachmentRef {
        let picture = clerse_protocol::AttachmentRef {
            id: 70 + n.id,
            kind: clerse_protocol::AttachmentKind::Image,
            name: "Image 1".into(),
            media_type: Some("image/png".into()),
            size: 8,
            view_id: None,
        };
        n.content.text.clear();
        n.content.attachments = vec![picture.clone()];
        picture
    }

    #[test]
    fn a_message_of_only_a_picture_is_shown_with_it() {
        let mut n = nodes(false);
        n.truncate(4);
        let picture = only_a_picture(&mut n[2]);
        let d = derive(&live(&n), &UiState::default(), 0);
        assert_eq!(shown(&d), [1, 2, 3, 4]);
        let Item::User {
            blocks,
            files,
            unsent,
            ..
        } = &thread_items(&d, 1)[2]
        else {
            panic!("a message")
        };
        assert_eq!(
            (blocks.len(), &files[..], *unsent),
            (0, &[picture][..], false)
        );
        n[2].content.attachments.clear();
        let d = derive(&live(&n), &UiState::default(), 0);
        assert_eq!(shown(&d), [1, 2, 4], "nothing in it");
    }

    #[test]
    fn a_picked_branch_that_starts_with_only_a_picture_is_a_sent_message() {
        let mut n = at_message();
        let picture = only_a_picture(&mut n[4]);
        let mut ui = UiState::default();
        ui.dock_pick.insert(3, 5);
        for files in [vec![picture], vec![]] {
            n[4].content.attachments.clone_from(&files);
            let d = derive(&live(&n), &ui, 0);
            assert_eq!(shown(&d), [1, 2, 5, 6]);
            let items = thread_items(&d, 1);
            assert_eq!(counters(items, 2), [(2, 3)]);
            let Item::User {
                blocks,
                files: drawn,
                unsent,
                ..
            } = &items[2]
            else {
                panic!("a message")
            };
            assert_eq!((blocks.len(), drawn, *unsent), (0, &files, false));
        }
    }
}
