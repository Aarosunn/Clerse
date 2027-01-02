//! The views of the terminal cards: one each, from the first time it is drawn until its terminal
//! is gone.

use super::*;
use crate::canvas::paint::CardViews;
use crate::terminal::{CardIs, KeptOutput, Questions, TerminalCardView};
use crate::viewer::card_win;
use crate::views::window::{WinKey, cards_of, window_of_card};
use clerse_protocol::Card;
use std::cell::Cell;

#[derive(Default)]
pub(crate) struct Shells {
    used: Vec<WinId>,
    wait_for_keys: Option<WinKey>,
    escape_ends_a_drag: Rc<Cell<bool>>,
}

impl Shells {
    pub(crate) fn escape_ends_a_drag(&self) -> EscapeEndsADrag {
        self.escape_ends_a_drag.set(true);
        EscapeEndsADrag(self.escape_ends_a_drag.clone())
    }
}

/// While it lives, Escape is no key for a shell.
pub(crate) struct EscapeEndsADrag(Rc<Cell<bool>>);

impl Drop for EscapeEndsADrag {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl Workbench {
    pub(crate) fn card_views(&self) -> CardViews<'_> {
        CardViews {
            windows: &self.windows,
            terminals: &self.terminals,
        }
    }

    pub fn show_printed(&mut self, printed: &[u8], window: &mut Window, cx: &mut Context<Self>) {
        self.sync_terminals(window, cx);
        for card in self.terminals.values() {
            card.update(cx, |card, cx| {
                card.print(printed, Questions::LeaveUnanswered, cx);
            });
        }
    }

    pub(super) fn sync_terminals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let drawn: Vec<_> = (self.scene.windows.iter())
            .filter_map(|w| match w.body {
                Body::LiveTerminal { running } => Some((w.id, running, w.title.clone(), w.rect)),
                _ => None,
            })
            .collect();
        let listed: Vec<Card> = (self.live_ref().iter().flat_map(|l| &l.model.terminals))
            .map(|t| Card::Terminal { terminal: t.id })
            .collect();
        let stays = |id: &WinId| {
            drawn.iter().any(|(w, ..)| w == id) || listed.iter().any(|c| card_win(*c) == *id)
        };
        self.terminals.retain(|id, _| stays(id));
        self.shells.used.retain(stays);
        for (id, running, name, rect) in drawn {
            let size = (rect.w, rect.h);
            let card = match self.terminals.get(&id) {
                Some(card) => card.clone(),
                None => {
                    let card = listed.iter().find(|c| card_win(**c) == id).copied();
                    let made = self.open_card(id, card, (&name, size), window, cx);
                    self.terminals.insert(id, made.clone());
                    made
                }
            };
            card.update(cx, |card, cx| {
                card.set_name(&name, cx);
                card.set_running(running, cx);
                card.set_size(size, cx);
            });
        }
        if let Some(key) = self.shells.wait_for_keys.take() {
            // gpui: what gets the focus while a frame is drawn hears of it only after the next.
            cx.defer_in(window, move |t, window, cx| {
                t.focus_a_shell_of(key, window, cx);
            });
        }
    }

    fn open_card(
        &self,
        id: WinId,
        card: Option<Card>,
        (name, size): (&str, (f32, f32)),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TerminalCardView> {
        let escape = self.shells.escape_ends_a_drag.clone();
        let name = name.to_string();
        let made = cx.new(|cx| {
            let kept = KeptOutput::default();
            TerminalCardView::new(id, name, size, &kept, window, cx).stands_in_a_window(escape)
        });
        if let Some(card) = card {
            cx.subscribe(&made, move |t, _, is: &CardIs, cx| match is {
                CardIs::Held(at) => t.grab_card(card, *at, false, cx),
                CardIs::WithKeys => t.shell_has_keys(card, cx),
                CardIs::WithoutKeys => t.shell_lost_keys(card, cx),
            })
            .detach();
        }
        made
    }

    fn shell_has_keys(&mut self, card: Card, cx: &mut Context<Self>) {
        self.shells.used.retain(|id| *id != card_win(card));
        self.shells.used.push(card_win(card));
        if let Some(key) = self.live_ref().and_then(|l| window_of_card(l, card)) {
            self.select_views(key, cx);
        }
        if let Some(l) = self.live_mut() {
            (l.ui.lit, l.ui.keys_in) = (None, Some(card));
            l.dirty = true;
        }
        cx.notify();
    }

    fn shell_lost_keys(&mut self, card: Card, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.ui.keys_in.take_if(|c| *c == card).is_some()
        {
            l.dirty = true;
            cx.notify();
        }
    }

    pub(crate) fn keys_to_a_shell_of(
        &mut self,
        key: WinKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_a_shell_of(key, window, cx) {
            self.shells.wait_for_keys = Some(key);
            cx.notify();
        }
    }

    fn focus_a_shell_of(
        &mut self,
        key: WinKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(l) = self.live_ref() else {
            return false;
        };
        let here: Vec<WinId> = cards_of(l, key).into_iter().map(card_win).collect();
        let last = self.shells.used.iter().rev().find(|id| here.contains(id));
        let card = last.or(here.first()).and_then(|id| self.terminals.get(id));
        let Some(card) = card else {
            return false;
        };
        window.focus(&card.focus_handle(cx), cx);
        true
    }
}
