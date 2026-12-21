//! Image View tab (`.tv-img` checkerboard + `.tv-bar` metadata bar and Replace button,
//! `docs/artifact/index.html:748-753`).

use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, BoxShadow, Corners, DevicePixels, Div, FontWeight, MouseButton,
    ObjectFit, ParentElement, Pixels, SharedString, Styled, Window, canvas, div, fill, point,
    prelude::*, px, size,
};

use super::{mono, text_w};
use crate::tokens::*;

/// Callback for the image tab's Replace button.
pub type OnReplace = Rc<dyn Fn(&mut Window, &mut App)>;

/// Whether the checker cell at (`row`, `col`) is the lighter colour `A`. The CSS conic gradient
/// `repeating-conic-gradient(A 0 25%, B 0 50%)` over a 16 px tile paints B in the top-left
/// quarter, so the cell at the origin is B.
fn checker_is_a(row: usize, col: usize) -> bool {
    (row + col) % 2 == 1
}

/// Where the picture of `natural` size (`W`, `H`, design px at `k` px each) lands in `area`:
/// aspect kept, whole picture, centred, and never larger than it is (CSS `max-width: 100%`).
fn picture_bounds(area: Bounds<Pixels>, natural: (u32, u32), k: f32) -> Bounds<Pixels> {
    let dim = |n: u32| DevicePixels(i32::try_from(n).unwrap_or(i32::MAX));
    let cap = size(px(natural.0 as f32 * k), px(natural.1 as f32 * k));
    let within = size(
        area.size.width.min(cap.width),
        area.size.height.min(cap.height),
    );
    let room = Bounds::new(
        point(
            area.origin.x + (area.size.width - within.width) / 2.,
            area.origin.y + (area.size.height - within.height) / 2.,
        ),
        within,
    );
    ObjectFit::Contain.get_bounds(room, size(dim(natural.0), dim(natural.1)))
}

/// Image View body: `.tv-img` checkerboard backdrop around `content` (with 14 px padding) and
/// `.tv-bar` footer showing `label` (`name · W×H`) and a `Replace` button. `natural` is the
/// picture's pixel size: the picture's drop shadow (`.tv-img img`) follows its fitted edges.
pub fn image_view(
    id: usize,
    content: AnyElement,
    natural: Option<(u32, u32)>,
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
                for c in (0..cols).filter(|&c| checker_is_a(r, c)) {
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

    // Behind the picture, on the area it is fitted into (the picture rounds its own corners).
    let shadow = canvas(
        |_, _, _| (),
        move |area: Bounds<Pixels>, (), window: &mut Window, _| {
            let Some(natural) = natural else { return };
            let rem = window.rem_size();
            window.paint_shadows(
                picture_bounds(area, natural, f32::from(rem) / 16.),
                Corners::all(u(4.).to_pixels(rem)),
                &[picture_shadow(rem)],
            );
        },
    )
    .size_full();

    let stage = div()
        .flex_1()
        .min_h_0()
        .relative()
        .overflow_hidden()
        .child(checker)
        .child(div().absolute().inset_0().p(u(14.)).child(shadow))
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

/// The picture's drop shadow (artifact `.tv-img img`: `0 4px 14px`), in design px that scale
/// with the window's zoom like its corners.
fn picture_shadow(rem: Pixels) -> BoxShadow {
    BoxShadow {
        color: color_a(IMAGE_SHADOW_A),
        offset: point(px(0.), u(4.).to_pixels(rem)),
        blur_radius: u(14.).to_pixels(rem),
        spread_radius: px(0.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R-C3: at 72% zoom the shadow shrinks with the picture.
    #[test]
    fn the_shadow_scales_with_the_zoom() {
        let s = picture_shadow(px(16. * 0.72));
        assert!((f32::from(s.offset.y) - 4. * 0.72).abs() < 1e-4);
        assert!((f32::from(s.blur_radius) - 14. * 0.72).abs() < 1e-4);
    }

    #[test]
    fn the_checker_starts_with_the_darker_cell_like_the_css_gradient() {
        assert!(!checker_is_a(0, 0), "top-left quarter is B");
        assert!(checker_is_a(0, 1));
        assert!(checker_is_a(1, 0));
        assert!(!checker_is_a(1, 1));
    }

    #[test]
    fn the_shadow_follows_the_fitted_picture_not_the_area() {
        let area = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.)));
        let fitted = picture_bounds(area, (50, 100), 1.);
        assert_eq!(fitted.size, size(px(50.), px(100.)));
        assert_eq!(fitted.origin, point(px(75.), px(0.)));
    }

    #[test]
    fn a_small_picture_keeps_its_size() {
        let area = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.)));
        let fitted = picture_bounds(area, (20, 10), 2.);
        assert_eq!(fitted.size, size(px(40.), px(20.)));
        assert_eq!(fitted.origin, point(px(80.), px(40.)));
    }
}
