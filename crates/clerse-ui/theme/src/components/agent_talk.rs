use super::waits::{ellipsis, in_auto_line};
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use std::rc::Rc;

pub const TALK_HEAD_H: f32 = 40.;
pub const TALK_HEAD_TALL_H: f32 = 62.;
pub const TALK_PAD: f32 = 18.;
pub const TALK_OUT: f32 = 16.;
pub const TALK_STICK: f32 = 12.;
pub const TALK_RADIUS: f32 = 12.;
pub const TALK_ICON: f32 = 24.;
const ICON_BEFORE: f32 = 5.;
const ICON_BETWEEN: f32 = 2.;
pub const TALK_ICONS_W: f32 = ICON_BEFORE + 2. * TALK_ICON + ICON_BETWEEN;
const GLYPH: f32 = 13.;
const MARK: f32 = 12.;
const DOT: f32 = 6.;
const DOT_RING: f32 = 2.;
const DOT_DIM: f32 = 0.35;
pub const TALK_LINE_H: f32 = 20.;
const LINE_H: f32 = TALK_LINE_H;
const VIEWS_TOP: f32 = 7.;
const VIEWS_H: f32 = 26.;
const VIEWS_FADE_H: f32 = 66.;
const VIEWS_FADE_FROM: f32 = 44.;
pub const TALK_VIEWS_ROOM: f32 = 24.;
pub const TALK_VIEWS_COVER: f32 = 52.;
const NEWS_MOST: usize = 9;
const NAMES_MIN_W: f32 = 157.;

pub type OnTalk = Rc<dyn Fn(&mut Window, &mut App)>;
pub type OnTalkHover = Rc<dyn Fn(bool, &mut Window, &mut App)>;

fn small_button(name: &'static str, key: i64, glyph: Icon, on: OnTalk) -> Stateful<Div> {
    div()
        .id((name, key as u64))
        .debug_selector(move || format!("{name}-{key}"))
        .group(name)
        .flex_none()
        .size(u(TALK_ICON))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .keeps_press()
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on(w, cx);
        })
        .child(
            icon(glyph, u(GLYPH), color(TEXT_SECONDARY))
                .group_hover(name, |s| s.text_color(color(TEXT))),
        )
}

pub fn talk_minus(key: i64, on: OnTalk) -> Stateful<Div> {
    small_button("talk-minus", key, Icon::Minus, on).tooltip(text_tip("Minimize all"))
}

