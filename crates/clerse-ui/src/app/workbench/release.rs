//! The pointer moves with something in its hand, and the left button comes up: whatever it held
//! ends.
//!
//! gpui's element listeners fire only while the pointer is over the element and nothing that
//! occludes it is in between (the crumb bar, a popup), and the pointer keeps its window while a
//! button is down: a drag let go outside the window sends its release there, at a point no element
//! is under. [`anywhere`] listens on the window itself, so a drag follows the pointer and ends the
//! same way wherever that is.

use super::*;

impl Workbench {
    /// The pointer has something in its hand: a pan, a chat or section, a window, the map's view.
    pub(super) fn pointer_holds(&self) -> bool {
        self.drag.is_some()
            || self.mid_drag.is_some()
            || self.win_hold.is_some()
            || self.win_drag.is_some()
            || self.map_drag.is_some()
            || self.may_carry()
    }

    pub(super) fn pointer_moved(
        &mut self,
        e: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stream_move(e.position, w, cx);
        if self.may_carry() {
            if e.pressed_button == Some(MouseButton::Left) && self.on_canvas() {
                return self.carry_moved(e.position, cx);
            }
            // The release got lost.
            self.carry_home(cx);
        }
        self.radial_move(e.position, e.pressed_button.is_some(), cx);
        if let Some(proj) = self.map_drag
            && e.dragging()
        {
            return self.minimap_to(e.position, proj, w, cx);
        }
        if self.win_drag.is_some() && e.pressed_button == Some(MouseButton::Left) {
            return self.drag_window(e.position, cx);
        }
        if self.win_hold.is_some() {
            if !self.on_canvas() {
                self.cancel_hold();
                cx.notify();
            } else if e.pressed_button == Some(MouseButton::Left) {
                return self.hold_moved(e.position, w, cx);
            } else if self.end_hold() != HoldEnd::None {
                cx.notify();
            }
        }
        // Each drag follows its own button, so a release gpui never saw (outside the
        // window) cannot turn a later drag with the other button into a pan.
        let last = match e.pressed_button {
            Some(MouseButton::Left) => &mut self.drag,
            Some(MouseButton::Middle) => &mut self.mid_drag,
            _ => return,
        };
        if let Some(from) = *last {
            *last = Some(e.position);
            let d = e.position - from;
            self.grabbed = true;
            self.pan_by(d.x.into(), d.y.into(), cx);
        }
    }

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

/// An element that moves what the pointer holds, wherever it is, and ends every drag whose button
/// comes up outside its bounds (the window's).
pub(super) fn anywhere(cx: &mut Context<Workbench>) -> impl IntoElement + use<> {
    let this = cx.entity().downgrade();
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let moved = this.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Bubble {
                    let held = |t: &mut Workbench, cx: &mut Context<Workbench>| {
                        if t.pointer_holds() {
                            t.pointer_moved(e, window, cx);
                        }
                    };
                    moved.update(cx, held).ok();
                }
            });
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
