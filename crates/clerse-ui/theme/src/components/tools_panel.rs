//! The tool panel's body (artifact `.tpanel`, `.tp-item`): a finished group of reads, searches
//! or edits as a list in the left popup; a click on a row opens that tool's output.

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
    /// Lines an edited file gained and lost, green and red where the time would be.
    pub counts: Option<(usize, usize)>,
    /// Its output is open in a View.
    pub open: bool,
}

/// The row of the x, above the list.
const BAR_H: f32 = 16.;

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type PanelHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The body of the tool panel: a slim row with the close x, then one row per tool use or edited
/// file (its kind and time or counts on the first line, its target under them). `selected` is the row last opened.
pub fn tools_list(
    rows: Vec<ToolsRow>,
    selected: Option<usize>,
    on_row: RowHandler,
    on_close: PanelHandler,
) -> Div {
    // A slim row for the x: no title, little space (`.tp-bar`). The x is taller than the row, so
    // the row lies over the list: under it, the list would take the presses on the x's lower half.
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
                .hover(|s| s.bg(color(LEFT_POPUP_X_HOVER)))
                .child(
                    icon(Icon::X, u(14.), color(TEXT_PLACEHOLDER))
                        .group_hover("tools-close", |s| s.text_color(color(TEXT))),
                )
                .tooltip(text_tip("Close all (Esc)"))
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
            .group("tools-row")
            .when(lit, |d| d.bg(color(TOOLS_ROW_PICKED)))
            .when(!lit, |d| d.hover(|s| s.bg(color(TOOLS_ROW_HOVER))))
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
                        .flex_1()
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
                    .children(
                        r.time
                            .map(|t| mono(TYPE_TOOL_PANEL * 0.95, TEXT_HINT).flex_none().child(t)),
                    ),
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
            .on_click(move |_, w, cx| on(i, w, cx))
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
