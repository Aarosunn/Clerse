//! The scroll list of a window's body. A thread's messages go through `heights`: those near the
//! view are built, the rest are blanks of their height, and messages never laid out are measured
//! beside the list, a few per frame.

use super::blocks::{BlockHeights, MIN_BLOCKS, block_hash};
use super::heights::{Basis, Frame, Goal, Heights, OVERDRAW, Part, Plan};
use super::rows::RowList;
use super::*;
use crate::state::IdMap;
use clerse_theme::components::{BlockSeen, BlockSpan, Blocks, MD_BLOCK_GAP};

/// The list's padding in design px.
struct Pads {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    /// Between two rows.
    gap: f32,
    /// What the mark after the last row takes, with the room under it; 0: no mark.
    mark: f32,
}

/// Heights measured beside the list, for the next draw to take.
type Found = Rc<RefCell<Vec<(Basis, RowId, f32)>>>;

/// Where a long reply's block was laid out: in the reply, or beside it (`BlockSpan::beside`)
/// while a blank stood for it above the view or below.
#[derive(Clone, Copy, PartialEq)]
enum Laid {
    Inside,
    Above,
    Below,
}

/// Block heights a long reply's blocks reported as they were laid out: (basis, reply, block,
/// hash of the block, height, where).
type BlocksFound = Rc<RefCell<Vec<(Basis, RowId, usize, u64, f32, Laid)>>>;

/// Which blocks of a long reply to build, and where they report their heights.
pub(super) struct MdSpan {
    pub span: Option<BlockSpan>,
    pub seen: BlockSeen,
}

/// One child of a frame's scroll list: message `i` (with the blocks of it to build, if it is a
/// long reply), or a blank this tall standing for messages out of view.
pub(super) enum Row {
    Item(usize, Option<MdSpan>),
    Blank(f64),
}

/// A frame's children of the scroll list.
pub(super) struct Planned {
    rows: Vec<Row>,
    /// Room for the messages above the first of them, with the gap: the list has it outside its
    /// layout ([`ScrollHandle::set_room_above`]).
    above: f64,
    /// Some of it is blank: runs of messages or blocks of a long reply that the list leaves out, one of
    /// which may be what shows if gpui lands the list far from the planned offset.
    blanks: bool,
}

/// What a thread's list keeps between frames.
#[derive(Default)]
pub(super) struct ThreadList {
    pub(super) heights: Heights,
    /// The row versions the heights are of, and the ids they belong to.
    of: (Vec<RowId>, Vec<u64>),
    /// The last frame's built messages: child index in the scroll list, key.
    built: Vec<(usize, RowId)>,
    basis: Option<Basis>,
    found: Found,
    /// The blocks of long replies (`blocks`).
    blocks: BlockHeights,
    blocks_found: BlocksFound,
    /// How much taller the blanks above the view in a long reply are than in the last frame.
    blocks_moved: f64,
    /// How much lower than its padding the list starts, less than a device pixel: when messages above
    /// the view turn out taller, it scrolls by whole device pixels to keep what shows in place, and
    /// this takes up the rest. So what shows stands as far between two pixels as before, and none of
    /// its lines moves against the next.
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

    /// Take the heights the last frame laid out, in the list and beside it.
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

    /// The zoom rests: messages with a height of another zoom are measured again. Long replies
    /// only once a scroll up may show them next, and then block by block: all of one is much to
    /// lay out, and what is further off or below does not move what shows.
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

    /// The blocks of reply `key` to build when the view runs from `lo` to `hi` px below its top,
    /// if it is long enough to build only some; and to lay out beside it, up to `reach` px above
    /// those ([`BlockHeights::beside`]; negative: none).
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

    /// This frame's children of the scroll list as `plan` lays them out from `tops` (each
    /// message's top below the view's), with the blocks to build of each long reply in or within
    /// the overdraw margin of `frame`'s view (blocks `block_gap` apart).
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

