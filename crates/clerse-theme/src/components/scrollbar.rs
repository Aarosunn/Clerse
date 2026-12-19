//! Floating pill scrollbars outside a window's right and bottom edges (C38, `artifact/ux.html`
//! `.cwsb` / `floatBar`).
//!
//! Pure geometry ([`ScrollbarGeom`]) and visibility/fade/drag state ([`ScrollbarState`]) stay
//! separate from the gpui element ([`FloatingScrollbar`]), so both can be tested at the lowest
//! layer.

use super::*;
use crate::motion::SCROLL_FADE_MS;
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    RenderOnce, StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

/// Fade-out duration once the 1.1 s hold expires (`.cwsb i { transition: opacity .35s }`).
pub const SCROLL_FADE_OUT_MS: f64 = 350.;

/// Axis of a floating scrollbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxis {
    /// Outside the window's right edge.
    Vertical,
    /// Outside the window's bottom edge.
    Horizontal,
}

/// Pure track and thumb geometry for a scrollable axis (`artifact/ux.html` `floatBar` `upd`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarGeom {
    /// Track length in design px (`max(20, axis_len - 16)`).
    pub track: f32,
    /// Thumb length in design px (`min(track, max(24, track * visible / total))`).
    pub thumb_len: f32,
    /// Thumb offset from the start of the track in design px.
    pub thumb_pos: f32,
    /// Maximum scroll offset (`total - visible`).
    pub over: f32,
    /// Visible viewport extent along this axis.
    pub visible: f32,
}

impl ScrollbarGeom {
    /// Compute track and thumb geometry, or `None` when content does not overflow by at least 2 px.
    pub fn compute(axis_len: f32, visible: f32, total: f32, offset: f32) -> Option<Self> {
        let over = total - visible;
        if over < 2. || visible <= 0. || total <= 0. {
            return None;
        }
        let track = (axis_len - 2. * SCROLL_INSET).max(SCROLL_TRACK_MIN);
        let thumb_len = (track * visible / total).clamp(SCROLL_THUMB_MIN, track);
        let frac = (offset / over).clamp(0., 1.);
        let thumb_pos = (track - thumb_len) * frac;
        Some(ScrollbarGeom {
            track,
            thumb_len,
            thumb_pos,
            over,
            visible,
        })
    }

    /// New scroll offset after dragging the thumb by `delta_px` (in design px along the track)
    /// from `start_offset`.
    pub fn drag_offset(&self, start_offset: f32, delta_px: f32) -> f32 {
        let travel = (self.track - self.thumb_len).max(1.);
        (start_offset + delta_px * self.over / travel).clamp(0., self.over)
    }

    /// New scroll offset after clicking the track at `click_track_px` (relative to track start),
    /// or `None` if the click landed on the thumb itself.
    /// Pages by 90 % of the visible viewport (`artifact/ux.html`: `m.clientHeight * .9`).
    pub fn page_offset(&self, current_offset: f32, click_track_px: f32) -> Option<f32> {
        if click_track_px >= self.thumb_pos && click_track_px <= self.thumb_pos + self.thumb_len {
            return None;
        }
        let dir = if click_track_px < self.thumb_pos {
            -1.
        } else {
            1.
        };
        Some((current_offset + dir * self.visible * SCROLL_PAGE_FRAC).clamp(0., self.over))
    }
}

/// Interactive state for one floating scrollbar: shown on scroll, fades after 1.1 s unless
/// hovered or dragged, supports thumb drag and track paging.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollbarState {
    shown_at_ms: Option<f64>,
    pub dragging: bool,
    pub hovered: bool,
    drag_start_px: f32,
    drag_start_offset: f32,
}

impl ScrollbarState {
    /// Show the pill on a scroll event and reset the 1.1 s fade timer.
    pub fn wake(&mut self, now_ms: f64) {
        self.shown_at_ms = Some(now_ms);
    }

