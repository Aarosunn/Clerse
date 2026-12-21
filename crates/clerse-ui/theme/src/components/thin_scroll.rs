//! The scrollbar of a Hub list (the UX page's native thin bar, `#float-sb`): a thumb on the
//! list's right edge that shows while it scrolls and goes [`SHOWN_MS`] after the last move.
//! Only a sign of where you are; the wheel scrolls.

use super::*;
use crate::motion;
use gpui::{
    App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, ScrollHandle,
    Styled, Window, div,
};

/// How long the thumb stays after the list last moved (`data-sc`, `ux.html`).
pub const SHOWN_MS: u64 = 900;

/// Whether a list scrolled recently. The first offset seen is where it starts, not a scroll.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScrollShown {
    offset: Option<f32>,
    moved_at: Option<f64>,
}

impl ScrollShown {
    pub fn observe(&mut self, offset: f32, now_ms: f64) -> bool {
        if self.offset.replace(offset).is_some_and(|o| o != offset) {
            self.moved_at = Some(now_ms);
        }
        self.moved_at.is_some_and(|t| now_ms - t < SHOWN_MS as f64)
    }
}

/// `(top, height)` of the thumb in a box `view` high that scrolls `over` more, `scrolled` of it
/// gone by. None when nothing overflows.
pub fn thumb_span(view: f32, over: f32, scrolled: f32) -> Option<(f32, f32)> {
    if over < 1. || view <= 0. {
        return None;
    }
    let h = (view * view / (view + over))
        .max(SCROLL_THUMB_MIN)
        .min(view);
    Some(((view - h) * (scrolled / over).clamp(0., 1.), h))
}

/// `body` (a scrolling element already tracked by `handle`) inside `wrap`, with its thumb.
#[derive(IntoElement)]
pub struct ThinScroll {
    id: ElementId,
    handle: ScrollHandle,
    wrap: Div,
}

pub fn thin_scroll(
    id: impl Into<ElementId>,
    handle: ScrollHandle,
    wrap: Div,
    body: impl IntoElement,
) -> ThinScroll {
    ThinScroll {
        id: id.into(),
        handle,
        wrap: wrap.relative().child(body),
    }
}

impl RenderOnce for ThinScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let seen = window.use_keyed_state(self.id, cx, |_, _| ScrollShown::default());
        // The Hub is never zoomed: the handle's pixels are design px.
        let scrolled = -f32::from(self.handle.offset().y);
        let shown = seen.update(cx, |s, _| s.observe(scrolled, motion::now_ms()));
        if !shown {
            return self.wrap;
        }
        // Frames until it goes.
        window.request_animation_frame();
        let span = thumb_span(
            f32::from(self.handle.bounds().size.height),
            f32::from(self.handle.max_offset().height),
            scrolled,
        );
        self.wrap.children(span.map(|(top, h)| {
            div()
                .debug_selector(|| "list-thumb".into())
                .absolute()
                .right(u(3.))
                .top(u(top))
                .w(u(THIN_THUMB_W))
                .h(u(h))
                .rounded(u(THIN_THUMB_W / 2.))
                .bg(color_a(THIN_THUMB_A))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_shows_for_900_ms_after_a_move_and_not_for_a_list_just_drawn() {
        let mut s = ScrollShown::default();
        assert!(!s.observe(0., 0.));
        assert!(!s.observe(0., 16.));
        assert!(s.observe(40., 100.));
        assert!(s.observe(40., 999.));
        assert!(!s.observe(40., 1000.));
    }

    #[test]
    fn the_thumb_is_the_share_in_view_and_moves_with_the_scroll() {
        assert_eq!(thumb_span(200., 0., 0.), None);
        assert_eq!(thumb_span(200., 200., 0.), Some((0., 100.)));
        assert_eq!(thumb_span(200., 200., 200.), Some((100., 100.)));
        assert_eq!(thumb_span(200., 100_000., 0.).unwrap().1, SCROLL_THUMB_MIN);
    }
}
