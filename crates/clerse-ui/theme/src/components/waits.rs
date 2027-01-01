use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, Window, div,
    prelude::FluentBuilder, relative,
};
use std::rc::Rc;

const BOX_MAX_H: f32 = 206.;
const BOX_PAD: f32 = 4.;
const BOX_BELOW: f32 = 12.;
const ROW_H: f32 = 30.;
const WHO_W: f32 = 176.;
const WHO_W_NARROW: f32 = 124.;
pub(super) const NARROW: f32 = 500.;
const HALT_H: f32 = 40.;
const HALT_LINE: f32 = 1.4;
const HALT_MAX_H: f32 = 2. * HALT_LINE * TYPE_WAITS + 17.;
const MORE_H: f32 = 28.;
const MARK: f32 = 12.;

const FROM_TAB_H: f32 = 24.;
const FROM_SLANT: f32 = 28.;
const FROM_BESIDE: f32 = 18.;
const IN_AUTO: &str = "in Auto: written by another chat";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitsHit {
    Open(i64),
    Remove(i64),
    More,
    GoOn,
}

pub type OnWaits = Rc<dyn Fn(WaitsHit, &mut Window, &mut App)>;

#[derive(Clone, Debug, PartialEq)]
pub struct FromWho {
    pub name: SharedString,
    pub opens: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct WaitsRow {
    pub id: i64,
    pub from: FromWho,
    pub says: SharedString,
    pub shown: f32,
}

pub struct WaitsHalt {
    pub why: SharedString,
    pub shown: f32,
}

pub struct WaitsMore {
    pub hidden: usize,
    pub open: bool,
    pub turned: f32,
    pub shown: f32,
}

pub struct Waits<'a> {
    pub key: u64,
    pub width: f32,
    pub agent: AgentLook,
    pub shown: f32,
    pub halt: Option<WaitsHalt>,
    pub rows: Vec<WaitsRow>,
    pub more: Option<WaitsMore>,
    pub scroll: &'a ScrollHandle,
    pub on: OnWaits,
}

fn coming(part: impl IntoElement, h: f32, shown: f32) -> Div {
    div()
        .flex_none()
        .when(shown < 1., |d| {
            d.max_h(u(h * shown)).overflow_hidden().opacity(shown)
        })
        .child(part)
}

fn hit(on: &OnWaits, hit: WaitsHit) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let on = on.clone();
    move |_, w, cx| on(hit, w, cx)
}

pub(super) fn in_auto_line(key: u64) -> Div {
    text(TYPE_WAITS_SMALL, TEXT_PLACEHOLDER)
        .debug_selector(move || format!("msg-auto-{key}"))
        .self_end()
        .mt(u(7.))
        .pr(u(4.))
        .child(IN_AUTO)
}

pub(super) fn ellipsis(says: SharedString) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .child(says)
}

pub fn waits(w: Waits) -> Div {
    let key = w.key;
    let line = color(w.agent.grey(CHAT_LINE));
    let who_w = if w.width < NARROW {
        WHO_W_NARROW
    } else {
        WHO_W
    };
    let alone = w.rows.is_empty();
    let halt_h = w.halt.as_ref().map_or(0., |h| HALT_MAX_H * h.shown);
    let rows_h: f32 = w.rows.iter().map(|r| ROW_H * r.shown).sum();
    let more_h = w.more.as_ref().map_or(0., |m| MORE_H * m.shown);
    let full_h = halt_h + rows_h + more_h + 3. * BOX_PAD;
    let halt = w.halt.map(|h| {
        let line = halt_line(key, h.why, w.agent, &w.on)
            .mx(u(-BOX_PAD))
            .mt(u(-BOX_PAD))
            .map(|d| match alone {
                true => d.mb(u(-BOX_PAD)),
                false => d.mb(u(BOX_PAD)).border_b_1().border_color(line),
            });
        coming(line, HALT_MAX_H, h.shown)
    });
    let rows = w.rows.into_iter().map(|r| {
        let shown = r.shown;
        coming(row(key, r, who_w, w.agent, &w.on), ROW_H, shown)
    });
    let rows: Vec<Div> = rows.collect();
    let more = (w.more).map(|m| coming(more_row(key, &m, &w.on), MORE_H, m.shown));
    let list = div()
        .id(("waits", key))
        .debug_selector(move || format!("waits-{key}"))
        .min_h_0()
        .max_h(u(match w.shown < 1. {
            true => full_h.min(BOX_MAX_H) * w.shown,
            false => BOX_MAX_H,
        }))
        .overflow_y_scroll()
        .track_scroll(w.scroll)
        .flex()
        .flex_col()
        .mb(u(BOX_BELOW * w.shown))
        .p(u(BOX_PAD))
        .border_1()
        .border_color(line)
        .rounded(u(12.))
        .bg(color(w.agent.grey(CHAT_WINDOW)))
        .children(halt)
        .children(rows)
        .children(more);
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .overflow_hidden()
        .w(u(w.width))
        .opacity(w.shown)
        .child(list)
}

