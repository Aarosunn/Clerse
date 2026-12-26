use super::*;
use crate::motion::{self, SCROLL_FADE_MS};
use gpui::{
    App, Bounds, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    ScrollHandle, Stateful, StatefulInteractiveElement, Styled, Window, canvas, fill, point, px,
    size,
};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarGeom {
    pub track: f32,
    pub thumb_len: f32,
    pub thumb_pos: f32,
    pub over: f32,
    pub visible: f32,
}

impl ScrollbarGeom {
    pub fn compute(axis_len: f32, visible: f32, total: f32, offset: f32) -> Option<Self> {
        let over = total - visible;
        if over < 2. || visible <= 0. || total <= 0. {
            return None;
        }
        let track = (axis_len - 2. * SCROLL_INSET).max(SCROLL_TRACK_MIN);
        let thumb_len = (track * visible / total).clamp(SCROLL_THUMB_MIN.min(track), track);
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

    pub fn drag_offset(&self, start_offset: f32, delta_px: f32) -> f32 {
        let travel = (self.track - self.thumb_len).max(1.);
        (start_offset + delta_px * self.over / travel).clamp(0., self.over)
    }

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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollbarState {
    shown_at_ms: Option<f64>,
    pub dragging: bool,
    pub hovered: bool,
    pub(super) near: bool,
    drag_start_px: f32,
    drag_start_offset: f32,
}

impl ScrollbarState {
    pub fn wake(&mut self, now_ms: f64) {
        self.shown_at_ms = Some(now_ms);
    }

    fn held_open(&self) -> bool {
        self.dragging || self.hovered || self.near
    }

    pub fn visible(&self, now_ms: f64) -> bool {
        self.held_open()
            || self
                .shown_at_ms
                .is_some_and(|t| now_ms - t < SCROLL_FADE_MS as f64)
    }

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

    pub fn next_draw(&self, now_ms: f64) -> Option<Duration> {
        if self.held_open() {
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

    pub(super) fn set_near(&mut self, near: bool, now_ms: f64) {
        if self.near && !near {
            self.wake(now_ms - SCROLL_FADE_MS as f64);
        }
        self.near = near;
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

pub use crate::motion::now_ms;

const LIST_HOLD_MS: f64 = 900.;

#[derive(IntoElement)]
pub struct ScrollList {
    key: ElementId,
    frame: Div,
    list: Stateful<Div>,
    in_view: Option<usize>,
}

impl ScrollList {
    pub fn in_view(mut self, i: Option<usize>) -> Self {
        self.in_view = i;
        self
    }
}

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
    goes_on: bool,
    shown_at: Option<f64>,
    redraw: motion::Redraw,
}

impl ListState {
    fn observe(&mut self, offset: f32, over: f32, now_ms: f64) -> bool {
        let before = std::mem::replace(&mut self.goes_on, over >= 1.);
        if (offset - self.offset).abs() > 0.5 || self.goes_on && !before {
            self.offset = offset;
            self.shown_at = Some(now_ms);
        }
        self.shown_at.is_some_and(|t| now_ms - t < LIST_HOLD_MS)
    }

    fn left(&self, now_ms: f64) -> Duration {
        let end = self.shown_at.map_or(0., |t| t + LIST_HOLD_MS);
        Duration::from_secs_f64((end - now_ms).max(0.) / 1000.)
    }
}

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
        let thumb = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let offset = -f32::from(handle.offset().y);
                let over = f32::from(handle.max_offset().height);
                let now = now_ms();
                if !seen.update(cx, |s, _| s.observe(offset, over, now)) {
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
                cx.notify(view);
                if contain.max_offset().height > px(0.) {
                    cx.stop_propagation();
                }
            })
            .child(self.list.track_scroll(&scroll))
            .child(thumb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pill_asks_for_frames_only_while_it_fades() {
        if motion::disabled() {
            return;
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
        assert!(!s.observe(0., 0., 0.), "merely drawn");
        assert!(s.observe(10., 0., 100.) && s.observe(10., 0., 999.));
        assert!(!s.observe(10., 0., 1001.));
    }

    #[test]
    fn a_list_shows_its_thumb_once_when_it_begins_to_go_on() {
        let mut s = ListState::default();
        assert!(!s.observe(0., 0., 100.), "all of it shows");
        assert!(s.observe(0., 40., 200.) && s.observe(0., 60., 1099.));
        assert!(!s.observe(0., 80., 1100.));
    }

    #[test]
    fn scrollbar_geom_computes_track_thumb_drag_and_page() {
        assert_eq!(ScrollbarGeom::compute(400., 400., 401., 0.), None);
        let g = ScrollbarGeom::compute(400., 400., 1600., 600.).unwrap();
        assert_eq!(g.track, 384.);
        assert_eq!(g.thumb_len, 96.);
        assert_eq!(g.over, 1200.);
        assert!((g.thumb_pos - 144.).abs() < 1e-4, "{}", g.thumb_pos);
        assert!((g.drag_offset(600., 144.) - 1200.).abs() < 1e-3);
        assert_eq!(g.drag_offset(600., -999.), 0.);
        assert_eq!(g.page_offset(600., 160.), None);
        assert_eq!(g.page_offset(600., 20.), Some(240.));
        assert_eq!(g.page_offset(600., 350.), Some(960.));
        let tiny = ScrollbarGeom::compute(400., 100., 50_000., 0.).unwrap();
        assert_eq!(tiny.thumb_len, SCROLL_THUMB_MIN);
    }

    #[test]
    fn a_window_shorter_than_the_thumb_minimum_gets_a_thumb_as_long_as_its_track() {
        let g = ScrollbarGeom::compute(30., 30., 3000., 0.).unwrap();
        assert_eq!(g.track, SCROLL_TRACK_MIN);
        assert_eq!(g.thumb_len, SCROLL_TRACK_MIN);
    }

    #[test]
    fn scrollbar_state_shows_on_scroll_and_fades_after_1_1_seconds() {
        if motion::disabled() {
            return;
        }
        let mut s = ScrollbarState::default();
        assert!(!s.visible(0.));
        assert_eq!(s.opacity(0.), 0.);
        s.wake(1000.);
        assert!(s.visible(1000.));
        assert_eq!(s.opacity(1000.), 1.);
        assert!(s.visible(2099.));
        assert!(!s.visible(2100.));
        assert!(s.opacity(2275.) > 0. && s.opacity(2275.) < 1.);
        assert_eq!(s.opacity(2450.), 0.);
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
