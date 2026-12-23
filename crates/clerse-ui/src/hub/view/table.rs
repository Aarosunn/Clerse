//! Home's canvas list (menu.js `tableHead` / `wsRow`): column names, day group
//! headers, rows, and the empty state under the names.
use super::{RowDrag, Tx};
use crate::canvas::fit::{ColFit, hub_columns};
use crate::chat::items::dot_state;
use crate::derive::agent_look;
use crate::hub::live::Click;
use crate::hub::model::{Cell, Empty, WsRow, WsTable};
use clerse_theme::Icon;
use clerse_theme::components::{self as ui, ButtonKind, RowLook};
use gpui::{
    AnyElement, Bounds, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle,
    StatefulInteractiveElement, Styled, canvas, div, point, px,
};
use std::{cell::RefCell, rc::Rc};

/// The room left beyond the cursor row when the list scrolls to it (menu.js `render`).
const REVEAL_MARGIN: f32 = 12.;

/// The canvas list's scroll, and the cursor row (its canvas) it last brought into view: the list
/// moves when the cursor goes to another canvas, and otherwise stays where the wheel left it, also
/// when that canvas gets another place in the list.
#[derive(Clone, Default)]
pub struct Follow {
    pub scroll: ScrollHandle,
    seen: Rc<RefCell<Option<String>>>,
}

/// How far to move the list's offset (negative: further down) so a row spanning `row` sits inside
/// `view`, with [`REVEAL_MARGIN`] to spare; 0 when it already does. Both are (top, bottom).
fn reveal(row: (f32, f32), view: (f32, f32)) -> f32 {
    if row.1 > view.1 {
        view.1 - row.1 - REVEAL_MARGIN
    } else if row.0 < view.0 {
        view.0 - row.0 + REVEAL_MARGIN
    } else {
        0.
    }
}

impl Follow {
    /// Laid over the cursor row, which is of `what`: when the cursor comes to where the list cannot
    /// show it, the list scrolls there.
    pub(super) fn mark(&self, what: String) -> impl IntoElement + use<> {
        self.reveals(what, false)
    }

    /// [`Self::mark`] over a form that is typed in: also brought back when the window's size changes.
    pub(super) fn hold(&self, shows: String) -> impl IntoElement + use<> {
        self.reveals(shows, true)
    }

    fn reveals(&self, shows: String, sized: bool) -> impl IntoElement + use<> {
        let me = self.clone();
        canvas(
            move |row: Bounds<Pixels>, window, _| {
                let view = me.scroll.bounds();
                let key = match sized {
                    true => format!("{shows} {:?}", view.size),
                    false => shows,
                };
                if me.seen.borrow().as_ref() == Some(&key) {
                    return;
                }
                *me.seen.borrow_mut() = Some(key);
                let edges = |b: Bounds<Pixels>| (f32::from(b.top()), f32::from(b.bottom()));
                let by = reveal(edges(row), edges(view));
                if by != 0. {
                    let at = me.scroll.offset();
                    me.scroll.set_offset(point(at.x, at.y + px(by)));
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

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

/// The button of an empty list or of the notice above a full one.
pub(super) fn button_of(e: &Empty, tx: Option<&Tx>) -> Option<AnyElement> {
    let (label, icon, id, click) = match (&e.new_canvas, &e.restart) {
        (Some(label), _) => (label, Icon::Plus, "hub-new-canvas", Click::New),
        (None, Some(label)) => (label, Icon::RotateCw, "hub-restart", Click::RestartDaemon),
        (None, None) => return None,
    };
    let b = ui::button(label.clone(), ButtonKind::Primary)
        .icon(icon)
        .icon_size(14.);
    let b = match tx {
        Some(tx) => b.on_click(id, tx.on(click)),
        None => b,
    };
    let named = div().debug_selector(move || id.into()).child(b);
    Some(named.into_any_element())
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
        out = out.child(
            ui::hub_empty(&e.message, e.sub.as_deref(), button_of(e, tx))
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
            let others = (r.cursor && !r.others.is_empty())
                .then(|| ui::agents_pill(r.others.iter().map(|&d| agent_look(d)).collect()));
            let lead = agent_look(r.agent).icon();
            let row = ui::hub_row(look(r, t.quiet), lead, others, &cols, cells);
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
                            .relative()
                            .debug_selector(move || format!("ws-row-{index}"))
                            .children(r.cursor.then(|| tx.follow.mark(format!("canvas {}", r.id))))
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
            id: 0,
            name: "a".into(),
            agent: Default::default(),
            others: vec![],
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
    fn a_row_past_either_edge_is_brought_in_with_room_to_spare() {
        assert_eq!(reveal((100., 140.), (90., 600.)), 0.);
        assert_eq!(reveal((590., 630.), (90., 600.)), -42.);
        assert_eq!(reveal((50., 90.), (90., 600.)), 52.);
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
