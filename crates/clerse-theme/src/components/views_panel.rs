//! The Views list's body and text tooltips.

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window, div,
};
use std::rc::Rc;

/// One row of the Views list: the View's name and state word, and its dot and name's look.
pub struct ViewsRow {
    pub name: SharedString,
    pub state: &'static str,
    /// The dot is lit (an open View).
    pub lit: bool,
    /// The name is dimmed (a closed View).
    pub dim: bool,
}

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type PanelHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The body of the Views list's left popup (artifact `.vlib`: `.cside-head`, `.vl-list`,
/// `.vl-r`): a "Views" tag and a close x, then one row per View (dot, name, state); a click on a
/// row calls `on_row` with its index. `empty` shows instead of rows when there are none.
pub fn views_list(
    rows: Vec<ViewsRow>,
    empty: &'static str,
    on_row: RowHandler,
    on_close: PanelHandler,
) -> Div {
    let head = div()
        .flex()
        .items_center()
        .gap(u(10.))
        .child(
            text_w(TYPE_LEFT_POPUP_TAG, TEXT, WEIGHT_BOLD)
                .flex_1()
                .child("Views"),
        )
        .child(
            div()
                .id("views-close")
                .debug_selector(|| "views-close".to_string())
                .flex()
                .items_center()
                .justify_center()
                .size(u(22.))
                .rounded(u(5.))
                .cursor_pointer()
                .group("views-close")
                .hover(|s| s.bg(color(LEFT_POPUP_X_HOVER)))
                .child(
                    icon(Icon::X, u(14.), color(TEXT_PLACEHOLDER))
                        .group_hover("views-close", |s| s.text_color(color(TEXT))),
                )
                .tooltip(text_tip("Close the Views list"))
                .on_click(move |_, w, cx| on_close(w, cx)),
        );
    let none = rows.is_empty();
    let list = rows.into_iter().enumerate().map(|(i, r)| {
        let on = on_row.clone();
        div()
            .id(("views-row", i))
            .debug_selector(move || format!("views-row-{i}"))
            .flex()
            .items_center()
            .gap(u(9.))
            .px(u(8.))
            .py(u(7.))
            .rounded(u(8.))
            .cursor_pointer()
            .hover(|s| s.bg(color(WINDOW_RAISED)))
            .child(
                div()
                    .flex_none()
                    .size(u(8.))
                    .rounded_full()
                    .bg(color(if r.lit {
                        VIEWS_DOT_OPEN
                    } else {
                        VIEWS_DOT_IDLE
                    })),
            )
            .child(
                text_w(
                    VIEWS_ROW_TEXT,
                    if r.dim { TEXT_PLACEHOLDER } else { TEXT },
                    WEIGHT_SEMIBOLD,
                )
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(r.name),
            )
            .child(text(TYPE_META, TEXT_PLACEHOLDER).flex_none().child(r.state))
            .on_click(move |_, w, cx| on(i, w, cx))
    });
    div()
        .flex()
        .flex_col()
        .gap(u(LEFT_POPUP_GAP))
        .child(head)
        .child(
            div()
                .id("views-list")
                .flex()
                .flex_col()
                .gap(u(2.))
                .min_h_0()
                .overflow_y_scroll()
                .children(list)
                .when(none, |d| {
                    d.child(
                        text(TYPE_LABEL, TEXT_PLACEHOLDER)
                            .px(u(8.))
                            .py(u(10.))
                            .child(empty),
                    )
                }),
        )
}

/// A hover tooltip that shows `text` in full (a View tab's title cut by its ellipsis, a close
/// button's name).
pub fn text_tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let text = text.into();
    move |_, cx| {
        let t = text.clone();
        gpui::AppContext::new(cx, |_| TextTip(t)).into()
    }
}

struct TextTip(SharedString);

impl gpui::Render for TextTip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "text-tip".to_string())
            .px(u(8.))
            .py(u(4.))
            .rounded(u(6.))
            .bg(color(WINDOW_RAISED))
            .border_1()
            .border_color(color(WINDOW_HAIRLINE))
            .child({
                let t = self.0.clone();
                // Tests find a tip by its text (`text-tip: <text>`).
                text(TYPE_LABEL, TEXT)
                    .debug_selector(move || format!("text-tip: {t}"))
                    .child(self.0.clone())
            })
    }
}

/// What a press on a Views window's tab landed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewsWinHit {
    /// The + : the menu of View types opens under it.
    Add,
    /// The dash: fold (or unfold) the window to its tab.
    Fold,
    /// A double-click on the tab: rename the window.
    Rename,
    /// A press on the tab, at this screen point: the window is held, to be dragged to another
    /// side of its section (`.vptab`).
    Hold(gpui::Point<gpui::Pixels>),
}

