use super::folding;
use super::sh;
use clerse_theme::components::*;
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon};
use gpui::{
    InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString, Styled, canvas, div,
    relative,
};
use std::{cell::Cell, rc::Rc};

#[derive(IntoElement)]
pub(super) struct Why {
    pub of: String,
    pub lines: Vec<String>,
    pub refused: bool,
}

impl RenderOnce for Why {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let id = |part: &str| SharedString::from(format!("settings-why-{part}-{}", self.of));
        let kept = window.use_keyed_state(id("kept"), cx, |_, _| {
            (Vec::<String>::new(), false, Rc::new(Cell::new(0.)))
        });
        let open = !self.lines.is_empty();
        let (lines, refused, height) = kept.update(cx, |(lines, refused, height), _| {
            if open {
                (*lines, *refused) = (self.lines.clone(), self.refused);
            }
            (lines.clone(), *refused, height.clone())
        });
        let ids = [id("fold"), id("fade")];
        folding(ids, open, height.get(), window, cx, |_| {
            let colour = if refused { DANGER } else { TEXT_SECONDARY };
            let glyph = if refused { DANGER } else { TEXT_HINT };
            let measure = canvas(
                move |bounds, window, _| {
                    let rem = f32::from(window.rem_size());
                    let now = f32::from(bounds.size.height) * 16. / rem;
                    if height.replace(now) != now {
                        window.request_animation_frame();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full();
            div()
                .relative()
                .flex()
                .flex_col()
                .children(lines.iter().enumerate().map(|(i, line)| {
                    let of = self.of.clone();
                    div()
                        .pt(u(5.))
                        .flex()
                        .gap(u(7.))
                        .debug_selector(move || format!("settings-why-{of}-{i}"))
                        .child(div().flex_none().mt(u(2.5)).child(icon(
                            Icon::CircleAlert,
                            u(12.),
                            color(glyph),
                        )))
                        .child(
                            text(TYPE_SETTING_DESC, colour)
                                .flex_1()
                                .min_w_0()
                                .line_height(relative(1.35))
                                .whitespace_normal()
                                .child(sh(line)),
                        )
                }))
                .child(measure)
        })
    }
}