fn halt_line(key: u64, why: SharedString, agent: AgentLook, on: &OnWaits) -> Div {
    const PAUSED: &str = "Paused:";
    let strong = gpui::HighlightStyle {
        color: Some(color(TEXT)),
        font_weight: Some(WEIGHT_MEDIUM),
        ..Default::default()
    };
    let words =
        StyledText::new(format!("{PAUSED} {why}")).with_highlights([(0..PAUSED.len(), strong)]);
    let pressed = color(agent.grey(CTX_HATCH));
    let go_on = text_w(TYPE_WAITS_SMALL, TEXT, WEIGHT_MEDIUM)
        .id(("waits-go-on", key))
        .debug_selector(move || format!("waits-go-on-{key}"))
        .flex_none()
        .ml(u(10.))
        .px(u(12.))
        .py(u(5.))
        .rounded(u(7.))
        .bg(color(agent.grey(CHAT_LIFTED)))
        .line_height(u(18.))
        .cursor_pointer()
        .hover(move |s| s.bg(pressed))
        .on_click(hit(on, WaitsHit::GoOn))
        .child("Go on");
    div()
        .flex()
        .items_center()
        .gap(u(7.))
        .min_h(u(HALT_H))
        .pl(u(16.))
        .pr(u(7.))
        .py(u(5.))
        .child(div().self_start().flex_none().mt(u(9.)).child(icon(
            Icon::Pause,
            u(13.),
            color(WAITING),
        )))
        .child(
            text(TYPE_WAITS, TEXT_SECONDARY)
                .debug_selector(move || format!("waits-halt-{key}"))
                .flex_1()
                .min_w_0()
                .py(u(3.))
                .whitespace_normal()
                .line_height(relative(HALT_LINE))
                .line_clamp(2)
                .child(words),
        )
        .child(go_on)
}

