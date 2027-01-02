use std::cell::Cell;
use std::time::Duration;

use clerse_theme::components::Tone;
use clerse_theme::motion;
use gpui::{Context, Task};

use crate::app::workbench::{BoxAt, Workbench};
use crate::canvas::scene::WinId;

pub(crate) struct RefusedDrop {
    pub(crate) at: Cell<BoxAt>,
    words: String,
    key: Option<&'static str>,
    drawn: Option<Drawn>,
}

struct Drawn {
    typed: String,
    _ends: Task<()>,
}

impl RefusedDrop {
    pub(crate) fn new(at: BoxAt, words: String, key: Option<&'static str>) -> Self {
        RefusedDrop {
            at: Cell::new(at),
            words,
            key,
            drawn: None,
        }
    }
}

impl Workbench {
    pub(crate) fn draw_refused_drop(
        &mut self,
        win: Option<WinId>,
        cx: &mut Context<Self>,
    ) -> Option<(String, Tone)> {
        let at = self.refused_drop.as_ref()?.at.get();
        let shows = |w: &crate::canvas::scene::Win| Some(w.id) == win && !w.folded;
        let on_screen = self.on_canvas()
            && self.scene.windows.iter().any(shows)
            && self.away_from_box(at).is_none();
        let now = self.box_now();
        let hidden = !on_screen || self.slash.shows();
        let refused = self.refused_drop.as_mut()?;
        if hidden {
            refused.drawn = None;
            return None;
        }
        if refused.drawn.is_none() {
            refused.at.set(now);
            refused.drawn = Some(Drawn {
                typed: self.input.read(cx).text().to_string(),
                _ends: cx.spawn(async move |this, cx| {
                    let stays = Duration::from_millis(motion::REFUSED_STAYS_MS);
                    cx.background_executor().timer(stays).await;
                    this.update(cx, |t, cx| {
                        t.refused_drop = None;
                        t.sync(cx);
                    })
                    .ok();
                }),
            });
        }
        let tone = Tone::Refused { key: refused.key };
        Some((refused.words.clone(), tone))
    }

    pub(crate) fn end_drawn_refusal(&mut self) {
        self.refused_drop.take_if(|r| r.drawn.is_some());
    }

    pub(crate) fn typing_ends_refused_drop(&mut self, cx: &mut Context<Self>) {
        let drawn = (self.refused_drop.as_ref()).and_then(|r| r.drawn.as_ref());
        if drawn.is_some_and(|d| d.typed != self.input.read(cx).text()) {
            self.refused_drop = None;
            self.sync(cx);
        }
    }
}
