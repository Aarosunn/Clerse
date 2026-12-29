use super::*;
use crate::chat::live::unix_ms;
use crate::chat::side::{Chip, Facts, Head, ShellTime, state_word, words};
use clerse_theme::components::{RowTab, RunTime, SideChip, SideFacts, TabRowHit, TabTone};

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
                tip: Some(t.tip.clone().into()),
            })
            .collect();
        let (on, hold) = (self.on_event.clone(), self.on_event.clone());
        let row = ui::tab_row(w.tab, tone, tabs, "Close this tab", move |hit, w, cx| {
            on(WinEvent::Side(id, SideHit::Tab(hit)), w, cx);
        })
        .place(self.tab_row.clone())
        .on_hold_tab(move |_, at, _, w, cx| {
            hold(WinEvent::Side(id, SideHit::Tab(TabRowHit::Hold(at))), w, cx);
        });
        let hit = |h| self.emit_click(WinEvent::Side(id, h));
        frame
            .tab_row(row)
            .head_tips(w.dash, w.close)
            .on_owner(w.owner, hit(SideHit::Owner))
            .on_minimize(hit(SideHit::Dash))
            .on_maximize(hit(SideHit::Fit))
            .on_close(Icon::X, hit(SideHit::Close))
    }

    pub(super) fn side_facts(&self) -> Option<gpui::Div> {
        let head = self.win.side.head.as_ref()?;
        let stop = |id: &'static str| {
            let hit = WinEvent::Side(self.win.id, SideHit::Stop(head.shown));
            ui::quiet_button(id, "Stop", SIDE_NOTE, self.shown_agent())
                .on_click(self.emit_click(hit))
                .into_any_element()
        };
        let f = match &head.facts {
            Facts::Agent(f) => f,
            Facts::Shell(f) => {
                let running = matches!(f.time, ShellTime::Since(_));
                let time = match &f.time {
                    ShellTime::Ran(t) => RunTime::Over(t.clone().into()),
                    &ShellTime::Since(at) => RunTime::Going(
                        Rc::new(move || (unix_ms() - at) / 1000),
                        crate::derive::run_time,
                    ),
                };
                return Some(ui::shell_facts(
                    f.command.clone().into(),
                    f.mark,
                    f.state.clone().into(),
                    time,
                    running.then(|| stop("shell-stop")),
                    self.shown_agent(),
                ));
            }
        };
        Some(ui::side_facts(
            SideFacts {
                task: f.task.clone().into(),
                mark: f.mark,
                state: state_word(f.mark).into(),
                steps: (f.steps.iter())
                    .map(|s| (s.text.clone().into(), s.state.into()))
                    .collect(),
                nums: f.nums.clone().into(),
                why: f.why.clone().map(Into::into),
            },
            f.stops.then(|| stop("agent-stop")),
            self.shown_agent(),
        ))
    }

    fn newest_line(&self) -> Option<u64> {
        let Body::Thread { items, .. } = &self.win.body else {
            return None;
        };
        match items.last() {
            Some(Item::Output { n, .. }) => Some(*n),
            _ => None,
        }
    }

    pub(super) fn read_output(&mut self) {
        if self.follow_tail {
            self.read_to = self.newest_line();
        }
    }

    pub(crate) fn to_end_label(&self) -> Option<String> {
        let newest = self.newest_line().filter(|_| !self.follow_tail)?;
        let fresh = newest.saturating_sub(self.read_to.unwrap_or(newest));
        Some(match fresh {
            0 => "\u{2193} Latest".to_string(),
            1 => "\u{2193} 1 new line".to_string(),
            n => format!("\u{2193} {n} new lines"),
        })
    }

    pub(super) fn to_end(&self) -> Option<AnyElement> {
        let label = self.to_end_label()?;
        let me = self.me.clone();
        let go = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            if let Some(m) = me.as_ref().and_then(gpui::WeakEntity::upgrade) {
                m.update(cx, |t, cx| {
                    t.follow_tail = true;
                    cx.notify();
                });
            }
        };
        Some(
            ui::to_end_button(label, self.shown_agent())
                .on_click(go)
                .into_any_element(),
        )
    }

    pub(super) fn follow_slack(&self) -> Pixels {
        px(match self.rows_are(Rows::Output) {
            true => SHELL_FOLLOW_SLACK,
            false => FOLLOW_SLACK,
        })
    }

    pub(crate) fn stand(&mut self) {
        self.entered = Some((false, clerse_theme::motion::Entry::Fade, f64::MIN));
    }
}
