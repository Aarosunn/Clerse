use std::collections::HashSet;
use std::time::Duration;

use super::*;
use clerse_theme::components::{TalkLine, TalkView, TalkViews};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct KeptView {
    view: TalkView,
    chosen_to: NodeId,
    seen_to: Option<NodeId>,
}

#[derive(Clone, Copy, Debug)]
struct Spot {
    row: RowId,
    y: f32,
    low: bool,
}

#[derive(Clone, Copy, Debug)]
struct LineMoves {
    came: f64,
    turned: f64,
}

const LONG_AGO: f64 = f64::MIN;

#[derive(Debug)]
pub(super) struct Views {
    how: Option<AgentTalk>,
    line: WinId,
    view: TalkView,
    begins: bool,
    to: Option<(RowId, f32)>,
    at_once: bool,
    jump: Option<usize>,
    soft: Vec<usize>,
    tries: usize,
    soon: Vec<usize>,
    places: HashMap<TalkView, Spot>,
    fresh: Option<(f64, HashSet<RowId>)>,
    lines: HashMap<RowId, LineMoves>,
    awake_until: f64,
    timed: bool,
    hovered: bool,
    shown: Tween,
    room: Tween,
    news: usize,
    bumped: f64,
}

impl Default for Views {
    fn default() -> Self {
        Views {
            how: None,
            line: WinId::default(),
            view: TalkView::Yours,
            begins: true,
            to: None,
            at_once: false,
            jump: None,
            soft: vec![],
            tries: 0,
            soon: vec![],
            places: HashMap::new(),
            fresh: None,
            lines: HashMap::new(),
            awake_until: LONG_AGO,
            timed: false,
            hovered: false,
            shown: Tween::at_rest(0.),
            room: Tween::at_rest(0.),
            news: 0,
            bumped: LONG_AGO,
        }
    }
}

const TRIES: usize = 12;
const NEED: f32 = 1.5;
const READ_ABOVE: f32 = 12.;
const NARROW: f32 = 500.;
const PLAN_W: f32 = 888.;
const PLAN_BELOW: f32 = 34.;

impl Views {
    pub(super) fn how(&self) -> Option<AgentTalk> {
        self.how
    }

    pub(super) fn forget_place(&mut self) {
        self.places.clear();
        self.to = None;
    }

    fn turned_to(&mut self, view: TalkView) {
        self.view = view;
        self.tries = 0;
        self.soon.clear();
        (self.to, self.at_once) = (None, false);
    }
}

impl Talk {
    pub(in super::super) fn room(&self) -> f32 {
        match self.views.how {
            Some(AgentTalk::Views) => ui::TALK_VIEWS_ROOM * self.views.room.value(self.now),
            _ => 0.,
        }
    }

    fn kept_view(&self, boxes: &[TalkBox]) -> TalkView {
        let kept = self.kept.1.borrow().get(&self.line).copied();
        let first = boxes.first().map(|b| b.key.node);
        kept.filter(|k| first.is_some_and(|n| n <= k.chosen_to))
            .map_or(TalkView::Yours, |k| k.view)
    }

    fn forget_seen(&self) {
        if let Some(kept) = self.kept.1.borrow_mut().get_mut(&self.line) {
            kept.seen_to = None;
        }
    }

    fn keep_view(&self, view: TalkView) {
        self.keep_view_of(&self.boxes, view);
    }

    fn keep_view_of(&self, boxes: &[TalkBox], view: TalkView) {
        let Some(last) = boxes.last() else {
            return;
        };
        let mut kept = self.kept.1.borrow_mut();
        let kept = kept.entry(self.line).or_default();
        (kept.view, kept.chosen_to) = (view, last.key.node);
    }
}

impl ThreadWindow {
    pub(in super::super) fn in_views(&self) -> bool {
        self.talk.how == AgentTalk::Views || self.talk.views.how == Some(AgentTalk::Views)
    }

    pub(super) fn shows_views(&self) -> bool {
        self.talk.views.how == Some(AgentTalk::Views) && self.rows_are(Rows::Messages)
    }

    pub(in super::super) fn has_views(&self) -> bool {
        self.shows_views() && !self.talk.boxes.is_empty()
    }

    pub(super) fn switch_shows(&self) -> bool {
        let shown = &self.talk.views.shown;
        self.has_views() && (shown.value(self.talk.now) > 0. || shown.target() > 0.)
    }

