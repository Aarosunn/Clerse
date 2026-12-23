//! Floating pill scrollbars outside a window's right and bottom edges (C38, `docs/artifact/ux.html`
//! `.cwsb` / `floatBar`).
//!
//! Pure geometry ([`ScrollbarGeom`]) and visibility/fade/drag state ([`ScrollbarState`]) stay
//! separate from the gpui element ([`FloatingScrollbar`]), so both can be tested at the lowest
//! layer.

use super::*;
use crate::motion::{self, SCROLL_FADE_MS};
use gpui::{
    App, Bounds, CursorStyle, Div, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, RenderOnce, ScrollHandle, Stateful, StatefulInteractiveElement,
    Styled, Window, canvas, div, fill, point, px, size,
};
use std::rc::Rc;
use std::time::Duration;

/// Axis of a floating scrollbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxis {
    /// Outside the window's right edge.
    Vertical,
    /// Outside the window's bottom edge.
    Horizontal,
}

/// Pure track and thumb geometry for a scrollable axis (`docs/artifact/ux.html` `floatBar` `upd`).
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
    /// Pages by 90 % of the visible viewport (`docs/artifact/ux.html`: `m.clientHeight * .9`).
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
        if motion::disabled() {
            return 0.;
        }
        1. - motion::SCROLLBAR_OUT.at((now_ms - t) as f32 - SCROLL_FADE_MS as f32)
    }

    /// How long until the pill looks different by itself: the rest of its hold after a scroll,
    /// zero while it fades. `None` while the pointer holds it or it is gone.
    pub fn next_draw(&self, now_ms: f64) -> Option<Duration> {
        if self.dragging || self.hovered {
            return None;
        }
        let hold = self.shown_at_ms? + SCROLL_FADE_MS as f64 - now_ms;
        if hold > 0. {
            return Some(Duration::from_secs_f64(hold / 1000.));
        }
        (self.opacity(now_ms) > 0.).then_some(Duration::ZERO)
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

/// Milliseconds on a clock that only moves forward (one clock for scrollbars and motion).
pub use crate::motion::now_ms;

/// What a caller that only knows the thumb's `(top, height)` each frame keeps per window.
#[derive(Default)]
struct SeenThumb {
    at: Option<(f32, f32)>,
    state: ScrollbarState,
    redraw: motion::Redraw,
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
/// (`docs/artifact/ux.html` `floatBar`). The first frame only records where the thumb is, so a window
/// that is merely drawn shows no pill. Asks for frames while the pill fades.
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
    let (opacity, next, redraw) = seen.update(cx, |s, _| {
        let opacity = s.observe(thumb, now);
        (opacity, s.state.next_draw(now), s.redraw.clone())
    });
    if let Some(left) = next {
        redraw.after(left, window, cx);
    }
    opacity
}

/// How long a list's thumb stays after the last scroll (UX page `data-sc`).
const LIST_HOLD_MS: f64 = 900.;

/// A popup's or panel's scrolling list (UX page `overflow-y: auto` under the chat canvas): a thin
/// thumb shows while it scrolls, and a wheel over a list that overflows goes no further
/// (`overscroll-behavior: contain`), so it never pans the canvas behind.
#[derive(IntoElement)]
pub struct ScrollList {
    key: ElementId,
    frame: Div,
    list: Stateful<Div>,
    in_view: Option<usize>,
}

impl ScrollList {
    /// Scrolls to child `i` of the list when it is another one than in the last frame.
    pub fn in_view(mut self, i: Option<usize>) -> Self {
        self.in_view = i;
        self
    }
}

/// `frame` holds the list in its place (give it the list's flex sizing); `list` is the div with
/// `overflow_y_scroll`.
pub fn scroll_list(key: impl Into<ElementId>, frame: Div, list: Stateful<Div>) -> ScrollList {
    ScrollList {
        key: key.into(),
        frame,
        list,
        in_view: None,
    }
}

#[derive(Default)]
struct ListState {
    scroll: ScrollHandle,
    in_view: Option<usize>,
    offset: f32,
    scrolled_at: Option<f64>,
    redraw: motion::Redraw,
}

impl ListState {
    /// Note where the list stands; true while its thumb shows.
    fn observe(&mut self, offset: f32, now_ms: f64) -> bool {
        if (offset - self.offset).abs() > 0.5 {
            self.offset = offset;
            self.scrolled_at = Some(now_ms);
        }
        self.scrolled_at.is_some_and(|t| now_ms - t < LIST_HOLD_MS)
    }

    /// How much longer the thumb shows.
    fn left(&self, now_ms: f64) -> Duration {
        let end = self.scrolled_at.map_or(0., |t| t + LIST_HOLD_MS);
        Duration::from_secs_f64((end - now_ms).max(0.) / 1000.)
    }
}

/// The thumb inside a list `visible` tall showing `over` more, scrolled by `offset`:
/// (top, height), or `None` when it all fits.
fn list_thumb(visible: f32, over: f32, offset: f32) -> Option<(f32, f32)> {
    if over < 1. || visible <= 0. {
        return None;
    }
    let track = visible - 2. * LIST_THUMB_INSET;
    let len = (track * visible / (visible + over)).clamp(SCROLL_THUMB_MIN.min(track), track);
    let at = (offset / over).clamp(0., 1.);
    Some((LIST_THUMB_INSET + (track - len) * at, len))
}

impl RenderOnce for ScrollList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.key, cx, |_, _| ListState::default());
        let scroll = state.read(cx).scroll.clone();
        let before = state.update(cx, |s, _| std::mem::replace(&mut s.in_view, self.in_view));
        if let Some(i) = self.in_view.filter(|_| before != self.in_view) {
            scroll.scroll_to_item(i);
        }
        let (seen, handle) = (state.clone(), scroll.clone());
        let view = window.current_view();
        // Painted after the list, so it reads this frame's offset.
        let thumb = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let offset = -f32::from(handle.offset().y);
                let over = f32::from(handle.max_offset().height);
                let now = now_ms();
                if !seen.update(cx, |s, _| s.observe(offset, now)) {
                    return;
                }
                let (left, redraw) = seen.read_with(cx, |s, _| (s.left(now), s.redraw.clone()));
                redraw.after(left, window, cx);
                let k = f32::from(window.rem_size()) / 16.;
                let visible = f32::from(bounds.size.height) / k;
                let Some((top, len)) = list_thumb(visible, over / k, offset / k) else {
                    return;
                };
                let w = LIST_THUMB_W * k;
                let at = point(
                    bounds.right() - px((LIST_THUMB_W + LIST_THUMB_INSET) * k),
                    bounds.top() + px(top * k),
                );
                window.paint_quad(
                    fill(
                        Bounds::new(at, size(px(w), px(len * k))),
                        color_a(LIST_THUMB_A),
                    )
                    .corner_radii(px(w / 2.)),
                );
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let contain = scroll.clone();
        self.frame
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .on_scroll_wheel(move |_, _, cx| {
                // The list has its new offset already (bubble phase): draw the thumb.
                cx.notify(view);
                if contain.max_offset().height > px(0.) {
                    cx.stop_propagation();
                }
            })
            .child(self.list.track_scroll(&scroll))
            .child(thumb)
    }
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
    dragging: bool,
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
        dragging: false,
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
        dragging: false,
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

    /// The thumb is held: the closed hand.
    pub fn dragging(mut self, on: bool) -> Self {
        self.dragging = on;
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lit = motion::glide(
            (self.id.clone(), "lit"),
            if self.active { 1. } else { 0. },
            motion::SCROLLBAR_WIDEN,
            window,
            cx,
        );
        let mix = |a: f32, b: f32| a + (b - a) * lit;
        let thickness = mix(SCROLL_THUMB_W, SCROLL_THUMB_HOVER_W);
        let cross_off = mix(2., 1.);
        let (rest, over) = (color_a(SCROLL_THUMB_A), color_a(SCROLL_THUMB_HOVER_A));
        let fill = gpui::Hsla {
            a: mix(rest.a, over.a),
            ..rest
        };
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
            .cursor(if self.dragging {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            });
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
    fn a_pill_asks_for_frames_only_while_it_fades() {
        if motion::disabled() {
            return; // This is about motion; without it: `motion_off::a_pill_shows_for_its_hold_and_goes`.
        }
        let ms = |d: Option<Duration>| d.map(|d| d.as_millis());
        let mut s = ScrollbarState::default();
        assert_eq!(s.next_draw(0.), None, "never lit");
        s.wake(1000.);
        assert_eq!(ms(s.next_draw(1000.)), Some(SCROLL_FADE_MS as u128));
        assert_eq!(ms(s.next_draw(2000.)), Some(100));
        let fading = 1000. + SCROLL_FADE_MS as f64;
        assert_eq!(ms(s.next_draw(fading)), Some(0));
        assert_eq!(s.next_draw(fading + 1000.), None, "gone");
        s.set_hovered(true, 1500.);
        assert_eq!(s.next_draw(1500.), None, "lit for as long as it takes");
        s.set_hovered(false, 1500.);
        assert_eq!(ms(s.next_draw(1500.)), Some(SCROLL_FADE_MS as u128));
        s.begin_drag(0., 0.);
        assert_eq!(s.next_draw(1500.), None);
    }

    #[test]
    fn a_list_thumb_shows_while_scrolling_and_sits_by_the_offset() {
        assert_eq!(list_thumb(200., 0., 0.), None);
        let (top, len) = list_thumb(200., 200., 200.).unwrap();
        assert!((len - 98.).abs() < 1e-3 && (top + len - 198.).abs() < 1e-3);
        let mut s = ListState::default();
        assert!(!s.observe(0., 0.), "merely drawn");
        assert!(s.observe(10., 100.) && s.observe(10., 999.));
        assert!(!s.observe(10., 1001.));
    }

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
        if motion::disabled() {
            return; // This is about motion; without it: `motion_off::a_pill_shows_for_its_hold_and_goes`.
        }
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
