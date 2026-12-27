use super::{Editor, State};
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Doc, Hold};
use crate::node::Slot;

const ROOT: &str = "sqrt";
const WALL: char = '\u{fffc}';

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    Key(char),
    Paste(String),
    Right,
    Undone,
}

#[derive(Clone, Debug)]
pub(super) struct TypedSince {
    before: State,
    pub(super) list: Vec<Piece>,
}

impl Editor {
    pub(super) fn press(&mut self, piece: Piece) {
        let is_after_marks = std::mem::take(&mut self.after_marks);
        let plain = self.before_change.take();
        let before = self.pieces.is_none().then(|| self.now.clone());
        match &piece {
            Piece::Key(c) if is_after_marks => self.insert_text(*c, Hold::Chosen),
            Piece::Key(c) => self.key(*c),
            Piece::Paste(text) => self.put_text(text),
            Piece::Right => self.leave(),
            Piece::Undone => {
                if let Some(plain) = plain {
                    self.now = plain;
                }
            }
        }
        self.settle();
        if self.is_past_formula() {
            self.pieces = None;
        } else if let Some(pieces) = &mut self.pieces {
            pieces.list.push(piece);
        } else if let Some(before) = before {
            let list = vec![piece];
            self.pieces = Some(TypedSince { before, list });
        }
    }

    fn is_past_formula(&self) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let is_word = |c: &Cell| c.text_char().is_some_and(char::is_alphanumeric);
        let last = |cells: &[Cell]| cells.iter().rposition(|c| c.math.is_some() || is_word(c));
        let cells = &self.now.doc.cells;
        path.is_empty() && last(&cells[..*at]).is_none_or(|last| cells[last].math.is_none())
    }

    fn with_pressed(before: &State, list: &[Piece]) -> Self {
        let mut editor = Self {
            now: before.clone(),
            ..Self::default()
        };
        list.iter().for_each(|piece| editor.press(piece.clone()));
        editor
    }

    pub(super) fn forget_deleted(&mut self, is_undone: bool) {
        let Some(TypedSince { before, list }) = &mut self.pieces else {
            return;
        };
        let mut editor = Self::with_pressed(before, &[]);
        let mut stood = is_same(before, &self.now).then_some((0, false));
        for (at, piece) in list.iter().enumerate() {
            editor.press(piece.clone());
            if is_same(&editor.now, &self.now) {
                stood = Some((at + 1, editor.after_marks));
            }
        }
        if let Some((left, is_after_marks)) = stood {
            list.truncate(left);
            self.after_marks = is_after_marks;
        } else if is_undone {
            list.push(Piece::Undone);
        }
    }

    pub(super) fn type_again_as_text(&mut self, level: usize) -> bool {
        let Some(TypedSince { before, list }) = self.pieces.take() else {
            return false;
        };
        let Some(opens) = opened_at(&before, &list, level, &self.now) else {
            return false;
        };
        let mut start = Self::with_pressed(&before, &list[..opens]);
        while !start.now.cursor.path.is_empty() {
            start.leave();
        }
        let Piece::Key(sign) = list[opens] else {
            return false;
        };
        let mut text = Self::default();
        text.insert_text(sign, Hold::Free);
        for piece in &list[opens + 1..] {
            if *piece == Piece::Right {
                let depth = text.now.cursor.path.len();
                text.words_to_text(' ');
                if depth == 0 {
                    return false;
                } else if text.now.cursor.path.len() != depth {
                    continue;
                }
            }
            text.press(piece.clone());
        }
        self.now = joined(&start.now, text.now);
        self.pieces = Some(match text.pieces {
            Some(TypedSince { before, list }) => TypedSince {
                before: joined(&start.now, before),
                list,
            },
            None => TypedSince {
                before: self.now.clone(),
                list: vec![],
            },
        });
        true
    }
}

fn opened_at(before: &State, list: &[Piece], level: usize, now: &State) -> Option<usize> {
    let mut editor = Editor::with_pressed(before, &[]);
    let mut opens: Option<(usize, Vec<Step>)> = None;
    for (at, piece) in list.iter().enumerate() {
        editor.press(piece.clone());
        let Some(path) = editor.now.cursor.path.get(..=level) else {
            continue;
        };
        if opens.as_ref().is_none_or(|(_, opened)| opened != path) {
            opens = Some((at, path.to_vec()));
        }
    }
    let (mut at, path) = opens.filter(|_| is_same(&editor.now, now))?;
    let cursor = &before.cursor;
    let end = cursor.top_index() + usize::from(!cursor.path.is_empty());
    if path[0].node < end && before.doc.row(&path).is_some() {
        return None;
    }
    if path[level].slot == Slot::Root {
        let name = ROOT.chars().map(Piece::Key);
        let is_typed = list[..at].ends_with(&name.collect::<Vec<_>>());
        at -= if is_typed { ROOT.len() } else { 0 };
    }
    while at > 0 {
        let cursor = Editor::with_pressed(before, &list[..at]).now.cursor;
        if cursor.path.is_empty() || cursor.at > 0 {
            break;
        }
        at -= 1;
    }
    Some(at)
}

fn joined(start: &State, State { doc, cursor }: State) -> State {
    let mut out = Editor::with_pressed(start, &[]);
    let at = start.cursor.at;
    let formula = doc.cells.iter().position(|c| c.math.is_some());
    let words = formula.unwrap_or(doc.cells.len());
    let mut rest = doc;
    out.now.doc.cells.splice(at..at, rest.cells.drain(..words));
    out.now.cursor.at = at + words;
    out.insert_text(WALL, Hold::Free);
    out.regrow_at(at);
    let end = out.now.cursor.at - 1;
    out.now.doc.cells.remove(end);
    out.now.doc.adopt(&mut rest.cells);
    out.now.doc.cells.splice(end..end, rest.cells);
    out.now.cursor = cursor;
    match out.now.cursor.path.first_mut() {
        Some(step) => step.node = step.node + end - words,
        None => out.now.cursor.at = out.now.cursor.at + end - words,
    }
    out.now
}

fn is_same(a: &State, b: &State) -> bool {
    let nodes = |doc: &Doc| doc.nodes(0..doc.cells.len());
    a.cursor == b.cursor && nodes(&a.doc) == nodes(&b.doc)
}

#[cfg(test)]
mod tests {
    use super::Editor;

    #[test]
    fn only_what_belongs_to_a_formula_is_remembered() {
        let mut editor = Editor::typed("");
        let mut seen = vec![];
        for word in ["so ", "x^2", " = ", "and ", "y^2"] {
            editor.type_text(word);
            seen.push(editor.pieces.as_ref().map(|p| p.list.len()));
        }
        assert_eq!(seen, [None, Some(2), Some(5), None, Some(2)]);
    }
}
