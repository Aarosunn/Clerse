//! The context panel: what fills the model's window, opened from the composer's meter (UX page
//! `.ctxpop`). A header (title, model and window, close), the used total, one stacked bar, a row per
//! category with its own icon (biggest first, a group unrolls to the files or skills inside it), and
//! the free space and the auto-compact reserve dimmed below. Everything under the bar scrolls once
//! unrolled rows would take the panel past its chat's foot.
//!
//! Display only: the numbers come in as [`ContextData`]. The panel keeps just which rows are
//! unrolled and which row or bar segment the pointer is on (a segment and its row light together).

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    App, Corner, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use std::{cell::Cell, collections::HashSet, rc::Rc};

/// What a bar segment stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CtxBarKind {
    /// Row `i` of [`ContextData::rows`]: drawn in that row's colour.
    Row(usize),
    /// What a header-only total filled, with no breakdown behind it.
    Used,
    /// Free space: left empty.
    Free,
    /// The auto-compact reserve: hatched.
    Reserve,
}

/// One segment of the stacked bar; `frac` is its share of the window (0..1).
#[derive(Clone, Debug, PartialEq)]
pub struct CtxBar {
    pub kind: CtxBarKind,
    pub frac: f32,
}

/// One category row.
#[derive(Clone, Debug, PartialEq)]
pub struct CtxRow {
    pub name: String,
    /// "73.5k".
    pub tokens: String,
    /// Its share bar's fill, 0..1 of the biggest row.
    pub share: f32,
    pub color: u32,
    pub icon: Icon,
    /// What is inside it (name, tokens), when the CLI listed it: the row unrolls.
    pub items: Vec<(String, String)>,
}

/// The little swatch before a dimmed row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CtxSwatch {
    Free,
    Reserve,
    /// Listed but not part of the total (tools the CLI loads on demand).
    Deferred,
}

/// A dimmed row under the categories: free space, the reserve.
#[derive(Clone, Debug, PartialEq)]
pub struct CtxDim {
    pub name: String,
    pub tokens: String,
    pub swatch: CtxSwatch,
}

/// Everything the panel shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ContextData {
    /// The model's display name ("Opus 5.5"); the header adds "· 1M window".
    pub model: String,
    /// "109k" (the bold number).
    pub used: String,
    /// What it is of: "1M". Empty when the window is not known.
    pub window: String,
    /// "11% used", or "auto-compact soon · 76% used".
    pub verdict: String,
    /// How old the numbers are ("2 min ago"), after what they are of. Empty: not said.
    pub age: String,
    /// They are only the last known: drawn quieter.
    pub old: bool,
    /// Past the point where the CLI compacts: the verdict and the meter turn amber.
    pub warn: bool,
    pub bar: Vec<CtxBar>,
    pub rows: Vec<CtxRow>,
    pub dim: Vec<CtxDim>,
    /// A line instead of the rows when there are none ("No turn yet").
    pub note: Option<String>,
}

/// A bar segment's tooltip (UX `.cx-bar i[title]`): a category's "Name: 73.5k", the reserve's
/// "Reserved for auto-compact: 50k". The free space and a bare total have none.
pub fn bar_tip(d: &ContextData, kind: CtxBarKind) -> Option<String> {
    match kind {
        CtxBarKind::Row(i) => d.rows.get(i).map(|r| format!("{}: {}", r.name, r.tokens)),
        CtxBarKind::Reserve => (d.dim.iter())
            .find(|r| r.swatch == CtxSwatch::Reserve)
            .map(|r| format!("{}: {}", r.name, r.tokens)),
        CtxBarKind::Used | CtxBarKind::Free => None,
    }
}

