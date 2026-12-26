use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::doc::{Cell, Doc};
use crate::node::{Node, Slot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub node: usize,
    pub slot: Slot,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub path: Vec<Step>,
    pub at: usize,
}

impl Cursor {
    pub fn top(at: usize) -> Self {
        Self { path: vec![], at }
    }

    pub fn enter(&self, node: usize, slot: Slot, at: usize) -> Self {
        let mut path = self.path.clone();
        path.push(Step { node, slot });
        Self { path, at }
    }

    pub fn before(&self) -> Option<Self> {
        let mut path = self.path.clone();
        let step = path.pop()?;
        Some(Self {
            path,
            at: step.node,
        })
    }

    pub fn after(&self) -> Option<Self> {
        let mut outside = self.before()?;
        outside.at += 1;
        Some(outside)
    }

    pub fn slot(&self) -> Option<Slot> {
        self.path.last().map(|step| step.slot)
    }

    pub fn top_index(&self) -> usize {
        self.path.first().map_or(self.at, |step| step.node)
    }
}

pub struct Place {
    pub cursor: Cursor,
    pub is_stop: bool,
}

pub fn places(doc: &Doc) -> Vec<Place> {
    let mut out = vec![];
    let whole = letters_whole(doc);
    for (at, is_whole) in whole.into_iter().enumerate() {
        let cursor = Cursor::top(at);
        let is_followed = doc.cells.get(at).is_some_and(|c| c.math.is_some());
        let before = at.checked_sub(1).map(|b| &doc.cells[b]);
        let is_double =
            is_followed && before.is_some_and(|c| c.math.is_some() && has_no_stop_after(&c.node));
        out.push(Place {
            cursor: cursor.clone(),
            is_stop: is_whole && !is_double,
        });
        if let Some(cell) = doc.cells.get(at) {
            inside(&cell.node, &cursor, &mut out);
        }
    }
    out
}

fn inside(node: &Node, outer: &Cursor, out: &mut Vec<Place>) {
    let (skips_start, skips_end) = match node {
        Node::Fence(fence) => (fence.hidden, fence.hidden),
        node => (matches!(node, Node::Group(_)), false),
    };
    for &slot in node.slots() {
        let Some(row) = node.slot(slot) else { continue };
        for at in 0..=row.len() {
            let cursor = outer.enter(outer.at, slot, at);
            let is_skipped = (at == 0 && skips_start) || (at == row.len() && skips_end);
            let is_double = at > 0 && at < row.len() && has_no_stop_after(&row[at - 1]);
            out.push(Place {
                cursor: cursor.clone(),
                is_stop: !is_double && !is_skipped,
            });
            if let Some(node) = row.get(at) {
                inside(node, &cursor, out);
            }
        }
    }
}

fn has_no_stop_after(node: &Node) -> bool {
    node.is_space() || matches!(node, Node::Group(_))
}

fn letters_whole(doc: &Doc) -> Vec<bool> {
    let mut whole = vec![true; doc.cells.len() + 1];
    let mut at = 0;
    while at < doc.cells.len() {
        let text: String = doc.cells[at..].iter().map_while(Cell::text_char).collect();
        if text.is_empty() {
            at += 1;
            continue;
        }
        if text.is_ascii() {
            at += text.len();
            continue;
        }
        for letter in text.graphemes(true) {
            let chars = letter.chars().count();
            whole[at + 1..at + chars].fill(false);
            at += chars;
        }
    }
    whole
}

pub fn step(doc: &Doc, cursor: &Cursor, by: isize) -> Option<Cursor> {
    let mut places = places(doc);
    let here = places.iter().position(|p| p.cursor == *cursor)?;
    let found = if by < 0 {
        places[..here].iter().rposition(|p| p.is_stop)?
    } else {
        here + 1 + places[here + 1..].iter().position(|p| p.is_stop)?
    };
    Some(places.swap_remove(found).cursor)
}

pub fn selected(from: &Cursor, to: &Cursor) -> (Vec<Step>, Range<usize>) {
    let shared = (from.path.iter().zip(&to.path))
        .take_while(|(a, b)| a == b)
        .count();
    let span = |c: &Cursor| match c.path.get(shared) {
        Some(step) => step.node..step.node + 1,
        None => c.at..c.at,
    };
    let (a, b) = (span(from), span(to));
    let range = a.start.min(b.start)..a.end.max(b.end);
    (from.path[..shared].to_vec(), range)
}
