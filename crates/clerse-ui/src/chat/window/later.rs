use super::waits::{Part, left, step_one, step_rows};
use super::*;
use clerse_protocol::{NodeId, When};
use clerse_theme::motion::{self, Tween};

const ALL_SHOWN: usize = 3;
const SHOWN_FIRST: usize = 2;

#[derive(Clone, PartialEq)]
pub struct Later {
    pub chat: NodeId,
    pub count: usize,
    pub any: bool,
    pub has_file: bool,
    pub menu: Option<ui::LaterView>,
    pub shown: Option<(When, Option<i64>)>,
    pub missed: Vec<ui::LaterRow>,
}

#[derive(Default)]
pub(super) struct Missed {
    of: Option<Later>,
    open: bool,
    whole: Option<Tween>,
    rows: Vec<Part<ui::LaterRow>>,
    more: Option<Part<usize>>,
    turned: Option<Tween>,
    scroll: ScrollHandle,
    now: f64,
}

impl Missed {
    fn set(&mut self, of: Option<Later>) -> bool {
        if self.of == of {
            return false;
        }
        let chat = |l: &Option<Later>| l.as_ref().map(|l| l.chat);
        if chat(&self.of) != chat(&of) {
            *self = Missed::default();
        }
        self.of = of;
        true
    }

    pub(super) fn step(&mut self, now: f64) -> bool {
        self.now = now;
        let want = (self.of.as_ref()).map_or_default(|l| l.missed.clone());
        let stands = if want.is_empty() { 0. } else { 1. };
        let whole = self.whole.get_or_insert_with(|| Tween::at_rest(stands));
        whole.go(stands, now, motion::QUEUE_IN);
        if want.is_empty() {
            let leaves = !left(whole, now);
            if !leaves {
                (self.more, self.open) = (None, false);
                self.rows.clear();
            }
            return leaves;
        }
        let from = if self.rows.is_empty() { 1. } else { 0. };
        let folds = want.len() > ALL_SHOWN;
        self.open &= folds;
        let hidden = folds.then(|| want.len() - SHOWN_FIRST);
        let shown = if folds && !self.open {
            SHOWN_FIRST
        } else {
            usize::MAX
        };
        step_one(&mut self.more, hidden, from, now);
        let want = want.into_iter().take(shown).collect();
        step_rows(&mut self.rows, want, |r| r.id, from, now);
        let to = if self.open { 1. } else { 0. };
        let turned = self.turned.get_or_insert_with(|| Tween::at_rest(to));
        turned.go(to, now, motion::CARET_TURN);
        let parts = (self.rows.iter().map(|p| &p.shown))
            .chain(self.more.iter().map(|p| &p.shown))
            .chain(self.whole.iter())
            .chain(self.turned.iter());
        parts.into_iter().any(|t| t.running(now))
    }
}

impl ThreadWindow {
    pub(crate) fn set_later(&mut self, of: Option<Later>) -> bool {
        self.missed.set(of)
    }

    pub(crate) fn later_shown(&self) -> Option<(When, Option<i64>)> {
        self.missed.of.as_ref()?.shown
    }

    pub(super) fn with_later(&self, composer: ui::Composer, composer_w: f32) -> ui::Composer {
        let Some(of) = &self.missed.of else {
            return composer;
        };
        let (id, on) = (self.win.id, self.on_event.clone());
        let me = self.me.clone();
        let on: ui::OnLater = Rc::new(move |hit, w: &mut Window, cx: &mut App| {
            if hit != ui::LaterHit::More {
                return on(WinEvent::Later(id, hit), w, cx);
            }
            if let Some(me) = me.as_ref().and_then(gpui::WeakEntity::upgrade) {
                me.update(cx, |t, cx| {
                    t.missed.open = !t.missed.open;
                    cx.notify();
                });
            }
        });
        let mark = ui::LaterMark {
            count: of.count,
            off: !of.any && (self.box_empty || of.has_file),
            open: of.menu.is_some(),
        };
        let menu = of.menu.clone().map(|menu| ui::LaterView {
            room: composer_w,
            ..menu
        });
        let composer = match self.missed_rows(composer_w) {
            Some(rows) => composer.missed(rows, &on),
            None => composer,
        };
        composer.later(mark, menu, on)
    }

    fn missed_rows(&self, width: f32) -> Option<ui::Missed<'_>> {
        let (m, now) = (&self.missed, self.missed.now);
        if m.rows.is_empty() {
            return None;
        }
        let value = |t: &Option<Tween>| t.as_ref().map_or(0., |t| t.value(now));
        Some(ui::Missed {
            width,
            agent: self.shown_agent(),
            shown: value(&m.whole),
            rows: (m.rows.iter())
                .map(|p| ui::MissedRow {
                    row: p.of.clone(),
                    shown: p.shown.value(now),
                })
                .collect(),
            more: m.more.as_ref().map(|p| ui::WaitsMore {
                hidden: p.of,
                open: m.open,
                turned: value(&m.turned),
                shown: p.shown.value(now),
            }),
            scroll: &m.scroll,
        })
    }

    pub(super) fn over_its_time(&self, i: usize, message: gpui::Div) -> AnyElement {
        match self.sent_at(i) {
            Some(clock) => (div().w_full().flex().flex_col())
                .child(message)
                .child(clock)
                .into_any_element(),
            None => message.into_any_element(),
        }
    }

    fn sent_at(&self, i: usize) -> Option<gpui::Div> {
        let node = (*self.nodes.get(i)?)?;
        let clock = self.reply_meta.get(i)?.sent?;
        Some(ui::sent_at(node as u64, clock.says()))
    }
}