pub fn talk_plus(key: i64, on: OnTalk) -> Stateful<Div> {
    small_button("talk-plus", key, Icon::Plus, on).tooltip(text_tip("Show all"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkDot {
    None,
    Wrote,
    Works,
}

pub fn talk_icon(
    key: i64,
    says: SharedString,
    dot: TalkDot,
    (agent, behind): (AgentLook, u32),
    on: OnTalk,
) -> Stateful<Div> {
    let lit = color(agent.grey(CHAT_CONTROL));
    small_button("talk-icon", key, Icon::TalkBubble, on)
        .relative()
        .rounded(u(7.))
        .hover(move |s| s.bg(lit))
        .tooltip(text_tip(says))
        .children((dot != TalkDot::None).then(|| talk_dot(key, dot, behind)))
}

fn talk_dot(key: i64, dot: TalkDot, behind: u32) -> Div {
    let point = div()
        .size(u(DOT))
        .rounded_full()
        .bg(color(TEXT))
        .debug_selector(move || format!("talk-dot-{key}"));
    let point = match dot {
        TalkDot::Works => div()
            .size(u(DOT))
            .debug_selector(move || format!("talk-pulse-{key}"))
            .child(
                motion::pulse_live(motion::BREATH, move |b, t, window, _| {
                    let ink = color(TEXT).opacity(1. - (1. - DOT_DIM) * motion::breath(t));
                    motion::paint_dot(window, b, b.size.width, ink);
                })
                .size_full(),
            )
            .into_any_element(),
        _ => point.into_any_element(),
    };
    div()
        .absolute()
        .top(u(1. - DOT_RING))
        .right(u(1. - DOT_RING))
        .p(u(DOT_RING))
        .rounded_full()
        .bg(color(behind))
        .child(point)
}

pub fn talk_icons(
    icon: AnyElement,
    plus: Stateful<Div>,
    shown: f32,
    at_the_right: bool,
    line_h: f32,
) -> Div {
    let plus = div().flex_none().opacity(shown).child(plus);
    div()
        .flex_none()
        .flex()
        .when(at_the_right, gpui::Styled::flex_row_reverse)
        .items_center()
        .gap(u(ICON_BETWEEN))
        .h(u(line_h))
        .child(icon)
        .child(plus)
}

pub struct TalkHead {
    pub key: i64,
    pub names: Vec<SharedString>,
    pub last: SharedString,
    pub count: usize,
    pub agent: AgentLook,
    pub fill: u32,
    pub tall: bool,
    pub joined: bool,
    pub held: bool,
    pub height: f32,
    pub opened: f32,
    pub words: f32,
    pub lit: f32,
    pub stuck: bool,
}

pub fn talk_count(count: usize) -> String {
    match count {
        1 => "1 message".into(),
        n => format!("{n} messages"),
    }
}

pub fn talk_head(h: TalkHead, on_bar: OnTalk, on_minus: Option<OnTalk>) -> Stateful<Div> {
    const HEAD: &str = "talk";
    let (key, line) = (h.key, color(h.agent.grey(CHAT_LINE)));
    let caret_ink = if h.held { TEXT_FAINT } else { TEXT_PLACEHOLDER };
    let turn = gpui::Transformation::rotate(gpui::radians(
        -std::f32::consts::FRAC_PI_2 * (1. - h.opened),
    ));
    let caret = icon(Icon::ChevronDown, u(MARK), color(caret_ink))
        .with_transformation(turn)
        .when(!h.held, |i| {
            i.group_hover(HEAD, |s| s.text_color(color(TEXT_SECONDARY)))
        });
    let (more, two) = (h.names.len().saturating_sub(2), h.names.len().min(2));
    let names = h.names.into_iter().take(2).enumerate().map(|(i, name)| {
        let name = match i + 1 < two {
            true => format!("{name},").into(),
            false => name,
        };
        ellipsis(name).when(i > 0, |d| d.ml(u(4.)))
    });
    let names = text_w(TYPE_WAITS, TEXT_SECONDARY, WEIGHT_MEDIUM)
        .debug_selector(move || format!("talk-names-{key}"))
        .flex()
        .whitespace_nowrap()
        .children(names)
        .children((more > 0).then(|| {
            text(TYPE_WAITS, TEXT_PLACEHOLDER)
                .flex_none()
                .ml(u(6.))
                .child(format!("+{more}"))
        }));
    let last = ellipsis(h.last)
        .whitespace_nowrap()
        .debug_selector(move || format!("talk-last-{key}"))
        .opacity(1. - h.words);
    let aside = if on_minus.is_some() { h.lit } else { 0. };
    let count = div()
        .debug_selector(move || format!("talk-count-{key}"))
        .flex_none()
        .pl(u(16.))
        .mr(u(TALK_ICON * aside))
        .text_size(u(TYPE_WAITS_SMALL))
        .whitespace_nowrap()
        .child(talk_count(h.count));
    let first = div()
        .w_full()
        .flex()
        .items_center()
        .child(div().flex_none().w(u(MARK)).mr(u(7.)).child(caret));
    let bar = match h.tall {
        false => div().w_full().child(
            first
                .child(
                    names
                        .flex_none()
                        .min_w(u(NAMES_MIN_W))
                        .max_w(relative(0.5))
                        .pr(u(14.)),
                )
                .child(last.flex_1())
                .child(count),
        ),
        true => {
            let shown = ((h.height - TALK_HEAD_H) / (TALK_HEAD_TALL_H - TALK_HEAD_H)).clamp(0., 1.);
            div()
                .w_full()
                .child(first.child(names.flex_1().min_w_0()).child(count))
                .child(last.h(u(22. * shown)).pt(u(2. * shown)).pl(u(MARK + 7.)))
        }
    };
    let part = if h.stuck { "talk-stuck" } else { HEAD };
    let round = u(TALK_RADIUS);
    div()
        .id((part, key as u64))
        .debug_selector(move || format!("{part}-{key}"))
        .group(HEAD)
        .relative()
        .flex_none()
        .w_full()
        .h(u(h.height))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(u(TALK_HEAD_H / 2.))
                .bg(color(h.fill)),
        )
        .child(
            text(TYPE_WAITS, TEXT_PLACEHOLDER)
                .size_full()
                .relative()
                .flex()
                .items_center()
                .pl(u(17.))
                .pr(u(16.))
                .line_height(u(LINE_H))
                .border_1()
                .border_color(line)
                .rounded_t(round)
                .when(!h.joined, |d| d.rounded_b(round))
                .bg(color(h.fill))
                .child(bar),
        )
        .when(!h.held, gpui::Styled::cursor_pointer)
        .when(!h.held, |d| d.on_click(move |_, w, cx| on_bar(w, cx)))
        .children(on_minus.map(|on| {
            div()
                .absolute()
                .top(u(8.))
                .right(u(9.))
                .opacity(h.lit)
                .child(talk_minus(key, on))
        }))
}

pub fn talk_sides(agent: AgentLook, closes: bool) -> Div {
    let d = div()
        .absolute()
        .border_l_1()
        .border_r_1()
        .border_color(color(agent.grey(CHAT_LINE)));
    match closes {
        true => d.border_b_1().rounded_b(u(TALK_RADIUS)),
        false => d,
    }
}

pub struct AgentBubble {
    pub key: i64,
    pub from: FromWho,
    pub by: Option<AgentLook>,
    pub in_auto: bool,
    pub size: f32,
    pub mark: Option<MessageMark>,
    pub agent: AgentLook,
    pub max_w: Option<f32>,
}

impl AgentBubble {
    pub fn draw(self, said: AnyElement, over: AnyElement, on: OnWaits) -> Div {
        let (key, k) = (self.key, self.size / TYPE_BUBBLE);
        let arrow = self.arrow(k, on);
        let fill = match self.by {
            Some(by) => by.colours().talk,
            None => self.agent.grey(PERM_CARD_BG),
        };
        let words = div()
            .flex()
            .items_start()
            .gap(u(9. * k))
            .child(arrow)
            .child(div().min_w_0().child(said));
        let bubble = bubble_box(words, self.size, self.mark, self.agent)
            .debug_selector(move || format!("talk-said-{key}"))
            .max_w_full()
            .pl(u(14. * k))
            .pr(u(19. * k))
            .bg(color(fill))
            .child(over);
        div()
            .min_w_0()
            .max_w(match self.max_w {
                Some(w) => u(w).into(),
                None => relative(BUBBLE_MAX),
            })
            .flex()
            .flex_col()
            .items_end()
            .child(bubble)
            .children(self.in_auto.then(|| in_auto_line(key as u64)))
    }

    fn arrow(&self, k: f32, on: OnWaits) -> Stateful<Div> {
        const FROM: &str = "talk-from";
        let key = self.key;
        let d = div()
            .id((FROM, key as u64))
            .debug_selector(move || format!("{FROM}-{key}"))
            .relative()
            .flex_none()
            .w(u(MARK * k))
            .h(u(self.size * BUBBLE_LINE))
            .flex()
            .items_center();
        let glyph = icon(Icon::ArrowUpLeft, u(MARK * k), color(TEXT_SECONDARY));
        let name = &self.from.name;
        let Some(chat) = self.from.opens else {
            return d
                .opacity(0.5)
                .tooltip(text_tip(format!("From {name}")))
                .child(glyph);
        };
        let tip = match self.by {
            Some(by) => format!("{name} \u{b7} {}", by.name()),
            None => name.to_string(),
        };
        let reach = div()
            .id("reach")
            .absolute()
            .top(u(-6.))
            .bottom(u(-6.))
            .right(u(-6.))
            .left(u(-10.))
            .cursor_pointer()
            .tooltip(text_tip(tip))
            .keeps_press()
            .on_click(move |_, w, cx| on(WaitsHit::Open(chat), w, cx));
        d.group(FROM)
            .child(glyph.group_hover(FROM, |s| s.text_color(color(TEXT))))
            .child(reach)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TalkView {
    #[default]
    Yours,
    Agents,
    Everything,
}

impl TalkView {
    pub const ALL: [(TalkView, &str); 3] = [
        (TalkView::Yours, "Yours"),
        (TalkView::Agents, "Agents"),
        (TalkView::Everything, "Everything"),
    ];
}

pub type OnTalkView = Rc<dyn Fn(TalkView, &mut Window, &mut App)>;

pub struct TalkViews {
    pub chat: u64,
    pub view: TalkView,
    pub news: usize,
    pub bump: f32,
    pub shown: f32,
    pub agent: AgentLook,
    pub fill: u32,
}

impl TalkViews {
    pub fn cover(&self) -> Stateful<Div> {
        div()
            .id(("talk-cover", self.chat as usize))
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(u(TALK_VIEWS_COVER))
    }

    pub fn fade(&self) -> Div {
        let (chat, fill) = (self.chat, color(self.fill));
        div()
            .debug_selector(move || format!("talk-fade-{chat}"))
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(u(VIEWS_FADE_H))
            .opacity(self.shown)
            .bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(fill, VIEWS_FADE_FROM / VIEWS_FADE_H),
                gpui::linear_color_stop(fill.alpha(0.), 1.),
            ))
    }

    pub fn switch(self, on: OnTalkView) -> Stateful<Div> {
        let chat = self.chat;
        let parts = TalkView::ALL.map(|(view, name)| self.part(view, name, on.clone()));
        div()
            .id(("talk-views", chat as usize))
            .debug_selector(move || format!("talk-views-{chat}"))
            .flex()
            .p(u(2.))
            .border_1()
            .border_color(color(self.agent.grey(CHAT_LINE)))
            .rounded(u(9.))
            .bg(color(self.fill))
            .opacity(self.shown)
            .children(parts)
    }

    pub fn place(switch: Stateful<Div>) -> Div {
        div()
            .absolute()
            .top(u(VIEWS_TOP))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(switch)
    }

    fn part(&self, view: TalkView, name: &'static str, on: OnTalkView) -> Stateful<Div> {
        let (chat, chosen) = (self.chat, self.view == view);
        let ink = if chosen { TEXT } else { TEXT_SECONDARY };
        let selector = name.to_lowercase();
        let news = (view == TalkView::Agents && self.news > 0).then(|| self.count());
        text(TYPE_WAITS_SMALL, ink)
            .id(name)
            .debug_selector(move || format!("talk-view-{selector}-{chat}"))
            .relative()
            .flex()
            .items_center()
            .h(u(VIEWS_H))
            .px(u(20.))
            .rounded(u(6.))
            .whitespace_nowrap()
            .cursor_pointer()
            .when(chosen, |d| {
                let mark = div().debug_selector(move || format!("talk-shows-{name}-{chat}"));
                d.bg(color(self.agent.grey(TALK_VIEW_ON)))
                    .child(mark.absolute().size_full())
            })
            .hover(|s| s.text_color(color(TEXT)))
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on(view, w, cx);
            })
            .child(name)
            .children(news)
    }

    fn count(&self) -> Div {
        let chat = self.chat;
        let (says, w) = match self.news {
            n if n > NEWS_MOST => (format!("{NEWS_MOST}+"), 15.),
            n => (n.to_string(), 8.),
        };
        let grow = 1. + (motion::COUNT_BUMP_SCALE - 1.) * self.bump;
        let words = text_w(TYPE_WAITS_SMALL * grow, TEXT, WEIGHT_SEMIBOLD)
            .debug_selector(move || format!("talk-news-{chat}"))
            .flex_none()
            .child(says);
        div()
            .absolute()
            .top_0()
            .left(relative(1.))
            .ml(u(-15.))
            .w(u(w))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .child(words)
    }
}

