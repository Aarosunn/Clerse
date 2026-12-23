use crate::{FontId, GlyphId, Pixels, PlatformTextSystem, Point, SharedString, Size, point, px};
use collections::{FxHashMap, FxHashSet};
use parking_lot::{Mutex, RwLock, RwLockUpgradableReadGuard};
use smallvec::SmallVec;
use unicode_segmentation::GraphemeCursor;
use std::{
    borrow::Borrow,
    hash::{Hash, Hasher},
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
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
    pub glyphs: Vec<ShapedGlyph>,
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
        for glyph in runs.iter_mut().flat_map(|run| &mut run.glyphs) {
            glyph.position = glyph.position.map(|p| p * ratio);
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
    #[allow(clippy::len_without_is_empty)]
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
        mut position: Point<Pixels>,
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
                Ok(self
                    .unwrapped_layout
                    .index_for_x(position_in_unwrapped_line.x)
                    .unwrap())
            }
        }
    }

    /// Returns the pixel position for the given byte index.
    pub fn position_for_index(&self, index: usize, line_height: Pixels) -> Option<Point<Pixels>> {
        let mut line_start_ix = 0;
        let mut line_end_indices = self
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
    previous_frame: Mutex<FrameCache>,
    current_frame: RwLock<FrameCache>,
    platform_text_system: Arc<dyn PlatformTextSystem>,
    /// Lines shaped so far (`DrawCounters::shapes`).
    shaped: AtomicU64,
    /// The lines painted since [`WindowTextSystem::note_lines`].
    noted: Mutex<Option<Vec<Arc<WrappedLineLayout>>>>,
    taken: Mutex<TakenLines>,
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
struct FrameCache {
    lines: FxHashMap<Arc<CacheKey>, Arc<LineLayout>>,
    /// Each at all the widths it is wrapped to.
    wrapped_lines: FxHashMap<Arc<CacheKey>, SmallVec<[Arc<WrappedLineLayout>; 1]>>,
    /// The font sizes of all these lines.
    sizes: SmallVec<[Pixels; 8]>,
    /// The lines by their text and fonts, of whatever size. Made in a frame that draws text at a
    /// size the one before did not have (a zoom), which else would shape every line again.
    any_size: Option<FxHashMap<u64, (Arc<CacheKey>, Arc<LineLayout>)>>,
}

impl FrameCache {
    fn insert_line(&mut self, key: Arc<CacheKey>, layout: Arc<LineLayout>) {
        self.add_size(key.font_size);
        self.lines.insert(key, layout);
    }

    fn insert_wrapped(&mut self, key: Arc<CacheKey>, layout: Arc<WrappedLineLayout>) {
        self.add_size(key.font_size);
        self.wrapped_lines.entry(key).or_default().push(layout);
    }

    fn add_size(&mut self, size: Pixels) {
        if !self.sizes.contains(&size) {
            self.sizes.push(size);
        }
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.wrapped_lines.clear();
        self.sizes.clear();
        self.any_size = None;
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
            let wrapped = (self.wrapped_lines.iter()).map(|(k, l)| (k, &l[0].unwrapped_layout));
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
pub(crate) struct LineLayouts {
    previous: FrameCache,
    current: FrameCache,
}

impl LineLayouts {
    pub fn for_next_render(self) -> Self {
        Self {
            previous: self.current,
            current: FrameCache::default(),
        }
    }

    /// Drops the lines the last render did not use again.
    pub fn finish_render(&mut self) {
        self.previous = FrameCache::default();
    }
}

/// A part that is laid out along with what is around it, but then kept by itself, takes its lines
/// with it, and gives them back when it is laid out there again.
impl WindowTextSystem {
    /// From here on the lines that are painted are noted.
    pub(crate) fn note_lines(&self) {
        *self.line_layout_cache.noted.lock() = Some(Vec::new());
    }

    pub(super) fn note_painted(&self, line: &Arc<WrappedLineLayout>) {
        if let Some(noted) = &mut *self.line_layout_cache.noted.lock() {
            noted.push(line.clone());
        }
    }

    /// Those of the noted lines that are in use here go to `layouts` too.
    pub(crate) fn copy_noted_lines(&self, layouts: &mut LineLayouts) {
        let noted = self.line_layout_cache.noted.lock().take();
        let noted = noted.unwrap_or_default();
        // A long block of code has thousands.
        let noted: FxHashSet<_> = noted.iter().map(Arc::as_ptr).collect();
        let current = self.line_layout_cache.current_frame.read();
        let mut taken = self.line_layout_cache.taken.lock();
        for (key, lines) in &current.wrapped_lines {
            for line in lines.iter().filter(|l| noted.contains(&Arc::as_ptr(l))) {
                layouts.current.insert_wrapped(key.clone(), line.clone());
                taken.insert(key.clone(), &line.unwrapped_layout);
            }
        }
    }

    /// The lines in `layouts` are found here, as if the last frame had used them.
    pub(crate) fn take_lines_from(&self, layouts: &mut LineLayouts) {
        let from = std::mem::take(&mut layouts.current);
        let mut previous = self.line_layout_cache.previous_frame.lock();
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
    pub fn new(platform_text_system: Arc<dyn PlatformTextSystem>) -> Self {
        Self {
            previous_frame: Mutex::default(),
            current_frame: RwLock::default(),
            platform_text_system,
            shaped: AtomicU64::new(0),
            noted: Mutex::default(),
            taken: Mutex::default(),
        }
    }

    pub fn lines_shaped(&self) -> u64 {
        self.shaped.load(Ordering::Relaxed)
    }

    /// Exchanges the lines in use with `layouts`.
    pub fn swap(&self, layouts: &mut LineLayouts) {
        std::mem::swap(&mut *self.previous_frame.lock(), &mut layouts.previous);
        std::mem::swap(&mut *self.current_frame.write(), &mut layouts.current);
    }

    pub fn finish_frame(&self) {
        let mut prev_frame = self.previous_frame.lock();
        let mut curr_frame = self.current_frame.write();
        std::mem::swap(&mut *prev_frame, &mut *curr_frame);
        curr_frame.clear();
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
        let key = &CacheKeyRef {
            text: text.as_ref(),
            font_size,
            runs,
            force_width: None,
        } as &dyn AsCacheKeyRef;

        let as_wide = |lines: &[Arc<WrappedLineLayout>]| {
            lines.iter().find(|l| l.wrap_width == wrap_width).cloned()
        };

        let current_frame = self.current_frame.upgradable_read();
        let mut at_another_width = None;
        if let Some(lines) = current_frame.wrapped_lines.get(key) {
            if let Some(layout) = as_wide(lines) {
                return layout;
            }
            at_another_width = Some(lines[0].unwrapped_layout.clone());
        }

        let previous_frame = self.previous_frame.lock();
        if let Some((key, lines)) = previous_frame.wrapped_lines.get_key_value(key) {
            if let Some(layout) = as_wide(lines) {
                let mut current_frame = RwLockUpgradableReadGuard::upgrade(current_frame);
                current_frame.insert_wrapped(key.clone(), layout.clone());
                return layout;
            }
            at_another_width.get_or_insert_with(|| lines[0].unwrapped_layout.clone());
        }
        drop(previous_frame);
        drop(current_frame);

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

        let mut current_frame = self.current_frame.write();
        current_frame.insert_wrapped(key, layout.clone());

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
        let key = &CacheKeyRef {
            text: text.as_ref(),
            font_size,
            runs,
            force_width,
        } as &dyn AsCacheKeyRef;

        let current_frame = self.current_frame.upgradable_read();
        if let Some(layout) = current_frame.lines.get(key) {
            return layout.clone();
        }

        let mut current_frame = RwLockUpgradableReadGuard::upgrade(current_frame);
        if let Some((key, layout)) = self.previous_frame.lock().lines.remove_entry(key) {
            current_frame.insert_line(key, layout.clone());
            layout
        } else if let Some((key, layout)) = {
            let taken = self.taken.lock();
            (taken.lines.get_key_value(key))
                .and_then(|(key, line)| Some((key.clone(), line.upgrade()?)))
        } {
            current_frame.insert_line(key, layout.clone());
            layout
        } else {
            let text = SharedString::from(text);
            let known = (self.platform_text_system.scales_with_font_size())
                .then(|| {
                    let mut previous = self.previous_frame.lock();
                    previous.at_another_size(&text, font_size, runs)
                })
                .flatten();
            let mut layout = match known {
                Some(line) => line.scaled_to(font_size),
                None => {
                    self.shaped.fetch_add(1, Ordering::Relaxed);
                    (self.platform_text_system).layout_line(&text, font_size, runs)
                }
            };

            if let Some(force_width) = force_width {
                let mut glyph_pos = 0;
                for run in layout.runs.iter_mut() {
                    for glyph in run.glyphs.iter_mut() {
                        if (glyph.position.x - glyph_pos * force_width).abs() > px(1.) {
                            glyph.position.x = glyph_pos * force_width;
                        }
                        glyph_pos += 1;
                    }
                }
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
    }
}

/// A run of text with a single font.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct FontRun {
    pub(crate) len: usize,
    pub(crate) font_id: FontId,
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::platform::CosmicTextSystem;

    /// A zoom step takes the lines of the frame before, scaled: the same as shaping them anew.
    #[test]
    fn a_line_at_another_width_is_wrapped_not_shaped() {
        let platform = Arc::new(CosmicTextSystem::new());
        let font = include_bytes!("../../../../clerse-ui/theme/assets/fonts/Geist-Regular.ttf");
        platform.add_fonts(vec![font.as_slice().into()]).unwrap();
        let text = SharedString::from("Token batch 792 updates, one more.");
        let runs = [FontRun {
            len: text.len(),
            font_id: platform.font_id(&crate::font("Geist")).unwrap(),
        }];
        let cache = LineLayoutCache::new(platform);
        for width in [90., 60., 200., 90.] {
            cache.finish_frame();
            let wrapped = |w| cache.layout_wrapped_line(&text, px(14.), &runs, Some(px(w)), None);
            let (line, narrow) = (wrapped(width), wrapped(40.));
            assert_eq!(line.wrap_width, Some(px(width)));
            assert!(narrow.wrap_boundaries.len() > line.wrap_boundaries.len());
            assert!(Arc::ptr_eq(&line, &wrapped(width)));
        }
        assert_eq!(cache.lines_shaped(), 1);
    }

    #[test]
    fn a_line_at_another_size_is_scaled_not_shaped() {
        let platform = Arc::new(CosmicTextSystem::new());
        let font = include_bytes!("../../../../clerse-ui/theme/assets/fonts/Geist-Regular.ttf");
        platform.add_fonts(vec![font.as_slice().into()]).unwrap();
        let font_id = platform.font_id(&crate::font("Geist")).unwrap();
        let text = SharedString::from("Token batch 792 updates, AVA fi ffi.");
        let runs = [FontRun {
            len: text.len(),
            font_id,
        }];
        let cache = LineLayoutCache::new(platform.clone());
        let wrap = Some(px(90.));

        cache.layout_wrapped_line(&text, px(28.), &runs, wrap, None);
        assert_eq!(cache.lines_shaped(), 1);
        for pct in (100..200).rev() {
            cache.finish_frame();
            let size = px(14. * pct as f32 / 100.);
            let line = cache.layout_wrapped_line(&text, size, &runs, wrap, None);
            let anew = platform.layout_line(&text, size, &runs);
            let line = &line.unwrapped_layout;
            let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
            assert!(near(line.width, anew.width) && line.font_size == size);
            assert!(near(line.ascent, anew.ascent) && near(line.descent, anew.descent));
            for (a, b) in line.runs.iter().zip(&anew.runs) {
                assert_eq!((a.font_id, a.glyphs.len()), (b.font_id, b.glyphs.len()));
                for (a, b) in a.glyphs.iter().zip(&b.glyphs) {
                    assert_eq!((a.id, a.index), (b.id, b.index));
                    assert!(near(a.position.x, b.position.x), "{pct}%: {a:?} {b:?}");
                }
            }
        }
        assert_eq!(cache.lines_shaped(), 1, "no step shaped it again");

        // Other text is shaped.
        let other = SharedString::from("other");
        cache.finish_frame();
        cache.layout_wrapped_line(&text, px(14.), &runs, wrap, None);
        cache.layout_line(&other, px(20.), &[], None);
        assert_eq!(cache.lines_shaped(), 2);

        // So is a line at a size that the frame before has: that is no zoom, but text in two
        // sizes on one screen.
        cache.finish_frame();
        cache.layout_line(&other, px(14.), &[], None);
        assert_eq!(cache.lines_shaped(), 3);
        // At a size it does not have, it is scaled.
        cache.layout_line(&other, px(15.), &[], None);
        assert_eq!(cache.lines_shaped(), 3);
    }

    /// What the system has installed joins the app's own fonts when a character is not theirs, and
    /// what was set before stays as it was.
    #[test]
    fn system_fonts_are_taken_when_a_character_needs_them() {
        let system = CosmicTextSystem::new();
        let geist =
            &include_bytes!("../../../../clerse-ui/theme/assets/fonts/Geist-Regular.ttf")[..];
        system.add_fonts(vec![geist.into()]).unwrap();
        let sans = system.font_id(&crate::font("Geist")).unwrap();
        let line = |text: &str| {
            let run = FontRun {
                len: text.len(),
                font_id: sans,
            };
            format!("{:?}", system.layout_line(text, px(13.), &[run]))
        };
        let before = line("Connecting to the daemon");
        assert!(!system.has_system_fonts(), "not needed yet");
        line("\u{2603}");
        assert!(system.has_system_fonts());
        assert_eq!(line("Connecting to the daemon"), before);
        assert_eq!(system.font_id(&crate::font("Geist")).unwrap(), sans);
    }

    /// A character that no font has, or one font in a thousand, is looked for once, and not again
    /// for each word that has it. It is drawn as ever: as the box of the font it is in.
    #[test]
    fn a_character_no_font_has_is_looked_for_once() {
        let system = CosmicTextSystem::new();
        let geist =
            &include_bytes!("../../../../clerse-ui/theme/assets/fonts/Geist-Regular.ttf")[..];
        system.add_fonts(vec![geist.into()]).unwrap();
        let sans = system.font_id(&crate::font("Geist")).unwrap();
        let line = |text: &str| {
            let run = FontRun {
                len: text.len(),
                font_id: sans,
            };
            system.layout_line(text, px(13.), &[run])
        };
        // The escape and the bell are in one block of characters, U+0378 and U+10FFFD in others.
        let strange = ["\u{1b}", "\u{7}", "\u{378}", "\u{10fffd}"];
        line("\u{378}"); // The fonts of the system are read.
        for n in 0..50 {
            for c in strange {
                line(&format!("w{n}{c}[32mline{n}{c} \u{e9}{c}"));
            }
        }
        assert_eq!(system.font_searches(), 3);

        for c in strange {
            let text = format!("a{c}\u{e9} {c}b{c}");
            let got = line(&text);
            let glyphs: Vec<_> = got.runs.iter().flat_map(|run| &run.glyphs).collect();
            let at: Vec<_> = glyphs.iter().map(|glyph| glyph.index).collect();
            let chars: Vec<_> = text.char_indices().map(|(at, _)| at).collect();
            assert_eq!(at, chars, "{c:?}");
            for (glyph, c_there) in glyphs.iter().zip(text.chars()) {
                assert_eq!(glyph.id.0 == 0, c.starts_with(c_there), "{c:?}");
            }
            assert_eq!((got.runs.len(), got.runs[0].font_id), (1, sans));
            assert_eq!(got.len, text.len());
        }
        // The preset fonts have these: nothing to look for.
        line("\u{4e2d}\u{6587}\u{3002} \u{2705} e\u{301} \u{26a0}\u{fe0f}");
        assert_eq!(system.font_searches(), 3);
    }

    /// A line put together from words shaped before is the line a new text system shapes, also
    /// after so much text that words were dropped in between.
    #[test]
    fn a_line_of_known_words_is_as_if_shaped_anew() {
        let new_system = || {
            let system = CosmicTextSystem::new();
            let fonts = [
                &include_bytes!("../../../../clerse-ui/theme/assets/fonts/Geist-Regular.ttf")[..],
                &include_bytes!("../../../../clerse-ui/theme/assets/fonts/GeistMono-Regular.ttf")[..],
            ];
            system.add_fonts(fonts.map(|f| f.into()).to_vec()).unwrap();
            let sans = system.font_id(&crate::font("Geist")).unwrap();
            let mono = system.font_id(&crate::font("Geist Mono")).unwrap();
            assert_ne!(sans, mono);
            (system, sans, mono)
        };
        let (known, sans, mono) = new_system();
        let size = px(13.);
        // The same words in other places, in the other font, and beside other words.
        let lines = [
            ("To office, AV. caf\u{e9} \u{2014} office", 10),
            ("office AV. To, \u{201c}office\u{201d} caf\u{e9}", 6),
            ("AV. To office", 0),
            ("AV. To office", 13),
        ];
        for round in 0..3 {
            for (text, in_mono) in lines {
                let runs: Vec<FontRun> = [(in_mono, mono), (text.len() - in_mono, sans)]
                    .into_iter()
                    .filter(|(len, _)| *len > 0)
                    .map(|(len, font_id)| FontRun { len, font_id })
                    .collect();
                let line = known.layout_line(text, size, &runs);
                let anew = new_system().0.layout_line(text, size, &runs);
                assert_eq!(format!("{line:?}"), format!("{anew:?}"), "round {round}");
            }
            let other = format!("word{round} ").repeat(40_000 / 6);
            let run = FontRun {
                len: other.len(),
                font_id: sans,
            };
            for _ in 0..2 {
                known.layout_line(&other, size, &[run]);
            }
        }
    }
}
