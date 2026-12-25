use crate::{FontId, GlyphId, Pixels, PlatformTextSystem, Point, SharedString, Size, point, px};
use gpui_util::collections::{self, FxHashMap, FxHashSet};
use smallvec::SmallVec;
use unicode_segmentation::GraphemeCursor;
use std::{
    borrow::Borrow,
    cell::{Cell, RefCell},
    cmp,
    hash::{Hash, Hasher},
    sync::{
        Arc, Weak,
        atomic::{AtomicUsize, Ordering},
    },
};

use super::{LineWrapper, WindowTextSystem};

/// A laid out and styled line of text
#[derive(Default, Debug)]
pub struct LineLayout {
    /// The font size for this line
    pub font_size: Pixels,
    /// The width of the line
    pub width: Pixels,
    /// The ascent of the line
    pub ascent: Pixels,
    /// The descent of the line
    pub descent: Pixels,
    /// The shaped runs that make up this line
    pub runs: Vec<ShapedRun>,
    /// The length of the line in utf-8 bytes
    pub len: usize,
}

/// A run of text that has been shaped .
#[derive(Debug, Clone)]
pub struct ShapedRun {
    /// The font id for this run
    pub font_id: FontId,
    /// The glyphs that make up this run
    pub glyphs: ShapedGlyphs,
}

/// Glyphs in paint order, with the order of their source byte indices recorded.
#[derive(Clone, Debug, Default)]
pub struct ShapedGlyphs {
    glyphs: Vec<ShapedGlyph>,
    order: GlyphIndexOrder,
}

/// Order of source byte indices when visiting glyphs in paint order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum GlyphIndexOrder {
    /// The sequence is empty or all indices are equal.
    #[default]
    Constant,
    /// Indices never decrease, and at least one pair increases.
    Ascending,
    /// Indices never increase, and at least one pair decreases.
    Descending,
    /// Indices both increase and decrease.
    Unordered,
}

impl GlyphIndexOrder {
    fn between(first: usize, second: usize) -> Self {
        match first.cmp(&second) {
            cmp::Ordering::Less => Self::Ascending,
            cmp::Ordering::Equal => Self::Constant,
            cmp::Ordering::Greater => Self::Descending,
        }
    }

    fn combine(self, other: Self) -> Self {
        use GlyphIndexOrder::{Ascending, Constant, Descending, Unordered};
        match (self, other) {
            (Constant, order) | (order, Constant) => order,
            (Ascending, Ascending) => Ascending,
            (Descending, Descending) => Descending,
            (Ascending, Descending | Unordered)
            | (Descending, Ascending | Unordered)
            | (Unordered, Ascending | Descending | Unordered) => Unordered,
        }
    }
}

impl ShapedGlyphs {
    /// Reuse a glyph buffer, scanning its indices in paint order to classify their order.
    pub fn from_vec(glyphs: Vec<ShapedGlyph>) -> Self {
        let mut order = GlyphIndexOrder::Constant;
        for pair in glyphs.windows(2) {
            order = order.combine(GlyphIndexOrder::between(pair[0].index, pair[1].index));
            if order == GlyphIndexOrder::Unordered {
                break;
            }
        }
        Self { glyphs, order }
    }

    /// Create an empty sequence with room for at least `capacity` glyphs.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            glyphs: Vec::with_capacity(capacity),
            order: GlyphIndexOrder::Constant,
        }
    }

    /// Recover the glyph buffer for edits that may change its order.
    pub fn into_vec(self) -> Vec<ShapedGlyph> {
        self.glyphs
    }

    pub(crate) fn positions_mut(&mut self) -> impl Iterator<Item = &mut Point<Pixels>> {
        self.glyphs.iter_mut().map(|glyph| &mut glyph.position)
    }

    /// Append a glyph in paint order.
    pub fn push(&mut self, glyph: ShapedGlyph) {
        if let Some(last) = self.last() {
            self.order = self
                .order
                .combine(GlyphIndexOrder::between(last.index, glyph.index));
        }
        self.glyphs.push(glyph);
    }

    /// Move another sequence of glyphs onto the end of this one.
    pub fn append(&mut self, other: &mut Self) {
        if let (Some(last), Some(first)) = (self.last(), other.first()) {
            self.order = self
                .order
                .combine(GlyphIndexOrder::between(last.index, first.index));
        }
        self.order = self.order.combine(std::mem::take(&mut other.order));
        self.glyphs.append(&mut other.glyphs);
    }

    /// Move a segment's glyphs into the coordinate space of its containing line.
    pub fn translate(&mut self, text_offset: usize, x_offset: Pixels) {
        for glyph in &mut self.glyphs {
            glyph.index += text_offset;
            glyph.position.x += x_offset;
        }
    }

    fn split_at_index(&self, byte_index: usize, x_offset: Pixels) -> (Self, Self) {
        let rebase = |glyph: &ShapedGlyph| ShapedGlyph {
            index: glyph.index - byte_index,
            position: point(glyph.position.x - x_offset, glyph.position.y),
            ..*glyph
        };
        let (left, right) = match self.order {
            GlyphIndexOrder::Constant | GlyphIndexOrder::Ascending => {
                self.split_at(self.partition_point(|glyph| glyph.index < byte_index))
            }
            GlyphIndexOrder::Descending => {
                let (right, left) =
                    self.split_at(self.partition_point(|glyph| glyph.index >= byte_index));
                (left, right)
            }
            GlyphIndexOrder::Unordered => {
                let mut left = Self::default();
                let mut right = Self::default();
                for glyph in self.iter() {
                    if glyph.index < byte_index {
                        left.push(glyph.clone());
                    } else {
                        right.push(rebase(glyph));
                    }
                }
                return (left, right);
            }
        };
        let order = |slice: &[ShapedGlyph]| {
            if slice.first().map(|g| g.index) == slice.last().map(|g| g.index) {
                GlyphIndexOrder::Constant
            } else {
                self.order
            }
        };
        (
            Self {
                glyphs: left.to_vec(),
                order: order(left),
            },
            Self {
                glyphs: right.iter().map(rebase).collect(),
                order: order(right),
            },
        )
    }
}

impl std::ops::Deref for ShapedGlyphs {
    type Target = [ShapedGlyph];

    fn deref(&self) -> &Self::Target {
        &self.glyphs
    }
}

impl FromIterator<ShapedGlyph> for ShapedGlyphs {
    fn from_iter<T: IntoIterator<Item = ShapedGlyph>>(iter: T) -> Self {
        let iter = iter.into_iter();
        let mut result = Self::with_capacity(iter.size_hint().0);
        for glyph in iter {
            result.push(glyph);
        }
        result
    }
}

