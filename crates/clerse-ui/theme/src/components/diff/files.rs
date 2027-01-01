use super::*;
use crate::motion::SWAP_RISE;
use gpui::{RenderOnce, ScrollHandle, prelude::FluentBuilder};

pub struct FileHead {
    pub path: SharedString,
    pub new_file: bool,
    pub added: usize,
    pub removed: usize,
}

pub trait ChangedFiles: 'static {
    type Lines: DiffLines;
    fn count(&self) -> usize;
    fn same(&self, was: &Self) -> bool;
    fn head(&self, file: usize) -> FileHead;
    fn lines(&self, file: usize) -> Self::Lines;
    fn one_sided(&self, file: usize) -> bool;
    fn left_out(&self) -> usize;
}

const HEAD_H: f32 = 36.;
const TOP_LINE: f32 = 1.;
const AIR_ABOVE: f32 = 6.;
const AIR_BELOW: f32 = 10.;
const NAV_WORDS_GAP: f32 = 4.;

enum Changes<L> {
    Beside(SplitDiff<L>),
    Stacked(StackedDiff<L>),
}

impl<L: DiffLines> Changes<L> {
    fn of(lines: L, beside: bool) -> Self {
        if beside {
            let mut diff = SplitDiff {
                lines,
                pairs: vec![],
                stops: vec![],
            };
            diff.prepare();
            return Changes::Beside(diff);
        }
        let order = vec![];
        let mut diff = StackedDiff { lines, order };
        diff.prepare();
        Changes::Stacked(diff)
    }

    fn count(&self) -> usize {
        match self {
            Changes::Beside(diff) => diff.count(),
            Changes::Stacked(diff) => diff.count(),
        }
    }

    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32 {
        match self {
            Changes::Beside(diff) => diff.height(i, width, text),
            Changes::Stacked(diff) => diff.height(i, width, text),
        }
    }

    fn fixed(&self, i: usize) -> bool {
        match self {
            Changes::Beside(diff) => diff.fixed(i),
            Changes::Stacked(diff) => diff.fixed(i),
        }
    }

