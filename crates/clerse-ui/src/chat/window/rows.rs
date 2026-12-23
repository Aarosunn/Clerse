//! A window's rows as a list the renderer can take one at a time: every row has a stable id and a
//! content version.
//!
//! - `id` names the same message, reply or tool line for as long as it is in the thread, wherever
//!   it stands (folding tool lines and new turns shift the indices).
//! - `version` is a number that is new whenever something `ThreadWindow::item` reads from the
//!   scene about that row changed: the item itself, what stands before it, whether it is the last,
//!   its reply state, its turn time, its line anchor, its hidden Views. No two contents of a
//!   window ever share a version, so `(id, version)` is a cache key.
//!
//! So a renderer can keep built rows: walk the ids near the view (`heights::Plan` names them),
//! reuse what it kept under `(id, version)`, build the rest, drop ids no longer listed. Two things
//! are not in the version, because they are not the row's content:
//! - what every row shares: `heights::Basis` (zoom, width, type size). A new
//!   width or type size drops all; another zoom keeps the heights, scaled.
//! - passing state, which few rows have at a time: hover and its buttons, the j / k mark, the copy
//!   tick, an open editor, the flash after a jump, a reply being revealed, a row arriving or
//!   leaving (`hold`), a permission card's reason box. A row in such a state is built every frame.
//!
//! Heights use it now: a height is good for the version it was taken at (`list`).

use super::*;
use crate::state::IdMap;

/// (node id, or `-(index + 1)` without one, or the number of a line of output; kind tag; nth item of
/// that kind in the node).
pub type RowId = (i64, u8, usize);

/// The row's name among the elements: a press and its release are one click for as long as the row is in
/// the thread, wherever it stands by then.
pub(super) fn element_id((node, kind, n): RowId) -> gpui::ElementId {
    let name = (node as u64) << 24 | u64::from(kind) << 20 | n as u64;
    gpui::ElementId::NamedInteger("msg".into(), name)
}

/// Stable identity per item: the same reply keeps its id when tool lines fold or unfold.
pub(crate) fn row_ids(items: &[Item], nodes: &[Option<clerse_protocol::NodeId>]) -> Vec<RowId> {
    let mut seen: IdMap<(i64, u8), usize> = IdMap::default();
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            // A line of output keeps its number while older ones go.
            if let Item::Output { n, .. } = it {
                return (*n as i64, 3, 0);
            }
            let node = nodes.get(i).copied().flatten().unwrap_or(-(i as i64) - 1);
            let tag = match it {
                Item::User { .. } => 0,
                Item::Assistant { .. } => 1,
                Item::Tool(_) | Item::ToolGroup(_) | Item::ToolsFolded(_) => 2,
                Item::Permission(_) => 4,
                Item::Question { .. } => 5,
                _ => 6,
            };
            let n = seen.entry((node, tag)).or_default();
            *n += 1;
            (node, tag, *n - 1)
        })
        .collect()
}

/// What the window knows about its rows besides the items.
#[derive(Clone, Copy)]
pub(super) struct Beside<'a> {
    pub nodes: &'a [Option<clerse_protocol::NodeId>],
    pub metas: &'a [ReplyMeta],
    pub times: &'a [TurnTime],
    pub anchored: &'a [usize],
    pub closed: &'a [WinId],
}

/// The scene state the rows were last listed from.
struct Source {
    win: Rc<Win>,
    nodes: Vec<Option<clerse_protocol::NodeId>>,
    metas: Vec<ReplyMeta>,
    times: Vec<TurnTime>,
    anchored: Vec<usize>,
    closed: Vec<WinId>,
}

impl Source {
    fn beside(&self) -> Beside<'_> {
        Beside {
            nodes: &self.nodes,
            metas: &self.metas,
            times: &self.times,
            anchored: &self.anchored,
            closed: &self.closed,
        }
    }

    fn is(&self, win: &Rc<Win>, b: Beside) -> bool {
        Rc::ptr_eq(&self.win, win)
            && self.nodes == b.nodes
            && self.metas == b.metas
            && self.times == b.times
            && self.anchored == b.anchored
            && self.closed == b.closed
    }
}