impl<'a> IntoIterator for &'a ShapedGlyphs {
    type Item = &'a ShapedGlyph;
    type IntoIter = std::slice::Iter<'a, ShapedGlyph>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl IntoIterator for ShapedGlyphs {
    type Item = ShapedGlyph;
    type IntoIter = std::vec::IntoIter<ShapedGlyph>;

    fn into_iter(self) -> Self::IntoIter {
        self.glyphs.into_iter()
    }
}

/// A single glyph, ready to paint.
#[derive(Clone, Debug)]
pub struct ShapedGlyph {
    /// The ID for this glyph, as determined by the text system.
    pub id: GlyphId,

    /// The position of this glyph in its containing line.
    pub position: Point<Pixels>,

    /// The index of this glyph in the original text.
    pub index: usize,

    /// Whether this glyph is an emoji
    pub is_emoji: bool,
}

impl LineLayout {
    /// This line at `font_size`, by a text system that scales with it.
    fn scaled_to(&self, font_size: Pixels) -> Self {
        let ratio = font_size / self.font_size;
        let mut runs = self.runs.clone();
        for position in runs.iter_mut().flat_map(|run| run.glyphs.positions_mut()) {
            *position = position.map(|p| p * ratio);
        }
        Self {
            font_size,
            width: self.width * ratio,
            ascent: self.ascent * ratio,
            descent: self.descent * ratio,
            runs,
            len: self.len,
        }
    }

    /// The index for the character at the given x coordinate
    pub fn index_for_x(&self, x: Pixels) -> Option<usize> {
        if x >= self.width {
            None
        } else {
            for run in self.runs.iter().rev() {
                for glyph in run.glyphs.iter().rev() {
                    if glyph.position.x <= x {
                        return Some(glyph.index);
                    }
                }
            }
            Some(0)
        }
    }

    /// closest_index_for_x returns the character boundary closest to the given x coordinate
    /// (e.g. to handle aligning up/down arrow keys)
    pub fn closest_index_for_x(&self, x: Pixels) -> usize {
        let mut prev_index = 0;
        let mut prev_x = px(0.);

        for run in self.runs.iter() {
            for glyph in run.glyphs.iter() {
                if glyph.position.x >= x {
                    if glyph.position.x - x < x - prev_x {
                        return glyph.index;
                    } else {
                        return prev_index;
                    }
                }
                prev_index = glyph.index;
                prev_x = glyph.position.x;
            }
        }

        if self.len == 1 {
            if x > self.width / 2. {
                return 1;
            } else {
                return 0;
            }
        }

        self.len
    }

    /// The x position of the character at the given index
    pub fn x_for_index(&self, index: usize) -> Pixels {
        for run in &self.runs {
            for glyph in &run.glyphs {
                if glyph.index >= index {
                    return glyph.position.x;
                }
            }
        }
        self.width
    }

    /// The corresponding Font at the given index
    pub fn font_id_for_index(&self, index: usize) -> Option<FontId> {
        for run in &self.runs {
            for glyph in &run.glyphs {
                if glyph.index >= index {
                    return Some(run.font_id);
                }
            }
        }
        None
    }

    /// Split this layout at a byte index, returning `(prefix, suffix)`.
    ///
    /// - `prefix` contains glyphs for bytes `[0, byte_index)` with original positions.
    ///   Its width equals the x-advance up to the split point.
    /// - `suffix` contains glyphs for bytes `[byte_index, len)` with positions
    ///   shifted left so the first glyph starts at x=0, and byte indices rebased to 0.
    /// - `font_size`, `ascent`, and `descent` are copied to both halves.
    pub fn split_at(&self, byte_index: usize) -> (LineLayout, LineLayout) {
        let x_offset = self.x_for_index(byte_index);

        // Partition glyph runs. A single run may contribute glyphs to both halves.
        let mut left_runs = Vec::new();
        let mut right_runs = Vec::new();

        for run in &self.runs {
            let (left_glyphs, right_glyphs) = run.glyphs.split_at_index(byte_index, x_offset);

            if !left_glyphs.is_empty() {
                left_runs.push(ShapedRun {
                    font_id: run.font_id,
                    glyphs: left_glyphs,
                });
            }

            if !right_glyphs.is_empty() {
                right_runs.push(ShapedRun {
                    font_id: run.font_id,
                    glyphs: right_glyphs,
                });
            }
        }

        let left = LineLayout {
            font_size: self.font_size,
            width: x_offset,
            ascent: self.ascent,
            descent: self.descent,
            runs: left_runs,
            len: byte_index,
        };

        let right = LineLayout {
            font_size: self.font_size,
            width: self.width - x_offset,
            ascent: self.ascent,
            descent: self.descent,
            runs: right_runs,
            len: self.len - byte_index,
        };

        (left, right)
    }

    /// The characters of `text`, which this is the layout of, as a reader counts them (graphemes: a
    /// flag, a letter with its accent): the first glyph of each, its `char`, and where it starts. A
    /// line breaks only between those.
    pub fn graphemes<'a>(
        &'a self,
        text: &'a str,
    ) -> impl Iterator<Item = (WrapBoundary, char, Pixels)> + 'a {
        let mut before = None;
        let glyphs = self.runs.iter().enumerate().flat_map(|(run_ix, run)| {
            let glyphs = run.glyphs.iter().enumerate();
            glyphs.map(move |(glyph_ix, glyph)| (WrapBoundary { run_ix, glyph_ix }, glyph))
        });
        glyphs
            .filter(move |(_, glyph)| {
                before.replace(glyph.index) != Some(glyph.index)
                    && begins_grapheme(text, glyph.index)
            })
            .filter_map(|(at, glyph)| {
                let ch = text[glyph.index..].chars().next()?;
                Some((at, ch, glyph.position.x))
            })
    }

    fn compute_wrap_boundaries(
        &self,
        text: &str,
        wrap_width: Pixels,
        max_lines: Option<usize>,
    ) -> SmallVec<[WrapBoundary; 1]> {
        let mut boundaries = SmallVec::new();
        let mut last_candidate_ix = None;
        let mut last_candidate_x = px(0.);
        let mut last_boundary = WrapBoundary {
            run_ix: 0,
            glyph_ix: 0,
        };
        let mut last_boundary_x = px(0.);
        let mut prev_ch = '\0';
        let mut glyphs = self.graphemes(text).peekable();

        while let Some((boundary, ch, x)) = glyphs.next() {
            if ch == '\n' {
                continue;
            }

            if breaks_before(prev_ch, ch) {
                last_candidate_ix = Some(boundary);
                last_candidate_x = x;
            }

            let next_x = glyphs.peek().map_or(self.width, |(_, _, x)| *x);
            let width = next_x - last_boundary_x;

            // The space after a word hangs over the edge: the word itself has room.
            let hangs = ch == ' ' && prev_ch != ' ';

            if width > wrap_width && boundary > last_boundary && !hangs {
                // When used line_clamp, we should limit the number of lines.
                if let Some(max_lines) = max_lines
                    && boundaries.len() >= max_lines - 1
                {
                    break;
                }

                if let Some(last_candidate_ix) = last_candidate_ix.take() {
                    last_boundary = last_candidate_ix;
                    last_boundary_x = last_candidate_x;
                } else {
                    last_boundary = boundary;
                    last_boundary_x = x;
                }
                boundaries.push(last_boundary);
            }
            prev_ch = ch;
        }

        boundaries
    }
}