    fn row(&self, i: usize) -> AnyElement {
        match self {
            Changes::Beside(diff) => diff.row(i),
            Changes::Stacked(diff) => diff.row(i),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Head(usize),
    Air(f32),
    Line(usize, usize),
    LeftOut,
}

pub struct FilesDiff<F: ChangedFiles> {
    files: F,
    beside: bool,
    changes: Vec<Changes<F::Lines>>,
    heads: Vec<usize>,
    count: usize,
}

impl<F: ChangedFiles> FilesDiff<F> {
    fn at(&self, i: usize) -> Row {
        if self.files.left_out() > 0 && i + 1 == self.count {
            return Row::LeftOut;
        }
        let file = self.heads.partition_point(|head| *head <= i) - 1;
        match i - self.heads[file] {
            0 => Row::Head(file),
            1 => Row::Air(AIR_ABOVE),
            line if line - 2 == self.changes[file].count() => Row::Air(AIR_BELOW),
            line => Row::Line(file, line - 2),
        }
    }
}

impl<F: ChangedFiles> RowSource for FilesDiff<F> {
    fn count(&self) -> usize {
        self.count
    }
    fn same(&self, was: &Self) -> bool {
        self.beside == was.beside && self.files.same(&was.files)
    }
    fn prepare(&mut self) {
        for file in 0..self.files.count() {
            let beside = self.beside && !self.files.one_sided(file);
            let changes = Changes::of(self.files.lines(file), beside);
            self.heads.push(self.count);
            self.count += changes.count() + 3;
            self.changes.push(changes);
        }
        self.count += usize::from(self.files.left_out() > 0);
    }
    fn stops(&self) -> &[usize] {
        &self.heads
    }
    fn height(&self, i: usize, width: f32, text: &mut RowText) -> f32 {
        match self.at(i) {
            Row::Head(0) => text.u(HEAD_H),
            Row::Head(_) => text.u(HEAD_H + TOP_LINE),
            Row::Air(high) => text.u(high),
            Row::Line(file, line) => self.changes[file].height(line, width, text),
            Row::LeftOut => gap_height(text),
        }
    }
    fn fixed(&self, i: usize) -> bool {
        match self.at(i) {
            Row::Line(file, line) => self.changes[file].fixed(line),
            _ => true,
        }
    }
    fn row(&self, i: usize) -> AnyElement {
        match self.at(i) {
            Row::Head(file) => {
                let head = self.files.head(file);
                let named = format!(
                    "file-head: {} +{} \u{2212}{}",
                    head.path, head.added, head.removed
                );
                (file_head(file, head).debug_selector(|| named)).into_any_element()
            }
            Row::Air(high) => div().flex_none().h(u(high)).into_any_element(),
            Row::Line(file, line) => self.changes[file].row(line),
            Row::LeftOut => {
                let more = self.files.left_out();
                let s = if more == 1 { " is" } else { "s are" };
                let says = format!("\u{2026} {more} more file{s} not shown here");
                diff_gap(says.into()).into_any_element()
            }
        }
    }
}

fn file_head(file: usize, head: FileHead) -> Div {
    let count = |ink: u32, words: String| mono(TYPE_MONO_SMALL, ink).child(words);
    let path = div()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis_start()
        .child(head.path);
    let badge = head.new_file.then(|| {
        mono(TYPE_MONO_SMALL, SUCCESS)
            .flex_none()
            .px(u(DIFF_BADGE_PAD))
            .py(u(1.))
            .rounded(u(9.))
            .bg(color_a(DIFF_BADGE_BG))
            .child("new file")
    });
    let counts = div()
        .flex_none()
        .flex()
        .gap(u(TYPE_MONO_SMALL * MONO_ADVANCE))
        .child(count(SUCCESS, format!("+{}", head.added)))
        .child(count(DANGER, format!("\u{2212}{}", head.removed)));
    let first = file == 0;
    mono(TYPE_MONO_SMALL, CODE_TEXT)
        .flex_none()
        .w_full()
        .h(u(if first { HEAD_H } else { HEAD_H + TOP_LINE }))
        .pl(u(DIFF_HEAD_PAD_L))
        .pr(u(DIFF_HEAD_PAD_R))
        .flex()
        .items_center()
        .gap(u(DIFF_HEAD_GAP))
        .bg(color(VIEW_CODE))
        .border_color(color(WINDOW_HAIRLINE))
        .border_b(u(TOP_LINE))
        .when(!first, |d| d.border_t(u(TOP_LINE)))
        .child(path)
        .children(badge)
        .child(counts)
}

#[derive(IntoElement)]
pub struct FilesView<F: ChangedFiles> {
    pub id: ElementId,
    pub scroll: ScrollHandle,
    pub files: F,
    pub beside: bool,
    pub stops: Stops,
    pub moved: Moved,
    pub lit: f32,
    pub here: f32,
}

type Step = (&'static str, &'static str, fn(&Stops));

fn step((id, glyph, go): Step, stops: &Stops, moved: &Moved) -> Stateful<Div> {
    let (stops, moved) = (stops.clone(), moved.clone());
    step_button(id, glyph, move |cx| {
        go(&stops);
        moved(cx);
    })
}

impl<F: ChangedFiles> RenderOnce for FilesView<F> {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let FilesView { files, stops, .. } = self;
        stops.glides(window);
        let (count, file) = (files.count(), stops.now().min(files.count() - 1));
        let nav = (!stops.all_in_sight()).then(|| {
            let named = format!("diff-place-{}", file + 1);
            let words = div()
                .mr(u(NAV_WORDS_GAP - NAV_GAP))
                .debug_selector(|| named)
                .child(format!("file {} of {count}", file + 1));
            let steps: [Step; 2] = [
                ("diff-prev", "\u{2191}", Stops::back),
                ("diff-next", "\u{2193}", Stops::on),
            ];
            let steps = steps.map(|to| step(to, &stops, &self.moved));
            mono(TYPE_MONO_SMALL, TEXT_HINT)
                .flex_1()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_end()
                .gap(u(NAV_GAP))
                .child(words)
                .children(steps.into_iter().filter(|_| count > 1))
        });
        let head = files.head(file);
        let named = format!("file-at-top: {}", head.path);
        let head_h = u(HEAD_H).to_pixels(window.rem_size());
        let lit = self.lit;
        let on_top = file_head(file, head)
            .debug_selector(|| named)
            .absolute()
            .left_0()
            .top(stops.pushed_up(head_h))
            .children(nav)
            .when(lit > 0., |d| {
                d.bg(color(VIEW_CODE).blend(color(VIEW_TAB_PICKED).opacity(lit)))
            });
        let rows = long_rows(
            "rows",
            FilesDiff {
                files,
                beside: self.beside,
                changes: vec![],
                heads: vec![],
                count: 0,
            },
        );
        let list = div()
            .id(self.id)
            .debug_selector(|| "copy-diff".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(rows.stops(&stops))
            .child(div().flex_none().h(stops.room_below()));
        div()
            .relative()
            .top(u(SWAP_RISE * (1. - self.here)))
            .opacity(self.here)
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(list)
            .child(on_top)
    }
}
