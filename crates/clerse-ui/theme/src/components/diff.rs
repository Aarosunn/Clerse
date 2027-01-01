use super::*;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
};

mod files;
pub use files::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
    Gap,
}

pub struct DiffLine {
    pub n: Option<u32>,
    pub new_n: Option<u32>,
    pub text: SharedString,
    pub kind: DiffKind,
    pub runs: Vec<CodeRun>,
}

pub fn diff_line(n: Option<u32>, text: impl Into<SharedString>, kind: DiffKind) -> DiffLine {
    DiffLine {
        n,
        new_n: None,
        text: text.into(),
        kind,
        runs: Vec::new(),
    }
}

pub trait DiffLines: Lines {
    fn places(&self) -> &[usize] {
        &[]
    }
    fn kind(&self, i: usize) -> DiffKind;
    fn number(&self, i: usize) -> (Option<u32>, Option<u32>);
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
    fn number(&self, i: usize) -> (Option<u32>, Option<u32>) {
        (self[i].n, self[i].new_n)
    }
}

const PREVIEW_SIGN_W: f32 = 22.;
const PREVIEW_PAD_R: f32 = 8.;
const PREVIEW_LINE: f32 = 1.55;

fn preview_row(l: DiffLine, agent: AgentLook) -> Div {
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
        DiffKind::Gap => (None, Some(color(agent.grey(PERM_DIFF_GAP)))),
    };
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

fn plain_text(text: &str) -> SharedString {
    SharedString::from(text.replace(' ', "\u{a0}"))
}

pub fn preview_rows<L: DiffLines>(
    id: impl Into<ElementId>,
    lines: L,
    agent: AgentLook,
) -> LongRows<Preview<L>> {
    long_rows(id, Preview { lines, agent })
}

pub struct Preview<L> {
    lines: L,
    agent: AgentLook,
}

impl<L: DiffLines> Preview<L> {
    fn drawn(&self, i: usize) -> std::borrow::Cow<'_, str> {
        let text = self.lines.text(i);
        if self.lines.kind(i) == DiffKind::Gap {
            return plain_text(text).to_string().into();
        }
        text.into()
    }
}

impl<L: DiffLines> RowSource for Preview<L> {
    fn count(&self) -> usize {
        self.lines.count()
    }
    fn same(&self, was: &Self) -> bool {
        self.agent == was.agent && self.lines.same(&was.lines)
    }
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32 {
        let room = width - text.u(PREVIEW_SIGN_W) - text.u(PREVIEW_PAD_R);
        let lines = text.lines(&self.drawn(i), TYPE_PERM_DIFF, room);
        lines as f32 * text.u(TYPE_PERM_DIFF) * PREVIEW_LINE
    }
    fn row(&self, i: usize) -> AnyElement {
        preview_row(line_of(&self.lines, i), self.agent).into_any_element()
    }
}

pub fn diff_preview(
    id: impl Into<ElementId>,
    lines: impl DiffLines,
    more: Option<AnyElement>,
    agent: AgentLook,
) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .mt(u(2.))
        .mb(u(8.))
        .pb(u(6.))
        .rounded(u(8.))
        .bg(color(agent.grey(PERM_DIFF_BG)))
        .overflow_hidden()
        .child(preview_rows(id, lines, agent).pad_top(6.))
        .children(more)
}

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

pub fn path_tail(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max {
        return path.to_string();
    }
    let keep = max.saturating_sub(1);
    let tail: String = path.chars().skip(n - keep).collect();
    format!("\u{2026}{tail}")
}

fn head_room(width: f32, new_file: bool, rest: usize, nav: usize) -> (usize, bool) {
    let advance = TYPE_MONO_SMALL * MONO_ADVANCE;
    let badge = if new_file {
        DIFF_HEAD_GAP + 2. * DIFF_BADGE_PAD
    } else {
        0.
    };
    let edges = DIFF_HEAD_GAP + DIFF_HEAD_PAD_L + DIFF_HEAD_PAD_R + 2. * VIEWS_WIN_BORDER_W;
    let free = width - edges - badge - rest as f32 * advance;
    let beside = free - DIFF_HEAD_GAP - nav as f32 * advance;
    let shows_nav = beside + DIFF_HEAD_GAP >= 0.;
    let path = (if shows_nav { beside } else { free } / advance).max(0.) as usize;
    (if path < PATH_LEAST { 0 } else { path }, shows_nav)
}

const PATH_LEAST: usize = 5;
const DIFF_HEAD_PAD_L: f32 = 14.;
const DIFF_HEAD_PAD_R: f32 = 10.;
const DIFF_BADGE_PAD: f32 = 7.;

