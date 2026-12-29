use std::ops::Range;

use super::Editor;
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Doc, Hold, touches};
use crate::latex::limits_a_command;
use crate::node::{Node, Slot, char_of};

impl Editor {
    pub(super) fn settle(&mut self) {
        for run in self.now.doc.changed_runs().into_iter().rev() {
            let holds_it = |c: &Cell| c.is_solid() && !c.node.is_space();
            if !self.now.doc.cells[run.clone()].iter().any(holds_it) {
                let mut at = run.start;
                for _ in run {
                    at += self.turn_to_letters(at);
                }
            }
        }
        while let Some((range, cells)) = self.now.doc.uncovered() {
            self.exchange(range, cells);
        }
        let code = self.now.doc.code();
        for run in self.now.doc.runs().into_iter().rev() {
            if touches(&code, &run) {
                self.with_cursor(run, Doc::cover_as_code);
            }
        }
        self.formulas_between_dollars_to_text();
        while let Some((range, mut cells)) = self.now.doc.typed_marks() {
            let id = self.now.doc.new_id();
            cells.iter_mut().for_each(|c| c.math = Some(id));
            let end = range.start + cells.len();
            self.exchange(range, cells);
            self.marked_by_hand = (self.now.cursor == Cursor::top(end)).then_some(id);
        }
        self.open_groups();
        self.settle_fences();
        for run in self.now.doc.runs() {
            for at in run.clone() {
                let hidden = self.is_hidden(&run, at);
                if let Node::Fence(fence) = &mut self.now.doc.cells[at].node {
                    fence.hidden = hidden;
                }
            }
        }
        self.dissolve_marks();
        let is_empty = |c: &Cell| {
            matches!(&c.node, Node::Fence(f) if f.hidden && f.body.is_empty())
                || matches!(
                    &c.node,
                    Node::Script {
                        sub: None,
                        sup: None
                    }
                )
        };
        while let Some(at) = self.now.doc.cells.iter().position(is_empty) {
            self.now.doc.cells.remove(at);
            let top = self.now.cursor.top_index();
            let is_inside = !self.now.cursor.path.is_empty() && top == at;
            if is_inside {
                self.now.cursor = Cursor::top(at);
            } else if top > at {
                self.shift_cursor(at, -1);
            }
        }
        self.now.doc.part_ids();
    }

    fn formulas_between_dollars_to_text(&mut self) {
        let doc = &self.now.doc;
        let is_loaded = |at: usize| doc.cells[at].hold == Hold::Loaded;
        let is_as_loaded = |span: &Range<usize>| is_loaded(span.start) && is_loaded(span.end - 1);
        let (loaded, typed): (Vec<_>, Vec<_>) = doc.dollars().into_iter().partition(is_as_loaded);
        let mut runs = doc.runs();
        runs.retain(|run| touches(&typed, run) || touches(&loaded, run) && !doc.is_as_read(run));
        for run in runs.into_iter().rev() {
            self.with_cursor(run, Doc::cover_between_dollars);
        }
    }

    fn settle_fences(&mut self) {
        loop {
            if let Some((path, at)) = self.fence_ending_in_an_open_one() {
                self.close_inner(&path, at);
            } else if let Some((path, at)) = self.open_fence_with_rest() {
                self.take_rest(&path, at);
            } else if let Some((path, at, end)) = self.fence_with_an_end_inside() {
                self.close_at(&path, at, end);
            } else {
                return;
            }
        }
    }

    fn find_all(&self, fits: impl Fn(&Node) -> bool) -> Vec<(Vec<Step>, usize)> {
        let mut out = vec![];
        let tops = self.now.doc.changed_runs().into_iter().flatten();
        let mut rows = vec![(vec![], tops.collect::<Vec<usize>>())];
        while let Some((path, places)) = rows.pop() {
            for at in places {
                let Some(node) = self.now.doc.node_at(&path, at) else {
                    continue;
                };
                if fits(node) {
                    out.push((path.clone(), at));
                }
                for &slot in node.slots() {
                    let len = node.slot(slot).map_or(0, Vec::len);
                    let step = Step { node: at, slot };
                    rows.push(([&path[..], &[step]].concat(), (0..len).collect()));
                }
            }
        }
        out
    }

    fn fences(&self) -> Vec<(Vec<Step>, usize)> {
        self.find_all(|n| matches!(n, Node::Fence(_)))
    }

