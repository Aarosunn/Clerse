//! Markdown blocks drawn in the message style. The data types are plain (no gpui): the parser in
//! `clerse-ui` produces them, the gallery builds samples by hand, and [`markdown`] draws them.
//!
//! Limits (gpui 0.2.2): a `TextRun` cannot change the font size, so headings are their own blocks;
//! Geist has no italic face bundled and gpui does not synthesize a slant, so italic text is drawn
//! upright in `TEXT_SECONDARY`; links are underlined but not clickable.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div,
};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// A run of text with one style. `link` is the destination, if the run is inside a link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Inline {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

impl Inline {
    pub fn plain(t: impl Into<String>) -> Self {
        Inline {
            text: t.into(),
            ..Default::default()
        }
    }
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }
    pub fn strike(mut self) -> Self {
        self.strike = true;
        self
    }
    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }
    pub fn link(mut self, url: impl Into<String>) -> Self {
        self.link = Some(url.into());
        self
    }
    /// Same style, so two neighbours can be one run.
    pub fn same_style(&self, o: &Inline) -> bool {
        (self.bold, self.italic, self.strike, self.code, &self.link)
            == (o.bold, o.italic, o.strike, o.code, &o.link)
    }
}

/// One list item: `task` is `Some(checked)` for `- [ ]` / `- [x]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ListItem {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Block {
    Paragraph(Vec<Inline>),
    Heading {
        level: u8,
        inlines: Vec<Inline>,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    CodeBlock {
        lang: Option<String>,
        text: String,
    },
    Quote(Vec<Block>),
    Rule,
    Table {
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
}

/// The bytes of text `blocks` show: inline runs, code block text, table cells.
pub fn text_bytes(blocks: &[Block]) -> usize {
    blocks.iter().map(block_bytes).sum()
}

/// The words the first line of `b` shows, without any of its style.
pub fn block_text(b: &Block) -> String {
    let words = |v: &[Inline]| v.iter().map(|i| i.text.as_str()).collect::<String>();
    let first = |v: &[Block]| {
        (v.iter().map(block_text))
            .find(|t| !t.trim().is_empty())
            .unwrap_or_default()
    };
    match b {
        Block::Paragraph(v) | Block::Heading { inlines: v, .. } => words(v),
        Block::List { items, .. } => (items.first()).map_or(String::new(), |i| first(&i.blocks)),
        Block::CodeBlock { text, .. } => text.clone(),
        Block::Quote(inner) => first(inner),
        Block::Rule => String::new(),
        Block::Table { header, .. } => {
            let cells: Vec<String> = header.iter().map(|c| words(c)).collect();
            cells.join(" ")
        }
    }
}

pub fn inlines_bytes(v: &[Inline]) -> usize {
    v.iter().map(|i| i.text.len()).sum()
}

pub fn block_bytes(b: &Block) -> usize {
    match b {
        Block::Paragraph(v) | Block::Heading { inlines: v, .. } => inlines_bytes(v),
        Block::List { items, .. } => items.iter().map(|i| text_bytes(&i.blocks)).sum(),
        Block::CodeBlock { text, .. } => text.len(),
        Block::Quote(inner) => text_bytes(inner),
        Block::Rule => 0,
        Block::Table { header, rows } => {
            let cells = |r: &Vec<Vec<Inline>>| r.iter().map(|c| inlines_bytes(c)).sum::<usize>();
            cells(header) + rows.iter().map(cells).sum::<usize>()
        }
    }
}

/// Heading sizes relative to the body size (h4 and deeper are bold body text).
pub const MD_H1: f32 = 1.45;
pub const MD_H2: f32 = 1.22;
pub const MD_H3: f32 = 1.08;
/// Gap between blocks, in body sizes (a bit under half a line).
pub const MD_BLOCK_GAP: f32 = 0.6;
/// Extra space above a heading that is not the first block.
pub const MD_HEADING_TOP: f32 = 0.5;
/// Gap between list items.
pub const MD_ITEM_GAP: f32 = 0.2;
/// Code text size relative to the body size.
pub const MD_CODE: f32 = 0.9;

#[derive(Clone, Copy, PartialEq)]
struct Ctx {
    size: f32,
    color: u32,
    line: f32,
}

/// Which of a long text's top-level blocks are built: `shown`; the blocks before it are one blank
/// box `above` px tall and those after it one `below` px tall (screen px, gaps included), so the
/// text keeps its height while only what is near the view is laid out and painted.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockSpan {
    pub shown: Range<usize>,
    pub above: f32,
    pub below: f32,
    /// Blocks laid out as well, out of sight and without taking room, for their heights.
    pub beside: Range<usize>,
}

