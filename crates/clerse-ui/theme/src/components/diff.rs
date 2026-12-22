//! Diff parts: lines, columns, split and stacked views, previews.

use super::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
};

/// How a diff line changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
    /// The "n unchanged lines" row between two hunks (UX page `.dv-sep`).
    Gap,
}

/// A numbered diff line.
pub struct DiffLine {
    pub n: u32,
    /// A context line's number in the new file, where it differs from `n`.
    pub new_n: Option<u32>,
    pub text: SharedString,
    pub kind: DiffKind,
    /// The text cut into coloured runs; empty draws it plain.
    pub runs: Vec<CodeRun>,
}

pub fn diff_line(n: u32, text: impl Into<SharedString>, kind: DiffKind) -> DiffLine {
    DiffLine {
        n,
        new_n: None,
        text: text.into(),
        kind,
        runs: Vec::new(),
    }
}

/// One numbered diff line: tinted when added or removed.
fn diff_line_row(l: DiffLine, pl: f32, num_w: f32, gap: f32) -> Div {
    let (bg, c) = match l.kind {
        DiffKind::Context => (None, TEXT_SECONDARY),
        DiffKind::Gap => (Some(DIFF_GAP_BG), DIFF_GAP_INK),
        DiffKind::Added => (Some(DIFF_ADDED_BG), SUCCESS),
        DiffKind::Removed => (Some(DIFF_REMOVED_BG), DANGER),
    };
    let num = mono(TYPE_MONO_DIFF, TEXT_FAINT).w(u(num_w));
    let r = mono(TYPE_MONO_DIFF, c)
        .h(u(20.))
        .flex_none()
        .pl(u(pl))
        .pr(u(8.))
        .flex()
        .items_center()
        .gap(u(gap))
        .child(num.child(SharedString::from(l.n.to_string())))
        .child(SharedString::from(l.text.replace(' ', "\u{a0}")));
    match bg {
        Some(b) => r.bg(color(b)),
        None => r,
    }
}

/// One side of a diff: its head word ("before" / "after") over numbered lines.
fn diff_column(head: &str, rows: Vec<DiffLine>) -> Div {
    let rows = rows.into_iter().map(|l| diff_line_row(l, 8., 18., 10.));
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .pt(u(8.))
        .pb(u(6.))
        .child(
            mono(TYPE_MONO_TINY, TEXT_FAINT)
                .h(u(26.))
                .flex_none()
                .px(u(10.))
                .flex()
                .items_center()
                .child(SharedString::from(head.to_string())),
        )
        .children(rows)
}

/// Before / after diff body: two columns, line numbers, added and removed row tints.
pub fn diff_block(before: Vec<DiffLine>, after: Vec<DiffLine>) -> Div {
    div()
        .w_full()
        .flex()
        .child(diff_column("before", before))
        .child(div().w(gpui::px(1.)).bg(color(WINDOW_HAIRLINE)))
        .child(diff_column("after", after))
}

/// The lines of a diff ([`Lines`]) and what each one is.
pub trait DiffLines: Lines {
    fn kind(&self, i: usize) -> DiffKind;
    /// The number of line `i`, and that of a context line in the new file where it differs.
    fn number(&self, i: usize) -> (u32, Option<u32>);
}

fn line_of<L: DiffLines>(lines: &L, i: usize) -> DiffLine {
    let (n, new_n) = lines.number(i);
    DiffLine {
        n,
        new_n,
        text: lines.text(i).to_string().into(),
        kind: lines.kind(i),
        runs: lines.runs(i),
    }
}

/// Lines that are all there, coloured or plain.
impl Lines for Vec<DiffLine> {
    fn count(&self) -> usize {
        Vec::len(self)
    }
    fn text(&self, i: usize) -> &str {
        &self[i].text
    }
    fn runs(&self, i: usize) -> Vec<CodeRun> {
        self[i].runs.clone()
    }
    fn same(&self, _: &Self) -> bool {
        false
    }
}

impl DiffLines for Vec<DiffLine> {
    fn kind(&self, i: usize) -> DiffKind {
        self[i].kind
    }
    fn number(&self, i: usize) -> (u32, Option<u32>) {
        (self[i].n, self[i].new_n)
    }
}

/// The width of the sign column in a permission card, and the room right of a line's text.
const PREVIEW_SIGN_W: f32 = 22.;
const PREVIEW_PAD_R: f32 = 8.;
/// `.tperm-diff`: 12 px / 1.55.
const PREVIEW_LINE: f32 = 1.55;