    pub(super) fn only_agents(&self) -> bool {
        self.shows_views() && self.talk.views.view == TalkView::Agents
    }

    fn shows_in(&self, view: TalkView, boxes: &[TalkBox], i: usize) -> bool {
        let Some(it) = rows::items_of(&self.win).get(i) else {
            return true;
        };
        let at = boxes.partition_point(|b| b.rows.end <= i);
        let talk = boxes.get(at).is_some_and(|b| b.rows.contains(&i));
        let fits = match view {
            TalkView::Yours => !talk,
            TalkView::Agents => talk || boxes.is_empty(),
            TalkView::Everything => true,
        };
        let always = is_card(it) || matches!(it, Item::Failed { .. } | Item::Silent { .. });
        fits || always || self.msg_edit.as_ref().is_some_and(|(at, _, _)| *at == i)
    }

    fn shows(&self, i: usize) -> bool {
        self.shows_in(self.talk.views.view, &self.talk.boxes, i)
    }

    pub(super) fn rest_views(&mut self) {
        let (how, line) = (self.talk.how, self.talk.line);
        if self.talk.views.how == Some(how) && self.talk.views.line == line {
            return;
        }
        self.talk.forget_seen();
        self.talk.views = Views {
            how: Some(how),
            line,
            timed: self.talk.views.timed,
            ..Views::default()
        };
    }

    pub(super) fn turn_view(&mut self, boxes: &[TalkBox]) -> bool {
        let (how, line, now) = (self.talk.how, self.talk.line, self.talk.now);
        let mut wanted = self.talk.kept_view(boxes);
        self.show_drawn(wanted, boxes);
        let v = &mut self.talk.views;
        let first = v.how.is_none() || v.line != line;
        if let Some(i) = v.jump.take()
            && how == AgentTalk::Views
            && !self.shows_in(wanted, boxes, i)
        {
            wanted = TalkView::Everything;
            self.talk.keep_view_of(boxes, wanted);
            self.talk.views.at_once = true;
        }
        let v = &mut self.talk.views;
        if first {
            let timed = v.timed;
            *v = Views {
                how: Some(how),
                line,
                view: wanted,
                timed,
                ..Views::default()
            };
            return false;
        }
        let was_how = v.how;
        if was_how == Some(how) && wanted == v.view {
            v.turned_to(wanted);
            return false;
        }
        let spot = self.reading_spot();
        let at_once = self.talk.views.at_once;
        let Some(spot) = spot.filter(|_| !at_once) else {
            self.turn_to(how, wanted, boxes);
            return false;
        };
        if was_how != Some(how) {
            self.turn_to(how, wanted, boxes);
            let goal = match how {
                AgentTalk::Views => self.goal_in(wanted, boxes, spot),
                _ => Some(spot),
            };
            self.stand_at(goal, spot.low && self.was_at_end());
            return false;
        }
        let v = &self.talk.views;
        let goal = match (v.to, v.places.get(&wanted)) {
            (Some((row, y)), _) => Some(Spot { row, y, low: false }),
            (None, Some(place)) => self.goal_in(wanted, boxes, *place),
            (None, None) => self.goal_in(wanted, boxes, spot),
        };
        let soon = self.not_measured(wanted, boxes, goal);
        let v = &mut self.talk.views;
        if !soon.is_empty() && v.tries < TRIES {
            v.tries += 1;
            v.soon = soon;
            return true;
        }
        let was = v.view;
        v.places.insert(was, spot);
        let clicked = v.to.is_some();
        let n = self.rows.ids().len();
        let came: HashSet<RowId> = (0..n)
            .filter(|i| self.shows_in(wanted, boxes, *i) && !self.shows_in(was, boxes, *i))
            .map(|i| self.lasting(i))
            .collect();
        let last = (0..n).rev().find(|i| self.shows_in(wanted, boxes, *i));
        let ends = goal.is_some_and(|g| g.low && last.is_some_and(|i| self.lasting(i) == g.row));
        self.turn_to(how, wanted, boxes);
        if !motion::disabled() {
            self.talk.views.fresh = Some((now, came));
        }
        self.stand_at(goal, ends && !clicked);
        false
    }

    pub(in super::super) fn show_if_drawn(&mut self, rows: Vec<usize>) {
        self.talk.views.soft = rows;
    }

