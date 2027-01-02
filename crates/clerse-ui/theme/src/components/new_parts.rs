use super::markdown::{Block, Inline};
use super::*;
use crate::motion;
use gpui::{App, IntoElement, RenderOnce, Styled, Window, fill, live};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

pub fn same_ends<T: PartialEq>(
    was: impl DoubleEndedIterator<Item = T> + Clone,
    now: impl DoubleEndedIterator<Item = T> + Clone,
) -> (usize, usize) {
    let same = |(a, b): &(T, T)| a == b;
    let head = was.clone().zip(now.clone()).take_while(same).count();
    let most = was.clone().count().min(now.clone().count()) - head;
    let ends = was.rev().zip(now.rev());
    (head, ends.take(most).take_while(same).count())
}

#[derive(PartialEq, Eq, Hash)]
enum Part<'a> {
    Whole(&'a Block),
    Item {
        ordered: bool,
        task: Option<bool>,
        words: &'a [Inline],
    },
    Row {
        head: bool,
        cells: &'a [Vec<Inline>],
    },
}

type DeepPart<'a> = (usize, Part<'a>);

fn parts<'a>(b: &'a Block, depth: usize, out: &mut Vec<DeepPart<'a>>) {
    match b {
        Block::List { ordered, items, .. } => {
            for item in items {
                let rest = match item.blocks.split_first() {
                    Some((Block::Paragraph(words), rest)) => {
                        let (ordered, task) = (*ordered, item.task);
                        let part = Part::Item {
                            ordered,
                            task,
                            words,
                        };
                        out.push((depth, part));
                        rest
                    }
                    _ => &item.blocks,
                };
                rest.iter().for_each(|b| parts(b, depth + 1, out));
            }
        }
        Block::Quote(inner) => inner.iter().for_each(|b| parts(b, depth + 1, out)),
        Block::Table(t) => {
            let row = |head, cells| (depth, Part::Row { head, cells });
            out.push(row(true, &t.header));
            out.extend(t.rows.iter().map(|cells| row(false, cells)));
        }
        Block::FileHead(_)
        | Block::Paragraph(_)
        | Block::Heading { .. }
        | Block::CodeBlock { .. }
        | Block::Rule
        | Block::Formula(_)
        | Block::Sprig(_) => out.push((depth, Part::Whole(b))),
    }
}

fn parts_of(b: &Block) -> Vec<DeepPart<'_>> {
    let mut found = vec![];
    parts(b, 0, &mut found);
    found
}

type NewSince = Rc<[Option<Instant>]>;

fn shines(since: Instant) -> bool {
    motion::new_part_light(motion::since(since)) > 0.
}

#[derive(Clone, Default)]
pub struct NewParts {
    by_block: Rc<HashMap<usize, NewSince>>,
}

impl NewParts {
    pub fn after(&self, was: &Blocks, now: &Blocks) -> Self {
        self.diff(was, now, Some(motion::now()))
    }

    pub fn keep(&self, was: &Blocks, now: &Blocks) -> Self {
        if self.is_empty() {
            return Self::default();
        }
        self.diff(was, now, None)
    }

    fn diff(&self, was: &Blocks, now: &Blocks, added: Option<Instant>) -> Self {
        let mut old = vec![];
        for (i, b) in was.iter().enumerate() {
            let since = self.by_block.get(&i);
            let since = |nth: usize| {
                since
                    .and_then(|s| s.get(nth).copied().flatten())
                    .filter(|at| shines(*at))
            };
            let parts = parts_of(b).into_iter().enumerate();
            old.extend(parts.map(|(nth, part)| (part, since(nth))));
        }
        let new: Vec<_> = (now.iter().enumerate())
            .flat_map(|(i, b)| parts_of(b).into_iter().map(move |part| (part, i)))
            .collect();
        let (head, tail) = same_ends(old.iter().map(|(p, _)| p), new.iter().map(|(p, _)| p));
        let (old_tail, new_tail) = (old.len() - tail, new.len() - tail);
        let mut known: HashMap<_, Vec<_>> = HashMap::new();
        for (part, since) in old[head..old_tail].iter().rev() {
            known.entry(part).or_default().push(*since);
        }
        let mut by_block: HashMap<usize, Vec<_>> = HashMap::new();
        for (nth, (part, block)) in new.iter().enumerate() {
            let since = if nth < head {
                old[nth].1
            } else if nth >= new_tail {
                old[nth - new_tail + old_tail].1
            } else {
                let same = known.get_mut(part).and_then(Vec::pop);
                same.unwrap_or(added)
            };
            by_block.entry(*block).or_default().push(since);
        }
        by_block.retain(|_, since| since.iter().any(Option::is_some));
        let by_block = by_block.into_iter().map(|(i, since)| (i, since.into()));
        NewParts {
            by_block: Rc::new(by_block.collect()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.by_block.is_empty()
    }

    pub(super) fn that_shine(&self, block: usize) -> Option<NextLight> {
        let since = self.by_block.get(&block)?;
        let is_lit = since.iter().flatten().any(|at| shines(*at));
        is_lit.then(|| NextLight {
            since: since.clone(),
            next: Cell::new(0),
        })
    }
}

pub(super) struct NextLight {
    since: NewSince,
    next: Cell<usize>,
}

impl NextLight {
    pub(super) fn take(&self) -> Option<Light> {
        let nth = self.next.replace(self.next.get() + 1);
        let since = self.since.get(nth)?.filter(|at| shines(*at))?;
        Some(Light { since, radius: 0. })
    }
}

#[derive(IntoElement)]
pub(super) struct Light {
    since: Instant,
    radius: f32,
}

impl Light {
    pub(super) fn rounded(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for Light {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let radius = u(self.radius).to_pixels(window.rem_size());
        let paint = live(move |bounds, window, _| {
            let strength = motion::new_part_light(motion::since(self.since));
            if strength == 0. {
                return;
            }
            let light = color_a(NEW_PART_A).opacity(strength);
            window.paint_quad(fill(bounds, light).corner_radii(radius));
            if !motion::disabled() {
                window.request_animation_frame();
            }
        });
        paint.absolute().inset_0()
    }
}