/// One line of [`diff_preview`].
fn preview_row(l: DiffLine) -> Div {
    let text = if l.runs.is_empty() {
        plain_text(&l.text).into_any_element()
    } else {
        code_text(&l.runs, 0.).into_any_element()
    };
    let (sign, bg) = match l.kind {
        DiffKind::Added => (Some(("+", PERM_DIFF_ADD)), Some(color_a(PERM_DIFF_ADD_BG))),
        DiffKind::Removed => (
            Some(("\u{2212}", PERM_DIFF_DEL)),
            Some(color_a(PERM_DIFF_DEL_BG)),
        ),
        DiffKind::Context => (None, None),
        DiffKind::Gap => (None, Some(color(DIFF_GAP_BG))),
    };
    // The text is the row's own, beside the sign's column: a cell of its own would be one more
    // element in each of the rows that are laid out as the chat scrolls.
    let r = mono(TYPE_PERM_DIFF, PERM_CARD_TEXT)
        .relative()
        .w_full()
        .pl(u(PREVIEW_SIGN_W))
        .pr(u(PREVIEW_PAD_R))
        .line_height(gpui::relative(PREVIEW_LINE))
        .whitespace_normal()
        .children(sign.map(|(sign, ink)| {
            (div().absolute().top_0().left_0())
                .w(u(PREVIEW_SIGN_W))
                .flex()
                .justify_center()
                .text_color(color(ink))
                .child(sign)
        }))
        .child(text);
    match bg {
        Some(b) => r.bg(b),
        None => r,
    }
}

/// A line without colours: its spaces do not break it.
fn plain_text(text: &str) -> SharedString {
    SharedString::from(text.replace(' ', "\u{a0}"))
}

/// The rows of [`diff_preview`].
pub fn preview_rows<L: DiffLines>(id: impl Into<ElementId>, lines: L) -> LongRows<Preview<L>> {
    long_rows(id, Preview(lines))
}

/// See [`preview_rows`].
pub struct Preview<L>(L);

impl<L: DiffLines> Preview<L> {
    /// Row `i`'s text as [`preview_row`] draws it.
    fn drawn(&self, i: usize) -> std::borrow::Cow<'_, str> {
        let text = self.0.text(i);
        if self.0.kind(i) == DiffKind::Gap {
            return plain_text(text).to_string().into();
        }
        text.into()
    }
}

impl<L: DiffLines> RowSource for Preview<L> {
    fn count(&self) -> usize {
        self.0.count()
    }
    fn same(&self, was: &Self) -> bool {
        self.0.same(&was.0)
    }
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32 {
        let room = width - text.u(PREVIEW_SIGN_W) - text.u(PREVIEW_PAD_R);
        let lines = text.lines(&self.drawn(i), TYPE_PERM_DIFF, room);
        lines as f32 * text.u(TYPE_PERM_DIFF) * PREVIEW_LINE
    }
    fn row(&self, i: usize) -> AnyElement {
        preview_row(line_of(&self.0, i)).into_any_element()
    }
}

/// The diff lines inside a permission card (UX page `.tperm-diff`): a dark well, no outline, each
/// line a 22 px sign column (`+` green, `−` red, tinted rows) and its text in 12 px mono,
/// syntax-coloured when the line has `runs`. The user decides by them, so a long line wraps
/// (`pre-wrap`); `more`: the [`diff_more`] line, if some were left out.
pub fn diff_preview(
    id: impl Into<ElementId>,
    lines: impl DiffLines,
    more: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .mt(u(2.))
        .mb(u(8.))
        .pb(u(6.))
        .rounded(u(8.))
        .bg(color(PERM_DIFF_BG))
        .overflow_hidden()
        .child(preview_rows(id, lines).pad_top(6.))
        .children(more)
}

/// "… N more lines" under a card's diff: a click shows them in place.
pub fn diff_more(
    id: impl Into<ElementId>,
    n: usize,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let s = if n == 1 { "" } else { "s" };
    mono(TYPE_PERM_MORE, PERM_DIFF_MORE)
        .id(id)
        .pt(u(3.))
        .px(u(22.))
        .cursor_pointer()
        .hover(|d| d.text_color(color(PERM_CARD_TEXT)))
        .on_click(on_click)
        .child(SharedString::from(format!("\u{2026} {n} more line{s}")))
}

