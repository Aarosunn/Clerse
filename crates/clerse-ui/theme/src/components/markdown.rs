use super::md_table::md_table;
use super::new_parts::{Light, NextLight};
use super::reply_formula::{FixButton, FormulaButtons, ReplyFormula, fix_of};
use super::*;
use crate::icons::{Icon, icon};
use crate::sprig::{self, Piece, PieceLook};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledText, TextAlign,
    Window, div,
};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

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

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ListItem {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Block {
    FileHead(Vec<Inline>),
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
    Table(Box<Table>),
    Formula(String),
    Sprig(Piece),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Table {
    pub align: Vec<Align>,
    pub header: Vec<Vec<Inline>>,
    pub rows: Vec<Vec<Vec<Inline>>>,
}

pub fn text_bytes<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> usize {
    blocks.into_iter().map(block_bytes).sum()
}

pub fn block_text(b: &Block) -> String {
    let words = |v: &[Inline]| v.iter().map(|i| i.text.as_str()).collect::<String>();
    let first = |v: &[Block]| {
        (v.iter().map(block_text))
            .find(|t| !t.trim().is_empty())
            .unwrap_or_default()
    };
    match b {
        Block::FileHead(v) | Block::Paragraph(v) | Block::Heading { inlines: v, .. } => words(v),
        Block::List { items, .. } => (items.first()).map_or(String::new(), |i| first(&i.blocks)),
        Block::CodeBlock { text, .. }
        | Block::Formula(text)
        | Block::Sprig(Piece { source: text, .. }) => text.clone(),
        Block::Quote(inner) => first(inner),
        Block::Rule => String::new(),
        Block::Table(t) => {
            let cells: Vec<String> = t.header.iter().map(|c| words(c)).collect();
            cells.join(" ")
        }
    }
}

pub fn formulas_in<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<&'a str> {
    let mut found = vec![];
    for b in blocks {
        match b {
            Block::Formula(source) => found.push(source.as_str()),
            Block::Quote(inner) => found.extend(formulas_in(inner)),
            Block::List { items, .. } => {
                found.extend(items.iter().flat_map(|i| formulas_in(&i.blocks)));
            }
            _ => {}
        }
    }
    found
}

pub fn inlines_bytes(v: &[Inline]) -> usize {
    v.iter().map(|i| i.text.len()).sum()
}

pub fn block_bytes(b: &Block) -> usize {
    match b {
        Block::FileHead(v) | Block::Paragraph(v) | Block::Heading { inlines: v, .. } => {
            inlines_bytes(v)
        }
        Block::List { items, .. } => items.iter().map(|i| text_bytes(&i.blocks)).sum(),
        Block::CodeBlock { text, .. }
        | Block::Formula(text)
        | Block::Sprig(Piece { source: text, .. }) => text.len(),
        Block::Quote(inner) => text_bytes(inner),
        Block::Rule => 0,
        Block::Table(t) => {
            let cells = |r: &Vec<Vec<Inline>>| r.iter().map(|c| inlines_bytes(c)).sum::<usize>();
            cells(&t.header) + t.rows.iter().map(cells).sum::<usize>()
        }
    }
}

pub const MD_BLOCK_GAP: f32 = 0.6;

#[derive(PartialEq)]
struct Measures {
    headings: [f32; 3],
    heading_line: Option<f32>,
    heading_top: f32,
    block_gap: f32,
    item_gap: f32,
    in_item_gap: f32,
    marker: f32,
    marker_gap: f32,
    checkbox: f32,
    code: f32,
    code_line: f32,
    right: f32,
}

static REPLY: Measures = Measures {
    headings: [1.45, 1.22, 1.08],
    heading_line: None,
    heading_top: 0.5,
    block_gap: MD_BLOCK_GAP,
    item_gap: 0.2,
    in_item_gap: MD_BLOCK_GAP,
    marker: 0.9,
    marker_gap: 0.45,
    checkbox: 1.,
    code: MD_CODE_TYPE,
    code_line: MD_CODE_LINE,
    right: 3.,
};

static NOTE: Measures = Measures {
    headings: [19. / TYPE_BODY, 16. / TYPE_BODY, 1.],
    heading_line: Some(1.35),
    heading_top: 8. / TYPE_BODY,
    block_gap: NOTE_BLOCK_GAP / TYPE_BODY,
    item_gap: 4. / TYPE_BODY,
    in_item_gap: 4. / TYPE_BODY,
    marker: 18. / TYPE_BODY,
    marker_gap: 6. / TYPE_BODY,
    checkbox: 16. / TASK_BOX / TYPE_BODY,
    code: 12. / TYPE_BODY,
    code_line: 1.6,
    right: 0.,
};

pub const NOTE_LINE: f32 = 1.6;
pub const NOTE_BLOCK_GAP: f32 = 10.;
pub const NOTE_PAD: (f32, f32) = (16., 14.);
pub const NOTE_HINT: &str = "Write a note";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartsBefore {
    pub texts: usize,
    pub checkboxes: usize,
}

struct NoteParts {
    texts: DrawnTexts,
    before: PartsBefore,
    checkboxes: Cell<usize>,
    edition: usize,
    on_tick: ItemHandler,
}

const LEAST_TARGET: Pixels = gpui::px(16.);

impl NoteParts {
    fn checkbox(&self, drawn: Div, row_height: f32) -> Div {
        let nth = self.checkboxes.get();
        self.checkboxes.set(nth + 1);
        let on = self.on_tick.clone();
        let target = div()
            .id(SharedString::from(format!(
                "md-checkbox-{}-{nth}",
                self.edition
            )))
            .flex_none()
            .size(LEAST_TARGET)
            .min_w_full()
            .min_h_full()
            .max_w(u(row_height))
            .max_h(u(row_height))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |e, _, cx| {
                if e.click_count == 2 {
                    cx.stop_propagation();
                }
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on(nth, window, cx);
            });
        let around = (div().absolute().inset_0().flex())
            .items_center()
            .justify_center()
            .child(target);
        div().relative().flex_none().child(drawn).child(around)
    }
}

