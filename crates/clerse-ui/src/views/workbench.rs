//! The canvas workbench view: owns the scene, the camera, one `ThreadWindow` entity per scene
//! window (keyed by `WinId`), the message cursor and the composer's text input. Translates keys,
//! wheel and drag into camera moves and selection changes.

use std::{cell::RefCell, collections::HashMap, collections::HashSet, rc::Rc};

use clerse_theme::components::{self as ui, BarAction};
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, Render, ScrollWheelEvent, Window, div, point, prelude::*, px,
};

use super::canvas::{Camera, LastOffsets, World, canvas, size_f};
use super::chrome;
use super::input::TextInput;
use super::window::{Anchors, SelectWindow, ThreadWindow};
use super::*;
use crate::scene::{Body, Composer, Item, LinkKind, Scene, WinId};

/// Thread messages in tree order: in fixtures, window order then item order. Folded, hidden and
/// non-thread windows have none.
pub fn message_order(scene: &Scene, hidden: &HashSet<WinId>) -> Vec<(WinId, usize)> {
    scene
        .windows
        .iter()
        .filter(|w| !w.folded && !hidden.contains(&w.id))
        .flat_map(|w| match &w.body {
            Body::Thread { items, .. } => (0..items.len()).map(|i| (w.id, i)).collect(),
            _ => vec![],
        })
        .collect()
}

/// Make `id` the selected window: it takes the full composer, the old one gets a compact reply
/// box, and the crumb follows. Keeps `Scene::validate` true. Fixture-mode stand-in until P3
/// re-derives the scene from the model.
pub fn select_window(scene: &mut Scene, id: WinId) {
    if scene.selected == Some(id) || !scene.windows.iter().any(|w| w.id == id) {
        return;
    }
    let mut template = None;
    if let Some(old) = scene.selected
        && let Some(w) = scene.windows.iter_mut().find(|w| w.id == old)
        && let Body::Thread { composer, .. } = &mut w.body
        && let Composer::Full { branch, .. } = composer
    {
        let placeholder = format!("Reply on {branch}");
        template = Some(std::mem::replace(
            composer,
            Composer::Compact { placeholder },
        ));
    }
    scene.selected = Some(id);
    let Some(w) = scene.windows.iter_mut().find(|w| w.id == id) else {
        return;
    };
    let title = w.title.clone();
    let Body::Thread { composer, .. } = &mut w.body else {
        return;
    };
    let branch = match composer {
        Composer::Compact { placeholder } => placeholder
            .strip_prefix("Reply on ")
            .unwrap_or(&title)
            .to_string(),
        Composer::Full { branch, .. } => branch.clone(),
    };
    *composer = match template {
        Some(Composer::Full {
            placeholder,
            mode,
            continue_selected,
            context_tokens,
            context_fill,
            model,
            ..
        }) => Composer::Full {
            branch: branch.clone(),
            placeholder,
            mode,
            continue_selected,
            context_tokens,
            context_fill,
            model,
        },
        _ => Composer::Full {
            branch: branch.clone(),
            placeholder: "Reply, or press / for commands".into(),
            mode: "normal".into(),
            continue_selected: true,
            context_tokens: String::new(),
            context_fill: 0.,
            model: String::new(),
        },
    };
    if scene.crumb.len() >= 3 {
        scene.crumb[1].text = title;
        scene.crumb[2].text = branch;
    }
}

