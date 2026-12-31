use super::*;
use crate::motion;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, Pixels, Point, SharedString, Styled,
    Window, div,
};

pub fn text_tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let text = text.into();
    move |_, cx| {
        let t = text.clone();
        gpui::AppContext::new(cx, |_| TextTip {
            text: t,
            clear_of_answers_from: None,
        })
        .into()
    }
}

pub(super) fn text_tip_clear_of_answers(
    text: SharedString,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    move |window, cx| {
        let tip = TextTip {
            text: text.clone(),
            clear_of_answers_from: Some(window.mouse_position()),
        };
        gpui::AppContext::new(cx, |_| tip).into()
    }
}

pub(super) const TIP_MAX_W: f32 = 380.;
const TIP_PAD_X: f32 = 8.;

struct TextTip {
    text: SharedString,
    clear_of_answers_from: Option<Point<Pixels>>,
}

impl gpui::Render for TextTip {
    fn render(&mut self, window: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let rem = window.rem_size();
        let room = window.viewport_size().width - u(TIP_PAD_X).to_pixels(rem) * 2. - gpui::px(2.);
        let max_w = u(TIP_MAX_W).to_pixels(rem).min(room);
        let tip = div()
            .debug_selector(|| "text-tip".to_string())
            .px(u(TIP_PAD_X))
            .py(u(4.))
            .rounded(u(6.))
            .bg(color(WINDOW_RAISED))
            .border_1()
            .border_color(color(WINDOW_HAIRLINE))
            .child({
                let t = self.text.clone();
                text(TYPE_LABEL, TEXT)
                    .max_w(max_w)
                    .whitespace_normal()
                    .debug_selector(move || format!("text-tip: {t}"))
                    .child(self.text.clone())
            });
        let tip = motion::play(tip, "text-tip-in", motion::HINT, gpui::Styled::opacity);
        clear_of_answers(self.clear_of_answers_from, tip)
    }
}
