use super::Editor;
use crate::cursor::{Cursor, Step, step};
use crate::doc::{Cell, Hold};
use crate::node::{Fence, Node, Row, Slot};

impl Editor {
    pub fn backspace(&mut self) {
        let plain = self.before_change.take();
        let before_lines = std::mem::take(&mut self.before_lines);
        let by_hand = self.marked_by_hand.filter(|_| !self.is_after_marks());
        self.edit(|e| {
            let before = e.now.clone();
            match plain {
                Some(plain) => e.now = plain,
                None => e.take_back(),
            }
            e.settle();
            e.take_letter(&before);
            e.marked_by_hand = e.marked_by_hand.or(by_hand);
            e.before_lines = before_lines;
        });
    }

    fn take_back(&mut self) {
        if !self.delete_selection() {
            self.delete_back();
        }
        self.settle();
        if self.now.cursor.path.is_empty() && !self.is_literal(self.now.cursor.at) {
            self.regrow_here();
        }
    }

    pub fn delete(&mut self) {
        self.edit(|e| {
            if e.delete_selection() {
                e.settle();
                return;
            }
            let before = e.now.cursor.clone();
            let mut here = before.clone();
            while here.at == e.now.doc.len_of(&here.path)
                && let Some(outside) = here.after()
            {
                here = outside;
            }
            let is_outside = here != before;
            let next = e.now.doc.node_at(&here.path, here.at);
            if matches!(next, Some(Node::Frac(..))) {
                e.take_apart(&here.path, here.at);
                e.now.cursor = before;
            } else if let Some(next) = step(&e.now.doc, &here, 1) {
                e.now.cursor = next;
                e.delete_back();
                if is_outside {
                    e.now.cursor = before;
                }
            }
            e.settle();
            if e.now.cursor.path.is_empty() && !e.is_literal(e.now.cursor.at) {
                e.regrow_here();
            }
            e.settle();
        });
    }

    fn delete_back(&mut self) {
        let Cursor { path, at } = self.now.cursor.clone();
        let Some(last) = at.checked_sub(1) else {
            self.delete_from_start(path);
            return;
        };
        let Some(node) = self.now.doc.node_at(&path, last).cloned() else {
            return;
        };
        match &node {
            Node::Char(_) | Node::Sym(_) => {
                let from = if path.is_empty() {
                    let before = step(&self.now.doc, &self.now.cursor, -1);
                    before
                        .filter(|c| c.path.is_empty() && c.at < last)
                        .map_or(last, |c| {
                            let is_text = self.now.doc.cells[last].math.is_none();
                            if is_text { c.at } else { last }
                        })
                } else {
                    last
                };
                self.replace(&path, from..at, vec![]);
                self.now.cursor.at = from;
            }
            Node::Raw(code) => {
                let is_whole = path.is_empty() && self.now.doc.run_of(last).len() == 1;
                let cells: Vec<Cell> = if is_whole {
                    code.chars().map(|c| Cell::text(c, Hold::Chosen)).collect()
                } else {
                    vec![]
                };
                if is_whole {
                    self.now.cursor.at = last + cells.len();
                    self.now.doc.cells.splice(last..at, cells);
                } else {
                    self.replace(&path, last..at, vec![]);
                    self.now.cursor.at = last;
                }
            }
            Node::Frac(..) => self.take_apart(&path, last),
            Node::Fence(fence) if !fence.hidden && fence.close.is_some() => {
                let len = fence.body.len();
                if let Some(Node::Fence(fence)) = self.now.doc.node_mut(&path, last) {
                    fence.close = None;
                    fence.only_marks_math = false;
                }
                self.now.cursor = self.now.cursor.enter(last, Slot::Fence, len);
            }
            Node::Script { .. } | Node::Root(_) | Node::Fence(_) | Node::Group(_) => {
                let Some(&slot) = node.slots().last() else {
                    self.replace(&path, last..at, vec![]);
                    self.now.cursor.at = last;
                    return;
                };
                let len = node.slot(slot).map_or(0, Vec::len);
                self.now.cursor = self.now.cursor.enter(last, slot, len);
                self.delete_back();
            }
        }
    }

    fn delete_from_start(&mut self, mut path: Vec<Step>) {
        let Some(step) = path.pop() else { return };
        let Some(node) = self.now.doc.node_at(&path, step.node).cloned() else {
            return;
        };
        let Some(body) = node.slot(step.slot).cloned() else {
            return;
        };
        let at = step.node;
        self.now.cursor = Cursor {
            path: path.clone(),
            at,
        };
        match node {
            Node::Frac(num, den) if step.slot == Slot::Num => {
                if num.is_empty() {
                    self.replace(&path, at..at + 1, den);
                }
            }
            Node::Frac(num, _) => {
                self.take_apart(&path, at);
                self.now.cursor.at = at + factor(num).len() + 1;
            }
            Node::Script { sub, sup } => {
                let other = if step.slot == Slot::Sub {
                    sup.map(|sup| (None, Some(sup)))
                } else {
                    sub.map(|sub| (Some(sub), None))
                };
                let script = other.map(|(sub, sup)| Node::Script { sub, sup });
                let after = usize::from(script.is_some() && step.slot == Slot::Sup);
                self.now.cursor.at = at + after;
                let mut nodes: Row = script.into_iter().collect();
                nodes.splice(after..after, body);
                self.replace(&path, at..at + 1, nodes);
            }
            _ => {
                self.replace(&path, at..at + 1, body);
            }
        }
    }

    fn take_apart(&mut self, path: &[Step], at: usize) {
        let Some(Node::Frac(num, den)) = self.now.doc.node_at(path, at).cloned() else {
            return;
        };
        let mut nodes = factor(num);
        let slash = at + nodes.len();
        nodes.push(Node::Char('/'));
        nodes.extend(factor(den));
        let end = at + nodes.len();
        self.replace(path, at..at + 1, nodes);
        if path.is_empty() {
            self.now.doc.cells[slash].hold = Hold::Chosen;
        }
        self.now.cursor = Cursor {
            path: path.to_vec(),
            at: end,
        };
    }
}

fn factor(row: Row) -> Row {
    let is_simple = row
        .iter()
        .all(|n| n.is_operand() && !matches!(n, Node::Frac(..)));
    if is_simple {
        row
    } else {
        vec![Node::Fence(Fence::closed('(', ')', row))]
    }
}