    fn exchange(&mut self, range: Range<usize>, cells: Vec<Cell>) {
        self.with_cursor(range, |doc, range| {
            let len = cells.len();
            doc.cells.splice(range, cells);
            len
        });
    }

    fn open_groups(&mut self) {
        while let Some((path, at)) = self.spare_group() {
            let Some(Node::Group(nodes)) = self.now.doc.node_at(&path, at).cloned() else {
                return;
            };
            let more = nodes.len() as isize - 1;
            self.replace(&path, at..at + 1, nodes);
            let cursor = &mut self.now.cursor;
            if cursor.path.get(..path.len()) != Some(&path) {
                continue;
            }
            let slot = Slot::Group;
            let is_inside = cursor.path.get(path.len()) == Some(&Step { node: at, slot });
            if is_inside {
                cursor.path.remove(path.len());
            }
            let index = match cursor.path.get_mut(path.len()) {
                Some(step) => &mut step.node,
                None => &mut cursor.at,
            };
            if is_inside {
                *index += at;
            } else if *index > at {
                *index = index.saturating_add_signed(more);
            }
        }
    }

    fn spare_group(&self) -> Option<(Vec<Step>, usize)> {
        let groups = self.find_all(|n| matches!(n, Node::Group(_)));
        groups.into_iter().find(|(path, at)| {
            let rest = at + 1..self.math_after(path, *at);
            let mut rest = rest.filter_map(|i| self.now.doc.node_at(path, i));
            let next = rest.find(|n| !n.is_space());
            let is_powered = matches!(next, Some(Node::Script { .. }));
            matches!(self.now.doc.node_at(path, *at), Some(Node::Group(body))
                if !limits_a_command(body) && (!is_powered || body.len() < 2))
        })
    }

    fn open_fence_with_rest(&self) -> Option<(Vec<Step>, usize)> {
        let is_open = |path: &[Step], at| matches!(self.now.doc.node_at(path, at), Some(Node::Fence(f)) if f.close.is_none());
        let has_rest = |(path, at): &(Vec<Step>, usize)| {
            is_open(path, *at) && self.math_after(path, *at) > at + 1
        };
        self.fences().into_iter().find(has_rest)
    }

    fn fence_ending_in_an_open_one(&self) -> Option<(Vec<Step>, usize)> {
        let ends_open = |(path, at): &(Vec<Step>, usize)| {
            self.now.doc.node_at(path, *at).is_some_and(|node| {
                let Node::Fence(fence) = node else {
                    return false;
                };
                let inner = fence.body.last();
                let is_open =
                    matches!(inner, Some(Node::Fence(f)) if f.close.is_none() && f.open != '{');
                is_open && fence.close.is_some() && !fence.is_left_right()
            })
        };
        self.fences().into_iter().find(ends_open)
    }

    fn close_inner(&mut self, path: &[Step], at: usize) {
        if let Some(Node::Fence(fence)) = self.now.doc.node_mut(path, at)
            && let Some(Node::Fence(inner)) = fence.body.last_mut()
        {
            inner.close = fence.close.take();
        }
    }

    fn fence_with_an_end_inside(&self) -> Option<(Vec<Step>, usize, usize)> {
        self.fences().into_iter().find_map(|(path, at)| {
            let node = self.now.doc.node_at(&path, at)?;
            let Node::Fence(fence) = node else {
                return None;
            };
            if fence.is_left_right() {
                return None;
            }
            let is_end = |n: &Node| match n {
                Node::Char(c) => matches!(c, ')' | ']'),
                Node::Fence(inner) => {
                    fence.open != '{' && inner.open == '{' && inner.close.is_some()
                }
                _ => false,
            };
            let end = fence.body.iter().position(is_end)?;
            Some((path, at, end))
        })
    }