/// Whether a grapheme of `text` begins at byte `at`.
fn begins_grapheme(text: &str, at: usize) -> bool {
    let plain = |i: usize| matches!(text.as_bytes().get(i), Some(b' '..=b'~'));
    at == 0
        || plain(at - 1) && plain(at)
        || GraphemeCursor::new(at, text.len(), true).is_boundary(text, 0) == Ok(true)
}

/// A line may break before `ch`, which follows `prev` (`'\0'`: it is the first): as in a browser
/// after a space, the indent of a line too, and after a slash in a path; before what no space
/// separates (`你`); not before the ASCII signs inside a word (`f(x)`, `a>b`), nor, but for one after a
/// space, before a no-break space.
pub fn breaks_before(prev: char, ch: char) -> bool {
    match prev {
        '\0' => false,
        _ if ch == ' ' => false,
        ' ' => true,
        _ if matches!(ch, '\u{a0}' | '\u{202f}') => false,
        '/' if ch.is_alphabetic() => true,
        // Scripts with spaces between their words: Greek, Hebrew, Arabic, Hindi and others, with
        // the signs that join their letters.
        _ if matches!(ch, '\u{370}'..='\u{dff}' | '\u{1e00}'..='\u{1fff}' | '\u{fb1d}'..='\u{fefc}') => {
            false
        }
        _ => !ch.is_ascii() && !LineWrapper::is_word_char(ch),
    }
}

/// A line of text that has been wrapped to fit a given width
#[derive(Default, Debug)]
pub struct WrappedLineLayout {
    /// The line layout, pre-wrapping.
    pub unwrapped_layout: Arc<LineLayout>,

    /// The boundaries at which the line was wrapped
    pub wrap_boundaries: SmallVec<[WrapBoundary; 1]>,

    /// The width of the line, if it was wrapped
    pub wrap_width: Option<Pixels>,
}

/// A boundary at which a line was wrapped
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WrapBoundary {
    /// The index in the run just before the line was wrapped
    pub run_ix: usize,
    /// The index of the glyph just before the line was wrapped
    pub glyph_ix: usize,
}

impl WrappedLineLayout {
    /// The length of the underlying text, in utf8 bytes.
    pub fn len(&self) -> usize {
        self.unwrapped_layout.len
    }

    /// The width of this line, in pixels, whether or not it was wrapped.
    pub fn width(&self) -> Pixels {
        self.wrap_width
            .unwrap_or(Pixels::MAX)
            .min(self.unwrapped_layout.width)
    }

    /// The size of the whole wrapped text, for the given line_height.
    /// can span multiple lines if there are multiple wrap boundaries.
    pub fn size(&self, line_height: Pixels) -> Size<Pixels> {
        Size {
            width: self.width(),
            height: line_height * (self.wrap_boundaries.len() + 1),
        }
    }

    /// The ascent of a line in this layout
    pub fn ascent(&self) -> Pixels {
        self.unwrapped_layout.ascent
    }

    /// The descent of a line in this layout
    pub fn descent(&self) -> Pixels {
        self.unwrapped_layout.descent
    }

    /// The wrap boundaries in this layout
    pub fn wrap_boundaries(&self) -> &[WrapBoundary] {
        &self.wrap_boundaries
    }

    /// The font size of this layout
    pub fn font_size(&self) -> Pixels {
        self.unwrapped_layout.font_size
    }

    /// The runs in this layout, sans wrapping
    pub fn runs(&self) -> &[ShapedRun] {
        &self.unwrapped_layout.runs
    }

    /// The index corresponding to a given position in this layout for the given line height.
    ///
    /// See also [`Self::closest_index_for_position`].
    pub fn index_for_position(
        &self,
        position: Point<Pixels>,
        line_height: Pixels,
    ) -> Result<usize, usize> {
        self._index_for_position(position, line_height, false)
    }

    /// The closest index to a given position in this layout for the given line height.
    ///
    /// Closest means the character boundary closest to the given position.
    ///
    /// See also [`LineLayout::closest_index_for_x`].
    pub fn closest_index_for_position(
        &self,
        position: Point<Pixels>,
        line_height: Pixels,
    ) -> Result<usize, usize> {
        self._index_for_position(position, line_height, true)
    }

