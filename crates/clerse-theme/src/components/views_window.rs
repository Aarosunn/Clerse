//! A chat section's Views window: its folder tab and frame.

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window, div,
};
use std::rc::Rc;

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
    let menu_open = menu.is_some();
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
                    .pad_right(VIEWS_WIN_TAB_PAD_R)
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
    // A button brightens with its hover box, and stays lit while its menu is open.
    let button = |name: &'static str, hit: ViewsWinHit, x: f32, glyph: Icon, size: f32, lit| {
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
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, w, cx| on(hit, w, cx))
    };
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
        .when(flash, |d| {
            d.child(
                div()
                    .size_full()
                    .rounded(u(VIEWS_WIN_RADIUS))
                    .bg(color_a(VIEWS_WIN_FLASH_FILL)),
            )
        });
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
                    .bg(color_a(VIEWS_WIN_FLASH_RING)),
            )
        })
        .child(frame)
        .child(tab)
        .when(!folded, |d| {
            d.child(
                button(
                    "views-win-add",
                    ViewsWinHit::Add,
                    tab_w + 6.,
                    Icon::Plus,
                    14.,
                    menu_open,
                )
                .tooltip(text_tip("Add a View")),
            )
        })
        .child(
            button(
                "views-win-fold",
                ViewsWinHit::Fold,
                tab_w + 32.,
                Icon::Minus,
                12.,
                false,
            )
            .tooltip(text_tip(fold_tip)),
        )
        .children(menu.map(|m| {
            // Its right edge under the +'s.
            let x = tab_w + 6. + VIEWS_WIN_BTN - VIEWS_WIN_MENU_W;
            div().absolute().left(u(x)).top(u(2.)).child(m)
        }))
}

/// The rename field of a Views window's tab (UX `.sx-in`): a dark pill with a light ring, over
/// where the name was. `field` is the text input.
pub fn rename_pill(width: f32, field: impl IntoElement) -> Div {
    div()
        .w(u(width))
        .h(u(20.))
        .ml(u(-4.))
        .px(u(6.))
        .flex()
        .items_center()
        .rounded(u(5.))
        .bg(color(RENAME_FILL))
        .border(u(1.5))
        .border_color(color(VIEWS_WIN_BTN_FG))
        .text_size(u(12.5))
        .text_color(color(TEXT))
        .font_weight(WEIGHT_MEDIUM)
        .child(field)
}
