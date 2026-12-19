//! Drawing a window: the frame, its tab strip, and the Render impl.

use super::*;

impl Render for ThreadWindow {
    /// A window fades in when it appears (a new branch, an attachment opened with `o`) and when a
    /// parked tab unfolds (the key includes `folded`, so the flip restarts it). Closing is
    /// instant. Opacity only: a rise would move the line anchors under the lines.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let key = format!("appear-{}-{}", self.win.id, self.win.folded);
        let rest = if self.win.dimmed { DIM_OPACITY } else { 1. };
        let el = self.draw(window, cx);
        clerse_theme::motion::animate(
            el,
            gpui::ElementId::Name(key.into()),
            clerse_theme::motion::base(),
            move |d, t| d.opacity(rest * t),
        )
    }
}

impl ThreadWindow {
    pub(super) fn draw(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        // Rendered inside the canvas zoom scope; the window's own scale applies below.
        self.ensure_note(window, cx);
        self.ensure_about(cx);
        if self.me.is_none() {
            self.me = Some(cx.entity().downgrade());
        }
        self.ensure_step_input(window, cx);
        let zoom = scale_of(window);
        let lod = self.lod(zoom);
        let id = self.win.id;
        let k = zoom * self.win.scale;
        let keys = match &self.win.body {
            Body::Thread { items, .. } => item_keys(items, &self.nodes),
            _ => vec![],
        };
        // A changed item list (tool lines folded) invalidates the index-keyed spacer heights too.
        self.measure_all = self.laid_out_zoom != k || self.keys != keys;
        if self.measure_all || self.follow_tail {
            self.scroll_target = None;
        }
        self.laid_out_zoom = k;
        if self.settled.is_none() {
            self.settled = Some(keys.iter().copied().collect());
        }
        self.keys = keys;

        // Follow the tail: applied during this frame's layout, so no frame lags behind.
        if self.follow_tail {
            self.scroll.scroll_to_bottom();
        }
        let max = self.scroll.max_offset().height;

        if !cx.has_active_drag() && self.dropping {
            self.dropping = false;
        }
        let is_thread = self.win.kind == WinKind::Thread && !self.win.folded;
        let outer = div()
            .id(("win", id as usize))
            .debug_selector(move || format!("win-{id}"))
            .size_full()
            .relative()
            .when(self.win.dimmed, |d| d.opacity(DIM_OPACITY))
            .when(is_thread, |d| {
                d.on_drag_move::<gpui::ExternalPaths>(cx.listener(
                    |t, e: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                        let over = e.bounds.contains(&e.event.position);
                        if t.dropping != over {
                            t.dropping = over;
                            cx.notify();
                        }
                    },
                ))
                .on_drop::<gpui::ExternalPaths>(cx.listener(
                    move |t, p: &gpui::ExternalPaths, w, cx| {
                        t.dropping = false;
                        cx.stop_propagation();
                        (t.on_event)(WinEvent::DropFiles(id, p.paths().to_vec()), w, cx);
                        cx.notify();
                    },
                ))
            })
            // Wheel over a window scrolls only its body: the scroll div does not stop
            // propagation (gpui div.rs:2417), so stop it here, above the body. The body has
            // already scrolled (bubble phase), so back at the bottom re-arms follow-tail.
            .on_scroll_wheel(cx.listener(|t, _, _, cx| {
                let max = t.scroll.max_offset().height;
                t.follow_tail = near_end(t.scroll.offset().y, max, px(FOLLOW_SLACK));
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, self.emit_down(WinEvent::Select(id)));

        // The window's content scale nests inside the canvas zoom (rem override).
        let scaled = |e: AnyElement| -> AnyElement {
            if self.win.scale == 1. {
                e
            } else {
                ZoomScope {
                    scale: self.win.scale,
                    child: Some(e),
                }
                .into_any_element()
            }
        };
        let w = &self.win;
        if w.folded && w.kind != WinKind::Thread {
            // A minimised pinned file: its tab and restore; the tab restores too.
            let word = tab_meta(w).unwrap_or_default();
            let row = ui::minimised_view(
                lead(w),
                &w.title,
                &word,
                std::rc::Rc::new(self.emit_click(WinEvent::Minimise(id))),
                None,
            );
            return outer.child(scaled(row.into_any_element()));
        }
        if w.folded {
            // A parked tab: a click unparks it (p).
            let word = tab_meta(w).unwrap_or_default();
            let tab = match pill(&w.status) {
                Some(p) => ui::folded_pill(&w.title, &word, p),
                None => ui::folded(lead(w), &w.title, &word),
            }
            .id("folded")
            .group(ui::TAB_GROUP)
            .cursor_pointer()
            .on_click(self.emit_click(WinEvent::Park(id)));
            return outer.child(scaled(tab.into_any_element()));
        }
        let body = if self.dropping && w.kind == WinKind::Thread {
            div()
                .size_full()
                .relative()
                .child(self.body(lod))
                .child(ui::drop_overlay())
                .into_any_element()
        } else {
            self.body(lod)
        };

        if !self.stack_back.is_empty() {
            let tab = |w: &Win| StackTab {
                lead: lead(w),
                title: w.title.clone().into(),
                meta: tab_meta(w).map(Into::into),
                pill: pill(&w.status),
            };
            let mut tabs: Vec<StackTab> = self.stack_back.iter().map(|b| tab(b)).collect();
            tabs.push(tab(w));
            // Tab i selects that member; the front's controls park it / focus it.
            let ids: Vec<WinId> = self.stack_back.iter().map(|b| b.id).chain([id]).collect();
            let on = self.on_event.clone();
            // The stack's front body is absolutely placed without a bottom, so give its content
            // the height left under the tabs.
            let top = self.stack_back.first().map_or(w.rect.y, |b| b.rect.y);
            let left = (w.rect.y + w.rect.h - top) / w.scale
                - TAB_STACK
                - STACK_STEP * self.stack_back.len() as f32;
            let stack = ui::tab_stack(tabs)
                .on_tab(move |i, _, w, cx| {
                    if let Some(&s) = ids.get(i) {
                        on(WinEvent::Select(s), w, cx);
                    }
                })
                .on_controls(
                    self.emit_click(WinEvent::Park(id)),
                    self.emit_click(WinEvent::Focus(id)),
                )
                .child(div().h(u(left.max(0.))).child(body));
            return outer.child(scaled(stack.into_any_element()));
        }

        let tab_h = if self.selected {
            TAB_SELECTED
        } else {
            TAB_WINDOW
        };
        // A chat's arrows put it in full screen and back (C12); a branch has no such control in
        // the artifact, so its glyph keeps the focus stage.
        let arrows = if w.chat {
            WinEvent::Expand(id)
        } else {
            WinEvent::Focus(id)
        };
        let mut frame = ui::window_frame(self.selected, w.title.clone())
            .id(("frame", id as usize))
            .expanded(self.expanded.is_some())
            .tile(self.tile)
            .clay(w.clay)
            .on_minimize(self.emit_click(WinEvent::Park(id)))
            .on_maximize(self.emit_click(arrows))
            // A double click on the tab = z (the first click already selected the window).
            .on_tab_click({
                let on = self.on_event.clone();
                move |e: &ClickEvent, w, cx| {
                    if e.click_count() == 2 {
                        on(WinEvent::Focus(id), w, cx);
                    }
                }
            });
        // A real chat or branch (not the empty project's "New chat") can go: x closes a chat
        // only when 2+ chats are open (M7); the bin deletes a branch.
        if w.kind == WinKind::Thread
            && id != crate::derive::EMPTY_WIN
            && (!w.chat || self.can_close_chat)
        {
            let glyph = if w.chat { Icon::X } else { Icon::Trash2 };
            frame = frame.on_close(glyph, self.emit_click(WinEvent::Close(id)));
        }
        if crate::app::rename::can_rename(w) {
            let on = self.on_event.clone();
            frame = frame.on_title_double_click(move |_, w, cx| on(WinEvent::Rename(id), w, cx));
        }
        if let Some(input) = &self.rename {
            let field = div()
                .w_full()
                .debug_selector(move || format!("rename-{id}"))
                .child(input.clone());
            frame = frame.title_field(field, crate::app::rename::field_width(&w.title));
        }
        if let Some(i) = kind_icon(w.kind) {
            frame = frame.icon(i);
        }
        if crate::viewer::view_of_win(id).is_some() {
            // A loose card (in no section) has its chain and x only (V11).
            frame = frame
                .loose(w.section.is_none())
                .chain(w.linked)
                .on_close(Icon::X, self.emit_click(WinEvent::Close(id)));
        }
        if w.kind != WinKind::Thread {
            let on = self.on_event.clone();
            let tiled = crate::viewer::view_of_win(id).is_some() && w.section.is_some();
            frame = frame
                .viewer()
                .picked(w.picked)
                .on_minimize(self.emit_click(WinEvent::Minimise(id)))
                .on_head_down(move |e, w, cx| {
                    cx.stop_propagation();
                    on(WinEvent::Grab(id, e.position, e.click_count), w, cx)
                });
            // A tiled card's arrows (and a double-click on its head, V27) fill the Views window.
            if tiled {
                frame = frame.on_maximize(self.emit_click(WinEvent::CardMax(id)));
            }
        }
        // A chat or branch moves by its head (C8): the press selects it and starts the move.
        // A chat's folder tab moves it within its section (C35).
        if crate::canvas::drag::movable(w) {
            let on = self.on_event.clone();
            frame = frame.on_head_down(move |e, w, cx| {
                cx.stop_propagation();
                on(WinEvent::Select(id), w, cx);
                on(
                    WinEvent::Hold(id, clerse_theme::components::HitZone::Head, e.position),
                    w,
                    cx,
                )
            });
            if w.chat {
                let on = self.on_event.clone();
                frame = frame.on_tab_down(move |e, w, cx| {
                    cx.stop_propagation();
                    on(WinEvent::Select(id), w, cx);
                    on(WinEvent::TabHold(id, e.position), w, cx)
                });
            }
        }
        if let Some(mode) = w.mode.filter(|_| w.kind == WinKind::Thread) {
            frame = frame.mode_pill(
                crate::chat::mode::pill(mode),
                self.emit_ring(WinEvent::Mode(id)),
            );
        }
        if let Some(tip) = &self.branch_from {
            frame = frame.branch_point(tip.clone(), self.emit_click(WinEvent::BranchPoint(id)));
        }
        if let Some(m) = tab_meta(w) {
            frame = frame.meta(m);
        }
        if let Some(p) = pill(&w.status) {
            frame = frame.pill(p);
        }
        if let Some(t) = &w.turn_time {
            frame = frame.time(t.clone());
        }
        // Scrollbar thumb from the scroll handle (one frame late; fine for a thumb), as fractions
        // of the body under the tab: the scroll viewport's share of it, inset 6 px at each end.
        let b = f32::from(self.scroll.bounds().size.height);
        let rect = self.rect();
        let body_px = rect.h * zoom - tab_h * k;
        if max > px(0.) && b > 0. && body_px > 0. {
            let content = b + f32::from(max);
            let inset = 6. * k / body_px;
            let r = (b / body_px - 2. * inset).max(0.);
            let off = -f32::from(self.scroll.offset().y);
            frame = frame.scrolled(inset + r * off / content, r * b / content);
        }
        let body = if w.kind == WinKind::Thread {
            body
        } else {
            // An image or empty card takes a dropped file in place of what it shows (V20).
            let takes = matches!(w.body, Body::Image { .. } | Body::Blank { .. });
            let on = self.on_event.clone();
            div()
                .size_full()
                .bg(color(VIEWER_SURFACE))
                .child(body)
                .when(takes, |d| {
                    d.on_drop(move |p: &gpui::ExternalPaths, w, cx| {
                        on(WinEvent::DropFiles(id, p.paths().to_vec()), w, cx)
                    })
                })
                .into_any_element()
        };
        // A free View's resize handles over its frame (their strips reach 5 px past the edges). A
        // press starts a resize, a double-click resets. Tiles have none: their section's edges and
        // gutters size them.
        let handles = crate::canvas::resize::resizable(w).then(|| {
            let on = self.on_event.clone();
            ui::resize_handles(
                &ui::HandleSpec::VIEW,
                rect.w,
                rect.h,
                move |zone, e, w, cx| {
                    on(WinEvent::Select(id), w, cx);
                    if e.click_count == 2 {
                        on(WinEvent::ResetSize(id), w, cx)
                    } else {
                        on(WinEvent::Hold(id, zone, e.position), w, cx)
                    }
                },
            )
            .into_iter()
            .map(move |(z, h)| h.debug_selector(move || format!("resize-{id}-{z:?}")))
        });
        outer
            .child(scaled(frame.child(body).into_any_element()))
            .children(handles.into_iter().flatten())
            .children(self.agents())
    }
}
