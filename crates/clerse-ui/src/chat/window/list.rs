//! The scroll list of a window's body: messages near the view are built, the rest are blanks of
//! their height (`heights`), and messages never laid out are measured beside the list, a few per
//! frame.

use super::blocks::{BlockHeights, MIN_BLOCKS, block_hash};
use super::heights::{Basis, Frame, Goal, Heights, OVERDRAW, Part, Plan};
use super::rows::RowList;
use super::*;
use crate::state::IdMap;
use clerse_theme::components::{BlockSeen, BlockSpan, Blocks, MD_BLOCK_GAP};

struct Pads {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    gap: f32,
    /// What the mark after the last row takes, with the room under it; 0: no mark.
    mark: f32,
}

/// Heights measured beside the list, for the next draw to take.
type Found = Rc<RefCell<Vec<(Basis, RowId, f32)>>>;

/// In the reply, or beside it (`BlockSpan::beside`) while a blank stood for it above the view or
/// below.
#[derive(Clone, Copy, PartialEq)]
enum Laid {
    Inside,
    Above,
    Below,
}

/// (basis, reply, block, hash of the block, height, where)
type BlocksFound = Rc<RefCell<Vec<(Basis, RowId, usize, u64, f32, Laid)>>>;

pub(super) struct MdSpan {
    pub span: Option<BlockSpan>,
    pub seen: BlockSeen,
}

/// Message `i` (with the blocks of it to build, if it is a long reply), or a blank this tall.
pub(super) enum Row {
    Item(usize, Option<MdSpan>),
    Blank(f64),
}

pub(super) struct Planned {
    rows: Vec<Row>,
    /// Room for the messages above the first of them, with the gap: the list has it outside its
    /// layout ([`ScrollHandle::set_room_above`]).
    above: f64,
    /// Some of it is blank, which may be what shows if gpui lands the list far from the planned
    /// offset.
    blanks: bool,
}

#[derive(Default)]
pub(super) struct ThreadList {
    pub(super) heights: Heights,
    /// The row versions the heights are of, and the ids they belong to.
    of: (Vec<RowId>, Vec<u64>),
    /// Child index in the scroll list, key.
    built: Vec<(usize, RowId)>,
    basis: Option<Basis>,
    found: Found,
    blocks: BlockHeights,
    blocks_found: BlocksFound,
    /// How much taller the blanks above the view in a long reply are than in the last frame.
    blocks_moved: f64,
    /// How much lower than its padding the list starts, less than a device pixel: a correction
    /// above the view scrolls by whole device pixels, and this takes up the rest, so no line moves
    /// against the next.
    lead: f64,
    /// Where the last frame that asked for another by [`redraw_after_jump`] was to land and landed.
    jumped: Rc<Cell<Option<(Pixels, Pixels)>>>,
    /// The long reply whose blocks had their turn in the last frame ([`ThreadList::rest`]).
    turn: Option<RowId>,
}

impl ThreadList {
    #[cfg(test)]
    pub(super) fn first_row_is(&mut self, h: f32, key: RowId) {
        let basis = self.basis.expect("the list was drawn");
        self.heights.laid(basis, key, h, false);
    }

    fn harvest(&mut self, scroll: &ScrollHandle) {
        if let Some(basis) = self.basis {
            for (child, key) in self.built.drain(..) {
                if let Some(h) = scroll.exact_height_of_item(child) {
                    (self.heights).laid(basis, key, h.into(), true);
                }
            }
        }
        for (basis, key, h) in self.found.borrow_mut().drain(..) {
            self.heights.laid(basis, key, h, false);
        }
        // It shows none of its blocks (hidden, or being edited): waiting for them has no end.
        if let Some(key) = self.turn.take()
            && !self.blocks_found.borrow().iter().any(|b| b.1 == key)
        {
            self.blocks.forget(key);
        }
        for (basis, key, i, hash, h, at) in self.blocks_found.borrow_mut().drain(..) {
            let by = self.blocks.laid(basis, key, i, hash, h).unwrap_or(0.);
            if at != Laid::Inside {
                self.heights.grow(basis, key, by);
            }
            if at == Laid::Above {
                self.blocks_moved += f64::from(by);
            }
        }
    }