const NAV_BUTTON: f32 = 22.;
const NAV_GAP: f32 = 2.;

pub struct HunkNav {
    pub at: usize,
    pub count: usize,
    pub jumps: Option<(Stops, Moved)>,
}

pub type Moved = Rc<dyn Fn(&mut App)>;

impl From<usize> for HunkNav {
    fn from(count: usize) -> Self {
        HunkNav {
            at: 0,
            count,
            jumps: None,
        }
    }
}

impl HunkNav {
    fn label(&self, at: usize) -> String {
        format!("hunk {} of {}", at + 1, self.count.max(1))
    }

    fn chars(&self) -> usize {
        let (widest, buttons) = match self.jumps {
            Some(_) => (
                self.count.saturating_sub(1),
                2. * (NAV_BUTTON + NAV_GAP) / (TYPE_MONO_SMALL * MONO_ADVANCE),
            ),
            None => (self.at, 0.),
        };
        self.label(widest).chars().count() + buttons.ceil() as usize
    }

    fn steps(self) -> Vec<Stateful<Div>> {
        let Some((stops, moved)) = self.jumps else {
            return vec![];
        };
        let button = |id, glyph, go: fn(&Stops)| {
            let (stops, moved) = (stops.clone(), moved.clone());
            step_button(id, glyph, move |cx| {
                go(&stops);
                moved(cx);
            })
        };
        vec![
            button("diff-prev", "\u{2191}", Stops::prev),
            button("diff-next", "\u{2193}", Stops::next),
        ]
    }
}

fn step_button(
    id: &'static str,
    glyph: &'static str,
    go: impl Fn(&mut App) + 'static,
) -> Stateful<Div> {
    mono(TYPE_MONO_SMALL, TEXT_SECONDARY)
        .id(id)
        .debug_selector(|| id.into())
        .size(u(NAV_BUTTON))
        .my(u(-4.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(6.))
        .cursor_pointer()
        .hover(|d| d.bg(color(WINDOW_RAISED)).text_color(color(TEXT)))
        .keeps_press()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            go(cx);
        })
        .child(glyph)
}