pub struct TalkLine {
    pub key: i64,
    pub count: usize,
    pub swap: f32,
    pub tip: SharedString,
    pub agent: AgentLook,
    pub runs: bool,
    pub lit: f32,
    pub narrow: bool,
}

pub fn agent_messages(count: usize) -> String {
    match count {
        1 => "1 agent message".into(),
        n => format!("{n} agent messages"),
    }
}

pub fn talk_line(
    l: TalkLine,
    on_line: OnTalk,
    on_hover: OnTalkHover,
    on_minus: Option<OnTalk>,
) -> Div {
    const LINE: &str = "talk-line";
    let key = l.key;
    let (beside, least) = if l.narrow { (9., 10.) } else { (14., 28.) };
    let aside = if on_minus.is_some() { l.lit } else { 0. };
    let end = match l.runs {
        true => div()
            .debug_selector(move || format!("talk-spins-{key}"))
            .child(super::content::tool_spinner(1., l.agent)),
        false => div().child(
            icon(Icon::ChevronRight, u(MARK), color(TEXT_PLACEHOLDER))
                .group_hover(LINE, |s| s.text_color(color(TEXT_SECONDARY))),
        ),
    };
    let end = end
        .flex_none()
        .size(u(MARK))
        .ml(u(7.))
        .mr(u((TALK_ICON + 2.) * aside))
        .flex()
        .items_center()
        .justify_center();
    let says = div()
        .debug_selector(move || format!("talk-says-{key}"))
        .flex_none()
        .relative()
        .top(u(motion::SWAP_RISE * (1. - l.swap)))
        .opacity(l.swap)
        .child(agent_messages(l.count));
    let rule = div()
        .flex_1()
        .min_w(u(least))
        .h(u(1.))
        .mx(u(beside))
        .bg(color(l.agent.grey(CHAT_LINE)));
    let reach = div()
        .id((LINE, key as u64))
        .debug_selector(move || format!("{LINE}-{key}"))
        .absolute()
        .top(u(-10.))
        .bottom(u(-10.))
        .left(u(-12.))
        .right(u(-12.))
        .cursor_pointer()
        .tooltip(text_tip(l.tip))
        .on_hover(move |over, w, cx| on_hover(*over, w, cx))
        .on_click(move |_, w, cx| on_line(w, cx));
    let minus = on_minus.map(|on| {
        div()
            .absolute()
            .top(u(-10.))
            .right(u(-12.))
            .opacity(l.lit)
            .child(talk_minus(key, on).w(u(34.)).h(u(40.)).pr(u(4.)))
    });
    text(TYPE_WAITS, TEXT_PLACEHOLDER)
        .group(LINE)
        .relative()
        .flex_none()
        .w_full()
        .h(u(LINE_H))
        .line_height(u(LINE_H))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .child(icon(Icon::TalkBubble, u(GLYPH), color(TEXT_SECONDARY)))
        .child(rule)
        .child(says)
        .child(end)
        .child(reach)
        .children(minus)
}
