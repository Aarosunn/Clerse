use super::Editor;
use super::formula::ENDS_FORMULA;
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Doc};
use crate::latex::{parse_latex, to_latex};
use crate::node::{Class, Node, Slot};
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
            e.before_change = None;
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
        if self.is_behind_script() {
            self.put_behind_script(text);
        } else {
            self.put_rest(text);
        }
    }

    fn is_behind_script(&self) -> bool {
        let Cursor { path, at } = &self.now.cursor;
        let len = self.now.doc.row(path).map_or(0, Vec::len);
        self.now.cursor.slot().is_some_and(Slot::is_script) && len > 0 && *at == len
    }

    fn put_behind_script(&mut self, text: &str) {
        let pasted = Doc::load(text);
        let Some((at, shared)) = self.typing_leaves(&pasted) else {
            self.put_rest(text);
            return;
        };
        if at > 0 {
            let Cursor { path, at: pos } = self.now.cursor.clone();
            self.put_in_formula(&path, pos, &on_one_line(&pasted.text_of(0..at)));
        }
        let rest = match pasted.cells[at].text_char() {
            Some(c) if c.is_alphanumeric() || matches!(c, ')' | ']' | '}' | '^' | '_') => {
                self.key(c);
                pasted.text_of(at + 1..pasted.cells.len())
            }
            c => {
                let mut rest = pasted.text_of(at..pasted.cells.len());
                let pos = self.now.cursor.at;
                let path = &self.now.cursor.path;
                let ends_in_bang = c == Some('=')
                    && self.now.cursor.slot().is_some_and(Slot::is_script)
                    && pos > 1
                    && self.now.doc.node_at(path, pos - 1) == Some(&Node::Char('!'));
                if ends_in_bang {
                    let path = path.clone();
                    self.replace(&path, pos - 1..pos, vec![]);
                    self.now.cursor.at -= 1;
                    rest.insert(0, '!');
                }
                while self.now.cursor.path.len() > shared {
                    self.leave();
                }
                rest
            }
        };
        let Cursor { path, at: pos } = &self.now.cursor;
        if !path.is_empty() && *pos == self.now.doc.len_of(path) {
            self.put_behind_script(&rest);
        } else {
            self.put_rest(&rest);
        }
    }

    fn typing_leaves(&self, pasted: &Doc) -> Option<(usize, usize)> {
        let start = &self.now.cursor.path;
        let in_closed = start
            .split_last()
            .and_then(|(last, outer)| self.now.doc.node_at(outer, last.node))
            .is_some_and(|n| matches!(n, Node::Fence(f) if f.close.is_some()));
        if in_closed {
            return None;
        }
        let mut trial = Self {
            now: self.now.clone(),
            ..Self::default()
        };
        let mut left = None;
        for (i, cell) in pasted.cells.iter().enumerate() {
            match cell.text_char() {
                Some(c) => trial.key(c),
                None => {
                    trial.insert_node(cell.node.clone());
                    trial.now.cursor.at += 1;
                }
            }
            let path = &trial.now.cursor.path;
            let is_script_gone = trial.now.doc.row(start).is_none();
            let is_name = is_script_gone && cell.text_char().is_some_and(char::is_alphanumeric);
            if path.starts_with(start) {
                left = None;
            } else if left.is_some() && !is_name {
                return left;
            } else {
                let shared = start.iter().zip(path).take_while(|(a, b)| a == b).count();
                left = Some((i, shared));
                if is_script_gone {
                    return left;
                }
            }
        }
        left
    }

    fn put_rest(&mut self, text: &str) {
        let Cursor { path, at } = self.now.cursor.clone();
        if !path.is_empty() {
            self.put_in_formula(&path, at, &on_one_line(text));
        } else if self.is_literal(at) {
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