/// `path` cut from its start to at most `max` characters (the page truncates a path from the
/// left, so the file name stays).
pub fn path_tail(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max {
        return path.to_string();
    }
    let keep = max.saturating_sub(1);
    let tail: String = path.chars().skip(n - keep).collect();
    format!("\u{2026}{tail}")
}

/// What of a unified diff's head fits a card `width` wide: how many characters of the path, and
/// whether "hunk 1 of n" does. The path gives way first, as the page's `.dv-path` does, and goes
/// below [`PATH_LEAST`] (the tab names the file too); then the hunk count goes, never cut. `rest`:
/// the characters of the counts and the badge, `nav`: those of the hunk count.
fn head_room(width: f32, new_file: bool, rest: usize, nav: usize) -> (usize, bool) {
    let advance = TYPE_MONO_SMALL * MONO_ADVANCE;
    let badge = if new_file {
        DIFF_HEAD_GAP + 2. * DIFF_BADGE_PAD
    } else {
        0.
    };
    // Between path and counts, and the padding within the card's border.
    let edges = DIFF_HEAD_GAP + DIFF_HEAD_PAD_L + DIFF_HEAD_PAD_R + 2. * VIEWS_WIN_BORDER_W;
    let free = width - edges - badge - rest as f32 * advance;
    let beside = free - DIFF_HEAD_GAP - nav as f32 * advance;
    // Without a path there is no gap after it.
    let shows_nav = beside + DIFF_HEAD_GAP >= 0.;
    let path = (if shows_nav { beside } else { free } / advance).max(0.) as usize;
    (if path < PATH_LEAST { 0 } else { path }, shows_nav)
}

/// Fewer characters of a path than these say nothing.
const PATH_LEAST: usize = 5;
/// `.dv-head`'s padding, and `.dv-badge`'s at each side.
const DIFF_HEAD_PAD_L: f32 = 14.;
const DIFF_HEAD_PAD_R: f32 = 10.;
const DIFF_BADGE_PAD: f32 = 7.;

/// A unified diff's head (`.dv-head`): the file path, a "new file" badge for a whole new file,
/// the `+added −removed` counts and "hunk 1 of n" at the right. `width` is the card's, which
/// says what of it fits ([`head_room`]).
pub fn diff_head(
    path: &str,
    width: f32,
    new_file: bool,
    added: usize,
    removed: usize,
    hunks: usize,
) -> Div {
    let count = |c: u32, t: String| {
        mono(TYPE_MONO_SMALL, c)
            .flex_none()
            .child(SharedString::from(t))
    };
    let added = format!("+{added}");
    let removed = format!("\u{2212}{removed}");
    let nav = format!("hunk 1 of {}", hunks.max(1));
    let chars = |t: &str| t.chars().count();
    let badge = if new_file { chars("new file") } else { 0 };
    let rest = chars(&added) + 1 + chars(&removed) + badge;
    let (path_chars, shows_nav) = head_room(width, new_file, rest, chars(&nav));
    mono(TYPE_MONO_SMALL, CODE_TEXT)
        .flex_none()
        .w_full()
        .pl(u(DIFF_HEAD_PAD_L))
        .pr(u(DIFF_HEAD_PAD_R))
        .py(u(9.))
        .gap(u(DIFF_HEAD_GAP))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(color(WINDOW_HAIRLINE))
        .children((path_chars > 0).then(|| {
            mono(TYPE_MONO_SMALL, CODE_TEXT)
                .flex_none()
                .debug_selector(|| "diff-path".into())
                .child(SharedString::from(path_tail(path, path_chars)))
        }))
        .children(new_file.then(|| {
            mono(TYPE_MONO_SMALL, SUCCESS)
                .flex_none()
                .px(u(DIFF_BADGE_PAD))
                .py(u(1.))
                .rounded(u(9.))
                .bg(color_a(DIFF_BADGE_BG))
                .child("new file")
        }))
        // One group, a space apart (`.dv-c`).
        .child(
            div()
                .flex_none()
                .flex()
                .gap(u(TYPE_MONO_SMALL * MONO_ADVANCE))
                .debug_selector(|| "diff-counts".into())
                .child(count(SUCCESS, added))
                .child(count(DANGER, removed)),
        )
        .children(shows_nav.then(|| {
            // It takes the rest of the row: with `ml_auto` taffy drops the row's gaps.
            div().flex_1().flex().justify_end().child(
                mono(TYPE_MONO_SMALL, TEXT_HINT)
                    .flex_none()
                    .debug_selector(|| "diff-hunks".into())
                    .child(SharedString::from(nav)),
            )
        }))
}

