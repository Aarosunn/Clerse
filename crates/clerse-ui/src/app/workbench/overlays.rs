use super::*;
use crate::canvas::see_all::Drawn;

const NOTICE_W: f32 = 620.;

impl Workbench {
    pub(crate) fn canvas_frame(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        self.fit_camera(c, window, cx);
        self.expand_opened(c, cx);
        self.sides_opened(cx);
        if self.on_canvas() {
            self.follow(c);
            self.keep_all_in_view(c, window, cx);
            self.fit_section(c, cx);
            self.restore_camera(c);
            self.fit_chat_gone_to(c, cx);
            if self.live_ref().is_some_and(|l| l.dirty) {
                window.request_animation_frame();
            }
        }
        self.step_glide(window, cx);
        if self.glide.is_some() {
            self.key_pan.cancel();
        } else if !gpui::motion_held()
            && let Some((pan, running)) = self
                .key_pan
                .step((self.camera.pan.x, self.camera.pan.y), motion::disabled())
        {
            self.camera.pan = point(pan.0, pan.1);
            if running {
                window.request_animation_frame();
            }
        }
        self.pin_expanded(c, cx);
        self.save_camera_later(cx);
        let seconds = self.now_ms() / 1e3;
        if self.stream.step(seconds) {
            window.request_animation_frame();
        }
        let lit = self.stream.lit(seconds);
        let shown = self.motion.show(
            &self.scene,
            drawn_rects(&self.scene, &self.hidden),
            self.now_ms(),
            glide_ms,
        );
        self.sections_move = shown.moving;
        if shown.moving {
            window.request_animation_frame();
        }
        let (now, stage) = (
            self.now_ms(),
            if self.scene.focus {
                clerse_theme::tokens::STAGE_OPACITY
            } else {
                1.
            },
        );
        let fade = motion::STAGE_FADE.dur();
        self.stage_fade.head_for(stage, now, fade, motion::ease_css);
        if self.stage_fade.running(now) {
            window.request_animation_frame();
        }
        let on_section: crate::canvas::paint::SectionPress = {
            let this = cx.entity().downgrade();
            Rc::new(move |id, hit, e, w, cx| {
                this.update(cx, |t, cx| t.section_event(id, hit, e, w, cx))
                    .ok();
            })
        };
        let views = self.views_parts(cx);
        let (hand, mark) = self.carry_frame(&shown, window, cx);
        self.tab_places.borrow_mut().clear();
        let (side_layer, beside) = self.side_layer(c, &shown.rects, window, cx);
        self.stands_beside(&beside, window);
        let cam = self.drawn_camera();
        let scene = self.world_scene();
        let moving = self.glide.is_some()
            || self.key_pan.active()
            || shown.moving
            || self.stage_fade.running(now)
            || self.windows.values().any(|w| w.read(cx).in_hold());
        let in_box = self.input.read(cx).focus.is_focused(window);
        let typing = self.composer_win.filter(|_| in_box);
        let box_with_keys = self.input_win.filter(|_| in_box);
        super::super::ui_map::scene(&self.scene, &self.view(), cam, moving, typing);
        let world = canvas(
            World {
                scene: &scene,
                windows: &self.windows,
                rects: &shown.rects,
                look: &shown.look,
                frames: &shown.frames,
                fades: &shown.fades,
                leaving: &shown.leaving,
                front: shown.front,
                loose: self.motion.loose(),
                tiles: &shown.views,
                flying: &shown.flying,
                screen: c,
                stream: lit,
                stage: self.stage_fade.value(self.now_ms()),
                on_section,
                views,
                hand,
                mark,
                renamed_in: self.renamed_in(),
                box_with_keys: box_with_keys.map(|win| (win, self.input.clone())),
                glyphs: self.picture_zoom(),
                held_titles: self.held_titles(cx),
                beside: &beside,
            },
            cam,
            cx,
        );
        let names = self.far_names(
            &Drawn {
                canvas: c,
                camera: cam,
                frames: &shown.frames,
                fades: &shown.fades,
                stage: self.stage_fade.value(self.now_ms()),
            },
            cx,
        );
        let zoom_capture = {
            let this = cx.entity().downgrade();
            let popup = self.parts.rail_popup.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let inside = move |p: Point<Pixels>| {
                        let (x, y) = (f32::from(p.x), f32::from(p.y));
                        let canvas = c.x <= x && x < c.x + c.w && c.y <= y && y < c.y + c.h;
                        canvas && !popup.get().is_some_and(|b| b.contains(&p))
                    };
                    let (wheel, inside_pinch) = (this.clone(), inside.clone());
                    window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Capture || !inside(e.position) {
                            return;
                        }
                        let zoomed = wheel.update(cx, |t, cx| t.wheel_zoom(e, cx));
                        if zoomed.unwrap_or(false) {
                            cx.stop_propagation();
                        }
                    });
                    let pinch = this;
                    window.on_mouse_event(move |e: &gpui::PinchEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Capture || !inside_pinch(e.position) {
                            return;
                        }
                        let zoomed = pinch.update(cx, |t, cx| t.pinch_zoom(e, cx));
                        if zoomed.unwrap_or(false) {
                            cx.stop_propagation();
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        };
        let pop = fit::popouts(c, self.scene.map_ask());
        let offline = self.live_ref().is_some_and(|l| l.model.is_away());
        let mut frame = ui::frame((c.x, c.y, c.w, c.h), chrome::notches(c, pop))
            .frame_grid(
                (
                    cam.pan.x + crate::canvas::paint::GRID_PHASE.0 * cam.zoom,
                    cam.pan.y + crate::canvas::paint::GRID_PHASE.1 * cam.zoom,
                ),
                cam.zoom,
            )
            .on_canvas(world);
        if let Some(names) = names {
            frame = frame.on_canvas(names);
        }
        let frame = frame.on_canvas(zoom_capture).on_canvas(side_layer);
        let live = self.live_ref().is_some();
        let drawer = match (self.add_open, self.add_leaving) {
            (true, _) => chrome::Drawer::Open,
            (_, true) => chrome::Drawer::Leaving,
            _ => chrome::Drawer::Closed,
        };
        let rail = chrome::RailShows {
            inbox: self.scene.inbox,
            offline,
            logo_turn: self.logo_turn,
            drawer,
            chats: self.scene.numbers.clone(),
            popup_at: self.parts.rail_popup.clone(),
            covered: self.view() == View::Menu,
            live,
        };
        let frame = frame.overlay(self.parts.rail.show(rail, chrome::rail, cx));
        let crumb = chrome::CrumbShows {
            title: self.crumb_title(window, cx),
            texts: [0, 1, 2].map(|i| chrome::crumb_text(&self.scene, i)),
            canvas: c,
            len: pop.crumb_len,
            switcher_open: self.switcher.is_some(),
            live,
        };
        let renamed = (self.renaming.as_ref()).filter(|f| f.at == FieldAt::Crumb);
        let crumb = match renamed.map(|f| f.field("crumb-rename", cx)) {
            Some(field) => chrome::crumb(&crumb, Some(field), &cx.entity().downgrade()),
            None => (self.parts.crumb).show(crumb, |c, on, _, _| chrome::crumb(c, None, on), cx),
        };
        (self.parts.percent).set(chrome::zoom_label(&self.scene, self.camera));
        let bar = chrome::BarShows {
            percent: self.parts.percent.clone(),
            focus: self.scene.focus,
            canvas: c,
            len: pop.bar_len,
        };
        let mut frame = (frame.overlay(crumb))
            .overlay(self.switcher_overlay(c, cx))
            .overlay(self.parts.bar.show(bar, chrome::bottom_bar, cx));
        if pop.minimap != fit::MapFit::None {
            let open = match pop.minimap {
                fit::MapFit::Open { w } => Some(w),
                _ => None,
            };
            let head = chrome::MapHeadShows {
                corner: (c.x + c.w, c.y + c.h),
                open,
                flips: open.is_some() || !self.scene.minimap,
                see_all: (!self.scene.numbers.is_empty()).then(|| self.sees_all()),
            };
            frame = frame.overlay(self.parts.map_head.show(head, chrome::map_head, cx));
            if let Some(w) = open {
                let (rects, on) = (&shown.rects, cx.entity().downgrade());
                let held = self.map_drag;
                frame = frame.overlay(chrome::minimap(&self.scene, rects, cam, c, w, held, on));
            }
        }
        if self.scene.sample_data {
            let sample = self
                .parts
                .sample
                .show((), |_, _, _, _| chrome::sample_tag(), cx);
            frame = frame.overlay(sample);
        }
        if let Some(notice) = self.no_daemon_notice(c, cx) {
            frame = frame.overlay(notice);
        }
        frame.into_any_element()
    }

