//! A chat section's Views window: its folder tab, or the row of tabs of the windows that share
//! its place, its buttons and frame; and the round symbol a minimised one becomes.

use super::name_field::NAME_FIELD_PAD;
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

/// What a press on a Views window landed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewsWinHit {
    /// The + : the menu of View types opens under it.
    Add,
    /// The dash: minimise the window to its symbol.
    Minimise,
    /// The x: close the window with its cards.
    Close,
    /// A double-click on the tab: rename the window.
    Rename,
    /// A press on the tab (in a stack: on the row's free end), at this screen point: the window
    /// is held, to be dragged to another side of its section (`.vptab`).
    Hold(gpui::Point<gpui::Pixels>),
    /// A press on the tab of this window of the stack, at this screen point; the tab's box on
    /// screen. A move pulls the window out, a release in place is a click.
    HoldTab(i64, gpui::Point<gpui::Pixels>, Bounds<gpui::Pixels>),
    /// A click on the tab of this window of the stack: it shows.
    Show(i64),
    /// The x on this window's tab.
    CloseTab(i64),
    /// A double-click on this window's tab.
    RenameTab(i64),
    /// A click on a minimised window's symbol: it comes back.
    Back,
}

type ViewsWinHandler = Rc<dyn Fn(ViewsWinHit, &mut Window, &mut App)>;

/// The colour of a Views window's tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewsTone {
    /// The window is the selected one: brick.
    Selected,
    /// Its section is the selected chat's.
    Rest,
    /// Another section is the selected one.
    Dim,
}

/// One tab of a stack.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewsTab {
    pub id: i64,
    /// "Views \u{b7} 2".
    pub label: SharedString,
    /// The window the place shows.
    pub shown: bool,
    /// It holds cards of the selected window: ringed while it does not show.
    pub own: bool,
}

/// A chat section's Views window (UX page `.vpanel`): the tab above with its label ("Views \u{b7}
/// 2"), or a tab for each window of a stack; then +, the dash and the x to its right; the frame
/// below (2 px outline, square top-left, radius 12). It fills its parent, which is `size` design
/// px: the tab's height ([`TILE_TAB`]) and the frame under it. The cards are windows drawn over it.
#[derive(IntoElement)]
pub struct ViewsWindow {
    /// Unique among the windows drawn; a stack keeps it whichever tab shows.
    id: u64,
    label: SharedString,
    size: (f32, f32),
    tone: ViewsTone,
    tabs: Vec<ViewsTab>,
    field: Option<AnyElement>,
    menu: Option<AnyElement>,
    on: ViewsWinHandler,
}

pub fn views_window(
    id: u64,
    label: impl Into<SharedString>,
    size: (f32, f32),
    tone: ViewsTone,
    on: impl Fn(ViewsWinHit, &mut Window, &mut App) + 'static,
) -> ViewsWindow {
    ViewsWindow {
        id,
        label: label.into(),
        size,
        tone,
        tabs: vec![],
        field: None,
        menu: None,
        on: Rc::new(on),
    }
}

impl ViewsWindow {
    /// The windows that share its place, itself among them; none when it stands alone.
    pub fn tabs(mut self, tabs: Vec<ViewsTab>) -> Self {
        self.tabs = tabs;
        self
    }
    /// A rename field in place of the (shown) label, its text where the label starts.
    pub fn field(mut self, field: Option<NameField>) -> Self {
        self.field =
            field.map(|f| (div().ml(u(-NAME_FIELD_PAD)).min_w_0().child(f)).into_any_element());
        self
    }
    /// The open menu of the +.
    pub fn menu(mut self, menu: Option<AnyElement>) -> Self {
        self.menu = menu;
        self
    }
}

fn tab_label(size: f32, c: gpui::Hsla, label: SharedString) -> Div {
    text_w(size, VIEWS_WIN_LABEL, WEIGHT_BOLD)
        .text_color(c)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(label)
}

