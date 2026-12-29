use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    Anchor, App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use std::{cell::Cell, collections::HashSet, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CtxBarKind {
    Row(usize),
    Used,
    Free,
    Reserve,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CtxBar {
    pub kind: CtxBarKind,
    pub frac: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CtxRow {
    pub name: String,
    pub tokens: String,
    pub share: f32,
    pub color: u32,
    pub icon: Icon,
    pub items: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CtxSwatch {
    Free,
    Reserve,
    Deferred,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CtxDim {
    pub name: String,
    pub tokens: String,
    pub swatch: CtxSwatch,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ContextData {
    pub model: String,
    pub used: String,
    pub window: String,
    pub verdict: String,
    pub age: String,
    pub old: bool,
    pub limit: Option<f32>,
    pub warn: bool,
    pub bar: Vec<CtxBar>,
    pub rows: Vec<CtxRow>,
    pub dim: Vec<CtxDim>,
    pub note: Option<String>,
}

pub fn bar_tip(d: &ContextData, kind: CtxBarKind) -> Option<String> {
    match kind {
        CtxBarKind::Row(i) => d.rows.get(i).map(|r| format!("{}: {}", r.name, r.tokens)),
        CtxBarKind::Reserve => (d.dim.iter())
            .find(|r| r.swatch == CtxSwatch::Reserve)
            .map(|r| format!("{}: {}", r.name, r.tokens)),
        CtxBarKind::Used | CtxBarKind::Free => None,
    }
}

fn limit_words(d: &ContextData) -> Option<String> {
    d.limit
        .map(|limit| format!("Autocompacts at {}%", (limit * 100.).round()))
}

const BAR_H: f32 = 10.;
const SEG_MIN: f32 = 2.;
const MARK_W: f32 = 2.;
const MARK_OVER: f32 = 3.;
const ROW_ICON: f32 = 15.;
const ITEM_H: f32 = 20.;
const ITEMS_PAD_B: f32 = 4.;
const PANEL_TEXT: f32 = 13.;
const DIM_TEXT: f32 = 12.5;
const CTX_THUMB_LANE: f32 = 8.;

#[derive(Default)]
struct PanelState {
    open: HashSet<usize>,
    clicks: u32,
    hover: Option<usize>,
    closed_h: Rc<Cell<Pixels>>,
}

struct Popup {
    max_h: Pixels,
    state: Entity<PanelState>,
}

#[derive(IntoElement)]
pub struct ContextPanel {
    id: ElementId,
    data: ContextData,
    agent: AgentLook,
    on_close: Option<CloseFn>,
    popup: Option<Popup>,
}

pub fn context_panel(id: impl Into<ElementId>, data: ContextData) -> ContextPanel {
    ContextPanel {
        id: id.into(),
        data,
        agent: AgentLook::Claude,
        on_close: None,
        popup: None,
    }
}

impl ContextPanel {
    fn agent(mut self, agent: AgentLook) -> Self {
        self.agent = agent;
        self
    }

    fn popup(mut self, popup: Popup) -> Self {
        self.popup = Some(popup);
        self
    }

    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }
}

fn panel_state(id: &ElementId, window: &mut Window, cx: &mut App) -> Entity<PanelState> {
    let key = ElementId::from((id.clone(), "state"));
    window.use_keyed_state(key, cx, |_, _| PanelState::default())
}

fn items_h(n: usize) -> f32 {
    n as f32 * ITEM_H + ITEMS_PAD_B
}

impl RenderOnce for ContextPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let d = self.data;
        let agent = self.agent;
        let grey = move |of: Grey| color(agent.grey(of));
        let panel_id = self.id.clone();
        let max_h = self.popup.as_ref().map(|p| p.max_h);
        let state = match self.popup {
            Some(popup) => popup.state,
            None => panel_state(&self.id, window, cx),
        };
        let (hover, open, clicks, closed_h) = {
            let s = state.read(cx);
            (s.hover, s.open.clone(), s.clicks, s.closed_h.clone())
        };
        let set_hover = |row: usize, state: &gpui::Entity<PanelState>| {
            let state = state.clone();
            move |&on: &bool, _: &mut Window, cx: &mut App| {
                state.update(cx, |s, cx| {
                    if on {
                        s.hover = Some(row);
                    } else if s.hover == Some(row) {
                        s.hover = None;
                    }
                    cx.notify();
                });
            }
        };

        let close = {
            let on = self.on_close.clone();
            div()
                .id("ctx-close")
                .debug_selector(|| "ctx-close".into())
                .size(u(22.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(u(5.))
                .cursor_pointer()
                .group("ctx-close")
                .hover(move |s| s.bg(grey(CHAT_CONTROL)))
                .child(close_x(TEXT_PLACEHOLDER, "ctx-close"))
                .on_click(move |_, w, cx| {
                    if let Some(f) = &on {
                        f(w, cx);
                    }
                })
        };
        let whose = if d.window.is_empty() {
            d.model.clone()
        } else {
            format!("{} · {} window", d.model, d.window)
        };
        let whose = SharedString::from(whose);
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(u(8.))
            .mb(u(8.))
            .child(text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD).child("Context"))
            .child(
                mono(TYPE_MONO_SMALL, TEXT_HINT)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .debug_selector({
                        let whose = whose.clone();
                        move || format!("ctx-whose: {whose}")
                    })
                    .child(whose),
            )
            .child(close);
        let sum = div()
            .flex_none()
            .flex()
            .justify_between()
            .items_baseline()
            .mb(u(8.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(4.))
                    .child(
                        text_w(
                            15.,
                            if d.old { TEXT_SECONDARY } else { TEXT },
                            WEIGHT_SEMIBOLD,
                        )
                        .child(SharedString::from(d.used.clone())),
                    )
                    .children((!d.window.is_empty()).then(|| {
                        text(TYPE_BTW_ACTION, TEXT_SECONDARY)
                            .child(SharedString::from(format!("of {}", d.window)))
                    }))
                    .children((!d.age.is_empty()).then(|| {
                        text(TYPE_BTW_ACTION, TEXT_HINT)
                            .debug_selector(|| "ctx-age".into())
                            .child(SharedString::from(format!("· {}", d.age)))
                    })),
            )
            .child(
                text(TYPE_BTW_ACTION, TEXT_SECONDARY).child(SharedString::from(d.verdict.clone())),
            );

        let row_color = |i: usize| d.rows.get(i).map_or(agent.grey(CTX_TRACK), |r| r.color);
        let segment = |si: usize, share: f32| {
            let kind = d.bar[si].kind;
            let seg = div()
                .id(("ctx-seg", si))
                .h_full()
                .flex_basis(gpui::relative(share.max(0.)))
                .min_w(u(SEG_MIN))
                .when(si > 0, |s| s.border_l_1().border_color(grey(CTX_PANEL_BG)))
                .when_some(bar_tip(&d, kind), |s, tip| s.tooltip(text_tip(tip)));
            match kind {
                CtxBarKind::Row(i) => {
                    let dim = hover.is_some_and(|h| h != i);
                    seg.debug_selector(move || format!("ctx-seg-{i}"))
                        .bg(color(row_color(i)))
                        .when(dim, |s| s.opacity(0.45))
                        .on_hover(set_hover(i, &state))
                }
                CtxBarKind::Used => seg.bg(color(TEXT_SECONDARY)),
                CtxBarKind::Free => seg.flex_none().min_w_0(),
                CtxBarKind::Reserve => {
                    seg.flex_none()
                        .bg(gpui::pattern_slash(grey(CTX_HATCH), 2., 5.))
                }
            }
        };
        let is_used = |s: &CtxBar| matches!(s.kind, CtxBarKind::Row(_) | CtxBarKind::Used);
        let (used, rest): (Vec<_>, Vec<_>) =
            d.bar.iter().enumerate().partition(|(_, s)| is_used(s));
        let used_share: f32 = used.iter().map(|(_, s)| s.frac).sum();
        let of_used = |frac: f32| frac / used_share.max(f32::EPSILON);
        let fill = div()
            .h_full()
            .flex()
            .flex_none()
            .w(gpui::relative(used_share))
            .min_w(u(SEG_MIN * used.len() as f32))
            .children(
                used.iter()
                    .map(|(i, s)| segment(*i, of_used(s.frac)).flex_shrink_1()),
            );
        let bar = div()
            .debug_selector(|| "ctx-bar".into())
            .flex()
            .h(u(BAR_H))
            .rounded(u(5.))
            .overflow_hidden()
            .bg(grey(CTX_TRACK))
            .child(fill)
            .children(rest.iter().map(|(i, s)| segment(*i, s.frac)));

        let gauge = div()
            .flex_none()
            .relative()
            .mb(u(10.))
            .child(bar)
            .children(d.limit.map(limit_mark))
            .children(limit_words(&d).map(limit_label));

        let biggest = d.rows.iter().map(|r| r.share).fold(0., f32::max).max(0.001);
        let rows =
            d.rows.iter().enumerate().map(|(i, r)| {
                let has = !r.items.is_empty();
                let is_open = has && open.contains(&i);
                let lit = hover == Some(i);
                let click_state = state.clone();
                let head = div()
                    .id(("ctx-row", i))
                    .debug_selector(move || format!("ctx-row-{i}"))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(u(9.))
                    .px(u(6.))
                    .py(u(5.))
                    .rounded(u(7.))
                    .when(lit, move |s| s.bg(grey(CHAT_CONTROL)))
                    .hover(move |s| s.bg(grey(CHAT_CONTROL)))
                    .on_hover(set_hover(i, &state))
                    .child(icon(r.icon, u(ROW_ICON), color(r.color)))
                    .child(
                        text(PANEL_TEXT, TEXT)
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(r.name.clone())),
                    )
                    .child(
                        mono(TYPE_MONO_SMALL, TEXT_SECONDARY)
                            .flex_none()
                            .child(SharedString::from(r.tokens.clone())),
                    )
                    .child(
                        div()
                            .w(u(52.))
                            .h(u(4.))
                            .flex_none()
                            .rounded(u(2.))
                            .bg(grey(CTX_TRACK))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((r.share / biggest).clamp(0.02, 1.)))
                                    .rounded(u(2.))
                                    .bg(color(r.color))
                                    .opacity(0.85),
                            ),
                    )
                    .child(
                        div()
                            .w(u(10.))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .children(has.then(|| {
                                icon(
                                    if is_open {
                                        Icon::ChevronDown
                                    } else {
                                        Icon::ChevronRight
                                    },
                                    u(9.),
                                    color(TEXT_HINT),
                                )
                            })),
                    )
                    .when(has, |s| {
                        s.cursor_pointer().on_click(move |_, _, cx| {
                            click_state.update(cx, |s, cx| {
                                if !s.open.remove(&i) {
                                    s.open.insert(i);
                                }
                                s.clicks += 1;
                                cx.notify();
                            });
                        })
                    });
                let items =
                    is_open.then(|| {
                        let list = div().overflow_hidden().pl(u(31.)).pr(u(6.)).children(
                            r.items.iter().map(|(name, tok)| {
                                div()
                                    .h(u(ITEM_H))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(u(10.))
                                    .child(
                                        mono(TYPE_MONO_SMALL, TEXT_HINT)
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(SharedString::from(name.clone())),
                                    )
                                    .child(
                                        mono(TYPE_MONO_SMALL, TEXT_HINT)
                                            .flex_none()
                                            .child(SharedString::from(tok.clone())),
                                    )
                            }),
                        );
                        let full = items_h(r.items.len());
                        crate::motion::timeline(
                            list,
                            ElementId::from((panel_id.clone(), format!("unroll-{i}-{clicks}"))),
                            crate::motion::CONTEXT_LIST.ms,
                            move |d, ms| {
                                d.h(u(full * crate::motion::CONTEXT_LIST.at(ms)))
                                    .opacity(crate::motion::CONTEXT_LIST_FADE.at(ms))
                            },
                        )
                    });
                div().flex_none().child(head).children(items)
            });

        let arrow = open.is_empty().then(|| arrow(agent));
        let measure = open.is_empty().then(|| {
            gpui::canvas(move |b, _, _| closed_h.set(b.size.height), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full()
        });
        let dim = (!d.dim.is_empty()).then(|| {
            div()
                .debug_selector(|| "ctx-dim".into())
                .flex_none()
                .mt(u(6.))
                .pt(u(6.))
                .border_t_1()
                .border_color(grey(CHAT_RULE))
                .children(d.dim.iter().map(|r| {
                    let swatch = div().w(u(12.)).h(u(8.)).flex_none().rounded(u(2.));
                    let swatch = match r.swatch {
                        CtxSwatch::Free => swatch.border_1().border_color(grey(CTX_SWATCH_BORDER)),
                        CtxSwatch::Reserve => swatch
                            .border_1()
                            .border_color(grey(CTX_SWATCH_BORDER))
                            .bg(gpui::pattern_slash(grey(CTX_HATCH), 2., 5.)),
                        CtxSwatch::Deferred => swatch.bg(grey(CTX_SWATCH_BORDER)),
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(u(9.))
                        .px(u(6.))
                        .py(u(4.))
                        .child(
                            div()
                                .w(u(16.))
                                .flex_none()
                                .flex()
                                .justify_center()
                                .child(swatch),
                        )
                        .child(
                            text(DIM_TEXT, TEXT_HINT)
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(SharedString::from(r.name.clone())),
                        )
                        .child(
                            mono(TYPE_MONO_SMALL, TEXT_HINT)
                                .flex_none()
                                .child(SharedString::from(r.tokens.clone())),
                        )
                }))
        });

        let card = div()
            .id(self.id.clone())
            .debug_selector(|| "ctx-panel".into())
            .occlude()
            .relative()
            .w(u(CTX_PANEL_W))
            .flex()
            .flex_col()
            .when_some(max_h, gpui::Styled::max_h)
            .pt(u(14.))
            .px(u(14.))
            .pb(u(10.))
            .rounded(u(16.))
            .bg(grey(CTX_PANEL_BG))
            .border_1()
            .border_color(grey(CTX_PANEL_BORDER))
            .shadow(panel_shadow())
            .child(head)
            .child(sum)
            .child(gauge)
            .children(d.note.map(|n| {
                text(PANEL_TEXT, TEXT_HINT)
                    .px(u(6.))
                    .py(u(5.))
                    .child(SharedString::from(n))
            }))
            .child(scroll_list(
                (self.id, "list"),
                div().mx(u(-CTX_THUMB_LANE)),
                div()
                    .id("ctx-list")
                    .debug_selector(|| "ctx-list".into())
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .px(u(CTX_THUMB_LANE))
                    .overflow_y_scroll()
                    .children(rows)
                    .children(dim),
            ));
        match max_h {
            Some(_) => (div().relative())
                .children(measure)
                .child(card)
                .children(arrow)
                .into_any_element(),
            None => card.into_any_element(),
        }
    }
}

fn limit_mark(limit: f32) -> Div {
    div()
        .debug_selector(|| "ctx-limit".into())
        .absolute()
        .top(u(-MARK_OVER))
        .left(gpui::relative(limit))
        .ml(u(-MARK_W / 2.))
        .w(u(MARK_W))
        .min_w(gpui::px(1.))
        .h(u(BAR_H + 2. * MARK_OVER))
        .bg(color(TEXT_SECONDARY))
}

fn limit_label(words: String) -> Div {
    div().flex().justify_center().mt(u(6.)).child(
        text(TYPE_BTW_ACTION, TEXT_SECONDARY)
            .debug_selector(|| "ctx-limit-words".into())
            .child(SharedString::from(words)),
    )
}

fn panel_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(CTX_PANEL_SHADOW_A),
        offset: gpui::point(gpui::px(0.), gpui::px(18.)),
        blur_radius: gpui::px(40.),
        spread_radius: gpui::px(0.),
        inset: false,
    }]
}

