//! The floating pill scrollbar beside a window's right edge (UX page `floatBar`): it shows while
//! the list scrolls, its thumb drags, and a press on its lit track pages.

use super::*;
use clerse_theme::components::{
    ScrollAxis, ScrollbarGeom, ScrollbarState, floating_scrollbar, now_ms,
};
use clerse_theme::tokens::SCROLL_INSET;
use std::cell::Cell;

/// What a window keeps for its pill between frames.
#[derive(Default)]
pub(super) struct PillBar {
    state: ScrollbarState,
    /// The offset (design px) seen last, to light the pill when the list scrolls.
    seen: Option<f32>,
    /// The window's top (screen px) as last painted: the track is measured from it.
    top: Rc<Cell<f32>>,
}

impl ThreadWindow {
    /// How far the list is scrolled, design px.
    fn pill_offset(&self, k: f32) -> f32 {
        -f32::from(self.scroll.offset().y) / k
    }

    /// The list's scroll geometry in design px, for a window `height` design px tall drawn at
    /// `k` screen px per design px. `None` when nothing is out of sight.
    fn pill_geom(&self, height: f32, k: f32) -> Option<(ScrollbarGeom, f32)> {
        let visible = f32::from(self.scroll.bounds().size.height) / k;
        let over = f32::from(self.scroll.max_offset().height) / k;
        let offset = self.pill_offset(k);
        ScrollbarGeom::compute(height, visible, visible + over, offset).map(|g| (g, offset))
    }

    /// Scroll the list to `offset` design px; at the end it follows the tail again.
    fn pill_scroll_to(&mut self, offset: f32, k: f32, cx: &mut Context<Self>) {
        let at = point(self.scroll.offset().x, px(-offset * k));
        self.scroll.set_offset(at);
        self.follow_tail = near_end(at.y, self.scroll.max_offset().height, px(FOLLOW_SLACK));
        cx.notify();
    }

    /// The pill for this frame, and the element that measures the window and follows a thumb
    /// drag over the whole app window. `None` when the list does not overflow.
    pub(super) fn pill_bar(
        &mut self,
        height: f32,
        k: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(ui::FloatingScrollbar, impl IntoElement + use<>)> {
        let (geom, offset) = self.pill_geom(height, k)?;
        let now = now_ms();
        if self.pill.seen.is_some_and(|s| (s - offset).abs() > 0.5) {
            self.pill.state.wake(now);
        }
        self.pill.seen = Some(offset);
        let opacity = self.pill.state.opacity(now);
        if opacity > 0. {
            window.request_animation_frame();
        }
        let id = ("cwsb-v", self.win.id as usize);
        let weak = cx.entity().downgrade();
        let (down, hover) = (weak.clone(), weak.clone());
        let mut bar = floating_scrollbar(id, ScrollAxis::Vertical, geom)
            .opacity(opacity)
            .active(self.pill.state.dragging || self.pill.state.hovered)
            .on_thumb_down(move |e, _, cx| {
                let y = f32::from(e.position.y) / k;
                // The offset as it is now: the one this frame was built from can be a frame old.
                down.update(cx, |t, cx| {
                    t.pill.state.begin_drag(y, t.pill_offset(k));
                    cx.notify();
                })
                .ok();
            })
            .on_hover(move |h, _, cx| {
                hover
                    .update(cx, |t, cx| {
                        t.pill.state.set_hovered(h, now_ms());
                        cx.notify();
                    })
                    .ok();
            });
        // A hidden track takes no press: the section gutter beside the window stays usable.
        if opacity > 0. {
            let page = weak.clone();
            let top = self.pill.top.clone();
            bar = bar.on_track_down(move |e, _, cx| {
                let at = (f32::from(e.position.y) - top.get()) / k - SCROLL_INSET;
                page.update(cx, |t, cx| {
                    if let Some(to) = geom.page_offset(t.pill_offset(k), at) {
                        t.pill.state.wake(now_ms());
                        t.pill_scroll_to(to, k, cx);
                    }
                })
                .ok();
            });
        }
        let top = self.pill.top.clone();
        let dragging = self.pill.state.dragging;
        let follow = gpui::canvas(
            move |b, _, _| top.set(f32::from(b.origin.y)),
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                let moved = weak.clone();
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, _, _, cx| {
                    let y = f32::from(e.position.y) / k;
                    moved
                        .update(cx, |t, cx| {
                            if let Some(to) = t.pill.state.drag_to(geom, y) {
                                t.pill_scroll_to(to, k, cx);
                            }
                        })
                        .ok();
                });
                let released = weak.clone();
                window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, _, cx| {
                    released
                        .update(cx, |t, cx| {
                            t.pill.state.end_drag(now_ms());
                            cx.notify();
                        })
                        .ok();
                });
            },
        )
        .absolute()
        .size_full();
        Some((bar, follow))
    }
}