    /// True while the pill is actively held visible (dragging, hovered, or within 1.1 s of scroll).
    pub fn visible(&self, now_ms: f64) -> bool {
        self.dragging
            || self.hovered
            || self
                .shown_at_ms
                .is_some_and(|t| now_ms - t < SCROLL_FADE_MS as f64)
    }

    /// Opacity of the pill at `now_ms` (`1.0` while visible, fading smoothly to `0.0` over 350 ms).
    pub fn opacity(&self, now_ms: f64) -> f32 {
        if self.visible(now_ms) {
            return 1.;
        }
        let Some(t) = self.shown_at_ms else {
            return 0.;
        };
        let past = (now_ms - t) - SCROLL_FADE_MS as f64;
        if past >= SCROLL_FADE_OUT_MS {
            0.
        } else {
            (1. - (past / SCROLL_FADE_OUT_MS) as f32).clamp(0., 1.)
        }
    }

    pub fn set_hovered(&mut self, hovered: bool, now_ms: f64) {
        if self.hovered && !hovered {
            self.wake(now_ms);
        }
        self.hovered = hovered;
    }

    pub fn begin_drag(&mut self, pointer_px: f32, scroll_offset: f32) {
        self.dragging = true;
        self.drag_start_px = pointer_px;
        self.drag_start_offset = scroll_offset;
    }

    pub fn drag_to(&self, geom: ScrollbarGeom, pointer_px: f32) -> Option<f32> {
        if !self.dragging {
            return None;
        }
        Some(geom.drag_offset(self.drag_start_offset, pointer_px - self.drag_start_px))
    }

    pub fn end_drag(&mut self, now_ms: f64) {
        if self.dragging {
            self.dragging = false;
            self.wake(now_ms);
        }
    }
}

/// Milliseconds on a clock that only moves forward, for [`ScrollbarState`] timestamps.
pub fn now_ms() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}

/// What a caller that only knows the thumb's `(top, height)` each frame keeps per window.
#[derive(Default)]
struct SeenThumb {
    at: Option<(f32, f32)>,
    state: ScrollbarState,
}

impl SeenThumb {
    /// Record this frame's thumb and return the pill's opacity: a moved thumb wakes it, the very
    /// first sighting does not.
    fn observe(&mut self, thumb: (f32, f32), now_ms: f64) -> f32 {
        let moved = self
            .at
            .is_some_and(|(t, h)| (t - thumb.0).abs() > 1e-3 || (h - thumb.1).abs() > 1e-3);
        if moved {
            self.state.wake(now_ms);
        }
        self.at = Some(thumb);
        self.state.opacity(now_ms)
    }
}

/// Opacity of a window's pill: the thumb moving wakes it, and it fades 1.1 s after the last move
/// (`artifact/ux.html` `floatBar`). The first frame only records where the thumb is, so a window
/// that is merely drawn shows no pill. Asks for frames while the pill is lit or fading.
pub fn scroll_pill_opacity(
    id: &ElementId,
    thumb: (f32, f32),
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let seen = window.use_keyed_state(ElementId::from((id.clone(), "seen")), cx, |_, _| {
        SeenThumb::default()
    });
    let now = now_ms();
    let opacity = seen.update(cx, |s, _| s.observe(thumb, now));
    if opacity > 0. {
        window.request_animation_frame();
    }
    opacity
}

/// Callback invoked when the user presses the scrollbar thumb or track.
pub type ScrollDownHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
/// Callback invoked when hover enters or leaves the scrollbar thumb.
pub type ScrollHoverHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(Clone, Copy)]
enum ThumbPos {
    /// Exact design-px track offset and length from [`ScrollbarGeom`].
    Px { pos: f32, len: f32 },
    /// Relative fractions (0..1) of the track, for static callers that only know `(top, height)`.
    Frac { pos: f32, len: f32 },
}