const ROW_ICON: f32 = 15.;
/// An unrolled item row: 12 px mono on a 16 px line, 2 px air above and below.
const ITEM_H: f32 = 20.;
/// What an unrolled group adds under its row beyond its items (4 px of air below).
const ITEMS_PAD_B: f32 = 4.;
/// The panel's text size (page `.ctxpop` 13 px) and the dimmed rows' (12.5 px).
const PANEL_TEXT: f32 = 13.;
const DIM_TEXT: f32 = 12.5;
/// How far the rows' scroll area reaches into the panel's side padding.
const CTX_THUMB_LANE: f32 = 8.;

#[derive(Default)]
struct PanelState {
    /// Rows unrolled.
    open: HashSet<usize>,
    /// How many times a row was clicked: a new count restarts the unroll animation.
    clicks: u32,
    /// The row or bar segment under the pointer.
    hover: Option<usize>,
}

/// The panel card. `id` keys its state (which rows are unrolled); a new `id` starts closed.
#[derive(IntoElement)]
pub struct ContextPanel {
    id: ElementId,
    data: ContextData,
    on_close: Option<CloseFn>,
    /// Measures the card (the popup's `PopupGeo`); drawn inside it.
    probe: Option<gpui::Canvas<()>>,
    /// The popup: it has an arrow, and may grow this tall.
    popup: Option<Pixels>,
}

pub fn context_panel(id: impl Into<ElementId>, data: ContextData) -> ContextPanel {
    ContextPanel {
        id: id.into(),
        data,
        on_close: None,
        probe: None,
        popup: None,
    }
}

impl ContextPanel {
    fn child_probe(mut self, probe: gpui::Canvas<()>) -> Self {
        self.probe = Some(probe);
        self
    }

    fn popup(mut self, max_h: Pixels) -> Self {
        self.popup = Some(max_h);
        self
    }

    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }
}

/// The height an unrolled group's items take (design px).
fn items_h(n: usize) -> f32 {
    n as f32 * ITEM_H + ITEMS_PAD_B
}

