//! What a window draws of agents and background shells (`chat::side`): the chips in a chat's or
//! branch's head, and the head and facts of the window that shows them.

use super::*;
use crate::chat::side::{Chip, Head, state_word, words};
use clerse_theme::components::{RowTab, SideChip, SideFacts, TabTone};

impl ThreadWindow {
    pub(super) fn side_chip(&self, c: &Chip) -> (SideChip, ui::RingHandler) {
        let (w, id) = (words(c.kind), self.win.id);
        let chip = SideChip {
            id: format!("{}-{id}", w.chip).into(),
            text: c.text.clone().into(),
            tip: w.title.into(),
            hot: c.hot,
            running: c.running,
            open: c.open,
        };
        let on = self.emit_ring(WinEvent::Side(id, SideHit::List(c.kind)));
        (chip, Rc::new(on))
    }

    /// A tab for each thing the window has instead of a title, and its own controls.
    pub(super) fn side_head(&self, frame: ui::WindowFrame, h: &Head) -> ui::WindowFrame {
        let (w, id) = (words(h.key.kind), self.win.id);
        let tone = match (h.lit, self.win.clay) {
            (true, _) => TabTone::Selected,
            (_, true) => TabTone::Dim,
            _ => TabTone::Rest,
        };
        let tabs = (h.tabs.iter())
            .map(|t| RowTab {
                id: t.id,
                label: t.name.clone().into(),
                shown: t.id == h.shown,
                own: false,
                mark: Some(t.mark),
                tip: Some(format!("{}: {}", t.name, state_word(t.mark).to_lowercase()).into()),
            })
            .collect();
        let on = self.on_event.clone();
        let row = ui::tab_row(w.tab, tone, tabs, "Close this tab", move |hit, w, cx| {
            on(WinEvent::Side(id, SideHit::Tab(hit)), w, cx)
        })
        .place(self.tab_row.clone());
        let hit = |h| self.emit_click(WinEvent::Side(id, h));
        frame
            .tab_row(row)
            .head_tips(w.dash, w.close)
            .on_owner(w.owner, hit(SideHit::Owner))
            .on_minimize(hit(SideHit::Dash))
            .on_maximize(hit(SideHit::Fit))
            .on_close(Icon::X, hit(SideHit::Close))
    }

    /// The facts under the head.
    pub(super) fn side_facts(&self) -> Option<gpui::Div> {
        let f = &self.win.side.head.as_ref()?.facts;
        Some(ui::side_facts(SideFacts {
            task: f.task.clone().into(),
            mark: f.mark,
            state: state_word(f.mark).into(),
            steps: (f.steps.iter())
                .map(|s| (s.text.clone().into(), s.state.into()))
                .collect(),
            nums: f.nums.clone().into(),
            why: f.why.clone().map(Into::into),
        }))
    }

    /// It stands at once instead of fading in: another tab of its window was there before it.
    pub(crate) fn stand(&mut self) {
        self.entered = Some((false, clerse_theme::motion::Entry::Fade, f64::MIN));
    }
}
