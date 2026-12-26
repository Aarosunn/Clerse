use super::Editor;
use crate::cursor::Cursor;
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

    pub fn cut(&mut self) -> Option<String> {
        let copied = self.copy()?;
        self.edit(|e| {
            e.delete_selection();
            e.settle();
        });
        Some(copied)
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
            let at = e.now.cursor.at;
            let is_top = e.now.cursor.path.is_empty();
            let text = text.replace("\r\n", "\n");
            if is_top && e.is_code(at) {
                e.now.cursor.at += e.insert_literally(&text);
                e.settle();
                return;
            }
            let text = if is_top { text } else { on_one_line(&text) };
            let mut pasted = Doc::load(&text);
            if is_top {
                let mut ids = std::collections::BTreeMap::new();
                for cell in &mut pasted.cells {
                    if let Some(id) = &mut cell.math {
                        *id = *ids.entry(*id).or_insert_with(|| e.now.doc.new_id());
                    }
                }
                let end = at + pasted.cells.len();
                e.now.cursor.at = end;
                e.now.doc.cells.splice(at..at, pasted.cells);
                e.join_formulas(end);
                e.join_formulas(at);
            } else {
                let row = if pasted.cells.iter().any(|c| c.math.is_some()) {
                    let nodes = pasted.nodes(0..pasted.cells.len());
                    parse_latex(&to_latex(&nodes)).unwrap_or(nodes)
                } else {
                    parse_typed(&els(&text), None).row
                };
                let path = e.now.cursor.path.clone();
                e.now.cursor.at += row.len();
                e.replace(&path, at..at, row);
            }
            e.settle();
        });
    }

    fn join_formulas(&mut self, at: usize) {
        let cells = &mut self.now.doc.cells;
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
        if to == from || (right > left + 1 && !continues) {
            return;
        }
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