pub fn note_words(blocks: &Blocks) -> Markdown {
    let mut words = markdown_shared(blocks.clone(), TYPE_BODY).line(NOTE_LINE);
    words.cx.measures = &NOTE;
    words
}

pub fn note_page(words: Markdown, hint: SharedString) -> Div {
    let (x, y) = NOTE_PAD;
    let page = (div().flex_grow_1().flex_shrink_0().px(u(x)).py(u(y))).cursor_text();
    if words.blocks.is_empty() {
        let words = text(TYPE_BODY, NOTE_PLACEHOLDER).line_height(gpui::relative(NOTE_LINE));
        return page.child(words.child(hint));
    }
    page.child(words)
}

#[derive(Clone, Copy)]
struct Ctx<'a> {
    size: f32,
    color: u32,
    agent: AgentLook,
    line: f32,
    growing: bool,
    measures: &'static Measures,
    note: Option<&'a NoteParts>,
    figures: Option<&'a DrawFigure>,
    formulas: Option<&'a FormulaButtons>,
    at_rest: bool,
    lights: Option<&'a NextLight>,
    marker_room: f32,
    lit_above: f32,
}

impl Ctx<'static> {
    fn look(self) -> impl PartialEq {
        let Ctx {
            size,
            color,
            agent,
            line,
            growing,
            measures,
            note: _,
            figures: _,
            formulas: _,
            at_rest: _,
            lights: _,
            marker_room: _,
            lit_above: _,
        } = self;
        (size, color, agent, line, growing, measures)
    }
}

