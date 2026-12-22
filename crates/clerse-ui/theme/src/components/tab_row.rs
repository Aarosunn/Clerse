//! A row of tabs, one for each window or thing that shares a place: the Views windows of one
//! place, the agents (or shells) of one window. The caller says what each tab is; the row draws
//! them, scrolls, and keeps the shown one in view.

use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use crate::shapes;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window, canvas, div, px,
};
use std::cell::Cell;
use std::rc::Rc;

/// What a press on a row of tabs landed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabRowHit {
    /// A click on this tab: it shows.
    Show(i64),
    /// The x on this tab.
    Close(i64),
    /// A double-click on this tab.
    Rename(i64),
    /// A press on the row's free end, at this screen point: the place is held, to be dragged.
    Hold(gpui::Point<gpui::Pixels>),
}

type TabRowHandler = Rc<dyn Fn(TabRowHit, &mut Window, &mut App)>;

/// A press on a tab: its id, the screen point, and the tab's box on screen.
type HoldTabHandler =
    Rc<dyn Fn(i64, gpui::Point<gpui::Pixels>, Bounds<gpui::Pixels>, &mut Window, &mut App)>;

/// The colour of a window's shown tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabTone {
    /// The window is the selected one: brick.
    Selected,
    /// Its section is the selected chat's.
    Rest,
    /// Another section is the selected one.
    Dim,
}

/// One tab of a row.
#[derive(Clone, Debug, PartialEq)]
pub struct RowTab {
    pub id: i64,
    /// "Views \u{b7} 2", "Reviewer".
    pub label: SharedString,
    /// The one the place shows.
    pub shown: bool,
    /// It holds cards of the selected window: ringed while it does not show.
    pub own: bool,
    /// How its agent or shell stands. A hot one's name is red while it does not show.
    pub mark: Option<SideMark>,
    /// Its tooltip.
    pub tip: Option<SharedString>,
}

/// A row of tabs (`.ag-tabs`) as wide as its parent and [`TILE_TAB`] high. Its scroll and tweens
/// are kept under the ids above it, so it stands inside an element whose id stays the same
/// whichever tab shows.
#[derive(IntoElement)]
pub struct TabRow {
    tone: TabTone,
    tabs: Vec<RowTab>,
    field: Option<AnyElement>,
    all: EveryTab,
}

/// What every tab of a row has alike.
struct EveryTab {
    name: &'static str,
    close_tip: &'static str,
    on: TabRowHandler,
    hold: Option<HoldTabHandler>,
}

/// `name`: what tests find its parts by (`{name}-{id}`, `{name}-x-{id}`). `close_tip`: the
/// tooltip of a tab's x.
pub fn tab_row(
    name: &'static str,
    tone: TabTone,
    tabs: Vec<RowTab>,
    close_tip: &'static str,
    on: impl Fn(TabRowHit, &mut Window, &mut App) + 'static,
) -> TabRow {
    TabRow {
        tone,
        tabs,
        field: None,
        all: EveryTab {
            name,
            close_tip,
            on: Rc::new(on),
            hold: None,
        },
    }
}

impl TabRow {
    /// A rename field in place of the shown tab's label.
    pub fn field(mut self, field: Option<AnyElement>) -> Self {
        self.field = field;
        self
    }
    /// A tab can be dragged: `f` starts the drag at the press, with the tab's id, the pointer and
    /// the tab's box on screen. A release in place is still a click ([`TabRowHit::Show`]), so the
    /// caller drops the click that ends a drag.
    pub fn on_hold_tab(
        mut self,
        f: impl Fn(i64, gpui::Point<gpui::Pixels>, Bounds<gpui::Pixels>, &mut Window, &mut App)
        + 'static,
    ) -> Self {
        self.all.hold = Some(Rc::new(f));
        self
    }
}

pub(super) fn row_label(size: f32, c: gpui::Hsla, label: SharedString) -> Div {
    text_w(size, VIEWS_WIN_LABEL, WEIGHT_BOLD)
        .text_color(c)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(label)
}

/// A tab's fill and ink.
fn stack_colours(shown: bool, tone: TabTone) -> (u32, u32) {
    match (shown, tone) {
        (true, TabTone::Selected) => (BRICK, CREAM),
        (true, TabTone::Rest) => (VIEW_TAB, VIEWS_WIN_LABEL),
        (true, TabTone::Dim) => (STACK_TAB_DIM_FILL, STACK_TAB_DIM_TEXT),
        (false, _) => (STACK_TAB_FILL, STACK_TAB_TEXT),
    }
}

