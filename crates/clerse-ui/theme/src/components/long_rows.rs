use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, LineLayout, Pixels, Style, TextRun, Window, breaks_before, font,
    px, size,
};

use crate::tokens::mono_font;

mod stops;
use stops::StopRows;
pub use stops::Stops;

pub trait RowSource: 'static {
    fn count(&self) -> usize;
    fn same(&self, was: &Self) -> bool;
    fn prepare(&mut self) {}
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32;
    fn fixed(&self, _: usize) -> bool {
        false
    }
    fn width(&self, _: &mut RowText) -> f32 {
        0.
    }
    fn stops(&self) -> &[usize] {
        &[]
    }
    fn row(&self, i: usize) -> AnyElement;
}

type Placed = (char, f32);

pub struct RowText<'a> {
    window: &'a Window,
    rem: Pixels,
    widths: Widths,
    shaped: &'a mut HashMap<Box<str>, Rc<(Vec<Placed>, f32)>>,
}

#[derive(Clone, Copy)]
struct Widths {
    char: f32,
    tab: f32,
}

impl RowText<'_> {
    pub fn u(&self, design_px: f32) -> f32 {
        design_px / 16. * f32::from(self.rem)
    }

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
        let (mut chars, mut from) = (0, 0.);
        let glyphs = text.chars().map(|c| {
            let at = self.widths.end(from, chars);
            match c {
                '\t' => (chars, from) = (0, self.widths.stop(at)),
                _ => chars += 1,
            }
            (c, at)
        });
        wrapped(glyphs, end, width)
    }

    pub fn width(&mut self, text: &str, size: f32) -> f32 {
        let ems = (self.widths.of(text)).unwrap_or_else(|| self.shaped(text).1);
        (ems * self.u(size)).ceil()
    }

    pub(super) fn ems(&self, text: &str) -> f32 {
        (self.widths.of(text)).unwrap_or_else(|| shape(text, self.window).width / EM)
    }

    pub(super) fn tab_stop(&self, ems: f32) -> f32 {
        self.widths.stop(ems)
    }

    fn shaped(&mut self, text: &str) -> Rc<(Vec<Placed>, f32)> {
        if let Some(shaped) = self.shaped.get(text) {
            return shaped.clone();
        }
        let line = shape(text, self.window);
        let glyphs = (line.graphemes(text))
            .map(|(_, c, x)| (c, x / EM))
            .collect();
        let shaped = Rc::new((glyphs, line.width / EM));
        self.shaped.insert(text.into(), shaped.clone());
        shaped
    }
}

const EM: Pixels = px(16.);
const STOP_SLACK: f32 = 0.01;

fn shape(text: &str, window: &Window) -> std::sync::Arc<LineLayout> {
    let run = TextRun {
        len: text.len(),
        font: font(mono_font()),
        color: Default::default(),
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

    fn end(self, from: f32, chars: usize) -> f32 {
        from + chars as f32 * self.char
    }

    fn stop(self, at: f32) -> f32 {
        ((at / self.tab + STOP_SLACK).floor() + 1.) * self.tab
    }

    fn of(self, text: &str) -> Option<f32> {
        let known = (text.bytes()).all(|b| matches!(b, b'\t' | b' '..=b'~'));
        let mut cells = text.split('\t').map(str::len);
        let first = self.end(0., cells.next().unwrap_or(0));
        known.then(|| cells.fold(first, |at, chars| self.end(self.stop(at), chars)))
    }
}

/// How many lines glyphs that end at `end` take when they wrap at `width`: gpui's
/// `LineLayout::compute_wrap_boundaries`, counted only.
fn wrapped(glyphs: impl Iterator<Item = Placed>, end: f32, width: f32) -> usize {
    let mut glyphs = glyphs.enumerate().peekable();
    let (mut lines, mut line_start, mut line_x) = (1, 0, 0.);
    let mut candidate = None;
    let mut before = '\0';
    while let Some((i, (c, x))) = glyphs.next() {
        if breaks_before(before, c) {
            candidate = Some((i, x));
        }
        let next = glyphs.peek().map_or(end, |(_, (_, x))| *x);
        let hangs = c == ' ' && before != ' ';
        if next - line_x > width && i > line_start && !hangs {
            (line_start, line_x) = candidate.take().unwrap_or((i, x));
            lines += 1;
        }
        before = c;
    }
    lines
}

pub struct KeptRows<S> {
    source: S,
    rem: Pixels,
    widths: Option<Widths>,
    shaped: HashMap<Box<str>, Rc<(Vec<Placed>, f32)>>,
    real: HashMap<(usize, u32), f32>,
    columns: Vec<Column>,
    natural: Option<f32>,
}

struct Column {
    width: f32,
    tops: Vec<f32>,
}

const COLUMNS: usize = 4;

impl Column {
    fn height(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.)
    }

    fn between(&self, lo: f32, hi: f32) -> std::ops::Range<usize> {
        let rows = self.tops.len() - 1;
        let first = (self.tops.partition_point(|top| *top <= lo)).saturating_sub(1);
        let end = self.tops.partition_point(|top| *top < hi);
        first..end.min(rows).max(first)
    }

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

    fn laid(&self, width: f32) -> f32 {
        let off = |c: &&Column| (c.width - width).abs();
        let nearest = self.columns.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        (nearest.filter(|c| off(c) <= 1.)).map_or(width, |c| c.width)
    }
}

