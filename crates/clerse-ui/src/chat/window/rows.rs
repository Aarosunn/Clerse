use super::*;
use crate::state::{IdMap, Stoppable};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowId {
    pub node: i64,
    pub kind: RowKind,
    pub n: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum RowKind {
    User = 0,
    Reply = 1,
    Tools = 2,
    Output = 3,
    Permission = 4,
    Question = 5,
    Other = 6,
    Repos = 7,
    Helper = 8,
    Command = 9,
    SameFile = 10,
}

impl RowId {
    pub const fn new(node: i64, kind: RowKind, n: usize) -> Self {
        RowId { node, kind, n }
    }
}

impl std::fmt::Display for RowId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}-{}", self.node, self.kind as u8, self.n)
    }
}

pub(super) fn element_id(row: RowId) -> gpui::ElementId {
    let name = (row.node as u64) << 24 | u64::from(row.kind as u8) << 20 | row.n as u64;
    gpui::ElementId::NamedInteger("msg".into(), name)
}

const NO_MESSAGE: i64 = 0;

pub(crate) fn row_ids(items: &[Item], nodes: &[Option<clerse_protocol::NodeId>]) -> Vec<RowId> {
    let mut seen: IdMap<(i64, RowKind), usize> = IdMap::default();
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            if let Item::Output { n, .. } = it {
                return RowId::new(*n as i64, RowKind::Output, 0);
            }
            if let Item::Repos { since, change, .. } = it {
                return RowId::new(*since, RowKind::Repos, *change as usize);
            }
            if let Item::Silent { what, .. } = it {
                return match *what {
                    Stoppable::Agent(id) => RowId::new(id, RowKind::Helper, 0),
                    Stoppable::Shell(id) => RowId::new(id, RowKind::Command, 0),
                };
            }
            let node = nodes.get(i).copied().flatten().unwrap_or(match it {
                Item::Permission(_) | Item::Folder { .. } => NO_MESSAGE,
                _ => -(i as i64) - 1,
            });
            let kind = match it {
                Item::User { .. } => RowKind::User,
                Item::Assistant { .. } => RowKind::Reply,
                Item::Tool(_) | Item::ToolGroup(_) | Item::ToolsFolded(_) => RowKind::Tools,
                Item::Permission(_) => RowKind::Permission,
                Item::Question { .. } => RowKind::Question,
                Item::SameFile(_) => RowKind::SameFile,
                _ => RowKind::Other,
            };
            let n = seen.entry((node, kind)).or_default();
            *n += 1;
            RowId::new(node, kind, *n - 1)
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) struct Beside<'a> {
    pub nodes: &'a [Option<clerse_protocol::NodeId>],
    pub lasting: &'a [Option<clerse_protocol::NodeId>],
    pub metas: &'a [ReplyMeta],
    pub times: &'a [TurnTime],
}

struct Source {
    win: Rc<Win>,
    nodes: Vec<Option<clerse_protocol::NodeId>>,
    lasting: Vec<Option<clerse_protocol::NodeId>>,
    metas: Vec<ReplyMeta>,
    times: Vec<TurnTime>,
}

impl Source {
    fn beside(&self) -> Beside<'_> {
        Beside {
            nodes: &self.nodes,
            lasting: &self.lasting,
            metas: &self.metas,
            times: &self.times,
        }
    }

    fn is(&self, win: &Rc<Win>, b: Beside) -> bool {
        Rc::ptr_eq(&self.win, win)
            && self.nodes == b.nodes
            && self.lasting == b.lasting
            && self.metas == b.metas
            && self.times == b.times
    }
}

#[derive(PartialEq)]
struct Content<'a> {
    item: &'a Item,
    before: Option<std::mem::Discriminant<Item>>,
    meta: ReplyMeta,
    time: Option<&'a TurnTime>,
}

fn content<'a>(items: &'a [Item], i: usize, b: Beside<'a>) -> Content<'a> {
    let item = &items[i];
    Content {
        item,
        before: i.checked_sub(1).map(|p| std::mem::discriminant(&items[p])),
        meta: b.metas.get(i).copied().unwrap_or_default(),
        time: time_of(b.times, i),
    }
}

pub(super) fn time_of(times: &[TurnTime], i: usize) -> Option<&TurnTime> {
    let at = times.binary_search_by_key(&i, |t| t.item).ok()?;
    Some(&times[at])
}