fn row(key: u64, r: WaitsRow, who_w: f32, agent: AgentLook, on: &OnWaits) -> Div {
    const WHO: &str = "waits-who";
    const CUT: &str = "waits-cut";
    let (id, narrow) = (r.id, who_w < WHO_W);
    let lit = color(agent.grey(CHAT_LIFTED));
    let who = div()
        .id((WHO, id as u64))
        .debug_selector(move || format!("waits-from-{id}"))
        .flex_none()
        .flex()
        .items_center()
        .w(u(who_w))
        .h(u(ROW_H))
        .pr(u(if narrow { 10. } else { 14. }))
        .gap(u(7.));
    let who = match r.from.opens {
        Some(chat) => who
            .group(WHO)
            .cursor_pointer()
            .hover(|s| s.text_color(color(WAITS_WHO_HOVER)))
            .text_color(color(TEXT))
            .font_weight(WEIGHT_MEDIUM)
            .tooltip(text_tip(format!("Go to {}", r.from.name)))
            .on_click(hit(on, WaitsHit::Open(chat)))
            .child(
                icon(Icon::ArrowUpLeft, u(MARK), color(TEXT_PLACEHOLDER))
                    .group_hover(WHO, |s| s.text_color(color(WAITS_WHO_HOVER))),
            ),
        None => who
            .when(!narrow, |d| d.pl(u(MARK + 7.)))
            .text_color(color(TEXT_PLACEHOLDER)),
    };
    let cut = div()
        .id((CUT, id as u64))
        .debug_selector(move || format!("waits-cut-{id}"))
        .group(CUT)
        .flex_none()
        .size(u(20.))
        .ml(u(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(6.))
        .cursor_pointer()
        .hover(move |s| s.bg(lit))
        .tooltip(text_tip("Remove"))
        .on_click(hit(on, WaitsHit::Remove(id)))
        .child(
            icon(Icon::X, u(11.), color(TEXT_PLACEHOLDER))
                .group_hover(CUT, |s| s.text_color(color(TEXT))),
        );
    text(TYPE_WAITS, TEXT_SECONDARY)
        .debug_selector(move || format!("waits-{key}-{id}"))
        .flex()
        .items_center()
        .h(u(ROW_H))
        .pl(u(13.))
        .pr(u(7.))
        .rounded(u(8.))
        .child(who.child(ellipsis(r.from.name)))
        .child(
            ellipsis(r.says)
                .debug_selector(move || format!("waits-text-{id}"))
                .flex_1(),
        )
        .child(cut)
}

fn more_row(key: u64, m: &WaitsMore, on: &OnWaits) -> Stateful<Div> {
    const MORE: &str = "waits-more";
    let words = match m.open {
        true => "Less".to_string(),
        false => format!("{} more", m.hidden),
    };
    let turn = gpui::Transformation::rotate(gpui::percentage(0.5 * m.turned));
    text(TYPE_WAITS_SMALL, TEXT_PLACEHOLDER)
        .id((MORE, key))
        .debug_selector(move || format!("waits-more-{key}"))
        .group(MORE)
        .flex()
        .items_center()
        .gap(u(7.))
        .h(u(MORE_H))
        .px(u(13.))
        .cursor_pointer()
        .hover(|s| s.text_color(color(TEXT)))
        .on_click(hit(on, WaitsHit::More))
        .child(
            icon(Icon::ChevronDown, u(MARK), color(TEXT_PLACEHOLDER))
                .with_transformation(turn)
                .group_hover(MORE, |s| s.text_color(color(TEXT))),
        )
        .child(words)
}

pub fn from_chat(key: u64, from: FromWho, in_auto: bool, agent: AgentLook, said: Div) -> FromChat {
    FromChat {
        key,
        from,
        in_auto,
        agent,
        said,
        max_w: relative(BUBBLE_MAX),
        on: None,
    }
}

pub struct FromChat {
    key: u64,
    from: FromWho,
    in_auto: bool,
    agent: AgentLook,
    said: Div,
    max_w: gpui::DefiniteLength,
    on: Option<OnWaits>,
}

impl FromChat {
    pub fn on(mut self, on: OnWaits) -> Self {
        self.on = Some(on);
        self
    }

    pub fn max_w(mut self, design_px: f32) -> Self {
        self.max_w = u(design_px).into();
        self
    }

    pub fn draw(self) -> AnyElement {
        const FROM: &str = "msg-from";
        let key = self.key;
        let tab = folder_tab(FROM_TAB_H, false)
            .agent(self.agent)
            .bubble()
            .pad_left(16.)
            .pad_right(FROM_SLANT)
            .gap(6.);
        let tab = text_w(TYPE_WAITS_SMALL, TEXT_SECONDARY, WEIGHT_MEDIUM)
            .id((FROM, key))
            .debug_selector(move || format!("msg-from-{key}"))
            .max_w_full()
            .map(|d| match self.from.opens.zip(self.on) {
                Some((chat, on)) => d
                    .group(FROM)
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(TEXT)))
                    .tooltip(text_tip(format!("Go to {}", self.from.name)))
                    .on_click(hit(&on, WaitsHit::Open(chat)))
                    .child(
                        tab.child(
                            icon(Icon::ArrowUpLeft, u(MARK), color(TEXT_PLACEHOLDER))
                                .group_hover(FROM, |s| s.text_color(color(TEXT))),
                        )
                        .child(ellipsis(self.from.name)),
                    ),
                None => d.child(tab.child(ellipsis(self.from.name))),
            });
        let auto = self.in_auto.then(|| in_auto_line(key));
        div()
            .min_w_0()
            .max_w(self.max_w)
            .flex()
            .flex_col()
            .items_start()
            .child(div().max_w_full().pr(u(FROM_BESIDE)).flex().child(tab))
            .child(
                self.said
                    .self_stretch()
                    .max_w_full()
                    .rounded_tl(gpui::px(0.)),
            )
            .children(auto)
            .into_any_element()
    }
}