    pub(crate) fn no_daemon_notice(&self, c: Rect, cx: &mut Context<Self>) -> Option<AnyElement> {
        let model = &self.live_ref()?.model;
        let no = model.unreachable()?;
        let button = no.offers().map(|offer| {
            let press = cx.listener(move |t, _: &gpui::ClickEvent, w, cx| {
                t.with_live(w, cx, |l| {
                    l.model
                        .perform(crate::hub::live::Action::RestartDaemon(offer));
                });
            });
            let button = ui::button(offer.label())
                .icon(Icon::RotateCw)
                .icon_size(14.)
                .on_click(("canvas-restart", offer as usize), press);
            let named = div().debug_selector(|| "canvas-restart".into());
            named.child(button).into_any_element()
        });
        let (title, why) = (no.title(), no.why());
        let empty = model.project.is_none();
        let words = match empty {
            true => ui::hub_empty(title, Some(&why), button),
            false => ui::hub_notice(title, Some(&why), button)
                .bg(color(clerse_theme::tokens::WINDOW))
                .occlude(),
        };
        let place = div().absolute().flex();
        let (place, words) = match empty {
            true => (
                (place.top_0().left_0().size_full())
                    .items_center()
                    .justify_center(),
                words.max_w(u(NOTICE_W)),
            ),
            false => {
                let r = fit::notice_room(c, NOTICE_W);
                let place = place.left(px(r.x)).top(px(r.y)).w(px(r.w)).h(px(r.h));
                (place.items_end(), words)
            }
        };
        let named = words.debug_selector(|| "canvas-no-daemon".into());
        Some(place.child(named).into_any_element())
    }