    /// Bring the heights to this frame's rows: a height is good for the version it was taken at.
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
        // Most rows stand where they stood: the others are looked for.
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

/// The blocks of a reply long enough to build only some.
fn long_reply(it: &Item) -> Option<&Blocks> {
    match it {
        Item::Assistant { blocks, .. } if blocks.len() >= MIN_BLOCKS => Some(blocks),
        _ => None,
    }
}

/// A plan goes by the offset the list is expected to land on; gpui settles the real one when it
/// lays the list out, and asks for no further draw. Placed after the list, this sees where it
/// landed: `margin` or more from the plan, blanks may be in view, so the window draws once more; but
/// not when the last time (`jumped`) it was the same, or it would for ever.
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

/// Draw the current view again after this frame (a notify inside a draw is lost).
fn redraw(window: &Window, cx: &mut App) {
    let view = window.current_view();
    cx.defer(move |cx| cx.notify(view));
}

/// Room above a row measured beside the list, more than any row's negative top margin (px at
/// 1x).
const MEASURE_ROOM: f32 = 100.;

/// Lays `batch` out in a column as wide as the list's less `pad_x`, without drawing it, and puts
/// the heights in `found`; then the window draws again to use them.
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
            // A row's margins count in its height; a padding above it takes up the negative
            // ones (a hidden reply's line is pulled up into the gap above it).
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
            // Small windows keep a lane free on the right (canvas-1 text stops 44 px short).
            return Pads {
                left: 15.,
                right: 44.,
                // Clear of the list's top band and fade (`ui::list_fade`).
                top: LIST_BAND + 14.,
                bottom: 12.,
                gap,
                mark,
            };
        }
        let c = self.reading();
        // UX page `.cwin-msgs`: 14 px under the 14 px band at the body's top (46 px while the
        // floating plan card shows, so it never covers the first message), 30 px at the end.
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

    /// The width inside its border of the window as it is drawn (its own, or full screen's).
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

    /// The selected window's reading column: at most 680 px, or 80% of a full screen.
    pub(super) fn reading(&self) -> ReadingColumn {
        reading_column(self.body_width(), self.expanded.is_some())
    }

    /// The scroll container holding `children`, `above` px lower than its padding, with the Body clamp
    /// probe outside it.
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
            // No bottom padding: the end mark's row holds the room under the last message.
            .pt(px(pads.top * self.laid_out_zoom + part));
        div()
            .relative()
            .child(probe(&self.anchors, Anchor::Body(id)))
            .child(list.children(children))
    }

    /// The thread's scroll list, with what it leaves to measure or check after layout.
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
        // Half the type size is about a character's width.
        let chars = ((basis.width / (size * 0.5)) as usize).max(1);
        list.update(basis, &self.rows, |i| {
            text_rows(&items[i], chars) as f32 * size * PROSE_LINE * k
        });

        let pads = self.list_pads(big);
        let laid_out = f32::from(self.scroll.bounds().size.height);
        let mut frame = Frame {
            pad_top: (f64::from(pads.top * k) + list.lead) as f32,
            // The mark after the last message is part of the space below it.
            pad_bottom: (pads.bottom + pads.gap + pads.mark) * k,
            gap: pads.gap * k,
            view: if laid_out > 0. {
                laid_out
            } else {
                self.window_h
            },
        };
        let mut from = self.scroll.offset();
        let moved =
            list.heights.shift(frame, from.y.into()) + std::mem::take(&mut list.blocks_moved);
        // In device pixels.
        let pixel = f64::from(self.scale_factor);
        let by = ((moved - list.lead) * pixel).round();
        list.lead += by / pixel - moved;
        frame.pad_top = (f64::from(pads.top * k) + list.lead) as f32;
        if by != 0. && !self.follow_tail {
            // It is drawn scrolled by whole ones; a part of one, far down, is not exact, and
            // would sometimes round it to the next.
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
        // The last message in view is the end: what is left below it is the mark.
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
                        // The list goes to this mark, not to the card: that would be under the fade
                        // at the list's top. It takes no room: as far up as the first message
                        // stands from the top, and as far down again.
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
        // The mark at the end, left-aligned under the last message.
        rows.push(
            div()
                .flex_none()
                .w(u(TAIL_MARK))
                // Its own height holds the room under it: a scroll container leaves its bottom
                // padding and its last child's bottom margin out of what it scrolls.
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
                    // Nothing of it is near: blocks with a known height stand in as a blank.
                    let nowhere = (f32::INFINITY, f32::INFINITY);
                    let md = list.md_span(basis, key, &items[i], block_gap, nowhere, -1.);
                    (key, draw(i, md, false))
                })
                .collect();
            let pad_x = px((pads.left + pads.right) * k);
            measure_beside(batch, basis, pad_x, list.found.clone())
        });
        // The blocks of the next frame's turn, or what was waiting for these.
        let more = plan.in_parts.is_some().then(|| {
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

    /// A chat of one long reply has no blank message, but its blocks out of view are
    /// blanks; a jump that lands far from the plan must still draw again, or the view stays on
    /// a block blank.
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
