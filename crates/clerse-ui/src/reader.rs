//! What the Reader view shows (reading-1, reading-2). Pure data, no gpui; coordinates are CSS px
//! of the 1600x1000 screen, measured from the mockups. Reuses `scene` types where they fit.

use std::collections::HashMap;

use clerse_protocol::NodeId;

use crate::derive::{UiState, attachment_win, derive};
use crate::scene::{
    Body, Composer, Crumb, DiffLine, Dot, Item, Rect, StackId, TabStatus, WinId, WinKind,
};
use crate::state::Model;

/// Gap between stacked side items (measured: 16 px in both mockups).
pub const SIDE_GAP: f32 = 16.0;

/// Which view the rail switch shows as active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailView {
    Canvas,
    Reader,
}

/// Kind of a side item and of a margin icon. (`scene::WinKind` has no Btw or Diagram.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideKind {
    Pdf,
    /// A file Claude read (live: the `Read` tool).
    File,
    Files,
    /// "btw" side chat.
    Btw,
    Note,
    Diff,
    Terminal,
    Diagram,
}

/// Small icon in the message margin. `open` = drawn lit: its side item is the open one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarginIcon {
    pub kind: SideKind,
    pub open: bool,
    /// Centre y of the icon, screen px (x is `ThreadPane::margin_x`).
    pub y: f32,
}

/// One message in the centre column.
#[derive(Debug, Clone, PartialEq)]
pub struct ReaderItem {
    /// `Item::Assistant::attachments` stays empty; the icons live in `icons`.
    pub item: Item,
    /// The node this message belongs to (live). Keys UI state that must survive index shifts.
    pub node: Option<clerse_protocol::NodeId>,
    /// Measured text/bubble rect; its `y` is the anchor side items line up with.
    pub rect: Rect,
    pub icons: Vec<MarginIcon>,
}

/// The row under the tab: "main  started yesterday  4 files changed  ● Waiting on you".
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadMeta {
    pub branch: String,
    pub started: String,
    pub files_changed: String,
    pub dot: Dot,
    pub status: String,
}

/// Glyph in the tab row, right of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    /// Two linked boxes (the canvas glyph).
    Canvas,
    /// Diagonal expand arrows.
    Expand,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowControl {
    pub kind: ControlKind,
    /// Centre.
    pub x: f32,
    pub y: f32,
}

/// The centre thread.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadPane {
    pub title: String,
    /// The solid folder tab holding the title.
    pub tab: Rect,
    /// The body below the tab.
    pub rect: Rect,
    /// Centre y of the meta row.
    pub meta_y: f32,
    pub meta: ThreadMeta,
    pub controls: Vec<WindowControl>,
    pub items: Vec<ReaderItem>,
    /// Centre x of the margin icons.
    pub margin_x: f32,
    pub composer: Composer,
    pub composer_rect: Rect,
}

/// "e narrow".
#[derive(Debug, Clone, PartialEq)]
pub struct KeyHint {
    pub key: String,
    pub label: String,
}

/// Scrollbar thumb: 4 px wide at `x`, from `y` for `h`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thumb {
    pub x: f32,
    pub y: f32,
    pub h: f32,
}

/// "Changes  3 files, +138 −8" above a run of items (reading-2).
#[derive(Debug, Clone, PartialEq)]
pub struct GroupLabel {
    pub label: String,
    pub detail: String,
    /// Left x and centre y, screen px.
    pub x: f32,
    pub y: f32,
}

/// Items between two group labels. reading-1 has one group without a label.
#[derive(Debug, Clone, PartialEq)]
pub struct SideGroup {
    pub label: Option<GroupLabel>,
    pub items: Vec<SideItem>,
}

/// A scrollable column beside the thread.
#[derive(Debug, Clone, PartialEq)]
pub struct SideColumn {
    /// Drawn at `rect.x + 6`, centre y 113.
    pub label: String,
    /// The number after the label. May exceed what is visible (reading-2 right: 9 shown as 7).
    pub count: u32,
    pub hint: Option<KeyHint>,
    pub rect: Rect,
    /// Both mockups are scrolled to the top.
    pub scroll: f32,
    /// Derived from the measured thumb: `rect.h * track / thumb.h` (track 148..950).
    pub content_h: f32,
    pub thumb: Thumb,
    pub groups: Vec<SideGroup>,
}

/// One bubble in a btw chat.
#[derive(Debug, Clone, PartialEq)]
pub struct Bubble {
    pub from_user: bool,
    pub text: String,
}

/// Style of a terminal span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermStyle {
    Dim,
    Normal,
    Bright,
    /// Green "ok" / exit code.
    Ok,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TermSpan {
    pub text: String,
    pub style: TermStyle,
}

/// "exit 0 · 0.84 s · turn 2" and the Rerun button.
#[derive(Debug, Clone, PartialEq)]
pub struct TermFooter {
    pub exit: i32,
    pub took: String,
    pub turn: String,
    pub action: String,
}

/// A row of one diff column: a code line or an italic section label ("fn decide").
#[derive(Debug, Clone, PartialEq)]
pub enum DiffRow {
    Line(DiffLine),
    Section(String),
}