/// Told the height (screen px, not rounded) of top-level block `i` in each frame it is in.
pub type BlockSeen = Rc<dyn Fn(usize, Pixels)>;

/// Markdown blocks at a base text size. `.color()` / `.line()` as on [`Prose`]; `.fade()` fades
/// in the newest text of a reply still being revealed (its last block); `.id()` must differ
/// between two messages that are siblings (code blocks keep their scroll position under it).
/// `.span()` / `.on_block_height()`: build only some top-level blocks, and learn the heights of
/// those built (a long reply in a scroll list).
#[derive(IntoElement)]
pub struct Markdown {
    blocks: Arc<[Block]>,
    cx: Ctx,
    fade: Option<Fade>,
    id: ElementId,
    span: Option<BlockSpan>,
    seen: Option<BlockSeen>,
    trail: Option<Trail>,
    kept: Option<Kept>,
}

/// Which top-level blocks keep their paint from frame to frame ([`Markdown::kept`]).
#[derive(Clone, Copy)]
struct Kept {
    within: f32,
    growing: bool,
}

/// All that a kept block is drawn from.
struct BlockShows {
    blocks: Arc<[Block]>,
    i: usize,
    cx: Ctx,
    /// Of the whole text.
    path: SharedString,
}

impl PartialEq for BlockShows {
    fn eq(&self, other: &Self) -> bool {
        (self.i, self.cx, &self.path) == (other.i, other.cx, &other.path)
            && (Arc::ptr_eq(&self.blocks, &other.blocks)
                || self.blocks.get(self.i) == other.blocks.get(self.i))
    }
}

pub fn markdown(blocks: &[Block], size: f32) -> Markdown {
    markdown_arc(Arc::from(blocks), size)
}

/// Like [`markdown`], taking shared blocks without cloning them on every frame.
pub fn markdown_arc(blocks: Arc<[Block]>, size: f32) -> Markdown {
    Markdown {
        blocks,
        cx: Ctx {
            size,
            color: TEXT_PROSE,
            line: PROSE_LINE,
        },
        fade: None,
        id: "md".into(),
        span: None,
        seen: None,
        trail: None,
        kept: None,
    }
}

impl Markdown {
    pub fn color(mut self, c: u32) -> Self {
        self.cx.color = c;
        self
    }
    pub fn line(mut self, l: f32) -> Self {
        self.cx.line = l;
        self
    }
    /// Fade in the newest text (see [`Fade`]); `None`: all of it at full opacity.
    pub fn fade(mut self, f: Option<Fade>) -> Self {
        self.fade = f;
        self
    }
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// Build only `span`'s blocks (`None`: all of them).
    pub fn span(mut self, span: Option<BlockSpan>) -> Self {
        self.span = span;
        self
    }
    /// Report each built top-level block's laid-out height.
    pub fn on_block_height(mut self, f: BlockSeen) -> Self {
        self.seen = Some(f);
        self
    }
    /// Keep what each top-level block painted, and draw it anew only when the block, its style or
    /// its width differs ([`gpui::kept`]). `within`: a width (design px) the text's follows from.
    /// `growing`: not the last block, whose text changes all the time; nor is one kept that
    /// fades or has a trail.
    pub fn kept(mut self, within: f32, growing: bool) -> Self {
        self.kept = Some(Kept { within, growing });
        self
    }
    /// An element after the last word (see [`Trail`]): at the end of the last block when that is
    /// a paragraph, else on a line of its own under it. Not drawn while the last block is not
    /// built (`.span()`).
    pub fn trail(mut self, t: Option<Trail>) -> Self {
        self.trail = t;
        self
    }
}