    fn close_at(&mut self, path: &[Step], at: usize, end: usize) {
        let Some(Node::Fence(fence)) = self.now.doc.node_mut(path, at) else {
            return;
        };
        let mut rest = fence.body.split_off(end + 1);
        rest.extend(fence.close.map(Node::Char));
        fence.close = match fence.body.last_mut() {
            Some(Node::Fence(brace)) => brace.close.take(),
            _ => fence.body.pop().as_ref().and_then(char_of),
        };
        let more = rest.len();
        if more > 0 {
            self.replace(path, at + 1..at + 1, rest);
        }
        let depth = path.len();
        let cursor = &mut self.now.cursor;
        if cursor.path.get(..depth) != Some(path) {
            return;
        }
        let is_inside = cursor.path.get(depth).is_some_and(|step| step.node == at);
        let level = if is_inside { depth + 1 } else { depth };
        let index = match cursor.path.get_mut(level) {
            Some(step) => &mut step.node,
            None => &mut cursor.at,
        };
        if is_inside && *index > end {
            *index = at + *index - end;
            cursor.path.remove(depth);
        } else if !is_inside && *index > at {
            *index += more;
        }
    }

    fn take_rest(&mut self, path: &[Step], at: usize) {
        let end = self.math_after(path, at);
        let rest = self.replace(path, at + 1..end, vec![]);
        let Some(Node::Fence(fence)) = self.now.doc.node_mut(path, at) else {
            return;
        };
        let len = fence.body.len();
        fence.body.extend(rest);
        let depth = path.len();
        let cursor = &mut self.now.cursor;
        if cursor.path.get(..depth) != Some(path) {
            return;
        }
        let into = |index: usize| (at < index && index <= end).then(|| len + index - at - 1);
        let step = Step {
            node: at,
            slot: Slot::Fence,
        };
        match cursor.path.get_mut(depth) {
            Some(next) => {
                if let Some(index) = into(next.node).filter(|_| next.node < end) {
                    next.node = index;
                    cursor.path.insert(depth, step);
                } else if depth == 0 && next.node >= end {
                    next.node -= end - at - 1;
                }
            }
            None => {
                if let Some(index) = into(cursor.at) {
                    cursor.at = index;
                    cursor.path.push(step);
                } else if depth == 0 && cursor.at > end {
                    cursor.at -= end - at - 1;
                }
            }
        }
    }

    fn dissolve_marks(&mut self) {
        let is_spent = |c: &Cell| {
            matches!(&c.node, Node::Fence(f)
                if f.hidden && matches!(f.body[..], [Node::Char(_) | Node::Sym(_)]))
        };
        while let Some(at) = self.now.doc.cells.iter().position(is_spent) {
            let cell = &mut self.now.doc.cells[at];
            if let Node::Fence(fence) = &mut cell.node {
                cell.node = fence.body.remove(0);
            }
            let cursor = &mut self.now.cursor;
            if !cursor.path.is_empty() && cursor.top_index() == at {
                *cursor = Cursor::top(at + cursor.at);
            }
            if matches!(self.now.doc.cells[at].node, Node::Sym(_)) {
                self.now.doc.cells[at].hold = Hold::Chosen;
            } else {
                self.now.doc.cells[at].math = None;
            }
        }
    }

    fn is_hidden(&self, run: &Range<usize>, at: usize) -> bool {
        let cells = &self.now.doc.cells;
        let Node::Fence(fence) = &cells[at].node else {
            return false;
        };
        if !fence.only_marks_math {
            return false;
        }
        let before = (at > run.start).then(|| &cells[at - 1].node);
        let after = (at + 1 < run.end).then(|| &cells[at + 1].node);
        let is_fraction = matches!(fence.body[..], [Node::Frac(..)]);
        let is_factor = before.is_some_and(|n| n.is_operand() && !n.takes_next());
        let is_powered =
            after.is_some_and(|n| matches!(n, Node::Script { .. } | Node::Char('!' | '%')));
        run.len() == 1 || (is_fraction && !is_factor && !is_powered)
    }

    pub(super) fn formula_to_text(&mut self, run: Range<usize>, hold: Hold) -> usize {
        self.with_cursor(run, |doc, run| doc.make_text(run, hold))
    }

    pub(super) fn with_cursor(
        &mut self,
        run: Range<usize>,
        change: impl FnOnce(&mut Doc, Range<usize>) -> usize,
    ) -> usize {
        let top = self.now.cursor.top_index();
        let is_inside = run.start < top || !self.now.cursor.path.is_empty() && run.start == top;
        let len = change(&mut self.now.doc, run.clone());
        if is_inside && top <= run.end {
            self.now.cursor = Cursor::top(run.start + len);
        } else {
            self.shift_cursor(run.start, len as isize - run.len() as isize);
        }
        len
    }
}
