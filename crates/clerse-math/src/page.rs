use std::ops::Range;

use crate::cursor::{Cursor, Step};
use crate::doc::Doc;
use crate::math::{Placed, Spot};
use crate::node::{Node, Slot};

#[derive(Clone, Debug)]
pub struct Words {
    pub text: String,
    pub x: f32,
    pub line: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub top: f32,
    pub text_top: f32,
    pub base: f32,
    pub bottom: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub words: Vec<Words>,
    pub inks: Vec<(usize, Placed)>,
    pub spots: Vec<(usize, Spot)>,
    pub lines: Vec<Line>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Page {
    pub fn height(&self) -> f32 {
        self.lines.last().map_or(0., |l| l.bottom)
    }

    pub fn spot(&self, cursor: &Cursor) -> Option<&(usize, Spot)> {
        self.spots.iter().find(|(_, s)| s.cursor == *cursor)
    }

    pub fn hit(&self, stops: &[Cursor], x: f32, y: f32) -> Option<Cursor> {
        let line = self.lines.iter().position(|l| y < l.bottom);
        let line = line.unwrap_or(self.lines.len().checked_sub(1)?);
        self.nearest(stops, line, x, y)
    }

    fn nearest(&self, stops: &[Cursor], line: usize, x: f32, y: f32) -> Option<Cursor> {
        let away = |s: &Spot| {
            let (top, bottom) = (s.y - 0.75 * s.size, s.y + 0.25 * s.size);
            let dy = (top - y).max(y - bottom).max(0.);
            (s.x - x).powi(2) + 4. * dy.powi(2)
        };
        let here = self.spots.iter().filter(|(l, _)| *l == line);
        let here = here.filter(|(_, s)| stops.contains(&s.cursor));
        let found = here.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)))?;
        Some(found.1.cursor.clone())
    }

    pub fn above_or_below(
        &self,
        doc: &Doc,
        stops: &[Cursor],
        cursor: &Cursor,
        by: isize,
        x: f32,
    ) -> Option<Cursor> {
        let (line, spot) = self.spot(cursor)?;
        if let Some((node, slot)) = other_slot(doc, cursor, by) {
            let step = Step {
                node: node.at,
                slot,
            };
            let is_there = |c: &Cursor| {
                (c.path.split_last())
                    .is_some_and(|(last, outer)| outer == node.path && *last == step)
            };
            let there = self.spots.iter().filter(|(_, s)| is_there(&s.cursor));
            let there = there.filter(|(_, s)| stops.contains(&s.cursor));
            let away = |s: &Spot| (s.x - spot.x).abs();
            let found = there.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)));
            return found.map(|(_, s)| s.cursor.clone());
        }
        let next = line.checked_add_signed(by)?;
        self.nearest(stops, next, x, self.lines.get(next)?.base)
    }

    pub fn areas(&self, path: &[Step], range: &Range<usize>) -> Vec<Area> {
        let inside = |s: &Spot| {
            s.cursor.path == path && range.start <= s.cursor.at && s.cursor.at <= range.end
        };
        let mut out = vec![];
        for (at, line) in self.lines.iter().enumerate() {
            let here = self.spots.iter().filter(|(l, s)| *l == at && inside(s));
            let here: Vec<&Spot> = here.map(|(_, s)| s).collect();
            let xs = here.iter().map(|s| s.x);
            let (from, to) = (
                xs.clone().fold(f32::MAX, f32::min),
                xs.fold(f32::MIN, f32::max),
            );
            let Some(first) = here.first() else { continue };
            let (y, bottom) = if path.is_empty() {
                (line.top, line.bottom)
            } else {
                (first.y - first.row_up, first.y + first.row_down)
            };
            out.push(Area {
                x: from,
                y,
                w: to - from,
                h: bottom - y,
            });
        }
        out
    }
}

fn other_slot(doc: &Doc, cursor: &Cursor, by: isize) -> Option<(Cursor, Slot)> {
    let mut here = cursor.clone();
    while let Some(from) = here.slot() {
        here = here.before()?;
        let to = match (from, by < 0) {
            (Slot::Den, true) => Slot::Num,
            (Slot::Num, false) => Slot::Den,
            (Slot::Sub, true) => Slot::Sup,
            (Slot::Sup, false) => Slot::Sub,
            _ => continue,
        };
        let node: Option<&Node> = doc.node_at(&here.path, here.at);
        if node.is_some_and(|n| n.slot(to).is_some()) {
            return Some((here, to));
        }
    }
    None
}