/// Hunk row above a diff: "Hunk 1 of 3", jump chips and the `[` `]` keycaps.
#[derive(Debug, Clone, PartialEq)]
pub struct HunkNav {
    pub current: String,
    pub chips: Vec<String>,
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SideBody {
    /// Folded, or a stack tab behind the front one.
    Hidden,
    Chat {
        bubbles: Vec<Bubble>,
        placeholder: String,
    },
    Note(String),
    Diff {
        nav: Option<HunkNav>,
        before: Vec<DiffRow>,
        after: Vec<DiffRow>,
    },
    Terminal {
        lines: Vec<Vec<TermSpan>>,
        footer: TermFooter,
    },
    /// Live command output or file text: what is known, no exit code or timing (SPEC §7.7).
    Output {
        lines: Vec<Vec<TermSpan>>,
        /// "ok" / "failed" once the tool finished.
        footer: Option<String>,
    },
    /// Only the labels that are visible.
    Diagram {
        labels: Vec<String>,
    },
}

/// One entry in a side column.
#[derive(Debug, Clone, PartialEq)]
pub struct SideItem {
    pub kind: SideKind,
    pub title: String,
    /// "p. 4", "+24 −3", "not in context", "needs approval", "made by Claude".
    pub meta: Option<String>,
    pub dot: Dot,
    pub open: bool,
    /// Whole item (tab and body), as visible; stack members share the stack's rect.
    pub rect: Rect,
    /// Index into `ThreadPane::items` it sits level with; None for context items.
    pub anchor: Option<usize>,
    pub stack: Option<StackId>,
    /// The tab in front (always true outside stacks).
    pub front: bool,
    /// Stack members only: this tab's own rect.
    pub tab: Option<Rect>,
    pub body: SideBody,
}

/// Everything one Reader screen shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ReaderScene {
    pub crumb: Vec<Crumb>,
    pub sample_data: bool,
    pub inbox: u32,
    pub view: RailView,
    pub thread: ThreadPane,
    pub left: SideColumn,
    pub right: SideColumn,
}

fn inside(r: &Rect) -> bool {
    r.x >= 0.0 && r.y >= 0.0 && r.w > 0.0 && r.h > 0.0 && r.x + r.w <= 1600.0 && r.y + r.h <= 1000.0
}

impl ReaderScene {
    pub fn validate(&self) -> Result<(), String> {
        if self.thread.title.is_empty() {
            return Err("empty thread title".into());
        }
        let n = self.thread.items.len();
        for (name, r) in [
            ("thread tab", &self.thread.tab),
            ("thread", &self.thread.rect),
            ("composer", &self.thread.composer_rect),
            ("left column", &self.left.rect),
            ("right column", &self.right.rect),
        ] {
            if !inside(r) {
                return Err(format!("{name} rect outside the screen"));
            }
        }
        for it in &self.thread.items {
            if !inside(&it.rect) {
                return Err("thread item rect outside the screen".into());
            }
        }
        for col in [&self.left, &self.right] {
            if col.label.is_empty() {
                return Err("empty column label".into());
            }
            let mut stacks: Vec<(StackId, usize)> = vec![];
            for g in &col.groups {
                for it in &g.items {
                    if it.title.is_empty() {
                        return Err("empty side item title".into());
                    }
                    if !inside(&it.rect) || it.tab.as_ref().is_some_and(|t| !inside(t)) {
                        return Err(format!("side item {} rect outside the screen", it.title));
                    }
                    if it.anchor.is_some_and(|a| a >= n) {
                        return Err(format!("side item {} anchor out of range", it.title));
                    }
                    if let Some(k) = it.stack {
                        match stacks.iter_mut().find(|s| s.0 == k) {
                            Some(s) => s.1 += usize::from(it.front),
                            None => stacks.push((k, usize::from(it.front))),
                        }
                    } else if !it.front {
                        return Err(format!("unstacked item {} must be front", it.title));
                    }
                    if (it.front && it.open) != !matches!(it.body, SideBody::Hidden) {
                        return Err(format!("side item {}: body must match open", it.title));
                    }
                }
            }
            if let Some((k, c)) = stacks.iter().find(|s| s.1 != 1) {
                return Err(format!("stack {k} has {c} front tabs"));
            }
        }
        Ok(())
    }
}

/// Height of a group label row; the label's centre is 7 below its top (reading-2).
pub const LABEL_H: f32 = 14.0;
/// Where the first entry starts below a column's top edge (both mockups: 132 → 148).
pub const COLUMN_PAD: f32 = 16.0;
/// Height of a folded side item (tab plus base).
pub const FOLDED_H: f32 = clerse_theme::tokens::FOLD_TAB + clerse_theme::tokens::FOLD_BASE;

/// One thing a side column lays out top to bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Entry<'a> {
    Label(&'a GroupLabel),
    Item(&'a SideItem),
    /// Members of one stack in column order; the front one carries the body.
    Stack(&'a [SideItem]),
}

impl Entry<'_> {
    /// Message index it sits level with. Labels and stacks flow (a stack has several anchors;
    /// reading-2's stacks sit right under their labels, not level with any one message).
    pub fn anchor(&self) -> Option<usize> {
        match self {
            Entry::Item(i) => i.anchor,
            _ => None,
        }
    }
    /// Height as measured in the scene (labels: [`LABEL_H`]).
    pub fn height(&self) -> f32 {
        match self {
            Entry::Label(_) => LABEL_H,
            Entry::Item(i) => i.rect.h,
            Entry::Stack(s) => s.first().map_or(0.0, |i| i.rect.h),
        }
    }
    /// Top y as measured in the scene (labels: centre − 7).
    pub fn scene_y(&self) -> f32 {
        match self {
            Entry::Label(l) => l.y - LABEL_H / 2.0,
            Entry::Item(i) => i.rect.y,
            Entry::Stack(s) => s.first().map_or(0.0, |i| i.rect.y),
        }
    }
}

/// A column's entries in order: each group's label, then its items, with the consecutive
/// members of one stack folded into a single entry.
pub fn entries(col: &SideColumn) -> Vec<Entry<'_>> {
    let mut v = vec![];
    for g in &col.groups {
        if let Some(l) = &g.label {
            v.push(Entry::Label(l));
        }
        let mut i = 0;
        while i < g.items.len() {
            match g.items[i].stack {
                Some(k) => {
                    let n = g.items[i..]
                        .iter()
                        .take_while(|it| it.stack == Some(k))
                        .count();
                    v.push(Entry::Stack(&g.items[i..i + n]));
                    i += n;
                }
                None => {
                    v.push(Entry::Item(&g.items[i]));
                    i += 1;
                }
            }
        }
    }
    v
}

