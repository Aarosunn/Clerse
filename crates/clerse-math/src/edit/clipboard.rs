use super::Editor;
use super::formula::ENDS_FORMULA;
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Doc};
use crate::latex::{parse_latex, to_latex};
use crate::node::{Class, Node};
use crate::typed::{els, is_operator, parse_typed};

impl Editor {
    pub fn copy(&self) -> Option<String> {
        let (path, range) = self.selection()?;
        Some(match self.now.doc.row(&path) {
            Some(row) => format!("\\({}\\)", to_latex(&row[range])),
            None => self.now.doc.text_of(range),
        })
    }

    pub(super) fn delete_selection(&mut self) -> bool {
        let Some((path, range)) = self.selection() else {
            return false;
        };
        self.anchor = None;
        self.replace(&path, range.clone(), vec![]);
        self.now.cursor = Cursor {
            path,
            at: range.start,
        };
        true
    }

    pub fn paste(&mut self, text: &str) {
        self.edit(|e| {
            e.delete_selection();
            e.put_text(&text.replace("\r\n", "\n"));
            e.settle();
        });
    }

    pub fn put_in_front(&mut self, text: &str) {
        self.edit(|e| {
            let front = Doc::load(text);
            let len = front.cells.len();
            e.now.doc.put_in(0, front);
            match e.now.cursor.path.first_mut() {
                Some(step) => step.node += len,
                None => e.now.cursor.at += len,
            }
            e.settle();
        });
    }

    fn put_text(&mut self, text: &str) {
        let is_outside = |c: &Cell| c.text_char().is_some_and(|c| ENDS_FORMULA.contains(c));
        if self.is_at_every_end() && Doc::load(text).cells.iter().any(is_outside) {
            self.leave_all();
        }
        let Cursor { path, at } = self.now.cursor.clone();
        if !path.is_empty() {
            self.put_in_formula(&path, at, &on_one_line(text));
        } else if self.is_code(at) {
            self.now.cursor.at += self.insert_literally(text);
        } else {
            let pasted = Doc::load(text);
            let end = at + pasted.cells.len();
            self.now.cursor.at = end;
            self.now.doc.put_in(at, pasted);
            self.join_formulas(end);
            self.join_formulas(at);
        }
    }

    fn put_in_formula(&mut self, path: &[Step], at: usize, text: &str) {
        let pasted = Doc::load(text);
        let row = if pasted.cells.iter().any(|c| c.math.is_some()) {
            let nodes = pasted.nodes(0..pasted.cells.len());
            parse_latex(&to_latex(&nodes)).unwrap_or(nodes)
        } else {
            parse_typed(&els(text), None).row
        };
        self.now.cursor.at += row.len();
        self.replace(path, at..at, row);
    }

    fn join_formulas(&mut self, at: usize) {
        let cells = &self.now.doc.cells;
        let is_space = |c: &Cell| c.text_char() == Some(' ');
        let Some(left) = cells[..at].iter().rposition(|c| !is_space(c)) else {
            return;
        };
        let Some(right) = cells[at..].iter().position(|c| !is_space(c)) else {
            return;
        };
        let right = at + right;
        let (Some(to), Some(from)) = (cells[left].math, cells[right].math) else {
            return;
        };
        let continues = joins(&cells[left].node) || joins(&cells[right].node);
        let is_apart = right > left + 1 || self.is_beside_what_came(left, right);
        if to == from || (is_apart && !continues) {
            return;
        }
        let cells = &mut self.now.doc.cells;
        for cell in &mut cells[left + 1..right] {
            cell.math = Some(to);
        }
        for cell in cells[right..]
            .iter_mut()
            .take_while(|c| c.math == Some(from))
        {
            cell.math = Some(to);
        }
    }
}

fn on_one_line(text: &str) -> String {
    text.replace(['\n', '\t'], " ").replace('`', "'")
}

fn joins(node: &Node) -> bool {
    match node {
        Node::Char(c) => is_operator(*c),
        Node::Sym(sym) => matches!(sym.class, Class::Bin | Class::Rel),
        _ => false,
    }
}
