//! gpui's element listeners fire only over the element with nothing that occludes it in between,
//! and Wayland keeps the pointer on its window while a button is down: a drag let go outside sends
//! its release to a point no element is under. So [`anywhere`] listens on the window itself.

use gpui::MouseUpEvent;
use std::collections::HashSet;

use super::*;

impl Workbench {
    pub(super) fn pointer_holds(&self) -> bool {
        self.drag.is_some()
            || self.mid_drag.is_some()
            || self.win_hold.is_some()
            || self.map_drag.is_some()
            || self.may_carry()
            || self.words.is_pressed()
    }

    pub(super) fn pointer_moved(
        &mut self,
        e: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stream_move(e.position, w, cx);
        self.words.press_moves(e.position);
        if self.may_carry() {
            if e.pressed_button == Some(MouseButton::Left) && self.on_canvas() {
                return self.carry_moved(e.position, cx);
            }
            self.carry_home(cx);
        }
        self.radial_move(e.position, e.pressed_button.is_some(), cx);
        if let Some(proj) = self.map_drag
            && e.dragging()
        {
            let still = |from| !crate::popups::moved(from, e.position);
            if self.map_press.is_some_and(still) {
                return;
            }
            self.map_press = None;
            return self.minimap_to(e.position, proj, w, cx);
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

    pub(super) fn pressed(
        &mut self,
        button: MouseButton,
        at: Point<Pixels>,
        held: gpui::Modifiers,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.press_begins(button, at, held, w, cx);
        if button == MouseButton::Middle {
            self.middle_pressed(at, cx);
        }
    }

    pub(super) fn press_begins(
        &mut self,
        button: MouseButton,
        at: Point<Pixels>,
        held: gpui::Modifiers,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.on_canvas() {
            self.cancel_hold();
            self.space_held = false;
        }
        self.suppress_head_click = false;
        if let Some(l) = self.live_mut() {
            l.guard.clicked();
        }
        if button == MouseButton::Left {
            self.carry_home(cx);
            if self.end_hold() != HoldEnd::None {
                cx.notify();
            }
        }
        let in_name = (self.renaming.as_ref()).map(|f| self.in_rename_box(&f.input, at, w, cx));
        if in_name == Some(false) {
            self.save_rename(w, cx);
        }
        let about = self.about_edit.as_ref();
        if about.is_some_and(|f| !f.editor.read(cx).on_screen(w).contains(&at)) {
            w.focus(&self.focus, cx);
        }
        let pans = button == MouseButton::Left
            && (held.shift || self.space_held)
            && self.on_canvas()
            && self.pan_zone(at, w)
            && !self.input.read(cx).on_screen(w).contains(&at)
            && !self.path_input.read(cx).on_screen(w).contains(&at)
            && !(self.renaming.as_ref()).is_some_and(|f| self.in_rename_box(&f.input, at, w, cx))
            && !self.in_note_editor(at, w, cx)
            && !(self.about_edit.as_ref())
                .is_some_and(|f| f.editor.read(cx).on_screen(w).contains(&at));
        if pans {
            self.key_pan.cancel();
            self.drag = Some(at);
            self.grabbed = true;
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(crate) fn middle_pressed(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.key_pan.cancel();
        self.mid_drag = Some(at);
        cx.notify();
    }

    pub(super) fn left_released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.drag.take().is_some() && self.grabbed {
            cx.notify();
        }
        self.suppress_head_click |= self.carry_released(at, cx);
        if !self.on_canvas() {
            self.cancel_hold();
        }
        let ended = self.end_hold();
        self.suppress_head_click |= ended == HoldEnd::Moved;
        if ended != HoldEnd::None {
            cx.notify();
        }
    }

    fn after_the_click(&mut self, cx: &mut Context<Self>) {
        self.suppress_head_click = false;
        self.carry_clicked();
        self.map_press = None;
        if self.map_drag.take().is_some() {
            cx.notify();
        }
    }
}

pub(super) fn anywhere(cx: &mut Context<Workbench>) -> impl IntoElement + use<> {
    let this = cx.entity().downgrade();
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let pressed = this.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    let down = |t: &mut Workbench, cx: &mut Context<Workbench>| {
                        let second = t.on_canvas() && std::mem::take(&mut t.came_by_click);
                        if second && e.click_count > 1 {
                            return cx.stop_propagation();
                        }
                        let press = |held: &mut HashSet<_>| held.extend([e.button]);
                        t.buttons(press, cx);
                        t.words.press_begins(e);
                    };
                    pressed.update(cx, down).ok();
                }
            });
            let exited = this.clone();
            window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Bubble {
                    exited.update(cx, |t, _| t.stream.leave()).ok();
                }
            });
            let moved = this.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Bubble {
                    let held = |t: &mut Workbench, cx: &mut Context<Workbench>| {
                        let still = |held: &mut HashSet<_>| match e.pressed_button {
                            Some(button) => held.extend([button]),
                            None => held.clear(),
                        };
                        t.buttons(still, cx);
                        t.mouse_leaves_chip(e.position);
                        if t.pointer_holds() {
                            t.pointer_moved(e, window, cx);
                        }
                    };
                    moved.update(cx, held).ok();
                }
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase != gpui::DispatchPhase::Capture {
                    return;
                }
                let up = |t: &mut Workbench, cx: &mut Context<Workbench>| {
                    match e.button {
                        MouseButton::Left => {
                            t.left_released(e.position, cx);
                            t.words_released(e.position, cx);
                            let this = cx.entity().downgrade();
                            cx.defer(move |cx| {
                                this.update(cx, Workbench::after_the_click).ok();
                            });
                        }
                        MouseButton::Middle => {
                            t.mid_drag = None;
                            cx.notify();
                        }
                        _ => {}
                    }
                    t.buttons(|held| held.retain(|b| *b != e.button), cx);
                };
                this.update(cx, up).ok();
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