/// Top of each side entry: level with its anchor y when it has one, pushed below the previous
/// entry's bottom + `gap` when it would overlap; unanchored entries flow right after the previous
/// one. `items` are `(anchor y, height)` in column order; nothing starts above `start`.
pub fn place(items: &[(Option<f32>, f32)], start: f32, gap: f32) -> Vec<f32> {
    let mut floor = start;
    items
        .iter()
        .map(|&(y, h)| {
            let top = y.map_or(floor, |y| y.max(floor));
            floor = top + h + gap;
            top
        })
        .collect()
}

/// Screen layout of the Reader: the two column widths the mockups show. `e` switches them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub left: Rect,
    pub right: Rect,
    /// Thread pane left edge and width.
    pub thread_x: f32,
    pub thread_w: f32,
}

/// Narrow right column (reading-1) or wide (reading-2), measured.
pub fn geometry(wide: bool) -> Geometry {
    let r = |x, w| Rect {
        x,
        y: 132.0,
        w,
        h: 826.0,
    };
    if wide {
        Geometry {
            left: r(96.0, 260.0),
            right: r(996.0, 564.0),
            thread_x: 386.0,
            thread_w: 580.0,
        }
    } else {
        Geometry {
            left: r(96.0, 320.0),
            right: r(1096.0, 464.0),
            thread_x: 446.0,
            thread_w: 620.0,
        }
    }
}

/// The Reader in a real window: which columns show and where. [`geometry`] is its value at
/// 1600 x 1000 (the scene's coordinates); this is what the view draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReaderFit {
    /// None: hidden (too narrow); the thread's meta row names it with its count.
    pub left: Option<Rect>,
    pub right: Option<Rect>,
    pub thread_x: f32,
    pub thread_w: f32,
    /// Thread body height (from [`THREAD_TOP`] to 18 above the canvas bottom).
    pub thread_h: f32,
}

/// Top of the thread body and of the side columns; the columns stop 24 above the canvas bottom.
pub const THREAD_TOP: f32 = 132.0;
const COLUMN_BOTTOM: f32 = 24.0;
/// The thread body stops 18 above the canvas bottom (reading-1: 964 of 982).
const THREAD_BOTTOM: f32 = 18.0;
/// Between the columns, and the canvas margins left and right of them (reading-1: 446 − 416,
/// 96 − 72, 1582 − 1560).
const COLUMN_GAP: f32 = 30.0;
const MARGIN_L: f32 = 24.0;
const MARGIN_R: f32 = 22.0;
/// Narrowest left column, thread and right column; side columns grow to 1.4x their width.
const LEFT_MIN: f32 = 220.0;
const THREAD_MIN: f32 = 440.0;
const RIGHT_MIN: f32 = 300.0;
const SIDE_GROWTH: f32 = 1.4;

/// The Reader in canvas `c` (window px, `views::fit::canvas_rect`). The thread keeps its mockup width as its maximum reading
/// width. Wider windows: the side columns grow (to 1.4x), then the margins take the rest, so
/// the three stay centred together. Narrower: the side columns shrink to their minimums first,
/// then the thread to its minimum; then the left column hides (below ~1156 px), then the right
/// one (below ~906 px) and the thread stands alone, centred, at most its reading width.
pub fn fit(wide: bool, c: Rect) -> ReaderFit {
    let d = geometry(wide);
    let room = c.w - MARGIN_L - MARGIN_R;
    let all = LEFT_MIN + THREAD_MIN + RIGHT_MIN + 2.0 * COLUMN_GAP;
    let (show_l, show_r) = if room >= all {
        (true, true)
    } else {
        (false, room >= THREAD_MIN + RIGHT_MIN + COLUMN_GAP)
    };
    let (mut l, mut t, mut r) = (d.left.w, d.thread_w, d.right.w);
    if !show_l {
        l = 0.0;
    }
    if !show_r {
        r = 0.0;
    }
    let gaps = COLUMN_GAP * (usize::from(show_l) + usize::from(show_r)) as f32;
    let mut extra = room - (l + t + r + gaps);
    if extra >= 0.0 {
        // Grow the side columns in proportion to their widths, up to 1.4x.
        let grow = (l + r) * (SIDE_GROWTH - 1.0);
        let k = if grow > 0.0 {
            (extra / grow).min(1.0)
        } else {
            0.0
        };
        let (dl, dr) = (l * (SIDE_GROWTH - 1.0) * k, r * (SIDE_GROWTH - 1.0) * k);
        l += dl;
        r += dr;
        extra -= dl + dr;
    } else {
        // Shrink the side columns in proportion to their slack, then the thread.
        let short = -extra;
        let (sl, sr) = (
            if show_l { l - LEFT_MIN } else { 0.0 },
            if show_r { r - RIGHT_MIN } else { 0.0 },
        );
        let k = if sl + sr > 0.0 {
            (short / (sl + sr)).min(1.0)
        } else {
            0.0
        };
        l -= sl * k;
        r -= sr * k;
        let rest = short - (sl + sr) * k;
        t = (t - rest).max(THREAD_MIN.min(room));
        extra = (room - (l + t + r + gaps)).max(0.0);
    }
    let x0 = c.x + MARGIN_L + extra / 2.0;
    let col = |x, w| Rect {
        x,
        y: THREAD_TOP,
        w,
        h: c.y + c.h - COLUMN_BOTTOM - THREAD_TOP,
    };
    let thread_x = if show_l { x0 + l + COLUMN_GAP } else { x0 };
    ReaderFit {
        left: show_l.then(|| col(x0, l)),
        right: show_r.then(|| col(thread_x + t + COLUMN_GAP, r)),
        thread_x,
        thread_w: t,
        thread_h: c.y + c.h - THREAD_BOTTOM - THREAD_TOP,
    }
}

