use super::*;
use crate::icons::{Icon, icon};
use crate::shapes::TabGeom;
use gpui::{
    ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

fn folded_pad_right(h: f32) -> f32 {
    f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h - 7.
}

pub fn minimised_view(lead: TabLead, title: &str, meta: &str, on_restore: ClickHandler) -> Div {
    let tab_h = FOLD_TAB;
    let btn = |name: &'static str, i: Icon| {
        div()
            .id(name)
            .debug_selector(move || name.to_string())
            .flex_none()
            .cursor_pointer()
            .p(u(4.))
            .rounded(u(4.))
            .hover(|s| s.bg(color(ATTACH_OPEN)))
            .child(icon(i, u(14.), color(TEXT_HINT)))
    };
    div()
        .h(u(tab_h))
        .w_full()
        .flex()
        .items_center()
        .gap(u(2.))
        .child({
            let f = on_restore.clone();
            div()
                .id("min-tab")
                .group(TAB_GROUP)
                .cursor_pointer()
                .min_w_0()
                .overflow_hidden()
                .on_click(move |e, w, cx| f(e, w, cx))
                .child(
                    folder_tab(tab_h, false)
                        .viewer(true)
                        .pad_right(folded_pad_right(tab_h))
                        .pad_left(if matches!(lead, TabLead::Icon(_)) {
                            19.
                        } else {
                            17.
                        })
                        .gap(if matches!(lead, TabLead::Icon(_)) {
                            7.
                        } else {
                            9.
                        })
                        .children(tab_label_with(
                            false,
                            lead,
                            (title, title_text(TYPE_LABEL, title).into_any_element()),
                            Some(meta),
                            None,
                            false,
                        )),
                )
        })
        .child(btn("min-restore", Icon::Plus).on_click(move |e, w, cx| on_restore(e, w, cx)))
}

pub fn section_fill() -> Div {
    div()
        .flex_1()
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A))
        .p(u(14.))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub label: SharedString,
    pub count: Option<u32>,
    pub size: (f32, f32),
}

pub fn lane(id: impl Into<ElementId>, lane: Lane) -> gpui::Kept<Lane> {
    gpui::kept(id, px(lane.size.0), lane, |lane, _, _| {
        let head = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .h(u(17.))
            .mb(u(9.))
            .px(u(6.))
            .child(text(TYPE_LABEL + 0.5, TEXT_SECONDARY).child(lane.label.clone()))
            .children(
                (lane.count)
                    .map(|n| mono(TYPE_META, TEXT_FAINT).child(SharedString::from(n.to_string()))),
            );
        (div().w(u(lane.size.0)).h(u(lane.size.1)))
            .flex()
            .flex_col()
            .child(head)
            .child(section_fill())
            .into_any_element()
    })
}