/// Floating pill scrollbar rendered outside a window's right (vertical) or bottom (horizontal) edge.
#[derive(IntoElement)]
pub struct FloatingScrollbar {
    id: ElementId,
    axis: ScrollAxis,
    thumb: ThumbPos,
    opacity: f32,
    active: bool,
    on_thumb_down: Option<ScrollDownHandler>,
    on_track_down: Option<ScrollDownHandler>,
    on_hover: Option<ScrollHoverHandler>,
}

/// Floating scrollbar from computed [`ScrollbarGeom`].
pub fn floating_scrollbar(
    id: impl Into<ElementId>,
    axis: ScrollAxis,
    geom: ScrollbarGeom,
) -> FloatingScrollbar {
    FloatingScrollbar {
        id: id.into(),
        axis,
        thumb: ThumbPos::Px {
            pos: geom.thumb_pos,
            len: geom.thumb_len,
        },
        opacity: 1.,
        active: false,
        on_thumb_down: None,
        on_track_down: None,
        on_hover: None,
    }
}

/// Floating scrollbar from relative fractions (`pos`, `len` in 0..1) along the track.
pub fn floating_scrollbar_frac(
    id: impl Into<ElementId>,
    axis: ScrollAxis,
    pos: f32,
    len: f32,
) -> FloatingScrollbar {
    FloatingScrollbar {
        id: id.into(),
        axis,
        thumb: ThumbPos::Frac { pos, len },
        opacity: 1.,
        active: false,
        on_thumb_down: None,
        on_track_down: None,
        on_hover: None,
    }
}

