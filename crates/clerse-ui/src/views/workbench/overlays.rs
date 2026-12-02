//! Drawn on top of the canvas: the frame, the menu, help, add project and the splash.

use super::*;

impl Workbench {
    /// The canvas inside the clay frame, with its chrome.
    pub(super) fn canvas_frame(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.anchors.borrow_mut().clear();
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        self.fit_camera(c, cx);
        if self.on_canvas() {
            self.follow(c);
            self.restore_camera();
        }
        self.step_glide(window, cx);
        self.save_camera_later(cx);
        // The dot stream advances once per frame and asks for the next frame only while a dot is
        // lit or its nozzle is still catching up: at rest it costs nothing.
        let now = self.now_ms() / 1e3;
        if self.stream.step(now) {
            window.request_animation_frame();
        }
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
                stream: self.stream.lit(now),
            },
            self.camera,
        );
        let this = cx.entity().downgrade();
        let on_bar = move |a: BarAction, window: &mut Window, cx: &mut App| {
            this.update(cx, |t, cx| match a {
                BarAction::ZoomIn => t.zoom_step(1., window, cx),
                BarAction::ZoomOut => t.zoom_step(-1., window, cx),
                BarAction::ZoomReset => t.zoom_step(0., window, cx),
                BarAction::Focus => t.toggle(Toggle::Focus, cx),
                BarAction::Tidy => t.tidy(window, cx),
                // Section has no behaviour (SPEC §7.7): hover only.
                BarAction::Section => {}
            })
            .ok();
        };
        let focus = self.scene.focus;
        let pop = fit::popouts(c, focus, self.scene.minimap);
        let offline = self.live_ref().is_some_and(|l| !l.model.connected);
        let mut frame = ui::frame((c.x, c.y, c.w, c.h), chrome::notches(c, pop))
            .own_grid()
            .on_canvas(world)
            .on_canvas(self.side_layer(c, &rects, window, cx))
            .overlay({
                let rail = ui::rail(false, (self.scene.inbox > 0).then_some(self.scene.inbox))
                    .disconnected(offline);
                let rail = if self.add_open {
                    let (a, b) = (cx.entity().downgrade(), cx.entity().downgrade());
                    rail.add_drawer(
                        ADD_ROWS.to_vec(),
                        move |i, w, cx| {
                            a.update(cx, |t, cx| t.add_pick(i, w, cx)).ok();
                        },
                        move |_, cx| {
                            b.update(cx, |t, cx| {
                                t.add_open = false;
                                cx.notify();
                            })
                            .ok();
                        },
                    )
                } else {
                    rail
                };
                if self.live_ref().is_some() {
                    let this = cx.entity().downgrade();
                    rail.on_action(move |a, w, cx| {
                        this.update(cx, |t, cx| t.rail(a, w, cx)).ok();
                    })
                } else {
                    rail
                }
            })
            .overlay(chrome::crumb(
                &self.scene,
                c,
                pop.crumb_len,
                {
                    // Live only: the menu's home is where the workspace list lives.
                    self.live_ref().is_some().then(|| {
                        let this = cx.entity().downgrade();
                        let f: chrome::Handler = Rc::new(move |w, cx| {
                            this.update(cx, |t, cx| t.crumb_home(w, cx)).ok();
                        });
                        f
                    })
                },
                self.switcher_handler(cx),
            ))
            .overlay(self.switcher_overlay(c, pop.crumb_len, cx))
            .overlay(self.collection_overlay(cx))
            .overlay(chrome::bottom_bar(
                chrome::zoom_label(&self.scene, self.camera),
                focus,
                c,
                pop,
                on_bar,
            ));
        if pop.minimap {
            let (a, b) = (cx.entity().downgrade(), cx.entity().downgrade());
            let on = chrome::MinimapInput {
                hide: Rc::new(move |_, cx| {
                    a.update(cx, |t, cx| t.toggle(Toggle::Minimap, cx)).ok();
                }),
                press: Rc::new(move |at, w, cx| {
                    b.update(cx, |t, cx| {
                        t.map_drag = true;
                        t.minimap_to(at, w, cx);
                    })
                    .ok();
                }),
            };
            for e in chrome::minimap(&self.scene, &rects, self.camera, c, Some(on)) {
                frame = frame.overlay(e);
            }
        }
        if self.scene.sample_data {
            frame = frame.overlay(chrome::sample_tag());
        }
        frame.into_any_element()
    }

    /// The menu (SPEC §7.3 `tab`), drawn over the canvas, which stays as it was. The scene is
    /// rebuilt from the model on every frame the workbench renders (keys, events, the ticker's
    /// countdown); `set_scene` only notifies when it changed.
    pub(super) fn menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(l) = self.live_ref() else {
            return div().into_any_element();
        };
        let scene = crate::menu_live::scene(&l.model.menu_live(unix_ms()), &l.model.menu);
        let view = match &self.menu_view {
            Some(v) => {
                v.update(cx, |m, cx| m.set_scene(scene, cx));
                v.clone()
            }
            None => {
                let v = cx.new(|_| super::menu::MenuView::live(scene));
                cx.subscribe_in(
                    &v,
                    window,
                    |t, _, c: &crate::menu_live::Click, window, cx| {
                        t.menu_click(c.clone(), window, cx)
                    },
                )
                .detach();
                self.menu_view = Some(v.clone());
                v
            }
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            // Clicks and the wheel stop here, not on the canvas windows underneath.
            .occlude()
            .child(view)
            .into_any_element()
    }

    /// ctrl-n: one field over the dimmed canvas (misc-5's palette input).
    pub(super) fn add_project_overlay(&self, h: f32) -> AnyElement {
        centred(
            h,
            ui::palette_panel(620.)
                .child(ui::palette_input_row(
                    Icon::FolderOpen,
                    "Add a workspace",
                    self.path_input.clone(),
                ))
                .child(ui::palette_footer(&[("↵", "add"), ("esc", "cancel")])),
            140.,
        )
    }

    /// ?: the keys (SPEC §7.3) on a plain sheet.
    pub(super) fn help_overlay(h: f32) -> AnyElement {
        let rows: &[(&str, &[(&str, &str)])] = &[
            (
                "Thread",
                &[
                    ("j k", "next / previous message"),
                    ("g g", "first message"),
                    ("G", "last message"),
                    ("↵ i", "write in the composer"),
                    ("↑ ↓", "sent messages, while writing"),
                    ("esc", "back to the canvas"),
                    ("b", "branch from the selected message"),
                    ("[ ]", "previous / next chat"),
                    ("u", "undo (ctrl r redo)"),
                    ("a", "collection panel"),
                    ("B", "btw: ask on the side"),
                    ("ctrl b", "btw history"),
                    ("X", "hide / show all children"),
                    ("ctrl c", "cancel the running turn"),
                ],
            ),
            (
                "Request card",
                &[
                    ("y", "allow once"),
                    ("a", "always allow this tool"),
                    ("n", "deny"),
                    ("d", "defer"),
                ],
            ),
            (
                "Canvas",
                &[
                    ("h l", "pan (arrows too)"),
                    ("+ - 0", "zoom in / out / reset"),
                    ("o", "open / close attachments"),
                    ("p", "park the window"),
                    ("m", "minimap"),
                    ("z", "focus stage"),
                ],
            ),
            (
                "Workspaces",
                &[
                    ("ctrl n", "add a workspace"),
                    ("?", "this sheet (any key closes)"),
                ],
            ),
        ];
        let mut panel = ui::palette_panel(460.).pb(u(12.));
        for (label, keys) in rows {
            panel = panel.child(ui::sheet_label(label));
            for (k, what) in keys.iter() {
                panel = panel.child(ui::help_row(k, what));
            }
        }
        // The composer's mode tag is one letter; the app has no tooltips, so the words are here.
        panel = panel.child(ui::sheet_label("Mode tag: N normal · I insert · R request"));
        centred(h, panel, 90.)
    }

    /// The launch screen: the brick mark centred on the canvas colour over the whole window,
    /// "Connecting to the daemon" under it until the first connection. It fades out onto Home.
    /// While it shows, clicks stop on it.
    pub(super) fn splash_overlay(&mut self, window: &mut Window) -> Option<AnyElement> {
        let connected = self.live_ref().is_some_and(|l| l.model.connected);
        let phase = self
            .splash
            .as_mut()?
            .phase(std::time::Instant::now(), connected);
        if phase == SplashPhase::Gone {
            self.splash = None;
            return None;
        }
        // The mark moves in every phase: the launch, then it hovers with the eye turning while
        // the daemon is not up, and keeps moving as it fades. With motion off it rests and no
        // frame is requested (the launch and the fade take no time then).
        let moving = !motion::disabled();
        if moving {
            window.request_animation_frame();
        }
        let pose = self
            .splash
            .as_ref()
            .filter(|_| moving)
            .map(|s| mark::launch_pose(s.seconds(std::time::Instant::now())));
        let m = mark(u(96.)).pose(pose);
        let el =
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(color(CANVAS))
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(u(20.))
                .child(m)
                // The line keeps its height when it empties, so the mark never jumps.
                .child(
                    div().h(u(18.)).children((!connected).then(|| {
                        ui::text(TYPE_LABEL, TEXT_HINT).child("Connecting to the daemon")
                    })),
                );
        Some(match phase {
            SplashPhase::Leaving => motion::animate(
                el,
                "splash-out",
                motion::dur(motion::SPLASH_OUT_MS),
                |d, t| d.opacity(1. - t),
            ),
            _ => el.into_any_element(),
        })
    }
}

/// Scrim plus `panel` centred horizontally, `top` design px from the top of a 1000 px window
/// (less in a shorter one); a panel taller than the rest of the window scrolls (`fit::sheet_top`).
pub(super) fn centred(h: f32, panel: gpui::Div, top: f32) -> AnyElement {
    let (top, max_h) = fit::sheet_top(h, top);
    ui::scrim()
        .flex()
        .flex_col()
        .items_center()
        .pt(u(top))
        .child(panel.id("modal-sheet").max_h(u(max_h)).overflow_y_scroll())
        .into_any_element()
}
