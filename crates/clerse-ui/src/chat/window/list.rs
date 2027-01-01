use super::blocks::{BlockHeights, MIN_BLOCKS, block_hash, block_look};
use super::heights::{Basis, Frame, Goal, Heights, OVERDRAW, Part, Plan};
use super::*;
use crate::canvas::scene::PermissionCard;
use crate::state::IdMap;
use clerse_theme::components::{BlockSeen, BlockSpan, Blocks, MD_BLOCK_GAP};

struct Pads {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    gap: f32,
    mark: f32,
}

type Found = Rc<RefCell<Vec<(Basis, RowId, f32)>>>;

#[derive(Clone, Copy, PartialEq)]
enum Laid {
    Inside,
    Above,
    Below,
}

struct FoundBlock {
    basis: Basis,
    row: RowId,
    block: usize,
    hash: u64,
    look: u64,
    height: f32,
    at: Laid,
}

type InBlocks<'a> = (&'a Blocks, &'a [(SharedString, ui::FormulaFix)]);

type BlocksFound = Rc<RefCell<Vec<FoundBlock>>>;

pub(super) struct MdSpan {
    pub span: Option<BlockSpan>,
    pub seen: BlockSeen,
    changed_above: bool,
}

#[derive(Clone, Copy)]
struct Near {
    from: f32,
    to: f32,
    seen_from: f32,
}

pub(super) enum Row {
    Item(usize, Option<MdSpan>),
    Blank(f64),
}

pub(super) struct Planned {
    rows: Vec<Row>,
    above: f64,
    blanks: bool,
    changed_above: bool,
}

#[derive(Default)]
pub(super) struct ThreadList {
    pub(super) heights: Heights,
    of: (Vec<RowId>, Vec<u64>),
    built: Vec<(usize, RowId, f32)>,
    frame: Option<Frame>,
    basis: Option<Basis>,
    found: Found,
    blocks: BlockHeights,
    blocks_found: BlocksFound,
    blocks_moved: f64,
    lead: f64,
    jumped: Rc<Cell<Option<(Pixels, Pixels)>>>,
    turn: Option<RowId>,
}

impl ThreadList {
    #[cfg(test)]
    pub(super) fn first_row_is(&mut self, h: f32, key: RowId) {
        let basis = self.basis.expect("the list was drawn");
        self.heights.laid(basis, key, h, false);
    }

    pub(super) fn on_screen(&self, i: usize, offset: f32) -> Option<(f32, f32)> {
        let f = self.frame.filter(|_| !self.heights.is_gone(i))?;
        Some((
            self.heights.tops(f, offset)[i],
            self.heights.shown(i, f.gap),
        ))
    }

    pub(super) fn read_at(&self, offset: f32, end: bool, above: f32) -> Option<(RowId, f32)> {
        let f = self.frame?;
        let (there, bottom) = self.all_on_screen(offset)?;
        let last = there.last().copied();
        if end {
            return last.map(|(key, _)| (key, bottom - f.gap));
        }
        let band = f.pad_top - above;
        there.into_iter().find(|(_, top)| *top >= band).or(last)
    }

    pub(super) fn frame(&self) -> Option<Frame> {
        self.frame
    }

    pub(super) fn all_on_screen(&self, offset: f32) -> Option<(Vec<(RowId, f32)>, f32)> {
        let f = self.frame?;
        let tops = self.heights.tops(f, offset);
        let there = (self.of.0.iter().zip(tops).enumerate())
            .filter(|(i, _)| !self.heights.is_gone(*i))
            .map(|(_, (key, top))| (*key, top));
        Some((there.collect(), self.heights.end(f, offset)))
    }

    fn harvest(&mut self, scroll: &ScrollHandle) {
        if let Some(basis) = self.basis {
            for (child, key, extra) in self.built.drain(..) {
                if let Some(h) = scroll.exact_height_of_item(child) {
                    (self.heights).laid(basis, key, f32::from(h) - extra, true);
                }
            }
        }
        for (basis, key, h) in self.found.borrow_mut().drain(..) {
            self.heights.laid(basis, key, h, false);
        }
        if let Some(key) = self.turn.take()
            && !self.blocks_found.borrow().iter().any(|b| b.row == key)
        {
            self.blocks.forget(key);
        }
        for b in self.blocks_found.borrow_mut().drain(..) {
            let by = (self.blocks.laid(b.basis, b.row, b.block, b.hash, b.height)).unwrap_or(0.);
            self.blocks.looks(b.row, b.block, b.look);
            if b.at != Laid::Inside {
                self.heights.grow(b.basis, b.row, by);
            }
            if b.at == Laid::Above {
                self.blocks_moved += f64::from(by);
            }
        }
    }

