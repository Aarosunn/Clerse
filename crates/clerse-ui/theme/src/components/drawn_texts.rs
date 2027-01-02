use super::over_words::end_and_shift;
use gpui::{Bounds, Pixels, Point, TextAlign, TextLayout, point};
use std::{cell::RefCell, ops::Range, rc::Rc};

pub(super) const CODE_EDGE: char = '\u{202f}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub text: usize,
    pub at: usize,
}

#[derive(Default)]
struct DrawnText {
    layout: TextLayout,
    align: TextAlign,
    code_edges: Vec<usize>,
    links: Vec<Range<usize>>,
}

impl DrawnText {
    fn if_left_aligned(&self, p: Point<Pixels>) -> Point<Pixels> {
        let shift = end_and_shift(&self.layout, self.align, p.y).map_or(Pixels::ZERO, |(_, s)| s);
        point(p.x - shift, p.y)
    }

    fn written(&self, drawn: usize) -> usize {
        let before = self.code_edges.iter().filter(|e| **e < drawn).count();
        drawn - before * CODE_EDGE.len_utf8()
    }

    fn drawn(&self, written: usize) -> usize {
        let drawn = self.code_edges.iter().fold(written, |at, edge| {
            at + if *edge <= at { CODE_EDGE.len_utf8() } else { 0 }
        });
        drawn.min(self.layout.len())
    }

    fn nearer_side(&self, p: Point<Pixels>) -> usize {
        let p = self.if_left_aligned(p);
        let at = match self.layout.index_for_position(p) {
            Ok(at) => at,
            Err(end) => return end,
        };
        let under_pointer = self.layout.text()[at..].chars().next();
        let after = at + under_pointer.map_or(0, char::len_utf8);
        let sides = (self.layout.position_for_index(at))
            .zip(self.layout.position_for_index(after))
            .filter(|(left, right)| left.y == right.y);
        match sides {
            Some((left, right)) if right.x - p.x < p.x - left.x => after,
            _ => at,
        }
    }
}

enum Part {
    Text(DrawnText),
    Figure(Bounds<Pixels>),
}

impl Part {
    fn off(&self, p: Point<Pixels>) -> (Pixels, Pixels) {
        let b = match self {
            Part::Text(t) => t.layout.bounds(),
            Part::Figure(bounds) => *bounds,
        };
        let past =
            |at: Pixels, from: Pixels, to: Pixels| (from - at).max(at - to).max(Pixels::ZERO);
        (
            past(p.y, b.top(), b.bottom()),
            past(p.x, b.left(), b.right()),
        )
    }
}

#[derive(Default)]
struct Drawn {
    first: usize,
    parts: Vec<Part>,
}

impl Drawn {
    fn part(&self, place: Place) -> Option<&Part> {
        self.parts.get(place.text.checked_sub(self.first)?)
    }
}

#[derive(Clone, Default)]
pub struct DrawnTexts(Rc<RefCell<Drawn>>);

pub(super) struct TextSlot {
    texts: DrawnTexts,
    nth: usize,
}

impl TextSlot {
    pub(super) fn fill(
        self,
        layout: &TextLayout,
        align: TextAlign,
        code_edges: Vec<usize>,
        links: Vec<Range<usize>>,
    ) {
        self.texts.0.borrow_mut().parts[self.nth] = Part::Text(DrawnText {
            layout: layout.clone(),
            align,
            code_edges,
            links,
        });
    }
}

pub struct SourceSlot(DrawnTexts, usize);

impl SourceSlot {
    pub fn has_figure(&self, bounds: Bounds<Pixels>) {
        self.0.0.borrow_mut().parts[self.1] = Part::Figure(bounds);
    }
}

impl DrawnTexts {
    pub(super) fn start_at(&self, first: usize) {
        let mut drawn = self.0.borrow_mut();
        drawn.first = first;
        drawn.parts.clear();
    }

    pub(super) fn next(&self) -> TextSlot {
        let parts = &mut self.0.borrow_mut().parts;
        parts.push(Part::Text(DrawnText::default()));
        TextSlot {
            texts: self.clone(),
            nth: parts.len() - 1,
        }
    }

    pub(super) fn newest(&self) -> Option<SourceSlot> {
        let nth = self.0.borrow().parts.len().checked_sub(1)?;
        Some(SourceSlot(self.clone(), nth))
    }

    pub fn is_link(&self, p: Point<Pixels>) -> bool {
        self.0.borrow().parts.iter().any(|part| {
            let Part::Text(t) = part else { return false };
            let at = t.layout.index_for_position(t.if_left_aligned(p));
            t.layout.bounds().contains(&p)
                && at.is_ok_and(|at| t.links.iter().any(|l| l.contains(&at)))
        })
    }

    pub fn nearest(&self, p: Point<Pixels>) -> Option<Place> {
        let drawn = self.0.borrow();
        let parts = drawn.parts.iter().enumerate();
        let (nth, part) = parts.min_by_key(|(_, part)| part.off(p))?;
        Some(Place {
            text: drawn.first + nth,
            at: match part {
                Part::Text(t) => t.written(t.nearer_side(p)),
                Part::Figure(_) => 0,
            },
        })
    }

    pub fn row_of(&self, place: Place) -> Option<Range<Pixels>> {
        let drawn = self.0.borrow();
        match drawn.part(place)? {
            Part::Text(t) => {
                let top = t.layout.position_for_index(t.drawn(place.at))?.y;
                Some(top..top + t.layout.line_height())
            }
            Part::Figure(bounds) => Some(bounds.top()..bounds.top()),
        }
    }

    pub fn is_figure(&self, place: Place) -> bool {
        matches!(self.0.borrow().part(place), Some(Part::Figure(_)))
    }

    pub fn middle_of_line(&self, place: Place) -> Option<Pixels> {
        self.row_of(place).map(|row| (row.start + row.end) / 2.)
    }
}
