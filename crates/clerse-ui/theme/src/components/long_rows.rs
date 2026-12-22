//! A long column of rows of which only those that show are built: a diff, a file, an output.
//!
//! Where a row stands follows from the heights of those above it, so all heights are known without
//! laying anything out: [`RowText`] counts the lines a text wraps to, by the same rule as gpui. Code
//! is set in one width, so for most lines that is a division; a line with letters from other fonts is
//! shaped once and remembered. A row that shows is laid out by gpui; if it turns out taller or
//! shorter than thought, its real height counts from the next frame on.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, LineLayout, LineWrapper, Pixels, Style, TextRun,
    Window, black, font, px, size,
};

use crate::tokens::mono_font;

/// The rows of a [`LongRows`]. Lengths are in window px.
pub trait RowSource: 'static {
    fn count(&self) -> usize;
    /// Whether these are the rows of `was`, drawn alike: what is known of those is then kept, and
    /// `was` with it.
    fn same(&self, was: &Self) -> bool;
    /// Called once on rows that are to be kept, before the methods below.
    fn prepare(&mut self) {}
    /// How tall row `i` is in a column this wide.
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32;
    /// Whether the height of row `i` hangs on no text, but also counts its margins.
    fn fixed(&self, _: usize) -> bool {
        false
    }
    /// How wide the column is by itself. Rows that wrap have no width of their own: they take what
    /// they are given.
    fn width(&self, _: &mut RowText) -> f32 {
        0.
    }
    fn row(&self, i: usize) -> AnyElement;
}

/// A character and where it starts, in font sizes.
type Placed = (char, f32);

/// Counts the lines a text in the code font takes.
pub struct RowText<'a> {
    window: &'a Window,
    rem: Pixels,
    widths: Widths,
    shaped: &'a mut HashMap<Box<str>, Rc<(Vec<Placed>, f32)>>,
}

/// How wide the code font is, in font sizes: its characters, and a tab.
#[derive(Clone, Copy)]
struct Widths {
    char: f32,
    tab: f32,
}

impl RowText<'_> {
    /// `design_px` in window px (see [`crate::tokens::u`]).
    pub fn u(&self, design_px: f32) -> f32 {
        design_px / 16. * f32::from(self.rem)
    }

    /// How many lines `text` takes at `size` design px when it wraps at `width` window px.
    pub fn lines(&mut self, text: &str, size: f32, width: f32) -> usize {
        let em = self.u(size);
        let width = width / em;
        let Some(end) = self.widths.of(text) else {
            let shaped = self.shaped(text);
            return wrapped(shaped.0.iter().copied(), shaped.1, width);
        };
        if end <= width {
            return 1;
        }
        let (mut chars, mut tabs) = (0, 0);
        let glyphs = text.chars().map(|c| {
            let at = self.widths.sum(chars, tabs);
            match c {
                '\t' => tabs += 1,
                _ => chars += 1,
            }
            (c, at)
        });
        wrapped(glyphs, end, width)
    }

    /// How wide `text` is on one line, in window px.
    pub fn width(&mut self, text: &str, size: f32) -> f32 {
        let ems = (self.widths.of(text)).unwrap_or_else(|| self.shaped(text).1);
        // As a text's element rounds its width.
        (ems * self.u(size)).ceil()
    }

    fn shaped(&mut self, text: &str) -> Rc<(Vec<Placed>, f32)> {
        if let Some(shaped) = self.shaped.get(text) {
            return shaped.clone();
        }
        let line = shape(text, self.window);
        let glyphs = (line.runs.iter().flat_map(|run| &run.glyphs))
            .filter_map(|g| Some((text[g.index..].chars().next()?, g.position.x / EM)))
            .collect();
        let shaped = Rc::new((glyphs, line.width / EM));
        self.shaped.insert(text.into(), shaped.clone());
        shaped
    }
}

/// The size text is shaped at to be measured.
const EM: Pixels = px(16.);