    fn _index_for_position(
        &self,
        position: Point<Pixels>,
        line_height: Pixels,
        closest: bool,
    ) -> Result<usize, usize> {
        let wrapped_line_ix = (position.y / line_height) as usize;

        let wrapped_line_start_index;
        let wrapped_line_start_x;
        if wrapped_line_ix > 0 {
            let Some(line_start_boundary) = self.wrap_boundaries.get(wrapped_line_ix - 1) else {
                return Err(0);
            };
            let run = &self.unwrapped_layout.runs[line_start_boundary.run_ix];
            let glyph = &run.glyphs[line_start_boundary.glyph_ix];
            wrapped_line_start_index = glyph.index;
            wrapped_line_start_x = glyph.position.x;
        } else {
            wrapped_line_start_index = 0;
            wrapped_line_start_x = Pixels::ZERO;
        };

        let wrapped_line_end_index;
        let wrapped_line_end_x;
        if wrapped_line_ix < self.wrap_boundaries.len() {
            let next_wrap_boundary_ix = wrapped_line_ix;
            let next_wrap_boundary = self.wrap_boundaries[next_wrap_boundary_ix];
            let run = &self.unwrapped_layout.runs[next_wrap_boundary.run_ix];
            let glyph = &run.glyphs[next_wrap_boundary.glyph_ix];
            wrapped_line_end_index = glyph.index;
            wrapped_line_end_x = glyph.position.x;
        } else {
            wrapped_line_end_index = self.unwrapped_layout.len;
            wrapped_line_end_x = self.unwrapped_layout.width;
        };

        let mut position_in_unwrapped_line = position;
        position_in_unwrapped_line.x += wrapped_line_start_x;
        if position_in_unwrapped_line.x < wrapped_line_start_x {
            Err(wrapped_line_start_index)
        } else if position_in_unwrapped_line.x >= wrapped_line_end_x {
            Err(wrapped_line_end_index)
        } else {
            if closest {
                Ok(self
                    .unwrapped_layout
                    .closest_index_for_x(position_in_unwrapped_line.x))
            } else {
                // The shaper can place a trailing zero-width wrap boundary glyph slightly past
                // the line's width, so the row can extend past where `index_for_x` has glyphs.
                self.unwrapped_layout
                    .index_for_x(position_in_unwrapped_line.x)
                    .ok_or(wrapped_line_end_index)
            }
        }
    }

    /// Returns the pixel position for the given byte index.
    pub fn position_for_index(&self, index: usize, line_height: Pixels) -> Option<Point<Pixels>> {
        let mut line_start_ix = 0;
        let line_end_indices = self
            .wrap_boundaries
            .iter()
            .map(|wrap_boundary| {
                let run = &self.unwrapped_layout.runs[wrap_boundary.run_ix];
                let glyph = &run.glyphs[wrap_boundary.glyph_ix];
                glyph.index
            })
            .chain([self.len()])
            .enumerate();
        for (ix, line_end_ix) in line_end_indices {
            let line_y = ix as f32 * line_height;
            if index < line_start_ix {
                break;
            } else if index > line_end_ix {
                line_start_ix = line_end_ix;
                continue;
            } else {
                let line_start_x = self.unwrapped_layout.x_for_index(line_start_ix);
                let x = self.unwrapped_layout.x_for_index(index) - line_start_x;
                return Some(point(x, line_y));
            }
        }

        None
    }
}

pub(crate) struct LineLayoutCache {
    state: RefCell<LineLayoutCacheState>,
    platform_text_system: Arc<dyn PlatformTextSystem>,
    /// Advances when [`TextSystem::add_fonts`] successfully changes the font database.
    font_generation: Arc<AtomicUsize>,
    /// Records the generation represented by both frame caches.
    cached_font_generation: AtomicUsize,
    /// Lines shaped so far: the cache did not have them.
    shaped: Cell<u64>,
    /// The lines painted since [`WindowTextSystem::note_lines`].
    noted: RefCell<Option<Vec<Arc<WrappedLineLayout>>>>,
    taken: RefCell<TakenLines>,
}

/// The lines that kept parts took with them, so that the same text elsewhere need not be shaped.
/// They are the parts': when a part goes, so do they.
#[derive(Default)]
struct TakenLines {
    lines: FxHashMap<Arc<CacheKey>, Weak<LineLayout>>,
    /// How many there may be before those that are gone are cleared out.
    room: usize,
}

impl TakenLines {
    fn insert(&mut self, key: Arc<CacheKey>, line: &Arc<LineLayout>) {
        if self.lines.len() >= self.room {
            self.lines.retain(|_, line| line.strong_count() > 0);
            self.room = (2 * self.lines.len()).max(64);
        }
        self.lines.insert(key, Arc::downgrade(line));
    }
}

#[derive(Default)]
struct LineLayoutCacheState {
    previous_frame: FrameCache,
    current_frame: FrameCache,
}

#[derive(Default)]
struct FrameCache {
    lines: FxHashMap<Arc<CacheKey>, Arc<LineLayout>>,
    /// Each at all the widths it is wrapped to; their keys have none.
    wrapped_lines: FxHashMap<Arc<CacheKey>, SmallVec<[WrappedLine; 1]>>,
    /// The font sizes of all these lines.
    sizes: SmallVec<[Pixels; 8]>,
    /// The lines by their text and fonts, of whatever size. Made in a frame that draws text at a
    /// size the one before did not have (a zoom), which else would shape every line again.
    any_size: Option<FxHashMap<u64, (Arc<CacheKey>, Arc<LineLayout>)>>,
    /// How many times a wrapped line was asked for, new or not.
    #[cfg(test)]
    asked: usize,
}

#[derive(Clone)]
struct WrappedLine {
    max_lines: Option<usize>,
    layout: Arc<WrappedLineLayout>,
}

impl FrameCache {
    fn insert_line(&mut self, key: Arc<CacheKey>, layout: Arc<LineLayout>) {
        self.add_size(key.font_size);
        self.lines.insert(key, layout);
    }

    fn insert_wrapped(&mut self, key: Arc<CacheKey>, line: WrappedLine) {
        self.add_size(key.font_size);
        let lines = self.wrapped_lines.entry(key).or_default();
        // A kept part hands on the lines it took from here before.
        if !(lines.iter()).any(|other| Arc::ptr_eq(&other.layout, &line.layout)) {
            lines.push(line);
        }
    }

    fn add_size(&mut self, size: Pixels) {
        if !self.sizes.contains(&size) {
            self.sizes.push(size);
        }
    }

    /// Takes the lines of `unused` that are held elsewhere too, and drops the rest: text that kept
    /// its measurement is not shaped again, so the layouts it holds must stay.
    fn keep_held(&mut self, unused: &mut FrameCache) {
        self.any_size = None;
        // Wrapped lines go first, since they hold their unwrapped lines.
        for (key, lines) in unused.wrapped_lines.drain() {
            for line in lines {
                if Arc::strong_count(&line.layout) > 1 {
                    self.insert_wrapped(key.clone(), line);
                }
            }
        }
        for (key, line) in unused.lines.drain() {
            if Arc::strong_count(&line) > 1 {
                self.insert_line(key, line);
            }
        }
        unused.sizes.clear();
        unused.any_size = None;
        #[cfg(test)]
        {
            unused.asked = 0;
        }
    }