    fn show_drawn(&mut self, view: TalkView, boxes: &[TalkBox]) {
        let rows = std::mem::take(&mut self.talk.views.soft);
        let off = self.talk.how != AgentTalk::Views;
        let drawn = |i: &usize| off || self.shows_in(view, boxes, *i);
        if let Some(i) = rows.into_iter().find(drawn) {
            self.show_card(i);
        }
    }

    fn was_at_end(&self) -> bool {
        let (y, max) = (self.scroll.offset().y, self.scroll.max_offset().y);
        self.follow_tail || near_end(y, max, px(0.))
    }

    fn turn_to(&mut self, how: AgentTalk, view: TalkView, boxes: &[TalkBox]) {
        let room = if boxes.is_empty() { 0. } else { 1. };
        let v = &mut self.talk.views;
        if v.how != Some(how) {
            v.places.clear();
            v.room = Tween::at_rest(room);
            v.shown = Tween::at_rest(room);
            v.hovered = false;
        }
        v.how = Some(how);
        v.turned_to(view);
        v.awake_until = self.talk.now + motion::VIEWS_STAY_MS as f64;
        self.talk.slide = None;
        if how != AgentTalk::Views {
            self.talk.forget_seen();
        }
    }

    fn stand_at(&mut self, goal: Option<Spot>, ends: bool) {
        self.scroll_to.take();
        self.card_first = false;
        self.follow_tail = ends;
        self.talk.pin = goal.filter(|_| !ends).map(|g| Pin {
            row: g.row,
            y: g.y,
            low: g.low,
            until: self.talk.now + PIN_MS,
            drawn_at_rest: false,
        });
    }

    fn reading_spot(&self) -> Option<Spot> {
        let low = self.was_at_end();
        let above = READ_ABOVE * self.laid_out_zoom;
        let offset = self.scroll.offset().y.into();
        let (row, y) = self.list.borrow().read_at(offset, low, above)?;
        let i = self.rows.ids().iter().position(|k| *k == row)?;
        let row = self.lasting(i);
        Some(Spot { row, y, low })
    }

    fn goal_in(&self, view: TalkView, boxes: &[TalkBox], spot: Spot) -> Option<Spot> {
        let i = self.place_of(spot.row)?;
        let shown = |i: usize| self.shows_in(view, boxes, i);
        if shown(i) {
            return Some(spot);
        }
        let line = boxes.iter().find(|b| b.rows.contains(&i));
        if let Some(b) = line.filter(|_| view == TalkView::Yours) {
            let icon = self.view_in_yours(b).is_icon();
            let row = match b.rows.start.checked_sub(1) {
                Some(host) if icon => self.lasting(host),
                _ => b.key,
            };
            return Some(Spot { row, ..spot });
        }
        let n = self.rows.ids().len();
        let near = (1..n).find_map(|d| {
            let after = (i + d < n && shown(i + d)).then_some(i + d);
            after.or_else(|| i.checked_sub(d).filter(|i| shown(*i)))
        })?;
        Some(Spot {
            row: self.lasting(near),
            ..spot
        })
    }

    fn not_measured(&self, view: TalkView, boxes: &[TalkBox], goal: Option<Spot>) -> Vec<usize> {
        let list = self.list.borrow();
        let (Some(f), Some(goal)) = (list.frame(), goal) else {
            return vec![];
        };
        let Some(i) = self.place_of(goal.row) else {
            return vec![];
        };
        let mut left = f.view * NEED;
        let above = (0..=i).rev().filter(|i| self.shows_in(view, boxes, *i));
        above
            .take_while(|i| {
                let fits = left > 0.;
                left -= list.heights.px_at(*i) + f.gap;
                fits
            })
            .filter(|i| list.heights.is_guess(*i) && !list.heights.is_whole(*i))
            .collect()
    }

    fn last_works(&self, boxes: &[TalkBox]) -> Option<RowId> {
        let items = rows::items_of(&self.win);
        let b = boxes.last()?;
        let ends = !items[b.rows.end..].iter().any(own_message);
        let asks = items[b.rows.clone()].iter().any(is_card);
        let runs = turn_runs(&self.win) || self.more_to_come();
        (ends && !asks && runs).then_some(b.key)
    }

    fn view_in_yours(&self, b: &TalkBox) -> View {
        let kept = self.talk.kept.of(b.key);
        let runs = self.talk.works == Some(b.key);
        if kept.put && self.talk.in_the_middle && !b.urgent {
            return View::Icon(match (runs, b.newest > kept.seen) {
                (true, _) => ui::TalkDot::Works,
                (false, true) => ui::TalkDot::Wrote,
                (false, false) => ui::TalkDot::None,
            });
        }
        View::Line { runs }
    }