/// A note over a diff's rows (`.dv-ban`): an inset card, red when the edit failed (`bad`),
/// neutral when the user rejected it.
pub fn diff_banner(text: &str, bad: bool) -> Div {
    let (bg, ink) = if bad {
        (color_a(DIFF_BANNER_BAD_A), DIFF_BANNER_BAD_INK)
    } else {
        (color(DIFF_BANNER_BG), CODE_TEXT)
    };
    div()
        .flex_none()
        .mx(u(12.))
        .mt(u(10.))
        .mb(u(2.))
        .px(u(11.))
        .py(u(8.))
        .rounded(u(8.))
        .bg(bg)
        .font_family(ui_font())
        .text_size(u(12.5))
        .line_height(gpui::relative(1.45))
        .text_color(color(ink))
        .whitespace_normal()
        .child(SharedString::from(text.to_string()))
}

/// The lines on the left and on the right of one row.
type Pair = (Option<usize>, Option<usize>);

/// Pairs an edit's lines for two columns: each removed run sits beside the added run after it,
/// the shorter side gets `None`; context lines sit on both sides, a gap on the left.
fn pair_rows(kinds: impl Iterator<Item = DiffKind>) -> Vec<Pair> {
    fn flush(out: &mut Vec<Pair>, del: &mut Vec<usize>, add: &mut Vec<usize>) {
        for k in 0..del.len().max(add.len()) {
            out.push((del.get(k).copied(), add.get(k).copied()));
        }
        del.clear();
        add.clear();
    }
    let (mut out, mut del, mut add) = (vec![], vec![], vec![]);
    for (i, kind) in kinds.enumerate() {
        match kind {
            // A removed line after an added one starts the next run.
            DiffKind::Removed => {
                if !add.is_empty() {
                    flush(&mut out, &mut del, &mut add);
                }
                del.push(i);
            }
            DiffKind::Added => add.push(i),
            DiffKind::Context => {
                flush(&mut out, &mut del, &mut add);
                out.push((Some(i), Some(i)));
            }
            DiffKind::Gap => {
                flush(&mut out, &mut del, &mut add);
                out.push((Some(i), None));
            }
        }
    }
    flush(&mut out, &mut del, &mut add);
    out
}

/// Around the separator row, and inside it above and below its text.
const GAP_MARGIN: f32 = 6.;
const GAP_PAD_X: f32 = 14.;
const GAP_PAD_Y: f32 = 3.;
const GAP_LINE: f32 = 1.25;

/// The separator row between two hunks.
fn diff_gap(text: SharedString) -> Div {
    mono(TYPE_DIFF_GAP, DIFF_GAP_INK)
        .w_full()
        .flex_none()
        .my(u(GAP_MARGIN))
        .px(u(GAP_PAD_X))
        .py(u(GAP_PAD_Y))
        .line_height(gpui::relative(GAP_LINE))
        .bg(color(DIFF_GAP_BG))
        .child(text)
}

/// One half of a split row: number column (right-aligned, fills its 40 px), then the code,
/// which wraps; a hatched blank where this side has no line.
fn diff_half(l: Option<DiffLine>) -> Div {
    let half = div().flex_1().min_w_0().flex().items_start();
    let Some(l) = l else {
        return half.bg(gpui::pattern_slash(color_a(DIFF_NIL_STRIPE), 1., 6.));
    };
    let bg = match l.kind {
        DiffKind::Context => None,
        DiffKind::Gap => Some(color(DIFF_GAP_BG)),
        DiffKind::Added => Some(color_a(DIFF_CARD_ADD_A)),
        DiffKind::Removed => Some(color_a(DIFF_CARD_DEL_A)),
    };
    let runs = if l.runs.is_empty() {
        vec![CodeRun::new(l.text.clone(), CODE_TEXT)]
    } else {
        l.runs
    };
    let fade = if l.kind == DiffKind::Removed {
        DIFF_DEL_FADE
    } else {
        0.
    };
    let cell = |c: u32| mono(CODE_SIZE, c).line_height(gpui::relative(CODE_LINE));
    let half = half
        .child(
            cell(TEXT_FAINT)
                .w(u(DIFF_NUM_W))
                .flex_none()
                .pr(u(DIFF_CODE_PAD))
                .flex()
                .justify_end()
                .child(SharedString::from(l.n.to_string())),
        )
        .child(
            cell(CODE_TEXT)
                .flex_1()
                .min_w_0()
                .pl(u(DIFF_CODE_PAD))
                .pr(u(DIFF_CODE_PAD_R))
                .whitespace_normal()
                .child(code_text(&runs, fade)),
        );
    match bg {
        Some(b) => half.bg(b),
        None => half,
    }
}

