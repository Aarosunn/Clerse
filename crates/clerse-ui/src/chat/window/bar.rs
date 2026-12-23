//! The floating pill scrollbars beside a window's right and bottom edge (UX page `floatBar`, C38):
//! they show while the list scrolls, their thumbs drag, and a press on a lit track pages smoothly.

use super::*;
use clerse_theme::components::{
    ScrollAxis, ScrollbarGeom, ScrollbarState, floating_scrollbar, now_ms,
};
use clerse_theme::motion;
use clerse_theme::tokens::SCROLL_INSET;
use std::time::Instant;

/// Duration of a smooth track-click page glide (C38).
const PAGE_GLIDE_MS: u64 = 160;

/// What a window keeps for one axis's pill between frames.
#[derive(Default)]
pub(super) struct PillBar {
    state: ScrollbarState,
    /// The offset (design px) seen last, to light the pill when the list scrolls.
    seen: Option<f32>,
    /// Active smooth paging glide: `(from_offset, to_offset, started_at)`.
    glide: Option<(f32, f32, Instant)>,
    redraw: motion::Redraw,
}

/// A pill ready to be painted, and its geometry while its thumb is dragged.
type Pill = (AnyElement, Option<ScrollbarGeom>);

/// `p` along the axis, screen px.
fn along(axis: ScrollAxis, p: gpui::Point<gpui::Pixels>) -> f32 {
    match axis {
        ScrollAxis::Vertical => p.y.into(),
        ScrollAxis::Horizontal => p.x.into(),
    }
}

impl PillBar {
    /// Start a smooth page glide from `from` to `to`, or jump immediately when motion is off.
    fn start_glide(&mut self, from: f32, to: f32) -> Option<f32> {
        let dur = motion::dur(PAGE_GLIDE_MS);
        if dur.is_zero() || (to - from).abs() < 0.5 {
            self.glide = None;
            return Some(to);
        }
        self.glide = Some((from, to, motion::now()));
        None
    }

    /// Advance an active glide; returns `Some((offset, still_running))` if gliding.
    fn step_glide(&mut self) -> Option<(f32, bool)> {
        let (from, to, start) = self.glide?;
        let dur = motion::dur(PAGE_GLIDE_MS);
        if dur.is_zero() {
            self.glide = None;
            return Some((to, false));
        }
        let t = (motion::since(start).as_secs_f32() / dur.as_secs_f32()).clamp(0., 1.);
        let eased = 1. - (1. - t).powi(3);
        let at = from + (to - from) * eased;
        if t >= 1. {
            self.glide = None;
            Some((to, false))
        } else {
            Some((at, true))
        }
    }
}

impl ThreadWindow {
    /// How far the list is scrolled along `axis`, design px.
    fn pill_offset(&self, axis: ScrollAxis, k: f32) -> f32 {
        match axis {
            ScrollAxis::Vertical => -f32::from(self.scroll.offset().y) / k,
            ScrollAxis::Horizontal => -f32::from(self.scroll.offset().x) / k,
        }
    }

    /// The list's scroll geometry along `axis` in design px, for a window `span` design px long
    /// drawn at `k` screen px per design px. `None` when nothing is out of sight.
    fn pill_geom(&self, axis: ScrollAxis, span: f32, k: f32) -> Option<(ScrollbarGeom, f32)> {
        let (visible, over) = match axis {
            ScrollAxis::Vertical => (
                f32::from(self.scroll.bounds().size.height) / k,
                f32::from(self.scroll.max_offset().height) / k,
            ),
            ScrollAxis::Horizontal => (
                f32::from(self.scroll.bounds().size.width) / k,
                f32::from(self.scroll.max_offset().width) / k,
            ),
        };
        let offset = self.pill_offset(axis, k);
        ScrollbarGeom::compute(span, visible, visible + over, offset).map(|g| (g, offset))
    }

    /// Scroll the list along `axis` to `offset` design px; at the vertical end it follows the tail.
    fn pill_scroll_to(&mut self, axis: ScrollAxis, offset: f32, k: f32, cx: &mut Context<Self>) {
        let cur = self.scroll.offset();
        let at = match axis {
            ScrollAxis::Vertical => point(cur.x, px(-offset * k)),
            ScrollAxis::Horizontal => point(px(-offset * k), cur.y),
        };
        self.scroll.set_offset(at);
        if axis == ScrollAxis::Vertical {
            self.user_scrolled(at.y);
        }
        cx.notify();
    }

    /// The pointer holds the thumb of one of its scrollbars.
    pub(crate) fn holds_thumb(&self) -> bool {
        self.pill.state.dragging || self.pill_h.state.dragging
    }

    fn pill_slot(&mut self, axis: ScrollAxis) -> &mut PillBar {
        match axis {
            ScrollAxis::Vertical => &mut self.pill,
            ScrollAxis::Horizontal => &mut self.pill_h,
        }
    }