    pub(super) fn step_views(
        &mut self,
        mut boxes: Vec<TalkBox>,
        was: &[TalkBox],
        first: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = self.talk.now;
        let first = std::mem::take(&mut self.talk.views.begins) || first;
        let view = self.talk.views.view;
        (self.talk.works, self.talk.done) = (self.last_works(&boxes), None);
        self.talk.jumped = None;
        for b in &mut boxes {
            b.view = match view {
                TalkView::Yours => self.view_in_yours(b),
                TalkView::Agents | TalkView::Everything => View::Bare,
            };
        }
        let hidden: Vec<RowId> = (0..self.rows.ids().len())
            .filter(|i| !self.shows_in(view, &boxes, *i))
            .map(|i| self.row(i))
            .collect();
        if let Some(settled) = &mut self.settled {
            settled.extend(hidden);
        }
        let moves = self.step_lines(&boxes, was, first);
        let news = self.step_news(&boxes, first);
        let room = self.step_room(&boxes, first);
        self.talk.boxes = boxes;
        let switch = self.step_switch(was.is_empty(), first, cx);
        self.talk.forget_slide();
        let fades = self
            .talk
            .views
            .fresh
            .take()
            .filter(|(since, _)| now - since < motion::TALK_COMES.ms as f64);
        self.talk.views.fresh = fades;
        let holds = self.step_pin(false);
        let slides = self.talk.slide.is_some() || self.talk.views.fresh.is_some();
        moves || news || room || switch || holds || slides
    }

    fn step_lines(&mut self, boxes: &[TalkBox], was: &[TalkBox], first: bool) -> bool {
        let now = self.talk.now;
        let mut moving = false;
        let mut old = std::mem::take(&mut self.talk.moves);
        let mut lines = std::mem::take(&mut self.talk.views.lines);
        for b in boxes {
            let mut m = old.remove(&b.key).unwrap_or_else(|| Moves::at_rest(0.));
            let lit = if self.talk.hovered == Some(b.key) {
                1.
            } else {
                0.
            };
            m.grow = None;
            m.lit.go(lit, now, motion::TALK_HOVER);
            moving |= m.lit.running(now);
            self.talk.moves.insert(b.key, m);
            let before = was.iter().find(|w| w.key == b.key);
            let mut l = lines.remove(&b.key).unwrap_or(LineMoves {
                came: LONG_AGO,
                turned: LONG_AGO,
            });
            if !first && !motion::disabled() {
                match before {
                    None => l.came = now,
                    Some(w) if w.count != b.count => l.turned = now,
                    Some(_) => {}
                }
            }
            moving |= now - l.came < motion::TALK_LINE_COMES.ms as f64
                || now - l.turned < motion::HINT_SWAP.ms as f64;
            self.talk.views.lines.insert(b.key, l);
        }
        moving
    }

    fn step_news(&mut self, boxes: &[TalkBox], first: bool) -> bool {
        let now = self.talk.now;
        let items = rows::items_of(&self.win);
        let wrote = (boxes.iter().flat_map(|b| b.rows.clone()))
            .filter(|i| by_chat(&items[*i]).is_some())
            .map(|i| self.lasting(i).node);
        let newest = boxes.iter().map(|b| b.newest).max().unwrap_or_default();
        let mut kept = self.talk.kept.1.borrow_mut();
        let kept = kept.entry(self.talk.line).or_default();
        if self.talk.views.view != TalkView::Yours {
            kept.seen_to = kept.seen_to.max(Some(newest));
        }
        let seen_to = *kept.seen_to.get_or_insert(newest);
        let news = wrote.filter(|n| *n > seen_to).count();
        let v = &mut self.talk.views;
        if std::mem::replace(&mut v.news, news) < news && !first {
            v.bumped = now;
        }
        now - v.bumped < motion::TALK_BUMP_MS as f64
    }

    fn step_room(&mut self, boxes: &[TalkBox], first: bool) -> bool {
        let now = self.talk.now;
        let to = if boxes.is_empty() { 0. } else { 1. };
        let v = &mut self.talk.views;
        let by = to - v.room.target();
        if first {
            v.room = Tween::at_rest(to);
        } else if by != 0. {
            let mut at = self.scroll.offset();
            if at.y < px(0.) && !self.follow_tail {
                v.room = Tween::at_rest(to);
                at.y -= px(by * ui::TALK_VIEWS_ROOM * self.laid_out_zoom);
                self.scroll.set_offset(at);
            } else {
                v.room.go(to, now, motion::TALK_ROOM);
            }
        }
        v.room.running(now)
    }