impl RenderOnce for Markdown {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let path = SharedString::from(self.id.to_string());
        let (blocks, rem) = (self.blocks.clone(), window.rem_size());
        let changing = self.fade.is_some() || self.trail.is_some();
        let base = path.clone();
        let place = |i: usize, shown: bool, draw: &mut dyn FnMut() -> AnyElement| {
            if self.kept.is_none() && self.seen.is_none() {
                return draw();
            }
            let shows = BlockShows {
                blocks: blocks.clone(),
                i,
                cx: self.cx,
                path: base.clone(),
            };
            let within = self.kept.map_or(0., |kept| kept.within);
            let within = u(within).to_pixels(rem);
            let mut el = gpui::kept(("block", i), within, shows, kept_block);
            let last = i + 1 == blocks.len();
            let keeps = (self.kept).is_some_and(|kept| !last || !(kept.growing || changing));
            // One that does not show paints nothing to keep.
            if !keeps || !shown {
                el = el.instead(draw());
            }
            if let Some(seen) = self.seen.clone() {
                el = el.on_height(move |h| seen(i, h));
            }
            el.into_any_element()
        };
        let column = if self.span.is_none() && self.seen.is_none() {
            blocks_gap(
                &self.blocks,
                self.cx,
                self.fade,
                &path,
                MD_BLOCK_GAP,
                self.trail,
                &place,
            )
        } else {
            spanned(
                &self.blocks,
                self.cx,
                self.fade,
                &path,
                self.span,
                self.trail,
                &place,
            )
        };
        // Like `Prose`, the text stops short of the column's right edge.
        div().id(self.id.clone()).w_full().pr(u(3.)).child(column)
    }
}

/// Block `i` as it is to stand in its column, where it is `shown` or only measured: kept, or
/// drawn by the function; its height is told ([`Markdown::on_block_height`]).
type Place<'a> = &'a dyn Fn(usize, bool, &mut dyn FnMut() -> AnyElement) -> AnyElement;

fn kept_block(shows: &BlockShows, _: &mut Window, _: &mut App) -> AnyElement {
    let path = format!("{}.{}", shows.path, shows.i);
    let b = &shows.blocks[shows.i];
    block(b, shows.cx, None, shows.i == 0, &path, None)
}

/// The top-level column with only `span`'s blocks built (`place` says how), the rest as two blank boxes. Same gaps as [`blocks`], so the same height.
fn spanned(
    bs: &[Block],
    cx: Ctx,
    fade: Option<Fade>,
    path: &str,
    span: Option<BlockSpan>,
    mut trail: Option<Trail>,
    place: Place,
) -> Div {
    let span = span.unwrap_or(BlockSpan {
        shown: 0..bs.len(),
        above: 0.,
        below: 0.,
        beside: 0..0,
    });
    let last = bs.len().saturating_sub(1);
    let shown = span.shown.start.min(bs.len())..span.shown.end.min(bs.len());
    let blank = |h: f32| div().flex_none().h(gpui::px(h)).into_any_element();
    let mut build = |i: usize| {
        block(
            &bs[i],
            cx,
            fade.filter(|_| i == last),
            i == 0,
            &format!("{path}.{i}"),
            if i == last { trail.take() } else { None },
        )
    };
    let built: Vec<_> = (shown.clone())
        .map(|i| place(i, true, &mut || build(i)))
        .collect();
    let beside: Vec<_> = (span.beside.start..span.beside.end.min(bs.len()))
        .map(|i| place(i, false, &mut || build(i)))
        .collect();
    div()
        .relative()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(cx.size * MD_BLOCK_GAP))
        .children((shown.start > 0).then(|| blank(span.above)))
        .children(built)
        .children((shown.end < bs.len()).then(|| blank(span.below)))
        // As wide as the column, and in no one's way: no room taken, nothing drawn or clicked.
        .children((!beside.is_empty()).then(|| {
            // A column as this one: in a plain box the blocks' margins would collapse, and
            // without the gaps their heights would round otherwise.
            let column = (div().absolute().top_0().left_0().w_full())
                .flex()
                .flex_col()
                .gap(u(cx.size * MD_BLOCK_GAP))
                .children(beside);
            (div().absolute().top_0().left_0().w_full().h_0())
                .overflow_hidden()
                .invisible()
                .child(column)
        }))
}

