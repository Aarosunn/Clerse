//! The reply composer: full (selected window) and compact (every other window).

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
};

/// Composer. `text_area` is a slot: pass the placeholder text in the gallery, a live text input
/// later. Build with [`Composer::full`] or [`Composer::compact`].
#[derive(IntoElement)]
pub struct Composer {
    full: bool,
    text_area: AnyElement,
    branch: SharedString,
    mode: SharedString,
    branch_selected: bool,
    meter: (usize, SharedString),
    model: SharedString,
}

impl Composer {
    /// Branch tab, text area, then mode tag, `+`, Continue/Branch, context meter, model picker, send.
    pub fn full(text_area: impl IntoElement) -> Self {
        Composer {
            full: true,
            text_area: text_area.into_any_element(),
            branch: "main".into(),
            mode: "normal".into(),
            branch_selected: false,
            meter: (1, "11.8k".into()),
            model: "Opus 5.5".into(),
        }
    }
    /// One reply box with a send button.
    pub fn compact(text_area: impl IntoElement) -> Self {
        Composer {
            full: false,
            ..Composer::full(text_area)
        }
    }
    pub fn branch(mut self, b: impl Into<SharedString>) -> Self {
        self.branch = b.into();
        self
    }
    pub fn mode(mut self, m: impl Into<SharedString>) -> Self {
        self.mode = m.into();
        self
    }
    /// `true` selects "Branch" instead of "Continue".
    pub fn branch_selected(mut self, b: bool) -> Self {
        self.branch_selected = b;
        self
    }
    /// Context meter: filled bars (of 10) and the token label.
    pub fn meter(mut self, filled: usize, label: impl Into<SharedString>) -> Self {
        self.meter = (filled, label.into());
        self
    }
    pub fn model(mut self, m: impl Into<SharedString>) -> Self {
        self.model = m.into();
        self
    }
}

fn send_button(size: f32, icon_size: f32, radius: f32) -> Div {
    div()
        .size(u(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(radius))
        .bg(color(SEGMENT_SELECTED))
        .child(icon(Icon::ArrowUp, u(icon_size), color(TEXT_SECONDARY)))
}

impl RenderOnce for Composer {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        if !self.full {
            return div()
                .w_full()
                .h(u(38.))
                .pl(u(13.))
                .pr(u(8.))
                .flex()
                .items_center()
                .justify_between()
                .rounded(u(10.))
                .bg(color(PILL))
                .text_color(color(TEXT_HINT))
                .font_family(ui_font())
                .text_size(u(12.))
                .child(self.text_area)
                .child(send_button(24., 12., 6.))
                .into_any_element();
        }
        let tab = folder_tab(26., false)
            .plain()
            .pad_left(10.)
            .pad_right(12.)
            .gap(7.5)
            .child(icon(Icon::GitBranch, u(12.), color(TEXT_HINT)))
            .child(mono(11., TEXT).child(self.branch));
        let controls = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        mono(11.5, TEXT_HINT)
                            .h(u(19.))
                            .px(u(7.))
                            .flex()
                            .items_center()
                            .rounded(u(5.))
                            .bg(color(TAG_FILL))
                            .child(self.mode),
                    )
                    .child(icon(Icon::Plus, u(16.), color(TEXT_SECONDARY)))
                    .child(segmented(
                        vec![seg_text("Continue"), seg_text("Branch")],
                        usize::from(self.branch_selected),
                        false,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .child(context_meter(self.meter.0, &self.meter.1))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .child(text(13., TEXT).child(self.model))
                            .child(icon(Icon::ChevronDown, u(12.), color(TEXT))),
                    )
                    .child(send_button(32., 16., 8.)),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(div().flex().child(tab))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(9.))
                    .px(u(14.))
                    .pt(u(14.))
                    .pb(u(10.))
                    .rounded_tr(u(14.))
                    .rounded_br(u(14.))
                    .rounded_bl(u(14.))
                    .bg(color(PILL))
                    .child(
                        div()
                            .h(u(20.))
                            .font_family(ui_font())
                            .text_size(u(14.))
                            .text_color(color(TEXT_HINT))
                            .child(self.text_area),
                    )
                    .child(controls),
            )
            .into_any_element()
    }
}
