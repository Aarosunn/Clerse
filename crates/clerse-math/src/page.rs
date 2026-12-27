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
    pub(crate) spots: (usize, usize),
    pub(crate) cells: (usize, usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stand {
    pub cursor: Cursor,
    pub line: usize,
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
    pub line: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Page {
    pub fn height(&self) -> f32 {
        self.lines.last().map_or(0., |l| l.bottom)
    }

    pub(crate) fn end_line(&mut self, from: usize) {
        let tops = self.spots[from..].iter().map(|(_, s)| s.cursor.top_index());
        let cells = tops.fold((usize::MAX, 0), |(a, b), at| (a.min(at), b.max(at)));
        if let Some(line) = self.lines.last_mut() {
            (line.spots, line.cells) = ((from, self.spots.len()), cells);
        }
    }

    fn spots_in(&self, line: usize) -> &[(usize, Spot)] {
        let (from, to) = self.lines[line].spots;
        #[cfg(test)]
        crate::work::add(to - from);
        &self.spots[from..to]
    }

    fn lines_with(&self, cells: Range<usize>) -> Range<usize> {
        let from = self.lines.partition_point(|l| l.cells.1 < cells.start);
        let to = self.lines.partition_point(|l| l.cells.0 <= cells.end);
        from..to.max(from)
    }

    fn spot_in(&self, cursor: &Cursor, line: usize) -> Option<&(usize, Spot)> {
        let mut spots = self.spots_in(line).iter().rev();
        spots.find(|(_, s)| s.cursor == *cursor)
    }

    pub fn spot(&self, cursor: &Cursor) -> Option<&(usize, Spot)> {
        let top = cursor.top_index();
        let mut lines = self.lines_with(top..top).rev();
        lines.find_map(|line| self.spot_in(cursor, line))
    }

    pub fn stand(&self, cursor: &Cursor, line: Option<usize>) -> Option<Stand> {
        let line = line.filter(|&line| line < self.lines.len());
        let kept = line.filter(|&line| self.spot_in(cursor, line).is_some());
        Some(Stand {
            cursor: cursor.clone(),
            line: kept.or_else(|| self.spot(cursor).map(|(line, _)| *line))?,
        })
    }

    pub fn spot_at(&self, stand: &Stand) -> Option<&Spot> {
        self.lines.get(stand.line)?;
        self.spot_in(&stand.cursor, stand.line)
            .map(|(_, spot)| spot)
    }

    pub fn hit(&self, stops: &[Cursor], x: f32, y: f32) -> Option<Stand> {
        let line = self.lines.partition_point(|l| l.bottom <= y);
        let line = line.min(self.lines.len().checked_sub(1)?);
        self.nearest(stops, line, x, y)
    }

    fn nearest(&self, stops: &[Cursor], line: usize, x: f32, y: f32) -> Option<Stand> {
        let away = |s: &Spot| {
            let (top, bottom) = (s.y - 0.75 * s.size, s.y + 0.25 * s.size);
            let dy = (top - y).max(y - bottom).max(0.);
            (s.x - x).powi(2) + 4. * dy.powi(2)
        };
        let here = self.spots_in(line).iter().map(|(_, s)| s);
        let here = here.filter(|s| stops.contains(&s.cursor));
        let found = here.min_by(|a, b| away(a).total_cmp(&away(b)))?;
        Some(Stand {
            cursor: found.cursor.clone(),
            line,
        })
    }

    pub fn above_or_below(
        &self,
        doc: &Doc,
        stops: &[Cursor],
        from: &Stand,
        by: isize,
        x: f32,
    ) -> Option<Stand> {
        let (cursor, line) = (&from.cursor, from.line);
        let spot = self.spot_at(from)?;
        if let Some((node, slot)) = other_slot(doc, cursor, by) {
            let step = Step {
                node: node.at,
                slot,
            };
            let is_there = |c: &Cursor| {
                (c.path.split_last())
                    .is_some_and(|(last, outer)| outer == node.path && *last == step)
            };
            let there = self.spots_in(line).iter();
            let there = there.filter(|(_, s)| is_there(&s.cursor));
            let there = there.filter(|(_, s)| stops.contains(&s.cursor));
            let away = |s: &Spot| (s.x - spot.x).abs();
            let found = there.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)));
            return found.map(|(line, s)| Stand {
                cursor: s.cursor.clone(),
                line: *line,
            });
        }
        let next = line.checked_add_signed(by)?;
        self.nearest(stops, next, x, self.lines.get(next)?.base)
    }

    pub fn areas(&self, path: &[Step], range: &Range<usize>) -> Vec<Area> {
        let depth = path.len();
        let is_inside = |cursor: &Cursor| {
            cursor.path.get(..depth) == Some(path)
                && match cursor.path.get(depth) {
                    Some(step) => range.contains(&step.node),
                    None => range.start <= cursor.at && cursor.at <= range.end,
                }
        };
        let cells = path
            .first()
            .map_or(range.clone(), |step| step.node..step.node);
        let area = |line: usize| {
            let here = self.spots_in(line).iter().map(|(_, s)| s);
            let mut here = here.filter(|s| is_inside(&s.cursor));
            let first = here.next()?;
            let ends = here.fold((first.x, first.x), |(a, b), s| (a.min(s.x), b.max(s.x)));
            let Line { top, bottom, .. } = self.lines[line];
            let (y, bottom) = if path.is_empty() {
                (top, bottom)
            } else {
                (first.y - first.row_up, first.y + first.row_down)
            };
            Some(Area {
                line,
                x: ends.0,
                y,
                w: ends.1 - ends.0,
                h: bottom - y,
            })
        };
        let areas = self.lines_with(cells).filter_map(area);
        areas.filter(|area| area.w > 0.).collect()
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
