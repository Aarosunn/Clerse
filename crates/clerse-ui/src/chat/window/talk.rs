use std::ops::Range;

use clerse_protocol::NodeId;
use clerse_theme::motion::{self, Tween};
use gpui::px;

use super::cover::Cover;
use super::heights::{Face, Frame, Heights};
use super::*;
use crate::canvas::scene::{ByChat, Sender};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AgentTalk {
    #[default]
    Boxes,
    Views,
    Off,
}

impl AgentTalk {
    pub const ALL: [(AgentTalk, &str, &str, &str); 3] = [
        (
            AgentTalk::Boxes,
            "boxes",
            "Folded boxes",
            "What agents wrote to each other is one box that you can open.",
        ),
        (
            AgentTalk::Views,
            "views",
            "Two views",
            "A chat has two views: yours, and what agents wrote.",
        ),
        (
            AgentTalk::Off,
            "off",
            "Off",
            "Every message of another chat stands in the chat.",
        ),
    ];

    pub fn key(self) -> &'static str {
        let all = Self::ALL.iter();
        all.clone().find(|o| o.0 == self).map_or("", |o| o.1)
    }

    pub fn read(value: &serde_json::Value) -> Option<Self> {
        let key = value.as_str()?;
        Self::ALL.iter().find(|o| o.1 == key).map(|o| o.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Kept {
    open: bool,
    put: bool,
    seen: NodeId,
}

#[derive(Clone, Default)]
pub(crate) struct KeptTalk(
    Rc<RefCell<HashMap<RowId, Kept>>>,
    Rc<RefCell<HashMap<WinId, views::KeptView>>>,
);

impl KeptTalk {
    fn of(&self, key: RowId) -> Kept {
        self.0.borrow().get(&key).copied().unwrap_or_default()
    }

    pub(crate) fn goes_to(&self, from: WinId, to: WinId) {
        let mut views = self.1.borrow_mut();
        if let Some(kept) = views.remove(&from) {
            views.insert(to, kept);
        }
    }

    fn change(&self, key: RowId, f: impl FnOnce(&mut Kept)) {
        f(self.0.borrow_mut().entry(key).or_default());
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Icon(ui::TalkDot),
    Folded,
    Open { held: bool },
    Line { runs: bool },
    Bare,
}

impl View {
    fn is_open(self) -> bool {
        matches!(self, View::Open { .. })
    }

    fn is_icon(self) -> bool {
        matches!(self, View::Icon(_))
    }
}

#[derive(Clone, Debug)]
struct TalkBox {
    key: RowId,
    rows: Range<usize>,
    count: usize,
    newest: NodeId,
    from: Vec<Option<NodeId>>,
    last: SharedString,
    urgent: bool,
    view: View,
}

#[derive(Clone, Copy, Debug)]
struct Grow {
    opens: bool,
    since: f64,
    cut: f32,
}

impl Grow {
    fn motion(self) -> motion::Motion {
        if self.opens {
            motion::TALK_OPENS
        } else {
            motion::TALK_FOLDS
        }
    }

    fn open_share(self, now: f64) -> f32 {
        let e = self.motion().at((now - self.since) as f32);
        if self.opens { e } else { 1. - e }
    }

    fn runs(self, now: f64) -> bool {
        now - self.since < self.motion().ms as f64
    }
}

#[derive(Clone, Copy, Debug)]
struct Moves {
    caret: Tween,
    words: Tween,
    lit: Tween,
    grow: Option<Grow>,
}

impl Moves {
    fn at_rest(open: f32) -> Self {
        Moves {
            caret: Tween::at_rest(open),
            words: Tween::at_rest(open),
            lit: Tween::at_rest(0.),
            grow: None,
        }
    }
}

#[derive(Debug)]
struct Slide {
    since: f64,
    was: HashMap<RowId, f32>,
    tail: f32,
}

#[derive(Clone, Copy, Debug)]
struct Pin {
    row: RowId,
    y: f32,
    low: bool,
    until: f64,
    drawn_at_rest: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    skip: f32,
    shown: f32,
    ends: bool,
}

#[derive(Default)]
pub(super) struct Laid {
    pub faces: Vec<Face>,
    pieces: HashMap<usize, Piece>,
    pub soon: Vec<usize>,
}

#[derive(Default)]
pub(crate) struct Talk {
    pub(crate) how: AgentTalk,
    pub(crate) line: WinId,
    pub(crate) in_the_middle: bool,
    pub(crate) kept: KeptTalk,
    boxes: Vec<TalkBox>,
    moves: HashMap<RowId, Moves>,
    hovered: Option<RowId>,
    works: Option<RowId>,
    done: Option<f64>,
    jumped: Option<RowId>,
    pin: Option<Pin>,
    slide: Option<Slide>,
    drawn: bool,
    now: f64,
    views: views::Views,
    stuck: RefCell<Option<(usize, f32)>>,
    pub(super) sticky: RefCell<Option<gpui::Div>>,
}

const PIN_MS: f64 = 300.;
const NEAR_TOP: f32 = 64.;
const UNDER_HEAD: f32 = 8.;
const ICON_LINE_ABOVE: f32 = 8.;
const ICON_UNDER_BUBBLE: f32 = 6.;
const ICON_BEFORE: f32 = 5.;

fn own_message(it: &Item) -> bool {
    matches!(it, Item::User { from: None, .. })
}

fn by_chat(it: &Item) -> Option<ByChat> {
    match it {
        Item::User { from, .. } => *from,
        _ => None,
    }
}

fn stretches(items: &[Item]) -> Vec<Range<usize>> {
    let mut found = vec![];
    let mut i = 0;
    while i < items.len() {
        if by_chat(&items[i]).is_none() {
            i += 1;
            continue;
        }
        let start = i;
        while i < items.len() && !own_message(&items[i]) {
            i += 1;
        }
        let ends = items[start..i].iter().rev();
        let after = ends
            .take_while(|it| matches!(it, Item::Silent { .. }))
            .count();
        found.push(start..i - after);
    }
    found
}

fn first_line(it: &Item) -> SharedString {
    let Item::User { blocks, files, .. } = it else {
        return SharedString::default();
    };
    let of_one = |b| {
        let texts = crate::markdown::texts(std::slice::from_ref(b)).into_iter();
        let mut words = texts.map(|runs| runs.concat());
        words.find(|text| !text.trim().is_empty())
    };
    let words = blocks.iter().find_map(of_one);
    let line = words.and_then(|t| {
        let mut lines = t.lines().filter(|l| !l.trim().is_empty());
        lines.next().map(str::to_string)
    });
    let file = || files.first().map(|f| f.name.clone());
    line.or_else(file).unwrap_or_default().into()
}

fn waits_for_an_answer(items: &[Item], is_last: bool) -> bool {
    let ends = items.iter().rev().find(|it| {
        matches!(
            it,
            Item::User { .. } | Item::Assistant { .. } | Item::Failed { .. }
        )
    });
    items.iter().any(is_card) || is_last && matches!(ends, Some(Item::Failed { .. }))
}

impl Talk {
    fn box_at(&self, i: usize) -> Option<&TalkBox> {
        let at = self.boxes.partition_point(|b| b.rows.end <= i);
        self.boxes.get(at).filter(|b| b.rows.contains(&i))
    }

    fn of(&self, key: RowId) -> Option<&TalkBox> {
        self.boxes.iter().find(|b| b.key == key)
    }

    fn grow_of(&self, b: &TalkBox) -> Option<Grow> {
        self.moves.get(&b.key)?.grow
    }

    fn slides(&self) -> Option<&Slide> {
        let runs = |s: &&Slide| self.now - s.since < motion::TALK_SLIDES.ms as f64;
        self.slide.as_ref().filter(runs)
    }

    fn forget_slide(&mut self) {
        if self.slides().is_none() {
            self.slide = None;
        }
    }
}

mod views;

impl ThreadWindow {
    pub(super) fn sender_of(&self, chat: Option<NodeId>) -> &Sender {
        chat.map_or(&Sender::Gone, |chat| {
            self.senders.get(&chat).unwrap_or(&Sender::Unknown)
        })
    }

    pub(super) fn step_talk(&mut self, cx: &mut Context<Self>) -> bool {
        let now = ui::now_ms();
        let first = !std::mem::replace(&mut self.talk.drawn, true);
        let mut was = std::mem::take(&mut self.talk.boxes);
        self.talk.now = now;
        if self.rows_are(Rows::Messages) && self.in_views() {
            let boxes = self.found_boxes();
            let waits = self.turn_view(&boxes);
            if self.talk.views.how() == Some(AgentTalk::Views) {
                return self.step_views(boxes, &was, first, cx) | waits;
            }
            was.clear();
        } else {
            self.rest_views();
        }
        if self.talk.how != AgentTalk::Boxes || !self.rows_are(Rows::Messages) {
            self.talk.moves.clear();
            (self.talk.slide, self.talk.hovered) = (None, None);
            self.talk.stuck.take();
            return self.step_pin(false);
        }
        let mut boxes = self.found_boxes();
        self.see_who_works(&boxes, now, first, cx);
        for b in &mut boxes {
            b.view = self.view_of(b);
        }
        let hidden = (boxes.iter().filter(|b| !b.view.is_open())).flat_map(|b| b.rows.clone());
        if let Some(settled) = &mut self.settled {
            settled.extend(hidden.map(|i| self.rows.ids()[i]));
        }
        let jumped = self.talk.jumped.take();
        let mut moves = false;
        let mut old = std::mem::take(&mut self.talk.moves);
        for b in &boxes {
            let open = if b.view.is_open() { 1. } else { 0. };
            let before = was.iter().find(|w| w.key == b.key).map(|w| w.view);
            let mut m = (old.remove(&b.key)).unwrap_or_else(|| Moves::at_rest(open));
            let turns = before.is_some_and(|v| v.is_open() != b.view.is_open());
            let in_place = before.is_some_and(View::is_icon) || b.view.is_icon();
            if turns && !first && !in_place && jumped != Some(b.key) && !motion::disabled() {
                m.caret.go(open, now, motion::TALK_CARET);
                m.words.go(open, now, motion::TALK_WORDS);
                m.grow = Some(Grow {
                    opens: b.view.is_open(),
                    since: now,
                    cut: self.cut_by_the_top(&was, b.key),
                });
            } else if turns {
                let lit = m.lit;
                m = Moves {
                    lit,
                    ..Moves::at_rest(open)
                };
            }
            m.grow = m.grow.filter(|g| g.runs(now));
            let lit = if self.talk.hovered == Some(b.key) {
                1.
            } else {
                0.
            };
            m.lit.go(lit, now, motion::TALK_HOVER);
            moves |=
                m.grow.is_some() || [&m.caret, &m.words, &m.lit].iter().any(|t| t.running(now));
            self.talk.moves.insert(b.key, m);
        }
        self.talk.boxes = boxes;
        self.talk.forget_slide();
        let grows = self.talk.moves.values().any(|m| m.grow.is_some());
        let holds = self.step_pin(grows);
        moves || self.talk.slide.is_some() || holds
    }

    fn step_pin(&mut self, grows: bool) -> bool {
        let now = self.talk.now;
        if let Some(pin) = self.talk.pin.as_mut().filter(|p| now >= p.until && !grows)
            && std::mem::replace(&mut pin.drawn_at_rest, true)
        {
            self.talk.pin = None;
            self.follow_if_at_end();
        }
        self.talk.pin.is_some()
    }

    fn found_boxes(&self) -> Vec<TalkBox> {
        let items = rows::items_of(&self.win);
        let all = stretches(items);
        let last = all.len().saturating_sub(1);
        let mut put = false;
        (all.into_iter().enumerate())
            .map(|(n, rows)| {
                let key = self.lasting(rows.start);
                let is_last = n == last && !items[rows.end..].iter().any(own_message);
                let mut wrote = items[rows.clone()]
                    .iter()
                    .filter(|it| by_chat(it).is_some());
                let mut from: Vec<Option<NodeId>> = vec![];
                for by in wrote.clone().filter_map(by_chat) {
                    if !from.contains(&by.chat) {
                        from.push(by.chat);
                    }
                }
                let mut kept = self.talk.kept.0.borrow_mut();
                let mine = kept.entry(key).or_insert_with(|| Kept {
                    put,
                    ..Kept::default()
                });
                put = mine.put;
                TalkBox {
                    key,
                    count: wrote.clone().count(),
                    newest: self.newest_of(rows.clone()),
                    from,
                    last: wrote.next_back().map_or_default(first_line),
                    urgent: waits_for_an_answer(&items[rows.clone()], is_last),
                    rows,
                    view: View::Folded,
                }
            })
            .collect()
    }

    fn lasting(&self, i: usize) -> RowId {
        self.rows.lasting()[i]
    }

    fn place_of(&self, lasting: RowId) -> Option<usize> {
        self.rows.lasting().iter().position(|k| *k == lasting)
    }

    fn newest_of(&self, rows: Range<usize>) -> NodeId {
        let items = rows::items_of(&self.win);
        let wrote = rows.filter(|i| by_chat(&items[*i]).is_some());
        wrote
            .map(|i| self.lasting(i).node)
            .max()
            .unwrap_or_default()
    }

    fn see_who_works(&mut self, boxes: &[TalkBox], now: f64, first: bool, cx: &mut Context<Self>) {
        let items = rows::items_of(&self.win);
        let last = boxes
            .last()
            .filter(|b| !items[b.rows.end..].iter().any(own_message));
        let works = last.filter(|b| b.urgent || turn_runs(&self.win) || self.more_to_come());
        if let Some(b) = works {
            (self.talk.works, self.talk.done) = (Some(b.key), None);
            return;
        }
        if self.talk.works.is_none() {
            return;
        }
        let stays = motion::TALK_STAYS_MS as f64;
        let done = *self.talk.done.get_or_insert(now);
        if first || now - done >= stays {
            (self.talk.works, self.talk.done) = (None, None);
        } else if done == now {
            cx.spawn(async move |this, cx| {
                let wait = std::time::Duration::from_millis(motion::TALK_STAYS_MS);
                cx.background_executor().timer(wait).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
    }

    fn view_of(&self, b: &TalkBox) -> View {
        let kept = self.talk.kept.of(b.key);
        let busy = self.talk.works == Some(b.key);
        let held = busy && self.talk.done.is_none();
        if b.urgent {
            return View::Open { held: true };
        }
        if kept.put && self.talk.in_the_middle {
            return View::Icon(match (held, b.newest > kept.seen) {
                (true, _) => ui::TalkDot::Works,
                (false, true) => ui::TalkDot::Wrote,
                (false, false) => ui::TalkDot::None,
            });
        }
        if kept.open || busy {
            return View::Open { held };
        }
        View::Folded
    }

    fn cut_by_the_top(&self, was: &[TalkBox], key: RowId) -> f32 {
        let stuck = *self.talk.stuck.borrow();
        let Some((row, above)) = stuck else { return 0. };
        let here = was.iter().any(|b| b.key == key && b.rows.start == row);
        if here { above } else { 0. }
    }

    fn two_lines(&self) -> bool {
        self.body_width() < 500.
    }

    fn folded_h(&self) -> f32 {
        if self.two_lines() {
            ui::TALK_HEAD_TALL_H
        } else {
            ui::TALK_HEAD_H
        }
    }

    fn head_h(&self, b: &TalkBox) -> f32 {
        let open = match self.talk.grow_of(b) {
            Some(g) => g.open_share(self.talk.now),
            None if b.view.is_open() => 1.,
            None => 0.,
        };
        let folded = self.folded_h();
        folded + (ui::TALK_HEAD_H - folded) * open
    }

    fn pad_below(&self, b: &TalkBox) -> f32 {
        let last = &rows::items_of(&self.win)[b.rows.end - 1];
        match last {
            Item::User { .. } => ui::TALK_PAD - MSG_BUBBLE_MB,
            _ => ui::TALK_PAD,
        }
    }

    fn icon_host(&self, b: &TalkBox) -> Option<(usize, bool)> {
        let i = b.rows.start.checked_sub(1)?;
        let inline = matches!(rows::items_of(&self.win)[i], Item::Assistant { .. });
        Some((i, inline && self.draws_blocks(i)))
    }

    fn icon_below(&self, i: usize) -> Option<&TalkBox> {
        let b = self.talk.box_at(i + 1)?;
        (b.rows.start == i + 1 && b.view.is_icon()).then_some(b)
    }

    pub(super) fn icon_after_words(&self, i: usize) -> bool {
        let b = self.icon_below(i);
        b.and_then(|b| self.icon_host(b)).is_some_and(|h| h.1)
    }

    fn icon_line(&self, host: usize) -> (f32, f32) {
        match rows::items_of(&self.win)[host] {
            Item::User { .. } => (ICON_UNDER_BUBBLE - MSG_BUBBLE_MB, 10.),
            _ => (ICON_LINE_ABOVE, 0.),
        }
    }

    pub(super) fn lay_talk(&self, heights: &Heights, f: Frame) -> Laid {
        let (k, n) = (self.laid_out_zoom, self.rows.ids().len());
        let mut laid = Laid::default();
        if self.shows_views() {
            return self.lay_views(k, f.gap);
        }
        if self.talk.boxes.is_empty() {
            return laid;
        }
        laid.faces = vec![Face::Whole(0.); n];
        for b in &self.talk.boxes {
            let (first, last) = (b.rows.start, b.rows.end - 1);
            let head = self.head_h(b) * k;
            let (above, below) = (ui::TALK_PAD * k, self.pad_below(b) * k);
            let grow = self.talk.grow_of(b);
            if grow.is_none() && b.view.is_open() {
                laid.faces[first] = Face::Whole(head + above);
                let Face::Whole(extra) = &mut laid.faces[last] else {
                    continue;
                };
                *extra += below;
                continue;
            }
            laid.faces[b.rows.clone()].fill(Face::Gone);
            if b.view.is_icon() {
                self.lay_icon(&mut laid, b, k);
                continue;
            }
            laid.faces[first] = Face::Fixed(head);
            if let Some(g) = grow {
                self.lay_growing(&mut laid, heights, f, b, g, (head, above, below));
            }
        }
        laid
    }

    fn lay_icon(&self, laid: &mut Laid, b: &TalkBox, k: f32) {
        match self.icon_host(b) {
            None => laid.faces[b.rows.start] = Face::Fixed(ui::TALK_ICON * k),
            Some((_, true)) => {}
            Some((host, false)) => {
                let line = (self.icon_line(host).0 + ui::TALK_ICON) * k;
                match &mut laid.faces[host] {
                    Face::Whole(extra) | Face::Fixed(extra) => *extra += line,
                    Face::Gone => {}
                }
            }
        }
    }

    fn lay_growing(
        &self,
        laid: &mut Laid,
        heights: &Heights,
        f: Frame,
        b: &TalkBox,
        g: Grow,
        (head, above, below): (f32, f32, f32),
    ) {
        let (first, last) = (b.rows.start, b.rows.end - 1);
        let mut parts = vec![];
        let mut at = 0.;
        for i in b.rows.clone() {
            let before = if i == first { above } else { f.gap };
            let after = if i == last { below } else { 0. };
            let h = before + heights.px_at(i) + after;
            parts.push((i, at, at + h));
            at += h;
        }
        let full = (at - g.cut).clamp(0., f.view);
        let (from, to) = (g.cut, g.cut + full * g.open_share(self.talk.now));
        let mut ends = first;
        for (i, top, bottom) in parts {
            if top < g.cut + full && bottom > g.cut {
                laid.soon.push(i);
            }
            let (skip, shown) = ((from - top).max(0.), bottom.min(to) - top.max(from));
            if shown <= 0. {
                continue;
            }
            ends = i;
            let piece = Piece {
                skip,
                shown,
                ends: false,
            };
            laid.pieces.insert(i, piece);
            laid.faces[i] = match i == first {
                true => Face::Fixed(head + shown),
                false => Face::Fixed(shown - f.gap),
            };
        }
        if let Some(p) = laid.pieces.get_mut(&ends) {
            p.ends = true;
        }
    }

    fn out(&self, big: bool) -> f32 {
        let side = if big { self.reading().side } else { 15. };
        ui::TALK_OUT.min(side - ui::TALK_OUT.min(side / 2.))
    }

    fn part_of_box(&self, big: bool, closes: bool) -> gpui::Div {
        let out = u(-self.out(big));
        ui::talk_sides(self.shown_agent(), closes)
            .left(out)
            .right(out)
    }

    fn marks_rows<R: IntoIterator<Item = usize>>(&self, rows: R) -> impl IntoElement + use<R> {
        let keys: Vec<RowId> = rows.into_iter().map(|i| self.row(i)).collect();
        let at = self.drawn_at.clone();
        canvas(
            move |b, _, _| {
                let mut at = at.borrow_mut();
                for key in keys {
                    at.entry(key).or_insert(b);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn on_talk(&self, f: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> ui::OnTalk {
        let me = self.me.clone();
        Rc::new(move |_, cx| {
            if let Some(me) = me.as_ref().and_then(gpui::WeakEntity::upgrade) {
                me.update(cx, |t, cx| {
                    f(t, cx);
                    cx.notify();
                });
            }
        })
    }

    fn on_talk_hover(&self, key: RowId) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let me = self.me.clone();
        move |over, _, cx| {
            let Some(me) = me.as_ref().and_then(gpui::WeakEntity::upgrade) else {
                return;
            };
            let over = *over;
            me.update(cx, |t, cx| {
                if over {
                    t.talk.hovered = Some(key);
                } else if t.talk.hovered == Some(key) {
                    t.talk.hovered = None;
                }
                cx.notify();
            });
        }
    }

    fn hides_rows(&self, head: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
        let on = self.on_event.clone();
        head.block_mouse_except_scroll()
            .capture_any_mouse_down(move |e, w, cx| {
                on(WinEvent::Press(e.button, e.position, e.modifiers), w, cx);
            })
            .on_mouse_down(
                MouseButton::Left,
                self.emit_down(WinEvent::Select(self.win.id)),
            )
    }

    fn talk_head(&self, b: &TalkBox, big: bool, stuck: bool) -> AnyElement {
        let key = b.key;
        let now = self.talk.now;
        let moves = self.talk.moves.get(&key);
        let rest = if b.view.is_open() { 1. } else { 0. };
        let value = |t: Option<&Tween>| t.map_or(rest, |t| t.value(now));
        let grow = moves.and_then(|m| m.grow);
        let minus = (self.talk.in_the_middle && !b.urgent)
            .then(|| self.on_talk(move |t, _| t.put_talk_away(key)));
        let names = b.from.iter().map(|c| self.sender_of(*c).drawn().name);
        let head = ui::TalkHead {
            key: key.node,
            names: names.collect(),
            last: b.last.clone(),
            count: b.count,
            agent: self.shown_agent(),
            fill: self.fill(),
            tall: self.two_lines(),
            joined: b.view.is_open() || grow.is_some(),
            held: matches!(b.view, View::Open { held: true }),
            height: self.head_h(b),
            opened: value(moves.map(|m| &m.caret)),
            words: value(moves.map(|m| &m.words)),
            lit: moves.map_or(0., |m| m.lit.value(now)),
            stuck,
        };
        let turn = self.on_talk(move |t, _| t.turn_talk(key));
        let head = ui::talk_head(head, turn, minus)
            .on_hover(self.on_talk_hover(key))
            .when(stuck && !self.dropping, |d| self.hides_rows(d))
            .when(!b.view.is_open(), |d| {
                d.child(self.marks_rows(b.rows.clone()))
            });
        let out = self.out(big);
        div().flex_none().mx(u(-out)).child(head).into_any_element()
    }

    pub(super) fn folded_row(&self, i: usize, big: bool) -> Option<AnyElement> {
        let b = self.talk.box_at(i).filter(|b| b.rows.start == i)?;
        if self.shows_views() && !b.view.is_icon() {
            return self.line_row(b, big);
        }
        if b.view.is_open() || self.talk.grow_of(b).is_some() {
            return None;
        }
        if b.view.is_icon() {
            let line = div()
                .ml(u(-ICON_BEFORE))
                .child(self.talk_icon(b, false, ui::TALK_ICON));
            return Some(line.flex_none().into_any_element());
        }
        Some(self.talk_head(b, big, false))
    }

    pub(super) fn talk_row(&self, i: usize, big: bool, laid: &Laid, el: AnyElement) -> AnyElement {
        if let Some(b) = self.icon_below(i)
            && let Some((_, false)) = self.icon_host(b)
        {
            let (above, right) = self.icon_line(i);
            let at_the_right = right > 0.;
            let icon = self.talk_icon(b, at_the_right, ui::TALK_ICON);
            let line = (div().flex_none().flex().h(u(ui::TALK_ICON)).mt(u(above)))
                .map(|d| match at_the_right {
                    true => d.justify_end().pr(u(right)),
                    false => d.ml(u(-ICON_BEFORE)),
                })
                .child(icon);
            return column_of([el, line.into_any_element()]);
        }
        if self.shows_views() {
            return self.marks_hidden_beside(i, el);
        }
        let Some(b) = self.talk.box_at(i) else {
            return el;
        };
        let (is_first, is_last) = (i == b.rows.start, i + 1 == b.rows.end);
        let gap = item_gap(big);
        let head = is_first.then(|| self.talk_head(b, big, false));
        let (above, below) = (
            if is_first { ui::TALK_PAD } else { gap },
            if is_last { self.pad_below(b) } else { 0. },
        );
        let head_h = self.head_h(b);
        let Some(piece) = laid.pieces.get(&i) else {
            if self.talk.grow_of(b).is_some() {
                return column_of(head);
            }
            let sides = (self.part_of_box(big, is_last))
                .top(u(if is_first { head_h } else { -gap }))
                .bottom_0();
            return (div().relative().flex_none().flex().flex_col())
                .when(is_first, |d| {
                    d.child(div().flex_none().h(u(head_h + above)))
                })
                .child(sides)
                .child(el)
                .when(is_last, |d| d.pb(u(below)))
                .children(head.map(|h| div().absolute().top_0().left_0().right_0().child(h)))
                .into_any_element();
        };
        let out = self.out(big);
        let whole = (div().absolute().left_0().right_0().top(px(-piece.skip)))
            .px(u(out))
            .pt(u(above))
            .flex()
            .flex_col()
            .child(el);
        let clipped = (div().relative().flex_none().mx(u(-out)))
            .h(px(piece.shown))
            .child(div().absolute().inset_0().overflow_hidden().child(whole));
        let sides = self.part_of_box(big, piece.ends).top_0().bottom_0();
        let part = (div().relative().flex_none())
            .child(sides)
            .child(clipped)
            .when(!is_first, |d| d.mt(u(-gap)));
        match head {
            Some(head) => column_of([head, part.into_any_element()]),
            None => part.into_any_element(),
        }
    }

    pub(super) fn grows(&self, laid: &Laid, i: usize) -> bool {
        laid.pieces.contains_key(&i)
    }

    fn talk_icon(&self, b: &TalkBox, at_the_right: bool, line_h: f32) -> gpui::Stateful<gpui::Div> {
        let key = b.key;
        let View::Icon(dot) = b.view else {
            return div().id("no-icon");
        };
        let names: Vec<String> = (b.from.iter())
            .map(|c| self.sender_of(*c).drawn().name.to_string())
            .collect();
        let says = match self.shows_views() {
            true => self.chats_of(b),
            false => format!(
                "Open {} \u{b7} {}",
                ui::talk_count(b.count),
                names.join(", ")
            ),
        };
        let icon = ui::talk_icon(
            key.node,
            says.into(),
            dot,
            (self.shown_agent(), self.fill()),
            self.on_talk(move |t, _| t.open_icon(key)),
        )
        .child(self.marks_rows(b.rows.clone()));
        let plus = ui::talk_plus(key.node, self.on_talk(move |t, _| t.show_all_talk(key)));
        let name = format!("talk-icon-in-{}-{key}", self.win.id);
        let icon = match self.talk.slides() {
            Some(_) => motion::play(
                div().child(icon),
                ElementId::Name(name.into()),
                motion::TALK_COMES,
                gpui::Styled::opacity,
            ),
            None => icon.into_any_element(),
        };
        let lit = self
            .talk
            .moves
            .get(&key)
            .map_or(0., |m| m.lit.value(self.talk.now));
        ui::talk_icons(icon, plus, lit, at_the_right, line_h)
            .id(("talk-icons", key.node as u64))
            .on_hover(self.on_talk_hover(key))
    }

    pub(super) fn trailing_icon(&self, i: usize, size: f32) -> Option<(AnyElement, f32)> {
        let b = self.icon_below(i)?;
        self.icon_host(b).filter(|h| h.1)?;
        let icon = self.talk_icon(b, false, size * PROSE_LINE);
        let icon = icon.ml(u(ICON_BEFORE)).into_any_element();
        Some((icon, ui::TALK_ICONS_W))
    }

    pub(super) fn said_by_an_agent(
        &self,
        i: usize,
        by: ByChat,
        said: AnyElement,
        size: f32,
        room: Option<f32>,
    ) -> AnyElement {
        let on = self.on_event.clone();
        let chat = self.win.id as NodeId;
        let sender = self.sender_of(by.chat);
        let bubble = ui::AgentBubble {
            key: self.row(i).node,
            from: sender.drawn(),
            by: sender.agent(),
            in_auto: by.in_auto,
            size,
            mark: self.mark(i),
            agent: self.shown_agent(),
            max_w: room,
        };
        let on_hit: ui::OnWaits = Rc::new(move |hit, w, cx| on(WinEvent::Waits(chat, hit), w, cx));
        let probe = self.drawn_probe(i).into_any_element();
        bubble.draw(said, probe, on_hit).into_any_element()
    }

    pub(super) fn in_a_talk(&self, i: usize) -> bool {
        self.talk.box_at(i).is_some()
    }

    pub(super) fn slid(&self, i: Option<usize>, top: f32, el: AnyElement) -> AnyElement {
        let el = match i {
            Some(i) => self.fades_in(i, el),
            None => el,
        };
        let Some(s) = self.talk.slides() else {
            return el;
        };
        let ms = (self.talk.now - s.since) as f32;
        let was = match i {
            Some(i) => s.was.get(&self.rows.ids()[i]).copied(),
            None => Some(s.tail),
        };
        let d = (div().relative().flex_none().flex().flex_col()).child(el);
        match was {
            Some(was) => {
                let left = 1. - motion::TALK_SLIDES.at(ms);
                d.top(px((was - top) * left)).into_any_element()
            }
            None => d.opacity(motion::TALK_COMES.at(ms)).into_any_element(),
        }
    }

    pub(super) fn pinned(&self) -> Option<(usize, f32, bool)> {
        let pin = self.talk.pin?;
        let i = self.place_of(pin.row)?;
        Some((i, pin.y, pin.low))
    }

    pub(super) fn room_for_head(&self, i: usize) -> f32 {
        if self.has_views() {
            return ui::TALK_VIEWS_COVER;
        }
        let inside = (self.talk.box_at(i)).is_some_and(|b| b.view.is_open() && b.rows.start != i);
        match inside {
            true => ui::TALK_STICK + ui::TALK_HEAD_H + UNDER_HEAD,
            false => 0.,
        }
    }

    pub(super) fn stuck_head(
        &self,
        tops: &[f32],
        end: f32,
        f: Frame,
        big: bool,
    ) -> Option<gpui::Div> {
        let k = self.laid_out_zoom;
        let stick = ui::TALK_STICK * k;
        self.talk.stuck.take();
        if self.shows_views() {
            if self.switch_shows() {
                self.covers(Cover {
                    rows: 0..tops.len(),
                    to: ui::TALK_VIEWS_COVER * k,
                });
            }
            return None;
        }
        let bottom = |b: &TalkBox| tops.get(b.rows.end).unwrap_or(&end) - f.gap;
        let b = (self.talk.boxes.iter())
            .find(|b| b.view.is_open() && tops[b.rows.start] < stick && bottom(b) > stick)?;
        let bottom = bottom(b);
        let head = self.head_h(b) * k;
        let at = stick.min(bottom - head);
        self.covers(Cover {
            rows: b.rows.clone(),
            to: at + head,
        });
        let grows = self.talk.grow_of(b).is_some();
        if !grows {
            let above = at - tops[b.rows.start];
            self.talk.stuck.replace(Some((b.rows.start, above)));
        }
        let pads = if big { self.reading().side } else { 15. };
        let sticky = (div().absolute().left(u(pads)).right(u(pads)).top(px(at)))
            .child(self.talk_head(b, big, true));
        Some(sticky)
    }

    fn hold_row(&mut self, row: RowId, y: f32) {
        self.talk.views.forget_place();
        self.follow_tail = false;
        self.card_first = false;
        self.scroll_to.take();
        let now = ui::now_ms();
        self.talk.pin = Some(Pin {
            row,
            y,
            low: false,
            until: now + PIN_MS,
            drawn_at_rest: false,
        });
    }

    fn row_top(&self, row: RowId) -> Option<(f32, f32)> {
        let i = self.place_of(row)?;
        self.list
            .borrow()
            .on_screen(i, self.scroll.offset().y.into())
    }

    fn slide_rows(&mut self) {
        if motion::disabled() {
            return;
        }
        let y = self.scroll.offset().y.into();
        let there = self.list.borrow().all_on_screen(y);
        self.talk.slide = there.map(|(was, tail)| Slide {
            since: ui::now_ms(),
            was: was.into_iter().collect(),
            tail,
        });
    }

    fn turn_talk(&mut self, key: RowId) {
        let Some(b) = self.talk.of(key).cloned() else {
            return;
        };
        let opens = !b.view.is_open();
        self.talk
            .kept
            .change(key, |k| (k.open, k.put) = (opens, false));
        if self.talk.works == Some(key) {
            self.talk.works = None;
        }
        let stuck = *self.talk.stuck.borrow();
        let y = self.row_top(key).map_or(0., |t| t.0);
        let above = stuck.filter(|s| s.0 == b.rows.start).map_or(0., |s| s.1);
        self.hold_row(key, y + above);
    }

    fn host_of(&self, key: RowId) -> Option<RowId> {
        let b = self.talk.of(key)?;
        let host = b.rows.start.checked_sub(1).unwrap_or(b.rows.start);
        Some(self.lasting(host))
    }

    fn put_talk_away(&mut self, key: RowId) {
        let Some((host, (y, h))) = self.host_of(key).and_then(|h| Some((h, self.row_top(h)?)))
        else {
            return;
        };
        self.slide_rows();
        for b in &self.talk.boxes {
            self.talk.kept.change(b.key, |k| {
                *k = Kept {
                    open: false,
                    put: true,
                    seen: b.newest,
                }
            });
        }
        self.talk.hovered = None;
        self.hold_row(host, y.max(NEAR_TOP * self.laid_out_zoom - h));
    }

    fn open_icon(&mut self, key: RowId) {
        if self.shows_views() {
            return self.everything_from_icon(key);
        }
        self.bring_back(key, |t| {
            t.talk.kept.change(key, |k| (k.open, k.put) = (true, false));
        });
    }

    fn show_all_talk(&mut self, key: RowId) {
        self.wake_views();
        self.bring_back(key, |t| {
            for b in &t.talk.boxes {
                t.talk.kept.change(b.key, |k| k.put = false);
            }
        });
    }

    fn bring_back(&mut self, key: RowId, change: impl FnOnce(&mut Self)) {
        let Some((host, (y, _))) = self.host_of(key).and_then(|h| Some((h, self.row_top(h)?)))
        else {
            return;
        };
        self.slide_rows();
        change(self);
        self.talk.hovered = None;
        self.hold_row(host, y);
    }

    pub(super) fn show_in_talk(&mut self, i: usize) {
        self.leave_place();
        if self.in_views() {
            return self.show_hidden(i);
        }
        let shown = self.talk.box_at(i).is_none_or(|b| b.view.is_open());
        if shown || self.rows.ids().len() <= i {
            return;
        }
        let key = self.talk.box_at(i).map(|b| b.key);
        if let Some(key) = key {
            self.talk
                .kept
                .change(key, |k| (k.open, k.put) = (true, false));
            self.talk.jumped = Some(key);
        }
    }

    pub(super) fn leave_place(&mut self) {
        self.talk.pin = None;
        self.talk.views.forget_place();
    }

    pub(super) fn reads_up(&mut self, up: bool) {
        self.leave_place();
        let Some(b) = self.talk.boxes.last().filter(|_| up) else {
            return;
        };
        if self.talk.works == Some(b.key) && b.view.is_open() && !b.urgent {
            self.talk.kept.change(b.key, |k| k.open = true);
        }
    }

    pub(super) fn reads_on(&self, new: &Win) -> bool {
        self.an_agent_asks(new) || self.only_agents()
    }

    fn an_agent_asks(&self, new: &Win) -> bool {
        let mut asked = rows::items_of(new).iter().rev();
        let asked = asked.find(|it| matches!(it, Item::User { .. }));
        self.talk.how != AgentTalk::Off && asked.and_then(by_chat).is_some()
    }

    pub(crate) fn follow_turn(&mut self) {
        if !self.reads_on(&self.win) {
            self.follow_tail = true;
        }
    }

    fn more_to_come(&self) -> bool {
        self.tray.more_to_come()
    }
}

fn column_of(parts: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    (div().relative().flex_none().flex().flex_col())
        .children(parts)
        .into_any_element()
}
