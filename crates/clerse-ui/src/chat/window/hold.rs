//! Thread changes the page plays out before it shows them: `/clear` (the messages fade and lift
//! away one after another, then the empty chat takes their place) and the tool lines folding
//! (each collapses and fades before its wrench stands in for it). The window keeps drawing the
//! old thread while that plays, then swaps in the newest one it was handed. Unfolding needs no
//! hold: the lines are already there, and grow in as they appear.

use super::*;
use clerse_theme::motion::{self, ClearSchedule};
use std::collections::HashMap;
use std::time::Duration;

/// What changed in a thread, as far as the page animates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// Every message went (`/clear`).
    Clear,
    /// The finished tool lines minimised to wrenches.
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

/// Some tool lines are minimised to wrenches (after a reply's words or on a line of their own).
fn folded(v: &[Item]) -> bool {
    v.iter().any(|i| !i.minimised().is_empty())
}

/// How the thread `old` became `new`, when the page animates it.
pub(super) fn change(old: &Body, new: &Body) -> Option<Change> {
    let (old, new) = (items_of(old), items_of(new));
    if !old.is_empty() && new.is_empty() {
        Some(Change::Clear)
    } else if !folded(old) && folded(new) && old.iter().any(finished_tool) {
        Some(Change::Fold)
    } else {
        None
    }
}

/// The wrenches came apart again: the tool lines are back.
pub(super) fn unfolds(old: &Body, new: &Body) -> bool {
    let (old, new) = (items_of(old), items_of(new));
    folded(old) && !folded(new) && new.iter().any(finished_tool)
}

/// How long `change` takes to play, for a thread of `n` items.
pub(super) fn length(change: Change, n: usize) -> Duration {
    match change {
        Change::Clear => motion::dur(ClearSchedule::new(n, false).out_total_ms(false)),
        Change::Fold => motion::dur(motion::FOLD_MS),
    }
}

/// A change being played out.
pub(super) struct Hold {
    pub change: Change,
    /// The thread to show once it has played; kept current while it plays.
    pub pending: Win,
    /// The nodes the held items were keyed by (the workbench hands the new ones over already).
    pub nodes: Vec<Option<clerse_protocol::NodeId>>,
    /// Counts the holds, so each plays from its start.
    pub serial: u64,
    /// The height (screen px) each finished tool line had when the fold began.
    pub heights: HashMap<RowId, f32>,
    /// When it began (the window's clock), and how long it plays.
    pub since: f64,
    pub wait: Duration,
    /// The timer that ends it was started.
    pub armed: bool,
}