/// One tab of the row, grown by `k` (0 resting, 1 shown): its slot is as wide as the tab and the
/// room its tail takes.
fn row_tab(
    t: RowTab,
    k: f32,
    (fill, ink): (gpui::Hsla, gpui::Hsla),
    field: Option<AnyElement>,
    all: &EveryTab,
) -> impl IntoElement + use<> {
    let (name, on, hold) = (all.name, &all.on, all.hold.clone());
    let mix = |a: f32, b: f32| a + (b - a) * k;
    let (id, shown) = (t.id, t.shown);
    let hot = t.mark.is_some_and(SideMark::hot);
    let group = SharedString::from(format!("stack-tab-{id}"));
    let tail = STACK_TAIL * mix(STACK_TAIL_REST, 1.);
    let h = mix(STACK_TAB_H, TILE_TAB);
    let shape = move |fill: gpui::Hsla| {
        canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let z = f32::from(window.rem_size()) / 16.;
                let (w, h) = (b.size.width / px(z), b.size.height / px(z));
                let cover = if shown { VIEWS_WIN_BORDER_W } else { 0. };
                let o = shapes::stack_tab_outline(w, h, tail, cover);
                shapes::paint_curves(window, b, &o, z, fill, None);
            },
        )
        .size_full()
    };
    let bare = field.is_none();
    let text = field.unwrap_or_else(|| {
        row_label(TYPE_STACK_TAB, ink, t.label.clone())
            .font_weight(if shown { WEIGHT_BOLD } else { WEIGHT_SEMIBOLD })
            .when(!shown && !hot, |d| {
                d.group_hover(group.clone(), |s| s.text_color(color(STACK_TAB_HOVER_TEXT)))
            })
            .into_any_element()
    });
    let x = {
        let on = on.clone();
        div()
            .id("stack-x")
            .debug_selector(move || format!("{name}-x-{id}"))
            .flex_none()
            .size(u(STACK_X))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(5.))
            .hover(|s| s.bg(color(STACK_X_HOVER_BG)).opacity(1.))
            .tooltip(text_tip(all.close_tip))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on(TabRowHit::Close(id), w, cx)
            })
            .child(icon(Icon::X, u(11.), ink))
            .map(|d| match shown {
                true => d.opacity(0.8),
                // Over the end of the name, under the pointer alone.
                false => d
                    .absolute()
                    .right_0()
                    .top(u(3.))
                    .bg(color(STACK_TAB_HOVER_FILL))
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible()),
            })
    };
    let on = on.clone();
    // Where the tab was laid out, for the drag that starts on it.
    let place = hold
        .is_some()
        .then(|| Rc::new(Cell::new(Bounds::default())));
    let tab = div()
        .id(("stack-tab", id as usize))
        .debug_selector(move || format!("{name}-{id}"))
        .group(group.clone())
        .relative()
        .h(u(h))
        .min_w(u(STACK_TAB_MIN))
        .max_w(u(mix(STACK_TAB_MAX, STACK_TAB_SHOWN_MAX)))
        .pl(u(mix(9., 11.)))
        .pr(u(4.))
        .flex()
        .items_center()
        .gap(u(6.))
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(place.clone().map(|place| {
                    canvas(move |b, _, _| place.set(b), |_, _, _, _| {})
                        .absolute()
                        .size_full()
                }))
                .child(shape(fill)),
        )
        .when(!shown, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible())
                    .child(shape(color(STACK_TAB_HOVER_FILL))),
            )
        })
        .when(t.own && !shown, |d| {
            d.child(
                div()
                    .debug_selector(move || format!("{name}-own-{id}"))
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded_tl(u(6.))
                    .border(u(1.5))
                    .border_color(color(BRICK)),
            )
        })
        .children(t.mark.map(|m| {
            // Above the tab's own shape, which is painted behind.
            div().relative().child(side_mark(m, "mark", shown))
        }))
        .child(div().flex_1().min_w_0().flex().child(text))
        .when(bare, |d| d.child(x))
        .when_some(t.tip, |d, tip| d.tooltip(text_tip(tip)))
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            // While its name is edited a press is in the field.
            if let (Some(hold), Some(place), true) = (&hold, &place, bare && e.click_count == 1) {
                hold(id, e.position, place.get(), w, cx);
            }
        })
        .on_click(move |e, w, cx| {
            let hit = match e.click_count() {
                2 => TabRowHit::Rename(id),
                _ => TabRowHit::Show(id),
            };
            on(hit, w, cx)
        });
    div()
        .flex_none()
        .pr(u(mix(STACK_TAB_ROOM, STACK_TAB_SHOWN_ROOM)))
        .child(tab)
}

impl RenderOnce for TabRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (tone, tabs, mut field, all) = (self.tone, self.tabs, self.field, self.all);
        let name = all.name;
        let shown = tabs.iter().position(|t| t.shown).unwrap_or(0);
        let scroll = window.use_keyed_state("stack-scroll", cx, |_, _| {
            (ScrollHandle::new(), None::<(i64, usize)>)
        });
        let at = tabs.get(shown).map(|t| (t.id, tabs.len()));
        let handle = scroll.update(cx, |(handle, last), _| {
            if *last != at {
                *last = at;
                handle.scroll_to_item(shown);
            }
            handle.clone()
        });
        let row: Vec<AnyElement> = (tabs.into_iter())
            .map(|t| {
                let key = |name: &'static str| ElementId::from((name, t.id as usize));
                let to = if t.shown { 1. } else { 0. };
                let k = motion::glide(key("stack-grow"), to, motion::TAB_GROW, window, cx);
                let (fill, mut ink) = stack_colours(t.shown, tone);
                if !t.shown && t.mark.is_some_and(SideMark::hot) {
                    ink = SIDE_HOT_TEXT;
                }
                let mut tint =
                    |name, c| motion::glide(key(name), color(c), motion::TAB_TINT, window, cx);
                let look = (tint("stack-fill", fill), tint("stack-ink", ink));
                let field = if t.shown { field.take() } else { None };
                row_tab(t, k, look, field, &all).into_any_element()
            })
            .collect();
        let (free, scrolls) = (all.on, handle.clone());
        div()
            .id("stack-row")
            .debug_selector(move || format!("{name}-row"))
            .w_full()
            .h(u(TILE_TAB))
            .pr(u(STACK_ROW_FREE))
            .flex()
            .items_end()
            .gap(u(2.))
            .overflow_x_scroll()
            .track_scroll(&handle)
            // The wheel scrolls the row and does not pan the canvas too; with nothing to scroll it
            // is the canvas's.
            .on_scroll_wheel(move |_, _, cx| {
                if scrolls.max_offset().width > px(0.) {
                    cx.stop_propagation();
                }
            })
            .cursor(gpui::CursorStyle::OpenHand)
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                free(TabRowHit::Hold(e.position), w, cx);
            })
            .children(row)
    }
}