/// Beside a line's text in a half: its number and the room around both.
const HALF_BESIDE: f32 = DIFF_NUM_W + DIFF_CODE_PAD + DIFF_CODE_PAD_R;

/// How tall [`diff_half`] is with line `i`, `width` wide.
fn half_height<L: DiffLines>(lines: &L, i: usize, width: f32, text: &mut RowText) -> f32 {
    let n = text.lines(lines.text(i), CODE_SIZE, width - text.u(HALF_BESIDE));
    n as f32 * text.u(CODE_SIZE) * CODE_LINE
}

fn gap_height(text: &RowText) -> f32 {
    text.u(TYPE_DIFF_GAP) * GAP_LINE + 2. * text.u(GAP_MARGIN) + 2. * text.u(GAP_PAD_Y)
}

/// See [`diff_split`].
pub struct SplitDiff<L> {
    lines: L,
    pairs: Vec<Pair>,
}

impl<L: DiffLines> SplitDiff<L> {
    /// The text of row `i` if it is the separator between two hunks.
    fn gap(&self, i: usize) -> Option<usize> {
        self.pairs[i]
            .0
            .filter(|l| self.lines.kind(*l) == DiffKind::Gap)
    }

    /// The right half of row `i`: a context line stands there with its number in the new file.
    fn right(&self, i: usize) -> Option<DiffLine> {
        let mut line = line_of(&self.lines, self.pairs[i].1?);
        if line.kind == DiffKind::Context {
            line.n = line.new_n.unwrap_or(line.n);
        }
        Some(line)
    }
}

impl<L: DiffLines> RowSource for SplitDiff<L> {
    fn count(&self) -> usize {
        self.pairs.len()
    }
    fn same(&self, was: &Self) -> bool {
        self.lines.same(&was.lines)
    }
    fn prepare(&mut self) {
        self.pairs = pair_rows((0..self.lines.count()).map(|i| self.lines.kind(i)));
    }
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32 {
        if self.gap(i).is_some() {
            return gap_height(text);
        }
        let (l, r) = self.pairs[i];
        let mut half = |l: usize| half_height(&self.lines, l, width / 2., text);
        let left = l.map_or(0., &mut half);
        // A context line is the same on both sides.
        if l == r {
            left
        } else {
            r.map_or(left, |r| left.max(half(r)))
        }
    }
    fn fixed(&self, i: usize) -> bool {
        self.gap(i).is_some()
    }
    fn row(&self, i: usize) -> AnyElement {
        if let Some(gap) = self.gap(i) {
            return diff_gap(self.lines.text(gap).to_string().into()).into_any_element();
        }
        let left = self.pairs[i].0.map(|l| line_of(&self.lines, l));
        div()
            .w_full()
            .flex_none()
            .flex()
            .child(diff_half(left))
            .child(diff_half(self.right(i)))
            .into_any_element()
    }
}

/// The rows of an edit side by side (canvas): old left, new right, rows edge to edge, no divider.
pub fn diff_split<L: DiffLines>(id: impl Into<ElementId>, lines: L) -> LongRows<SplitDiff<L>> {
    long_rows(
        id,
        SplitDiff {
            lines,
            pairs: vec![],
        },
    )
}

/// See [`diff_stacked`].
pub struct StackedDiff<L> {
    lines: L,
    /// The line each row shows.
    order: Vec<usize>,
}