impl ThreadWindow {
    /// Take the thread `new` in place of the current one, or hold the current one while the
    /// change plays. True when what shows changed.
    pub(super) fn show_win(&mut self, new: &Win) -> bool {
        let lines = self.lines_left;
        let now = self.clock();
        self.note_cut(new);
        if let Some(h) = &mut self.hold {
            // The branches may be cut just after the thread emptied: the answer to `chat.clear`
            // comes before the daemon's events.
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
        // Where it stands is the canvas's business, except in a stack: its tabs are laid out by
        // the rects of its members.
        let same = if new.stack.is_some() {
            *self.win == *new
        } else {
            self.win.looks_like(new)
        };
        if same {
            return false;
        }
        if !motion::disabled()
            && let Some(c) = change(&self.win.body, &new.body)
        {
            self.hold_serial += 1;
            let list = self.list.borrow();
            let heights = (self.win_items().iter().zip(self.rows.ids()))
                .filter(|(it, _)| finished_tool(it))
                .filter_map(|(_, k)| Some((*k, list.heights.px_of(*k)?)))
                .collect();
            drop(list);
            self.hold = Some(Hold {
                change: c,
                pending: new.clone(),
                nodes: self.nodes.clone(),
                serial: self.hold_serial,
                heights,
                since: self.clock(),
                wait: self.hold_length(c),
                armed: false,
            });
            if c == Change::Clear {
                self.hover.clear();
            }
            // Every row is in its place: wrapped to leave, one that arrived here would play its
            // arrival again.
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

    /// Make `new` the thread shown, with what changes about following its tail and the composer.
    pub(super) fn swap_win(&mut self, new: &Win) {
        // A turn that starts in an existing window follows its tail like a new one.
        // Sending re-follows too: a new user message at the end, even before the reply starts.
        if (streaming(&new.body) && !streaming(&self.win.body)) || sent(&self.win.body, &new.body) {
            self.follow_tail = true;
        }
        // So does a card that comes, or that is the next one to answer: it shows from its start.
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
        self.win = Rc::new(new.clone());
    }

    /// How long `c` plays here: a clear also waits for the lines of the branches it cut loose.
    fn hold_length(&self, c: Change) -> Duration {
        let own = length(c, self.win_items().len());
        match c {
            Change::Clear => own.max(self.lines_left),
            Change::Fold => own,
        }
    }

    /// A branch that is cut loose from its message in `new` gives up its label in steps.
    fn note_cut(&mut self, new: &Win) {
        let was = self.win.pane == Some(WindowKind::Branch);
        if was && new.pane == Some(WindowKind::Detached) && !motion::disabled() {
            self.cut = Some(self.clock());
        }
    }

    /// The label of a branch just cut loose, while the old one goes and the new one comes:
    /// (it is the new one, opacity).
    pub(super) fn cut_label(&self) -> Option<(bool, f32)> {
        let ms = ((self.now - self.cut?) * 1e3) as f32;
        if ms >= (motion::CLEAR_LINE.ms + motion::CLEAR_LABEL_IN.ms) as f32 {
            return None;
        }
        Some(motion::clear_label(ms))
    }

    /// Ms since the empty chat took the cleared thread's place, while something of it moves.
    pub(super) fn since_clear(&self, now: f64) -> Option<f32> {
        let ms = ((now - self.cleared?) * 1e3) as f32;
        (!motion::disabled() && ms < motion::CLEAR_COMPOSER.total_ms() as f32).then_some(ms)
    }

    /// The chat's title outside the window while `/clear` plays: the old one for as long as the old
    /// thread shows (`None`: the scene's), and how strongly the crumb shows it.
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

    /// The description row, fading with the messages.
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

    /// Over what fades away on `/clear`: its buttons are none any more, so the pointer does not reach
    /// them. A press there is one on the window.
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

    /// The held change has played: show the thread that was waiting.
    pub(super) fn end_hold(&mut self) {
        if let Some(h) = self.hold.take() {
            self.swap_win(&h.pending);
        }
    }

    /// Show the thread that waits at once.
    pub fn land_change(&mut self, cx: &mut Context<Self>) {
        if self.in_hold() {
            self.end_hold();
            cx.notify();
        }
    }

    /// A change is being played out: the thread drawn is not the one the workbench has.
    pub fn in_hold(&self) -> bool {
        self.hold.is_some()
    }

    /// Start the timer that ends the hold, once. The workbench calls it right after it hands the
    /// window its thread (`apply`), so the hold ends on time whether or not the window draws.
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
            // It may have become longer meanwhile (`show_win`), or have ended before its time.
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

    /// The nodes the items shown now were keyed by.
    pub(super) fn key_nodes(&self) -> &[Option<clerse_protocol::NodeId>] {
        self.hold.as_ref().map_or(&self.nodes, |h| &h.nodes)
    }

    /// Row `i` as the held change draws it: a message fading and lifting away in its turn, a
    /// finished tool line folding shut; or, just after tool lines unfolded, a line growing in.
    pub(super) fn held_row(&self, i: usize, it: &Item, big: bool, el: AnyElement) -> AnyElement {
        use gpui::px;
        if let Some(h) = &self.hold {
            let id = |what: &str| {
                gpui::ElementId::Name(format!("{what}-{}-{}-{i}", self.win.id, h.serial).into())
            };
            return match h.change {
                Change::Clear => motion::animate_delayed(
                    div().relative().child(el),
                    id("clear-out"),
                    i.min(motion::CLEAR_STAGGER_MAX) as u64 * motion::CLEAR_STAGGER_MS,
                    motion::CLEAR_FADE_MS,
                    motion::ease_in_out,
                    |d, e| d.top(u(-CLEAR_LIFT * e)).opacity(1. - e),
                ),
                Change::Fold if finished_tool(it) => {
                    let was = self
                        .rows
                        .ids()
                        .get(i)
                        .and_then(|k| h.heights.get(k))
                        .copied();
                    motion::animate_eased(
                        div().overflow_hidden().child(el),
                        id("fold"),
                        motion::dur(motion::FOLD_MS),
                        motion::ease_in_out,
                        move |d, e| {
                            let d = d.opacity(1. - e);
                            match was {
                                Some(h) => d.max_h(px(h * (1. - e))),
                                None => d,
                            }
                        },
                    )
                }
                Change::Fold => el,
            };
        }
        match self.unfolded {
            Some((serial, at))
                if finished_tool(it)
                    && motion::since(at) < Duration::from_millis(motion::UNFOLD_MS + 80) =>
            {
                let line = if big { TYPE_TOOL_ROW } else { TYPE_TOOL_LINE };
                let rows = match it {
                    Item::ToolGroup(g) if g.open => 1 + g.rows.len(),
                    _ => 1,
                };
                let natural = rows as f32 * line * TOOL_LINE_EM;
                motion::animate_eased(
                    div().overflow_hidden().child(el),
                    gpui::ElementId::Name(format!("unfold-{}-{serial}-{i}", self.win.id).into()),
                    motion::dur(motion::UNFOLD_MS),
                    motion::ease_lift,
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

    /// Whether a change plays on now, so the window wants every frame.
    pub(super) fn holding(&self) -> bool {
        self.hold.is_some()
            || self.unfolded.is_some_and(|(_, at)| {
                motion::since(at) < Duration::from_millis(motion::UNFOLD_MS + 80)
            })
            || self.cut_label().is_some()
            || self.since_clear(self.now).is_some()
    }
}

/// How far a message lifts as it fades away on `/clear` (page `translateY(-10px)`).
const CLEAR_LIFT: f32 = 10.;
/// A tool line's height in its type size, by estimate (type's line plus its padding): what an
/// unfolding line grows to.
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
            stat: None,
            time: None,
            state,
            opens: false,
            also: None,
            background: None,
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
        // A running tool is not folded: nothing to play.
        assert_eq!(
            change(
                &thread(vec![tool(ToolState::Running)]),
                &thread(vec![bare.clone()])
            ),
            None
        );
        assert!(unfolds(&thread(vec![bare]), &thread(vec![done.clone()])));
        // A wrench after a reply's words is a fold too.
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
        // With motion off nothing plays, so nothing is waited for.
        let ms = |ms| Duration::from_millis(if motion::disabled() { 0 } else { ms });
        // Ten messages: the stagger stops at the eighth, 144 ms in, then its 260 ms fade.
        assert_eq!(length(Change::Clear, 10), ms(144 + 260));
        assert_eq!(length(Change::Clear, 1), ms(260));
        assert_eq!(length(Change::Fold, 3), ms(220));
    }
}
