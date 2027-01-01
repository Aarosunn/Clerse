use super::*;
use clerse_theme::motion::{self, ClearSchedule};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Clear,
    Fold,
}

fn finished_tool(it: &Item) -> bool {
    match it {
        Item::Tool(r) => r.over(),
        Item::ToolGroup(g) => !g.state.busy(),
        _ => false,
    }
}

fn items_of(b: &Body) -> &[Item] {
    match b {
        Body::Thread { items, .. } => items,
        _ => &[],
    }
}

fn folded(v: &[Item]) -> bool {
    v.iter().any(|i| !i.minimised().is_empty())
}

fn leaves(it: &Item, old: &[Item], new: &[Item]) -> bool {
    match it {
        Item::Silent { what, .. } => {
            let stays = |n: &Item| matches!(n, Item::Silent { what: n, .. } if n == what);
            !new.iter().any(stays)
        }
        _ => finished_tool(it) && !folded(old) && folded(new),
    }
}

pub(super) fn change(old: &Body, new: &Body) -> Option<Change> {
    let (old, new) = (items_of(old), items_of(new));
    if !old.is_empty() && new.is_empty() {
        Some(Change::Clear)
    } else if old.iter().any(|it| leaves(it, old, new)) {
        Some(Change::Fold)
    } else {
        None
    }
}

pub(super) fn unfolds(old: &Body, new: &Body) -> bool {
    let (old, new) = (items_of(old), items_of(new));
    folded(old) && !folded(new) && new.iter().any(finished_tool)
}

pub(super) fn length(change: Change, n: usize) -> Duration {
    match change {
        Change::Clear => motion::dur(ClearSchedule::new(n, false).out_total_ms(false)),
        Change::Fold => motion::dur(motion::TOOL_FOLD.ms),
    }
}

pub(super) struct Hold {
    pub change: Change,
    pub pending: Win,
    pub nodes: Vec<Option<clerse_protocol::NodeId>>,
    pub lasting: Vec<Option<clerse_protocol::NodeId>>,
    pub serial: u64,
    pub leaving: HashMap<RowId, Option<f32>>,
    pub since: f64,
    pub wait: Duration,
    pub armed: bool,
}

impl ThreadWindow {
    pub(super) fn show_win(&mut self, new: &Win) -> bool {
        let lines = self.lines_left;
        let now = self.clock();
        self.note_cut(new);
        if let Some(h) = &mut self.hold {
            if h.change == Change::Clear && !lines.is_zero() {
                h.wait = h
                    .wait
                    .max(Duration::from_secs_f64((now - h.since).max(0.)) + lines);
            }
            if h.pending != *new {
                h.pending = new.clone();
            }
            return false;
        }
        if self.win.looks_like(new) {
            return false;
        }
        if !motion::disabled()
            && let Some(c) = change(&self.win.body, &new.body)
        {
            self.hold_serial += 1;
            let list = self.list.borrow();
            let (was, next) = (self.win_items(), items_of(&new.body));
            let leaving = (was.iter().zip(self.rows.ids()))
                .filter(|(it, _)| leaves(it, was, next))
                .map(|(_, k)| (*k, list.heights.px_of(*k)))
                .collect();
            drop(list);
            self.hold = Some(Hold {
                change: c,
                pending: new.clone(),
                nodes: self.nodes.clone(),
                lasting: self.lasting.clone(),
                serial: self.hold_serial,
                leaving,
                since: self.clock(),
                wait: self.hold_length(c),
                armed: false,
            });
            if c == Change::Clear {
                self.hover.clear();
            }
            if let Some(settled) = &mut self.settled {
                settled.extend(self.rows.ids().iter().copied());
            }
            return true;
        }
        if !motion::disabled() && unfolds(&self.win.body, &new.body) {
            self.unfolded = Some((self.hold_serial + 1, motion::now()));
            self.hold_serial += 1;
        }
        self.swap_win(new);
        true
    }

    pub(super) fn swap_win(&mut self, new: &Win) {
        let begins = streaming(&new.body) && !streaming(&self.win.body);
        if (begins || sent(&self.win.body, &new.body)) && !self.reads_on(new) {
            self.follow_tail = true;
        }
        let asks = asked(&new.body);
        if !asks.is_empty() && asks != asked(&self.win.body) {
            (self.follow_tail, self.card_first) = (true, true);
        }
        if asks_first(&self.win) && !asks_first(new) {
            self.sends = (self.sends.0 + 1, Some(SendMove::Glide));
        } else if sent(&self.win.body, &new.body) {
            self.sends = (self.sends.0 + 1, Some(SendMove::Recoil));
        } else if !asks_first(&self.win) && asks_first(new) {
            self.cleared = Some(self.clock());
        }
        self.note_new_changes(new);
        self.win = Rc::new(new.clone());
    }

    fn hold_length(&self, c: Change) -> Duration {
        let own = length(c, self.win_items().len());
        match c {
            Change::Clear => own.max(self.lines_left),
            Change::Fold => own,
        }
    }