impl FloatingScrollbar {
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0., 1.);
        self
    }

    /// True while dragging or hovered: widens the pill from 3 px to 5 px and brightens it.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn on_thumb_down(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_thumb_down = Some(Rc::new(f));
        self
    }

    pub fn on_track_down(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_track_down = Some(Rc::new(f));
        self
    }

    pub fn on_hover(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for FloatingScrollbar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let thickness = if self.active {
            SCROLL_THUMB_HOVER_W
        } else {
            SCROLL_THUMB_W
        };
        let cross_off = if self.active { 1. } else { 2. };
        let fill = color_a(if self.active {
            SCROLL_THUMB_HOVER_A
        } else {
            SCROLL_THUMB_A
        });
        let thumb_id = ElementId::Name(format!("{}-thumb", self.id).into());
        let sel_track = format!("{}", self.id);
        let sel_thumb = format!("{}-thumb", self.id);

        let mut thumb = div()
            .id(thumb_id)
            .debug_selector(move || sel_thumb.clone())
            .absolute()
            .rounded(u(2.))
            .bg(fill)
            .opacity(self.opacity)
            .cursor_grab();
        thumb = match (self.axis, self.thumb) {
            (ScrollAxis::Vertical, ThumbPos::Px { pos, len }) => thumb
                .left(u(cross_off))
                .top(u(pos))
                .w(u(thickness))
                .h(u(len)),
            (ScrollAxis::Vertical, ThumbPos::Frac { pos, len }) => thumb
                .left(u(cross_off))
                .top(gpui::relative(pos))
                .w(u(thickness))
                .h(gpui::relative(len)),
            (ScrollAxis::Horizontal, ThumbPos::Px { pos, len }) => thumb
                .top(u(cross_off))
                .left(u(pos))
                .h(u(thickness))
                .w(u(len)),
            (ScrollAxis::Horizontal, ThumbPos::Frac { pos, len }) => thumb
                .top(u(cross_off))
                .left(gpui::relative(pos))
                .h(u(thickness))
                .w(gpui::relative(len)),
        };
        if let Some(down) = self.on_thumb_down {
            thumb = thumb.on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                down(e, w, cx);
            });
        }
        if let Some(hover) = self.on_hover {
            thumb = thumb.on_hover(move |h, w, cx| hover(*h, w, cx));
        }

        let mut track = div()
            .id(self.id)
            .debug_selector(move || sel_track.clone())
            .absolute();
        track = match self.axis {
            ScrollAxis::Vertical => track
                .right(u(-(SCROLL_GAP + SCROLL_TRACK_W)))
                .top(u(SCROLL_INSET))
                .bottom(u(SCROLL_INSET))
                .w(u(SCROLL_TRACK_W)),
            ScrollAxis::Horizontal => track
                .bottom(u(-(SCROLL_GAP + SCROLL_TRACK_W)))
                .left(u(SCROLL_INSET))
                .right(u(SCROLL_INSET))
                .h(u(SCROLL_TRACK_W)),
        };
        if let Some(down) = self.on_track_down {
            track = track.on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                down(e, w, cx);
            });
        }
        track.child(thumb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_geom_computes_track_thumb_drag_and_page() {
        // No overflow -> None.
        assert_eq!(ScrollbarGeom::compute(400., 400., 401., 0.), None);
        // 400 px window -> track 384 px; visible 400 of 1600 -> thumb 96 px.
        let g = ScrollbarGeom::compute(400., 400., 1600., 600.).unwrap();
        assert_eq!(g.track, 384.);
        assert_eq!(g.thumb_len, 96.);
        assert_eq!(g.over, 1200.);
        assert!((g.thumb_pos - 144.).abs() < 1e-4, "{}", g.thumb_pos);
        // Dragging thumb halfway down the remaining 288 px moves offset by 600 px.
        assert!((g.drag_offset(600., 144.) - 1200.).abs() < 1e-3);
        assert_eq!(g.drag_offset(600., -999.), 0.);
        // Clicking inside thumb does not page.
        assert_eq!(g.page_offset(600., 160.), None);
        // Clicking above thumb pages up by 90 % of visible (360 px).
        assert_eq!(g.page_offset(600., 20.), Some(240.));
        // Clicking below thumb pages down by 90 % of visible (360 px).
        assert_eq!(g.page_offset(600., 350.), Some(960.));
        // Minimum thumb length is 24 px even for huge documents.
        let tiny = ScrollbarGeom::compute(400., 100., 50_000., 0.).unwrap();
        assert_eq!(tiny.thumb_len, SCROLL_THUMB_MIN);
    }

    #[test]
    fn a_pill_shows_when_the_thumb_moves_and_not_for_a_window_merely_drawn() {
        let mut s = SeenThumb::default();
        // First sighting and an unmoved thumb: hidden.
        assert_eq!(s.observe((0.1, 0.4), 0.), 0.);
        assert_eq!(s.observe((0.1, 0.4), 16.), 0.);
        // The thumb moves: lit for 1.1 s, then fades out over 350 ms.
        assert_eq!(s.observe((0.2, 0.4), 32.), 1.);
        assert_eq!(s.observe((0.2, 0.4), 1100.), 1.);
        assert!(s.observe((0.2, 0.4), 1282.) < 1.);
        assert_eq!(s.observe((0.2, 0.4), 1500.), 0.);
    }

    #[test]
    fn scrollbar_state_shows_on_scroll_and_fades_after_1_1_seconds() {
        let mut s = ScrollbarState::default();
        assert!(!s.visible(0.));
        assert_eq!(s.opacity(0.), 0.);
        // Scroll wakes the pill.
        s.wake(1000.);
        assert!(s.visible(1000.));
        assert_eq!(s.opacity(1000.), 1.);
        assert!(s.visible(2099.));
        // After 1.1 s (1100 ms) it starts fading and reaches 0 after 350 ms.
        assert!(!s.visible(2100.));
        assert!(s.opacity(2275.) > 0. && s.opacity(2275.) < 1.);
        assert_eq!(s.opacity(2450.), 0.);
        // Dragging keeps it visible past 1.1 s; releasing restarts the 1.1 s timer.
        let g = ScrollbarGeom::compute(400., 400., 1600., 0.).unwrap();
        s.begin_drag(10., 0.);
        assert!(s.visible(5000.));
        assert_eq!(s.opacity(5000.), 1.);
        assert!(s.drag_to(g, 154.).unwrap() > 500.);
        s.end_drag(5000.);
        assert!(s.visible(5500.));
        assert!(!s.visible(6100.));
    }
}
