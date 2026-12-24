use super::*;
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
        let room = self.room_beside(zoom);
        let bar = |name, axis, pill| pill_bar((name, id), axis, &self.scroll, pill).beside(room);
        let down =
            bar("cwsb-v", ScrollAxis::Vertical, &self.bars.down).on_scrolled(move |up, cx| {
                me.update(cx, |t, _| t.user_scrolled(up)).ok();
            });
        let across = matches!(self.win.body, Body::Code { .. })
            .then(|| bar("cwsb-h", ScrollAxis::Horizontal, &self.bars.across).shown_over());
        [Some(down), across]
    }

    fn room_beside(&self, zoom: f32) -> f32 {
        let is_view = crate::viewer::view_of_win(self.win.id).is_some();
        match self.win.section {
            _ if self.expanded.is_some() => crate::canvas::expand::SIDE / zoom,
            None => f32::INFINITY,
            Some(_) if is_view => crate::viewer::panel::GAP,
            Some(_) => crate::canvas::section::GAP as f32,
        }
    }

    pub(crate) fn shown_thumbs(&self) -> impl Iterator<Item = gpui::Hitbox> {
        [&self.bars.down, &self.bars.across]
            .into_iter()
            .filter_map(ScrollPill::shown_thumb)
    }
}
