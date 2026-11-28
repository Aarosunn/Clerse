//! What the Reader view shows (reading-1, reading-2). Pure data, no gpui; coordinates are CSS px
//! of the 1600x1000 screen, measured from the mockups. Reuses `scene` types where they fit.

use crate::scene::{Composer, Crumb, DiffLine, Dot, Item, Rect, StackId};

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
/// Height of a folded side item (tab plus body sliver).
pub const FOLDED_H: f32 = 46.0;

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

#[cfg(test)]
mod tests {
    use super::*;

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