const ARROW_FROM_RIGHT: f32 = 59.;
const ARROW_HALF: f32 = 7.;

fn arrow(agent: AgentLook) -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let right = b.right() - u(ARROW_FROM_RIGHT).to_pixels(window.rem_size());
            let half = u(ARROW_HALF).to_pixels(window.rem_size());
            let top = b.top();
            let tri = |dx: Pixels, dy: Pixels| gpui::point(right + dx, top + dy);
            let mut fill = gpui::PathBuilder::fill();
            fill.move_to(tri(-half, gpui::px(-1.)));
            fill.line_to(tri(half, gpui::px(-1.)));
            fill.line_to(tri(Pixels::ZERO, half - gpui::px(1.)));
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(path, color(agent.grey(CTX_PANEL_BG)));
            }
            let mut edge = gpui::PathBuilder::stroke(gpui::px(1.));
            edge.move_to(tri(-half, gpui::px(-1.)));
            edge.line_to(tri(Pixels::ZERO, half - gpui::px(1.)));
            edge.line_to(tri(half, gpui::px(-1.)));
            if let Ok(path) = edge.build() {
                window.paint_path(path, color(agent.grey(CTX_PANEL_BORDER)));
            }
        },
    )
    .absolute()
    .left_0()
    .bottom(u(-ARROW_HALF))
    .w_full()
    .h(u(ARROW_HALF))
}

type CloseFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ContextPopup {
    id: ElementId,
    data: ContextData,
    agent: AgentLook,
    open: bool,
    at: Point<Pixels>,
    foot: Pixels,
    on_close: Option<CloseFn>,
}

pub fn context_popup(
    id: impl Into<ElementId>,
    data: ContextData,
    open: bool,
    at: Point<Pixels>,
) -> ContextPopup {
    ContextPopup {
        id: id.into(),
        data,
        agent: AgentLook::Claude,
        open,
        at,
        foot: Pixels::MAX,
        on_close: None,
    }
}

impl ContextPopup {
    pub fn agent(mut self, agent: AgentLook) -> Self {
        self.agent = agent;
        self
    }

    pub fn foot(mut self, y: Pixels) -> Self {
        self.foot = y;
        self
    }

    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ContextPopup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fade = super::popover::close_fade(&self.id, self.open, window, cx);
        if !self.open && fade.is_none() {
            return div().into_any_element();
        }
        let state = panel_state(&self.id, window, cx);
        let (unrolled, closed_h) = {
            let s = state.read(cx);
            (!s.open.is_empty(), s.closed_h.get())
        };
        let screen_h = window.viewport_size().height;
        let (at, corner, max_h) = if unrolled {
            let top = self.at.y - closed_h;
            let room = self.foot.min(screen_h) - top;
            let at = gpui::point(self.at.x, top);
            (at, Anchor::TopRight, room.max(closed_h))
        } else {
            (self.at, Anchor::BottomRight, screen_h)
        };
        let mut panel = (context_panel(self.id.clone(), self.data).agent(self.agent))
            .popup(Popup { max_h, state });
        if let Some(f) = self.on_close.clone().filter(|_| self.open) {
            panel = panel.on_close(move |w, cx| f(w, cx));
        }
        let panel = panel.into_any_element();
        let panel = match fade {
            Some(t) => div().opacity(1. - t).child(panel).into_any_element(),
            None => crate::motion::play(
                div().child(panel),
                ElementId::from((self.id.clone(), "in")),
                crate::motion::CONTEXT_IN,
                |d, t| d.relative().opacity(t).top(u(-4. * (1. - t))),
            ),
        };
        let placed = anchored().position(at).anchor(corner);
        let on_dismiss = self.on_close.filter(|_| self.open);
        let backdrop = on_dismiss.map(|f| super::popover::backdrop(move |w, cx| f(w, cx), window));
        div()
            .children(backdrop)
            .child(deferred(placed.snap_to_window().child(panel)).with_priority(2))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unrolled_group_is_as_tall_as_its_items_and_the_air_below() {
        assert_eq!(items_h(3), 3. * 20. + 4.);
        assert_eq!(items_h(0), 4.);
    }

