use clerse_term::{EngineError, Place, Terminal};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gap {
    pub row_in_sight: isize,
    pub cells_before: usize,
}

pub(super) struct Drag {
    pub from: Gap,
    pub began_at_the_end: bool,
}

struct Marked {
    rows_above_the_view: isize,
    first: Place,
    last: Place,
}

pub(super) fn select_between(
    engine: &mut Terminal,
    from: Gap,
    to: Gap,
    columns: usize,
) -> Result<(), EngineError> {
    let Some(marked) = marked_between(from.min(to), from.max(to), columns) else {
        engine.unselect();
        return Ok(());
    };
    engine.scroll(-marked.rows_above_the_view)?;
    let is_text_still_there = engine.select(marked.first, marked.last).is_ok();
    if !is_text_still_there {
        engine.unselect();
    }
    engine.scroll(marked.rows_above_the_view)
}

fn marked_between(start: Gap, end: Gap, columns: usize) -> Option<Marked> {
    let first = match start.cells_before < columns {
        true => (start.row_in_sight, start.cells_before),
        false => (start.row_in_sight + 1, 0),
    };
    let last = match end.cells_before.checked_sub(1) {
        Some(column) => (end.row_in_sight, column),
        None => (end.row_in_sight - 1, columns - 1),
    };
    let rows_above_the_view = (-first.0).max(0);
    let place = |(row, column): (isize, usize)| Place {
        column: u16::try_from(column).unwrap_or(u16::MAX),
        row: u16::try_from(row + rows_above_the_view).unwrap_or(u16::MAX),
    };
    (first <= last).then(|| Marked {
        rows_above_the_view,
        first: place(first),
        last: place(last),
    })
}

pub(super) fn below_a_still_view<T>(
    engine: &mut Terminal,
    write: impl FnOnce(&mut Terminal) -> T,
) -> Result<T, EngineError> {
    engine.scroll(-1)?;
    let is_a_row_above = !engine.look()?.1.is_empty();
    let written = write(engine);
    engine.scroll(if is_a_row_above { 1 } else { isize::MIN })?;
    Ok(written)
}