pub fn diff_head(
    path: &str,
    width: f32,
    new_file: bool,
    added: usize,
    removed: usize,
    nav: impl Into<HunkNav>,
) -> Div {
    let count = |c: u32, t: String| {
        mono(TYPE_MONO_SMALL, c)
            .flex_none()
            .child(SharedString::from(t))
    };
    let added = format!("+{added}");
    let removed = format!("\u{2212}{removed}");
    let nav = nav.into();
    let label = nav.label(nav.at);
    let jumps = nav.jumps.is_some();
    let chars = |t: &str| t.chars().count();
    let badge = if new_file { chars("new file") } else { 0 };
    let rest = chars(&added) + 1 + chars(&removed) + badge;
    let (path_chars, shows_label) = head_room(width, new_file, rest, nav.chars());
    let shows_path = path_chars > 0 && (shows_label || !jumps);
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
        .children(shows_path.then(|| {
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
        .child(
            div()
                .flex_none()
                .flex()
                .gap(u(TYPE_MONO_SMALL * MONO_ADVANCE))
                .debug_selector(|| "diff-counts".into())
                .child(count(SUCCESS, added))
                .child(count(DANGER, removed)),
        )
        .children((shows_label || jumps).then(|| {
            let at = nav.at;
            let selector = move || match jumps {
                true => format!("diff-place-{}", at + 1),
                false => "diff-hunks".into(),
            };
            // taffy 0.9.0 drops the gaps of a row that holds an auto margin
            // (`distribute_remaining_free_space`).
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_end()
                .gap(u(NAV_GAP))
                .children(shows_label.then(|| {
                    mono(TYPE_MONO_SMALL, TEXT_HINT)
                        .flex_none()
                        .debug_selector(selector)
                        .child(SharedString::from(label))
                }))
                .children(nav.steps())
        }))
}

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

type Pair = (Option<usize>, Option<usize>);

fn pair_rows(kinds: impl Iterator<Item = DiffKind>, places: &[usize]) -> (Vec<Pair>, Vec<usize>) {
    fn flush(out: &mut Vec<Pair>, del: &mut Vec<usize>, add: &mut Vec<usize>) {
        for k in 0..del.len().max(add.len()) {
            out.push((del.get(k).copied(), add.get(k).copied()));
        }
        del.clear();
        add.clear();
    }
    let (mut out, mut del, mut add) = (vec![], vec![], vec![]);
    let mut stops = Vec::with_capacity(places.len());
    for (i, kind) in kinds.enumerate() {
        if places.get(stops.len()) == Some(&i) {
            flush(&mut out, &mut del, &mut add);
            stops.push(out.len());
        }
        match kind {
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
    (out, stops)
}

const GAP_MARGIN: f32 = 6.;
const GAP_PAD_X: f32 = 14.;
const GAP_PAD_Y: f32 = 3.;
const GAP_LINE: f32 = 1.25;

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
                .children(l.n.map(|n| SharedString::from(n.to_string()))),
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

const HALF_BESIDE: f32 = DIFF_NUM_W + DIFF_CODE_PAD + DIFF_CODE_PAD_R;

fn half_height<L: DiffLines>(lines: &L, i: usize, width: f32, text: &mut RowText) -> f32 {
    let n = text.lines(lines.text(i), CODE_SIZE, width - text.u(HALF_BESIDE));
    n as f32 * text.u(CODE_SIZE) * CODE_LINE
}

fn gap_height(text: &RowText) -> f32 {
    text.u(TYPE_DIFF_GAP) * GAP_LINE + 2. * text.u(GAP_MARGIN) + 2. * text.u(GAP_PAD_Y)
}

pub struct SplitDiff<L> {
    lines: L,
    pairs: Vec<Pair>,
    stops: Vec<usize>,
}

impl<L: DiffLines> SplitDiff<L> {
    fn gap(&self, i: usize) -> Option<usize> {
        self.pairs[i]
            .0
            .filter(|l| self.lines.kind(*l) == DiffKind::Gap)
    }

    fn right(&self, i: usize) -> Option<DiffLine> {
        let mut line = line_of(&self.lines, self.pairs[i].1?);
        if line.kind == DiffKind::Context {
            line.n = line.new_n.or(line.n);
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
        let kinds = (0..self.lines.count()).map(|i| self.lines.kind(i));
        (self.pairs, self.stops) = pair_rows(kinds, self.lines.places());
    }
    fn stops(&self) -> &[usize] {
        &self.stops
    }
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32 {
        if self.gap(i).is_some() {
            return gap_height(text);
        }
        let (l, r) = self.pairs[i];
        let mut half = |l: usize| half_height(&self.lines, l, width / 2., text);
        let left = l.map_or(0., &mut half);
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

pub fn diff_split<L: DiffLines>(id: impl Into<ElementId>, lines: L) -> LongRows<SplitDiff<L>> {
    long_rows(
        id,
        SplitDiff {
            lines,
            pairs: vec![],
            stops: vec![],
        },
    )
}

pub struct StackedDiff<L> {
    lines: L,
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
        let kinds = (0..self.lines.count()).map(|i| self.lines.kind(i));
        self.order = stacked_rows(kinds, self.lines.places());
    }
    fn stops(&self) -> &[usize] {
        self.lines.places()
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

fn stacked_rows(kinds: impl Iterator<Item = DiffKind>, places: &[usize]) -> Vec<usize> {
    let one = |(l, r): Pair| l.into_iter().chain(r.filter(|r| l != Some(*r)));
    let (pairs, _) = pair_rows(kinds, places);
    pairs.into_iter().flat_map(one).collect()
}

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
            pair_rows(rows.into_iter(), &[]).0,
            [(Some(0), Some(3)), (Some(1), Some(4)), (Some(2), None)]
        );
        let rows = [Context, Removed, Removed, Added, Context];
        assert_eq!(stacked_rows(rows.into_iter(), &[]), [0, 1, 3, 2, 4]);
        assert_eq!(pair_rows([Added].into_iter(), &[]).0, [(None, Some(0))]);
        assert_eq!(
            pair_rows([Added, Removed, Gap, Context].into_iter(), &[]).0,
            [
                (None, Some(0)),
                (Some(1), None),
                (Some(2), None),
                (Some(3), Some(3))
            ]
        );
    }

    #[test]
    fn an_unchanged_line_is_the_same_on_both_sides_but_for_its_number() {
        let mut line = diff_line(Some(4), "let a = 1;", DiffKind::Context);
        line.new_n = Some(9);
        line.runs = vec![CodeRun::new("let", CODE_TEXT)];
        let mut diff = SplitDiff {
            lines: vec![line],
            pairs: vec![],
            stops: vec![],
        };
        diff.prepare();
        let right = diff.right(0).unwrap();
        assert_eq!((right.n, right.runs.len()), (Some(9), 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (with, without) = (
            head_room(500., true, rest + 8, nav),
            head_room(500., false, rest, nav),
        );
        assert!(with.1 && with.0 + 8 < without.0);
    }
}
