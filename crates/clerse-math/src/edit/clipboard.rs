use std::cell::LazyCell;

use super::Editor;
use super::formula::{ENDS_FORMULA, Leave, SlotEdge};
use crate::cursor::{Cursor, Step};
use crate::doc::{Cell, Doc};
use crate::latex::{parse_latex, to_latex};
use crate::node::{Class, Node, Slot};
use crate::typed::{els, is_operator, parse_typed};

struct ScriptSplit {
    prefix: String,
    leave: Leave,
    suffix: String,
    drop_bang: bool,
}

#[derive(Clone, Copy)]
struct Frame {
    edge: SlotEdge,
    open: Option<char>,
    bars: usize,
    len: usize,
    last_bang: Option<Option<usize>>,
}

impl Frame {
    fn from_row(edge: SlotEdge, row: &[Node]) -> Self {
        let bars = row.iter().filter(|n| **n == Node::Char('|')).count();
        let last_bang = (row.len() > 1 && row.last() == Some(&Node::Char('!'))).then_some(None);
        Self {
            edge,
            open: None,
            bars,
            len: row.len(),
            last_bang,
        }
    }

    fn push_slot(slot: Slot, open: Option<char>, is_at_every_end: bool) -> Self {
        Self {
            edge: SlotEdge {
                slot,
                is_empty: true,
                is_done: false,
                is_limit: false,
                has_pairs: true,
                is_at_every_end,
            },
            open,
            bars: 0,
            len: 0,
            last_bang: None,
        }
    }

    fn push_node(&mut self) {
        self.edge.is_empty = false;
        self.edge.is_done = true;
        self.len += 1;
        self.last_bang = None;
    }

    fn push_char(&mut self, c: char, at: usize) {
        self.edge.is_empty = false;
        self.len += 1;
        if c == '|' {
            self.bars += 1;
            self.edge.has_pairs = self.bars.is_multiple_of(2);
        }
        self.edge.is_done = Node::Char(c).is_operand();
        self.last_bang = (c == '!' && self.len > 1).then_some(Some(at));
    }
}

fn pop_for(frames: &mut Vec<Frame>, leave: Leave) {
    match leave {
        Leave::All | Leave::Bracket(_) => frames.clear(),
        Leave::Term => {
            while frames.last().is_some_and(|f| f.edge.slot.is_term()) {
                frames.pop();
            }
        }
        Leave::Script => {
            while frames.last().is_some_and(|f| f.edge.slot.is_script()) {
                frames.pop();
            }
        }
        Leave::One => {
            frames.pop();
        }
    }
}

fn closes_frame(frames: &mut Vec<Frame>, c: char) -> bool {
    let Some(at) = frames.iter().rposition(|f| f.open.is_some()) else {
        return false;
    };
    let matches = match frames[at].open {
        Some('{') => c == '}',
        Some(_) => matches!(c, ')' | ']'),
        None => false,
    };
    if !matches {
        return false;
    }
    frames.truncate(at);
    true
}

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
        if let Some(split) = self.split_where_typing_leaves(text) {
            let Cursor { path, at } = self.now.cursor.clone();
            if !split.prefix.is_empty() {
                self.put_in_formula(&path, at, &on_one_line(&split.prefix));
            }
            if split.drop_bang {
                self.replace(&path, at - 1..at, vec![]);
                self.now.cursor.at -= 1;
            }
            self.leave_for(split.leave);
            self.put_behind_script(&split.suffix);
        } else {
            self.put_rest(text);
        }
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

    fn split_where_typing_leaves(&self, text: &str) -> Option<ScriptSplit> {
        let Cursor { path, at } = &self.now.cursor;
        let edge = self.slot_edge(path, *at)?;
        let row = self.now.doc.row(path)?;
        if *at != row.len() || self.is_in_closed_fence() {
            return None;
        }
        let pasted = Doc::load(text);
        let closes_outside = LazyCell::new(|| self.has_open_bracket());
        let mut frames = vec![Frame::from_row(edge, row)];
        for (i, cell) in pasted.cells.iter().enumerate() {
            let Some(c) = cell.text_char() else {
                frames.last_mut()?.push_node();
                continue;
            };
            if c == '\n' {
                return Some(ScriptSplit {
                    prefix: pasted.text_of(0..i),
                    leave: Leave::All,
                    suffix: pasted.text_of(i..pasted.cells.len()),
                    drop_bang: false,
                });
            }
            let is_unmatched = matches!(c, ')' | ']') && frames.iter().all(|f| f.open.is_none());
            if is_unmatched && *closes_outside {
                return Some(ScriptSplit {
                    prefix: pasted.text_of(0..i),
                    leave: Leave::Bracket(c),
                    suffix: pasted.text_of(i + 1..pasted.cells.len()),
                    drop_bang: false,
                });
            }
            if let Some(split) = step_frame(&mut frames, &pasted, i, c) {
                return Some(split);
            }
        }
        None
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

fn step_frame(frames: &mut Vec<Frame>, pasted: &Doc, i: usize, c: char) -> Option<ScriptSplit> {
    let next_is_digit = pasted
        .cells
        .get(i + 1)
        .and_then(Cell::text_char)
        .is_some_and(|d| d.is_ascii_digit());
    let in_decimal = c == '.' && next_is_digit;
    let top = loop {
        if closes_frame(frames, c) {
            if let Some(top) = frames.last_mut() {
                top.push_node();
            }
            return None;
        }
        let top = *frames.last()?;
        if c == '='
            && top.edge.slot.is_script()
            && top.len > 1
            && let Some(bang) = top.last_bang
        {
            pop_for(frames, Leave::Script);
            if frames.is_empty() {
                let (at, drop_bang) = match bang {
                    Some(at) => (at, false),
                    None => (0, true),
                };
                let bang = if drop_bang { "!" } else { "" };
                return Some(ScriptSplit {
                    prefix: pasted.text_of(0..at),
                    leave: Leave::Script,
                    suffix: format!("{bang}{}", pasted.text_of(at..pasted.cells.len())),
                    drop_bang,
                });
            }
            if let Some(top) = frames.last_mut() {
                top.push_node();
            }
            return None;
        }
        if !in_decimal && let Some(leave) = top.edge.leave(c) {
            pop_for(frames, leave);
            if frames.is_empty() {
                return Some(ScriptSplit {
                    prefix: pasted.text_of(0..i),
                    leave,
                    suffix: pasted.text_of(i..pasted.cells.len()),
                    drop_bang: false,
                });
            }
            continue;
        }
        break top;
    };
    let end = top.edge.is_at_every_end;
    if matches!(c, '^' | '_') && top.open.is_none() {
        let slot = if c == '_' { Slot::Sub } else { Slot::Sup };
        frames.push(Frame::push_slot(slot, None, end));
    } else if c == '/' && top.open.is_none() && top.edge.is_done {
        frames.push(Frame::push_slot(Slot::Den, None, end));
    } else if matches!(c, '(' | '[') || (c == '{' && top.edge.slot.is_term() && top.edge.is_empty) {
        frames.push(Frame::push_slot(Slot::Fence, Some(c), end));
    } else if let Some(top) = frames.last_mut() {
        top.push_char(c, i);
    }
    None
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