/// A column of blocks. `fade` goes to the last block; the ones before it are kept as drawn, so what
/// still faded there is full when the next one begins.
fn blocks(bs: &[Block], cx: Ctx, fade: Option<Fade>, path: &str) -> Div {
    blocks_gap(bs, cx, fade, path, MD_BLOCK_GAP, None, &|_, _, draw| draw())
}

/// [`blocks`] with `gap` between them; `trail` goes after the last one.
fn blocks_gap(
    bs: &[Block],
    cx: Ctx,
    fade: Option<Fade>,
    path: &str,
    gap: f32,
    mut trail: Option<Trail>,
    place: Place,
) -> Div {
    let last = bs.len().saturating_sub(1);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(cx.size * gap))
        .children(bs.iter().enumerate().map(|(i, b)| {
            place(i, true, &mut || {
                block(
                    b,
                    cx,
                    fade.filter(|_| i == last),
                    i == 0,
                    &format!("{path}.{i}"),
                    if i == last { trail.take() } else { None },
                )
            })
        }))
}

fn prose_of(inlines: &[Inline], cx: Ctx, size: f32) -> Prose {
    prose(size)
        .color(cx.color)
        .line(cx.line)
        .flush()
        .inlines(inlines)
}

/// Block `b`, with `trail` after its last word (a paragraph) or on a line under it (any other).
fn block(
    b: &Block,
    cx: Ctx,
    fade: Option<Fade>,
    first: bool,
    path: &str,
    trail: Option<Trail>,
) -> AnyElement {
    if let Block::Paragraph(inl) = b {
        return prose_of(inl, cx, cx.size)
            .fade(fade)
            .trail(trail)
            .into_any_element();
    }
    let el = block_of(b, cx, fade, first, path);
    match trail {
        None => el,
        Some(t) => div()
            .w_full()
            .flex()
            .flex_col()
            .child(el)
            .child(
                div()
                    .h(u(cx.size * cx.line))
                    .flex()
                    .items_center()
                    .child(t.el),
            )
            .into_any_element(),
    }
}

fn block_of(b: &Block, cx: Ctx, fade: Option<Fade>, first: bool, path: &str) -> AnyElement {
    match b {
        Block::Paragraph(inl) => prose_of(inl, cx, cx.size).fade(fade).into_any_element(),
        Block::Heading { level, inlines } => {
            let k = match level {
                1 => MD_H1,
                2 => MD_H2,
                3 => MD_H3,
                _ => 1.,
            };
            let top = if first { 0. } else { cx.size * MD_HEADING_TOP };
            div()
                // Padding: a kept block has the room above it in it.
                .pt(u(top))
                .child(
                    prose_of(inlines, Ctx { color: TEXT, ..cx }, cx.size * k)
                        .weight(WEIGHT_SEMIBOLD)
                        .fade(fade),
                )
                .into_any_element()
        }
        Block::List {
            ordered,
            start,
            items,
        } => list(*ordered, *start, items, cx, fade, path).into_any_element(),
        Block::CodeBlock { lang, text } => code_block(lang.as_deref(), text, cx, path),
        Block::Quote(inner) => div()
            .pl(u(cx.size * 0.9))
            .border_l(u(2.))
            .border_color(color(TEXT_FAINT))
            .child(blocks(
                inner,
                Ctx {
                    color: TEXT_SECONDARY,
                    ..cx
                },
                fade,
                path,
            ))
            .into_any_element(),
        Block::Rule => div()
            .w_full()
            .py(u(cx.size * 0.3))
            .child(div().h(gpui::px(1.)).bg(color(WINDOW_HAIRLINE)))
            .into_any_element(),
        Block::Table { header, rows } => table(header, rows, cx),
    }
}