    pub(crate) fn menu_layer(
        &mut self,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let now = self.now_ms();
        let fresh = shown.then(|| self.menu(window, cx));
        let view = self.menu_view.clone();
        if shown && view.as_ref().is_some_and(|v| v.read(cx).bare()) {
            self.menu_fade = motion::Tween::at_rest(1.);
        } else if shown {
            self.menu_fade.go(1., now, motion::HUB_IN);
        } else {
            self.menu_fade.go(0., now, motion::HUB_OUT);
        }
        let moving = self.menu_fade.running(now);
        if moving {
            window.request_animation_frame();
        }
        if !shown && !moving {
            if let Some(v) = view {
                v.update(cx, |m, _| m.leave());
            }
            return None;
        }
        let layer = match fresh {
            Some(menu) => menu,
            None => div().size_full().child(view?).into_any_element(),
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .opacity(self.menu_fade.value(now))
                .child(layer)
                .into_any_element(),
        )
    }

    pub(crate) fn menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(l) = self.live_ref() else {
            return div().into_any_element();
        };
        let scene = crate::hub::live::scene(&l.model.menu_live(l.model.unix_ms()), &l.model.menu);
        let view = match &self.menu_view {
            Some(v) => {
                v.update(cx, |m, cx| m.set_scene(scene, cx));
                v.clone()
            }
            None => {
                let v = cx.new(|_| crate::hub::view::MenuView::new(scene));
                cx.subscribe_in(
                    &v,
                    window,
                    |t, _, c: &crate::hub::live::Click, window, cx| {
                        t.menu_click(c.clone(), window, cx);
                    },
                )
                .detach();
                self.menu_view = Some(v.clone());
                v
            }
        };
        div().size_full().occlude().child(view).into_any_element()
    }

    pub(crate) fn add_project_overlay(&self, h: f32, cx: &mut Context<Self>) -> AnyElement {
        centred(
            h,
            ui::palette_panel(620.)
                .child(ui::palette_input_row(
                    Icon::FolderOpen,
                    "Add a workspace",
                    self.path_input.clone(),
                ))
                .children(self.far_folder_rows(cx))
                .child(ui::palette_footer(&[("↵", "add"), ("esc", "cancel")])),
            140.,
        )
    }

    pub(crate) fn shell_ask_overlay(&self, h: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.live_ref()?.model.shell_ask.as_ref()?.shells.len();
        let (runs, them) = match n {
            1 => ("1 command still runs".to_string(), "it"),
            n => (format!("{n} commands still run"), "them"),
        };
        let question = format!(
            "{runs} in the background of this branch. Deleting the branch does not stop {them}; \
             Settings, Daemon lists every running command."
        );
        let answer = |id, label: String, a: ShellAnswer| {
            let click = cx.listener(move |t, _: &gpui::ClickEvent, _, cx| t.answer_shells(a, cx));
            (ui::question_answer(id, label).on_click(click)).into_any_element()
        };
        let stop = format!("Stop {them} and delete the branch");
        let leave = format!("Delete the branch, leave {them} running");
        let answers = vec![
            answer("shells-stop", stop, ShellAnswer::Stop),
            answer("shells-leave", leave, ShellAnswer::Leave),
            answer(
                "shells-cancel",
                "Keep the branch".into(),
                ShellAnswer::Cancel,
            ),
        ];
        let sheet = centred(h, ui::question_sheet(question, answers), 140.);
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .child(sheet)
                .into_any_element(),
        )
    }

    pub(crate) fn answer_shells(&mut self, a: ShellAnswer, cx: &mut Context<Self>) {
        self.send_from_model(cx, |m| m.answer_shells(a));
    }

    pub(crate) fn help_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity().downgrade();
        let sheet = crate::hub::view::keys_sheet_element(
            &canvas_keys(),
            ui::KeysGrid::CANVAS,
            move |_, cx| {
                me.update(cx, super::Workbench::close_help).ok();
            },
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(u(KEYS_CANVAS_BOTTOM))
            .child(sheet)
            .into_any_element()
    }

    pub(crate) fn close_help(&mut self, cx: &mut Context<Self>) {
        self.keys_fixture = false;
        if let Some(l) = self.live_mut() {
            l.model.help = false;
            cx.notify();
        }
    }

    pub(crate) fn splash_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let loaded = self.live_ref().is_some_and(|l| l.model.ready());
        let now = cx.background_executor().now();
        let splash = self.splash.as_mut()?;
        if motion::disabled() {
            splash.still();
        }
        let phase = splash.phase(now, loaded);
        if phase == SplashPhase::Gone {
            self.splash = None;
            self.splash_keys = None;
            return None;
        }
        let moving = !motion::disabled();
        if moving {
            window.request_animation_frame();
        }
        let late = match splash.until_late(now) {
            Some(left) if !moving => {
                self.splash_redraw.after(left, window, cx);
                false
            }
            left => left.is_none(),
        };
        let m = mark(u(190.)).pose(splash.pose(now));
        let skippable = splash.skippable(now);
        let says = ui::text(TYPE_LABEL, TEXT_HINT).child("Connecting to the daemon");
        let el = div()
            .id("splash")
            .debug_selector(|| if skippable { "splash" } else { "splash-busy" }.into())
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(color(SPLASH_BG))
            .occlude()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|t, _, _, cx| {
                    t.skip_splash(cx);
                }),
            )
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(u(10.))
            .child(m)
            .child(div().h(u(18.)).when(late, |line| {
                line.child(motion::play(
                    says.debug_selector(|| "splash-says".into()),
                    "splash-says",
                    motion::TURN_TIME,
                    gpui::Styled::opacity,
                ))
            }));
        Some(match phase {
            SplashPhase::Leaving => motion::play(el, "splash-out", motion::SPLASH_OUT, |d, e| {
                d.opacity(1. - e)
            }),
            _ => el.into_any_element(),
        })
    }

    pub(crate) fn skip_splash(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.splash.as_mut() else {
            return;
        };
        cx.stop_propagation();
        if s.skip(cx.background_executor().now()) {
            cx.notify();
        }
    }
}