fn shape(text: &str, window: &Window) -> std::sync::Arc<LineLayout> {
    let run = TextRun {
        len: text.len(),
        font: font(mono_font()),
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().layout_line(text, EM, &[run], None)
}

impl Widths {
    fn new(window: &Window) -> Widths {
        Widths {
            char: shape("0", window).width / EM,
            tab: shape("\t", window).width / EM,
        }
    }

    fn sum(self, chars: usize, tabs: usize) -> f32 {
        chars as f32 * self.char + tabs as f32 * self.tab
    }

    /// How wide `text` is; `None` if some of it is not in the code font.
    fn of(self, text: &str) -> Option<f32> {
        let known = (text.bytes()).all(|b| matches!(b, b'\t' | b' '..=b'~'));
        let tabs = text.bytes().filter(|b| *b == b'\t').count();
        known.then(|| self.sum(text.len() - tabs, tabs))
    }
}

/// How many lines glyphs that end at `end` take when they wrap at `width`: gpui's
/// `LineLayout::compute_wrap_boundaries`, counted only.
fn wrapped(glyphs: impl Iterator<Item = Placed>, end: f32, width: f32) -> usize {
    let mut glyphs = glyphs.enumerate().peekable();
    let (mut lines, mut line_start, mut line_x) = (1, 0, 0.);
    // Where the line may break: after a space, or before a sign that is no part of a word.
    let mut candidate = None;
    let (mut started, mut before) = (false, '\0');
    while let Some((i, (c, x))) = glyphs.next() {
        if c != ' ' {
            if started && (before == ' ' || !LineWrapper::is_word_char(c)) {
                candidate = Some((i, x));
            }
            started = true;
        }
        let next = glyphs.peek().map_or(end, |(_, (_, x))| *x);
        if next - line_x > width && i > line_start {
            (line_start, line_x) = candidate.take().unwrap_or((i, x));
            lines += 1;
        }
        before = c;
    }
    lines
}

/// What is known of the rows from frame to frame.
pub struct KeptRows<S> {
    source: S,
    rem: Pixels,
    widths: Option<Widths>,
    shaped: HashMap<Box<str>, Rc<(Vec<Placed>, f32)>>,
    /// Rows that are not as tall as thought, by the bits of the column's width.
    real: HashMap<(usize, u32), f32>,
    /// The rows as placed at the widths of late, the newest last: a layout asks for more than one.
    columns: Vec<Column>,
    /// How wide the column is by itself.
    natural: Option<f32>,
}

/// The rows in a column this wide: where each starts; one more: where the last ends.
struct Column {
    width: f32,
    tops: Vec<f32>,
}

/// So many widths are kept.
const COLUMNS: usize = 4;

impl Column {
    fn height(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.)
    }

    /// The rows that reach into `lo..hi`.
    fn between(&self, lo: f32, hi: f32) -> std::ops::Range<usize> {
        let rows = self.tops.len() - 1;
        let first = (self.tops.partition_point(|top| *top <= lo)).saturating_sub(1);
        let end = self.tops.partition_point(|top| *top < hi);
        first..end.min(rows).max(first)
    }

    /// Makes row `i` this tall.
    fn shift(&mut self, i: usize, height: f32) {
        let by = height - (self.tops[i + 1] - self.tops[i]);
        for top in &mut self.tops[i + 1..] {
            *top += by;
        }
    }
}

impl<S: RowSource> KeptRows<S> {
    fn new(mut source: S) -> Self {
        source.prepare();
        KeptRows {
            source,
            rem: px(0.),
            widths: None,
            shaped: HashMap::new(),
            real: HashMap::new(),
            columns: vec![],
            natural: None,
        }
    }

    fn text<'a>(&'a mut self, window: &'a Window) -> (&'a S, RowText<'a>) {
        let text = RowText {
            window,
            rem: self.rem,
            widths: *self.widths.get_or_insert_with(|| Widths::new(window)),
            shaped: &mut self.shaped,
        };
        (&self.source, text)
    }

    fn set_rem(&mut self, rem: Pixels) {
        if self.rem != rem {
            self.rem = rem;
            self.natural = None;
            self.columns.clear();
            self.real.clear();
        }
    }

    fn natural(&mut self, window: &Window) -> f32 {
        if self.natural.is_none() {
            let (source, mut text) = self.text(window);
            self.natural = Some(source.width(&mut text));
        }
        self.natural.unwrap_or(0.)
    }

    /// The rows in a column this wide.
    fn place(&mut self, width: f32, window: &Window) -> &mut Column {
        let known = self.columns.iter().position(|c| c.width == width);
        let column = match known {
            Some(at) => self.columns.remove(at),
            None => self.placed(width, window),
        };
        if self.columns.len() == COLUMNS {
            self.columns.remove(0);
        }
        self.columns.push(column);
        self.columns.last_mut().expect("just pushed")
    }

    fn placed(&mut self, width: f32, window: &Window) -> Column {
        let mut tops = Vec::with_capacity(self.source.count() + 1);
        let mut top = 0.;
        tops.push(top);
        let (source, mut text) = self.text(window);
        for i in 0..source.count() {
            top += source.height(i, width, &mut text);
            tops.push(top);
        }
        let mut column = Column { width, tops };
        for ((i, at), real) in &self.real {
            if *at == width.to_bits() {
                column.shift(*i, *real);
            }
        }
        column
    }

    /// The width that was laid out where the bounds, which are rounded, are `width` wide.
    fn laid(&self, width: f32) -> f32 {
        let off = |c: &&Column| (c.width - width).abs();
        let nearest = self.columns.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        (nearest.filter(|c| off(c) <= 1.)).map_or(width, |c| c.width)
    }
}

/// See the module's head. It is as tall as all its rows, and as wide as its column makes it: stretch
/// it.
pub struct LongRows<S> {
    id: ElementId,
    source: Option<S>,
    pad_top: f32,
}

/// A column of `source`'s rows; `id` tells it from others in the same window.
pub fn long_rows<S: RowSource>(id: impl Into<ElementId>, source: S) -> LongRows<S> {
    LongRows {
        id: id.into(),
        source: Some(source),
        pad_top: 0.,
    }
}

