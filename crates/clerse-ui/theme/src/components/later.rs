use super::popover::{backdrop, close_fade, panel_box};
use super::*;
use crate::icons::{Icon, icon};
use crate::motion::{self, HINT_SWAP, MENU_IN};
use gpui::{
    Anchor, AnyElement, AnyView, App, AvailableSpace, Bounds, Div, ElementId, FocusHandle,
    HighlightStyle, InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels,
    RenderOnce, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, Styled,
    StyledText, Window, anchored, canvas, deferred, div, point, prelude::FluentBuilder, px, size,
};
use std::{cell::Cell, rc::Rc};

pub const LATER_ROW_H: f32 = 33.7;
const COLUMNS_PAD: f32 = 21.;
const LIST_MORE: f32 = 50.;
const LATER_W: f32 = 336.;
const LATER_DAY_W: f32 = 524.;
const KINDS_W: f32 = 160.;
const KINDS_ROW_SMALL: f32 = 27.;
const MONTH_W: f32 = 236.;
const NARROW_LIST_H: f32 = 190.;
const NARROW_EDIT_LIST_H: f32 = 130.;
const LATER_AT: (f32, f32) = (18., 55.);
const LIFT_IN: f32 = 5.;
const LIFT_OUT: f32 = 3.;
const TABS_H: f32 = 31.;
const TABS_OVERLAP: f32 = 21.;
const FADE_H: f32 = 26.;
const FADES_FROM: Pixels = px(4.);
const BAR_ROOM: f32 = 12.;
const ROW_CLOCK: f32 = 13.;
const NARROW_ROWS: f32 = 440.;
const DUE_IN_VIEW: f32 = 30.;
const DUE_MORE: f32 = 9.;
const MISSED_ROW_H: f32 = 30.;
const MISSED_NARROW_H: f32 = 50.;
const MISSED_MORE_H: f32 = 26.;
const MISSED_MAX_H: f32 = 192.;
const MISSED_NARROW_MAX_H: f32 = 288.;
const MISSED_PAD: f32 = 5.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaterTab {
    New,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimePart {
    Day,
    Hour,
    Minute,
    Every,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaterHit {
    Clock,
    Dismiss,
    Tab(LaterTab),
    Kind(usize),
    TurnMonth(i32),
    Date(i8),
    Part(TimePart, usize),
    Go,
    Cancel,
    SendNow(i64),
    Edit(i64),
    Remove(i64),
    Undo(i64),
    More,
}

pub type OnLater = Rc<dyn Fn(LaterHit, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaterMark {
    pub count: usize,
    pub off: bool,
    pub open: bool,
}

#[derive(Clone, Default)]
pub struct LaterScroll {
    handle: ScrollHandle,
    pill: ScrollPill,
    placed: Rc<Cell<bool>>,
    shows: Rc<Cell<Option<i64>>>,
}

impl PartialEq for LaterScroll {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl LaterScroll {
    pub fn centre_again(&self) {
        self.placed.set(false);
    }

    pub fn to_top(&self) {
        self.handle.set_offset(point(px(0.), px(0.)));
    }

    pub fn show_row(&self, id: i64) {
        self.shows.set(Some(id));
    }

    fn place(&self, h: f32, rows: usize, chosen: Option<usize>, k: f32) {
        if self.placed.replace(true) {
            return;
        }
        let all = 10. + rows as f32 * LATER_ROW_H;
        let middle = chosen.map_or(0., |i| 5. + (i as f32 + 0.5) * LATER_ROW_H - h / 2.);
        let at = middle.clamp(0., (all - h).max(0.));
        self.handle.set_offset(point(px(0.), px(-at * k)));
    }

    fn bring_in(&self, i: usize, room: Pixels) {
        let (Some(row), view) = (self.handle.bounds_for_item(i), self.handle.bounds()) else {
            return;
        };
        let mut at = self.handle.offset();
        let (top, bottom) = (row.top() + at.y - room, row.bottom() + at.y + room);
        if top < view.top() {
            at.y += view.top() - top;
        } else if bottom > view.bottom() {
            at.y -= bottom - view.bottom();
        }
        self.handle.set_offset(at);
    }
}

#[derive(Clone, PartialEq)]
pub struct LaterView {
    pub room: f32,
    pub tab: LaterTab,
    pub count: usize,
    pub kinds: usize,
    pub page: LaterPage,
}

#[derive(Clone, PartialEq)]
pub enum LaterPage {
    Pick(Box<TimeChoice>),
    List(Vec<LaterRow>, LaterScroll),
}

#[derive(Clone, PartialEq)]
pub struct TimeChoice {
    pub words: Option<(AnyView, FocusHandle)>,
    pub kinds: Vec<LaterKind>,
    pub month: Option<LaterMonth>,
    pub lists: Vec<TimeList>,
    pub tells: Option<(SharedString, SharedString)>,
    pub go: SharedString,
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaterKind {
    pub value: usize,
    pub label: SharedString,
    pub chosen: bool,
    pub apart: bool,
}

#[derive(Clone, PartialEq)]
pub struct TimeList {
    pub part: TimePart,
    pub rows: Vec<(usize, SharedString)>,
    pub chosen: Option<usize>,
    pub scroll: LaterScroll,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaterMonth {
    pub name: SharedString,
    pub letters: [&'static str; 7],
    pub empty: usize,
    pub days: Vec<LaterDay>,
    pub first: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaterDay {
    pub day: i8,
    pub over: bool,
    pub today: bool,
    pub chosen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaterStand {
    Set,
    Missed,
    Waits,
    Removed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaterRow {
    pub id: i64,
    pub day: SharedString,
    pub clock: Option<SharedString>,
    pub says: SharedString,
    pub stand: LaterStand,
}

impl LaterRow {
    fn word(&self) -> Option<&'static str> {
        match self.stand {
            LaterStand::Set => None,
            LaterStand::Missed => Some("missed"),
            LaterStand::Waits => Some("waiting"),
            LaterStand::Removed => Some("removed"),
        }
    }

    fn when(&self) -> Div {
        let parts = [Some(self.day.as_ref()), self.clock.as_deref(), self.word()];
        let all = parts.into_iter().flatten().collect::<Vec<_>>().join(" ");
        let clock = self.clock.as_ref().map(|clock| {
            let from = self.day.len() + 1;
            let strong = HighlightStyle {
                color: Some(color(TEXT)),
                font_weight: Some(WEIGHT_MEDIUM),
                ..Default::default()
            };
            (from..from + clock.len(), strong)
        });
        let word = self.word().map(|word| {
            let ink = match self.stand {
                LaterStand::Missed => WAITING,
                _ => TEXT_HINT,
            };
            let quiet = HighlightStyle {
                color: Some(color(ink)),
                ..Default::default()
            };
            (all.len() - word.len()..all.len(), quiet)
        });
        let id = self.id;
        let words = StyledText::new(all.clone()).with_highlights(clock.into_iter().chain(word));
        div()
            .debug_selector(move || format!("set-at-{id}"))
            .min_w_0()
            .child(
                div()
                    .debug_selector(move || format!("set-at-{id}: {all}"))
                    .truncate()
                    .child(words),
            )
    }

    fn text(&self) -> Div {
        let (id, says) = (self.id, self.says.clone());
        div()
            .debug_selector(move || format!("set-text-{id}: {says}"))
            .child(self.says.clone())
    }
}

fn hit(on: &OnLater, hit: LaterHit) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let on = on.clone();
    move |_, w, cx| on(hit, w, cx)
}

fn tells(name: &'static str, words: SharedString) -> Div {
    let named = words.clone();
    div()
        .debug_selector(move || format!("{name}: {named}"))
        .child(words)
}

pub(super) fn later_clock(
    mark: LaterMark,
    ring: u32,
    agent: AgentLook,
    on: &OnLater,
) -> AnyElement {
    const CLOCK: &str = "later-clock";
    let lit = color(agent.grey(CHAT_CONTROL));
    let ink = if mark.open { TEXT } else { TEXT_SECONDARY };
    let count = (mark.count > 0).then(|| {
        div()
            .absolute()
            .top(u(-6.))
            .right(u(-6.))
            .p(u(2.))
            .rounded(u(9.))
            .bg(color(ring))
            .debug_selector(move || format!("later-count: {}", mark.count))
            .child(
                mono(9.5, TEXT)
                    .font_weight(WEIGHT_SEMIBOLD)
                    .line_height(u(14.))
                    .h(u(14.))
                    .min_w(u(14.))
                    .px(u(3.))
                    .rounded(u(7.))
                    .bg(color(agent.grey(CTX_HATCH)))
                    .text_center()
                    .child(mark.count.to_string()),
            )
    });
    div()
        .id(CLOCK)
        .debug_selector(|| CLOCK.into())
        .group(CLOCK)
        .relative()
        .flex_none()
        .size(u(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(5.))
        .cursor_pointer()
        .when(mark.off, |d| d.opacity(0.5))
        .when(mark.open, |d| d.bg(lit))
        .when(!mark.off, |d| d.hover(move |s| s.bg(lit)))
        .tooltip(text_tip("Send later"))
        .on_click(hit(on, LaterHit::Clock))
        .child(icon(Icon::Clock, u(15.), color(ink)).when(!mark.off, |i| {
            i.group_hover(CLOCK, |s| s.text_color(color(TEXT)))
        }))
        .children(count)
        .into_any_element()
}

#[derive(IntoElement)]
pub(super) struct LaterMenu {
    pub view: Option<LaterView>,
    pub agent: AgentLook,
    pub on: Option<OnLater>,
}

impl RenderOnce for LaterMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.view.is_some();
        let fade = close_fade(&"later".into(), open, window, cx);
        let last = window.use_keyed_state("later-last", cx, |_, _| None::<LaterView>);
        let view = match (self.view, fade) {
            (Some(view), _) => {
                last.update(cx, |last, _| *last = Some(view.clone()));
                Some(view)
            }
            (None, Some(_)) => last.read(cx).clone(),
            (None, None) => last.update(cx, |last, _| last.take()).and(None),
        };
        let spot = div().absolute().right(u(LATER_AT.0)).bottom(u(LATER_AT.1));
        let Some(view) = view else {
            return spot;
        };
        let on: OnLater = match (self.on, open) {
            (Some(on), true) => on,
            _ => Rc::new(|_, _, _| {}),
        };
        let under = open.then(|| {
            let on = on.clone();
            backdrop(move |w, cx| on(LaterHit::Dismiss, w, cx), window)
        });
        let menu = menu(view, open, self.agent, &on, window, cx);
        let lifted = |d: Div, shown: f32, by: f32| {
            if shown == 1. {
                return d;
            }
            d.relative().top(u(by * (1. - shown))).opacity(shown)
        };
        let menu = match fade {
            Some(t) => lifted(menu, 1. - t, -LIFT_OUT).into_any_element(),
            None => motion::timeline(menu, "later-in", MENU_IN.total_ms(), move |d, ms| {
                lifted(d, MENU_IN.at(ms), LIFT_IN)
            }),
        };
        let menu = anchored()
            .anchor(Anchor::BottomRight)
            .snap_to_window()
            .child(menu);
        spot.children(under).child(deferred(menu).with_priority(2))
    }
}

fn menu(
    v: LaterView,
    open: bool,
    agent: AgentLook,
    on: &OnLater,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let day = matches!(&v.page, LaterPage::Pick(pick) if pick.month.is_some());
    let wide = if day { LATER_DAY_W } else { LATER_W };
    let to = wide.min(v.room - 2. * LATER_AT.0);
    let w = motion::glide("later-width", to, HINT_SWAP, window, cx);
    let h = v.kinds as f32 * LATER_ROW_H + COLUMNS_PAD;
    let tabs = tabs(v.tab, v.count, agent, on, window, cx);
    let k = f32::from(window.rem_size()) / 16.;
    let panel = panel_box("later-panel".into(), open, agent)
        .debug_selector(|| "later-menu".into())
        .relative()
        .flex_col()
        .w(u(w))
        .rounded_tl(px(0.));
    let panel = match v.page {
        LaterPage::Pick(pick) => {
            let field = pick.words.as_ref();
            let typing = field.is_some_and(|(_, focus)| focus.is_focused(window));
            panel.child(choice(*pick, typing, h, to < LATER_DAY_W, agent, on, k))
        }
        LaterPage::List(rows, scroll) => {
            let narrow = v.room < NARROW_ROWS;
            let bar = pill_bar(
                "later-bar",
                ScrollAxis::Vertical,
                &scroll.handle,
                &scroll.pill,
            );
            panel
                .child(due(rows, &scroll, h + LIST_MORE, narrow, agent, on, k))
                .child(bar.beside(BAR_ROOM))
        }
    };
    div().relative().pt(u(TABS_H - 2.)).child(panel).child(tabs)
}

fn tab_path(
    w: f32,
    open: bool,
    k: f32,
    at: gpui::Point<Pixels>,
    mut b: PathBuilder,
) -> PathBuilder {
    let p = |x: f32, y: f32| point(at.x + px(x * k), at.y + px(y * k));
    b.move_to(p(0.5, if open { 31. } else { 29. }));
    b.line_to(p(0.5, 9.5));
    b.curve_to(p(9.5, 0.5), p(0.5, 0.5));
    b.line_to(p(w - 39., 0.5));
    b.cubic_bezier_to(p(w - 23., 11.5), p(w - 30., 0.5), p(w - 27., 4.5));
    b.line_to(p(w - 17., 22.));
    b.curve_to(p(w - 3., 29.5), p(w - 12., 29.5));
    b
}

fn tab_shape(w: f32, open: bool, agent: AgentLook) -> impl IntoElement {
    let paint = move |b: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let k = f32::from(window.rem_size()) / 16.;
        let fill = color(agent.grey(RAISED_CARD));
        let inside = tab_path(w, open, k, b.origin, PathBuilder::fill());
        let mut paths = vec![(inside, fill)];
        let edge = PathBuilder::stroke(px(k.max(1.)));
        let edge = tab_path(w, open, k, b.origin, edge);
        paths.push((edge, color(agent.grey(MENU_LINE))));
        if open {
            let p = |x: f32, y: f32| point(b.left() + px(x * k), b.top() + px(y * k));
            let mut into = PathBuilder::fill();
            into.move_to(p(1., 22.));
            for (x, y) in [(w - 17., 22.), (w - 12., 28.), (w - 12., 31.), (1., 31.)] {
                into.line_to(p(x, y));
            }
            into.close();
            paths.push((into, fill));
        }
        for (path, ink) in paths {
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        }
    };
    canvas(|_, _, _| {}, paint)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

fn tabs(
    at: LaterTab,
    count: usize,
    agent: AgentLook,
    on: &OnLater,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let number = (count > 0).then(|| count.to_string());
    let all = [
        (LaterTab::New, "Send later", "later-tab-new", 14., None),
        (LaterTab::List, "Scheduled", "later-tab-list", 26., number),
    ];
    let rem = window.rem_size();
    let mut left = 0.;
    let mut drawn = vec![];
    for (tab, name, sel, pad, number) in all {
        let open = tab == at;
        let (ink, weight) = match open {
            true => (TEXT, WEIGHT_MEDIUM),
            false => (TEXT_PLACEHOLDER, WEIGHT_REGULAR),
        };
        let label = || {
            let number = number.clone().map(|n| {
                mono(11., ink)
                    .font_weight(WEIGHT_MEDIUM)
                    .opacity(0.75)
                    .child(n)
            });
            text_w(TYPE_LABEL, ink, weight)
                .h(u(TABS_H))
                .flex()
                .items_center()
                .gap(u(7.))
                .pl(u(pad))
                .pr(u(38.))
                .child(name)
                .children(number)
        };
        let roomy = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let wide = label().into_any_element().layout_as_root(roomy, window, cx);
        let w = wide.width / rem * 16.;
        let el = div()
            .absolute()
            .top_0()
            .left(u(left))
            .w(u(w))
            .h(u(TABS_H))
            .child(tab_shape(w, open, agent))
            .child(
                label()
                    .id(sel)
                    .debug_selector(move || sel.into())
                    .relative()
                    .occlude()
                    .cursor_pointer()
                    .when(!open, |d| d.hover(|s| s.text_color(color(TEXT))))
                    .on_click(hit(on, LaterHit::Tab(tab))),
            );
        left += w - TABS_OVERLAP;
        drawn.push((open, el));
    }
    drawn.sort_by_key(|(open, _)| *open);
    let under = left + TABS_OVERLAP;
    div()
        .absolute()
        .top_0()
        .left_0()
        .w(u(under))
        .h(u(TABS_H))
        .children(drawn.into_iter().map(|(_, el)| el))
}

fn line_of(agent: AgentLook) -> gpui::Hsla {
    color(agent.grey(CHAT_CONTROL))
}

fn choice(
    pick: TimeChoice,
    typing: bool,
    h: f32,
    narrow: bool,
    agent: AgentLook,
    on: &OnLater,
    k: f32,
) -> Div {
    let edits = pick.words.is_some();
    let stacked = narrow && pick.month.is_some();
    let row_h = if stacked && edits {
        KINDS_ROW_SMALL
    } else {
        LATER_ROW_H
    };
    let list_h = match (stacked, edits) {
        (false, _) => h,
        (true, false) => NARROW_LIST_H,
        (true, true) => NARROW_EDIT_LIST_H,
    };
    let month = pick.month.map(|m| month(m, stacked, edits, agent, on));
    let (above, beside) = match stacked {
        true => (month, None),
        false => (None, month),
    };
    let tells = pick.tells.map(|(words, strong)| {
        let all = format!("{words} {strong}");
        let bold = HighlightStyle {
            color: Some(color(TEXT)),
            font_weight: Some(WEIGHT_MEDIUM),
            ..Default::default()
        };
        let named = all.clone();
        let words = StyledText::new(all.clone())
            .with_highlights([(all.len() - strong.len()..all.len(), bold)]);
        text(TYPE_LABEL, TEXT_SECONDARY)
            .debug_selector(move || format!("later-tells: {named}"))
            .flex_1()
            .min_w_0()
            .px(u(14.))
            .py(u(13.))
            .border_l_1()
            .border_color(line_of(agent))
            .whitespace_normal()
            .line_height(gpui::relative(1.45))
            .child(words)
    });
    let lists = pick
        .lists
        .into_iter()
        .map(|l| time_list(l, list_h, agent, on, k));
    let columns = div()
        .flex()
        .when(!stacked, |d| d.h(u(h)))
        .child(kinds(pick.kinds, row_h, agent, on))
        .children(beside)
        .children(tells)
        .children(lists);
    let words = pick.words.map(|(view, _)| {
        let line = match typing {
            true => LATER_FIELD_FOCUS,
            false => LATER_FIELD_LINE,
        };
        div()
            .debug_selector(|| "later-words".into())
            .flex_none()
            .mx(u(8.))
            .mt(u(8.))
            .mb(u(4.))
            .px(u(9.))
            .py(u(7.))
            .border_1()
            .border_color(color(agent.grey(line)))
            .rounded(u(7.))
            .bg(color(agent.grey(LATER_FIELD)))
            .child(view)
    });
    div()
        .flex()
        .flex_col()
        .children(words)
        .children(above)
        .child(columns)
        .child(foot(pick.go, pick.ready, edits, agent, on))
}

fn kinds(all: Vec<LaterKind>, row_h: f32, agent: AgentLook, on: &OnLater) -> Div {
    let rows = all.into_iter().flat_map(|kind| {
        let value = kind.value;
        let rule = kind.apart.then(|| {
            div()
                .flex_none()
                .h(u(1.))
                .m(u(5.))
                .bg(line_of(agent))
                .into_any_element()
        });
        let name = kind.label.clone();
        let row = option_row(kind.chosen, TEXT, row_h, agent)
            .id(("later-kind", value))
            .debug_selector(move || format!("later-kind: {name}"))
            .px(u(10.))
            .on_click(hit(on, LaterHit::Kind(value)))
            .child(kind.label);
        [rule, Some(row.into_any_element())]
    });
    div()
        .flex_none()
        .w(u(KINDS_W))
        .p(u(5.))
        .flex()
        .flex_col()
        .children(rows.flatten())
}

fn option_row(chosen: bool, ink: u32, h: f32, agent: AgentLook) -> Div {
    let (on, lit) = (
        color(agent.grey(CHAT_LIFTED)),
        color(agent.grey(CHAT_CONTROL)),
    );
    text(TYPE_LABEL, if chosen { TEXT } else { ink })
        .flex_none()
        .flex()
        .items_center()
        .h(u(h))
        .rounded(u(6.))
        .cursor_pointer()
        .map(|d| match chosen {
            true => d.bg(on).font_weight(WEIGHT_MEDIUM),
            false => d.hover(move |s| s.bg(lit)),
        })
}

fn time_list(l: TimeList, h: f32, agent: AgentLook, on: &OnLater, k: f32) -> Div {
    let chosen = (l.rows.iter()).position(|(value, _)| Some(*value) == l.chosen);
    l.scroll.place(h, l.rows.len(), chosen, k);
    let (name, grow) = match l.part {
        TimePart::Day => ("later-day", 1.),
        TimePart::Hour => ("later-hour", 1.25),
        TimePart::Minute => ("later-minute", 1.),
        TimePart::Every => ("later-every", 1.),
    };
    let part = l.part;
    let rows = l.rows.into_iter().map(|(value, label)| {
        let named = label.clone();
        option_row(Some(value) == l.chosen, TEXT_SECONDARY, LATER_ROW_H, agent)
            .id(value)
            .debug_selector(move || format!("{name}: {named}"))
            .justify_center()
            .px(u(4.))
            .on_click(hit(on, LaterHit::Part(part, value)))
            .child(label)
    });
    let list = div()
        .id(name)
        .size_full()
        .flex()
        .flex_col()
        .p(u(5.))
        .overflow_y_scroll()
        .track_scroll(&l.scroll.handle)
        .children(rows);
    let mut column = div()
        .relative()
        .h(u(h))
        .min_w_0()
        .flex_basis(px(0.))
        .border_l_1()
        .border_color(line_of(agent))
        .child(list)
        .children(fades(&l.scroll.handle, agent));
    column.style().flex_grow = Some(grow);
    column
}

fn fades(scroll: &ScrollHandle, agent: AgentLook) -> [Div; 2] {
    [true, false].map(|top| {
        let scroll = scroll.clone();
        let paint = move |bounds, (), window: &mut Window, _: &mut App| {
            let hidden = match top {
                true => -scroll.offset().y,
                false => scroll.max_offset().y + scroll.offset().y,
            };
            if hidden > FADES_FROM {
                let into = color(agent.grey(RAISED_CARD));
                let fades = gpui::linear_gradient(
                    if top { 0. } else { 180. },
                    gpui::linear_color_stop(into.alpha(0.), 0.),
                    gpui::linear_color_stop(into, 1.),
                );
                window.paint_quad(gpui::fill(bounds, fades));
            }
        };
        let at = div().absolute().left_0().right_0().h(u(FADE_H));
        let at = if top { at.top_0() } else { at.bottom_0() };
        at.child(canvas(|_, _, _| {}, paint).size_full())
    })
}

fn month(m: LaterMonth, stacked: bool, edits: bool, agent: AgentLook, on: &OnLater) -> Div {
    let lit = color(agent.grey(CHAT_CONTROL));
    let arrow = |name: &'static str, mark, by: i32, ends: bool| {
        div()
            .id(name)
            .debug_selector(move || name.into())
            .flex_none()
            .size(u(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .map(|d| match ends {
                true => d.opacity(0.3),
                false => d
                    .cursor_pointer()
                    .hover(move |s| s.bg(lit))
                    .on_click(hit(on, LaterHit::TurnMonth(by))),
            })
            .child(icon(mark, u(14.), color(TEXT_SECONDARY)))
    };
    let head = text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM)
        .flex()
        .items_center()
        .h(u(LATER_ROW_H))
        .child(tells("later-month", m.name).flex_1().pl(u(8.)))
        .child(arrow("later-back", Icon::ChevronLeft, -1, m.first))
        .child(arrow("later-next", Icon::ChevronRight, 1, false));
    let cell = || div().flex_1().flex().justify_center();
    let letters = m.letters.map(|letters| {
        cell().child(
            mono(10.5, TEXT_PLACEHOLDER)
                .font_weight(WEIGHT_MEDIUM)
                .line_height(u(22.))
                .child(letters),
        )
    });
    let day_h = if stacked && edits { 25. } else { 28. };
    let days = m.days.into_iter().map(|d| {
        let n = d.day;
        let ink = match (d.chosen, d.over) {
            (true, _) => MODE_REQUEST_TEXT,
            (_, true) => LATER_OVER,
            _ => TEXT,
        };
        let day = text(12.5, ink)
            .id(("later-date", n.unsigned_abs() as usize))
            .debug_selector(move || format!("later-date: {n}"))
            .w(u(30.))
            .h(u(day_h))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .border_1()
            .border_color(gpui::transparent_black())
            .when(d.today, |d| d.border_color(color(agent.grey(CTX_HATCH))))
            .when(d.chosen, |d| d.bg(color(TEXT)).font_weight(WEIGHT_MEDIUM))
            .when(!d.over, |e| {
                e.cursor_pointer()
                    .when(!d.chosen, |e| e.hover(move |s| s.bg(lit)))
                    .on_click(hit(on, LaterHit::Date(n)))
            })
            .child(n.to_string());
        cell().child(day)
    });
    let mut cells: Vec<Div> = (0..m.empty).map(|_| cell()).chain(days).collect();
    cells.resize_with(cells.len().next_multiple_of(7), cell);
    let mut weeks = vec![];
    while !cells.is_empty() {
        let rest = cells.split_off(7);
        weeks.push(div().flex().children(std::mem::replace(&mut cells, rest)));
    }
    div()
        .flex_none()
        .flex()
        .flex_col()
        .pt(u(5.))
        .px(u(10.))
        .pb(u(8.))
        .border_color(line_of(agent))
        .map(|d| match stacked {
            true => d.w_full().border_b_1(),
            false => d.w(u(MONTH_W)).border_l_1(),
        })
        .child(head)
        .child(div().flex().children(letters))
        .child(div().flex().flex_col().gap(u(2.)).mt(u(2.)).children(weeks))
}

fn foot(go: SharedString, ready: bool, edits: bool, agent: AgentLook, on: &OnLater) -> Div {
    let (fill, lit) = (color(agent.grey(CHAT_LIFTED)), color(agent.grey(CTX_HATCH)));
    let button = |name: &'static str| {
        text_w(TYPE_LABEL, TEXT, WEIGHT_MEDIUM)
            .id(name)
            .debug_selector(move || name.into())
            .flex()
            .items_center()
            .justify_center()
            .h(u(32.))
            .rounded(u(7.))
    };
    let cancel = edits.then(|| {
        let lit = color(agent.grey(CHAT_CONTROL));
        button("later-cancel")
            .flex_none()
            .px(u(14.))
            .text_color(color(TEXT_SECONDARY))
            .cursor_pointer()
            .hover(move |s| s.bg(lit).text_color(color(TEXT)))
            .on_click(hit(on, LaterHit::Cancel))
            .child("Cancel")
    });
    let go = button("later-go")
        .flex_1()
        .min_w_0()
        .px(u(10.))
        .bg(fill)
        .map(|d| match ready {
            true => d
                .cursor_pointer()
                .hover(move |s| s.bg(lit))
                .on_click(hit(on, LaterHit::Go)),
            false => d.opacity(0.5),
        })
        .child(tells("later-go", go).min_w_0().truncate());
    div()
        .flex()
        .gap(u(6.))
        .p(u(8.))
        .border_t_1()
        .border_color(line_of(agent))
        .children(cancel)
        .child(go)
}

fn due(
    rows: Vec<LaterRow>,
    scroll: &LaterScroll,
    h: f32,
    narrow: bool,
    agent: AgentLook,
    on: &OnLater,
    k: f32,
) -> Div {
    let last = rows.len().saturating_sub(1);
    let none = rows.is_empty().then(|| {
        text(TYPE_LABEL, TEXT_PLACEHOLDER)
            .px(u(14.))
            .py(u(11.))
            .child(tells("later-none", "Nothing scheduled".into()))
    });
    let shows = (scroll.shows.get()).and_then(|id| rows.iter().position(|r| r.id == id));
    let rows = (rows.into_iter().enumerate()).map(|(i, r)| {
        due_row(r, narrow, agent, on)
            .when(i > 0, Styled::border_t_1)
            .when(i == 0, |d| d.rounded_tr(u(DUE_MORE)))
            .when(i == last, |d| d.rounded_b(u(DUE_MORE)))
    });
    let handle = scroll.clone();
    let bring_in = move |_, window: &mut Window, _: &mut App| {
        if let Some(i) = shows {
            handle.shows.set(None);
            handle.bring_in(i, px(DUE_IN_VIEW * k));
            window.request_animation_frame();
        }
    };
    div()
        .relative()
        .h(u(h))
        .debug_selector(|| "later-list".into())
        .child(
            div()
                .id("later-due")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll.handle)
                .children(none)
                .children(rows),
        )
        .children(fades(&scroll.handle, agent))
        .child(canvas(bring_in, |_, _, _, _| {}).absolute().size_0())
}

fn small_button(
    name: String,
    id: ElementId,
    mark: Icon,
    size: f32,
    agent: AgentLook,
) -> Stateful<Div> {
    let lit = color(agent.grey(CHAT_LIFTED));
    let group = SharedString::from(name.clone());
    div()
        .id(id)
        .debug_selector(move || name)
        .group(group.clone())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(6.))
        .cursor_pointer()
        .hover(move |s| s.bg(lit))
        .child(
            icon(mark, u(size), color(TEXT_PLACEHOLDER))
                .group_hover(group, |s| s.text_color(color(TEXT))),
        )
}

fn now_button(r: &LaterRow, agent: AgentLook, on: &OnLater) -> Stateful<Div> {
    let id = r.id;
    let (name, says, to) = match r.stand {
        LaterStand::Removed => ("set-undo", "Undo", LaterHit::Undo(id)),
        _ => ("set-now", "Send now", LaterHit::SendNow(id)),
    };
    let filled = matches!(r.stand, LaterStand::Removed | LaterStand::Missed);
    let (fill, lit) = (color(agent.grey(CHAT_LIFTED)), color(agent.grey(CTX_HATCH)));
    text(TYPE_META, if filled { TEXT } else { TEXT_SECONDARY })
        .id((name, id as u64))
        .flex_none()
        .py(u(2.))
        .rounded(u(6.))
        .line_height(u(18.))
        .when(r.stand != LaterStand::Waits, |d| {
            d.debug_selector(move || format!("{name}-{id}"))
                .cursor_pointer()
                .on_click(hit(on, to))
        })
        .when(r.stand == LaterStand::Waits, Styled::invisible)
        .map(|d| match filled {
            true => d.bg(fill).hover(move |s| s.bg(lit)),
            false => d.hover(move |s| s.bg(fill).text_color(color(TEXT))),
        })
        .child(says)
}

fn due_row(r: LaterRow, narrow: bool, agent: AgentLook, on: &OnLater) -> Stateful<Div> {
    let id = r.id;
    let (gap, pad) = if narrow { (2., 10.) } else { (4., 8.) };
    let lit = color(agent.grey(PLAN_BUTTON));
    let gone = r.stand == LaterStand::Removed;
    let dim = |d: Div| d.when(gone, |d| d.opacity(0.5));
    let button = |name, mark, size, tip: &'static str, to| {
        small_button(
            format!("{name}-{id}"),
            (name, id as u64).into(),
            mark,
            size,
            agent,
        )
        .size(u(22.))
        .tooltip(text_tip(tip))
        .on_click(hit(on, to))
    };
    let edits = r.stand == LaterStand::Set;
    let edit = match edits {
        true => {
            button("set-edit", Icon::MsgEdit, 12., "Edit", LaterHit::Edit(id)).into_any_element()
        }
        false => div().flex_none().size(u(22.)).into_any_element(),
    };
    let cross = match gone {
        false => button("set-x", Icon::X, 11., "Remove", LaterHit::Remove(id)).into_any_element(),
        true => div().flex_none().size(u(22.)).into_any_element(),
    };
    let head = div()
        .flex()
        .items_center()
        .h(u(24.))
        .gap(u(gap))
        .child(dim(div().flex_none().child(icon(
            Icon::Clock,
            u(ROW_CLOCK),
            color(TEXT_PLACEHOLDER),
        ))))
        .child(dim(mono(11.5, TEXT_SECONDARY)
            .flex_1()
            .min_w_0()
            .pl(u(pad))
            .child(r.when())))
        .child(now_button(&r, agent, on).px(u(6.)))
        .child(edit)
        .child(cross);
    let words = dim(text(TYPE_LABEL, TEXT_PROSE)
        .ml(u(ROW_CLOCK + gap))
        .pl(u(pad))
        .pr(u(8.))
        .whitespace_normal()
        .line_height(u(19.))
        .line_clamp(2)
        .text_ellipsis()
        .child(r.text()));
    let words = words.id("words").when(edits, |d| {
        d.cursor_pointer().on_click(hit(on, LaterHit::Edit(id)))
    });
    div()
        .id(("set", id as u64))
        .flex_none()
        .flex()
        .flex_col()
        .pl(u(13.))
        .pr(u(6.))
        .pt(u(9.))
        .pb(u(11.))
        .border_color(line_of(agent))
        .hover(move |s| s.bg(lit))
        .child(head)
        .child(words)
}

#[derive(Clone)]
pub struct MissedRow {
    pub row: LaterRow,
    pub shown: f32,
}

pub struct Missed<'a> {
    pub width: f32,
    pub agent: AgentLook,
    pub shown: f32,
    pub rows: Vec<MissedRow>,
    pub more: Option<WaitsMore>,
    pub scroll: &'a ScrollHandle,
}

fn grows(part: impl IntoElement, h: f32, shown: f32) -> Div {
    div()
        .flex_none()
        .overflow_hidden()
        .h(u(h * shown))
        .opacity(shown)
        .child(part)
}

pub(super) fn missed(m: Missed, (pad_x, pad_top, gap): (f32, f32, f32), on: &OnLater) -> Div {
    let narrow = m.width < NARROW_ROWS;
    let (row_h, max_h) = match narrow {
        true => (MISSED_NARROW_H, MISSED_NARROW_MAX_H),
        false => (MISSED_ROW_H, MISSED_MAX_H),
    };
    let rows_h: f32 = m.rows.iter().map(|r| row_h * r.shown).sum();
    let more_h = m.more.as_ref().map_or(0., |m| MISSED_MORE_H * m.shown);
    let full = (rows_h + more_h + 2. * MISSED_PAD).min(max_h) + 1.;
    let agent = m.agent;
    let rows: Vec<Div> = (m.rows.into_iter())
        .map(|r| {
            let shown = r.shown;
            grows(missed_row(r.row, narrow, agent, on), row_h, shown)
        })
        .collect();
    let more = (m.more).map(|m| grows(missed_more(&m, on), MISSED_MORE_H, m.shown));
    let list = div()
        .id("missed")
        .size_full()
        .flex()
        .flex_col()
        .py(u(MISSED_PAD))
        .overflow_y_scroll()
        .track_scroll(m.scroll)
        .children(rows)
        .children(more);
    div()
        .flex_none()
        .mx(u(-pad_x))
        .mt(u(-pad_top))
        .mb(u(pad_top - gap))
        .h(u(full * m.shown))
        .overflow_hidden()
        .opacity(m.shown)
        .border_b_1()
        .border_color(color(agent.grey(CHAT_LINE)))
        .child(list)
}

fn missed_row(r: LaterRow, narrow: bool, agent: AgentLook, on: &OnLater) -> Div {
    let id = r.id;
    let gone = r.stand == LaterStand::Removed;
    let ink = match r.stand {
        LaterStand::Missed => WAITING,
        _ => TEXT_PLACEHOLDER,
    };
    let dim = |d: Div| d.when(gone, |d| d.opacity(0.5));
    let mark = dim(div()
        .flex_none()
        .child(icon(Icon::Clock, u(ROW_CLOCK), color(ink))));
    let when = dim(mono(TYPE_META, TEXT_SECONDARY)
        .line_height(u(20.))
        .child(r.when()));
    let words = dim(text(TYPE_LABEL, TEXT_PROSE)
        .min_w_0()
        .line_height(u(20.))
        .child(r.text().truncate()));
    let now = now_button(&r, agent, on).px(u(if narrow { 9. } else { 8. }));
    let cross = match gone {
        true => div().flex_none().size(u(20.)).into_any_element(),
        false => small_button(
            format!("set-x-{id}"),
            ("set-x", id as u64).into(),
            Icon::X,
            11.,
            agent,
        )
        .size(u(20.))
        .tooltip(text_tip("Remove"))
        .on_click(hit(on, LaterHit::Remove(id)))
        .into_any_element(),
    };
    let row = div()
        .debug_selector(move || format!("missed-{id}"))
        .pl(u(18.))
        .pr(u(12.));
    if narrow {
        let first = div()
            .flex()
            .items_center()
            .h(u(24.))
            .gap(u(12.))
            .child(mark)
            .child(when.flex_1().min_w_0())
            .child(now)
            .child(cross);
        let second = words.ml(u(ROW_CLOCK + 12.)).mr(u(32.));
        return row
            .h(u(MISSED_NARROW_H))
            .pt(u(2.))
            .child(first)
            .child(second);
    }
    row.flex()
        .items_center()
        .h(u(MISSED_ROW_H))
        .gap(u(12.))
        .child(mark)
        .child(when.flex_none().w(u(188.)))
        .child(words.flex_1())
        .child(now)
        .child(cross)
}

fn missed_more(m: &WaitsMore, on: &OnLater) -> Stateful<Div> {
    const MORE: &str = "missed-more";
    let words: SharedString = match m.open {
        true => "Less".into(),
        false => format!("{} more", m.hidden).into(),
    };
    let turn = gpui::Transformation::rotate(gpui::percentage(0.5 * m.turned));
    text(TYPE_WAITS_SMALL, TEXT_PLACEHOLDER)
        .id(MORE)
        .debug_selector(|| MORE.into())
        .group(MORE)
        .flex()
        .items_center()
        .gap(u(9.))
        .h(u(MISSED_MORE_H))
        .px(u(18.))
        .cursor_pointer()
        .hover(|s| s.text_color(color(TEXT)))
        .on_click(hit(on, LaterHit::More))
        .child(
            icon(Icon::ChevronDown, u(13.), color(TEXT_PLACEHOLDER))
                .with_transformation(turn)
                .group_hover(MORE, |s| s.text_color(color(TEXT))),
        )
        .child(tells(MORE, words))
}

pub fn sent_at(key: u64, clock: impl Into<SharedString>) -> Div {
    let clock = clock.into();
    let named = clock.clone();
    mono(TYPE_META, TEXT_PLACEHOLDER)
        .debug_selector(move || format!("sent-at-{key}: {named}"))
        .self_end()
        .flex()
        .items_center()
        .gap(u(6.))
        .mt(u(7.))
        .pr(u(4.))
        .child(icon(Icon::Clock, u(11.), color(TEXT_PLACEHOLDER)))
        .child(clock)
}

pub fn hub_later(key: i64, when: impl Into<SharedString>, cursor: bool) -> AnyElement {
    let when = when.into();
    let named = when.clone();
    let ink = if cursor {
        MODE_INSERT_TEXT
    } else {
        TEXT_PLACEHOLDER
    };
    div()
        .id(("hub-later", key as u64))
        .debug_selector(move || format!("hub-later-{key}: {named}"))
        .flex_none()
        .ml(u(8.))
        .tooltip(text_tip(when))
        .child(icon(Icon::Clock, u(ROW_CLOCK), color(ink)))
        .into_any_element()
}
