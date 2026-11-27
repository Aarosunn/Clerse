//! The canvas workbench view: owns the scene, the camera, one `ThreadWindow` entity per scene
//! window (keyed by `WinId`), the message cursor and the composer's text input. Translates keys,
//! wheel and drag into camera moves and selection changes.

use std::{cell::RefCell, collections::HashMap, collections::HashSet, rc::Rc};

use clerse_theme::components::{self as ui, BarAction};
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, Render, ScrollWheelEvent, Window, div, point, prelude::*, px,
};

use super::canvas::{Camera, LastOffsets, RouteCache, World, canvas, size_f};
use super::chrome;
use super::input::TextInput;
use super::window::{Anchor, Anchors, SelectWindow, ThreadWindow};
use super::*;
use crate::scene::{Body, Item, Scene, WinId};
use crate::select::{drawn_rects, message_order, select_window, window_views};

pub struct Workbench {
    pub scene: Scene,
    focus: FocusHandle,
    pub camera: Camera,
    pub windows: HashMap<WinId, Entity<ThreadWindow>>,
    pub input: Entity<TextInput>,
    anchors: Anchors,
    last: LastOffsets,
    routes: RouteCache,
    /// Unsent composer text per window: the one input follows the selection, its text does not.
    drafts: HashMap<WinId, String>,
    /// Attachment windows closed with `o`.
    pub hidden: HashSet<WinId>,
    /// Message cursor (window, item).
    pub cursor: Option<(WinId, usize)>,
    /// The marker shows after the first j/k, so a resting fixture matches its mockup.
    cursor_shown: bool,
    drag: Option<Point<Pixels>>,
}