/// Everything one row is drawn from (see the module doc).
#[derive(PartialEq)]
struct Content<'a> {
    item: &'a Item,
    /// A reply's tool line keeps room above it, a hidden reply's line moves up to a bubble.
    before: Option<std::mem::Discriminant<Item>>,
    /// The last row makes room for its margin icons.
    last: bool,
    meta: ReplyMeta,
    time: Option<&'a TurnTime>,
    anchored: bool,
    closed: Vec<WinId>,
}

fn content<'a>(items: &'a [Item], i: usize, b: Beside<'a>) -> Content<'a> {
    let item = &items[i];
    let closed = match item {
        Item::Assistant { attachments, .. } if !b.closed.is_empty() => (attachments.iter())
            .filter_map(|a| a.opens.filter(|t| b.closed.contains(t)))
            .collect(),
        _ => vec![],
    };
    Content {
        item,
        before: i.checked_sub(1).map(|p| std::mem::discriminant(&items[p])),
        last: i + 1 == items.len(),
        meta: b.metas.get(i).copied().unwrap_or_default(),
        time: time_of(b.times, i),
        anchored: b.anchored.contains(&i),
        closed,
    }
}

/// The turn time under item `i`; `times` go from top to bottom.
pub(super) fn time_of(times: &[TurnTime], i: usize) -> Option<&TurnTime> {
    let at = times.binary_search_by_key(&i, |t| t.item).ok()?;
    Some(&times[at])
}

fn items_of(win: &Win) -> &[Item] {
    match &win.body {
        Body::Thread { items, .. } => items,
        _ => &[],
    }
}

/// The rows of one window, top to bottom.
#[derive(Default)]
pub(super) struct RowList {
    ids: Vec<RowId>,
    /// Parallel to `ids`.
    versions: Vec<u64>,
    source: Option<Source>,
    /// The newest version given out.
    newest: u64,
}

impl RowList {
    /// List the rows of `win` as they are now. True when anything about them changed; nothing is
    /// compared or allocated while the scene handed over the same window and state.
    pub fn update(&mut self, win: &Rc<Win>, b: Beside) -> bool {
        if self.source.as_ref().is_some_and(|s| s.is(win, b)) {
            return false;
        }
        let items = items_of(win);
        let ids = row_ids(items, b.nodes);
        // Most rows stand where they stood: the others are looked for.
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
        self.versions = versions;
        self.source = Some(Source {
            win: win.clone(),
            nodes: b.nodes.to_vec(),
            metas: b.metas.to_vec(),
            times: b.times.to_vec(),
            anchored: b.anchored.to_vec(),
            closed: b.closed.to_vec(),
        });
        true
    }

    /// The rows' ids, top to bottom.
    pub fn ids(&self) -> &[RowId] {
        &self.ids
    }

    /// Each row's content version, parallel to [`Self::ids`].
    pub fn versions(&self) -> &[u64] {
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
        crate::markdown::paragraph(vec![Span::plain(t)])
    }

    const NONE: Beside = Beside {
        nodes: &[],
        metas: &[],
        times: &[],
        anchored: &[],
        closed: &[],
    };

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
        // So does what else stands among the tool lines.
        let stopped = || Item::Stopped(None);
        let apart = row_ids(&[tool(), tool(), stopped()], &[Some(1); 3]);
        let one = row_ids(&[tool(), stopped()], &[Some(1); 2]);
        assert_eq!(apart[2], one[1]);
        assert_ne!(apart[1], one[1]);
        // Without node ids (fixtures) each index is its own id.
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
        // An equal thread in a new allocation keeps every version.
        let now = l.versions().to_vec();
        assert!(l.update(&turn("a b"), b));
        assert_eq!(l.versions(), now);
        // Back to the first text: new again, a version never stands for two contents.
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
            text: "4s".into(),
            ended_ms: 0,
        }];
        let b = Beside { times: &times, ..b };
        l.update(&w, b);
        only_the_reply(&l, "its turn time");
        let b = Beside {
            anchored: &[1],
            ..b
        };
        l.update(&w, b);
        only_the_reply(&l, "a branch line leaves from it");
        // A row after it: it is no longer the last.
        let more = win(vec![
            Item::user(say("hi")),
            Item::reply(say("hello"), vec![], false),
            Item::Stopped(None),
        ]);
        l.update(&more, b);
        only_the_reply(&l, "no longer last");
    }
}