    /// The zoom rests: messages with a height of another zoom are measured again. Long replies only
    /// once a scroll up may show them next, and then block by block.
    fn rest(&mut self, basis: Basis, frame: Frame, offset: f32, items: &[Item], block_gap: f32) {
        let (tops, margin) = (self.heights.tops(frame, offset), frame.view * OVERDRAW);
        let next = |heights: &Heights, i: usize| {
            let h = heights.px_at(i);
            tops[i] < -margin && tops[i] + h > -margin - frame.view
        };
        let up_next: Vec<usize> = (0..items.len())
            .filter(|i| long_reply(&items[*i]).is_some() && next(&self.heights, *i))
            .collect();
        (self.heights).rest(|i| long_reply(&items[i]).is_none() || up_next.contains(&i));
        for i in up_next.into_iter().rev() {
            let key = self.of.0[i];
            let near = (-margin - tops[i], frame.view + margin - tops[i]);
            let md = self.md_span(basis, key, &items[i], block_gap, near, frame.view);
            if md.is_some_and(|m| m.span.is_some_and(|s| !s.beside.is_empty())) {
                self.heights.in_parts(i);
                self.turn = Some(key);
                return;
            }
        }
    }

    /// `lo` to `hi`: px below its top; `reach`: how far above those to lay blocks out beside it
    /// ([`BlockHeights::beside`]; negative: none).
    fn md_span(
        &self,
        basis: Basis,
        key: RowId,
        it: &Item,
        gap: f32,
        (lo, hi): (f32, f32),
        reach: f32,
    ) -> Option<MdSpan> {
        let hashes: Rc<[u64]> = long_reply(it)?.iter().map(block_hash).collect();
        let mut span = self.blocks.span(basis, key, &hashes, gap, lo, hi);
        if let Some(s) = &mut span {
            s.beside = (self.blocks).beside(basis, key, &hashes, gap, &s.shown, reach);
        }
        let found = self.blocks_found.clone();
        let shown = span.as_ref().map(|s| s.shown.clone());
        Some(MdSpan {
            span,
            seen: Rc::new(move |i, h| {
                let at = match &shown {
                    Some(s) if i < s.start => Laid::Above,
                    Some(s) if i >= s.end => Laid::Below,
                    _ => Laid::Inside,
                };
                (found.borrow_mut()).push((basis, key, i, hashes[i], h.into(), at));
            }),
        })
    }

    fn rows(
        &self,
        (basis, frame): (Basis, Frame),
        plan: &Plan,
        tops: &[f32],
        items: &[Item],
        keys: &[RowId],
        block_gap: f32,
    ) -> Planned {
        let (view, margin) = (frame.view, frame.view * OVERDRAW);
        let mut blanks = false;
        let mut rows: Vec<_> = (plan.parts.iter())
            .map(|part| match part {
                Part::Item(i) => {
                    let top = tops.get(*i).copied().unwrap_or(0.);
                    let near = (-margin - top, view + margin - top);
                    let reach = if plan.in_parts == Some(*i) { view } else { -1. };
                    let md = self.md_span(basis, keys[*i], &items[*i], block_gap, near, reach);
                    blanks |= md.as_ref().is_some_and(|m| m.span.is_some());
                    Row::Item(*i, md)
                }
                Part::Blank(_, h) => {
                    blanks = true;
                    Row::Blank(*h)
                }
            })
            .collect();
        let mut above = 0.;
        if let Some(Row::Blank(h)) = rows.first() {
            above = h + f64::from(frame.gap);
            rows.remove(0);
        }
        Planned {
            rows,
            above,
            blanks,
        }
    }

