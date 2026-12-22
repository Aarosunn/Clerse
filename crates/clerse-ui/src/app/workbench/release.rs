//! The left button comes up: whatever the pointer held ends.
//!
//! gpui's element listeners fire only while the pointer is over the element, and the pointer keeps
//! its window while a button is down: a drag let go outside the window sends its release there, at
//! a point no element is under. [`outside`] listens on the window itself for that one release, so
//! a drag ends the same way wherever the button comes up.

use super::*;

impl Workbench {
    /// Capture phase (windows stop the bubbling release): pans, holds and what is carried end.
    pub(super) fn left_released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.drag.take().is_some() && self.grabbed {
            cx.notify();
        }
        self.suppress_head_click |= self.carry_released(at, cx);
        // A hold the canvas left (the Hub opened mid-drag) ends unsaved.
        if !self.on_canvas() {
            self.cancel_hold();
        }
        // A drag cancelled mid-way (Esc) has already set the suppression.
        let ended = self.end_hold();
        self.suppress_head_click |= ended == HoldEnd::Moved;
        if ended != HoldEnd::None {
            cx.notify();
        }
    }

    /// After the elements under the pointer had the release: a dragged free window lands, and a
    /// press on a header that did not move is over.
    pub(super) fn left_dropped(&mut self) {
        self.drag = None;
        self.suppress_head_click = false;
        self.commit_drag();
        self.win_drag = None;
        self.carry_clicked();
        self.map_drag = None;
    }
}

/// An element that ends every drag whose button comes up outside its bounds (the window's).
pub(super) fn outside(cx: &mut Context<Workbench>) -> impl IntoElement + use<> {
    let this = cx.entity().downgrade();
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase != gpui::DispatchPhase::Capture || bounds.contains(&e.position) {
                    return;
                }
                this.update(cx, |t, cx| match e.button {
                    MouseButton::Left => {
                        t.left_released(e.position, cx);
                        t.left_dropped();
                        cx.notify();
                    }
                    MouseButton::Middle => {
                        t.mid_drag = None;
                        cx.notify();
                    }
                    _ => {}
                })
                .ok();
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