impl<L: DiffLines> RowSource for StackedDiff<L> {
    fn count(&self) -> usize {
        self.order.len()
    }
    fn same(&self, was: &Self) -> bool {
        self.lines.same(&was.lines)
    }
    fn prepare(&mut self) {
        self.order = stacked_rows((0..self.lines.count()).map(|i| self.lines.kind(i)));
    }
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32 {
        match self.fixed(i) {
            true => gap_height(text),
            false => half_height(&self.lines, self.order[i], width, text),
        }
    }
    fn fixed(&self, i: usize) -> bool {
        self.lines.kind(self.order[i]) == DiffKind::Gap
    }
    fn row(&self, i: usize) -> AnyElement {
        let l = line_of(&self.lines, self.order[i]);
        if l.kind == DiffKind::Gap {
            return diff_gap(l.text).into_any_element();
        }
        let row = div().w_full().flex_none().flex();
        row.child(diff_half(Some(l))).into_any_element()
    }
}

/// The rows of an edit for one column: each removed line, then the added line it sits beside in
/// two (UX page `.tview.narrow .dl2`), an unchanged line once.
fn stacked_rows(kinds: impl Iterator<Item = DiffKind>) -> Vec<usize> {
    let one = |(l, r): Pair| l.into_iter().chain(r.filter(|r| l != Some(*r)));
    pair_rows(kinds).into_iter().flat_map(one).collect()
}

/// The rows of an edit stacked (a narrow View): one full-width row each.
pub fn diff_stacked<L: DiffLines>(id: impl Into<ElementId>, lines: L) -> LongRows<StackedDiff<L>> {
    let order = vec![];
    long_rows(id, StackedDiff { lines, order })
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn a_long_path_keeps_its_end() {
        assert_eq!(path_tail("src/views/input.rs", 40), "src/views/input.rs");
        assert_eq!(path_tail("src/views/input.rs", 9), "\u{2026}input.rs");
    }

    #[test]
    fn removed_run_pairs_with_the_added_run_after_it() {
        use DiffKind::*;
        let rows = [Removed, Removed, Removed, Added, Added];
        assert_eq!(
            pair_rows(rows.into_iter()),
            [(Some(0), Some(3)), (Some(1), Some(4)), (Some(2), None)]
        );
        // In one column the pairs stay together.
        let rows = [Context, Removed, Removed, Added, Context];
        assert_eq!(stacked_rows(rows.into_iter()), [0, 1, 3, 2, 4]);
        // Pure addition: blank old side.
        assert_eq!(pair_rows([Added].into_iter()), [(None, Some(0))]);
        assert_eq!(
            pair_rows([Added, Removed, Gap, Context].into_iter()),
            [
                (None, Some(0)),
                (Some(1), None),
                (Some(2), None),
                (Some(3), Some(3))
            ]
        );
    }

    /// Artifact `renderDiff`: an unchanged line is coloured on both sides, each with its number.
    #[test]
    fn an_unchanged_line_is_the_same_on_both_sides_but_for_its_number() {
        let mut line = diff_line(4, "let a = 1;", DiffKind::Context);
        line.new_n = Some(9);
        line.runs = vec![CodeRun::new("let", CODE_TEXT)];
        let mut diff = SplitDiff {
            lines: vec![line],
            pairs: vec![],
        };
        diff.prepare();
        let right = diff.right(0).unwrap();
        assert_eq!((right.n, right.runs.len()), (9, 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a head draws is never wider than its card.
    #[test]
    fn a_narrow_diff_head_gives_up_path_then_hunks_and_cuts_nothing() {
        let (rest, nav) = ("+4 -5".len(), "hunk 1 of 2".len());
        let ch = TYPE_MONO_SMALL * MONO_ADVANCE;
        let edges = DIFF_HEAD_PAD_L + DIFF_HEAD_PAD_R + 2. * VIEWS_WIN_BORDER_W;
        let mut last = (0, false);
        for w in 100..600 {
            let (path, hunks) = head_room(w as f32, false, rest, nav);
            let parts = [path, rest, if hunks { nav } else { 0 }];
            let gaps = parts.iter().filter(|&&n| n > 0).count() - 1;
            let wide = parts.iter().sum::<usize>() as f32 * ch + gaps as f32 * DIFF_HEAD_GAP;
            assert!(wide + edges <= w as f32 + 0.01, "{w}: {path} {hunks}");
            assert!(hunks || !last.1, "{w}: a wider head shows no less");
            last = (path, hunks);
        }
        assert_eq!(head_room(170., false, rest, nav), (0, true));
        // The badge takes its room from the path.
        let (with, without) = (
            head_room(500., true, rest + 8, nav),
            head_room(500., false, rest, nav),
        );
        assert!(with.1 && with.0 + 8 < without.0);
    }
}