impl Workbench {
    pub fn new(scene: Scene, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("", cx));
        let focus = cx.focus_handle();
        window.focus(&focus);
        // Cursor rests on the selected window's last message.
        let cursor = scene.selected.and_then(|s| {
            message_order(&scene, &HashSet::new())
                .into_iter()
                .rfind(|(w, _)| *w == s)
        });
        let mut this = Workbench {
            scene,
            focus,
            camera: Camera {
                pan: point(0., 0.),
                zoom: 1.,
            },
            windows: HashMap::new(),
            input,
            anchors: Rc::default(),
            last: Rc::new(RefCell::new(HashMap::new())),
            routes: Rc::default(),
            drafts: HashMap::new(),
            hidden: HashSet::new(),
            cursor,
            cursor_shown: false,
            drag: None,
        };
        this.sync(cx);
        this
    }

    /// Push scene state into the window entities (creating missing ones, dropping stale ones).
    fn sync(&mut self, cx: &mut Context<Self>) {
        let ids: HashSet<WinId> = self.scene.windows.iter().map(|w| w.id).collect();
        self.windows.retain(|id, _| ids.contains(id));
        self.hidden.retain(|id| ids.contains(id));
        self.drafts.retain(|id, _| ids.contains(id));
        self.last.borrow_mut().retain(|a, _| match a {
            Anchor::Msg(w, _) | Anchor::Icon(w, _, _) | Anchor::Body(w) => ids.contains(w),
        });
        let placeholder = self.scene.windows.iter().find_map(|w| match &w.body {
            Body::Thread {
                composer: crate::scene::Composer::Full { placeholder, .. },
                ..
            } => Some(placeholder.clone()),
            _ => None,
        });
        if let Some(p) = placeholder {
            self.input.update(cx, |i, _| i.placeholder = p.into());
        }
        for v in window_views(&self.scene, &self.hidden) {
            let id = v.win.id;
            let selected = self.scene.selected == Some(id);
            let full = matches!(
                &v.win.body,
                Body::Thread {
                    composer: crate::scene::Composer::Full { .. },
                    ..
                }
            );
            let cursor = self
                .cursor
                .filter(|(cw, _)| self.cursor_shown && *cw == id)
                .map(|(_, i)| i);
            let input = full.then(|| self.input.clone());
            let anchors = self.anchors.clone();
            let entity = self
                .windows
                .entry(id)
                .or_insert_with(|| {
                    let e = cx.new(|_| ThreadWindow::new(v.win.clone(), anchors));
                    cx.subscribe(&e, |t: &mut Self, _, ev: &SelectWindow, cx| {
                        t.click_window(ev.0, cx)
                    })
                    .detach();
                    e
                })
                .clone();
            entity.update(cx, |t, cx| {
                t.apply(v, selected, cursor);
                t.input = input;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Select a window, moving the composer draft: the old window's text is stashed, the new
    /// window's restored (or empty).
    fn select(&mut self, id: WinId, cx: &mut Context<Self>) {
        let old = self.scene.selected;
        if old == Some(id) {
            return;
        }
        let text = self.input.read(cx).content.to_string();
        if let Some(o) = old {
            if text.is_empty() {
                self.drafts.remove(&o);
            } else {
                self.drafts.insert(o, text);
            }
        }
        let restored = self.drafts.remove(&id).unwrap_or_default();
        self.input.update(cx, |i, cx| {
            i.set_text(restored);
            cx.notify();
        });
        select_window(&mut self.scene, id);
    }

    fn click_window(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(last) = message_order(&self.scene, &self.hidden)
            .into_iter()
            .rfind(|(w, _)| *w == id)
        {
            self.cursor = Some(last);
        }
        self.select(id, cx);
        self.sync(cx);
    }

    /// j / k: next / previous message across windows; its window becomes the selected one.
    pub fn move_cursor(&mut self, delta: i32, cx: &mut Context<Self>) {
        let order = message_order(&self.scene, &self.hidden);
        if order.is_empty() {
            return;
        }
        let next = match self.cursor.and_then(|c| order.iter().position(|o| *o == c)) {
            Some(i) => (i as i32 + delta).clamp(0, order.len() as i32 - 1) as usize,
            None => 0,
        };
        let (w, i) = order[next];
        self.cursor = Some((w, i));
        self.cursor_shown = true;
        self.select(w, cx);
        let zoom = self.camera.zoom;
        if let Some(e) = self.windows.get(&w) {
            e.update(cx, |t, _| {
                t.follow_tail = false;
                // A LOD body is one element, so item indices mean nothing there.
                if !t.lod(zoom) {
                    t.scroll.scroll_to_item(i);
                }
            });
        }
        self.sync(cx);
    }

    /// o: show / hide the attachment windows the cursor's message opens.
    pub fn toggle_attachment(&mut self, cx: &mut Context<Self>) {
        let Some((wid, i)) = self.cursor else { return };
        let Some(w) = self.scene.windows.iter().find(|w| w.id == wid) else {
            return;
        };
        let Body::Thread { items, .. } = &w.body else {
            return;
        };
        let Some(Item::Assistant { attachments, .. }) = items.get(i) else {
            return;
        };
        let targets: Vec<WinId> = attachments.iter().filter_map(|a| a.opens).collect();
        if targets.is_empty() {
            return;
        }
        let any_shown = targets.iter().any(|t| !self.hidden.contains(t));
        for t in targets {
            if any_shown {
                self.hidden.insert(t);
            } else {
                self.hidden.remove(&t);
            }
        }
        self.sync(cx);
    }

    /// Zoom keeping the screen point `at` fixed. Scroll offsets are px, so rescale them too.
    pub fn set_zoom(&mut self, zoom: f32, at: Point<f32>, cx: &mut Context<Self>) {
        let ratio = self.camera.zoom_about(zoom, at);
        for e in self.windows.values() {
            let s = &e.read(cx).scroll;
            s.set_offset(s.offset() * ratio);
        }
        cx.notify();
    }

    fn zoom_step(&mut self, factor: f32, window: &Window, cx: &mut Context<Self>) {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let target = if factor == 0. {
            1.
        } else {
            self.camera.zoom * factor
        };
        self.set_zoom(target, point(c.x + c.w / 2., c.y + c.h / 2.), cx);
    }

    fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        self.camera.pan.x += dx;
        self.camera.pan.y += dy;
        cx.notify();
    }

    fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let f = self.input.read(cx).focus.clone();
        window.focus(&f);
    }

    fn on_wheel(&mut self, e: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(20.));
        if e.modifiers.control {
            let at = point(f32::from(e.position.x), f32::from(e.position.y));
            self.set_zoom(self.camera.zoom * (1. + f32::from(d.y) * 0.002), at, cx);
        } else {
            self.pan_by(d.x.into(), d.y.into(), cx);
        }
    }
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.anchors.borrow_mut().clear();
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let rects = drawn_rects(&self.scene, &self.hidden);
        let world = canvas(
            World {
                scene: &self.scene,
                windows: &self.windows,
                anchors: &self.anchors,
                last: &self.last,
                routes: &self.routes,
                rects: &rects,
                screen: c,
            },
            self.camera,
        );
        let this = cx.entity().downgrade();
        let on_bar = move |a: BarAction, window: &mut Window, cx: &mut App| {
            this.update(cx, |t, cx| match a {
                BarAction::ZoomIn => t.zoom_step(1.2, window, cx),
                BarAction::ZoomOut => t.zoom_step(1. / 1.2, window, cx),
                // ponytail: Section and Tidy have no behaviour yet (PLAN §2: Tidy re-runs the
                // auto layout, which arrives with layout.rs).
                BarAction::Section | BarAction::Tidy => {}
            })
            .ok();
        };
        let focus = self.scene.focus;
        let mut frame = ui::frame(
            (c.x, c.y, c.w, c.h),
            chrome::notches(c, self.scene.minimap, focus),
        )
        .on_canvas(world)
        .overlay(ui::rail(
            false,
            (self.scene.inbox > 0).then_some(self.scene.inbox),
        ))
        .overlay(chrome::crumb(&self.scene, c))
        .overlay(chrome::bottom_bar(
            chrome::zoom_label(&self.scene, self.camera),
            focus,
            c,
            on_bar,
        ));
        if self.scene.minimap {
            for e in chrome::minimap(&self.scene, &rects, self.camera, c) {
                frame = frame.overlay(e);
            }
        }
        if self.scene.sample_data {
            frame = frame.overlay(chrome::sample_tag());
        }

        div()
            .id("workbench")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .on_action(cx.listener(|t, _: &SelectNext, _, cx| t.move_cursor(1, cx)))
            .on_action(cx.listener(|t, _: &SelectPrev, _, cx| t.move_cursor(-1, cx)))
            .on_action(cx.listener(|t, _: &FocusComposer, w, cx| t.focus_composer(w, cx)))
            .on_action(cx.listener(|t, _: &FocusCanvas, w, _| w.focus(&t.focus)))
            .on_action(cx.listener(|t, _: &PanLeft, _, cx| t.pan_by(80., 0., cx)))
            .on_action(cx.listener(|t, _: &PanRight, _, cx| t.pan_by(-80., 0., cx)))
            .on_action(cx.listener(|t, _: &PanUp, _, cx| t.pan_by(0., 80., cx)))
            .on_action(cx.listener(|t, _: &PanDown, _, cx| t.pan_by(0., -80., cx)))
            .on_action(cx.listener(|t, _: &ZoomIn, w, cx| t.zoom_step(1.2, w, cx)))
            .on_action(cx.listener(|t, _: &ZoomOut, w, cx| t.zoom_step(1. / 1.2, w, cx)))
            .on_action(cx.listener(|t, _: &ZoomReset, w, cx| t.zoom_step(0., w, cx)))
            .on_action(cx.listener(|t, _: &ToggleMinimap, _, cx| {
                t.scene.minimap = !t.scene.minimap;
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &ToggleAttachment, _, cx| t.toggle_attachment(cx)))
            .on_scroll_wheel(cx.listener(Self::on_wheel))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, e: &MouseDownEvent, w, _| {
                    t.drag = Some(e.position);
                    w.focus(&t.focus);
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|t, _, _, _| t.drag = None))
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, _, cx| {
                if let (Some(last), true) = (t.drag, e.dragging()) {
                    let d = e.position - last;
                    t.drag = Some(e.position);
                    t.pan_by(d.x.into(), d.y.into(), cx);
                }
            }))
            .child(frame)
    }
}

