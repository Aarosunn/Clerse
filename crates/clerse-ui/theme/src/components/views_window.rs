//! A chat section's Views window: its folder tab, or the row of tabs of the windows that share
//! its place, its buttons and frame; and the round symbol a minimised one becomes.

use super::name_field::NAME_FIELD_PAD;
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
};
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

/// Where a tab of the stack was laid out ([`TabRow::on_laid`]).
type TabLaid = Box<dyn Fn(i64, Bounds<gpui::Pixels>, gpui::Pixels)>;

type ViewsWinHandler = Rc<dyn Fn(ViewsWinHit, &mut Window, &mut App)>;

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
    tone: TabTone,
    tabs: Vec<RowTab>,
    held: Option<i64>,
    laid: Option<TabLaid>,
    field: Option<AnyElement>,
    menu: Option<AnyElement>,
    on: ViewsWinHandler,
}

pub fn views_window(
    id: u64,
    label: impl Into<SharedString>,
    size: (f32, f32),
    tone: TabTone,
    on: impl Fn(ViewsWinHit, &mut Window, &mut App) + 'static,
) -> ViewsWindow {
    ViewsWindow {
        id,
        label: label.into(),
        size,
        tone,
        tabs: vec![],
        held: None,
        laid: None,
        field: None,
        menu: None,
        on: Rc::new(on),
    }
}

impl ViewsWindow {
    /// The windows that share its place, itself among them; none when it stands alone.
    pub fn tabs(mut self, tabs: Vec<RowTab>) -> Self {
        self.tabs = tabs;
        self
    }
    /// The tab in the hand.
    pub fn held_tab(mut self, id: Option<i64>) -> Self {
        self.held = id;
        self
    }
    /// `f` hears where each tab of the stack stands ([`TabRow::on_laid`]).
    pub fn on_tab_laid(
        mut self,
        f: impl Fn(i64, Bounds<gpui::Pixels>, gpui::Pixels) + 'static,
    ) -> Self {
        self.laid = Some(Box::new(f));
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

/// The tab of a window that stands alone.
fn lone_tab(
    w: f32,
    tone: TabTone,
    label: SharedString,
    field: Option<AnyElement>,
    on: ViewsWinHandler,
) -> impl IntoElement {
    let brick = tone == TabTone::Selected;
    let label = row_label(TYPE_VIEWS_WIN_LABEL, color(VIEWS_WIN_LABEL), label)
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
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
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
        let id = ("views-win", self.id as usize);
        let tab = if self.tabs.len() > 1 {
            let (on, hold) = (on.clone(), on.clone());
            let tip = "Close this window (u undoes)";
            let row = tab_row("views-tab", self.tone, self.tabs, tip, move |hit, w, cx| {
                let hit = match hit {
                    TabRowHit::Show(id) => ViewsWinHit::Show(id),
                    TabRowHit::Close(id) => ViewsWinHit::CloseTab(id),
                    TabRowHit::Rename(id) => ViewsWinHit::RenameTab(id),
                    TabRowHit::Hold(at) => ViewsWinHit::Hold(at),
                };
                on(hit, w, cx)
            });
            let row = row
                .free_end()
                .held(self.held)
                .when_some(self.laid, TabRow::on_laid);
            div()
                .debug_selector(|| "views-win-tab".to_string())
                .absolute()
                .left_0()
                .top_0()
                .w(u(tab_w))
                .child(
                    row.field(self.field)
                        .on_hold_tab(move |id, at, tab, w, cx| {
                            hold(ViewsWinHit::HoldTab(id, at, tab), w, cx)
                        }),
                )
                .into_any_element()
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let group = SharedString::from(format!("views-symbol-{}", self.id));
        let (name, said) = (group.clone(), self.tip.clone());
        // The tip fades in and out (`.vsym .tip`).
        let over = window.use_keyed_state(
            ElementId::Name(format!("{group}-over").into()),
            cx,
            |_, _| false,
        );
        let to = if *over.read(cx) { 1. } else { 0. };
        let shown: f32 = motion::glide(
            ElementId::Name(format!("{group}-tip").into()),
            to,
            motion::HINT,
            window,
            cx,
        );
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
            .opacity(shown)
            .when(shown <= 0., |d| d.invisible())
            .child(
                text_w(TYPE_SYMBOL_TIP, TEXT, WEIGHT_MEDIUM)
                    .debug_selector(move || format!("symbol-tip-at-{:.1}", shown))
                    .child(self.tip),
            );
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
            .on_hover(move |on, _, cx| {
                over.update(cx, |o, cx| {
                    *o = *on;
                    cx.notify();
                })
            })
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
