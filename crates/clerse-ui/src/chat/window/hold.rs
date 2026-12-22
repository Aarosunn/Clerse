//! Thread changes the page plays out before it shows them: `/clear` (the messages fade and lift
//! away one after another, then the empty chat takes their place) and the tool lines folding
//! (each collapses and fades before its wrench stands in for it). The window keeps drawing the
//! old thread while that plays, then swaps in the newest one it was handed. Unfolding needs no
//! hold: the lines are already there, and grow in as they appear.

use super::*;
use clerse_theme::motion::{self, ClearSchedule};
use std::collections::HashMap;
use std::time::{Duration, Instant};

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
        Item::Tool(r) => !r.state.busy(),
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
        Change::Clear => {
            let s = ClearSchedule::new(n, false);
            let last = s.item_delays_ms.last().copied().unwrap_or(0);
            motion::dur(last + s.fade_ms)
        }
        Change::Fold => motion::dur(motion::FOLD_MS),
    }
}

/// The window's click handler, gated: while `held` is set (a change plays out and the old
/// thread is still drawn) an event naming an item index is dropped, because the workbench
/// would resolve that index against the new thread. Everything else goes through.
pub(super) fn gate(on: EventHandler, held: Rc<std::cell::Cell<bool>>) -> EventHandler {
    Rc::new(move |e, w, cx| {
        if held.get() && e.item().is_some() {
            return;
        }
        on(e, w, cx)
    })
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
    /// The timer that ends it was started.
    pub armed: bool,
}

impl ThreadWindow {
    /// Take the thread `new` in place of the current one, or hold the current one while the
    /// change plays. True when what shows changed.
    pub(super) fn show_win(&mut self, new: &Win) -> bool {
        if let Some(h) = &mut self.hold {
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
                armed: false,
            });
            self.held.set(true);
            return true;
        }
        if !motion::disabled() && unfolds(&self.win.body, &new.body) {
            self.unfolded = Some((self.hold_serial + 1, Instant::now()));
            self.hold_serial += 1;
        }
        self.swap_win(new);
        true
    }

    /// Make `new` the thread shown, with what changes about following its tail and the composer.
    fn swap_win(&mut self, new: &Win) {
        // A turn that starts in an existing window follows its tail like a new one.
        // Sending re-follows too: a new user message at the end, even before the reply starts.
        // So does a new permission card, so its Allow / Deny are not left under the composer.
        if (streaming(&new.body) && !streaming(&self.win.body))
            || sent(&self.win.body, &new.body)
            || cards(&new.body) > cards(&self.win.body)
        {
            self.follow_tail = true;
        }
        if sent(&self.win.body, &new.body) {
            self.send_recoil += 1;
        }
        if is_empty_thread(&self.win.body) && !is_empty_thread(&new.body) {
            self.first_send_glide += 1;
        } else if !is_empty_thread(&self.win.body) && is_empty_thread(&new.body) {
            self.clear_glide += 1;
        }
        self.win = Rc::new(new.clone());
    }

    fn win_items(&self) -> &[Item] {
        items_of(&self.win.body)
    }

    /// The held change has played: show the thread that was waiting.
    pub(super) fn end_hold(&mut self) {
        self.held.set(false);
        if let Some(h) = self.hold.take() {
            self.swap_win(&h.pending);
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
        let wait = length(h.change, self.win_items().len());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |t, cx| {
                t.end_hold();
                cx.notify();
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
                    && at.elapsed() < Duration::from_millis(motion::UNFOLD_MS + 80) =>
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
            || self
                .unfolded
                .is_some_and(|(_, at)| at.elapsed() < Duration::from_millis(motion::UNFOLD_MS + 80))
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
        })
    }

    fn thread(items: Vec<Item>) -> Body {
        Body::Thread {
            items,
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
        // Ten messages: the stagger stops at the eighth, 144 ms in, then its 260 ms fade.
        assert_eq!(length(Change::Clear, 10), Duration::from_millis(144 + 260));
        assert_eq!(length(Change::Clear, 1), Duration::from_millis(260));
        assert_eq!(length(Change::Fold, 3), Duration::from_millis(220));
    }
}
