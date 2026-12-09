//! Image View tab (`.tv-img` checkerboard + `.tv-bar` metadata bar and Replace button,
//! `artifact/index.html:748-753`).

use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Div, FontWeight, MouseButton, ParentElement, Pixels, SharedString,
    Styled, Window, canvas, div, fill, point, prelude::*, px, size,
};

use super::{mono, text_w};
use crate::tokens::*;

/// Callback for the image tab's Replace button.
pub type OnReplace = Rc<dyn Fn(&mut Window, &mut App)>;

/// Image View body: `.tv-img` checkerboard backdrop around `content` (with 14 px padding) and
/// `.tv-bar` footer showing `label` (`name · W×H`) and a `Replace` button.
pub fn image_view(
    id: usize,
    content: AnyElement,
    label: SharedString,
    on_replace: OnReplace,
) -> Div {
    let checker = canvas(
        |_, _, _| (),
        |bounds: Bounds<Pixels>, (), window: &mut Window, _| {
            window.paint_quad(fill(bounds, color(IMAGE_CHECK_B)));
            let cell = (f32::from(window.rem_size()) * (IMAGE_CHECK_CELL / 16.)).max(4.);
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let cols = (w / cell).ceil() as usize;
            let rows = (h / cell).ceil() as usize;
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            for r in 0..rows {
                let y = oy + r as f32 * cell;
                let ch = (oy + h - y).min(cell);
                if ch <= 0. {
                    break;
                }
                for c in (r % 2..cols).step_by(2) {
                    let x = ox + c as f32 * cell;
                    let cw = (ox + w - x).min(cell);
                    if cw <= 0. {
                        break;
                    }
                    window.paint_quad(fill(
                        Bounds::new(point(px(x), px(y)), size(px(cw), px(ch))),
                        color(IMAGE_CHECK_A),
                    ));
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full();

    let stage = div()
        .flex_1()
        .min_h_0()
        .relative()
        .overflow_hidden()
        .child(checker)
        .child(
            div()
                .absolute()
                .inset_0()
                .p(u(14.))
                .flex()
                .items_center()
                .justify_center()
                .child(content),
        );

    let replace = div()
        .id(("img-replace", id))
        .debug_selector(move || format!("img-replace-{id}"))
        .flex_none()
        .px(u(10.))
        .py(u(4.))
        .rounded(u(7.))
        .bg(color(IMAGE_BAR_BTN))
        .hover(|s| s.bg(color(IMAGE_BAR_BTN_HOVER)))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_replace(w, cx);
        })
        .child(text_w(12., TEXT, FontWeight::MEDIUM).child("Replace"));

    let bar = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(10.))
        .pl(u(14.))
        .pr(u(10.))
        .py(u(8.))
        .border_t_1()
        .border_color(color(WINDOW_HAIRLINE))
        .child(
            mono(12., IMAGE_BAR_TEXT)
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .text_ellipsis()
                .child(label),
        )
        .child(replace);

    div().size_full().flex().flex_col().child(stage).child(bar)
}