    fn rest<'a>(
        &mut self,
        basis: Basis,
        frame: Frame,
        offset: f32,
        in_blocks: impl Fn(usize) -> Option<InBlocks<'a>>,
        block_gap: f32,
    ) {
        let (tops, margin) = (self.heights.tops(frame, offset), frame.view * OVERDRAW);
        let next = |heights: &Heights, i: usize| {
            let h = heights.px_at(i);
            tops[i] < -margin && tops[i] + h > -margin - frame.view
        };
        let up_next: Vec<usize> = (0..tops.len())
            .filter(|i| self.heights.is_whole(*i))
            .filter(|i| in_blocks(*i).is_some() && next(&self.heights, *i))
            .collect();
        (self.heights).rest(|i| in_blocks(i).is_none() || up_next.contains(&i));
        for i in up_next.into_iter().rev() {
            let key = self.of.0[i];
            let near = Near {
                from: -margin - tops[i],
                to: frame.view + margin - tops[i],
                seen_from: f32::NEG_INFINITY,
            };
            let md = self.md_span(basis, key, in_blocks(i), block_gap, near, frame.view);
            if md.is_some_and(|m| m.span.is_some_and(|s| !s.beside.is_empty())) {
                self.heights.in_parts(i);
                self.turn = Some(key);
                return;
            }
        }
    }

    fn md_span(
        &self,
        basis: Basis,
        key: RowId,
        of: Option<InBlocks>,
        gap: f32,
        near: Near,
        reach: f32,
    ) -> Option<MdSpan> {
        let (blocks, fixes) = of?;
        let hashes: Rc<[u64]> = blocks.iter().map(block_hash).collect();
        let looks: Rc<[u64]> = blocks.iter().map(|b| block_look(b, fixes)).collect();
        let Near {
            from,
            to,
            seen_from,
        } = near;
        let mut span = self.blocks.span(basis, key, &hashes, gap, from, to);
        if let Some(s) = &mut span {
            s.beside = (self.blocks).beside(basis, key, &hashes, gap, &s.shown, reach);
        }
        let now = (&hashes[..], &looks[..]);
        let changed = (self.blocks).changed_above(basis, key, now, gap, seen_from);
        if let Some((i, above)) = changed {
            let (end, below) = span
                .as_ref()
                .map_or((hashes.len(), 0.), |s| (s.shown.end, s.below));
            let built = span.filter(|s| s.shown.start > i);
            span = Some(BlockSpan {
                beside: i..i + 1,
                ..built.unwrap_or(BlockSpan {
                    shown: i + 1..end.max(i + 1),
                    above,
                    below,
                    beside: 0..0,
                })
            });
        }
        let found = self.blocks_found.clone();
        let shown = span.as_ref().map(|s| s.shown.clone());
        Some(MdSpan {
            span,
            changed_above: changed.is_some(),
            seen: Rc::new(move |i, h| {
                let at = match &shown {
                    Some(s) if i < s.start => Laid::Above,
                    Some(s) if i >= s.end => Laid::Below,
                    _ => Laid::Inside,
                };
                (found.borrow_mut()).push(FoundBlock {
                    basis,
                    row: key,
                    block: i,
                    hash: hashes[i],
                    look: looks[i],
                    height: h.into(),
                    at,
                });
            }),
        })
    }

    fn rows<'a>(
        &self,
        (basis, frame): (Basis, Frame),
        plan: &Plan,
        tops: &[f32],
        in_blocks: impl Fn(usize) -> Option<InBlocks<'a>>,
        keys: &[RowId],
        block_gap: f32,
    ) -> Planned {
        let (view, margin) = (frame.view, frame.view * OVERDRAW);
        let (mut blanks, mut changed_above) = (false, false);
        let mut rows: Vec<_> = (plan.parts.iter())
            .map(|part| match part {
                Part::Item(i) => {
                    let top = tops.get(*i).copied().unwrap_or(0.);
                    let near = Near {
                        from: -margin - top,
                        to: view + margin - top,
                        seen_from: -top,
                    };
                    let reach = if plan.in_parts == Some(*i) { view } else { -1. };
                    let md = self.md_span(basis, keys[*i], in_blocks(*i), block_gap, near, reach);
                    blanks |= md.as_ref().is_some_and(|m| m.span.is_some());
                    changed_above |= md.as_ref().is_some_and(|m| m.changed_above);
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
            changed_above,
        }
    }

    fn update(
        &mut self,
        basis: Basis,
        (ids, versions): (&[RowId], &[u64]),
        guess: impl Fn(usize) -> f32,
    ) {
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

fn in_blocks(it: &Item) -> Option<InBlocks<'_>> {
    match it {
        Item::Assistant { blocks, fixes, .. } if blocks.len() >= MIN_BLOCKS || fixes.is_some() => {
            Some((blocks, fixes.as_deref().unwrap_or_default()))
        }
        _ => None,
    }
}

pub(super) fn redraw_after_jump(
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

fn measured(el: AnyElement, basis: Basis, key: RowId, found: Found) -> AnyElement {
    let probe = canvas(
        move |b, _, _| (found.borrow_mut()).push((basis, key, b.size.height.into())),
        |_, _, _, _| {},
    );
    (div().relative().flex_none().flex().flex_col())
        .child(el)
        .child(probe.absolute().top_0().left_0().size_full())
        .into_any_element()
}

const MEASURE_ROOM: f32 = 100.;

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
                right: 15.,
                top: LIST_BAND + 14. + self.talk.room(),
                bottom: 12.,
                gap,
                mark,
            };
        }
        let c = self.reading();
        let plan = matches!(&self.win.body, Body::Thread { items, .. }
            if items.iter().any(|i| i.plan_card().is_some()));
        Pads {
            left: c.side,
            right: c.side,
            top: LIST_BAND
                + if plan { PLAN_FLOAT_ROOM } else { 14. }
                + self.talk.room()
                + if plan { self.plan_below() } else { 0. },
            bottom: 30.,
            gap,
            mark,
        }
    }

    pub(super) fn rows_are(&self, r: Rows) -> bool {
        self.look().is_some_and(|l| l.rows == r)
    }

    pub(crate) fn body_width(&self) -> f32 {
        self.rect().w / self.win.scale - 2. * WINDOW_BORDER
    }

    pub(super) fn row_width(&self, big: bool, column: Option<f32>) -> f32 {
        column.unwrap_or_else(|| {
            let pads = self.list_pads(big);
            self.body_width() - pads.left - pads.right
        })
    }

    pub(super) fn perm_room(&self, i: usize, p: &PermissionCard, big: bool) -> ui::PermRoom {
        let asked = (p.request_id.clone(), p.question);
        let command = (self.commands.borrow_mut().entry(asked).or_default()).clone();
        let composer_tab = if big { COMPOSER_TAB_H } else { 0. };
        let around = (self.kept_clear(i, self.list_pads(big).top), composer_tab);
        ui::PermRoom::new(self.scroll.clone(), around, command)
    }

    pub(super) fn reading(&self) -> ReadingColumn {
        reading_column(self.body_width(), self.expanded.is_some())
    }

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
            .debug_selector(move || format!("body-{id}"))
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
        let covered = self.covered_before();
        let chars = ((basis.width / (size * 0.5)) as usize).max(1);
        let versions: Vec<u64> = (self.rows.versions().iter().enumerate())
            .map(|(i, v)| {
                let as_talk = u64::from(self.in_a_talk(i));
                v * 4 + as_talk * 2 + u64::from(self.icon_after_words(i))
            })
            .collect();
        list.update(basis, (self.rows.ids(), &versions), |i| {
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
        let laid = self.lay_talk(&list.heights, frame);
        (list.heights).show_as(laid.faces.clone(), laid.soon.clone());
        let mut from = self.scroll.offset();
        let moved = list.heights.shift(frame, from.y.into(), covered)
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
        if let Some((i, y, low)) = self.pinned().filter(|_| !self.follow_tail) {
            let y = match low {
                true => y - list.heights.shown(i, frame.gap),
                false => y,
            };
            let held = f64::from(list.heights.offset(frame, Goal::At(i, y)));
            from.y = px(((held * pixel).round() / pixel) as f32);
            self.scroll.set_offset(from);
        }
        list.frame = Some(frame);
        let first_card = self.first_card();
        let room = |i: usize| self.kept_clear(i, pads.top) - pads.top;
        let show = self.scroll_to.take();
        let mut at = list.heights.offset(
            frame,
            match (first_card, show) {
                (Some(i), _) => Goal::Start(i, room(i) * k),
                _ if self.follow_tail => Goal::Tail,
                (_, Some(i)) => Goal::Show(i, from.y.into()),
                (_, None) => Goal::Stay(from.y.into()),
            },
        );
        let tail = list.heights.offset(frame, Goal::Tail);
        let near_tail = show.filter(|_| first_card.is_none() && at <= tail + frame.pad_bottom);
        let cut_at_tail = near_tail.filter(|i| {
            items.get(*i).is_some_and(is_card) && list.heights.tops(frame, tail)[*i] < 0.
        });
        let lands = if near_tail.is_some() { tail } else { at };
        let covered = show.filter(|i| {
            let clear = (pads.top + room(*i)) * k;
            let hides = room(*i) > 0. || self.has_views();
            hides && list.heights.tops(frame, lands)[*i] < clear
        });
        let card = first_card.or(cut_at_tail).or(covered);
        let to_tail = near_tail.is_some() && cut_at_tail.or(covered).is_none();
        if let Some(i) = cut_at_tail.or(covered) {
            at = list.heights.offset(frame, Goal::Start(i, room(i) * k));
        } else if to_tail {
            at = tail;
            self.at_tail.set(true);
            self.scroll.scroll_to_bottom();
        }
        let block_gap = size * MD_BLOCK_GAP * k;
        let in_blocks = |i: usize| in_blocks(&items[i]).filter(|_| self.draws_blocks(i));
        if self.zoom_rests {
            list.rest(basis, frame, at, in_blocks, block_gap);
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
            in_blocks,
            self.rows.ids(),
            block_gap,
        );
        let mut rows: Vec<AnyElement> = vec![];
        for row in planned.rows {
            let el = match row {
                Row::Item(i, md) => {
                    let room = room(i);
                    if card == Some(i) {
                        self.scroll.scroll_to_top_of_item(rows.len());
                        let mark = div()
                            .flex_none()
                            .mt(u(-pads.top - room))
                            .mb(u(pads.top + room - pads.gap));
                        rows.push(mark.into_any_element());
                    } else if show == Some(i) && !to_tail {
                        self.scroll.scroll_to_item(rows.len());
                    }
                    let key = self.rows.ids()[i];
                    let el = self.folded_row(i, big).unwrap_or_else(|| {
                        let el = self.arriving(i, &items[i], big, draw(i, md, true));
                        let el = self.held_row(i, &items[i], big, el);
                        let el = match self.grows(&laid, i) {
                            true => measured(el, basis, key, list.found.clone()),
                            false => el,
                        };
                        self.talk_row(i, big, &laid, el)
                    });
                    if list.heights.is_whole(i) {
                        let extra = list.heights.added_to(i);
                        list.built.push((rows.len(), key, extra));
                    }
                    self.slid(Some(i), tops[i], el)
                }
                Row::Blank(h) => div().flex_none().h(px(h.max(0.) as f32)).into_any_element(),
            };
            rows.push(el);
        }
        let tail_mark = div()
            .flex_none()
            .w(u(TAIL_MARK))
            .h(u(pads.mark + pads.bottom))
            .debug_selector(|| "tail-mark".into())
            .children((pads.mark > 0.).then(|| div().size(u(TAIL_MARK)).child(self.tail_mark())))
            .into_any_element();
        let end = list.heights.end(frame, at);
        rows.push(self.slid(None, end, tail_mark));
        list.basis = Some(basis);
        let beside = (!plan.measure.is_empty()).then(|| {
            let batch = (plan.measure.iter())
                .map(|&i| {
                    let key = self.rows.ids()[i];
                    let nowhere = Near {
                        from: f32::INFINITY,
                        to: f32::INFINITY,
                        seen_from: f32::NEG_INFINITY,
                    };
                    let md = list.md_span(basis, key, in_blocks(i), block_gap, nowhere, -1.);
                    (key, draw(i, md, false))
                })
                .collect();
            let pad_x = px((pads.left + pads.right) * k);
            measure_beside(batch, basis, pad_x, list.found.clone())
        });
        let more = (plan.in_parts.is_some() || plan.pushes || planned.changed_above).then(|| {
            canvas(|_, window, cx| redraw(window, cx), |_, _, _, _| {})
                .absolute()
                .size_0()
        });
        let recheck = planned.blanks.then(|| {
            let jumped = list.jumped.clone();
            redraw_after_jump(self.scroll.clone(), px(at), px(margin), jumped)
        });
        self.talk
            .sticky
            .replace(self.stuck_head(&tops, end, frame, big));
        self.scroll_area(rows, big, list.lead + planned.above)
            .children(beside)
            .children(more)
            .children(recheck)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::window::RowKind;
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
        let key: RowId = RowId::new(1, RowKind::User, 0);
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
            fixes: None,
        }];
        let plan = list.heights.plan(FRAME, 0., None, |_| 1);
        assert_eq!(plan.parts, vec![Part::Item(0)], "one message, built");
        let tops = list.heights.tops(FRAME, 0.);
        let planned = list.rows(
            (BASIS, FRAME),
            &plan,
            &tops,
            |i| in_blocks(&items[i]),
            &[key],
            10.,
        );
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