    /// This text in these fonts at a size other than `font_size`, if no line here has that size.
    fn at_another_size(
        &mut self,
        text: &str,
        font_size: Pixels,
        runs: &[FontRun],
    ) -> Option<Arc<LineLayout>> {
        if self.sizes.is_empty() || self.sizes.contains(&font_size) {
            return None;
        }
        let any_size = self.any_size.get_or_insert_with(|| {
            let wrapped =
                (self.wrapped_lines.iter()).map(|(k, l)| (k, &l[0].layout.unwrapped_layout));
            (self.lines.iter().chain(wrapped))
                // A forced width moved the glyphs.
                .filter(|(key, line)| key.force_width.is_none() && line.font_size > px(0.))
                .map(|(key, line)| {
                    let by = text_hash(&key.text, &key.runs);
                    (by, (key.clone(), line.clone()))
                })
                .collect()
        });
        (any_size.get(&text_hash(text, runs)))
            .filter(|(key, _)| key.text.as_ref() == text && key.runs.as_slice() == runs)
            .map(|(_, line)| line.clone())
    }
}

fn text_hash(text: &str, runs: &[FontRun]) -> u64 {
    let mut hasher = collections::FxHasher::default();
    (text, runs).hash(&mut hasher);
    hasher.finish()
}

/// The lines of one part of a window that is rendered on its own: those of its last render, to
/// take over from, and those of the render under way.
#[derive(Default)]
pub(crate) struct LineLayouts(LineLayoutCacheState);

impl LineLayouts {
    pub fn for_next_render(self) -> Self {
        LineLayouts(LineLayoutCacheState {
            previous_frame: self.0.current_frame,
            current_frame: FrameCache::default(),
        })
    }

    /// Drops the lines the last render did not use again.
    pub fn finish_render(&mut self) {
        let LineLayoutCacheState {
            previous_frame,
            current_frame,
        } = &mut self.0;
        current_frame.keep_held(previous_frame);
    }
}

/// A part that is laid out along with what is around it, but then kept by itself, takes its lines
/// with it, and gives them back when it is laid out there again.
impl WindowTextSystem {
    /// Exchanges the lines in use with `layouts`.
    pub(crate) fn swap_layouts(&self, layouts: &mut LineLayouts) {
        std::mem::swap(
            &mut *self.line_layout_cache.state.borrow_mut(),
            &mut layouts.0,
        );
    }

    /// From here on the lines that are painted are noted.
    pub(crate) fn note_lines(&self) {
        *self.line_layout_cache.noted.borrow_mut() = Some(Vec::new());
    }

    pub(super) fn note_painted(&self, line: &Arc<WrappedLineLayout>) {
        if let Some(noted) = &mut *self.line_layout_cache.noted.borrow_mut() {
            noted.push(line.clone());
        }
    }

    /// Those of the noted lines that are in use here go to `layouts` too.
    pub(crate) fn copy_noted_lines(&self, layouts: &mut LineLayouts) {
        let noted = self.line_layout_cache.noted.borrow_mut().take();
        let noted = noted.unwrap_or_default();
        // A long block of code has thousands.
        let noted: FxHashSet<_> = noted.iter().map(Arc::as_ptr).collect();
        let state = self.line_layout_cache.state.borrow();
        let mut taken = self.line_layout_cache.taken.borrow_mut();
        // Text that kept its measurement asked for no line in this frame.
        let frames = [&state.current_frame, &state.previous_frame];
        for (key, lines) in frames.into_iter().flat_map(|frame| &frame.wrapped_lines) {
            for line in lines {
                if noted.contains(&Arc::as_ptr(&line.layout)) {
                    (layouts.0.current_frame).insert_wrapped(key.clone(), line.clone());
                    taken.insert(key.clone(), &line.layout.unwrapped_layout);
                }
            }
        }
    }

    /// The lines in `layouts` are found here, as if the last frame had used them.
    pub(crate) fn take_lines_from(&self, layouts: &mut LineLayouts) {
        let from = std::mem::take(&mut layouts.0.current_frame);
        let previous = &mut self.line_layout_cache.state.borrow_mut().previous_frame;
        previous.any_size = None;
        for (key, line) in from.lines {
            previous.insert_line(key, line);
        }
        for (key, lines) in from.wrapped_lines {
            for line in lines {
                previous.insert_wrapped(key.clone(), line);
            }
        }
    }
}

impl LineLayoutCache {
    pub fn new(
        platform_text_system: Arc<dyn PlatformTextSystem>,
        font_generation: Arc<AtomicUsize>,
    ) -> Self {
        let cached_font_generation = font_generation.load(Ordering::Acquire);
        Self {
            state: RefCell::default(),
            platform_text_system,
            font_generation,
            cached_font_generation: AtomicUsize::new(cached_font_generation),
            shaped: Cell::new(0),
            noted: RefCell::default(),
            taken: RefCell::default(),
        }
    }

    pub fn lines_shaped(&self) -> u64 {
        self.shaped.get()
    }

    pub fn finish_frame(&self) {
        let _font_generation = self.clear_if_font_generation_changed();
        let LineLayoutCacheState {
            previous_frame,
            current_frame,
        } = &mut *self.state.borrow_mut();
        std::mem::swap(previous_frame, current_frame);
        previous_frame.keep_held(current_frame);
    }

    #[cfg(test)]
    pub(crate) fn last_frame_wrapped_line_count(&self) -> usize {
        self.state.borrow().previous_frame.asked
    }

