//! Drawing a window: the frame, its tab strip, and the Render impl.

use super::*;
use clerse_theme::motion::{self, Entry};

impl Render for ThreadWindow {
    /// A window comes in once, the way its kind does ([`motion::Entry`]); folding or unfolding
    /// fades it in again. Closing is instant. Going into or out of the focus stage fades the
    /// windows outside it.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = clerse_theme::components::now_ms();
        let folded = self.win.folded;
        let entry = match (self.win.kind, self.win.chat) {
            (WinKind::Thread, true) => Entry::Fade,
            (WinKind::Thread, false) => Entry::Branch,
            _ => Entry::Card,
        };
        match self.entered {
            None => self.entered = Some((folded, entry, now)),
            Some((was, ..)) if was != folded => {
                self.entered = Some((folded, Entry::Fade, now));
            }
            _ => {}
        }
        let (_, entry, since) = self.entered.unwrap_or((folded, entry, now));
        let ms = motion::dur(entry.ms()).as_secs_f64() * 1000.;
        let t = if ms > 0. {
            ((now - since) / ms).min(1.) as f32
        } else {
            1.
        };
        let staged = self.staged || self.stage.target() == STAGE_OPACITY;
        let fade = motion::dur(if staged { motion::STAGE_FADE_MS } else { 0 });
        let rest = self.rest_opacity();
        self.stage.head_for(rest, now, fade, motion::ease_css);
        // A card's flash runs for as long as its class would; a branch's until it has faded.
        if self.lit.is_some_and(|_| self.lit_strength(now) <= 0.) {
            self.lit = None;
        }
        if t < 1. || self.stage.running(now) || self.lit.is_some() {
            window.request_animation_frame();
        }
        let (opacity, x, y) = entry.at(t);
        let shown = self.stage.value(now) * opacity;
        self.draw(window, cx)
            .opacity(shown)
            .when(t < 1., |d| d.left(u(x)).top(u(y)))
    }
}

impl ThreadWindow {
    /// Bring `keys` up to the window and node ids now shown.
    fn refresh_keys(&mut self) {
        let same = (self.keys_of.as_ref())
            .is_some_and(|(w, nodes)| Rc::ptr_eq(w, &self.win) && *nodes == self.key_nodes());
        if same {
            return;
        }
        self.keys = match &self.win.body {
            Body::Thread { items, .. } => item_keys(items, self.key_nodes()),
            _ => vec![],
        };
        self.keys_of = Some((self.win.clone(), self.key_nodes().to_vec()));
        self.hover.retain(&self.keys);
        if self.keys.is_empty()
            && let Some(s) = &mut self.settled
        {
            s.clear();
        }
    }

    /// How strongly the window is drawn: faint outside the focus stage's window, half while its
    /// chat is dragged by the tab.
    pub(super) fn rest_opacity(&self) -> f32 {
        match (self.win.dimmed, self.staged) {
            (false, _) => 1.,
            (true, true) => STAGE_OPACITY,
            (true, false) => DIM_OPACITY,
        }
    }

    /// Light the window after a jump to it; a jump while it is lit starts over.
    pub(crate) fn light(&mut self, hold_ms: u64) {
        self.lit = Some((clerse_theme::components::now_ms(), hold_ms));
    }

    /// How strongly the window is lit at `now`.
    pub(crate) fn lit_strength(&self, now: f64) -> f32 {
        match self.lit {
            None => 0.,
            Some((since, hold)) if self.win.kind == WinKind::Thread => {
                if now - since < hold as f64 {
                    motion::branch_flash(now - since)
                } else {
                    0.
                }
            }
            Some((since, hold)) => motion::card_flash(now - since, hold),
        }
    }

