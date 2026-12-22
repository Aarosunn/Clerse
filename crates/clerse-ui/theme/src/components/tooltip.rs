//! The plain text tooltip.

use super::*;
use crate::motion;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, Window, div,
};

/// A hover tooltip that shows `text` in full (a View tab's title cut by its ellipsis, a close
/// button's name).
pub fn text_tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let text = text.into();
    move |_, cx| {
        let t = text.clone();
        gpui::AppContext::new(cx, |_| TextTip(t)).into()
    }
}

/// A longer tip goes on below: on one line it could be wider than the window.
const TIP_MAX_W: f32 = 380.;

struct TextTip(SharedString);

impl gpui::Render for TextTip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let tip = div()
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
                    .max_w(u(TIP_MAX_W))
                    .whitespace_normal()
                    .debug_selector(move || format!("text-tip: {t}"))
                    .child(self.0.clone())
            });
        motion::play(tip, "text-tip-in", motion::HINT, |d, t| d.opacity(t))
    }
}
