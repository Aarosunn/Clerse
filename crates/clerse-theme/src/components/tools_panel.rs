//! The tool panel's body (artifact `.tpanel`, `.tp-item`): a finished group of reads or searches
//! as a list in the left popup; a click on a row opens that tool's output.

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div,
};
use std::rc::Rc;

/// One tool use of the panel.
pub struct ToolsRow {
    /// "Read", "Search", "Edit".
    pub kind: SharedString,
    /// The path or pattern, wrapped in full.
    pub target: SharedString,
    /// How long it ran ("1.2s"), if known.
    pub time: Option<SharedString>,
}

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type PanelHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The body of the tool panel: a slim row with the close x, then one row per tool use (its kind
/// and time on the first line, its target under them). `selected` is the row last opened.
pub fn tools_list(
    rows: Vec<ToolsRow>,
    selected: Option<usize>,
    on_row: RowHandler,
    on_close: PanelHandler,
) -> Div {
    let bar = div().flex().justify_end().child(
        div()
            .id("tools-close")
            .debug_selector(|| "tools-close".to_string())
            .flex()
            .items_center()
            .justify_center()
            .size(u(22.))
            .rounded(u(5.))
            .cursor_pointer()
            .group("tools-close")
            .hover(|s| s.bg(color(LEFT_POPUP_X_HOVER)))
            .child(
                icon(Icon::X, u(14.), color(TEXT_PLACEHOLDER))
                    .group_hover("tools-close", |s| s.text_color(color(TEXT))),
            )
            .tooltip(text_tip("Close the tool panel"))
            .on_click(move |_, w, cx| on_close(w, cx)),
    );
    let list = rows.into_iter().enumerate().map(|(i, r)| {
        let on = on_row.clone();
        let lit = selected == Some(i);
        div()
            .id(("tools-row", i))
            .debug_selector(move || format!("tools-row-{i}"))
            .flex()
            .flex_col()
            .gap(u(2.))
            .px(u(10.))
            .py(u(7.))
            .rounded(u(6.))
            .cursor_pointer()
            .when(lit, |d| d.bg(color(WINDOW_RAISED)))
            .hover(|s| s.bg(color(WINDOW_RAISED)))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(10.))
                    .child(
                        mono(TYPE_TOOL_PANEL, TEXT_PROSE)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .flex_1()
                            .child(r.kind),
                    )
                    .children(
                        r.time
                            .map(|t| mono(TYPE_TOOL_PANEL * 0.95, TEXT_HINT).flex_none().child(t)),
                    ),
            )
            .child(
                mono(
                    TYPE_TOOL_PANEL * 0.95,
                    if lit { TEXT_PROSE } else { TEXT_SECONDARY },
                )
                .whitespace_normal()
                .child(r.target),
            )
            .on_click(move |_, w, cx| on(i, w, cx))
    });
    div()
        .flex()
        .flex_col()
        .gap(u(LEFT_POPUP_GAP))
        .child(bar)
        .child(super::scroll_list(
            "tools-list-thumb",
            div(),
            div()
                .id("tools-list")
                .flex()
                .flex_col()
                .gap(u(2.))
                .min_h_0()
                .overflow_y_scroll()
                .children(list),
        ))
}
