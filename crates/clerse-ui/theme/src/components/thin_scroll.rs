use super::*;
use crate::motion;
use gpui::{
    App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, ScrollHandle,
    Styled, Window, div,
};
use std::time::Duration;

#[derive(Debug, Default, Clone, Copy)]
pub struct ScrollShown {
    offset: Option<f32>,
    moved_at: Option<f64>,
}

impl ScrollShown {
    pub fn observe(&mut self, offset: f32, now_ms: f64) -> bool {
        let was = *self.offset.get_or_insert(offset);
        if (offset - was).abs() > 0.5 {
            (self.offset, self.moved_at) = (Some(offset), Some(now_ms));
        }
        self.moved_at
            .is_some_and(|t| now_ms - t < motion::LIST_THUMB_MS as f64)
    }

    fn left(&self, now_ms: f64) -> Duration {
        let end = (self.moved_at).map_or(0., |t| t + motion::LIST_THUMB_MS as f64);
        Duration::from_secs_f64((end - now_ms).max(0.) / 1000.)
    }
}

pub fn thumb_span(view: f32, over: f32, scrolled: f32) -> Option<(f32, f32)> {
    if over < 1. || view <= 0. {
        return None;
    }
    let h = (view * view / (view + over))
        .max(SCROLL_THUMB_MIN)
        .min(view);
    Some(((view - h) * (scrolled / over).clamp(0., 1.), h))
}

#[derive(IntoElement)]
pub struct ThinScroll {
    id: ElementId,
    handle: ScrollHandle,
    wrap: Div,
    inset: f32,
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
        inset: 0.,
    }
}

impl ThinScroll {
    pub fn inset(mut self, design_px: f32) -> Self {
        self.inset = design_px;
        self
    }
}

impl RenderOnce for ThinScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let seen = window.use_keyed_state(self.id, cx, |_, _| {
            <(ScrollShown, motion::Redraw)>::default()
        });
        let k = f32::from(window.rem_size()) / 16.;
        let scrolled = -f32::from(self.handle.offset().y) / k;
        let now = motion::now_ms();
        let (shown, left, redraw) = seen.update(cx, |(s, redraw), _| {
            (s.observe(scrolled, now), s.left(now), redraw.clone())
        });
        if !shown {
            return self.wrap;
        }
        redraw.after(left, window, cx);
        let view = f32::from(self.handle.bounds().size.height) / k;
        let over = f32::from(self.handle.max_offset().y) / k;
        let track = view - 2. * self.inset;
        let part = track / view;
        let span = thumb_span(track, over * part, scrolled * part);
        let inset = self.inset;
        self.wrap.children(span.map(|(top, h)| {
            div()
                .debug_selector(|| "list-thumb".into())
                .absolute()
                .right(u(3.))
                .top(u(inset + top))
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