/// Side items are inset 14 px on the left and 24 on the right (room for the thumb) of the column.
pub fn item_x_w(col: Rect) -> (f32, f32) {
    (col.x + 14.0, col.w - 38.0)
}

/// Scrollbar thumb for a column scrolled `scroll` px into `content_h` px of content, in screen px:
/// the track runs 16.5 below the column top to 7.5 above its bottom, 12 px in from its right edge.
/// None when everything fits.
pub fn thumb(col: Rect, content_h: f32, scroll: f32) -> Option<Thumb> {
    if content_h <= col.h + 0.5 {
        return None;
    }
    let track = col.h - 24.0;
    Some(Thumb {
        x: col.x + col.w - 12.0,
        y: col.y + 16.5 + track * (scroll / content_h),
        h: track * col.h / content_h,
    })
}

// ------------------------------------------------------------------ live

/// The Reader of the live model, plus what the view needs to map it back.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveReader {
    pub scene: ReaderScene,
    /// The thread shown (its head node, as on the canvas).
    pub win: WinId,
    /// Item showing `Model.selected`.
    pub cursor: Option<usize>,
    /// Item of the permission card that has the keys, when it is in this thread.
    pub card: Option<usize>,
    pub node_of_item: HashMap<(WinId, usize), NodeId>,
    pub win_of_node: HashMap<NodeId, WinId>,
}

/// Rows of a side item body shown at most (the column scrolls; the canvas window has the rest).
const SIDE_ROWS: usize = 14;