    pub fn layout_wrapped_line<Text>(
        &self,
        text: Text,
        font_size: Pixels,
        runs: &[FontRun],
        wrap_width: Option<Pixels>,
        max_lines: Option<usize>,
    ) -> Arc<WrappedLineLayout>
    where
        Text: AsRef<str>,
        SharedString: From<Text>,
    {
        let _font_generation = self.clear_if_font_generation_changed();
        let key = &CacheKeyRef {
            text: text.as_ref(),
            font_size,
            runs,
            force_width: None,
        } as &dyn AsCacheKeyRef;
        let as_wide = |lines: &[WrappedLine]| {
            let line = (lines.iter())
                .find(|l| l.layout.wrap_width == wrap_width && l.max_lines == max_lines)?;
            Some(line.clone())
        };

        let mut at_another_width = None;
        {
            let state = &mut *self.state.borrow_mut();
            #[cfg(test)]
            {
                state.current_frame.asked += 1;
            }
            if let Some(lines) = state.current_frame.wrapped_lines.get(key) {
                if let Some(line) = as_wide(lines) {
                    return line.layout;
                }
                at_another_width = Some(lines[0].layout.unwrapped_layout.clone());
            }
            if let Some((key, mut lines)) = state.previous_frame.wrapped_lines.remove_entry(key) {
                if let Some(line) = as_wide(&lines) {
                    let layout = line.layout.clone();
                    lines.retain(|other| !Arc::ptr_eq(&other.layout, &layout));
                    if !lines.is_empty() {
                        (state.previous_frame.wrapped_lines).insert(key.clone(), lines);
                    }
                    state.current_frame.insert_wrapped(key, line);
                    return layout;
                }
                at_another_width.get_or_insert_with(|| lines[0].layout.unwrapped_layout.clone());
                state.previous_frame.wrapped_lines.insert(key, lines);
            }
        }

        let text = SharedString::from(text);
        let unwrapped_layout = at_another_width
            .unwrap_or_else(|| self.layout_line::<&SharedString>(&text, font_size, runs, None));
        let wrap_boundaries = if let Some(wrap_width) = wrap_width {
            unwrapped_layout.compute_wrap_boundaries(text.as_ref(), wrap_width, max_lines)
        } else {
            SmallVec::new()
        };
        let layout = Arc::new(WrappedLineLayout {
            unwrapped_layout,
            wrap_boundaries,
            wrap_width,
        });
        let key = Arc::new(CacheKey {
            text,
            font_size,
            runs: SmallVec::from(runs),
            force_width: None,
        });
        let line = WrappedLine {
            max_lines,
            layout: layout.clone(),
        };
        (self.state.borrow_mut().current_frame).insert_wrapped(key, line);
        layout
    }

    pub fn layout_line<Text>(
        &self,
        text: Text,
        font_size: Pixels,
        runs: &[FontRun],
        force_width: Option<Pixels>,
    ) -> Arc<LineLayout>
    where
        Text: AsRef<str>,
        SharedString: From<Text>,
    {
        let _font_generation = self.clear_if_font_generation_changed();
        let key = &CacheKeyRef {
            text: text.as_ref(),
            font_size,
            runs,
            force_width,
        } as &dyn AsCacheKeyRef;

        let state = self.state.borrow();
        if let Some(layout) = state.current_frame.lines.get(key) {
            return layout.clone();
        }
        drop(state);

        let mut state = self.state.borrow_mut();
        let LineLayoutCacheState {
            previous_frame,
            current_frame,
        } = &mut *state;
        if let Some((key, layout)) = previous_frame.lines.remove_entry(key) {
            current_frame.insert_line(key, layout.clone());
            return layout;
        }
        let taken = (self.taken.borrow().lines.get_key_value(key))
            .and_then(|(key, line)| Some((key.clone(), line.upgrade()?)));
        if let Some((key, layout)) = taken {
            current_frame.insert_line(key, layout.clone());
            return layout;
        }
        let text = SharedString::from(text);
        let known = (self.platform_text_system.scales_with_font_size())
            .then(|| previous_frame.at_another_size(&text, font_size, runs))
            .flatten();
        let mut layout = match known {
            Some(line) => line.scaled_to(font_size),
            None => {
                self.shaped.set(self.shaped.get() + 1);
                self.platform_text_system
                    .layout_line(&text, font_size, runs)
            }
        };

        if let Some(force_width) = force_width {
            apply_force_width_to_layout(&mut layout, force_width);
        }

        let key = Arc::new(CacheKey {
            text,
            font_size,
            runs: SmallVec::from(runs),
            force_width,
        });
        let layout = Arc::new(layout);
        current_frame.insert_line(key, layout.clone());
        layout
    }

    fn clear_if_font_generation_changed(&self) -> usize {
        let font_generation = self.font_generation.load(Ordering::Acquire);
        if self.cached_font_generation.load(Ordering::Acquire) == font_generation {
            return font_generation;
        }

        let mut state = self.state.borrow_mut();
        if self.cached_font_generation.load(Ordering::Acquire) == font_generation {
            return font_generation;
        }

        *state = LineLayoutCacheState::default();
        *self.taken.borrow_mut() = TakenLines::default();
        self.cached_font_generation
            .store(font_generation, Ordering::Release);
        font_generation
    }
}

// Combining marks (e.g. Thai vowel signs, Arabic diacritics) are shaped by
// HarfBuzz at the same x position as their base character. The force-width
// loop must not advance the cell counter for these zero-advance glyphs,
// otherwise they get displaced into the next cell. We detect them by checking
// whether shaped x has advanced by at least half a cell beyond the last base.
fn apply_force_width_to_layout(layout: &mut LineLayout, force_width: Pixels) {
    let mut glyph_pos: usize = 0;
    // NEG_INFINITY ensures the first glyph is always classified as a base.
    let mut last_base_shaped_x = px(f32::NEG_INFINITY);
    let mut last_base_actual_x = px(0.);

    for run in layout.runs.iter_mut() {
        for position in run.glyphs.positions_mut() {
            let shaped_x = position.x;

            if shaped_x > last_base_shaped_x + force_width * 0.5 {
                let forced_x = glyph_pos * force_width;
                if (shaped_x - forced_x).abs() > px(1.) {
                    position.x = forced_x;
                }
                last_base_shaped_x = shaped_x;
                last_base_actual_x = position.x;
                glyph_pos += 1;
            } else {
                position.x = last_base_actual_x + (shaped_x - last_base_shaped_x);
            }
        }
    }
}

/// A run of text with a single font.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
#[expect(missing_docs)]
pub struct FontRun {
    pub len: usize,
    pub font_id: FontId,
}

trait AsCacheKeyRef {
    fn as_cache_key_ref(&self) -> CacheKeyRef<'_>;
}

#[derive(Clone, Debug, Eq)]
struct CacheKey {
    text: SharedString,
    font_size: Pixels,
    runs: SmallVec<[FontRun; 1]>,
    force_width: Option<Pixels>,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
struct CacheKeyRef<'a> {
    text: &'a str,
    font_size: Pixels,
    runs: &'a [FontRun],
    force_width: Option<Pixels>,
}

impl PartialEq for dyn AsCacheKeyRef + '_ {
    fn eq(&self, other: &dyn AsCacheKeyRef) -> bool {
        self.as_cache_key_ref() == other.as_cache_key_ref()
    }
}

impl Eq for dyn AsCacheKeyRef + '_ {}

impl Hash for dyn AsCacheKeyRef + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_cache_key_ref().hash(state)
    }
}

impl AsCacheKeyRef for CacheKey {
    fn as_cache_key_ref(&self) -> CacheKeyRef<'_> {
        CacheKeyRef {
            text: &self.text,
            font_size: self.font_size,
            runs: self.runs.as_slice(),
            force_width: self.force_width,
        }
    }
}