    fn step_switch(&mut self, was_none: bool, first: bool, cx: &mut Context<Self>) -> bool {
        let now = self.talk.now;
        let talks = !self.talk.boxes.is_empty();
        let v = &mut self.talk.views;
        if !talks {
            (v.shown, v.hovered) = (Tween::at_rest(0.), false);
            return false;
        }
        let stay = motion::VIEWS_STAY_MS as f64;
        if first || was_none {
            v.awake_until = now + stay;
        }
        let lit = v.hovered || v.view != TalkView::Yours || now < v.awake_until;
        if first {
            v.shown = Tween::at_rest(1.);
        } else {
            let to = if lit { 1. } else { 0. };
            let m = motion::views_fade(lit);
            v.shown
                .head_for(to, now, Duration::from_millis(m.ms), m.ease);
        }
        if v.view == TalkView::Yours && !v.hovered && lit && !v.timed {
            v.timed = true;
            let wait = Duration::from_millis((v.awake_until - now).ceil() as u64);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |t, cx| {
                    t.talk.views.timed = false;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        v.shown.running(now)
    }

    pub(super) fn lay_views(&self, k: f32, gap: f32) -> Laid {
        let view = self.talk.views.view;
        let mut laid = Laid {
            soon: self.talk.views.soon.clone(),
            ..Laid::default()
        };
        if self.talk.boxes.is_empty() || view == TalkView::Everything {
            return laid;
        }
        laid.faces = (0..self.rows.ids().len())
            .map(|i| match self.shows(i) {
                true => Face::Whole(0.),
                false => Face::Gone,
            })
            .collect();
        for b in &self.talk.boxes {
            match b.view {
                View::Icon(_) => self.lay_icon(&mut laid, b, k),
                View::Line { .. } => {
                    let share = self.line_share(b.key);
                    let h = ui::TALK_LINE_H * k * share - gap * (1. - share);
                    laid.faces[b.rows.start] = Face::Fixed(h);
                }
                _ => {}
            }
        }
        laid
    }

    fn line_share(&self, key: RowId) -> f32 {
        let came = self.talk.views.lines.get(&key).map_or(LONG_AGO, |l| l.came);
        motion::TALK_LINE_COMES.at((self.talk.now - came) as f32)
    }

    pub(super) fn chats_of(&self, b: &TalkBox) -> String {
        let chats = b.from.iter().map(|chat| {
            let sender = self.sender_of(*chat);
            let name = sender.drawn().name;
            match sender.agent() {
                Some(agent) => format!("{name} \u{b7} {}", agent.name()),
                None => name.to_string(),
            }
        });
        chats.collect::<Vec<_>>().join("\n")
    }

    pub(super) fn line_row(&self, b: &TalkBox, big: bool) -> Option<AnyElement> {
        let View::Line { runs } = b.view else {
            return None;
        };
        let (key, now) = (b.key, self.talk.now);
        let turned = self.talk.views.lines.get(&key);
        let turned = turned.map_or(LONG_AGO, |l| l.turned);
        let line = TalkLine {
            key: key.node,
            count: b.count,
            swap: motion::HINT_SWAP.at((now - turned) as f32),
            tip: self.chats_of(b).into(),
            agent: self.shown_agent(),
            runs,
            lit: self.talk.moves.get(&key).map_or(0., |m| m.lit.value(now)),
            narrow: self.body_width() < NARROW,
        };
        let over = self.on_talk_hover(key);
        let minus =
            (self.talk.in_the_middle).then(|| self.on_talk(move |t, _| t.put_talk_away(key)));
        let line = ui::talk_line(
            line,
            self.on_talk(move |t, _| t.open_line(key)),
            Rc::new(move |is, w, cx| over(&is, w, cx)),
            minus,
        );
        let hidden = b.rows.clone().filter(|i| !self.shows(*i));
        let line = line.child(self.marks_rows(hidden));
        let share = self.line_share(key);
        if share >= 1. {
            return Some(line.into_any_element());
        }
        let part = (div().flex_none().overflow_hidden())
            .mt(u(-item_gap(big) * (1. - share)))
            .h(u(ui::TALK_LINE_H * share))
            .child(line);
        Some(part.into_any_element())
    }

    pub(super) fn marks_hidden_beside(&self, i: usize, el: AnyElement) -> AnyElement {
        if self.talk.views.view != TalkView::Agents {
            return el;
        }
        let n = self.rows.ids().len();
        let before = (0..i).rev().take_while(|i| !self.shows(*i));
        let mut hidden: Vec<usize> = before.collect();
        if (i + 1..n).all(|i| !self.shows(i)) {
            hidden.extend(i + 1..n);
        }
        if hidden.is_empty() {
            return el;
        }
        (div().relative().flex_none().flex().flex_col())
            .child(el)
            .child(self.marks_rows(hidden))
            .into_any_element()
    }

    pub(super) fn fades_in(&self, i: usize, el: AnyElement) -> AnyElement {
        let Some((since, rows)) = &self.talk.views.fresh else {
            return el;
        };
        if !rows.contains(&self.lasting(i)) {
            return el;
        }
        let shown = motion::TALK_COMES.at((self.talk.now - since) as f32);
        (div().flex_none().flex().flex_col())
            .opacity(shown)
            .child(el)
            .into_any_element()
    }

    fn open_line(&mut self, key: RowId) {
        let Some((y, _)) = self.row_top(key) else {
            return;
        };
        self.everything_at(key, y);
    }

    pub(super) fn everything_from_icon(&mut self, key: RowId) {
        let Some((host, (y, _))) = self.host_of(key).and_then(|h| Some((h, self.row_top(h)?)))
        else {
            return;
        };
        self.talk.kept.change(key, |k| k.put = false);
        self.everything_at(host, y);
    }

    fn everything_at(&mut self, row: RowId, y: f32) {
        self.talk.hovered = None;
        self.talk.views.to = Some((row, y));
        self.choose_view(TalkView::Everything);
    }

    fn choose_view(&mut self, view: TalkView) {
        self.talk.keep_view(view);
        self.wake_views();
    }

    pub(super) fn wake_views(&mut self) {
        self.talk.views.awake_until = ui::now_ms() + motion::VIEWS_STAY_MS as f64;
    }

    pub(super) fn show_hidden(&mut self, i: usize) {
        self.talk.views.jump = Some(i);
    }

    pub(crate) fn shows_sent(&mut self, own: bool) {
        let yours = self.talk.kept_view(&self.talk.boxes) == TalkView::Yours;
        if !self.shows_views() || yours {
            return;
        }
        if own {
            self.choose_view(TalkView::Yours);
            self.talk.views.at_once = true;
        }
        self.leave_place();
        self.follow_tail = true;
    }

    pub(in super::super) fn plan_below(&self) -> f32 {
        let narrow = self.body_width() < PLAN_W;
        match narrow {
            true => PLAN_BELOW * self.talk.room() / ui::TALK_VIEWS_ROOM,
            false => 0.,
        }
    }

    pub(in super::super) fn talk_views(&self) -> Option<gpui::Div> {
        if !self.switch_shows() {
            return None;
        }
        let (v, now) = (&self.talk.views, self.talk.now);
        let shown = v.shown.value(now);
        let hides = |d| match self.dropping {
            true => d,
            false => self.hides_rows(d),
        };
        let views = TalkViews {
            chat: self.win.id,
            view: self.talk.kept_view(&self.talk.boxes),
            news: v.news,
            bump: motion::talk_bump(now - v.bumped),
            shown,
            agent: self.shown_agent(),
            fill: self.fill(),
        };
        let me = self.me.clone();
        let on_view = Rc::new(move |view, _: &mut Window, cx: &mut App| {
            if let Some(me) = me.as_ref().and_then(gpui::WeakEntity::upgrade) {
                me.update(cx, |t, cx| {
                    t.choose_view(view);
                    cx.notify();
                });
            }
        });
        let me = self.me.clone();
        let (fade, cover) = (views.fade(), hides(views.cover()));
        let switch = hides(views.switch(on_view)).on_hover(move |over, _, cx| {
            let Some(me) = me.as_ref().and_then(gpui::WeakEntity::upgrade) else {
                return;
            };
            me.update(cx, |t, cx| {
                t.talk.views.hovered = *over;
                t.wake_views();
                cx.notify();
            });
        });
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .child(fade)
                .child(cover)
                .child(TalkViews::place(switch)),
        )
    }
}