/// The tab of a window that stands alone.
fn lone_tab(
    w: f32,
    tone: ViewsTone,
    label: SharedString,
    field: Option<AnyElement>,
    on: ViewsWinHandler,
) -> impl IntoElement {
    let brick = tone == ViewsTone::Selected;
    let label = tab_label(TYPE_VIEWS_WIN_LABEL, color(VIEWS_WIN_LABEL), label)
        .debug_selector(|| "views-win-label".to_string());
    div()
        .id("views-win-tab")
        .debug_selector(|| "views-win-tab".to_string())
        .absolute()
        .left_0()
        .top_0()
        .w(u(w))
        .h(u(TILE_TAB))
        .child(
            super::folder_tab(TILE_TAB, brick)
                .viewer(!brick)
                .tile(true)
                .pad_left(12.)
                .pad_right(VIEWS_WIN_TAB_PAD_R)
                .child(field.unwrap_or_else(|| label.into_any_element())),
        )
        .cursor(gpui::CursorStyle::OpenHand)
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            on(
                if e.click_count == 2 {
                    ViewsWinHit::Rename
                } else {
                    ViewsWinHit::Hold(e.position)
                },
                w,
                cx,
            );
        })
}

/// A tab's fill and ink.
fn stack_colours(shown: bool, tone: ViewsTone) -> (u32, u32) {
    match (shown, tone) {
        (true, ViewsTone::Selected) => (BRICK, CREAM),
        (true, ViewsTone::Rest) => (VIEW_TAB, VIEWS_WIN_LABEL),
        (true, ViewsTone::Dim) => (STACK_TAB_DIM_FILL, STACK_TAB_DIM_TEXT),
        (false, _) => (STACK_TAB_FILL, STACK_TAB_TEXT),
    }
}

/// One tab of the row, grown by `k` (0 resting, 1 shown): its slot is as wide as the tab and the
/// room its tail takes.
fn stack_tab(
    t: ViewsTab,
    k: f32,
    (fill, ink): (gpui::Hsla, gpui::Hsla),
    field: Option<AnyElement>,
    on: &ViewsWinHandler,
) -> impl IntoElement + use<> {
    let mix = |a: f32, b: f32| a + (b - a) * k;
    let (id, shown) = (t.id, t.shown);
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
        tab_label(TYPE_STACK_TAB, ink, t.label.clone())
            .font_weight(if shown { WEIGHT_BOLD } else { WEIGHT_SEMIBOLD })
            .when(!shown, |d| {
                d.group_hover(group.clone(), |s| s.text_color(color(STACK_TAB_HOVER_TEXT)))
            })
            .into_any_element()
    });
    let x = {
        let on = on.clone();
        div()
            .id("stack-x")
            .debug_selector(move || format!("views-tab-x-{id}"))
            .flex_none()
            .size(u(STACK_X))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(5.))
            .hover(|s| s.bg(color(STACK_X_HOVER_BG)).opacity(1.))
            .tooltip(text_tip("Close this window (u undoes)"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on(ViewsWinHit::CloseTab(id), w, cx)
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
    let (on, hold) = (on.clone(), on.clone());
    let place = Rc::new(Cell::new(Bounds::default()));
    let placed = place.clone();
    let tab = div()
        .id(("stack-tab", id as usize))
        .debug_selector(move || format!("views-tab-{id}"))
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
                .child(
                    canvas(move |b, _, _| placed.set(b), |_, _, _, _| {})
                        .absolute()
                        .size_full(),
                )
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
                    .debug_selector(move || format!("views-tab-own-{id}"))
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded_tl(u(6.))
                    .border(u(1.5))
                    .border_color(color(BRICK)),
            )
        })
        .child(div().flex_1().min_w_0().flex().child(text))
        .when(bare, |d| d.child(x))
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            // While its name is edited a press is in the field.
            if bare && e.click_count == 1 {
                hold(ViewsWinHit::HoldTab(id, e.position, place.get()), w, cx);
            }
        })
        .on_click(move |e, w, cx| {
            let hit = match e.click_count() {
                2 => ViewsWinHit::RenameTab(id),
                _ => ViewsWinHit::Show(id),
            };
            on(hit, w, cx)
        });
    div()
        .flex_none()
        .pr(u(mix(STACK_TAB_ROOM, STACK_TAB_SHOWN_ROOM)))
        .child(tab)
}