    fn note_cut(&mut self, new: &Win) {
        let was = self.win.pane == Some(WindowKind::Branch);
        if was && new.pane == Some(WindowKind::Detached) && !motion::disabled() {
            self.cut = Some(self.clock());
        }
    }

    pub(super) fn cut_label(&self) -> Option<(bool, f32)> {
        let ms = ((self.now - self.cut?) * 1e3) as f32;
        if ms >= (motion::CLEAR_LINE.ms + motion::CLEAR_LABEL_IN.ms) as f32 {
            return None;
        }
        Some(motion::clear_label(ms))
    }

    pub(super) fn since_clear(&self, now: f64) -> Option<f32> {
        let ms = ((now - self.cleared?) * 1e3) as f32;
        (!motion::disabled() && ms < motion::CLEAR_COMPOSER.total_ms() as f32).then_some(ms)
    }

    pub fn clear_title(&self) -> Option<(Option<gpui::SharedString>, f32)> {
        let now = self.clock();
        if let Some(h) = self.hold.as_ref().filter(|h| h.change == Change::Clear) {
            let ms = ((now - h.since) * 1e3) as f32;
            let old = self.win.title.clone().into();
            return Some((Some(old), 1. - motion::CLEAR_OUT.at(ms)));
        }
        let ms = self.since_clear(now)?;
        Some((None, motion::CLEAR_HEAD_IN.at(ms)))
    }

    pub(super) fn held_about(&self) -> Option<AnyElement> {
        let row = self.about()?;
        let Some(h) = self.hold.as_ref().filter(|h| h.change == Change::Clear) else {
            return Some(row);
        };
        Some(motion::play(
            div().relative().child(row).children(self.cover_leaving()),
            gpui::ElementId::Name(format!("clear-about-{}-{}", self.win.id, h.serial).into()),
            motion::CLEAR_OUT,
            |d, e| d.opacity(1. - e),
        ))
    }

    pub(super) fn cover_leaving(&self) -> Option<gpui::Div> {
        self.hold.as_ref().filter(|h| h.change == Change::Clear)?;
        let press = self.emit_down(WinEvent::Select(self.win.id));
        Some(
            div()
                .absolute()
                .inset_0()
                .block_mouse_except_scroll()
                .on_mouse_down(MouseButton::Left, press),
        )
    }

    fn win_items(&self) -> &[Item] {
        items_of(&self.win.body)
    }

    pub(super) fn end_hold(&mut self) {
        if let Some(h) = self.hold.take() {
            self.swap_win(&h.pending);
        }
    }

    pub fn land_change(&mut self, cx: &mut Context<Self>) {
        if self.in_hold() {
            self.end_hold();
            cx.notify();
        }
    }

    pub fn in_hold(&self) -> bool {
        self.hold.is_some()
    }