    pub(super) fn draw(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        // Rendered inside the canvas zoom scope; the window's own scale applies below.
        self.ensure_note(window, cx);
        self.ensure_about(cx);
        self.sync_new_chat_box(cx);
        self.composer_drawn = self.composer_view_drawn(cx);
        if self.me.is_none() {
            self.me = Some(cx.entity().downgrade());
        }
        self.ensure_step_input(window, cx);
        let zoom = scale_of(window);
        let id = self.win.id;
        let k = zoom * self.win.scale;
        self.laid_out_zoom = k;
        self.window_h = window.viewport_size().height.into();
        self.refresh_keys();
        if self.settled.is_none() {
            self.settled = Some(self.keys.iter().copied().collect());
        }
        // A streamed reply shows at a steady pace, so the window draws every frame until it has
        // caught up and faded in (the deltas themselves come in lumps).
        if self.step_reveals() {
            window.request_animation_frame();
        }
        // A change played out before it shows (`hold`): draw every frame. Its end is timed from
        // when it started (`arm_hold`, called by the workbench), not from here.
        if self.holding() {
            window.request_animation_frame();
        }
        // The mark at the thread's end works for as long as the turn runs.
        if self.step_mark() {
            window.request_animation_frame();
        }

        // Follow the tail: applied during this frame's layout, so no frame lags behind.
        if self.follow_tail {
            self.scroll.scroll_to_bottom();
        }
        if !cx.has_active_drag() && self.dropping {
            self.dropping = false;
        }
        let is_thread = self.win.kind == WinKind::Thread && !self.win.folded;
        let outer = div()
            .id(("win", id as usize))
            .debug_selector(move || format!("win-{id}"))
            .size_full()
            .relative()
            .opacity(self.rest_opacity())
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
        let win_scale = self.win.scale;
        let scaled = move |e: AnyElement| -> AnyElement {
            if win_scale == 1. {
                e
            } else {
                ZoomScope {
                    scale: win_scale,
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
                .child(self.body())
                .child(ui::drop_overlay())
                .into_any_element()
        } else {
            self.body()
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

        // A chat's arrows put it in full screen and back (C12); a branch has no such control in
        // the artifact, so its glyph keeps the focus stage.
        let arrows = if w.chat {
            WinEvent::Expand(id)
        } else {
            WinEvent::Focus(id)
        };
        // A chat or branch tiled in its section shows a fixed word on its low tab, and no age,
        // status or time: the section's tab names the chat (UX page `#win.insec .ctab::after`,
        // `.bwin.insec .ctab::after`).
        let tile_thread = self.tile && w.kind == WinKind::Thread;
        let title: SharedString = match (tile_thread, w.chat) {
            (true, true) => "Chat".into(),
            (true, false) => "Branch".into(),
            _ => w.title.clone().into(),
        };
        let mut frame = ui::window_frame(self.selected, title)
            .lit(self.lit_strength(clerse_theme::components::now_ms()))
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
        if w.kind != WinKind::Thread {
            let on = self.on_event.clone();
            let tiled = w.section.is_some();
            frame = frame
                .viewer()
                .picked(w.picked)
                .chain(w.linked)
                .loose(!tiled)
                .tiled_view(tiled)
                .on_minimize(self.emit_click(WinEvent::Minimise(id)))
                .on_head_down(move |e, w, cx| {
                    cx.stop_propagation();
                    on(WinEvent::Grab(id, e.position, e.click_count), w, cx)
                });
            if !tiled {
                frame = frame.on_close(Icon::X, self.emit_click(WinEvent::Close(id)));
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
        if let Some(m) = tab_meta(w).filter(|_| !tile_thread) {
            frame = frame.meta(m);
        }
        match pill(&w.status) {
            Some(Pill::Waiting) if tile_thread => frame = frame.waiting(true),
            Some(p) if !tile_thread => frame = frame.pill(p),
            _ => {}
        }
        if let Some(t) = w.turn_time.as_ref().filter(|_| !tile_thread) {
            frame = frame.time(t.clone());
        }
        // A branch's body is a touch browner than its chat's (UX page: inline `#221D1C`).
        if w.kind == WinKind::Thread {
            frame = frame.fill(self.fill());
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
        let rect = self.rect();
        // A loose card's resize handles over its frame (their strips reach 5 px past the edges). A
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
        let (bar, follow) = self
            .pill_bar(rect.h / win_scale, zoom * win_scale, window, cx)
            .unzip();
        if let Some(bar) = bar {
            frame = frame.floating_scroll_v(bar);
        }
        let (bar_h, follow_h) = self
            .pill_bar_h(rect.w / win_scale, zoom * win_scale, window, cx)
            .unzip();
        if let Some(bar_h) = bar_h {
            frame = frame.floating_scroll_h(bar_h);
        }
        outer
            .children(follow)
            .children(follow_h)
            .child(scaled(frame.child(body).into_any_element()))
            .children(handles.into_iter().flatten())
            .children(self.agents())
    }
}