impl PartialEq for CacheKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_cache_key_ref().eq(&other.as_cache_key_ref())
    }
}

impl Hash for CacheKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_cache_key_ref().hash(state);
    }
}

impl<'a> Borrow<dyn AsCacheKeyRef + 'a> for Arc<CacheKey> {
    fn borrow(&self) -> &(dyn AsCacheKeyRef + 'a) {
        self.as_ref() as &dyn AsCacheKeyRef
    }
}

impl AsCacheKeyRef for CacheKeyRef<'_> {
    fn as_cache_key_ref(&self) -> CacheKeyRef<'_> {
        *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GlyphId, NoopTextSystem, TextRun, TextSystem, WindowTextSystem, font};

    #[test]
    fn shape_line_shares_its_text_with_the_layout_cache() {
        let text_system =
            WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(NoopTextSystem::new()))));
        // Long enough to be stored on the heap rather than inline.
        let text = SharedString::from("let value = compute_something(argument_one, argument_two);");
        let runs = [TextRun {
            len: text.len(),
            font: font(".ZedMono"),
            ..Default::default()
        }];

        text_system.shape_line(text.clone(), px(14.), &runs, None);
        let state = text_system.line_layout_cache.state.borrow();
        let (key, _) = state.current_frame.lines.iter().next().unwrap();
        assert_eq!(key.text.as_ptr(), text.as_ptr());
    }

    #[test]
    fn layouts_held_outside_the_cache_outlive_frames_that_dont_use_them() {
        let text_system =
            WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(NoopTextSystem::new()))));
        let shape = |text: &'static str| {
            let runs = [TextRun {
                len: text.len(),
                font: font(".ZedMono"),
                ..Default::default()
            }];
            text_system
                .shape_text(text.into(), px(14.), &runs, Some(px(100.)), None)
                .unwrap()
                .remove(0)
                .layout
        };

        let held = shape("held");
        let dropped = Arc::downgrade(&shape("dropped").unwrapped_layout);
        for _ in 0..3 {
            text_system.finish_frame();
        }

        assert!(Arc::ptr_eq(&shape("held"), &held));
        assert!(dropped.upgrade().is_none());
    }

    #[test]
    fn a_kept_part_drawn_again_and_again_holds_its_line_once() {
        let text_system =
            WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(NoopTextSystem::new()))));
        let runs = [TextRun {
            len: 4,
            font: font(".ZedMono"),
            ..Default::default()
        }];
        let held = text_system
            .shape_text("kept".into(), px(14.), &runs, Some(px(100.)), None)
            .unwrap()
            .remove(0)
            .layout;
        let mut layouts = LineLayouts::default();
        for _ in 0..8 {
            text_system.finish_frame();
            text_system.take_lines_from(&mut layouts);
            text_system.note_lines();
            text_system.note_painted(&held);
            text_system.copy_noted_lines(&mut layouts);
            let lines = layouts.0.current_frame.wrapped_lines.values();
            assert_eq!(lines.map(|lines| lines.len()).sum::<usize>(), 1);
        }
    }

    fn glyph_at(x: f32, index: usize) -> ShapedGlyph {
        ShapedGlyph {
            id: GlyphId(0),
            position: point(px(x), px(0.)),
            index,
            is_emoji: false,
        }
    }

    #[test]
    fn split_preserves_glyph_order_across_run_joins() {
        for indices in [
            [1, 1, 1, 1],
            [0, 0, 2, 3],
            [3, 1, 1, 0],
            [1, 3, 0, 2],
            [0, 2, 1, 0],
        ] {
            let source: Vec<_> = indices
                .iter()
                .enumerate()
                .map(|(x, &index)| glyph_at(x as f32, index))
                .collect();
            for join in 0..=source.len() {
                let mut glyphs = ShapedGlyphs::from_vec(source[..join].to_vec());
                let mut suffix = source[join..].iter().cloned().collect();
                glyphs.append(&mut suffix);
                assert_eq!(glyphs.order, ShapedGlyphs::from_vec(source.clone()).order);
                assert_eq!(suffix.order, GlyphIndexOrder::Constant);
                for split in 0..=4 {
                    let (left, right) = glyphs.split_at_index(split, px(10.));
                    for (half, is_right) in [(left, false), (right, true)] {
                        assert_eq!(half.order, ShapedGlyphs::from_vec(half.to_vec()).order);
                        let actual = half.iter().map(|g| (g.index, g.position.x));
                        let expected = source
                            .iter()
                            .filter(|g| (g.index >= split) == is_right)
                            .map(|g| {
                                if is_right {
                                    (g.index - split, g.position.x - px(10.))
                                } else {
                                    (g.index, g.position.x)
                                }
                            });
                        assert!(
                            actual.eq(expected),
                            "indices={indices:?}, join={join}, split={split}"
                        );
                    }
                }
            }
        }
    }

    fn make_layout(glyphs: Vec<ShapedGlyph>) -> LineLayout {
        LineLayout {
            font_size: px(16.),
            width: px(100.),
            ascent: px(12.),
            descent: px(4.),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: ShapedGlyphs::from_vec(glyphs),
            }],
            len: 0,
        }
    }

    fn glyph_x_positions(layout: &LineLayout) -> Vec<f32> {
        layout.runs[0]
            .glyphs
            .iter()
            .map(|g| f32::from(g.position.x))
            .collect()
    }

    #[test]
    fn test_wrap_preserves_shaped_clusters() {
        let mut layout = make_layout(vec![
            glyph_at(0., 0),
            glyph_at(5., 0),
            glyph_at(10., 3),
            glyph_at(15., 3),
        ]);
        layout.width = px(20.);
        layout.len = "你好".len();
        assert_eq!(
            layout
                .compute_wrap_boundaries("你好", px(15.), None)
                .as_slice(),
            &[WrapBoundary {
                run_ix: 0,
                glyph_ix: 2
            }],
        );

        let mut layout = make_layout(vec![glyph_at(0., 0), glyph_at(10., 0)]);
        layout.width = px(20.);
        layout.len = 1;
        assert!(
            layout
                .compute_wrap_boundaries("a", px(10.), None)
                .is_empty()
        );
    }

    #[test]
    fn test_wrap_right_to_left_text() {
        for (text, indices, expected_boundaries) in [
            ("אבג דהו", vec![11, 9, 7, 6, 4, 2, 0], vec![4]),
            ("a אבג b", vec![0, 1, 6, 4, 2, 8, 9], vec![2, 6]),
        ] {
            let mut layout = make_layout(
                indices
                    .iter()
                    .enumerate()
                    .map(|(position, index)| glyph_at(position as f32 * 10., *index))
                    .collect(),
            );
            layout.width = px(indices.len() as f32 * 10.);
            layout.len = text.len();
            assert_eq!(
                layout.compute_wrap_boundaries(text, px(40.), None),
                expected_boundaries
                    .into_iter()
                    .map(|glyph_ix| WrapBoundary {
                        run_ix: 0,
                        glyph_ix
                    })
                    .collect::<SmallVec<[WrapBoundary; 1]>>(),
                "{text:?}",
            );
        }
    }

    #[test]
    fn words_break_inside_only_where_no_spaces_part_them() {
        let breaks = |word: &str| {
            let chars: Vec<char> = word.chars().collect();
            chars.windows(2).filter(|w| breaks_before(w[0], w[1])).count()
        };
        for word in ["Straße", "λόγος", "слово", "אבג", "مرحبا", "नमस्ते", "ἀρχή"] {
            assert_eq!(breaks(word), 0, "{word}");
        }
        for word in ["你好", "こん", "한글", "ไทย"] {
            assert_eq!(breaks(word), word.chars().count() - 1, "{word}");
        }
    }

    #[test]
    fn test_wrap_ignores_breaks_inside_shaped_clusters() {
        let text = "x a-bcde";
        let mut layout = make_layout(
            [0, 1, 2, 5, 6, 7]
                .into_iter()
                .map(|index| glyph_at(index as f32 * 10., index))
                .collect(),
        );
        layout.width = px(80.);
        layout.len = text.len();
        assert_eq!(
            layout
                .compute_wrap_boundaries(text, px(60.), None)
                .as_slice(),
            &[WrapBoundary {
                run_ix: 0,
                glyph_ix: 2
            }],
        );
    }

    #[test]
    fn test_force_width_latin_unchanged() {
        let cell_width = px(8.);
        let mut layout = make_layout(vec![glyph_at(0., 0), glyph_at(8., 1), glyph_at(16., 2)]);

        apply_force_width_to_layout(&mut layout, cell_width);

        let positions = glyph_x_positions(&layout);
        assert_eq!(positions, vec![0., 8., 16.]);
    }

    #[test]
    fn test_force_width_combining_marks_not_advanced() {
        let cell_width = px(8.);
        // Simulates Thai "กี" — base consonant at x=0, combining vowel also at x=0
        let mut layout = make_layout(vec![
            glyph_at(0., 0), // ก (base)
            glyph_at(0., 3), // ี (combining mark, same x)
        ]);

        apply_force_width_to_layout(&mut layout, cell_width);

        let positions = glyph_x_positions(&layout);
        assert_eq!(positions, vec![0., 0.]);
    }

    #[test]
    fn test_force_width_base_after_combining_mark() {
        let cell_width = px(8.);
        let mut layout = make_layout(vec![glyph_at(0., 0), glyph_at(0., 3), glyph_at(8., 6)]);

        apply_force_width_to_layout(&mut layout, cell_width);

        let positions = glyph_x_positions(&layout);
        assert_eq!(positions, vec![0., 0., 8.]);
    }

    #[test]
    fn test_force_width_multiple_combining_marks() {
        let cell_width = px(8.);
        // Simulates "ก้" — base + vowel + tone mark (two combining marks stacked)
        let mut layout = make_layout(vec![
            glyph_at(0., 0), // ก (base)
            glyph_at(0., 3), // vowel (combining)
            glyph_at(0., 6), // tone mark (combining)
            glyph_at(8., 9), // next base
        ]);

        apply_force_width_to_layout(&mut layout, cell_width);

        let positions = glyph_x_positions(&layout);
        assert_eq!(positions, vec![0., 0., 0., 8.]);
    }

    #[test]
    fn test_force_width_corrects_drifted_base_positions() {
        let cell_width = px(8.);
        // Font metrics don't perfectly match cell grid — glyphs drift >1px from cell boundary
        let mut layout = make_layout(vec![
            glyph_at(0.5, 0),  // within 1px tolerance, kept as-is
            glyph_at(10.2, 1), // >1px off from 8.0, corrected
            glyph_at(19.8, 2), // >1px off from 16.0, corrected
        ]);

        apply_force_width_to_layout(&mut layout, cell_width);

        let positions = glyph_x_positions(&layout);
        assert_eq!(positions, vec![0.5, 8., 16.]);
    }

    #[test]
    fn test_force_width_combining_mark_after_within_tolerance_base() {
        let cell_width = px(8.);
        // Base glyph is within 1px of grid so it keeps its shaped position.
        // The combining mark must align to the base's actual position, not the grid slot.
        let mut layout = make_layout(vec![glyph_at(0.5, 0), glyph_at(0.5, 3)]);

        apply_force_width_to_layout(&mut layout, cell_width);

        let positions = glyph_x_positions(&layout);
        assert_eq!(positions, vec![0.5, 0.5]);
    }

    #[test]
    fn test_wrap_ignores_the_sign_of_a_zero_wrap_width_in_the_cache() {
        let runs = [FontRun {
            len: 2,
            font_id: FontId(1),
        }];

        let cold_cache = LineLayoutCache::new(Arc::new(NoopTextSystem::new()), Arc::default());
        let cold = cold_cache.layout_wrapped_line("ab", px(0.), &runs, Some(px(0.)), None);

        let warm_cache = LineLayoutCache::new(Arc::new(NoopTextSystem::new()), Arc::default());
        warm_cache.layout_wrapped_line("ab", px(0.), &runs, Some(-px(0.)), None);
        let warm = warm_cache.layout_wrapped_line("ab", px(0.), &runs, Some(px(0.)), None);

        assert_eq!(warm.wrap_boundaries, cold.wrap_boundaries);
    }

    #[test]
    fn test_wrap_cache_distinguishes_max_lines() {
        let text = "one two three four five six";
        let runs = [FontRun {
            len: text.len(),
            font_id: FontId(1),
        }];
        let cache = LineLayoutCache::new(Arc::new(NoopTextSystem::new()), Arc::default());

        let unclamped = cache.layout_wrapped_line(text, px(14.), &runs, Some(px(50.)), None);
        assert!(unclamped.wrap_boundaries.len() > 1);

        let clamped = cache.layout_wrapped_line(text, px(14.), &runs, Some(px(50.)), Some(1));
        assert!(clamped.wrap_boundaries.is_empty());
    }
}
