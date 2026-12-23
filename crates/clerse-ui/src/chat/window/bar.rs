use super::*;
use crate::canvas::resize::{Reach, edge_reach};
use clerse_theme::components::{PillBar, ScrollAxis, ScrollPill, pill_bar};

#[derive(Default)]
pub(super) struct Bars {
    down: ScrollPill,
    across: ScrollPill,
}

impl ThreadWindow {
    pub(super) fn wheeled(&mut self, e: &gpui::ScrollWheelEvent, window: &Window) {
        self.bars.down.stop_glide();
        self.bars.across.stop_glide();
        let by = e.delta.pixel_delta(window.line_height()).y;
        if by != px(0.) {
            self.user_scrolled(by > px(0.));
        }
    }

    pub(crate) fn holds_thumb(&self) -> bool {
        self.bars.down.held() || self.bars.across.held()
    }

    pub(super) fn scroll_bars(&self, zoom: f32, cx: &mut Context<Self>) -> [Option<PillBar>; 2] {
        let (id, me) = (self.win.id as usize, cx.entity().downgrade());
        let Reach { right, bottom } = edge_reach(&self.win, zoom);
        let bar = |name, axis, pill| pill_bar((name, id), axis, &self.scroll, pill);
        let down = bar("cwsb-v", ScrollAxis::Vertical, &self.bars.down)
            .clear_of(right, bottom)
            .on_scrolled(move |up, cx| {
                me.update(cx, |t, _| t.user_scrolled(up)).ok();
            });
        let across = matches!(self.win.body, Body::Code { .. }).then(|| {
            let beside = (SCROLL_TRACK_W * zoom * self.win.scale).max(SCROLL_GRAB_MIN);
            bar("cwsb-h", ScrollAxis::Horizontal, &self.bars.across)
                .clear_of(right + beside, bottom)
                .shown_over()
        });
        [Some(down), across]
    }
}
