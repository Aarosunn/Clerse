//! The plain text tooltip.

use super::*;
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