pub struct Workbench {
    pub scene: Scene,
    focus: FocusHandle,
    pub camera: Camera,
    pub windows: HashMap<WinId, Entity<ThreadWindow>>,
    pub input: Entity<TextInput>,
    anchors: Anchors,
    last: LastOffsets,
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
        for w in &self.scene.windows {
            let mut win = w.clone();
            // An attachment reads as open while its window is shown.
            if let Body::Thread { items, .. } = &mut win.body {
                for it in items {
                    if let Item::Assistant { attachments, .. } = it {
                        for a in attachments {
                            if let Some(t) = a.opens {
                                a.active = !self.hidden.contains(&t);
                            }
                        }
                    }
                }
            }
            let selected = self.scene.selected == Some(w.id);
            let full = matches!(
                &w.body,
                Body::Thread {
                    composer: Composer::Full { .. },
                    ..
                }
            );
            if let Body::Thread {
                composer: Composer::Full { placeholder, .. },
                ..
            } = &w.body
            {
                let p = placeholder.clone();
                self.input.update(cx, |i, _| i.placeholder = p.into());
            }
            let anchored: Vec<usize> = self
                .scene
                .links
                .iter()
                .filter(|l| l.kind == LinkKind::Branch && l.from_win == w.id)
                .map(|l| l.from_item)
                .collect();
            let stack_back: Vec<_> = match w.stack {
                Some(s) => {
                    let members: Vec<_> = self
                        .scene
                        .windows
                        .iter()
                        .filter(|o| o.stack == Some(s))
                        .collect();
                    if members.last().map(|m| m.id) == Some(w.id) {
                        members[..members.len() - 1]
                            .iter()
                            .map(|m| (*m).clone())
                            .collect()
                    } else {
                        vec![]
                    }
                }
                None => vec![],
            };
            let cursor = self
                .cursor
                .filter(|(cw, _)| self.cursor_shown && *cw == w.id)
                .map(|(_, i)| i);
            let input = full.then(|| self.input.clone());
            let anchors = self.anchors.clone();
            let entity = self
                .windows
                .entry(w.id)
                .or_insert_with(|| {
                    let e = cx.new(|_| ThreadWindow::new(win.clone(), anchors));
                    cx.subscribe(&e, |t: &mut Self, _, ev: &SelectWindow, cx| {
                        t.click_window(ev.0, cx)
                    })
                    .detach();
                    e
                })
                .clone();
            entity.update(cx, |t, cx| {
                t.win = win;
                t.selected = selected;
                t.cursor = cursor;
                t.input = input;
                t.anchored = anchored;
                t.stack_back = stack_back;
                cx.notify();
            });
        }
        cx.notify();
    }

    fn click_window(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(last) = message_order(&self.scene, &self.hidden)
            .into_iter()
            .rfind(|(w, _)| *w == id)
        {
            self.cursor = Some(last);
        }
        select_window(&mut self.scene, id);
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
        select_window(&mut self.scene, w);
        if let Some(e) = self.windows.get(&w) {
            e.update(cx, |t, _| {
                t.follow_tail = false;
                t.scroll.scroll_to_item(i);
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
        let zoom = zoom.clamp(0.25, 3.);
        let ratio = zoom / self.camera.zoom;
        let pan = self.camera.pan;
        self.camera.pan = point(at.x - (at.x - pan.x) * ratio, at.y - (at.y - pan.y) * ratio);
        for e in self.windows.values() {
            let s = &e.read(cx).scroll;
            s.set_offset(s.offset() * ratio);
        }
        self.camera.zoom = zoom;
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
        let world = canvas(
            World {
                scene: &self.scene,
                hidden: &self.hidden,
                windows: &self.windows,
                anchors: &self.anchors,
                last: &self.last,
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
        let mut frame = ui::frame((c.x, c.y, c.w, c.h), chrome::notches(c, self.scene.minimap))
            .on_canvas(world)
            .overlay(ui::rail(
                false,
                (self.scene.inbox > 0).then_some(self.scene.inbox),
            ))
            .overlay(chrome::crumb(&self.scene, c))
            .overlay(chrome::bottom_bar(
                chrome::zoom_label(&self.scene, self.camera),
                c,
                on_bar,
            ));
        if self.scene.minimap {
            for e in chrome::minimap(&self.scene, &self.hidden, self.camera, c) {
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
    use crate::scene::Span;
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

    #[test]
    fn message_order_skips_folded_hidden_and_non_thread_windows() {
        let s = fixtures::load("canvas-1").unwrap();
        let all = message_order(&s, &HashSet::new());
        assert_eq!(all.first(), Some(&(1, 0)));
        assert_eq!(all.len(), 7 + 2 + 3);
        let hidden: HashSet<WinId> = [2].into();
        assert!(!message_order(&s, &hidden).iter().any(|(w, _)| *w == 2));
    }
}