type ViewsWinHandler = Rc<dyn Fn(ViewsWinHit, &mut Window, &mut App)>;

/// A chat section's Views window (UX page `.vpanel`): the tab above with its label ("Views ·
/// 2"), then + and the fold dash to its right; the frame below (2 px outline, square top-left,
/// radius 12). It fills its parent, which is `size` design px: the tab's height ([`TILE_TAB`])
/// and the frame under it. The cards are windows drawn over it. `field`: a rename field in
/// place of the label. `drop`: a card is held over it (the outline turns brick). `flash`: lit
/// for a moment.
pub fn views_window(
    label: impl Into<SharedString>,
    size: (f32, f32),
    folded: bool,
    look: (bool, bool, bool),
    field: Option<gpui::AnyElement>,
    menu: Option<gpui::AnyElement>,
    on: ViewsWinHandler,
) -> Div {
    let (drop, flash, accent) = look;
    let (w, h) = size;
    let tab_w = (w - VIEWS_WIN_TAB_KEEP).max(0.);
    let label = text_w(TYPE_VIEWS_WIN_LABEL, VIEWS_WIN_LABEL, WEIGHT_BOLD)
        .debug_selector(|| "views-win-label".to_string())
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(label.into());
    let tab = {
        let on = on.clone();
        div()
            .id("views-win-tab")
            .debug_selector(|| "views-win-tab".to_string())
            .absolute()
            .left_0()
            .top_0()
            .w(u(tab_w))
            .h(u(TILE_TAB))
            .child(
                super::folder_tab(TILE_TAB, accent)
                    .viewer(!accent)
                    .tile(true)
                    .pad_left(12.)
                    .child(match field {
                        Some(f) => f,
                        None => label.into_any_element(),
                    }),
            )
            .cursor(gpui::CursorStyle::OpenHand)
            .on_mouse_down(gpui::MouseButton::Left, move |e, w, cx| {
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
    };
    let button = |name: &'static str, hit: ViewsWinHit, x: f32, glyph: gpui::AnyElement| {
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
            .hover(|s| s.bg(color(VIEWS_WIN_BTN_HOVER_BG)))
            .child(glyph)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, w, cx| on(hit, w, cx))
    };
    let plus = icon(Icon::Plus, u(14.), color(VIEWS_WIN_BTN_FG)).into_any_element();
    let dash = icon(Icon::Minus, u(12.), color(VIEWS_WIN_BTN_FG)).into_any_element();
    let fold_tip = if folded {
        "Unfold the Views window"
    } else {
        "Fold the Views window"
    };
    let frame = div()
        .absolute()
        .left_0()
        .top(u(TILE_TAB))
        .w(u(w))
        .h(u((h - TILE_TAB).max(0.)))
        .bg(color(VIEWS_WIN_BG))
        .border(u(VIEWS_WIN_BORDER_W))
        .border_color(color(if drop {
            VIEWS_WIN_DROP
        } else {
            VIEWS_WIN_BORDER
        }))
        .rounded_tr(u(VIEWS_WIN_RADIUS))
        .rounded_br(u(VIEWS_WIN_RADIUS))
        .rounded_bl(u(VIEWS_WIN_RADIUS))
        .when(flash, |d| d.bg(color(VIEWS_WIN_FLASH_FILL)));
    div()
        .debug_selector(|| "views-win".to_string())
        .relative()
        .size_full()
        .when(flash, |d| {
            d.child(
                div()
                    .absolute()
                    .left(u(-6.))
                    .top(u(TILE_TAB - 6.))
                    .w(u(w + 12.))
                    .h(u(h - TILE_TAB + 12.))
                    .rounded(u(VIEWS_WIN_RADIUS + 6.))
                    .bg(color(VIEWS_WIN_FLASH_RING)),
            )
        })
        .child(frame)
        .child(tab)
        .when(!folded, |d| {
            d.child(
                button("views-win-add", ViewsWinHit::Add, tab_w + 6., plus)
                    .tooltip(text_tip("Add a View")),
            )
        })
        .child(
            button("views-win-fold", ViewsWinHit::Fold, tab_w + 32., dash)
                .when(folded, |d| d.bg(color(WINDOW_RAISED)))
                .tooltip(text_tip(fold_tip)),
        )
        .children(menu.map(|m| div().absolute().left(u(tab_w + 6.)).top(u(2.)).child(m)))
}
