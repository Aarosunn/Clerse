use super::*;
use clerse_protocol::{MessageId, NodeId};
use clerse_theme::motion::{self, Tween};

use crate::canvas::scene::Sender;

const SHOWN_FIRST: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Waits {
    pub chat: NodeId,
    pub halted: Option<String>,
    pub asks: bool,
    pub rows: Vec<WaitsFrom>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WaitsFrom {
    pub id: MessageId,
    pub sender: Sender,
    pub says: String,
}

pub(super) struct Part<T> {
    pub of: T,
    pub shown: Tween,
}

pub(super) struct Tray {
    of: Option<Waits>,
    open: bool,
    whole: Tween,
    halt: Option<Part<String>>,
    rows: Vec<Part<WaitsFrom>>,
    more: Option<Part<usize>>,
    turned: Tween,
    scroll: ScrollHandle,
    drawn: bool,
    now: f64,
}

impl Default for Tray {
    fn default() -> Self {
        Tray {
            of: None,
            open: false,
            whole: Tween::at_rest(0.),
            halt: None,
            rows: vec![],
            more: None,
            turned: Tween::at_rest(0.),
            scroll: ScrollHandle::new(),
            drawn: false,
            now: 0.,
        }
    }
}

pub(super) fn step_one<T>(part: &mut Option<Part<T>>, want: Option<T>, from: f32, now: f64) {
    match (part.as_mut(), want) {
        (Some(p), Some(of)) => {
            p.of = of;
            p.shown.go(1., now, motion::QUEUE_IN);
        }
        (Some(p), None) => p.shown.go(0., now, motion::QUEUE_IN),
        (None, Some(of)) => {
            let mut shown = Tween::at_rest(from);
            shown.go(1., now, motion::QUEUE_IN);
            *part = Some(Part { of, shown });
        }
        (None, None) => {}
    }
    if part.as_ref().is_some_and(|p| left(&p.shown, now)) {
        *part = None;
    }
}

pub(super) fn left(shown: &Tween, now: f64) -> bool {
    shown.target() == 0. && !shown.running(now)
}

pub(super) fn step_rows<T: Clone>(
    rows: &mut Vec<Part<T>>,
    want: Vec<T>,
    id: fn(&T) -> i64,
    from: f32,
    now: f64,
) {
    for p in &mut *rows {
        if want.iter().all(|w| id(w) != id(&p.of)) {
            p.shown.go(0., now, motion::QUEUE_IN);
        }
    }
    let mut next = 0;
    for of in want {
        let at = rows.iter().position(|p| id(&p.of) == id(&of));
        let at = at.unwrap_or_else(|| {
            let shown = Tween::at_rest(from);
            let of = of.clone();
            rows.insert(next, Part { of, shown });
            next
        });
        rows[at].of = of;
        rows[at].shown.go(1., now, motion::QUEUE_IN);
        next = at + 1;
    }
    rows.retain(|p| !left(&p.shown, now));
}

impl Tray {
    pub(super) fn set(&mut self, of: Option<Waits>) -> bool {
        if self.of == of {
            return false;
        }
        let chat = |w: &Option<Waits>| w.as_ref().map(|w| w.chat);
        if chat(&self.of).is_some() && chat(&of).is_some() && chat(&self.of) != chat(&of) {
            *self = Tray::default();
        }
        self.of = of;
        true
    }

    pub(super) fn more_to_come(&self) -> bool {
        (self.of.as_ref()).is_some_and(|w| w.halted.is_none() && !w.asks && !w.rows.is_empty())
    }

    pub(super) fn step(&mut self, now: f64) -> bool {
        self.now = now;
        let first = !std::mem::replace(&mut self.drawn, true);
        let Some(of) = self.of.clone() else {
            self.whole.go(0., now, motion::QUEUE_IN);
            if left(&self.whole, now) {
                (self.halt, self.more, self.open) = (None, None, false);
                self.rows.clear();
            }
            return self.whole.running(now);
        };
        self.open &= of.rows.len() > SHOWN_FIRST;
        let comes = self.rows.is_empty() && self.halt.is_none();
        let from = if comes { 1. } else { 0. };
        if first {
            self.whole = Tween::at_rest(1.);
        }
        self.whole.go(1., now, motion::QUEUE_IN);
        let hidden = of.rows.len().saturating_sub(SHOWN_FIRST);
        let shown = if self.open { usize::MAX } else { SHOWN_FIRST };
        let rows: Vec<WaitsFrom> = of.rows.into_iter().take(shown).collect();
        step_one(&mut self.halt, of.halted, from, now);
        step_one(&mut self.more, (hidden > 0).then_some(hidden), from, now);
        step_rows(&mut self.rows, rows, |w| w.id, from, now);
        let turned = if self.open { 1. } else { 0. };
        self.turned.go(turned, now, motion::CARET_TURN);
        let mut parts = (self.rows.iter().map(|p| &p.shown))
            .chain(self.halt.iter().map(|p| &p.shown))
            .chain(self.more.iter().map(|p| &p.shown))
            .chain([&self.whole, &self.turned]);
        parts.any(|t| t.running(now))
    }
}

impl ThreadWindow {
    pub(crate) fn set_waits(&mut self, of: Option<Waits>) -> bool {
        self.tray.set(of)
    }

    pub(super) fn tray_stands(&self) -> bool {
        !self.tray.rows.is_empty() || self.tray.halt.is_some()
    }

    pub(super) fn waits(&self, width: f32) -> Option<gpui::Div> {
        let (tray, now) = (&self.tray, self.tray.now);
        if !self.tray_stands() {
            return None;
        }
        let on = self.on_event.clone();
        let me = self.me.clone();
        let chat = tray.of.as_ref().map(|w| w.chat);
        let on_hit = move |hit, w: &mut Window, cx: &mut App| {
            if hit == ui::WaitsHit::More {
                let me = me.as_ref().and_then(gpui::WeakEntity::upgrade);
                if let Some(me) = me {
                    me.update(cx, |t, cx| {
                        t.tray.open = !t.tray.open;
                        cx.notify();
                    });
                }
            } else if let Some(chat) = chat {
                on(WinEvent::Waits(chat, hit), w, cx);
            }
        };
        let rows = tray.rows.iter().map(|p| ui::WaitsRow {
            id: p.of.id,
            from: p.of.sender.drawn(),
            says: p.of.says.clone().into(),
            shown: p.shown.value(now),
        });
        Some(ui::waits(ui::Waits {
            key: self.win.id,
            width,
            agent: self.shown_agent(),
            shown: tray.whole.value(now),
            halt: tray.halt.as_ref().map(|p| ui::WaitsHalt {
                why: p.of.clone().into(),
                shown: p.shown.value(now),
            }),
            rows: rows.collect(),
            more: tray.more.as_ref().map(|p| ui::WaitsMore {
                hidden: p.of,
                open: tray.open,
                turned: tray.turned.value(now),
                shown: p.shown.value(now),
            }),
            scroll: &tray.scroll,
            on: Rc::new(on_hit),
        }))
    }
}