/// The row of a stack's tabs. It scrolls sideways when they do not fit, and the shown one stays
/// in view.
fn stack_row(
    w: f32,
    tone: ViewsTone,
    tabs: Vec<ViewsTab>,
    mut field: Option<AnyElement>,
    on: ViewsWinHandler,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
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
            let (fill, ink) = stack_colours(t.shown, tone);
            let mut tint =
                |name, c| motion::glide(key(name), color(c), motion::TAB_TINT, window, cx);
            let look = (tint("stack-fill", fill), tint("stack-ink", ink));
            let field = if t.shown { field.take() } else { None };
            stack_tab(t, k, look, field, &on).into_any_element()
        })
        .collect();
    let free = on.clone();
    div()
        .id("stack-row")
        .debug_selector(|| "views-win-tab".to_string())
        .absolute()
        .left_0()
        .top_0()
        .w(u(w))
        .h(u(TILE_TAB))
        .pr(u(STACK_ROW_FREE))
        .flex()
        .items_end()
        .gap(u(2.))
        .overflow_x_scroll()
        .track_scroll(&handle)
        .cursor(gpui::CursorStyle::OpenHand)
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            free(ViewsWinHit::Hold(e.position), w, cx);
        })
        .children(row)
}

/// A button right of the tab: it brightens with its hover box, and stays lit while its menu is
/// open.
fn button(
    name: &'static str,
    (glyph, size): (Icon, f32),
    x: f32,
    lit: bool,
    tip: &'static str,
    hit: ViewsWinHit,
    on: &ViewsWinHandler,
) -> impl IntoElement + use<> {
    let on = on.clone();
    div()
        .id(name)
        .debug_selector(move || name.to_string())
        .absolute()
        .left(u(x))
        .top(u(2.))
        .size(u(VIEWS_WIN_BTN))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(6.))
        .cursor_pointer()
        .group(name)
        .hover(|s| s.bg(color(VIEWS_WIN_BTN_HOVER_BG)))
        .when(lit, |d| d.bg(color(VIEWS_WIN_BTN_HOVER_BG)))
        .child(
            icon(
                glyph,
                u(size),
                color(if lit { TEXT } else { VIEWS_WIN_BTN_FG }),
            )
            .group_hover(name, |s| s.text_color(color(TEXT))),
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, w, cx| on(hit, w, cx))
        .tooltip(text_tip(tip))
}

impl RenderOnce for ViewsWindow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (w, h) = self.size;
        let tab_w = (w - VIEWS_WIN_TAB_KEEP).max(0.);
        let menu_open = self.menu.is_some();
        let on = self.on;
        let frame = div()
            .absolute()
            .left_0()
            .top(u(TILE_TAB))
            .w(u(w))
            .h(u((h - TILE_TAB).max(0.)))
            .bg(color(VIEWS_WIN_BG))
            .border(u(VIEWS_WIN_BORDER_W))
            .border_color(color(VIEWS_WIN_BORDER))
            .rounded_tr(u(VIEWS_WIN_RADIUS))
            .rounded_br(u(VIEWS_WIN_RADIUS))
            .rounded_bl(u(VIEWS_WIN_RADIUS));
        // The row keeps its tweens and scroll under the window's id (gpui scopes keyed state by
        // the ids above it).
        let id = ("views-win", self.id as usize);
        let tab = if self.tabs.len() > 1 {
            window.with_id(id, |window| {
                stack_row(
                    tab_w,
                    self.tone,
                    self.tabs,
                    self.field,
                    on.clone(),
                    window,
                    cx,
                )
                .into_any_element()
            })
        } else {
            lone_tab(tab_w, self.tone, self.label, self.field, on.clone()).into_any_element()
        };
        div()
            .id(id)
            .debug_selector(|| "views-win".to_string())
            .relative()
            .size_full()
            .child(frame)
            .child(tab)
            .child(button(
                "views-win-add",
                (Icon::Plus, 14.),
                tab_w + 6.,
                menu_open,
                "Add a View",
                ViewsWinHit::Add,
                &on,
            ))
            .child(button(
                "views-win-min",
                (Icon::Minus, 12.),
                tab_w + 32.,
                false,
                "Minimise to a symbol at the section's top right",
                ViewsWinHit::Minimise,
                &on,
            ))
            .child(button(
                "views-win-close",
                (Icon::X, 12.),
                tab_w + 58.,
                false,
                "Close this window (u undoes)",
                ViewsWinHit::Close,
                &on,
            ))
            .children(self.menu.map(|m| {
                // Its right edge under the +'s.
                let x = tab_w + 6. + VIEWS_WIN_BTN - VIEWS_WIN_MENU_W;
                div().absolute().left(u(x)).top(u(2.)).child(m)
            }))
    }
}