pub(crate) fn centred(h: f32, panel: gpui::Div, top: f32) -> AnyElement {
    let (top, max_h) = fit::sheet_top(h, top);
    ui::scrim()
        .flex()
        .flex_col()
        .items_center()
        .pt(u(top))
        .child(panel.id("modal-sheet").max_h(u(max_h)).overflow_y_scroll())
        .into_any_element()
}

pub(crate) fn canvas_keys() -> crate::hub::model::KeysSheet {
    use crate::hub::model::{KeyGroup, KeysSheet};
    let group = |title: &str, rows: &[(&str, &str)]| KeyGroup {
        title: title.to_string(),
        rows: rows
            .iter()
            .map(|(k, d)| (k.to_string(), d.to_string()))
            .collect(),
    };
    KeysSheet {
        title: "Keys: canvas".to_string(),
        groups: vec![
            group(
                "An agent asks",
                &[
                    ("y a n d", "Answer a permission card"),
                    ("r", "Reply to a permission card"),
                    ("1-9", "Answer its question"),
                    ("ctrl c", "Stop the running turn"),
                    ("ctrl m", "Model and effort"),
                ],
            ),
            group(
                "Text box",
                &[
                    ("\u{21b5}", "Send"),
                    ("shift \u{21b5}", "New line"),
                    ("/", "Commands"),
                    (
                        "\u{2191} \u{2193}",
                        "Earlier messages, or edit the queued one",
                    ),
                    ("ctrl shift m", "Text to math, or back"),
                ],
            ),
            group(
                "Canvas",
                &[
                    ("shift hjkl", "Pan left, down, up, right"),
                    ("space drag", "Pan with the mouse"),
                    ("shift drag", "Pan over windows too"),
                    ("ctrl scroll", "Zoom"),
                ],
            ),
            group(
                "Everywhere",
                &[
                    ("u", "Undo"),
                    ("ctrl r", "Redo"),
                    ("esc", "Close"),
                    ("?", "Show or hide these keys"),
                ],
            ),
        ],
    }
}
