//! Markdown blocks in the message style. The data types hold no gpui types: the parser in
//! `clerse-ui` makes them. Links are underlined but not clickable.

use super::md_table::md_table;
use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div,
};
use std::ops::Range;
use std::rc::Rc;

/// `link`: its destination.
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
    pub fn same_style(&self, o: &Inline) -> bool {
        (self.bold, self.italic, self.strike, self.code, &self.link)
            == (o.bold, o.italic, o.strike, o.code, &o.link)
    }
}

/// `task`: `Some(checked)` for `- [ ]` / `- [x]`.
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
pub fn text_bytes<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> usize {
    blocks.into_iter().map(block_bytes).sum()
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

pub const MD_H1: f32 = 1.45;
pub const MD_H2: f32 = 1.22;
pub const MD_H3: f32 = 1.08;
pub const MD_BLOCK_GAP: f32 = 0.6;
pub const MD_HEADING_TOP: f32 = 0.5;
pub const MD_ITEM_GAP: f32 = 0.2;
pub const MD_CODE: f32 = 0.9;

#[derive(Clone, Copy, PartialEq)]
struct Ctx {
    size: f32,
    color: u32,
    line: f32,
    /// More text comes at the end of these blocks.
    growing: bool,
}

impl Ctx {
    fn at_end(self, last: bool) -> Self {
        Ctx {
            growing: self.growing && last,
            ..self
        }
    }
}

/// Which of a long text's top-level blocks are built. Those before `shown` are one blank box
/// `above` px tall, those after it one `below` px tall (screen px, gaps included), so that the text
/// keeps its height.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockSpan {
    pub shown: Range<usize>,
    pub above: f64,
    pub below: f64,
    /// Blocks laid out as well, out of sight and without taking room, for their heights.
    pub beside: Range<usize>,
}

/// Told the height (screen px, not rounded) of top-level block `i` in each frame it is in.
pub type BlockSeen = Rc<dyn Fn(usize, Pixels)>;

/// `.id()` must differ between two messages that are siblings: code blocks keep their scroll
/// position under it.
#[derive(IntoElement)]
pub struct Markdown {
    blocks: Blocks,
    cx: Ctx,
    fade: Option<Fade>,
    id: ElementId,
    span: Option<BlockSpan>,
    seen: Option<BlockSeen>,
    trail: Option<Trail>,
    kept: Option<Kept>,
}

#[derive(Clone, Copy)]
struct Kept {
    within: f32,
    growing: bool,
}

struct BlockShows {
    blocks: Blocks,
    i: usize,
    cx: Ctx,
    path: SharedString,
}

impl PartialEq for BlockShows {
    fn eq(&self, other: &Self) -> bool {
        (self.i, self.cx, &self.path) == (other.i, other.cx, &other.path)
            && same_block(&self.blocks[self.i], &other.blocks[self.i])
    }
}

pub fn markdown(blocks: &[Block], size: f32) -> Markdown {
    markdown_shared(blocks.to_vec().into(), size)
}

pub fn markdown_shared(blocks: Blocks, size: f32) -> Markdown {
    Markdown {
        blocks,
        cx: Ctx {
            size,
            color: TEXT_PROSE,
            line: PROSE_LINE,
            growing: false,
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
    pub fn fade(mut self, f: Option<Fade>) -> Self {
        self.fade = f;
        self
    }
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// `None`: all of them.
    pub fn span(mut self, span: Option<BlockSpan>) -> Self {
        self.span = span;
        self
    }
    pub fn on_block_height(mut self, f: BlockSeen) -> Self {
        self.seen = Some(f);
        self
    }
    /// Keeps what each top-level block painted ([`gpui::kept`]). `within`: a width (design px) the
    /// text's follows from. `growing`: the last block is not kept, its text changes all the time.
    pub fn kept(mut self, within: f32, growing: bool) -> Self {
        self.kept = Some(Kept { within, growing });
        self
    }
    /// An element after the last word: at the end of the last block when that is a paragraph, else
    /// on a line of its own under it.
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
            if !keeps || !shown {
                el = el.instead(draw());
            }
            if let Some(seen) = self.seen.clone() {
                el = el.on_height(move |h| seen(i, h));
            }
            el.into_any_element()
        };
        let cx = Ctx {
            growing: self.fade.is_some() || self.kept.is_some_and(|kept| kept.growing),
            ..self.cx
        };
        let column = if self.span.is_none() && self.seen.is_none() {
            blocks_gap(
                (self.blocks.len(), self.blocks.iter()),
                cx,
                self.fade,
                &path,
                MD_BLOCK_GAP,
                self.trail,
                &place,
            )
        } else {
            spanned(
                &self.blocks,
                cx,
                self.fade,
                &path,
                self.span,
                self.trail,
                &place,
            )
        };
        div().id(self.id.clone()).w_full().pr(u(3.)).child(column)
    }
}

type Place<'a> = &'a dyn Fn(usize, bool, &mut dyn FnMut() -> AnyElement) -> AnyElement;

fn kept_block(shows: &BlockShows, _: &mut Window, _: &mut App) -> AnyElement {
    let path = format!("{}.{}", shows.path, shows.i);
    let b = &shows.blocks[shows.i];
    block(b, shows.cx, None, shows.i == 0, &path, None)
}

fn spanned(
    bs: &Blocks,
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
    let blank = |h: f64| (div().flex_none().h(gpui::px(h as f32))).into_any_element();
    let mut build = |i: usize| {
        block(
            &bs[i],
            cx.at_end(i == last),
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
        .children((!beside.is_empty()).then(|| {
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

fn blocks(bs: &[Block], cx: Ctx, fade: Option<Fade>, path: &str) -> Div {
    let bs = (bs.len(), bs.iter());
    blocks_gap(bs, cx, fade, path, MD_BLOCK_GAP, None, &|_, _, draw| draw())
}

/// [`blocks`], so many of them, with `gap` between them; `trail` goes after the last one.
fn blocks_gap<'a>(
    (count, bs): (usize, impl Iterator<Item = &'a Block>),
    cx: Ctx,
    fade: Option<Fade>,
    path: &str,
    gap: f32,
    mut trail: Option<Trail>,
    place: Place,
) -> Div {
    let last = count.saturating_sub(1);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(cx.size * gap))
        .children(bs.enumerate().map(|(i, b)| {
            place(i, true, &mut || {
                block(
                    b,
                    cx.at_end(i == last),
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
        Block::Table { header, rows } => {
            let id = SharedString::from(format!("table{path}"));
            let prose = |inlines: &[Inline], size| prose_of(inlines, cx, size);
            md_table(id, header, rows, cx.size, cx.growing, prose).into_any_element()
        }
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
            let cx = cx.at_end(i + 1 == items.len());
            let words = blocks(&it.blocks, cx, fade, &format!("{path}.{i}"));
            div()
                .w_full()
                .flex()
                .gap(u(cx.size * 0.45))
                .child(mark)
                .child(words.flex_1())
        }))
}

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