    #[test]
    fn the_words_under_the_bar_say_where_the_chat_is_shortened() {
        let words = |limit| {
            limit_words(&ContextData {
                limit,
                verdict: "30% used".into(),
                ..Default::default()
            })
        };
        assert_eq!(words(Some(0.367)).as_deref(), Some("Autocompacts at 37%"));
        assert_eq!(words(Some(0.967)).as_deref(), Some("Autocompacts at 97%"));
        assert_eq!(words(None), None);
    }

    #[test]
    fn bar_segments_are_named_like_the_pages_titles() {
        let row = |name: &str, tokens: &str| CtxRow {
            name: name.into(),
            tokens: tokens.into(),
            share: 1.,
            color: CTX_MSG,
            icon: Icon::X,
            items: vec![],
        };
        let dim = |name: &str, tokens: &str, swatch| CtxDim {
            name: name.into(),
            tokens: tokens.into(),
            swatch,
        };
        let d = ContextData {
            rows: vec![row("Messages", "21.4k")],
            dim: vec![
                dim("Free", "900k", CtxSwatch::Free),
                dim("Reserved for auto-compact", "50k", CtxSwatch::Reserve),
            ],
            ..Default::default()
        };
        assert_eq!(
            bar_tip(&d, CtxBarKind::Row(0)).as_deref(),
            Some("Messages: 21.4k")
        );
        assert_eq!(
            bar_tip(&d, CtxBarKind::Reserve).as_deref(),
            Some("Reserved for auto-compact: 50k")
        );
        assert_eq!(bar_tip(&d, CtxBarKind::Free), None);
        assert_eq!(bar_tip(&d, CtxBarKind::Row(3)), None);
    }
}
