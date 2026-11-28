//! The reply composer: full (selected window) and compact (every other window).

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
};

/// Everything the full composer shows besides its text area. All fields are required: no sample
/// data lives in the component.
pub struct FullComposer {
    /// Branch named on the tab.
    pub branch: SharedString,
    /// Input mode tag ("normal", "insert").
    pub mode: SharedString,
    /// `true` selects "Branch" instead of "Continue".
    pub branch_selected: bool,
    /// Context meter: filled bars (of 10).
    pub context_filled: usize,
    /// Context meter text ("11.8k").
    pub context_label: SharedString,
    /// Model picker label.
    pub model: SharedString,
    /// Status line on the mode-tag row (live data: "streaming…", errors). `true` = error.
    pub status: Option<(SharedString, bool)>,
}

/// Composer. `text_area` is a slot: pass the placeholder text in the gallery, a live text input
/// later. Build with [`Composer::full`] or [`Composer::compact`].
#[derive(IntoElement)]
pub struct Composer {
    text_area: AnyElement,
    full: Option<FullComposer>,
    large: bool,
    side: bool,
}

impl Composer {
    /// Branch tab, text area, then mode tag, `+`, Continue/Branch, context meter, model picker, send.
    pub fn full(text_area: impl IntoElement, state: FullComposer) -> Self {
        Composer {
            text_area: text_area.into_any_element(),
            full: Some(state),
            large: false,
            side: false,
        }
    }
    /// One reply box with a send button.
    pub fn compact(text_area: impl IntoElement) -> Self {
        Composer {
            text_area: text_area.into_any_element(),
            full: None,
            large: false,
            side: false,
        }
    }
    /// Compact reply box at main-thread size: 50 px tall, body type, 32 px send (front window of
    /// a stack, canvas-2).
    /// Reply box of a Reader side chat (reading-1 "Ask on the side"): 42 px, 13.3 px text, 28 px send.
    pub fn side(mut self) -> Self {
        self.side = true;
        self
    }
    pub fn large(mut self) -> Self {
        self.large = true;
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
        .child(icon(Icon::ArrowUp, u(icon_size), color(TEXT_HINT)))
}

impl RenderOnce for Composer {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Some(st) = self.full else {
            let (h, pl, size, send) = if self.side {
                (42., 12., 13.3, (28., 14., 8.))
            } else if self.large {
                (50., 16., TYPE_BODY, (32., 16., 8.))
            } else {
                (38., 13., TYPE_SMALL_WINDOW, (24., 12., 6.))
            };
            return div()
                .w_full()
                .h(u(h))
                .pl(u(pl))
                .pr(u(9.))
                .flex()
                .items_center()
                .justify_between()
                .rounded(u(10.))
                .bg(color(PILL))
                .text_color(color(TEXT_HINT))
                .font_family(ui_font())
                .text_size(u(size))
                .child(self.text_area)
                .child(send_button(send.0, send.1, send.2))
                .into_any_element();
        };
        let tab = folder_tab(26., false)
            .plain()
            .pad_left(10.)
            .pad_right(22.)
            .gap(7.5)
            .child(icon(Icon::GitBranch, u(12.), color(TEXT_HINT)))
            .child(mono(TYPE_KEYCAP, TEXT).child(st.branch));
        // One flat row: the gaps are shrinkable spacers, so a narrow window (canvas-3) tightens
        // them instead of pushing the send button out of the composer.
        let gap = |w: f32| div().flex_basis(u(w)).flex_shrink().min_w_0();
        let controls = div()
            .flex()
            .items_center()
            .mr(u(-4.5))
            .min_w_0()
            .child(
                mono(TYPE_KEYCAP + 0.5, TEXT_SECONDARY)
                    .flex_none()
                    .h(u(19.))
                    .px(u(7.))
                    .flex()
                    .items_center()
                    .rounded(u(5.))
                    .bg(color(TAG_FILL))
                    .child(st.mode),
            )
            .child(gap(10.))
            .child(icon(Icon::Plus, u(16.), color(TEXT_SECONDARY)).flex_none())
            .child(gap(10.))
            .child(div().flex_none().child(segmented(
                vec![seg_text("Continue"), seg_text("Branch")],
                usize::from(st.branch_selected),
                false,
            )))
            .child(div().flex_1().min_w_0())
            .child(
                div()
                    .flex_none()
                    .child(context_meter(st.context_filled, &st.context_label)),
            )
            .child(gap(12.))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(text(TYPE_LABEL, TEXT).child(st.model))
                    .child(icon(Icon::ChevronDown, u(12.), color(TEXT))),
            )
            .child(gap(12.))
            .child(send_button(32., 16., 8.));
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(tab)
                    .children(st.status.map(|(s, err)| {
                        // Right of the branch tab: the controls row has no room in a 510 px window.
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(u(12.))
                            .pr(u(4.))
                            .flex()
                            .justify_end()
                            .items_center()
                            .gap(u(6.))
                            .children(
                                err.then(|| text(TYPE_META, DANGER).flex_none().child("error")),
                            )
                            .child(
                                text(TYPE_META, TEXT_HINT)
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(s),
                            )
                    })),
            )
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
                            .text_size(u(TYPE_BODY))
                            .text_color(color(TEXT_HINT))
                            .child(self.text_area),
                    )
                    .child(controls),
            )
            .into_any_element()
    }
}