    /// The floating pills beside the right edge and below the bottom edge of a window of `size`
    /// design px, at `k` screen px per design px (C38). They have to be drawn after the list: they
    /// are built once it is laid out and scrolled for this frame, so they stand right at once.
    pub(super) fn pill_bars(
        &mut self,
        size: (f32, f32),
        k: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        for axis in [ScrollAxis::Vertical, ScrollAxis::Horizontal] {
            if let Some((at, running)) = self.pill_slot(axis).step_glide() {
                self.pill_scroll_to(axis, at, k, cx);
                if running {
                    window.request_animation_frame();
                }
            }
        }
        let (view, dragged) = (cx.entity().downgrade(), cx.entity().downgrade());
        gpui::canvas(
            move |bounds, window, cx| {
                let mut held = None;
                let mut pill = |axis, span| {
                    view.update(cx, |t, cx| t.pill(axis, span, k, bounds.origin, window, cx))
                        .ok()
                        .flatten()
                        .map(|(pill, geom)| {
                            held = held.or(geom.map(|geom| (axis, geom)));
                            pill
                        })
                };
                let pills = [
                    pill(ScrollAxis::Vertical, size.1),
                    pill(ScrollAxis::Horizontal, size.0),
                ];
                if pills.iter().all(Option::is_none) {
                    return None;
                }
                let mut pills = div()
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .children(pills.into_iter().flatten())
                    .into_any_element();
                pills.layout_as_root(bounds.size.into(), window, cx);
                pills.prepaint_at(bounds.origin, window, cx);
                Some((pills, held))
            },
            move |_, pills, window, cx| {
                let Some((mut pills, held)) = pills else {
                    return;
                };
                pills.paint(window, cx);
                if let Some((axis, geom)) = held {
                    Self::follow_thumb(dragged, axis, geom, k, window);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The pill for where the list stands now, in a window whose top left corner is at `origin`.
    fn pill(
        &mut self,
        axis: ScrollAxis,
        span: f32,
        k: f32,
        origin: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Pill> {
        let (geom, offset) = self.pill_geom(axis, span, k)?;
        let now = now_ms();
        let slot = self.pill_slot(axis);
        if slot.seen.is_some_and(|s| (s - offset).abs() > 0.5) {
            slot.state.wake(now);
        }
        slot.seen = Some(offset);
        let opacity = slot.state.opacity(now);
        let active = slot.state.dragging || slot.state.hovered;
        let dragging = slot.state.dragging;
        if let Some(left) = slot.state.next_draw(now) {
            slot.redraw.after(left, window, cx);
        }
        let prefix = match axis {
            ScrollAxis::Vertical => "cwsb-v",
            ScrollAxis::Horizontal => "cwsb-h",
        };
        let id = (prefix, self.win.id as usize);
        let weak = cx.entity().downgrade();
        let (down, hover) = (weak.clone(), weak.clone());
        let mut bar = floating_scrollbar(id, axis, geom)
            .opacity(opacity)
            .active(active)
            .dragging(dragging)
            .on_thumb_down(move |e, _, cx| {
                let pos = along(axis, e.position) / k;
                down.update(cx, |t, cx| {
                    let cur = t.pill_offset(axis, k);
                    let s = t.pill_slot(axis);
                    s.glide = None;
                    s.state.begin_drag(pos, cur);
                    cx.notify();
                })
                .ok();
            })
            .on_hover(move |h, _, cx| {
                hover
                    .update(cx, |t, cx| {
                        t.pill_slot(axis).state.set_hovered(h, now_ms());
                        cx.notify();
                    })
                    .ok();
            });
        // A hidden track takes no press: the section gutter beside the window stays usable.
        if opacity > 0. {
            bar = bar.on_track_down(move |e, _, cx| {
                let at = along(axis, e.position - origin) / k - SCROLL_INSET;
                weak.update(cx, |t, cx| {
                    let cur = t.pill_offset(axis, k);
                    if let Some(to) = geom.page_offset(cur, at) {
                        let s = t.pill_slot(axis);
                        s.state.wake(now_ms());
                        if let Some(immediate) = s.start_glide(cur, to) {
                            t.pill_scroll_to(axis, immediate, k, cx);
                        } else {
                            cx.notify();
                        }
                    }
                })
                .ok();
            });
        }
        Some((bar.into_any_element(), dragging.then_some(geom)))
    }

    /// While the thumb is held, the list follows the pointer anywhere in the window.
    fn follow_thumb(
        view: gpui::WeakEntity<Self>,
        axis: ScrollAxis,
        geom: ScrollbarGeom,
        k: f32,
        window: &mut Window,
    ) {
        // The closed hand stays while the pointer strays off the thin thumb.
        window.set_window_cursor_style(gpui::CursorStyle::ClosedHand);
        let moved = view.clone();
        window.on_mouse_event(move |e: &gpui::MouseMoveEvent, _, _, cx| {
            let pos = along(axis, e.position) / k;
            moved
                .update(cx, |t, cx| {
                    if let Some(to) = t.pill_slot(axis).state.drag_to(geom, pos) {
                        t.pill_scroll_to(axis, to, k, cx);
                    }
                })
                .ok();
        });
        window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, cx| {
            view.update(cx, |t, cx| {
                t.pill_slot(axis).state.end_drag(now_ms());
                cx.notify();
            })
            .ok();
        });
    }
}