    fn update(&mut self, basis: Basis, rows: &RowList, guess: impl Fn(usize) -> f32) {
        let (ids, versions) = (rows.ids(), rows.versions());
        if self.of.0 == ids && self.of.1 == versions {
            self.heights.update(basis, ids, |_| false, guess);
            return;
        }
        if self.of.0 != ids {
            self.blocks.retain(ids);
        }
        let of = std::mem::take(&mut self.of);
        let was = std::cell::OnceCell::new();
        let changed = |i: usize| {
            if of.0.get(i) == Some(&ids[i]) {
                return of.1[i] != versions[i];
            }
            let was: &IdMap<RowId, u64> =
                was.get_or_init(|| (of.0.iter().copied()).zip(of.1.iter().copied()).collect());
            was.get(&ids[i]) != Some(&versions[i])
        };
        self.heights.update(basis, ids, changed, guess);
        self.of = (ids.to_vec(), versions.to_vec());
    }
}

fn long_reply(it: &Item) -> Option<&Blocks> {
    match it {
        Item::Assistant { blocks, .. } if blocks.len() >= MIN_BLOCKS => Some(blocks),
        _ => None,
    }
}

/// gpui settles the scroll offset when it lays the list out, and asks for no further draw. Placed
/// after the list, this draws the window once more if it landed `margin` or more from the plan, where
/// blanks may show; not twice for the same landing, or it would for ever.
fn redraw_after_jump(
    scroll: ScrollHandle,
    planned: Pixels,
    margin: Pixels,
    jumped: Rc<Cell<Option<(Pixels, Pixels)>>>,
) -> AnyElement {
    canvas(
        move |_, window, cx| {
            let landed = scroll.offset().y;
            let jump = ((landed - planned).abs() >= margin).then_some((planned, landed));
            if jumped.replace(jump) != jump && jump.is_some() {
                redraw(window, cx);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
    .into_any_element()
}

/// After this frame: a notify inside a draw reaches no observer (gpui `invalidate_view`).
fn redraw(window: &Window, cx: &mut App) {
    let view = window.current_view();
    cx.defer(move |cx| cx.notify(view));
}

/// More than any row's negative top margin (px at 1x).
const MEASURE_ROOM: f32 = 100.;

/// Lays `batch` out without drawing it, and puts the heights in `found`; then the window draws
/// again to use them.
fn measure_beside(
    batch: Vec<(RowId, AnyElement)>,
    basis: Basis,
    pad_x: Pixels,
    found: Found,
) -> AnyElement {
    canvas(
        move |b, window, cx| {
            let w = (b.size.width - pad_x).max(px(1.));
            let space = gpui::size(
                gpui::AvailableSpace::Definite(w),
                gpui::AvailableSpace::MinContent,
            );
            // A row's margins count in its height; a padding above it takes up the negative ones.
            let room = px(MEASURE_ROOM * basis.scale);
            for (key, el) in batch {
                let mut row = (div().w(w).pt(room).flex().flex_col().child(el)).into_any_element();
                let layout = row.request_layout(window, cx);
                window.compute_layout(layout, space, cx);
                let h = window.exact_layout_size(layout).height - room;
                found.borrow_mut().push((basis, key, h.into()));
            }
            redraw(window, cx);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

impl ThreadWindow {
    fn list_pads(&self, big: bool) -> Pads {
        let (gap, mark) = (item_gap(big), TAIL_MARK + TAIL_MARK_BELOW);
        if self.rows_are(Rows::Output) {
            return Pads {
                left: SHELL_PAD_X,
                right: SHELL_PAD_X,
                top: SHELL_PAD_Y,
                bottom: SHELL_PAD_Y,
                gap: 0.,
                mark: 0.,
            };
        }
        if !big {
            return Pads {
                left: 15.,
                right: 44.,
                top: LIST_BAND + 14.,
                bottom: 12.,
                gap,
                mark,
            };
        }
        let c = self.reading();
        let plan = matches!(&self.win.body, Body::Thread { items, .. }
            if items.iter().any(|i| i.plan_card().is_some()));
        Pads {
            left: c.left,
            right: c.right,
            top: LIST_BAND + if plan { PLAN_FLOAT_ROOM } else { 14. },
            bottom: 30.,
            gap,
            mark,
        }
    }

    pub(super) fn rows_are(&self, r: Rows) -> bool {
        self.look().is_some_and(|l| l.rows == r)
    }

    /// Its own, or full screen's.
    pub(super) fn body_width(&self) -> f32 {
        self.rect().w / self.win.scale - 2. * WINDOW_BORDER
    }

    /// How wide the rows are; `column`: the reading column, in a window that has one.
    pub(super) fn row_width(&self, big: bool, column: Option<f32>) -> f32 {
        column.unwrap_or_else(|| {
            let pads = self.list_pads(big);
            self.body_width() - pads.left - pads.right
        })
    }

    pub(super) fn reading(&self) -> ReadingColumn {
        reading_column(self.body_width(), self.expanded.is_some())
    }

    /// `children`, `above` px lower than its padding, with the Body clamp probe outside it.
    fn scroll_area(&self, children: Vec<AnyElement>, big: bool, above: f64) -> gpui::Div {
        let id = self.win.id;
        let pads = self.list_pads(big);
        let pixel = f64::from(self.scale_factor);
        let room = (above * pixel).floor().max(0.);
        self.scroll.set_room_above(room as u32);
        let part = (above - room / pixel) as f32;
        let list = div()
            .id(("scroll", id as usize))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(u(pads.gap))
            .pl(u(pads.left))
            .pr(u(pads.right))
            .pt(px(pads.top * self.laid_out_zoom + part));
        div()
            .relative()
            .child(probe(&self.anchors, Anchor::Body(id)))
            .child(list.children(children))
    }

    pub(super) fn thread_list(&self, items: &[Item], big: bool, column: Option<f32>) -> gpui::Div {
        let list = &mut *self.list.borrow_mut();
        let k = self.laid_out_zoom;
        let size = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
        let basis = Basis {
            scale: k,
            width: self.rect().w / self.win.scale,
            big,
            column: column.is_some(),
        };
        list.harvest(&self.scroll);
        let chars = ((basis.width / (size * 0.5)) as usize).max(1);
        list.update(basis, &self.rows, |i| {
            text_rows(&items[i], chars) as f32 * size * PROSE_LINE * k
        });

        let pads = self.list_pads(big);
        let laid_out = f32::from(self.scroll.bounds().size.height);
        let mut frame = Frame {
            pad_top: (f64::from(pads.top * k) + list.lead) as f32,
            pad_bottom: (pads.bottom + pads.gap + pads.mark) * k,
            gap: pads.gap * k,
            view: if laid_out > 0. {
                laid_out
            } else {
                self.window_h
            },
        };
        let mut from = self.scroll.offset();
        let moved = list.heights.shift(frame, from.y.into())
            + list.heights.take_pushed()
            + std::mem::take(&mut list.blocks_moved);
        let pixel = f64::from(self.scale_factor);
        let by = ((moved - list.lead) * pixel).round();
        list.lead += by / pixel - moved;
        frame.pad_top = (f64::from(pads.top * k) + list.lead) as f32;
        if by != 0. && !self.follow_tail {
            from.y = px((((f64::from(from.y) * pixel).round() - by) / pixel) as f32);
            self.scroll.set_offset(from);
        }
        let card = self.first_card();
        let show = self.scroll_to.take();
        let mut at = list.heights.offset(
            frame,
            match (card, show) {
                (Some(i), _) => Goal::Start(i),
                _ if self.follow_tail => Goal::Tail,
                (_, Some(i)) => Goal::Show(i, from.y.into()),
                (_, None) => Goal::Stay(from.y.into()),
            },
        );
        let tail = list.heights.offset(frame, Goal::Tail);
        let to_tail = card.is_none() && show.is_some() && at <= tail + frame.pad_bottom;
        if to_tail {
            at = tail;
            self.at_tail.set(true);
            self.scroll.scroll_to_bottom();
        }
        let block_gap = size * MD_BLOCK_GAP * k;
        if self.zoom_rests {
            list.rest(basis, frame, at, items, block_gap);
        }
        let plan = list
            .heights
            .plan(frame, at, card.or(show), |i| match &items[i] {
                Item::User { blocks, .. } | Item::Assistant { blocks, .. } => blocks.len().max(1),
                _ => 1,
            });
        let tops = list.heights.tops(frame, at);
        let margin = frame.view * OVERDRAW;

        let draw =
            |i: usize, md: Option<MdSpan>, drawn: bool| self.item(items, i, big, column, md, drawn);
        let planned = list.rows(
            (basis, frame),
            &plan,
            &tops,
            items,
            self.rows.ids(),
            block_gap,
        );
        let mut rows: Vec<AnyElement> = vec![];
        for row in planned.rows {
            let el = match row {
                Row::Item(i, md) => {
                    if card == Some(i) {
                        // To this mark, not to the card: that would be under the fade at the list's
                        // top.
                        self.scroll.scroll_to_top_of_item(rows.len());
                        let mark = div()
                            .flex_none()
                            .mt(u(-pads.top))
                            .mb(u(pads.top - pads.gap));
                        rows.push(mark.into_any_element());
                    } else if show == Some(i) && !to_tail {
                        self.scroll.scroll_to_item(rows.len());
                    }
                    list.built.push((rows.len(), self.rows.ids()[i]));
                    self.held_row(
                        i,
                        &items[i],
                        big,
                        self.arriving(i, &items[i], big, draw(i, md, true)),
                    )
                }
                Row::Blank(h) => div().flex_none().h(px(h as f32)).into_any_element(),
            };
            rows.push(el);
        }
        rows.push(
            div()
                .flex_none()
                .w(u(TAIL_MARK))
                .h(u(pads.mark + pads.bottom))
                .debug_selector(|| "tail-mark".into())
                .children(
                    (pads.mark > 0.).then(|| div().size(u(TAIL_MARK)).child(self.tail_mark())),
                )
                .into_any_element(),
        );
        list.basis = Some(basis);
        let beside = (!plan.measure.is_empty()).then(|| {
            let batch = (plan.measure.iter())
                .map(|&i| {
                    let key = self.rows.ids()[i];
                    let nowhere = (f32::INFINITY, f32::INFINITY);
                    let md = list.md_span(basis, key, &items[i], block_gap, nowhere, -1.);
                    (key, draw(i, md, false))
                })
                .collect();
            let pad_x = px((pads.left + pads.right) * k);
            measure_beside(batch, basis, pad_x, list.found.clone())
        });
        let more = (plan.in_parts.is_some() || plan.pushes).then(|| {
            canvas(|_, window, cx| redraw(window, cx), |_, _, _, _| {})
                .absolute()
                .size_0()
        });
        let recheck = planned.blanks.then(|| {
            let jumped = list.jumped.clone();
            redraw_after_jump(self.scroll.clone(), px(at), px(margin), jumped)
        });
        self.scroll_area(rows, big, list.lead + planned.above)
            .children(beside)
            .children(more)
            .children(recheck)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_theme::components::Block;

    const BASIS: Basis = Basis {
        scale: 1.,
        width: 500.,
        big: true,
        column: true,
    };
    const FRAME: Frame = Frame {
        pad_top: 10.,
        pad_bottom: 10.,
        gap: 5.,
        view: 400.,
    };

    #[test]
    fn the_blocks_left_out_of_a_long_reply_count_as_blanks() {
        let key: RowId = (1, 0, 0);
        let blocks = vec![Block::Paragraph(vec![]); 100];
        let mut list = ThreadList::default();
        list.heights.update(BASIS, &[key], |_| false, |_| 50.);
        list.heights.laid(BASIS, key, 100. * 40. + 99. * 10., false);
        for (i, b) in blocks.iter().enumerate() {
            list.blocks.laid(BASIS, key, i, block_hash(b), 40.);
        }
        let items = [Item::Assistant {
            blocks: blocks.into(),
            attachments: vec![],
            streaming: false,
            after: Default::default(),
        }];
        let plan = list.heights.plan(FRAME, 0., None, |_| 1);
        assert_eq!(plan.parts, vec![Part::Item(0)], "one message, built");
        let tops = list.heights.tops(FRAME, 0.);
        let planned = list.rows((BASIS, FRAME), &plan, &tops, &items, &[key], 10.);
        let Row::Item(0, Some(md)) = &planned.rows[0] else {
            panic!("the reply is built by blocks");
        };
        assert!(md.span.is_some(), "only the blocks near the top are built");
        assert!(
            planned.blanks,
            "its other blocks are blanks a jump can land on"
        );
    }
}