impl Ctx<'_> {
    fn next_light(self) -> Option<Light> {
        self.lights.and_then(NextLight::take)
    }

    fn at_end(self, last: bool) -> Self {
        Ctx {
            growing: self.growing && last,
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockSpan {
    pub shown: Range<usize>,
    pub above: f64,
    pub below: f64,
    pub beside: Range<usize>,
}

pub type BlockSeen = Rc<dyn Fn(usize, Pixels)>;

#[derive(IntoElement)]
pub struct Markdown {
    blocks: Blocks,
    cx: Ctx<'static>,
    note: Option<NoteParts>,
    new: NewParts,
    fade: Option<Fade>,
    id: ElementId,
    span: Option<BlockSpan>,
    seen: Option<BlockSeen>,
    trail: Option<Trail>,
    kept: Option<f32>,
    growing: bool,
    figures: Option<DrawFigure>,
    formulas: Option<FormulaButtons>,
}

struct BlockShows {
    blocks: Blocks,
    i: usize,
    cx: Ctx<'static>,
    path: SharedString,
    figures: Option<DrawFigure>,
    formulas: Option<FormulaButtons>,
}

impl PartialEq for BlockShows {
    fn eq(&self, other: &Self) -> bool {
        (self.i, self.cx.look(), &self.path) == (other.i, other.cx.look(), &other.path)
            && same_figures(self.figures.as_ref(), other.figures.as_ref())
            && same_block(&self.blocks[self.i], &other.blocks[self.i])
            && (self.formulas == other.formulas || formulas_in([&self.blocks[self.i]]).is_empty())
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
            agent: AgentLook::Claude,
            line: PROSE_LINE,
            growing: false,
            measures: &REPLY,
            note: None,
            figures: None,
            formulas: None,
            at_rest: false,
            lights: None,
            marker_room: 0.,
            lit_above: LIT_AROUND,
        },
        note: None,
        new: NewParts::default(),
        fade: None,
        id: "md".into(),
        span: None,
        seen: None,
        trail: None,
        kept: None,
        growing: false,
        figures: None,
        formulas: None,
    }
}

impl Markdown {
    pub fn color(mut self, c: u32) -> Self {
        self.cx.color = c;
        self
    }
    pub fn agent(mut self, agent: AgentLook) -> Self {
        self.cx.agent = agent;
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
    pub fn span(mut self, span: Option<BlockSpan>) -> Self {
        self.span = span;
        self
    }
    pub fn editable(
        mut self,
        texts: &DrawnTexts,
        before: PartsBefore,
        edition: usize,
        on_tick: ItemHandler,
    ) -> Self {
        self.note = Some(NoteParts {
            texts: texts.clone(),
            before,
            checkboxes: Cell::default(),
            edition,
            on_tick,
        });
        self
    }
    pub fn on_block_height(mut self, f: BlockSeen) -> Self {
        self.seen = Some(f);
        self
    }
    pub fn kept(mut self, within: f32) -> Self {
        self.kept = Some(within);
        self
    }
    pub fn growing(mut self, growing: bool) -> Self {
        self.growing = growing;
        self
    }
    pub fn new_parts(mut self, new: &NewParts) -> Self {
        self.new = new.clone();
        self
    }
    pub fn figures(mut self, draw: Option<DrawFigure>) -> Self {
        self.figures = draw;
        self
    }
    pub fn formulas(mut self, buttons: Option<FormulaButtons>) -> Self {
        self.formulas = buttons;
        self
    }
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
        let place = |i: usize, shown: bool, draw: Draw| {
            let lights = self.new.that_shine(i);
            if self.kept.is_none() && self.seen.is_none() {
                return draw(lights.as_ref());
            }
            let shows = BlockShows {
                blocks: blocks.clone(),
                i,
                cx: self.cx,
                path: base.clone(),
                figures: self.figures.clone(),
                formulas: self.formulas.clone(),
            };
            let within = u(self.kept.unwrap_or(0.)).to_pixels(rem);
            let mut el = gpui::kept(("block", i), within, shows, kept_block);
            let last = i + 1 == blocks.len();
            let keeps = self.kept.is_some() && !(last && (self.growing || changing));
            if !keeps || !shown {
                el = el.instead(draw(lights.as_ref()));
            }
            if let Some(seen) = self.seen.clone() {
                el = el.on_height(move |h| seen(i, h));
            }
            el.into_any_element()
        };
        let cx = Ctx {
            growing: self.growing || self.fade.is_some(),
            note: self.note.as_ref(),
            figures: self.figures.as_ref(),
            formulas: self.formulas.as_ref(),
            ..self.cx
        };
        if let Some(note) = &self.note {
            note.texts.start_at(note.before.texts);
            note.checkboxes.set(note.before.checkboxes);
        }
        let column = if self.span.is_none() && self.seen.is_none() {
            blocks_gap(
                (self.blocks.len(), self.blocks.iter()),
                cx,
                self.fade,
                &path,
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
        (div().id(self.id.clone()).w_full())
            .pr(u(self.cx.measures.right))
            .child(column)
    }
}

type Draw<'a> = &'a mut dyn FnMut(Option<&NextLight>) -> AnyElement;
type Place<'a> = &'a dyn Fn(usize, bool, Draw) -> AnyElement;

fn kept_block(shows: &BlockShows, _: &mut Window, _: &mut App) -> AnyElement {
    let path = format!("{}.{}", shows.path, shows.i);
    let b = &shows.blocks[shows.i];
    let cx = Ctx {
        figures: shows.figures.as_ref(),
        formulas: shows.formulas.as_ref(),
        ..shows.cx
    };
    block(b, cx, None, shows.i == 0, &path, None)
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
    let mut build = |i: usize, cx: Ctx| {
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
        .map(|i| place(i, true, &mut |lights| build(i, Ctx { lights, ..cx })))
        .collect();
    let unseen = Ctx {
        note: None,
        at_rest: true,
        ..cx
    };
    let beside: Vec<_> = (span.beside.start..span.beside.end.min(bs.len()))
        .map(|i| place(i, false, &mut |lights| build(i, Ctx { lights, ..unseen })))
        .collect();
    div()
        .relative()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(cx.size * cx.measures.block_gap))
        .children((shown.start > 0).then(|| blank(span.above)))
        .children(built)
        .children((shown.end < bs.len()).then(|| blank(span.below)))
        .children((!beside.is_empty()).then(|| {
            let column = (div().absolute().top_0().left_0().w_full())
                .flex()
                .flex_col()
                .gap(u(cx.size * cx.measures.block_gap))
                .children(beside);
            (div().absolute().top_0().left_0().w_full().h_0())
                .overflow_hidden()
                .invisible()
                .child(column)
        }))
}

fn blocks(bs: &[Block], cx: Ctx, fade: Option<Fade>, path: &str) -> Div {
    let bs = (bs.len(), bs.iter());
    blocks_gap(bs, cx, fade, path, None, &|_, _, draw| draw(cx.lights))
}

fn blocks_gap<'a>(
    (count, bs): (usize, impl Iterator<Item = &'a Block>),
    cx: Ctx,
    fade: Option<Fade>,
    path: &str,
    mut trail: Option<Trail>,
    place: Place,
) -> Div {
    let last = count.saturating_sub(1);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(cx.size * cx.measures.block_gap))
        .children(bs.enumerate().map(|(i, b)| {
            place(i, true, &mut |lights| {
                block(
                    b,
                    Ctx { lights, ..cx }.at_end(i == last),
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
        .agent(cx.agent)
        .line(cx.line)
        .flush()
        .inlines(inlines)
        .noted(cx.note.map(|note| note.texts.next()))
}

const LIT_AROUND: f32 = 4.;
const LIT_ABOVE_IN_LIST: f32 = 1.;
const LIT_RADIUS: f32 = 5.;

fn lit(el: impl IntoElement, cx: Ctx, marker_room: f32) -> AnyElement {
    let Some(light) = cx.next_light() else {
        return el.into_any_element();
    };
    let behind = (div().absolute())
        .top(u(-cx.lit_above))
        .bottom(u(-cx.lit_above))
        .left(u(-LIT_AROUND - marker_room))
        .right(u(-LIT_AROUND))
        .child(light.rounded(LIT_RADIUS));
    (div().relative().w_full())
        .child(behind)
        .child(el)
        .into_any_element()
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
        let words = prose_of(inl, cx, cx.size).fade(fade).trail(trail);
        let marker_room = if first { cx.marker_room } else { 0. };
        return lit(words, cx, marker_room);
    }
    if let Block::List {
        ordered,
        start,
        items,
    } = b
        && trail.as_ref().is_some_and(|t| t.goes_into(b))
    {
        return list(*ordered, *start, items, cx, fade, path, trail).into_any_element();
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
        Block::FileHead(inl) => {
            let quiet = Ctx {
                color: TEXT_SECONDARY,
                ..cx
            };
            lit(prose_of(inl, quiet, cx.size).fade(fade), cx, 0.)
        }
        Block::Paragraph(inl) => prose_of(inl, cx, cx.size).fade(fade).into_any_element(),
        Block::Heading { level, inlines } => {
            let nth = usize::from(*level).saturating_sub(1);
            let k = cx.measures.headings.get(nth).copied().unwrap_or(1.);
            let top = if first {
                0.
            } else {
                cx.size * cx.measures.heading_top
            };
            let cx = Ctx {
                color: TEXT,
                line: cx.measures.heading_line.unwrap_or(cx.line),
                ..cx
            };
            let words = prose_of(inlines, cx, cx.size * k)
                .weight(WEIGHT_SEMIBOLD)
                .fade(fade);
            div()
                .pt(u(top))
                .child(lit(words, cx, 0.))
                .into_any_element()
        }
        Block::List {
            ordered,
            start,
            items,
        } => list(*ordered, *start, items, cx, fade, path, None).into_any_element(),
        Block::CodeBlock { lang, text } => {
            let code = code_block(lang.as_deref(), text, cx, path, cx.next_light());
            match (cx.figures).filter(|_| is_figure(lang.as_deref())) {
                Some(draw) => draw(FigureBlock {
                    path,
                    source: text,
                    ended: !cx.growing,
                    size: cx.size,
                    agent: cx.agent,
                    code,
                    slot: cx.note.and_then(|note| note.texts.newest()),
                }),
                None => code,
            }
        }
        Block::Quote(inner) => div()
            .pl(u(cx.size * 0.9))
            .border_l(u(2.))
            .border_color(color(cx.agent.grey(QUOTE_LINE)))
            .child(blocks(
                inner,
                Ctx {
                    color: TEXT_SECONDARY,
                    marker_room: 0.,
                    ..cx
                },
                fade,
                path,
            ))
            .into_any_element(),
        Block::Rule => {
            let rule = div()
                .w_full()
                .h(u(cx.size * 0.6 + 1.))
                .pt(u(cx.size * 0.3))
                .child(div().h(gpui::px(1.)).bg(color(cx.agent.grey(CHAT_LINE))));
            lit(rule, cx, 0.)
        }
        Block::Table(t) => {
            let id = SharedString::from(format!("table{path}"));
            let prose = |inlines: &[Inline], size| prose_of(inlines, cx, size);
            md_table(id, t, cx.size, cx.agent, cx.growing, prose, || {
                cx.next_light()
            })
            .into_any_element()
        }
        Block::Formula(source) => {
            let button = cx.formulas.map(|formulas| FixButton {
                fix: fix_of(&formulas.fixes, source),
                on_click: formulas.on_click.clone(),
                agent: cx.agent,
                at_rest: cx.at_rest,
            });
            let or_code = match button {
                None => code_block(None, source, cx, path, None),
                Some(_) => {
                    let id = SharedString::from(format!("code{path}"));
                    let into = cx.agent.grey(CHAT_RAISED);
                    sideways(id, div().flex_1().min_w_0(), code_text(source, cx))
                        .fades(into, MD_CODE_FADE * cx.size)
                        .into_any_element()
                }
            };
            let formula = ReplyFormula {
                source: source.clone().into(),
                size: cx.size,
                color: cx.color,
                id: path.to_string().into(),
                or_code,
                button,
            };
            lit(formula, cx, 0.)
        }
        Block::Sprig(piece) => {
            let drawn = DrawnPiece {
                sprig: piece.sprig,
                look: PieceLook {
                    id: path.to_string().into(),
                    source: piece.source.clone().into(),
                    size: cx.size,
                    color: cx.color,
                    agent: cx.agent,
                },
                or_code: code_block(None, &piece.source, cx, path, None),
            };
            lit(drawn, cx, 0.)
        }
    }
}

#[derive(IntoElement)]
struct DrawnPiece {
    sprig: &'static str,
    look: PieceLook,
    or_code: AnyElement,
}

impl RenderOnce for DrawnPiece {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let half = (sprig::on().iter()).find(|half| half.text.about.name == self.sprig);
        let drawn = half.and_then(|half| (half.draw)(&self.look, window, cx));
        drawn.unwrap_or(self.or_code)
    }
}

fn list(
    ordered: bool,
    start: u64,
    items: &[ListItem],
    cx: Ctx,
    fade: Option<Fade>,
    path: &str,
    mut trail: Option<Trail>,
) -> Div {
    let lh = cx.size * cx.line;
    let end = start.saturating_add(items.len() as u64);
    let digits = end.to_string().len() as f32;
    let marker_w = if ordered {
        cx.size * (0.62 * digits + 0.5).max(cx.measures.marker)
    } else {
        cx.size * cx.measures.marker
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(u(cx.size * cx.measures.item_gap))
        .children(items.iter().enumerate().map(move |(i, it)| {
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
                (Some(done), _) => {
                    let drawn = task_box(done, cx.size * cx.measures.checkbox, cx.agent);
                    mark().child(match cx.note {
                        Some(note) => {
                            let row_height = lh + cx.size * cx.measures.item_gap;
                            note.checkbox(drawn, row_height).into_any_element()
                        }
                        None => drawn.into_any_element(),
                    })
                }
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
            let cx = Ctx {
                marker_room: marker_w + cx.size * cx.measures.marker_gap,
                lit_above: LIT_ABOVE_IN_LIST,
                ..cx.at_end(i + 1 == items.len())
            };
            let trail = trail.take_if(|_| i + 1 == items.len());
            let (path, bs) = (format!("{path}.{i}"), (it.blocks.len(), it.blocks.iter()));
            let words = blocks_gap(bs, cx, fade, &path, trail, &|_, _, draw| draw(cx.lights))
                .gap(u(cx.size * cx.measures.in_item_gap));
            div()
                .w_full()
                .flex()
                .flex_row_reverse()
                .gap(u(cx.size * cx.measures.marker_gap))
                .child(words.flex_1())
                .child(mark)
        }))
}

const TASK_BOX: f32 = 0.95;
pub(super) const MD_CODE_RADIUS: f32 = 8.;
pub(super) const MD_CODE_PAD_X: f32 = 0.85;
pub(super) const MD_CODE_PAD_Y: f32 = 0.7;
pub(super) const MD_CODE_TYPE: f32 = 0.9;
pub(super) const MD_CODE_LINE: f32 = 1.55;
const MD_CODE_FADE: f32 = 24. / TYPE_BODY;

pub(super) fn task_box(done: bool, size: f32, agent: AgentLook) -> Div {
    let b = div()
        .size(u(size * TASK_BOX))
        .flex_none()
        .rounded(u(size * 0.28))
        .flex()
        .items_center()
        .justify_center();
    if done {
        b.bg(color(CHECKBOX_FILL))
            .child(icon(Icon::Check, u(size * 0.72), color(MENU_CARD)))
    } else {
        b.border_1()
            .border_color(color(agent.grey(CHECKBOX_BORDER)))
    }
}

fn code_block(
    lang: Option<&str>,
    text: &str,
    cx: Ctx,
    path: &str,
    light: Option<Light>,
) -> AnyElement {
    let pad = cx.size * MD_CODE_PAD_X;
    let label = lang.filter(|l| !l.is_empty()).map(|l| {
        mono(TYPE_MONO_TINY, TEXT_HINT)
            .px(u(pad))
            .pt(u(cx.size * 0.6))
            .child(SharedString::from(l.to_string()))
    });
    let body = code_text(text, cx);
    let frame = div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(u(MD_CODE_RADIUS))
        .bg(color(cx.agent.grey(CHAT_RAISED)))
        .relative()
        .flex()
        .flex_col()
        .children(light.map(|light| light.rounded(MD_CODE_RADIUS)))
        .children(label);
    sideways(SharedString::from(format!("code{path}")), frame, body).into_any_element()
}

fn code_text(text: &str, cx: Ctx) -> Div {
    let code = StyledText::new(text.trim_end_matches('\n').to_string());
    if let Some(note) = cx.note {
        let slot = note.texts.next();
        slot.fill(code.layout(), TextAlign::Left, vec![], vec![]);
    }
    mono(cx.size * cx.measures.code, TEXT_PROSE)
        .line_height(gpui::relative(cx.measures.code_line))
        .flex_none()
        .min_w_full()
        .whitespace_nowrap()
        .px(u(cx.size * MD_CODE_PAD_X))
        .py(u(cx.size * MD_CODE_PAD_Y))
        .child(code)
}
