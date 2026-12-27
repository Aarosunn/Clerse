use super::State;
use crate::cursor::Cursor;
use crate::doc::Cell;

pub(super) struct Change {
    at: usize,
    before: Side,
    after: Side,
}

struct Side {
    cells: Vec<Cell>,
    ids: u32,
    cursor: Cursor,
}

impl Change {
    pub(super) fn between(before: State, now: &State) -> Option<Self> {
        if before.doc == now.doc {
            return None;
        }
        let (old, new) = (&before.doc.cells, &now.doc.cells);
        let same = |(a, b): &(&Cell, &Cell)| a == b;
        let at = old.iter().zip(new).take_while(same).count();
        let most = old.len().min(new.len()) - at;
        let ends = old.iter().rev().zip(new.iter().rev()).take(most);
        let end = ends.take_while(same).count();
        let side = |state: &State| Side {
            cells: state.doc.cells[at..state.doc.cells.len() - end].to_vec(),
            ids: state.doc.ids(),
            cursor: state.cursor.clone(),
        };
        Some(Self {
            at,
            before: side(&before),
            after: side(now),
        })
    }

    pub(super) fn take_back(&self, state: &mut State) {
        self.swap(state, &self.after, &self.before);
    }

    pub(super) fn make_again(&self, state: &mut State) {
        self.swap(state, &self.before, &self.after);
    }

    fn swap(&self, state: &mut State, from: &Side, to: &Side) {
        let range = self.at..self.at + from.cells.len();
        state.doc.cells.splice(range, to.cells.iter().cloned());
        state.doc.set_ids(to.ids);
        state.cursor = to.cursor.clone();
    }
}