impl<S: RowSource> StopRows for RefCell<KeptRows<S>> {
    fn count(&self) -> usize {
        self.borrow().source.stops().len()
    }

    fn top(&self, stop: usize) -> Pixels {
        let kept = self.borrow();
        let row = kept.source.stops()[stop];
        px(kept.columns.last().map_or(0., |drawn| drawn.tops[row]))
    }

    fn height(&self) -> Pixels {
        px(self.borrow().columns.last().map_or(0., Column::height))
    }
}

pub struct LongRows<S> {
    id: ElementId,
    source: Option<S>,
    pad_top: f32,
    stops: Option<Stops>,
}

pub fn long_rows<S: RowSource>(id: impl Into<ElementId>, source: S) -> LongRows<S> {
    LongRows {
        id: id.into(),
        source: Some(source),
        pad_top: 0.,
        stops: None,
    }
}

impl<S: RowSource> LongRows<S> {
    #[cfg(any(test, feature = "test-support"))]
    pub fn into_rows(self) -> Vec<AnyElement> {
        let mut source = self.source.expect("not drawn yet");
        source.prepare();
        (0..source.count()).map(|i| source.row(i)).collect()
    }

    pub fn pad_top(mut self, design_px: f32) -> Self {
        self.pad_top = design_px;
        self
    }

    pub fn stops(mut self, stops: &Stops) -> Self {
        self.stops = Some(stops.clone());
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
            let (width, column) = match (known.width, available.width) {
                (Some(width), _) => (width.into(), width.into()),
                (None, AvailableSpace::Definite(room)) => {
                    let room = f32::from(room);
                    (rows.natural(window).min(room), room)
                }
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
        let pad_top = self.pad_top / 16. * window.rem_size();
        if let Some(stops) = &self.stops {
            let rows = Rc::downgrade(kept);
            stops.drawn(rows, bounds.top() + pad_top, pad_top);
        }
        let mut kept = kept.borrow_mut();
        let shown = window.content_mask().bounds.intersect(&bounds);
        if shown.is_empty() {
            return vec![];
        }
        let top = bounds.top() + pad_top;
        let width = kept.laid(bounds.size.width.into());
        let column = kept.place(width, window);
        let range = column.between((shown.top() - top).into(), (shown.bottom() - top).into());
        let above = column.tops[range.start];
        let mut rows: Vec<AnyElement> = range.clone().map(|i| kept.source.row(i)).collect();
        let ids: Vec<LayoutId> = (rows.iter_mut())
            .map(|row| row.request_layout(window, cx))
            .collect();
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
            let known = (height - (column.tops[i + 1] - column.tops[i])).abs() <= 1.5;
            if !known && !kept.source.fixed(i) {
                kept.place(width, window).shift(i, height);
                wrong |= kept.real.insert((i, width.to_bits()), height) != Some(height);
            }
        }
        drop(kept);
        if wrong || self.stops.as_ref().is_some_and(Stops::wrongly_named) {
            let view = window.current_view();
            cx.defer(move |cx| cx.notify(view));
        }
        let down = bounds.origin - window.layout_bounds(rows_layout).origin;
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