impl<S: RowSource> LongRows<S> {
    /// Every row, as a plain column would hold them: what tests compare this element with.
    pub fn into_rows(self) -> Vec<AnyElement> {
        let mut source = self.source.expect("not drawn yet");
        source.prepare();
        (0..source.count()).map(|i| source.row(i)).collect()
    }

    /// Room above the first row, in design px. (Around the column it would be rounded to a pixel
    /// by itself.)
    pub fn pad_top(mut self, design_px: f32) -> Self {
        self.pad_top = design_px;
        self
    }
}

impl<S: RowSource> IntoElement for LongRows<S> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<S: RowSource> Element for LongRows<S> {
    type RequestLayoutState = (LayoutId, Rc<RefCell<KeptRows<S>>>);
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let source = self.source.take().expect("laid out once");
        let id = id.expect("it has an id");
        let kept = window.with_element_state(id, |kept: Option<Rc<RefCell<KeptRows<S>>>>, _| {
            let kept = kept
                .filter(|kept| source.same(&kept.borrow().source))
                .unwrap_or_else(|| Rc::new(RefCell::new(KeptRows::new(source))));
            (kept.clone(), kept)
        });
        let rem = window.rem_size();
        kept.borrow_mut().set_rem(rem);
        let pad_top = self.pad_top / 16. * rem;
        let style = Style {
            flex_shrink: 0.,
            ..Style::default()
        };
        let rows = kept.clone();
        let layout = window.request_measured_layout(style, move |known, available, window, _| {
            let mut rows = rows.borrow_mut();
            // As a text does, it asks for no more than its own width while none is set: a column
            // that is filled to its edge then counts as laid out (taffy's cache), before the
            // `w_full` in it have their width.
            let (width, column) = match (known.width, available.width) {
                (Some(width), _) => (width.into(), width.into()),
                (None, AvailableSpace::Definite(room)) => {
                    let room = f32::from(room);
                    (rows.natural(window).min(room), room)
                }
                // By itself no row wraps.
                (None, _) => (rows.natural(window), f32::INFINITY),
            };
            size(px(width), px(rows.place(column, window).height()) + pad_top)
        });
        (layout, (layout, kept))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (layout, kept): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let mut kept = kept.borrow_mut();
        let pad_top = self.pad_top / 16. * window.rem_size();
        let shown = window.content_mask().bounds.intersect(&bounds);
        if shown.is_empty() {
            return vec![];
        }
        let top = bounds.top() + pad_top;
        // Not the bounds' own width: a text could wrap elsewhere.
        let width = kept.laid(bounds.size.width.into());
        let column = kept.place(width, window);
        let range = column.between((shown.top() - top).into(), (shown.bottom() - top).into());
        let above = column.tops[range.start];
        let mut rows: Vec<AnyElement> = range.clone().map(|i| kept.source.row(i)).collect();
        let ids: Vec<LayoutId> = (rows.iter_mut())
            .map(|row| row.request_layout(window, cx))
            .collect();
        // One column again, under the room of the rows left out, and begun as far between two
        // device pixels as the whole one: so every row is rounded as with all of them there.
        let begin = window.layout_fraction(*layout);
        let column = |width: Option<f32>| {
            let mut style = Style {
                display: gpui::Display::Flex,
                flex_direction: gpui::FlexDirection::Column,
                ..Style::default()
            };
            if let Some(width) = width {
                style.size.width = px(width).into();
            }
            style
        };
        let mut style = column(Some(width));
        style.padding.top = (pad_top + px(above)).into();
        let rows_layout = window.request_layout(style, ids.iter().copied(), cx);
        let mut style = column(None);
        style.padding.left = begin.x.into();
        style.padding.top = begin.y.into();
        let tree = window.request_layout(style, [rows_layout], cx);
        let free = AvailableSpace::MaxContent;
        window.compute_layout(tree, size(free, free), cx);
        let mut wrong = false;
        for (i, id) in range.zip(ids) {
            let height = f32::from(window.layout_bounds(id).size.height);
            let column = kept.place(width, window);
            // Heights are drawn rounded to a device pixel, on both sides.
            let known = (height - (column.tops[i + 1] - column.tops[i])).abs() <= 1.5;
            if !known && !kept.source.fixed(i) {
                kept.place(width, window).shift(i, height);
                wrong |= kept.real.insert((i, width.to_bits()), height) != Some(height);
            }
        }
        if wrong {
            // A notify inside a draw is lost.
            let view = window.current_view();
            cx.defer(move |cx| cx.notify(view));
        }
        // What the tree begins with is in the bounds already, rounded.
        let scale = window.scale_factor();
        let begun = begin.map(|at| px((f32::from(at) * scale).round() / scale));
        let down = bounds.origin - begun - window.element_offset();
        window.with_element_offset(down, |window| {
            for row in &mut rows {
                row.prepaint(window, cx);
            }
        });
        rows
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        rows: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in rows {
            row.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
