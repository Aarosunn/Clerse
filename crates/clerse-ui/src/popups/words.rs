use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, Pixels, Point, SharedString,
    Subscription,
};

use crate::app::workbench::Workbench;
use crate::canvas::drag::MOVE_SLOP;
use crate::canvas::scene::WinId;
use crate::chat::items::CommandPart;

#[derive(Default)]
pub(crate) struct WordsPopup {
    press: Option<Press>,
    open: Option<Open>,
}

pub(crate) enum Words {
    Link(SharedString),
    CommandPart(WinId, CommandPart),
}

struct Press {
    at: Point<Pixels>,
    on: Option<Words>,
}

struct Open {
    at: Point<Pixels>,
    words: Words,
    _keys: Subscription,
}

pub(crate) fn moved(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let d = to - from;
    f32::from(d.x).hypot(f32::from(d.y)) >= MOVE_SLOP
}

impl WordsPopup {
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    #[cfg(test)]
    pub(super) fn link(&self) -> Option<&SharedString> {
        match &self.open.as_ref()?.words {
            Words::Link(address) => Some(address),
            Words::CommandPart(..) => None,
        }
    }

    pub(crate) fn is_pressed(&self) -> bool {
        self.press.as_ref().is_some_and(|p| p.on.is_some())
    }

    pub(crate) fn press_begins(&mut self, e: &MouseDownEvent) {
        self.press = (e.button == MouseButton::Left).then_some(Press {
            at: e.position,
            on: None,
        });
    }

    pub(crate) fn press_is_on(&mut self, words: Words) {
        if let Some(press) = &mut self.press {
            press.on = Some(words);
        }
    }

    pub(crate) fn press_moves(&mut self, to: Point<Pixels>) {
        self.press.take_if(|p| moved(p.at, to));
    }
}

impl Workbench {
    pub(crate) fn words_released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.words.press_moves(at);
        let Some(words) = self.words.press.take().and_then(|p| p.on) else {
            return;
        };
        let this = cx.entity().downgrade();
        let keys = cx.intercept_keystrokes(move |e, _, cx| {
            cx.stop_propagation();
            if e.keystroke.key == "escape" {
                this.update(cx, Self::close_words).ok();
            }
        });
        self.words.open = Some(Open {
            at,
            words,
            _keys: keys,
        });
        cx.notify();
    }

    pub(crate) fn close_words(&mut self, cx: &mut Context<Self>) {
        if self.words.open.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn words_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Open { at, words, .. } = self.words.open.as_ref()?;
        Some(match words {
            Words::Link(address) => self.link_card(*at, address, cx).into_any_element(),
            Words::CommandPart(win, part) => self.part_menu(*at, *win, part, cx).into_any_element(),
        })
    }
}