impl RenderOnce for ContextPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let d = self.data;
        let panel_id = self.id.clone();
        let state =
            window.use_keyed_state(ElementId::from((self.id.clone(), "state")), cx, |_, _| {
                PanelState::default()
            });
        let (hover, open, clicks) = {
            let s = state.read(cx);
            (s.hover, s.open.clone(), s.clicks)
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
        let accent = if d.warn { WARN_AMBER } else { TEXT_SECONDARY };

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
                .hover(|s| s.bg(color(CONTROL_FILL)))
                .child(close_x(TEXT_PLACEHOLDER, "ctx-close"))
                .on_click(move |_, w, cx| {
                    if let Some(f) = &on {
                        f(w, cx);
                    }
                })
        };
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
                    .child(SharedString::from(if d.window.is_empty() {
                        d.model.clone()
                    } else {
                        format!("{} · {} window", d.model, d.window)
                    })),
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
                    // The long verdict needs its room; the header has the window too.
                    .children(
                        (!d.window.is_empty() && (!d.warn || d.age.is_empty())).then(|| {
                            text(TYPE_BTW_ACTION, TEXT_SECONDARY)
                                .child(SharedString::from(format!("of {}", d.window)))
                        }),
                    )
                    .children((!d.age.is_empty()).then(|| {
                        text(TYPE_BTW_ACTION, TEXT_HINT)
                            .debug_selector(|| "ctx-age".into())
                            .child(SharedString::from(format!("· {}", d.age)))
                    })),
            )
            .child(text(TYPE_BTW_ACTION, accent).child(SharedString::from(d.verdict.clone())));

        let row_color = |i: usize| d.rows.get(i).map_or(CTX_TRACK, |r| r.color);
        let bar = div()
            .flex_none()
            .flex()
            .h(u(10.))
            .rounded(u(5.))
            .overflow_hidden()
            .bg(color(CTX_TRACK))
            .mb(u(10.))
            .children(d.bar.iter().enumerate().map(|(si, seg)| {
                let basis = gpui::relative(seg.frac.max(0.));
                // A hairline of the panel's own colour keeps neighbours apart.
                let seg_el = div()
                    .id(("ctx-seg", si))
                    .h_full()
                    .flex_none()
                    .flex_basis(basis)
                    .min_w(u(2.))
                    .when(si > 0, |s| s.border_l_1().border_color(color(CTX_PANEL_BG)));
                let seg_el =
                    seg_el.when_some(bar_tip(&d, seg.kind), |s, tip| s.tooltip(text_tip(tip)));
                match seg.kind {
                    CtxBarKind::Row(i) => {
                        let dim = hover.is_some_and(|h| h != i);
                        seg_el
                            .debug_selector(move || format!("ctx-seg-{i}"))
                            .bg(color(row_color(i)))
                            .when(dim, |s| s.opacity(0.45))
                            .on_hover(set_hover(i, &state))
                    }
                    CtxBarKind::Used => seg_el.bg(color(TEXT_SECONDARY)),
                    CtxBarKind::Free => seg_el.min_w_0(),
                    CtxBarKind::Reserve => seg_el.bg(gpui::pattern_slash(color(CTX_HATCH), 2., 5.)),
                }
            }));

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
                    .when(lit, |s| s.bg(color(CONTROL_FILL)))
                    .hover(|s| s.bg(color(CONTROL_FILL)))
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
                            .bg(color(CTX_TRACK))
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
                        // Unrolls from its top edge (`.cx-items`: its height, and a faster fade).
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

        // Grown downward its bottom no longer meets the button (page `:has(.cx-row.open)::after`).
        let arrow = open.is_empty().then(arrow);
        let dim = (!d.dim.is_empty()).then(|| {
            div()
                .debug_selector(|| "ctx-dim".into())
                .flex_none()
                .mt(u(6.))
                .pt(u(6.))
                .border_t_1()
                .border_color(color(ROW_DIVIDER))
                .children(d.dim.iter().map(|r| {
                    let swatch = div().w(u(12.)).h(u(8.)).flex_none().rounded(u(2.));
                    let swatch = match r.swatch {
                        CtxSwatch::Free => swatch.border_1().border_color(color(CTX_SWATCH_BORDER)),
                        CtxSwatch::Reserve => swatch
                            .border_1()
                            .border_color(color(CTX_SWATCH_BORDER))
                            .bg(gpui::pattern_slash(color(CTX_HATCH), 2., 5.)),
                        CtxSwatch::Deferred => swatch.bg(color(CTX_SWATCH_BORDER)),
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
            .when_some(self.popup, |d, h| d.max_h(h))
            .pt(u(14.))
            .px(u(14.))
            .pb(u(10.))
            .rounded(u(16.))
            .bg(color(CTX_PANEL_BG))
            .border_1()
            .border_color(color(CTX_PANEL_BORDER))
            .shadow(panel_shadow())
            .children(self.probe)
            .child(head)
            .child(sum)
            .child(bar)
            .children(d.note.map(|n| {
                text(PANEL_TEXT, TEXT_HINT)
                    .px(u(6.))
                    .py(u(5.))
                    .child(SharedString::from(n))
            }))
            .child(scroll_list(
                (self.id, "list"),
                // Its thumb runs in the panel's padding, beside the numbers.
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
        match self.popup {
            Some(_) => (div().relative().child(card).children(arrow)).into_any_element(),
            None => card.into_any_element(),
        }
    }
}

/// `0 18px 40px rgba(0, 0, 0, .5)`: the page's shadow under the card.
fn panel_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(CTX_PANEL_SHADOW_A),
        offset: gpui::point(gpui::px(0.), gpui::px(18.)),
        blur_radius: gpui::px(40.),
        spread_radius: gpui::px(0.),
    }]
}

/// Where the panel's arrow stands: its tip's distance from the card's right edge (page: a 10 px
/// square rotated 45 degrees, 54 px from the edge).
const ARROW_FROM_RIGHT: f32 = 59.;
/// Half the arrow's width and its height (the half diagonal of that square).
const ARROW_HALF: f32 = 7.;

/// The little triangle under the card that points at the composer, in the card's fill with the
/// border carried round its two slanted sides.
fn arrow() -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| (),
        |b, _, window, _| {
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
                window.paint_path(path, color(CTX_PANEL_BG));
            }
            let mut edge = gpui::PathBuilder::stroke(gpui::px(1.));
            edge.move_to(tri(-half, gpui::px(-1.)));
            edge.line_to(tri(Pixels::ZERO, half - gpui::px(1.)));
            edge.line_to(tri(half, gpui::px(-1.)));
            if let Ok(path) = edge.build() {
                window.paint_path(path, color(CTX_PANEL_BORDER));
            }
        },
    )
    .absolute()
    .left_0()
    .bottom(u(-ARROW_HALF))
    .w_full()
    .h(u(ARROW_HALF))
}

