//! Views window fixtures: a chat drawn by `derive` as the app draws it, with its
//! Views window holding three cards, two windows, or with one card loose on the canvas.

use super::derived::*;
use crate::canvas::scene::Scene;
use crate::derive::UiState;
use clerse_protocol::{CanvasLayout, Event, View, ViewPlace, ViewsStack, ViewsWindow};

/// How the Views window is shown.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// Three cards tiled inside it.
    Three,
    /// Two cards in one window, the third in a second one.
    Two,
    /// Two cards inside, the third loose beside the section.
    Loose,
    /// Two windows in one place, a tab each, and a third minimised to its symbol; the branch is
    /// open and two cards were opened from it. The chat is selected.
    Stack,
    /// [`Look::Stack`] with the shown Views window selected.
    Lit,
}

impl Look {
    fn stacked(self) -> bool {
        matches!(self, Look::Stack | Look::Lit)
    }
}

pub fn views_window(look: Look) -> Scene {
    let mut nodes = vec![
        you(1, None, "Make the permission timeout a setting."),
        agent(
            2,
            Some(1),
            "A timeout field in PermissionSettings, clamped to a sane range.",
        ),
    ];
    if look.stacked() {
        nodes.extend([
            you(3, Some(2), "Go on, and cover it with a test."),
            agent(4, Some(3), "Two tests, both green."),
            you(5, Some(2), "Read it from the environment"),
            agent(6, Some(5), "CLERSE_TIMEOUT wins over the file."),
        ]);
    }
    let mut m = model_of(&nodes);
    let size = (440., 520.);
    let mut section = crate::canvas::section::Home::new(size, true).layout(1, (60., 100.));
    if look == Look::Two {
        section.windows = [(1, vec![1, 2]), (2, vec![3])]
            .map(|(id, cards)| ViewsWindow {
                id,
                cards,
                ..Default::default()
            })
            .to_vec();
    }
    if look.stacked() {
        section.windows = [
            (1, vec![1, 2], false),
            (2, vec![3], false),
            (3, vec![4], true),
        ]
        .map(|(id, cards, minimised)| ViewsWindow {
            id,
            cards,
            minimised,
            ..Default::default()
        })
        .to_vec();
        section.stacks = vec![ViewsStack {
            tabs: vec![1, 2],
            shown: 1,
        }];
    }
    let saved = CanvasLayout {
        sections: vec![section],
        ..Default::default()
    };
    laid_out(&mut m, saved);
    m.select(Some(2));
    let cards = [
        (1, "Retry idea", "Deny on restart rather than replay."),
        (2, "cargo test", "test result: ok. 12 passed; 0 failed"),
        (
            3,
            "Open questions",
            "Who owns the timer?\nWhat if the socket drops?",
        ),
        (4, "Names", "CLERSE_TIMEOUT"),
    ];
    let shown = if look.stacked() { 4 } else { 3 };
    for (id, title, text) in cards.into_iter().take(shown) {
        let place = (look == Look::Loose && id == 3).then_some(ViewPlace {
            x: 1120.,
            y: 140.,
            w: 380.,
            h: 300.,
        });
        let at = if look.stacked() && id % 2 == 0 { 6 } else { 2 };
        let view = View {
            linked_id: place.is_none().then_some(1),
            place,
            ..note(id, at, title, text)
        };
        m.apply(Event::ViewUpdated { view });
    }
    let ui = UiState {
        views_sel: (look == Look::Lit).then_some(crate::canvas::views_window::Selected {
            chat: 1,
            id: 1,
            over: Some(1),
        }),
        ..ui_of(size)
    };
    drawn(&m, &ui)
}