/// "Views \u{b7} 4 cards": what a symbol says under the pointer.
pub fn symbol_tip(name: &str, cards: usize) -> String {
    let s = if cards == 1 { "" } else { "s" };
    format!("{name} \u{b7} {cards} card{s}")
}

type SymbolHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// A minimised Views window (UX page `.vsym`): a light round symbol that fills its parent.
#[derive(IntoElement)]
pub struct ViewsSymbol {
    id: u64,
    tip: SharedString,
    own: bool,
    dim: bool,
    on: SymbolHandler,
}

/// `id`: unique among the symbols drawn. `tip` shows above it under the pointer ([`symbol_tip`]);
/// a click brings the window back.
pub fn views_symbol(
    id: u64,
    tip: impl Into<SharedString>,
    on: impl Fn(&mut Window, &mut App) + 'static,
) -> ViewsSymbol {
    ViewsSymbol {
        id,
        tip: tip.into(),
        own: false,
        dim: false,
        on: Rc::new(on),
    }
}

impl ViewsSymbol {
    /// It holds cards of the selected window: a brick ring.
    pub fn own(mut self, on: bool) -> Self {
        self.own = on;
        self
    }
    /// Another section is the selected one.
    pub fn dim(mut self, on: bool) -> Self {
        self.dim = on;
        self
    }
}

impl RenderOnce for ViewsSymbol {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let group = SharedString::from(format!("views-symbol-{}", self.id));
        let (name, said) = (group.clone(), self.tip.clone());
        let tip = div()
            .debug_selector(move || format!("symbol-tip: {said}"))
            .absolute()
            .right_0()
            .bottom(u(SYMBOL + SYMBOL_TIP_ABOVE))
            .px(u(10.))
            .py(u(5.))
            .rounded(u(8.))
            .bg(color(VIEWS_WIN_BTN_HOVER_BG))
            .whitespace_nowrap()
            .invisible()
            .group_hover(group.clone(), |s| s.visible())
            .child(text_w(TYPE_SYMBOL_TIP, TEXT, WEIGHT_MEDIUM).child(self.tip));
        // Discs behind it (the shader draws no shadow without a blur): `c`, then a dark gap.
        let ring = |c: u32| {
            let disc = |c: u32, reach: f32| {
                div()
                    .absolute()
                    .left(u(-reach))
                    .top(u(-reach))
                    .size(u(SYMBOL + 2. * reach))
                    .rounded_full()
                    .bg(color(c))
            };
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(disc(c, SYMBOL_RING_OUT))
                .child(disc(SYMBOL_RING_BG, SYMBOL_RING_IN))
        };
        let fill = if self.dim {
            SYMBOL_FILL_DIM
        } else {
            SYMBOL_FILL
        };
        let on = self.on;
        div()
            .id(group.clone())
            .debug_selector(move || name.to_string())
            .group(group.clone())
            .relative()
            .size(u(SYMBOL))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, w, cx| on(w, cx))
            .children(self.own.then(|| ring(BRICK)))
            .child(
                ring(VIEWS_WIN_LABEL)
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible()),
            )
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .bg(color(fill))
                    .group_hover(group, |s| s.bg(color(VIEWS_WIN_LABEL)))
                    .child(icon(Icon::ViewsWindow, u(SYMBOL), color(SYMBOL_INK))),
            )
            .child(tip)
    }
}
