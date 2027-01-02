use super::perm_steps::CommandWords;
use super::permission::{PERM_BORDER, perm_quote};
use super::*;
use crate::motion::{self, Tween};
use gpui::{
    App, Div, InteractiveElement, IntoElement, ParentElement, RenderOnce, ScrollEvent,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText,
    TextLayout, Window, canvas, div, point, prelude::FluentBuilder, px,
};
use std::{cell::RefCell, rc::Rc};

const LINE: f32 = PERM_COMMAND_LINE;
const LEAST_ROWS: usize = 3;
const NEVER_CUT: f32 = 2. * PERM_CODE_PAD_Y + LEAST_ROWS as f32 * LINE + PERM_MORE_H;
const NEAR: f32 = 0.1;
const ROUNDING_PX: f32 = 2.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Shape {
    #[default]
    NoBox,
    Whole,
    Cut {
        rows: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Measured {
    room: f32,
    rest_of_card: f32,
    command: f32,
}

impl Measured {
    fn card(self) -> f32 {
        self.rest_of_card + self.command
    }

    fn never_cut(self) -> bool {
        self.command <= NEVER_CUT
    }

    fn is_near(self, was: Self, by: f32) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= by;
        near(self.room, was.room)
            && near(self.rest_of_card, was.rest_of_card)
            && near(self.command, was.command)
    }

    fn in_a_box(self) -> Shape {
        if self.never_cut() || self.card() <= self.room {
            return Shape::Whole;
        }
        let rows = (self.room - self.rest_of_card - PERM_MORE_H - PERM_CODE_PAD_Y) / LINE;
        Shape::Cut {
            rows: (rows as usize).max(LEAST_ROWS),
        }
    }
}

#[derive(Default)]
struct Wrapped {
    width: f32,
    line_ends: Rc<[usize]>,
    risk_ends: Rc<[(usize, Risk)]>,
}

impl Wrapped {
    fn follow(&mut self, texts: &[AskedText], place: CommandPlace, command: f32, k: f32) -> bool {
        let width = |text: &AskedText| f32::from(text.layout.bounds().size.width) / k;
        let width = texts.first().map_or(0., width);
        if !self.line_ends.is_empty() && self.width == width {
            return false;
        }
        self.width = width;
        let top = |text: &AskedText| f32::from(text.layout.bounds().top()) / k;
        let first = texts.first().map_or(0., top);
        let all = (command - 2. * PERM_CODE_PAD_Y) / LINE;
        let starts = texts.iter().map(|text| (top(text) - first) / LINE);
        let next = starts.clone().skip(1).chain([all]);
        let (mut ends, mut risks) = (vec![], vec![]);
        for ((text, start), next) in texts.iter().zip(starts).zip(next) {
            let mut end = start.round() as usize;
            for line in text.layout.line_layouts() {
                let above = end;
                end += line.wrap_boundaries().len() + 1;
                match place {
                    CommandPlace::Quote => ends.extend(above + 1..=end),
                    CommandPlace::Beside | CommandPlace::Below => ends.push(end),
                }
            }
            if let Some(risk) = text.risk {
                let with_mark = end.max(next.round() as usize);
                ends.pop();
                ends.push(with_mark);
                risks.push((with_mark, risk));
            }
        }
        let was = std::mem::replace(&mut self.line_ends, ends.into());
        self.risk_ends = risks.into();
        self.line_ends != was
    }
}

#[derive(Default)]
struct Kept {
    shape: Shape,
    settled: bool,
    wrapped: Wrapped,
    shaped_by: Option<Measured>,
    card_without_box: f32,
    card_with_box: Option<f32>,
    rem: f32,
    glide: Option<Tween>,
}

impl Kept {
    fn measured(&mut self, now: Measured, rounding: f32) -> bool {
        let next = match self.shape {
            Shape::NoBox => {
                (self.card_without_box, self.card_with_box) = (now.card(), None);
                let stays = now.never_cut() || now.card() <= now.room + 0.5;
                if stays { Shape::NoBox } else { now.in_a_box() }
            }
            _ => {
                let first = *self.card_with_box.get_or_insert(now.card());
                let without_box = now.card() + self.card_without_box - first;
                let fits = without_box <= now.room;
                if fits { Shape::NoBox } else { now.in_a_box() }
            }
        };
        if (self.shaped_by).is_some_and(|was| now.is_near(was, rounding)) {
            return false;
        }
        self.shaped_by = Some(now);
        std::mem::replace(&mut self.shape, next) != next
    }
}

#[derive(Clone, Default)]
pub struct PermCommand {
    text: ScrollHandle,
    kept: Rc<RefCell<Kept>>,
}

#[derive(Clone)]
pub struct PermRoom {
    list: ScrollHandle,
    taken: f32,
    pub(super) command: PermCommand,
}

fn scale(window: &Window) -> f32 {
    f32::from(window.rem_size()) / 16.
}

impl PermCommand {
    pub(super) fn has_box(&self) -> bool {
        self.kept.borrow().shape != Shape::NoBox
    }

    pub(super) fn tracks(&self, text: Div) -> Stateful<Div> {
        text.id("perm-command").track_scroll(&self.text)
    }

    fn scrolled(&self, k: f32) -> f32 {
        -f32::from(self.text.offset().y) / k
    }

    fn scroll_to(&self, y: f32, k: f32) {
        self.text.set_offset(point(px(0.), px(-y * k)));
    }

    fn follow_zoom(&self, k: f32) {
        let was = std::mem::replace(&mut self.kept.borrow_mut().rem, k);
        if was > 0. && was != k {
            self.scroll_to(self.scrolled(was), k);
        }
    }

    fn step_glide(&self, k: f32, window: &mut Window) {
        let now = motion::now_ms();
        let mut kept = self.kept.borrow_mut();
        let Some(glide) = kept.glide else {
            return;
        };
        self.scroll_to(glide.value(now), k);
        if glide.running(now) {
            window.request_animation_frame();
        } else {
            kept.glide = None;
        }
    }

    fn page(&self, rows: usize, more: More, k: f32) {
        let at = self.scrolled(k);
        let to = match more {
            More::Below(_) => ((at / LINE).round() + rows as f32 - 1.) * LINE,
            More::Above(_) => 0.,
        };
        let end = f32::from(self.text.max_offset().y) / k;
        let mut glide = Tween::at_rest(at);
        glide.go(to.min(end), motion::now_ms(), motion::COMMAND_PAGE);
        self.kept.borrow_mut().glide = Some(glide);
    }

    fn wheel(&self, e: &ScrollEvent, window: &Window) -> bool {
        let was = self.text.offset().y;
        let by = e.delta.pixel_delta(window.line_height()).y;
        let to = (was + by).clamp(-self.text.max_offset().y, px(0.));
        self.text.set_offset(point(px(0.), to));
        self.kept.borrow_mut().glide = None;
        to != was
    }
}

pub(super) struct AskedText {
    pub layout: TextLayout,
    pub risk: Option<Risk>,
}

impl PermRoom {
    pub fn new(list: ScrollHandle, (above, below): (f32, f32), command: PermCommand) -> Self {
        PermRoom {
            list,
            taken: above + PERM_CARD_ABOVE + PERM_CARD_AIR + below,
            command,
        }
    }

    pub(super) fn is_measured(&self) -> bool {
        self.command.kept.borrow().settled
    }

    pub(super) fn probe(self, texts: Vec<AskedText>, place: CommandPlace) -> impl IntoElement {
        canvas(
            move |in_border, window, cx| {
                let k = scale(window);
                let of = |h: gpui::Pixels| f32::from(h) / k;
                let PermCommand { text, kept } = &self.command;
                let shown = of(text.bounds().size.height);
                let all = (text.bounds_for_item(0)).map_or(0., |b| of(b.size.height));
                let mut kept = kept.borrow_mut();
                let foot = match kept.shape {
                    Shape::Cut { .. } => PERM_MORE_H,
                    _ => 0.,
                };
                let now = Measured {
                    room: of(self.list.bounds().size.height) - self.taken,
                    rest_of_card: of(in_border.size.height) + 2. * PERM_BORDER - shown - foot,
                    command: shown.max(all),
                };
                let wrapped = kept.wrapped.follow(&texts, place, now.command, k);
                let reshaped = kept.measured(now, ROUNDING_PX / k);
                let recounted = wrapped && matches!(kept.shape, Shape::Cut { .. });
                let changed = reshaped || recounted;
                let was_settled = kept.settled;
                kept.settled |= !changed;
                if changed || !was_settled {
                    let view = window.current_view();
                    cx.defer(move |cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum More {
    Below(usize),
    Above(usize),
}

fn top_row(scrolled: f32, rows: usize, last: usize) -> f32 {
    (scrolled / LINE).min(last.saturating_sub(rows) as f32)
}

fn rows_to(top: f32, rows: usize) -> usize {
    (top + NEAR) as usize + rows
}

impl More {
    fn at(scrolled: f32, rows: usize, ends: &[usize]) -> Self {
        let (last, before) = ends.split_last().unwrap_or((&0, &[]));
        let top = top_row(scrolled, rows, *last);
        let shown = rows_to(top, rows);
        match ends.len() - ends.partition_point(|end| *end <= shown) {
            0 => {
                let top = (top - NEAR).ceil() as usize;
                More::Above(1 + before.partition_point(|end| *end < top))
            }
            n => More::Below(n),
        }
    }

    fn words(self) -> String {
        let s = |n| if n == 1 { "" } else { "s" };
        match self {
            More::Below(n) => format!("\u{2026} {n} more line{}", s(n)),
            More::Above(n) => format!("\u{2026} {n} line{} above", s(n)),
        }
    }
}

fn worst_below(scrolled: f32, rows: usize, wrapped: &Wrapped) -> Option<Risk> {
    let last = wrapped.line_ends.last().copied().unwrap_or(0);
    let shown = rows_to(top_row(scrolled, rows, last), rows);
    let below = wrapped.risk_ends.iter().filter(|(end, _)| *end > shown);
    below.map(|(_, risk)| *risk).max()
}

pub(super) struct OneText {
    pub words: CommandWords,
    pub ink: u32,
}

pub(super) enum CommandText {
    One(OneText),
    Steps(Vec<(AskedLine, CommandWords)>),
}

#[derive(IntoElement)]
pub(super) struct CommandBox {
    pub text: CommandText,
    pub command: PermCommand,
    pub place: CommandPlace,
    pub agent: AgentLook,
}

impl CommandBox {
    fn foot(&self, rows: usize, k: f32, window: &Window) -> Stateful<Div> {
        let wrapped = &self.command.kept.borrow().wrapped;
        let scrolled = self.command.scrolled(k);
        let more = More::at(scrolled, rows, &wrapped.line_ends);
        let risk = worst_below(scrolled, rows, wrapped);
        let words = more.words();
        let (command, view, hover) = (
            self.command.clone(),
            window.current_view(),
            self.agent.grey(PERM_MORE_HOVER),
        );
        mono(TYPE_PERM_MORE, PERM_MUTED)
            .id("perm-more")
            .debug_selector({
                let words = words.clone();
                move || words
            })
            .h(u(PERM_MORE_H))
            .pl(u(PERM_CODE_PAD_X))
            .pr(u(self.text.pad_right(true)))
            .flex()
            .items_center()
            .justify_between()
            .gap(u(PERM_RISK_GAP))
            .border_t_1()
            .border_color(color(self.agent.grey(CHAT_LINE)))
            .rounded_b(u(PERM_CODE_RADIUS))
            .cursor_pointer()
            .hover(move |s| s.bg(color(hover)).text_color(color(CREAM)))
            .on_click(move |_, _, cx| {
                command.page(rows, more, k);
                cx.notify(view);
            })
            .child(SharedString::from(words))
            .children(risk.map(|risk| perm_risk(risk, "perm-foot-risk")))
    }
}

impl CommandText {
    pub(super) fn measured(&self) -> Vec<AskedText> {
        let of = |text: &StyledText, risk| AskedText {
            layout: text.layout().clone(),
            risk,
        };
        match self {
            CommandText::One(one) => vec![of(&one.words.text, None)],
            CommandText::Steps(steps) => (steps.iter())
                .map(|(line, words)| of(&words.text, line.risk))
                .collect(),
        }
    }

    fn ink(&self) -> u32 {
        match self {
            CommandText::One(one) => one.ink,
            CommandText::Steps(_) => CODE_TEXT,
        }
    }

    fn pad_right(&self, is_cut: bool) -> f32 {
        match self {
            CommandText::Steps(_) if is_cut => PERM_THUMB_ROOM,
            _ => PERM_CODE_PAD_X,
        }
    }
}

impl RenderOnce for CommandBox {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let k = scale(window);
        self.command.follow_zoom(k);
        self.command.step_glide(k, window);
        let cut = match self.command.kept.borrow().shape {
            Shape::Cut { rows } => Some(rows),
            _ => None,
        };
        let foot = cut.map(|rows| self.foot(rows, k, window));
        let (command, view) = (self.command.clone(), window.current_view());
        let is_quote = self.place == CommandPlace::Quote;
        let words = match is_quote {
            true => perm_quote(),
            false => mono(TYPE_PERM_CODE, self.text.ink())
                .pl(u(PERM_CODE_PAD_X))
                .pr(u(self.text.pad_right(cut.is_some())))
                .py(u(PERM_CODE_PAD_Y))
                .line_height(relative(PERM_LINE))
                .whitespace_normal(),
        };
        let words = words.debug_selector(|| "perm-command".into());
        let text = match self.text {
            CommandText::One(one) => words.child(one.words.drawn()),
            CommandText::Steps(steps) => {
                let rows = steps.into_iter().enumerate();
                words.children(rows.map(|(n, (line, words))| line.row(n, words)))
            }
        };
        let roll = (self.command.tracks(div()).overflow_hidden())
            .when_some(cut, |d, rows| d.h(u(PERM_CODE_PAD_Y + rows as f32 * LINE)))
            .child(text);
        let handle = self.command.text.clone();
        let under_title = match is_quote {
            true => PERM_QUOTE_UNDER_TITLE,
            false => PERM_BOX_UNDER_TITLE,
        };
        div()
            .debug_selector(|| "perm-box".into())
            .w_full()
            .mt(u(under_title - PERM_GAP))
            .rounded(u(PERM_CODE_RADIUS))
            .when(!is_quote, |d| d.bg(color_a(PERM_CODE_BG)))
            .on_scroll(move |e, window, cx| {
                if command.wheel(e, window) {
                    cx.notify(view);
                    cx.stop_propagation();
                }
            })
            .child(thin_scroll("perm-thumb", handle, div(), roll).inset(PERM_THUMB_INSET))
            .children(foot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(room: f32, rest_of_card: f32, lines: usize) -> Measured {
        Measured {
            room,
            rest_of_card,
            command: 2. * PERM_CODE_PAD_Y + lines as f32 * LINE,
        }
    }

    fn settles(kept: &mut Kept, now: Measured) -> Shape {
        let changes = (0..5).take_while(|_| kept.measured(now, 2.)).count();
        assert!(changes < 5, "{now:?} never settles");
        kept.shape
    }

    #[test]
    fn a_command_is_cut_to_whole_lines_and_never_under_three() {
        let mut kept = Kept::default();
        let room = 100. + PERM_MORE_H + PERM_CODE_PAD_Y + 10.5 * LINE;
        let cut = |rows| Shape::Cut { rows };
        assert_eq!(settles(&mut kept, ask(room, 100., 40)), cut(10));
        assert_eq!(settles(&mut kept, ask(200., 180., 40)), cut(3));
        assert_eq!(settles(&mut kept, ask(room, 100., 40)), cut(10));
        let all = ask(5000., 100., 40);
        assert_eq!(settles(&mut kept, all), Shape::NoBox);
    }

    #[test]
    fn a_command_of_four_lines_is_never_cut() {
        assert_eq!(
            settles(&mut Kept::default(), ask(10., 200., 4)),
            Shape::NoBox
        );
        let mut kept = Kept::default();
        let five = settles(&mut kept, ask(10., 200., 5));
        assert_eq!(five, Shape::Cut { rows: 3 });
        assert_eq!(settles(&mut kept, ask(10., 200., 4)), Shape::Whole);
    }

    #[test]
    fn a_command_that_fits_only_in_a_box_keeps_it_until_there_is_room() {
        let mut kept = Kept::default();
        let without_box = ask(400., 100., 17);
        assert!(kept.measured(without_box, 2.));
        assert_eq!(settles(&mut kept, ask(400., 80., 17)), Shape::Whole);
        let enough = without_box.card();
        for room in [401., 404., enough - 1.] {
            assert!(!kept.measured(ask(room, 80., 17), 2.), "{room}");
        }
        assert!(kept.measured(ask(enough + 2., 80., 17), 2.));
        assert_eq!(kept.shape, Shape::NoBox);
    }

    #[test]
    fn rounding_never_adds_and_takes_a_line_in_turn() {
        let mut kept = Kept::default();
        let room = 100. + PERM_MORE_H + PERM_CODE_PAD_Y + 10. * LINE;
        let ten = settles(&mut kept, ask(room + 0.9, 100., 40));
        assert_eq!(ten, Shape::Cut { rows: 10 });
        for by in [-0.9, 0.9, -0.9] {
            assert!(!kept.measured(ask(room + by, 100., 40), 2.), "{by}");
        }
    }

    #[test]
    fn the_foot_says_what_is_below_and_at_the_end_what_is_above() {
        let ends = |lines: usize| (1..=lines).collect::<Vec<_>>();
        let words = |scrolled| More::at(scrolled, 18, &ends(40)).words();
        assert_eq!(words(0.), "\u{2026} 22 more lines");
        assert_eq!(words(20.5 * LINE), "\u{2026} 2 more lines");
        assert_eq!(words(21. * LINE), "\u{2026} 1 more line");
        assert_eq!(words(22. * LINE), "\u{2026} 22 lines above");
        assert_eq!(words(22. * LINE + 2.), "\u{2026} 22 lines above");
        let one = More::at(LINE, 18, &ends(19)).words();
        assert_eq!(one, "\u{2026} 1 line above");
    }

    #[test]
    fn the_foot_counts_lines_of_the_command_and_not_their_rows() {
        let ends = [3, 4, 9, 10];
        let at = |row: f32| More::at(row * LINE, 4, &ends);
        assert_eq!(at(0.), More::Below(2));
        assert_eq!(at(4.), More::Below(2), "a line cut in its middle follows");
        assert_eq!(at(5.), More::Below(1));
        assert_eq!(at(6.), More::Above(3), "a line begun above is above");
        assert_eq!(More::at(3. * LINE, 7, &ends), More::Above(1));
        assert_eq!(More::at(4. * LINE, 6, &ends), More::Above(2));
        assert_eq!(More::at(2. * LINE, 4, &[6]), More::Above(1));
    }
}