/// The selected thread as a Reader (SPEC §7.7 "Reader view"): its chain in the centre, its tool
/// calls beside it (Edit/Write/MultiEdit → diff and Bash → terminal on the right, Read → file on
/// the left), each level with the reply that made it. Context items (PDF, notes, btw) have no
/// backend and are never shown. None when no thread is selected (no project, parked thread).
pub fn reader_scene(model: &Model, ui: &UiState, now_ms: i64, wide: bool) -> Option<LiveReader> {
    // The canvas derive with every attachment open gives the thread's items, composer and card,
    // and each tool's window body, from the same code the canvas uses.
    // ponytail: opens every tool call of the project, not only this thread's. Measured on
    // fixtures/tapes/long-stream (42 nodes, 13 tools, debug build): 0.96 ms vs 0.65 ms for the
    // canvas derive. Restrict to the thread's tools if big projects push it past ~2 ms.
    let mut all = ui.clone();
    all.one_window_each = true;
    for n in &model.nodes {
        all.open_attachments
            .extend((0..n.content.tools.len()).map(|t| (n.id, t)));
    }
    let d = derive(model, &all, now_ms);
    let win = d.scene.selected?;
    let w = d.scene.windows.iter().find(|w| w.id == win)?;
    let Body::Thread { items, composer } = &w.body else {
        return None;
    };
    let g = geometry(wide);
    let col_w = g.thread_w - 80.0;
    let item_x = g.thread_x + 21.0;
    // Fallback tops until the view has measured the messages (it places by measured tops).
    let fallback = |i: usize| Rect {
        x: item_x,
        y: (187.0 + 60.0 * i as f32).min(900.0),
        w: col_w,
        h: 50.0,
    };
    let first_reply = |node: NodeId| {
        (0..items.len()).find(|&i| {
            d.node_of_item.get(&(win, i)) == Some(&node)
                && matches!(items[i], Item::Assistant { .. })
        })
    };

    let (mut left, mut right) = (vec![], vec![]);
    let mut icons: HashMap<usize, Vec<MarginIcon>> = HashMap::new();
    let mut files = std::collections::BTreeSet::new();
    for n in model
        .nodes
        .iter()
        .filter(|n| d.win_of_node.get(&n.id) == Some(&win))
    {
        let Some(anchor) = first_reply(n.id) else {
            continue;
        };
        for (t, tc) in n.content.tools.iter().enumerate() {
            // Changed = the edit finished without error (pending, denied and failed ones did not).
            let path = tc.input.get("file_path").and_then(|v| v.as_str());
            if matches!(tc.name.as_str(), "Edit" | "Write" | "MultiEdit")
                && tc.result.is_some()
                && !tc.is_error
                && let Some(p) = path
            {
                files.insert(p);
            }
            let Some(aw) = d
                .scene
                .windows
                .iter()
                .find(|x| x.id == attachment_win(n.id, t))
            else {
                continue; // not an attachment kind (Grep, Glob, …): its tool line is enough
            };
            let (kind, col) = match aw.kind {
                WinKind::Diff => (SideKind::Diff, g.right),
                WinKind::Terminal => (SideKind::Terminal, g.right),
                _ => (SideKind::File, g.left),
            };
            let (body, h) = side_body(&aw.body);
            let (x, w) = item_x_w(col);
            let item = SideItem {
                kind,
                title: if aw.title.is_empty() {
                    tc.name.clone()
                } else {
                    aw.title.clone()
                },
                meta: aw.meta.clone(),
                dot: Dot::None,
                open: true,
                rect: Rect {
                    x,
                    y: col.y + COLUMN_PAD,
                    w,
                    h: h.min(col.h - 2.0 * COLUMN_PAD),
                },
                anchor: Some(anchor),
                stack: None,
                front: true,
                tab: None,
                body,
            };
            let at = icons.entry(anchor).or_default();
            at.push(MarginIcon {
                kind,
                open: true,
                y: fallback(anchor).y + 14.0 + 29.0 * at.len() as f32,
            });
            if kind == SideKind::File {
                left.push(item);
            } else {
                right.push(item);
            }
        }
    }

    // Side questions of this thread (the daemon's `aside.*`, ADR 0007), beside the message they
    // were asked on. Newest last, like the chat. Asked from the attach menu (G4 rebuilds this column).
    let in_thread: std::collections::HashSet<NodeId> = model
        .nodes
        .iter()
        .filter(|n| d.win_of_node.get(&n.id) == Some(&win))
        .map(|n| n.id)
        .collect();
    let mut asides: Vec<_> = model
        .asides
        .iter()
        .filter(|a| a.node_id.is_some_and(|n| in_thread.contains(&n)))
        .collect();
    asides.sort_by_key(|a| a.id);
    for a in asides {
        let node = a.node_id.expect("filtered");
        let Some(anchor) = (0..items.len()).find(|&i| d.node_of_item.get(&(win, i)) == Some(&node))
        else {
            continue;
        };
        let streaming = a.status == clerse_protocol::NodeStatus::Streaming;
        let answer = match (&a.content.error, a.content.text.is_empty()) {
            (Some(e), true) => e.clone(),
            (_, true) => "…".into(),
            _ => a.content.text.clone(),
        };
        let lines = (a.question.len() + answer.len()) as f32 / 36.0 + 3.0;
        let (x, w) = item_x_w(g.left);
        let at = icons.entry(anchor).or_default();
        at.push(MarginIcon {
            kind: SideKind::Btw,
            open: true,
            y: fallback(anchor).y + 14.0 + 29.0 * at.len() as f32,
        });
        left.push(SideItem {
            kind: SideKind::Btw,
            title: a.question.clone(),
            meta: Some(
                match a.status {
                    clerse_protocol::NodeStatus::Streaming => "answering",
                    clerse_protocol::NodeStatus::Error => "failed",
                    _ => "side question",
                }
                .into(),
            ),
            dot: if streaming { Dot::Running } else { Dot::None },
            open: true,
            rect: Rect {
                x,
                y: g.left.y + COLUMN_PAD,
                w,
                h: (44.0 + 19.0 * lines).min(g.left.h - 2.0 * COLUMN_PAD),
            },
            anchor: Some(anchor),
            stack: None,
            front: true,
            tab: None,
            body: SideBody::Chat {
                bubbles: vec![
                    Bubble {
                        from_user: true,
                        text: a.question.clone(),
                    },
                    Bubble {
                        from_user: false,
                        text: answer,
                    },
                ],
                placeholder: "ask from the attach menu (ctrl u)".into(),
            },
        });
    }

    let reader_items = items
        .iter()
        .enumerate()
        .map(|(i, it)| ReaderItem {
            node: d.node_of_item.get(&(win, i)).copied(),
            item: match it {
                Item::Assistant {
                    blocks, streaming, ..
                } => Item::Assistant {
                    blocks: blocks.clone(),
                    attachments: vec![],
                    streaming: *streaming,
                },
                other => other.clone(),
            },
            rect: fallback(i),
            icons: icons.remove(&i).unwrap_or_default(),
        })
        .collect();
    let column = |label: &str, rect: Rect, items: Vec<SideItem>, hint: bool| SideColumn {
        label: label.into(),
        count: items.len() as u32,
        hint: hint.then(|| KeyHint {
            key: "e".into(),
            label: if wide { "narrow" } else { "widen" }.into(),
        }),
        rect,
        scroll: 0.0,
        content_h: rect.h,
        thumb: Thumb {
            x: rect.x + rect.w - 12.0,
            y: rect.y + 16.5,
            h: rect.h - 24.0,
        },
        groups: vec![SideGroup { label: None, items }],
    };
    let files = files.len();
    let (x, tw) = (g.thread_x, g.thread_w);
    let thread = ThreadPane {
        title: w.title.clone(),
        tab: Rect {
            x,
            y: 74.0,
            w: 354.0,
            h: 59.0,
        },
        rect: Rect {
            x,
            y: 132.0,
            w: tw,
            h: 832.0,
        },
        meta_y: 159.0,
        meta: ThreadMeta {
            branch: w.branch.clone().unwrap_or_default(),
            // Last activity ("4 min ago"), or how the last turn ended; the daemon keeps no
            // start. A live or waiting chat says so in `status` below instead.
            started: match &w.status {
                TabStatus::Idle(_) | TabStatus::Failed | TabStatus::Stopped => w.status.word(),
                _ => "",
            }
            .into(),
            files_changed: match files {
                0 => String::new(),
                1 => "1 file changed".into(),
                n => format!("{n} files changed"),
            },
            dot: match &w.status {
                TabStatus::Waiting => Dot::Waiting,
                s if s.live() => Dot::Running,
                _ => Dot::Idle,
            },
            status: match &w.status {
                TabStatus::Waiting => "Waiting on you",
                TabStatus::Thinking => "Thinking",
                TabStatus::Reading => "Reading",
                TabStatus::Running => "Running",
                TabStatus::Writing => "Writing",
                _ => "",
            }
            .into(),
        },
        controls: vec![],
        items: reader_items,
        margin_x: x + tw - 35.0,
        composer: composer.clone(),
        composer_rect: Rect {
            x: x + 15.0,
            y: 864.0,
            w: tw - 30.0,
            h: 84.0,
        },
    };
    let front = model.front_request();
    let card = (0..items.len()).find(|&i| {
        d.request_of_item.get(&(win, i)).map(String::as_str) == front && front.is_some()
    });
    let cursor = d.cursor.filter(|c| c.0 == win).map(|c| c.1);
    Some(LiveReader {
        scene: ReaderScene {
            crumb: d.scene.crumb.clone(),
            sample_data: false,
            inbox: model.permissions.len() as u32,
            view: RailView::Reader,
            thread,
            left: column(
                if model.asides.is_empty() {
                    "Files read"
                } else {
                    "Files and side questions"
                },
                g.left,
                left,
                false,
            ),
            right: column("From this conversation", g.right, right, true),
        },
        win,
        cursor,
        card,
        node_of_item: d.node_of_item,
        win_of_node: d.win_of_node,
    })
}