pub(super) fn items_of(win: &Win) -> &[Item] {
    match &win.body {
        Body::Thread { items, .. } => items,
        _ => &[],
    }
}

#[derive(Default)]
pub(super) struct RowList {
    ids: Vec<RowId>,
    lasting: Vec<RowId>,
    versions: Vec<u64>,
    source: Option<Source>,
    newest: u64,
}

impl RowList {
    pub(super) fn update(&mut self, win: &Rc<Win>, b: Beside) -> bool {
        if self.source.as_ref().is_some_and(|s| s.is(win, b)) {
            return false;
        }
        let items = items_of(win);
        let ids = row_ids(items, b.nodes);
        let was: std::cell::OnceCell<IdMap<RowId, usize>> = Default::default();
        let was = |i: usize, id: &RowId| {
            if self.ids.get(i) == Some(id) {
                return Some(i);
            }
            let was = was.get_or_init(|| (self.ids.iter().copied()).zip(0..).collect());
            was.get(id).copied()
        };
        let mut newest = self.newest;
        let versions = (ids.iter().enumerate())
            .map(|(i, id)| {
                let kept = self.source.as_ref().zip(was(i, id)).filter(|(s, at)| {
                    content(items_of(&s.win), *at, s.beside()) == content(items, i, b)
                });
                match kept {
                    Some((_, at)) => self.versions[at],
                    None => {
                        newest += 1;
                        newest
                    }
                }
            })
            .collect();
        self.newest = newest;
        self.ids = ids;
        self.lasting = row_ids(items, b.lasting);
        self.versions = versions;
        self.source = Some(Source {
            win: win.clone(),
            nodes: b.nodes.to_vec(),
            lasting: b.lasting.to_vec(),
            metas: b.metas.to_vec(),
            times: b.times.to_vec(),
        });
        true
    }

    pub(super) fn ids(&self) -> &[RowId] {
        &self.ids
    }

    pub(super) fn lasting(&self) -> &[RowId] {
        &self.lasting
    }

