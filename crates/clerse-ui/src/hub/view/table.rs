//! Home's canvas list (hub-spec 3, menu.js `tableHead` / `wsRow`): column names, day group
//! headers, rows, and the empty state under the names.
use super::{RowDrag, Tx};
use crate::canvas::fit::{ColFit, hub_columns};
use crate::chat::items::dot_state;
use crate::hub::live::Click;
use crate::hub::model::{Cell, Empty, WsRow, WsTable};
use clerse_theme::Icon;
use clerse_theme::components::{self as ui, ButtonKind, RowLook};
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div,
};

/// The row's look: the cursor (quiet while the sidebar has the keys), marked, cut.
fn look(r: &WsRow, quiet: bool) -> RowLook {
    RowLook {
        cursor: r.cursor,
        quiet: r.cursor && quiet,
        marked: r.marked,
        cut: r.cut,
    }
}

fn cell(c: &Cell) -> ui::Cell {
    match c {
        Cell::Text(t) => ui::cell_text(t.clone()),
        Cell::Mono(t) => ui::cell_mono(t.clone()),
        Cell::Status(d, t) => ui::cell_status(dot_state(*d), t.clone()),
        Cell::TwoLine(a, b) => ui::cell_two_line(a.clone(), b.clone()),
        Cell::Empty => ui::Cell::Empty,
    }
}

/// What the ghost of a drag from row `r` says: the canvas's name, or how many canvases go when
/// `r` is one of several picked.
fn ghost_label(r: &WsRow, picked: usize) -> String {
    if r.marked && picked > 1 {
        format!("{picked} canvases")
    } else {
        r.name.clone()
    }
}

/// The list for a table `w` wide: columns shrink, then hide, so cells never overlap
/// (`fit::hub_columns`). With `tx`, a row click moves the cursor there or, on the cursor row,
/// opens it; the empty state's button starts a new canvas.
pub fn ws_table(t: &WsTable, empty: Option<&Empty>, w: f32, tx: Option<&Tx>) -> AnyElement {
    let fits = hub_columns(w, t.collection);
    let shown = |i: usize| fits.get(i).is_some_and(|f| *f != ColFit::Hidden);
    let cols: Vec<ui::Column> = t
        .columns
        .iter()
        .enumerate()
        .filter(|(i, _)| shown(*i))
        .map(|(i, c)| {
            let mut col = ui::column(c.name.clone());
            col.width = match fits.get(i) {
                Some(ColFit::Fixed(w)) => Some(*w),
                _ => None,
            };
            if i == 0 {
                col = col.strong();
            }
            col
        })
        .collect();
    let mut out = div()
        .flex()
        .flex_col()
        .child(ui::hub_head(&cols).debug_selector(|| "ws-head".into()));
    if let Some(e) = empty {
        let button = e.new_canvas.as_ref().map(|label| {
            let b = ui::button(label.clone(), ButtonKind::Primary)
                .icon(Icon::Plus)
                .icon_size(14.);
            let b = match tx {
                Some(tx) => b.on_click("hub-new-canvas", tx.on(Click::New)),
                None => b,
            };
            div()
                .debug_selector(|| "hub-new-canvas".into())
                .child(b)
                .into_any_element()
        });
        out = out.child(
            ui::hub_empty(&e.message, e.sub.as_deref(), button)
                .debug_selector(|| "ws-empty".into()),
        );
    }
    let mut index = 0;
    for (gi, g) in t.groups.iter().enumerate() {
        if let Some((label, n)) = &g.header {
            out = out.child(
                ui::menu_group_header(label, *n).debug_selector(move || format!("ws-group-{gi}")),
            );
        }
        for r in &g.rows {
            let cells: Vec<ui::Cell> = std::iter::once(ui::cell_text(r.name.clone()))
                .chain(r.cells().iter().map(cell))
                .enumerate()
                .filter(|(i, _)| shown(*i))
                .map(|(_, c)| c)
                .collect();
            let row = ui::hub_row(look(r, t.quiet), Icon::AgentClaude, &cols, cells);
            out = match tx {
                Some(tx) => {
                    let hit = ui::hit(("ws-row", index)).on_click(tx.on(Click::Row(index)));
                    // A press that moves starts a drag instead of the click (gpui's threshold).
                    let hit = if t.draggable {
                        let from = tx.clone();
                        let label = ghost_label(r, t.picked).into();
                        hit.on_drag(RowDrag(label), move |d, at, w, cx| {
                            from.drag_started(index, d, at, w, cx)
                        })
                    } else {
                        hit
                    };
                    out.child(
                        div()
                            .w_full()
                            .flex_none()
                            .debug_selector(move || format!("ws-row-{index}"))
                            .child(hit.child(row)),
                    )
                }
                None => out.child(row),
            };
            index += 1;
        }
    }
    out.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cursor: bool, marked: bool) -> WsRow {
        WsRow {
            name: "a".into(),
            collection: "Inbox".into(),
            threads: 1,
            last_active: "now".into(),
            status: None,
            marked,
            cut: false,
            cursor,
        }
    }

    #[test]
    fn the_ghost_names_the_canvas_or_counts_the_picked_ones_it_takes() {
        assert_eq!(ghost_label(&row(false, false), 3), "a");
        assert_eq!(ghost_label(&row(false, true), 1), "a");
        assert_eq!(ghost_label(&row(true, true), 3), "3 canvases");
    }

    /// menu.css `.sbfoc .cm-tr.cur`: while the sidebar has the keyboard the list's cursor row
    /// turns the grey pill (cursor text kept), not the accent; other rows keep their look.
    #[test]
    fn the_cursor_row_goes_quiet_while_the_sidebar_has_the_keys() {
        assert!(!look(&row(true, false), false).quiet);
        assert!(look(&row(true, false), true).quiet);
        let marked = look(&row(false, true), true);
        assert!(marked.marked && !marked.quiet && !marked.cursor);
        assert_eq!(look(&row(false, false), true), RowLook::default());
    }
}