fn list(
    ordered: bool,
    start: u64,
    items: &[ListItem],
    cx: Ctx,
    fade: Option<Fade>,
    path: &str,
) -> Div {
    let lh = cx.size * cx.line;
    let end = start.saturating_add(items.len() as u64);
    // Numbers are right-aligned in a box as wide as the widest one.
    let digits = end.to_string().len() as f32;
    let marker_w = if ordered {
        cx.size * (0.62 * digits + 0.5)
    } else {
        cx.size * 0.9
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(u(cx.size * MD_ITEM_GAP))
        .children(items.iter().enumerate().map(|(i, it)| {
            // Each item's words fade on while the next ones come.
            let after = || items[i + 1..].iter().map(|i| text_bytes(&i.blocks)).sum();
            let fade = fade.and_then(|f| f.before(after()));
            let mark = || {
                div()
                    .flex_none()
                    .w(u(marker_w))
                    .h(u(lh))
                    .flex()
                    .items_center()
                    .justify_end()
            };
            let mark = match (it.task, ordered) {
                (Some(done), _) => mark().child(task_box(done, cx.size)),
                (None, true) => mark()
                    .text_size(u(cx.size))
                    .text_color(color(TEXT_SECONDARY))
                    .child(SharedString::from(format!(
                        "{}.",
                        start.saturating_add(i as u64)
                    ))),
                // The dot alone, in the middle of that box: a long list is laid out often.
                (None, false) => {
                    let dot = cx.size * 0.3;
                    div()
                        .flex_none()
                        .size(u(dot))
                        .mx(u((marker_w - dot) / 2.))
                        .mt(u((lh - dot) / 2.))
                        .rounded_full()
                        .bg(color(TEXT_HINT))
                }
            };
            let words = blocks(&it.blocks, cx, fade, &format!("{path}.{i}"));
            div()
                .w_full()
                .flex()
                .gap(u(cx.size * 0.45))
                .child(mark)
                .child(words.flex_1())
        }))
}

/// Task-list box, a little smaller than a line: filled with a check when done, else an outline.
pub(super) fn task_box(done: bool, size: f32) -> Div {
    let b = div()
        .size(u(size * 0.95))
        .flex_none()
        .rounded(u(size * 0.28))
        .flex()
        .items_center()
        .justify_center();
    if done {
        b.bg(color(CHECKBOX_FILL))
            .child(icon(Icon::Check, u(size * 0.72), color(MENU_CARD)))
    } else {
        b.border_1().border_color(color(CHECKBOX_BORDER))
    }
}

/// Fenced code: raised, rounded, language label on top, long lines scroll inside the block.
fn code_block(lang: Option<&str>, text: &str, cx: Ctx, path: &str) -> AnyElement {
    let pad = cx.size * 0.85;
    let label = lang.filter(|l| !l.is_empty()).map(|l| {
        mono(TYPE_MONO_TINY, TEXT_HINT)
            .px(u(pad))
            .pt(u(cx.size * 0.6))
            .child(SharedString::from(l.to_string()))
    });
    let body = mono(cx.size * MD_CODE, TEXT_PROSE)
        .line_height(gpui::relative(1.55))
        .flex_none()
        .px(u(pad))
        .py(u(cx.size * 0.7))
        .child(SharedString::from(text.trim_end_matches('\n').to_string()));
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(u(8.))
        .bg(color(WINDOW_RAISED))
        .flex()
        .flex_col()
        .children(label)
        .child(
            div()
                .id(SharedString::from(format!("code{path}")))
                .w_full()
                .overflow_x_scroll()
                .child(body),
        )
        .into_any_element()
}

fn table(header: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>], cx: Ctx) -> AnyElement {
    let n = header
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let size = cx.size * 0.93;
    let row = |cells: &[Vec<Inline>], head: bool, last: bool| {
        let r = div().w_full().flex().children((0..n).map(|c| {
            let inl = cells.get(c).map(Vec::as_slice).unwrap_or(&[]);
            let p = prose_of(inl, cx, size).truncate();
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .px(u(size * 0.75))
                .py(u(size * 0.45))
                .child(if head {
                    p.weight(WEIGHT_SEMIBOLD).color(TEXT)
                } else {
                    p
                })
        }));
        let r = if last {
            r
        } else {
            r.border_b_1().border_color(color(WINDOW_HAIRLINE))
        };
        if head { r.bg(color(WINDOW_RAISED)) } else { r }
    };
    let count = rows.len();
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(u(8.))
        .border_1()
        .border_color(color(WINDOW_HAIRLINE))
        .child(row(header, true, count == 0))
        .children(
            rows.iter()
                .enumerate()
                .map(|(i, r)| row(r, false, i + 1 == count)),
        )
        .into_any_element()
}