    pub(super) fn versions(&self) -> &[u64] {
        &self.versions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(items: Vec<Item>) -> Rc<Win> {
        let base = crate::fixtures::load("canvas-1").unwrap().windows[0].clone();
        Rc::new(Win {
            body: Body::Thread {
                items: items.into(),
                composer: Composer::Compact {
                    placeholder: String::new(),
                },
            },
            ..base
        })
    }

    fn say(t: &str) -> Vec<clerse_theme::components::Block> {
        crate::markdown::paragraph(vec![crate::canvas::scene::Span::plain(t)])
    }

    const NONE: Beside = Beside {
        nodes: &[],
        lasting: &[],
        metas: &[],
        times: &[],
    };

    #[test]
    fn a_row_keeps_the_element_id_it_had_as_a_tuple() {
        let id = element_id(RowId::new(3, RowKind::Reply, 2));
        let want = gpui::ElementId::NamedInteger("msg".into(), 3 << 24 | 1 << 20 | 2);
        assert_eq!(id, want);
        let output = row_ids(
            &[Item::Output {
                n: 9,
                line: "".into(),
            }],
            &[],
        );
        assert_eq!(output, [RowId::new(9, RowKind::Output, 0)]);
    }

    #[test]
    fn a_line_about_repos_keeps_its_id_when_a_message_comes_after_it() {
        use crate::canvas::scene::RepoChange;
        let line = |change| Item::Repos {
            since: 1,
            change,
            words: String::new(),
        };
        let both = || vec![line(RepoChange::Added), line(RepoChange::Removed)];
        let before = row_ids(&both(), &[None, None]);
        let sent = [both(), vec![Item::user(vec![])]].concat();
        let after = row_ids(&sent, &[None, None, Some(3)]);
        assert_eq!(before[..], after[..2]);
        assert_eq!(after.iter().collect::<HashSet<_>>().len(), 3);
        let window = [vec![Item::user(vec![])], both()].concat();
        let moved = row_ids(&window, &[Some(1), None, None]);
        assert_eq!(before[..], moved[1..]);
    }

    #[test]
    fn a_card_of_no_message_keeps_its_id_when_rows_come_above_it() {
        let folder = || Item::Folder {
            card: std::sync::Arc::new(crate::canvas::scene::FolderCard {
                driver: clerse_protocol::Driver::Claude,
                path: "/w".into(),
                title: "".into(),
                shown_path: "".into(),
                parts: vec![],
                question: "".into(),
                seen: "".into(),
            }),
            note: String::new(),
            can_wait: false,
        };
        let cards = || {
            vec![
                folder(),
                crate::fixtures::perm_card(),
                crate::fixtures::perm_card(),
            ]
        };
        let alone = row_ids(&cards(), &[None, None, None]);
        assert_eq!(alone.iter().collect::<HashSet<_>>().len(), 3);
        let grown = [vec![Item::user(vec![]), Item::Stopped(None)], cards()].concat();
        let below = row_ids(&grown, &[Some(1), None, None, None, None]);
        assert_eq!(alone[..], below[2..]);
        assert_eq!(below.iter().collect::<HashSet<_>>().len(), 5);
    }

    #[test]
    fn ids_survive_folding_tool_lines() {
        let reply = || Item::reply(Vec::<crate::canvas::scene::Block>::new(), vec![], false);
        let tool = || Item::ToolsFolded(vec![]);
        let open = vec![Item::user(vec![]), tool(), reply(), tool()];
        let folded = vec![Item::user(vec![]), reply(), tool()];
        let a = row_ids(&open, &[Some(1), Some(1), Some(1), Some(1)]);
        let b = row_ids(&folded, &[Some(1), Some(1), Some(1)]);
        assert_eq!(a[2], b[1], "the reply keeps its id");
        assert_eq!(a[0], b[0]);
        let stopped = || Item::Stopped(None);
        let apart = row_ids(&[tool(), tool(), stopped()], &[Some(1); 3]);
        let one = row_ids(&[tool(), stopped()], &[Some(1); 2]);
        assert_eq!(apart[2], one[1]);
        assert_ne!(apart[1], one[1]);
        let c = row_ids(&open, &[]);
        assert_eq!(c.iter().collect::<HashSet<_>>().len(), 4);
    }

    #[test]
    fn a_streaming_reply_changes_its_own_version_only() {
        let nodes = [Some(1), Some(2)];
        let b = Beside {
            nodes: &nodes,
            ..NONE
        };
        let turn = |said: &str| {
            win(vec![
                Item::user(say("hi")),
                Item::reply(say(said), vec![], true),
            ])
        };
        let mut l = RowList::default();
        let first = turn("a");
        assert!(l.update(&first, b));
        let was = l.versions().to_vec();
        assert!(!l.update(&first, b), "the same window: nothing to do");
        assert!(l.update(&turn("a b"), b));
        assert_eq!(l.versions()[0], was[0], "your message is as it was");
        assert!(l.versions()[1] > was[1]);
        let now = l.versions().to_vec();
        assert!(l.update(&turn("a b"), b));
        assert_eq!(l.versions(), now);
        l.update(&turn("a"), b);
        assert!(l.versions()[1] > now[1]);
    }

    #[test]
    fn what_stands_beside_a_row_counts_as_its_content() {
        let nodes = [Some(1), Some(2)];
        let w = win(vec![
            Item::user(say("hi")),
            Item::reply(say("hello"), vec![], false),
        ]);
        let b = Beside {
            nodes: &nodes,
            ..NONE
        };
        let mut l = RowList::default();
        l.update(&w, b);
        let mut was = l.versions().to_vec();
        let mut only_the_reply = |l: &RowList, what: &str| {
            assert_eq!(l.versions()[0], was[0], "{what}");
            assert_ne!(l.versions()[1], was[1], "{what}");
            was = l.versions().to_vec();
        };
        let hidden = ReplyMeta {
            hidden: true,
            ..Default::default()
        };
        let metas = [ReplyMeta::default(), hidden];
        let b = Beside { metas: &metas, ..b };
        l.update(&w, b);
        only_the_reply(&l, "hidden");
        let times = [TurnTime {
            item: 1,
            node: 2,
            ms: 4_000,
            ended_ms: 0,
        }];
        let b = Beside { times: &times, ..b };
        l.update(&w, b);
        only_the_reply(&l, "its turn time");
        let more = win(vec![
            Item::user(say("hi")),
            Item::reply(say("hello"), vec![], false),
            Item::Stopped(None),
        ]);
        l.update(&more, b);
        assert_eq!(l.versions()[..2], was, "a row after it changes nothing");
    }
}
