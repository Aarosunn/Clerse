//! Home's workspace table.
use super::Tx;
use crate::canvas::fit::{ColFit, table_columns};
use crate::chat::items::dot_state;
use crate::hub::live::{Click, UiAction};
use crate::hub::model::{Cell, WsRow, WsTable};
use clerse_theme::Icon;
use clerse_theme::components::{self as ui, RowKind};
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div,
};
use std::rc::Rc;

/// Name column width; the others follow the mockup's x positions (menu-1). None: the flexible
/// last column.
const WIDTHS: [Option<f32>; 5] = [Some(236.), Some(124.), Some(78.), Some(115.), None];
/// Narrowest each column gets before columns start to hide.
const MIN: [f32; 5] = [140., 90., 50., 84., 96.];
/// Hide order on a narrow table: chats, collection, status, last active; the name stays.
const DROP: [usize; 4] = [2, 1, 4, 3];
/// Row padding (14 + 14) and the agent mark (16); a checkbox adds 16 + 4 + a 12 gap.
const LEAD: f32 = 44.;
const CHECKBOX_LEAD: f32 = 32.;
const GAP: f32 = 12.;

/// The row's look: the cursor is the accent, or the grey pill while `quiet` (the sidebar has the
/// keyboard: menu.css `.sbfoc .cm-tr.cur`).
fn row_kind(r: &WsRow, quiet: bool) -> RowKind {
    match (r.cursor, quiet) {
        (true, false) => RowKind::Cursor,
        (true, true) => RowKind::Current,
        _ if r.marked => RowKind::Marked,
        _ => RowKind::Plain,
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

/// `w`: the table's width. Columns shrink, then hide, so cells never overlap (`fit::table_columns`).
/// With `tx`, rows move the cursor / open on click and the column names sort.
pub fn ws_table(t: &WsTable, checkbox: bool, w: f32, tx: Option<&Tx>) -> AnyElement {
    let n = t.columns.len();
    let design: Vec<Option<f32>> = (0..n)
        .map(|i| {
            let w = WIDTHS.get(i).copied().flatten();
            // The checkbox column pushes the name 44 px right; later columns stay put.
            if i == 0 && checkbox {
                w.map(|w| w - 44.)
            } else {
                w
            }
        })
        .collect();
    let min: Vec<f32> = (0..n).map(|i| MIN.get(i).copied().unwrap_or(90.)).collect();
    let drop: Vec<usize> = DROP.iter().copied().filter(|&i| i < n).collect();
    let lead = LEAD + if checkbox { CHECKBOX_LEAD } else { 0. };
    let fits = table_columns(w, &design, &min, &drop, lead, GAP);
    let shown = |i: usize| fits.get(i) != Some(&ColFit::Hidden);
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
    // The sorted column's index among the shown ones (none when it hid).
    let sorted = shown(t.sorted).then(|| (0..t.sorted).filter(|&i| shown(i)).count());
    // Header cell -> column of the full list (hidden columns are skipped).
    let full: Vec<usize> = (0..n).filter(|&i| shown(i)).collect();
    let on_sort = tx.map(|tx| {
        let tx = tx.clone();
        Rc::new(move |i: usize, w: &mut gpui::Window, cx: &mut gpui::App| {
            if let Some(&col) = full.get(i) {
                tx.send(Click::Ui(UiAction::Sort(col)), w, cx);
            }
        }) as ui::SortFn
    });
    let mut out = div()
        .flex()
        .flex_col()
        .child(ui::ws_table_header_sort(
            &cols,
            checkbox,
            sorted.map(|i| (i, t.asc)),
            on_sort,
        ))
        .child(div().h(gpui::px(3.)));
    let mut index = 0;
    for g in &t.groups {
        if let Some((label, n)) = &g.header {
            out = out.child(ui::menu_group_header(label, *n));
        }
        for r in &g.rows {
            let kind = row_kind(r, t.quiet);
            let mut cells = vec![ui::cell_text(r.name.clone())];
            cells.extend(r.cells().iter().map(cell));
            let cells: Vec<ui::Cell> = cells
                .into_iter()
                .enumerate()
                .filter(|(i, _)| shown(*i))
                .map(|(_, c)| c)
                .collect();
            let row = ui::ws_table_row(
                kind,
                checkbox.then_some(r.marked),
                Some(Icon::agent(&r.agent)),
                &cols,
                cells,
            );
            out = match tx {
                Some(tx) => out.child(
                    div()
                        .w_full()
                        .flex_none()
                        .debug_selector(move || format!("ws-row-{index}"))
                        .child(
                            ui::hit(("ws-row", index))
                                .on_click(tx.on(Click::Row(index)))
                                .child(row),
                        ),
                ),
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
            agent: "claude".into(),
            last_active: "now".into(),
            status: None,
            marked,
            cursor,
        }
    }

    /// menu.css `.sbfoc .cm-tr.cur`: while the sidebar has the keyboard the list's cursor row
    /// turns the grey pill (cursor text kept), not the accent.
    #[test]
    fn the_cursor_row_goes_quiet_while_the_sidebar_has_the_keys() {
        assert_eq!(row_kind(&row(true, false), false), RowKind::Cursor);
        assert_eq!(row_kind(&row(true, true), true), RowKind::Current);
        assert_eq!(row_kind(&row(false, true), true), RowKind::Marked);
        assert_eq!(row_kind(&row(false, false), true), RowKind::Plain);
    }
}