/// A canvas attachment body as a side item body, and its height.
/// ponytail: estimated from row counts (tab 44, diff header 34 + rows 22, terminal rows 20 +
/// footer 33), not measured; a wrong guess only clips or pads the item.
fn side_body(b: &Body) -> (SideBody, f32) {
    match b {
        Body::Diff { before, after } => {
            let rows = |v: &[DiffLine]| {
                v.iter()
                    .take(SIDE_ROWS)
                    .cloned()
                    .map(DiffRow::Line)
                    .collect::<Vec<_>>()
            };
            let (before, after) = (rows(before), rows(after));
            let n = before.len().max(after.len()) as f32;
            (
                SideBody::Diff {
                    nav: None,
                    before,
                    after,
                },
                44.0 + 34.0 + 22.0 * n + 14.0,
            )
        }
        // The Reader's side panes stay before / after columns.
        Body::Unified { rows, .. } => {
            let col = |k: crate::scene::DiffKind| {
                rows.iter()
                    .filter(|l| l.kind == k)
                    .take(SIDE_ROWS)
                    .cloned()
                    .map(DiffRow::Line)
                    .collect::<Vec<_>>()
            };
            let (before, after) = (
                col(crate::scene::DiffKind::Removed),
                col(crate::scene::DiffKind::Added),
            );
            let n = before.len().max(after.len()) as f32;
            (
                SideBody::Diff {
                    nav: None,
                    before,
                    after,
                },
                44.0 + 34.0 + 22.0 * n + 14.0,
            )
        }
        Body::Terminal { lines, footer } => {
            let lines: Vec<Vec<TermSpan>> = lines
                .iter()
                .take(SIDE_ROWS)
                .map(|l| {
                    vec![TermSpan {
                        style: if l.starts_with("$ ") {
                            TermStyle::Bright
                        } else {
                            TermStyle::Normal
                        },
                        text: l.clone(),
                    }]
                })
                .collect();
            let h = 44.0 + 20.0 + 20.0 * lines.len() as f32 + 33.0 * f32::from(footer.is_some());
            (
                SideBody::Output {
                    lines,
                    footer: footer.clone(),
                },
                h,
            )
        }
        _ => (
            SideBody::Output {
                lines: vec![],
                footer: None,
            },
            44.0,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{
        Call, Event, Node, NodeContent, NodeStatus, PermissionRequest, Project, Role, ToolCall,
    };
    use serde_json::json;

    fn node(id: i64, parent: Option<i64>, role: Role, text: &str, tools: Vec<ToolCall>) -> Node {
        Node {
            id,
            project_id: 1,
            parent_id: parent,
            role,
            status: NodeStatus::Done,
            content: NodeContent {
                text: text.into(),
                tools,
                ..NodeContent::default()
            },
            claude_session_id: None,
            x: 0.0,
            y: 0.0,
            created_at: 0,
        }
    }

    fn tool(name: &str, input: serde_json::Value, result: Option<&str>) -> ToolCall {
        ToolCall {
            id: name.into(),
            name: name.into(),
            input,
            result: result.map(Into::into),
            is_error: false,
            ..Default::default()
        }
    }

    /// 1 "fix it" → 2 (Edit, Bash, Read, Grep) → 3 "more" → 4 "done", and a fork 5 under 2;
    /// node 4 selected, with a Bash request pending on it.
    fn live_model() -> Model {
        let mut m = Model::new("/w");
        m.on_connected();
        let p = Project {
            id: 1,
            path: "/w".into(),
            name: "w".into(),
            created_at: 0,
            ..Default::default()
        };
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([p])),
        );
        let tools = vec![
            tool(
                "Edit",
                json!({"file_path": "/w/src/a.rs", "old_string": "x", "new_string": "y\nz"}),
                Some("ok"),
            ),
            tool("Bash", json!({"command": "cargo test"}), Some("12 passed")),
            tool(
                "Read",
                json!({"file_path": "/w/b.rs"}),
                Some("fn main() {}"),
            ),
            tool("Grep", json!({"pattern": "todo"}), Some("none")),
        ];
        let nodes = vec![
            node(1, None, Role::User, "fix it", vec![]),
            node(2, Some(1), Role::Assistant, "on it", tools),
            node(3, Some(2), Role::User, "more", vec![]),
            node(4, Some(3), Role::Assistant, "done", vec![]),
            node(5, Some(2), Role::User, "other way", vec![]),
        ];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        m.select(Some(4));
        m.apply(Event::ControlRequest(PermissionRequest {
            request_id: "r1".into(),
            project_id: 1,
            node_id: 4,
            tool_name: "Bash".into(),
            input: json!({"command": "rm -rf target"}),
            description: None,
            decision_reason: None,
            deadline_ms: 0,
            tool_use_id: None,
        }));
        m
    }

    fn side_items(c: &SideColumn) -> Vec<(SideKind, &str, Option<usize>)> {
        c.groups
            .iter()
            .flat_map(|g| &g.items)
            .map(|i| (i.kind, i.title.as_str(), i.anchor))
            .collect()
    }

    #[test]
    fn live_reader_shows_the_selected_chain_and_its_tools() {
        let m = live_model();
        let r = reader_scene(&m, &UiState::default(), 0, false).expect("a thread");
        assert_eq!(r.scene.validate(), Ok(()));
        assert_eq!(r.win, 1, "the main thread (head 1)");
        let kinds: Vec<&str> = r
            .scene
            .thread
            .items
            .iter()
            .map(|i| match &i.item {
                Item::User(_) => "user",
                Item::Assistant { .. } => "reply",
                Item::Tool(_)
                | Item::ToolGroup(_)
                | Item::ToolsFolded(_)
                | Item::Plan(_)
                | Item::PlanNote { .. }
                | Item::Description { .. }
                | Item::Stopped(_)
                | Item::Failed(_) => "tool",
                Item::Permission(_) => "card",
            })
            .collect();
        // The chain 1 → 2 → 3 → 4 with its tool lines (Read and Grep fold into one) and the card; the fork 5 is not in it.
        assert_eq!(
            kinds,
            [
                "user", "reply", "tool", "tool", "tool", "user", "reply", "card"
            ]
        );
        assert_eq!(r.cursor, Some(6), "node 4's reply");
        assert_eq!(
            r.card,
            Some(7),
            "the front request's card is in this thread"
        );
        assert_eq!(r.scene.thread.meta.files_changed, "1 file changed");
        // Side items from the tool calls, level with the reply that made them; Grep has none.
        assert_eq!(
            side_items(&r.scene.right),
            [
                (SideKind::Diff, "a.rs", Some(1)),
                (SideKind::Terminal, "cargo test", Some(1))
            ]
        );
        assert_eq!(
            side_items(&r.scene.left),
            [(SideKind::File, "b.rs", Some(1))]
        );
        assert_eq!(r.scene.thread.items[1].icons.len(), 3);
        // No context items without a backend source, and no sample tag.
        for c in [&r.scene.left, &r.scene.right] {
            for (k, _, _) in side_items(c) {
                assert!(!matches!(
                    k,
                    SideKind::Pdf
                        | SideKind::Files
                        | SideKind::Btw
                        | SideKind::Note
                        | SideKind::Diagram
                ));
            }
        }
        assert!(!r.scene.sample_data);
        let SideBody::Output { lines, footer } = &r.scene.right.groups[0].items[1].body else {
            panic!("terminal body");
        };
        assert_eq!(lines[0][0].text, "$ cargo test");
        assert_eq!(footer.as_deref(), Some("ok"));
        // The full composer of the selected thread, as on the canvas.
        assert!(matches!(r.scene.thread.composer, Composer::Full { .. }));
    }

    #[test]
    fn files_changed_counts_only_finished_edits() {
        let mut m = live_model();
        let edit = |id: &str, path: &str| Event::ToolUse {
            node_id: 4,
            id: id.into(),
            name: "Write".into(),
            input: json!({"file_path": path, "content": "x"}),
            started_at: None,
        };
        m.apply(edit("w1", "/w/pending.rs"));
        m.apply(edit("w2", "/w/failed.rs"));
        m.apply(Event::ToolResult {
            node_id: 4,
            tool_use_id: "w2".into(),
            content: "denied".into(),
            is_error: true,
            finished_at: None,
        });
        m.apply(Event::ToolUse {
            node_id: 4,
            id: "w3".into(),
            name: "Edit".into(),
            input: json!({}),
            started_at: None,
        });
        m.apply(Event::ToolResult {
            node_id: 4,
            tool_use_id: "w3".into(),
            content: "ok".into(),
            is_error: false,
            finished_at: None,
        });
        let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
        assert_eq!(
            r.scene.thread.meta.files_changed, "1 file changed",
            "a.rs only"
        );
    }

    #[test]
    fn live_reader_shows_this_threads_side_questions_beside_their_message() {
        let mut m = live_model();
        let aside = |id: i64, node: i64, text: &str| clerse_protocol::Aside {
            id,
            project_id: 1,
            node_id: Some(node),
            question: format!("q{id}"),
            status: clerse_protocol::NodeStatus::Done,
            content: clerse_protocol::NodeContent {
                text: text.into(),
                ..Default::default()
            },
            created_at: id,
            branch_node_id: None,
        };
        // 2 is in the shown chain 1-2-3-4; 5 is the other fork.
        m.asides = vec![
            aside(9, 5, "elsewhere"),
            aside(8, 4, "last"),
            aside(7, 2, "first"),
        ];
        let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
        assert_eq!(r.scene.validate(), Ok(()));
        let btw: Vec<_> = r
            .scene
            .left
            .groups
            .iter()
            .flat_map(|g| &g.items)
            .filter(|i| i.kind == SideKind::Btw)
            .collect();
        assert_eq!(
            btw.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
            ["q7", "q8"],
            "oldest first, not the other fork's"
        );
        let SideBody::Chat { bubbles, .. } = &btw[0].body else {
            panic!()
        };
        assert_eq!(
            (bubbles[0].from_user, bubbles[1].text.as_str()),
            (true, "first")
        );
        assert!(btw[0].anchor.is_some());
        assert!(
            r.scene
                .thread
                .items
                .iter()
                .any(|i| i.icons.iter().any(|m| m.kind == SideKind::Btw))
        );
        // Still in the fork the other way round.
        m.select(Some(5));
        let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
        assert_eq!(side_items(&r.scene.left).len(), 1);
    }

    #[test]
    fn live_reader_follows_the_selection_into_a_fork() {
        let mut m = live_model();
        m.select(Some(5));
        let r = reader_scene(&m, &UiState::default(), 0, false).unwrap();
        assert_eq!(r.win, 5);
        assert_eq!(r.scene.thread.items.len(), 1);
        assert_eq!(r.card, None, "the card is in another thread");
        assert!(side_items(&r.scene.right).is_empty() && side_items(&r.scene.left).is_empty());
        // Its keys are inert while it is off screen; the first one brings it on screen.
        assert!(m.key("y").is_empty());
        assert_eq!(m.selected, Some(4));
        // No project: nothing to read.
        assert!(reader_scene(&Model::new("/w"), &UiState::default(), 0, false).is_none());
    }

    #[test]
    fn level_when_there_is_room() {
        assert_eq!(
            place(&[(Some(10.0), 20.0), (Some(100.0), 5.0)], 0.0, 8.0),
            [10.0, 100.0]
        );
    }

    #[test]
    fn pushed_below_previous_plus_gap() {
        assert_eq!(
            place(
                &[(Some(10.0), 50.0), (Some(20.0), 30.0), (Some(30.0), 10.0)],
                0.0,
                8.0
            ),
            [10.0, 68.0, 106.0]
        );
    }

    #[test]
    fn unanchored_flow_and_start() {
        assert!(place(&[], 0.0, 8.0).is_empty());
        assert_eq!(
            place(&[(None, 10.0), (Some(5.0), 10.0), (None, 4.0)], 16.0, 8.0),
            [16.0, 34.0, 52.0]
        );
    }

    use crate::views::fit::canvas_rect as canvas;

    #[test]
    fn fit_is_the_mockup_at_design_and_flexes_around_it() {
        for wide in [false, true] {
            let g = geometry(wide);
            let f = fit(wide, canvas(1600.0, 1000.0));
            assert_eq!(f.left, Some(g.left), "wide {wide}");
            assert_eq!(f.right, Some(g.right));
            assert_eq!(
                (f.thread_x, f.thread_w, f.thread_h),
                (g.thread_x, g.thread_w, 832.0)
            );
        }
        // Large: the thread keeps its reading width, sides grow, the group stays centred.
        let f = fit(false, canvas(2240.0, 1300.0));
        let (l, r) = (f.left.unwrap(), f.right.unwrap());
        assert_eq!(f.thread_w, 620.0);
        assert!(l.w > 320.0 && l.w <= 320.0 * 1.4 + 0.01);
        assert!(r.w > 464.0 && r.w <= 464.0 * 1.4 + 0.01);
        let c = canvas(2240.0, 1300.0);
        let (ml, mr) = (l.x - c.x, c.x + c.w - (r.x + r.w));
        assert!((ml - mr - 2.0).abs() < 0.01, "{ml} {mr}");
        assert_eq!(l.h, c.y + c.h - 24.0 - 132.0);
        // 1280: all three, the sides at or above their minimums, nothing overlaps.
        let f = fit(false, canvas(1280.0, 800.0));
        let (l, r) = (f.left.unwrap(), f.right.unwrap());
        assert!(l.w >= 220.0 && r.w >= 300.0 && f.thread_w >= 440.0);
        assert!(l.x + l.w < f.thread_x && f.thread_x + f.thread_w < r.x);
        assert!(r.x + r.w <= 1280.0 - 18.0);
        // 1000: the left column hides first.
        let f = fit(false, canvas(1000.0, 640.0));
        assert!(f.left.is_none() && f.right.is_some());
        assert!(f.thread_w >= 440.0);
        assert!(f.right.unwrap().x + f.right.unwrap().w <= 1000.0 - 18.0);
        // Narrow: the thread alone, centred, at most its reading width.
        let f = fit(true, canvas(800.0, 520.0));
        assert!(f.left.is_none() && f.right.is_none());
        let c = canvas(800.0, 520.0);
        assert!(f.thread_w <= 580.0 && f.thread_x >= c.x);
        assert!((f.thread_x - c.x - (c.x + c.w - f.thread_x - f.thread_w) - 2.0).abs() < 0.01);
    }

    #[test]
    fn thumb_matches_the_measured_ones() {
        let g = geometry(false);
        let t = thumb(g.right, 1170.0, 0.0).unwrap();
        assert!((t.h - 566.0).abs() < 1.0 && t.x == 1548.0 && t.y == 148.5);
        assert!(thumb(g.right, 800.0, 0.0).is_none());
    }

    /// xorshift64: deterministic, no dependency.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn f(&mut self, max: f32) -> f32 {
            (self.next() % 10_000) as f32 / 10_000.0 * max
        }
    }

    #[test]
    fn place_properties() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for case in 0..500 {
            let n = (rng.next() % 12) as usize;
            let start = rng.f(40.0);
            let gap = rng.f(24.0);
            let items: Vec<(Option<f32>, f32)> = (0..n)
                .map(|_| {
                    let a = (!rng.next().is_multiple_of(4)).then(|| rng.f(1500.0));
                    (a, 1.0 + rng.f(300.0))
                })
                .collect();
            let tops = place(&items, start, gap);
            assert_eq!(tops.len(), n, "case {case}");
            let mut floor = start;
            for (i, (&(a, h), &t)) in items.iter().zip(&tops).enumerate() {
                assert!(
                    t >= floor,
                    "case {case} item {i}: overlaps the previous one"
                );
                if i > 0 {
                    assert!(t >= tops[i - 1], "case {case}: out of order");
                }
                if let Some(a) = a {
                    assert!(t >= a, "case {case} item {i}: above its anchor");
                    if a >= floor {
                        assert_eq!(t, a, "case {case} item {i}: room, but not level");
                    }
                } else {
                    assert_eq!(t, floor, "case {case} item {i}: unanchored must flow");
                }
                floor = t + h + gap;
            }
        }
    }
}