    pub fn arm_hold(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &mut self.hold else { return };
        if h.armed {
            return;
        }
        h.armed = true;
        let serial = h.serial;
        let wait_of = move |t: &Self| {
            let mine = t.hold.as_ref().filter(|h| h.serial == serial);
            mine.map(|h| h.wait)
        };
        cx.spawn(async move |this, cx| {
            let mut waited = Duration::ZERO;
            while let Ok(Some(wait)) = this.read_with(cx, |t, _| wait_of(t))
                && wait > waited
            {
                cx.background_executor().timer(wait - waited).await;
                waited = wait;
            }
            this.update(cx, |t, cx| {
                if wait_of(t).is_some() {
                    t.end_hold();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn key_nodes(&self) -> &[Option<clerse_protocol::NodeId>] {
        self.hold.as_ref().map_or(&self.nodes, |h| &h.nodes)
    }

    pub(super) fn lasting_nodes(&self) -> &[Option<clerse_protocol::NodeId>] {
        self.hold.as_ref().map_or(&self.lasting, |h| &h.lasting)
    }

    pub(super) fn held_row(&self, i: usize, it: &Item, big: bool, el: AnyElement) -> AnyElement {
        use gpui::px;
        if let Some(h) = &self.hold {
            let leaves_at = |i: usize| {
                let id = self.rows.ids().get(i);
                id.is_some_and(|id| h.leaving.contains_key(id))
            };
            let id = |what: &str| {
                gpui::ElementId::Name(format!("{what}-{}-{}-{i}", self.win.id, h.serial).into())
            };
            return match h.change {
                Change::Clear => motion::play(
                    div().relative().child(el),
                    id("clear-out"),
                    motion::Motion {
                        delay_ms: i.min(motion::CLEAR_STAGGER_MAX) as u64
                            * motion::CLEAR_STAGGER_MS,
                        ..motion::CLEAR_OUT
                    },
                    |d, e| d.top(u(-CLEAR_LIFT * e)).opacity(1. - e),
                ),
                Change::Fold if leaves_at(i) => {
                    let was = (self.rows.ids().get(i)).and_then(|k| *h.leaving.get(k)?);
                    let gap = item_gap(big);
                    let (above, _) = room_around(self.win_items(), i, big);
                    let next = self.win_items().get(i + 1);
                    let end = match (it, next) {
                        (Item::Silent { .. }, Some(Item::Silent { .. })) if !leaves_at(i + 1) => {
                            above
                        }
                        (Item::Silent { .. }, _) => -gap,
                        _ => above,
                    };
                    motion::play(
                        div().overflow_hidden().child(el),
                        id("fold"),
                        motion::TOOL_FOLD,
                        move |d, e| {
                            let d = d.opacity(1. - e).mt(u(above + (end - above) * e));
                            match was {
                                Some(h) => d.max_h(px(h * (1. - e))),
                                None => d,
                            }
                        },
                    )
                }
                Change::Fold => self.set_apart(i, big, el),
            };
        }
        let el = self.set_apart(i, big, el);
        match self.unfolded {
            Some((serial, at))
                if finished_tool(it)
                    && motion::since(at) < Duration::from_millis(motion::TOOL_UNFOLD.ms + 80) =>
            {
                let line = if big { TYPE_TOOL_ROW } else { TYPE_TOOL_LINE };
                let rows = match it {
                    Item::ToolGroup(g) if g.open => 1 + g.rows.len(),
                    _ => 1,
                };
                let natural = rows as f32 * line * TOOL_LINE_EM;
                motion::play(
                    div().overflow_hidden().child(el),
                    gpui::ElementId::Name(format!("unfold-{}-{serial}-{i}", self.win.id).into()),
                    motion::TOOL_UNFOLD,
                    move |d, e| {
                        if e >= 1. {
                            d
                        } else {
                            d.max_h(u(natural * e)).opacity(e)
                        }
                    },
                )
            }
            _ => el,
        }
    }

    fn set_apart(&self, i: usize, big: bool, el: AnyElement) -> AnyElement {
        match room_around(self.win_items(), i, big) {
            (0., 0.) => el,
            (above, below) => {
                let d = div().flex_none().mt(u(above)).mb(u(below));
                d.child(el).into_any_element()
            }
        }
    }

    pub(super) fn holding(&self) -> bool {
        self.hold.is_some()
            || self.unfolded.is_some_and(|(_, at)| {
                motion::since(at) < Duration::from_millis(motion::TOOL_UNFOLD.ms + 80)
            })
            || self.cut_label().is_some()
            || self.since_clear(self.now).is_some()
    }
}

fn room_around(items: &[Item], i: usize, big: bool) -> (f32, f32) {
    let gap = item_gap(big);
    let before = i.checked_sub(1).map(|i| &items[i]);
    match (&items[i], before) {
        (Item::Note(_), _) => (0., NOTE_ROOM - gap),
        (Item::Silent { .. }, Some(Item::Silent { .. })) => (-gap, 0.),
        (Item::Silent { .. }, Some(_)) => (SILENT_ROOM - gap, 0.),
        _ => (0., 0.),
    }
}

const NOTE_ROOM: f32 = 10.;
const SILENT_ROOM: f32 = 16.;
const CLEAR_LIFT: f32 = 10.;
const TOOL_LINE_EM: f32 = 2.1;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::{ToolRow, ToolState};

    fn tool(state: ToolState) -> Item {
        Item::Tool(ToolRow {
            index: 0,
            verb: "Read".into(),
            target: "a.rs".into(),
            file: None,
            stat: None,
            time: None,
            state,
            opens: false,
            also: None,
            background: None,
            command: None,
        })
    }

    fn thread(items: Vec<Item>) -> Body {
        Body::Thread {
            items: items.into(),
            composer: Composer::Compact {
                placeholder: String::new(),
            },
        }
    }

    #[test]
    fn clearing_a_thread_and_folding_its_tools_are_held_but_nothing_else() {
        let done = tool(ToolState::Done);
        let bare = Item::ToolsFolded(vec![done.clone()]);
        assert_eq!(
            change(&thread(vec![done.clone()]), &thread(vec![])),
            Some(Change::Clear)
        );
        assert_eq!(change(&thread(vec![]), &thread(vec![])), None);
        assert_eq!(
            change(&thread(vec![done.clone()]), &thread(vec![bare.clone()])),
            Some(Change::Fold)
        );
        assert_eq!(
            change(
                &thread(vec![tool(ToolState::Running)]),
                &thread(vec![bare.clone()])
            ),
            None
        );
        assert!(unfolds(&thread(vec![bare]), &thread(vec![done.clone()])));
        let reply = || Item::reply(Vec::<crate::canvas::scene::Block>::new(), vec![], false);
        let mut carried = reply();
        if let Item::Assistant { after, .. } = &mut carried {
            after.tools.push(done.clone());
        }
        assert_eq!(
            change(
                &thread(vec![reply(), done.clone()]),
                &thread(vec![carried.clone()])
            ),
            Some(Change::Fold)
        );
        assert!(unfolds(
            &thread(vec![carried]),
            &thread(vec![reply(), done])
        ));
    }

    #[test]
    fn a_clear_lasts_to_the_last_messages_fade_and_a_fold_220_ms() {
        let ms = |ms| Duration::from_millis(if motion::disabled() { 0 } else { ms });
        assert_eq!(length(Change::Clear, 10), ms(144 + 260));
        assert_eq!(length(Change::Clear, 1), ms(260));
        assert_eq!(length(Change::Fold, 3), ms(220));
    }
}