#[cfg(test)]
mod tests {
    //! Pointer and keyboard routing through gpui's real hit-testing and key dispatch (test
    //! platform; headless sway has no pointer device).
    use super::*;
    use crate::fixtures;
    use crate::scene::{Composer, Span};
    use gpui::{Modifiers, ScrollDelta, TestAppContext, TouchPhase, VisualTestContext};

    fn open(scene: Scene, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        cx.update(crate::views::bind_keys);
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::new(scene, w, cx));
        cx.run_until_parked();
        (wb, cx)
    }

    /// Windows whose entity carries the full composer (and with it the live input).
    fn full_windows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<WinId> {
        wb.read_with(cx, |t, cx| {
            let mut v: Vec<WinId> = t
                .windows
                .iter()
                .filter(|(_, e)| {
                    let w = e.read(cx);
                    let full = matches!(
                        w.win.body,
                        Body::Thread {
                            composer: Composer::Full { .. },
                            ..
                        }
                    );
                    assert_eq!(full, w.input.is_some(), "input lives in the full composer");
                    full
                })
                .map(|(id, _)| *id)
                .collect();
            v.sort();
            v
        })
    }

    #[gpui::test]
    fn only_the_selected_window_has_the_full_composer(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        assert_eq!(full_windows(&wb, cx), vec![1]);
        // The cursor rests on window 1's last message; j moves into window 2, which takes over.
        cx.simulate_keystrokes("j");
        wb.read_with(cx, |t, _| {
            assert_eq!(t.scene.selected, Some(2));
            assert_eq!(t.scene.validate(), Ok(()));
            assert_eq!(t.scene.crumb[2].text, "restart");
        });
        assert_eq!(full_windows(&wb, cx), vec![2]);
        cx.simulate_keystrokes("k");
        assert_eq!(full_windows(&wb, cx), vec![1]);
    }

    #[gpui::test]
    fn typing_in_the_composer_does_not_trigger_canvas_keys(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        let before = wb.read_with(cx, |t, _| {
            (t.cursor, t.camera, t.scene.minimap, t.hidden.len())
        });
        cx.simulate_keystrokes("enter");
        let input = wb.read_with(cx, |t, _| t.input.clone());
        assert!(
            cx.update(|w, cx| input.read(cx).focus.is_focused(w)),
            "enter focuses the input"
        );
        cx.simulate_input("jk-0mo hl");
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "jk-0mo hl"
        );
        let after = wb.read_with(cx, |t, _| {
            (t.cursor, t.camera, t.scene.minimap, t.hidden.len())
        });
        assert_eq!(before, after, "no canvas key fired while typing");
        // Enter in the input submits (fixture mode: clears); Esc returns to the canvas keys.
        cx.simulate_keystrokes("enter");
        assert_eq!(input.read_with(cx, |i, _| i.content.to_string()), "");
        cx.simulate_keystrokes("escape j");
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(2));
    }

    #[gpui::test]
    fn wheel_over_a_window_scrolls_it_not_the_canvas(cx: &mut TestAppContext) {
        let mut scene = fixtures::load("canvas-1").unwrap();
        // Make window 1 overflow whatever the test text metrics are.
        if let Body::Thread { items, .. } =
            &mut scene.windows.iter_mut().find(|w| w.id == 1).unwrap().body
        {
            for _ in 0..30 {
                items.push(Item::User(vec![Span {
                    text: "more text to scroll".into(),
                    code: false,
                }]));
            }
        }
        let (wb, cx) = open(scene, cx);
        let wheel = |at, dy: f32| gpui::ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        };
        let body = wb.read_with(cx, |t, _| {
            t.anchors.borrow()[&super::super::window::Anchor::Body(1)]
        });
        let pan0 = wb.read_with(cx, |t, _| t.camera.pan);
        cx.simulate_event(wheel(body.center(), -60.));
        let off = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.offset());
        assert!(off.y < px(0.), "window body scrolled: {off:?}");
        assert_eq!(
            wb.read_with(cx, |t, _| t.camera.pan),
            pan0,
            "canvas did not pan"
        );
        // The same wheel over empty canvas (left of the main window) pans instead.
        cx.simulate_event(wheel(point(px(355.), px(700.)), -50.));
        assert_eq!(wb.read_with(cx, |t, _| t.camera.pan.y), pan0.y - 50.);
    }

    #[gpui::test]
    fn zoom_keys(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        cx.simulate_keystrokes("-");
        assert!(wb.read_with(cx, |t, _| t.camera.zoom) < 1.);
        cx.simulate_keystrokes("0");
        assert_eq!(wb.read_with(cx, |t, _| t.camera.zoom), 1.);
        cx.simulate_keystrokes("+");
        assert!(wb.read_with(cx, |t, _| t.camera.zoom) > 1.);
    }

    #[gpui::test]
    fn each_window_keeps_its_own_draft(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        let input = wb.read_with(cx, |t, _| t.input.clone());
        let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.content.to_string());
        // Type in window 1 (A), then select window 2 (B): B starts empty.
        cx.simulate_keystrokes("enter");
        cx.simulate_input("draft for A");
        cx.simulate_keystrokes("escape j");
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(2));
        assert_eq!(text(cx), "");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("for B");
        // Back to A: its text is restored; B's is kept for later.
        cx.simulate_keystrokes("escape k");
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
        assert_eq!(text(cx), "draft for A");
        cx.simulate_keystrokes("j");
        assert_eq!(text(cx), "for B");
    }
}