/// A close handler.
type CloseFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the popup remembers between frames: the card's height when it first showed.
#[derive(Default)]
struct PopupGeo {
    height: Rc<Cell<Pixels>>,
}

/// The panel floating above the composer: its bottom-right corner at `at` (window px) when it
/// opens, then its top edge stays put, so a row that unrolls grows the card downward (page
/// `ctxPlace`). A press outside closes it; it fades in and out.
#[derive(IntoElement)]
pub struct ContextPopup {
    id: ElementId,
    data: ContextData,
    open: bool,
    at: Point<Pixels>,
    /// The chat's foot (window px): it grows no further down.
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
        open,
        at,
        foot: Pixels::MAX,
        on_close: None,
    }
}

impl ContextPopup {
    /// Where the chat ends (window px): a panel its rows would take past it scrolls inside.
    pub fn foot(mut self, y: Pixels) -> Self {
        self.foot = y;
        self
    }

    /// The close button and a press outside call this.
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
        let geo = window.use_keyed_state(ElementId::from((self.id.clone(), "geo")), cx, |_, _| {
            PopupGeo::default()
        });
        let height = geo.read(cx).height.clone();
        let measured = height.get();
        let probe = {
            let height = height.clone();
            gpui::canvas(
                move |b, _, _| {
                    if height.get() == Pixels::ZERO {
                        height.set(b.size.height);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        // From its top edge, which stays put, to the chat's foot or the app window's. Never less
        // than it opened with.
        let foot = self.foot.min(window.viewport_size().height);
        let max_h = match measured > Pixels::ZERO {
            true => (foot - (self.at.y - measured)).max(measured),
            false => window.viewport_size().height,
        };
        let mut panel = context_panel(self.id.clone(), self.data)
            .child_probe(probe)
            .popup(max_h);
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
                |d, t| d.opacity(t).mt(u(-4. * (1. - t))),
            ),
        };
        let placed = if measured > Pixels::ZERO {
            // Pinned by its top edge: bottom-right target less the height it opened with.
            anchored()
                .position(gpui::point(self.at.x, self.at.y - measured))
                .anchor(Corner::TopRight)
        } else {
            anchored().position(self.at).anchor(Corner::BottomRight)
        };
        let on_dismiss = self.on_close.filter(|_| self.open);
        let vp = window.viewport_size();
        let backdrop = on_dismiss.map(|f| {
            deferred(
                anchored()
                    .position(gpui::point(gpui::px(0.), gpui::px(0.)))
                    .child(
                        div()
                            .id("ctx-backdrop")
                            .occlude()
                            .w(vp.width)
                            .h(vp.height)
                            .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                f(w, cx)
                            }),
                    ),
            )
            .with_priority(1)
        });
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
    fn bar_segments_are_named_like_the_pages_titles() {
        let row = |name: &str, tokens: &str| CtxRow {
            name: name.into(),
            tokens: tokens.into(),
            share: 1.,
            color: CTX_TRACK,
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
