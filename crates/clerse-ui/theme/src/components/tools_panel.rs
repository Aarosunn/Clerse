use super::*;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div,
};
use std::rc::Rc;

pub struct ToolsRow {
    pub call: usize,
    pub kind: SharedString,
    pub target: SharedString,
    pub note: Option<SharedString>,
    pub counts: Option<(usize, usize)>,
    pub open: bool,
}

const BAR_H: f32 = 16.;

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type PanelHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub fn tools_list(
    rows: Vec<ToolsRow>,
    selected: Option<usize>,
    agent: AgentLook,
    on_row: RowHandler,
    on_close: PanelHandler,
) -> Div {
    let bar = div()
        .absolute()
        .top_0()
        .right_0()
        .flex()
        .h(u(BAR_H))
        .pt(u(5.))
        .pr(u(6.))
        .child(
            div()
                .id("tools-close")
                .debug_selector(|| "tools-close".to_string())
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(u(22.))
                .rounded(u(5.))
                .cursor_pointer()
                .group("tools-close")
                .hover(move |s| s.bg(color(agent.grey(LEFT_POPUP_X_HOVER))))
                .child(close_x(TEXT_PLACEHOLDER, "tools-close"))
                .tooltip(text_tip("Close all (Esc)"))
                .on_click(move |_, w, cx| on_close(w, cx)),
        );
    let list = rows.into_iter().enumerate().map(|(i, r)| {
        let on = on_row.clone();
        let (call, lit) = (r.call, selected == Some(i));
        div()
            .id(("tools-row", call))
            .debug_selector(move || format!("tools-row-{i}"))
            .flex()
            .flex_col()
            .gap(u(2.))
            .px(u(10.))
            .py(u(7.))
            .rounded(u(6.))
            .cursor_pointer()
            .group("tools-row")
            .when(lit, |d| d.bg(color(agent.grey(TOOLS_ROW_PICKED))))
            .when(!lit, |d| {
                d.hover(move |s| s.bg(color(agent.grey(TOOLS_ROW_HOVER))))
            })
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(10.))
                    .child(
                        mono(
                            TYPE_TOOL_PANEL,
                            if r.open { ACCENT_TEXT } else { TEXT_PROSE },
                        )
                        .font_weight(WEIGHT_SEMIBOLD)
                        .flex_grow_1()
                        .flex_shrink_0()
                        .child(r.kind),
                    )
                    .children(r.counts.map(|(add, del)| {
                        let n = |c, t: String| mono(TYPE_TOOL_PANEL * 0.95, c).child(t);
                        div()
                            .flex()
                            .flex_none()
                            .gap(u(6.))
                            .child(n(SUCCESS, format!("+{add}")))
                            .child(n(DANGER, format!("\u{2212}{del}")))
                    }))
                    .children(r.note.map(|note| {
                        mono(TYPE_TOOL_PANEL * 0.95, TEXT_HINT)
                            .debug_selector(move || format!("tools-note-{i}"))
                            .min_w_0()
                            .truncate()
                            .child(note)
                    })),
            )
            .child(
                mono(
                    TYPE_TOOL_PANEL_TARGET,
                    if lit { CODE_TEXT } else { TEXT_PLACEHOLDER },
                )
                .line_height(gpui::relative(1.4))
                .whitespace_normal()
                .group_hover("tools-row", |s| s.text_color(color(CODE_TEXT)))
                .child(r.target),
            )
            .on_click(move |_, w, cx| on(call, w, cx))
    });
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .pt(u(BAR_H))
        .child(super::scroll_list(
            "tools-list-thumb",
            div(),
            div()
                .id("tools-list")
                .flex()
                .flex_col()
                .gap(u(2.))
                .p(u(10.))
                .min_h_0()
                .overflow_y_scroll()
                .children(list),
        ))
        .child(bar)
}
