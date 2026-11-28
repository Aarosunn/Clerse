//! The workspace table shared by Home and Organize.
use crate::menu::{Cell, WsTable};
use crate::views::window::dot_state;
use clerse_theme::Icon;
use clerse_theme::components::{self as ui, RowKind};
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div};

/// Name column width; the others follow the mockup's x positions (menu-1).
const WIDTHS: [Option<f32>; 6] = [
    Some(236.),
    Some(124.),
    Some(78.),
    Some(124.),
    Some(115.),
    None,
];

fn cell(c: &Cell) -> ui::Cell {
    match c {
        Cell::Text(t) => ui::cell_text(t.clone()),
        Cell::Mono(t) => ui::cell_mono(t.clone()),
        Cell::Status(d, t) => ui::cell_status(dot_state(*d), t.clone()),
        Cell::TwoLine(a, b) => ui::cell_two_line(a.clone(), b.clone()),
        Cell::Empty => ui::Cell::Empty,
    }
}

pub fn ws_table(t: &WsTable, checkbox: bool) -> AnyElement {
    let cols: Vec<ui::Column> = t
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut col = ui::column(c.name.clone());
            col.width = WIDTHS.get(i).copied().flatten();
            if i == 0 && checkbox {
                // The checkbox column pushes the name 44 px right; later columns stay put.
                col.width = col.width.map(|w| w - 44.);
            }
            if i == 0 {
                col = col.strong();
            }
            col
        })
        .collect();
    let mut out = div()
        .flex()
        .flex_col()
        .child(ui::ws_table_header(&cols, checkbox, Some(t.sorted)))
        .child(div().h(gpui::px(3.)));
    for g in &t.groups {
        if let Some((label, n)) = &g.header {
            out = out.child(ui::menu_group_header(label, *n));
        }
        for r in &g.rows {
            let kind = if r.cursor {
                RowKind::Cursor
            } else if r.marked {
                RowKind::Marked
            } else {
                RowKind::Plain
            };
            let mut cells = vec![ui::cell_text(r.name.clone())];
            cells.extend(r.cells().iter().map(cell));
            out = out.child(ui::ws_table_row(
                kind,
                checkbox.then_some(r.marked),
                Some(Icon::FolderClosed),
                &cols,
                cells,
            ));
        }
    }
    out.into_any_element()
}
