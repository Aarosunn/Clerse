//! Drawing a window: the frame, its tab strip, and the Render impl.

use super::*;
use clerse_theme::motion::{self, Entry};

/// The user clicked the permission-mode pill. Made here only, where the pill is drawn: the model takes
/// a mode from nobody without it (`Model::pick_mode`), so nothing else can ask for Bypass.
#[derive(Clone, Debug, PartialEq)]
pub struct PillClick(());

#[cfg(test)]
impl PillClick {
    pub(crate) fn in_a_test() -> Self {
        Self(())
    }
}

impl Render for ThreadWindow {
    /// A window comes in once, the way its kind does ([`motion::Entry`]). A pinned file fades in
    /// again when it folds or unfolds; a chat takes its new height at once and only its content
    /// fades (UX page `.cwin.min`). Closing is instant. Going into or out of the focus stage fades the
    /// windows outside it.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.cards_at.borrow_mut().clear();
        self.drawn_at.borrow_mut().clear();
        let now = clerse_theme::components::now_ms();
        let folded = self.win.folded;
        let entry = self.look().map_or(Entry::Card, |l| l.entry);
        // A card's flash runs for as long as its class would; a branch's until it has faded. A card
        // then comes in once more: on the page its opening animation, which the flash stood in for,
        // plays again (`.tfloat`, `.bflash`).
        if self.lit.is_some_and(|_| self.lit_strength(now) <= 0.) {
            self.lit = None;
            if self.win.pane.is_none() {
                self.entered = Some((folded, Entry::Card, now));
            }
        }
        match self.entered {
            None => self.entered = Some((folded, entry, now)),
            Some((was, ..)) if was != folded && self.look().is_none() => {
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
        let fade = if staged {
            motion::STAGE_FADE.dur()
        } else {
            std::time::Duration::ZERO
        };
        let rest = self.rest_opacity();
        self.stage.head_for(rest, now, fade, motion::ease_css);
        let open = if folded { 0. } else { 1. };
        let fade = motion::WINDOW_FOLD_FADE.dur();
        self.unfold.head_for(open, now, fade, motion::ease_css);
        if t < 1. || self.stage.running(now) || self.unfold.running(now) || self.lit.is_some() {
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
    /// Bring the rows up to the window and what the workbench said of them.
    pub(super) fn refresh_rows(&mut self) {
        let mut rows = std::mem::take(&mut self.rows);
        let changed = rows.update(
            &self.win,
            rows::Beside {
                nodes: self.key_nodes(),
                metas: &self.reply_meta,
                times: &self.turn_times,
                anchored: &self.anchored,
                closed: &self.closed,
            },
        );
        self.rows = rows;
        if !changed {
            return;
        }
        self.hover.retain(self.rows.ids());
        if self.rows.ids().is_empty()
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

    /// Light the window after a jump to it; a jump while it is lit starts over. A card asked for by
    /// the line of its tool shows its content anew (UX page `openFloat`, `vwShow`).
    pub(crate) fn light(&mut self, hold_ms: u64) {
        let now = clerse_theme::components::now_ms();
        self.lit = Some((now, hold_ms));
        if self.win.pane.is_none() && hold_ms == motion::FLASH_TOOL_MS {
            self.swapped = Some(now);
        }
    }

    /// How strongly a card's body shows at `now`.
    pub(crate) fn body_in(&self, now: f64) -> f32 {
        match self.swapped {
            Some(at) if !motion::disabled() => motion::CARD_SWAP.at((now - at) as f32),
            _ => 1.,
        }
    }

    /// How strongly the window is lit at `now`.
    pub(crate) fn lit_strength(&self, now: f64) -> f32 {
        match self.lit {
            None => 0.,
            Some((since, hold)) if self.win.pane.is_some() => {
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
        self.hold_picture(cx);
        // First the clock: all below is drawn for this moment.
        self.step_mark();
        self.sync_new_chat_box(cx);
        self.composer_drawn = self.composer_view_drawn(cx);
        self.box_empty = match (&self.input, &self.draft) {
            (Some(i), _) => i.read(cx).text().trim().is_empty(),
            (None, draft) => draft.as_ref().is_none_or(|d| d.trim().is_empty()),
        } && (self.composer_drawn.as_ref()).is_none_or(|c| c.chips.is_empty());
        if self.me.is_none() {
            self.me = Some(cx.entity().downgrade());
        }
        self.ensure_step_input(window, cx);
        let zoom = scale_of(window);
        let id = self.win.id;
        let k = zoom * self.win.scale;
        self.laid_out_zoom = k;
        self.scale_factor = window.scale_factor();
        // While it moves, glyphs are scaled; the frame after draws the window anew.
        self.zoom_rests = window.glyph_zoom() == 1.;
        self.window_h = window.viewport_size().height.into();
        self.refresh_rows();
        if self.settled.is_none() {
            self.settled = Some(self.rows.ids().iter().copied().collect());
        }
        // A streamed reply shows at a steady pace, so the window draws every frame until it has
        // caught up and faded in (the deltas themselves come in lumps).
        if self.step_reveals() && !self.win.folded {
            window.request_animation_frame();
        }
        // A change played out before it shows (`hold`): draw every frame. Its end is timed from
        // when it started (`arm_hold`, called by the workbench), not from here.
        if self.holding() {
            window.request_animation_frame();
        }

        self.follow_tail |= self.at_tail.take();
        // Follow the tail: applied during this frame's layout, so no frame lags behind.
        // To a card's start the list scrolls itself (`thread_list`).
        if self.follow_tail && self.first_card().is_none() {
            self.scroll.scroll_to_bottom();
        }
        self.read_output();
        if !cx.has_active_drag() && self.dropping {
            self.dropping = false;
        }
        let look = self.look();
        let takes_files = look.is_some_and(Look::typable) && !self.win.folded;
        let outer = div()
            .id(("win", id as usize))
            .debug_selector(move || format!("win-{id}"))
            .size_full()
            .relative()
            .opacity(self.rest_opacity())
            .when(takes_files, |d| {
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
                if t.carried {
                    return;
                }
                t.user_scrolled(t.scroll.offset().y);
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
                    glyphs: None,
                    child: Some(e),
                }
                .into_any_element()
            }
        };
        let w = &self.win;
        if w.folded && look.is_none() {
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
        let rect = self.rect();
        let shows = self.unfold.value(clerse_theme::components::now_ms());
        if !w.folded {
            self.open_h = rect.h / win_scale;
        }
        let w = &self.win;
        let body = if w.folded {
            // The strip: what stands in it fades out at the height it had, then is not drawn.
            let head = rect.h / win_scale - FOLD_STRIP;
            let content = (shows > 0.).then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(u((self.open_h - head - 2. * WINDOW_BORDER).max(0.)))
                    .opacity(shows)
                    .child(self.body())
            });
            (div().size_full().relative().overflow_hidden())
                .children(content)
                .into_any_element()
        } else if shows < 1. {
            let body = self.body();
            div()
                .size_full()
                .opacity(shows)
                .child(body)
                .into_any_element()
        } else if self.dropping && takes_files {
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

        let arrows = match look.map(|l| l.arrows) {
            Some(Arrows::FullScreen) => WinEvent::Expand(id),
            _ => WinEvent::Focus(id),
        };
        // A window tiled in its section shows its kind's word on its low tab until it is named
        // there, and no age, status or time: the section's tab names the chat (UX page
        // `:is(.bwin, #win).insec .ctab[data-name]::after`).
        let tile = look.filter(|_| self.tile);
        let title: SharedString = match tile.filter(|_| !self.named) {
            Some(l) => l.tile_name.into(),
            None => w.title.clone().into(),
        };
        let side = w.side.head.as_deref();
        let has_colour = (self.selected && !self.muted) || side.is_some_and(|h| h.lit);
        let mut frame = ui::window_frame(has_colour, title)
            .lit(self.lit_strength(clerse_theme::components::now_ms()))
            .body_in(self.body_in(clerse_theme::components::now_ms()))
            .id(("frame", id as usize))
            .folded(w.folded)
            .expanded(self.expanded.is_some())
            .tile(self.tile)
            .clay(w.clay)
            .fixed(id == crate::derive::EMPTY_WIN || look.is_some_and(|l| !l.minimises))
            .on_minimize(self.emit_click(WinEvent::Park(id)))
            .on_maximize(self.emit_click(arrows))
            // A double click on the tab = z (the first click already selected the window); a
            // tile is renamed by its whole tab, the word on it being short.
            .on_tab_click({
                let on = self.on_event.clone();
                let renames = look.is_some_and(|l| l.renames);
                move |e: &ClickEvent, w, cx| {
                    if e.click_count() == 2 {
                        let what = if renames {
                            WinEvent::Rename(id)
                        } else {
                            WinEvent::Focus(id)
                        };
                        on(what, w, cx);
                    }
                }
            });
        // Any but the empty project's "New chat" can go; a chat only when 2+ are open (M7).
        if let Some(l) = look
            && let Some(glyph) = l.close
            && id != crate::derive::EMPTY_WIN
            && (!l.close_needs_another || self.can_close_chat)
        {
            frame = frame.on_close(glyph, self.emit_click(WinEvent::Close(id)));
        }
        if crate::app::rename::can_rename(w) && look.is_none_or(|l| l.renames) {
            let on = self.on_event.clone();
            frame = frame.on_title_double_click(move |_, w, cx| on(WinEvent::Rename(id), w, cx));
        }
        if let Some(input) = &self.rename {
            let field = div()
                .debug_selector(move || format!("rename-{id}"))
                .child(input.clone());
            frame = frame.title_field(ui::name_field(input.read(cx).content.clone(), field));
        }
        if look.is_none() {
            let on = self.on_event.clone();
            let tiled = w.section.is_some();
            frame = frame
                .viewer()
                .picked(w.picked)
                .own(w.own)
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
            if look.is_some_and(|l| l.tab_moves) {
                let on = self.on_event.clone();
                frame = frame.on_tab_down(move |e, w, cx| {
                    cx.stop_propagation();
                    on(WinEvent::Select(id), w, cx);
                    on(WinEvent::TabHold(id, e.position), w, cx)
                });
            }
        }
        if let Some((mode, driver)) = w.mode.filter(|_| look.is_some_and(|l| l.mode_pill)) {
            frame = frame.mode_pill(
                crate::chat::mode::pill(
                    mode,
                    self.modes.unwrap_or(crate::chat::mode::Modes::all(driver)),
                ),
                self.emit_ring(WinEvent::Mode(id, PillClick(()))),
            );
        }
        if !w.side.chips.is_empty() {
            let chips = w.side.chips.iter().map(|c| self.side_chip(c)).collect();
            frame = frame.side_chips(chips);
        }
        if let Some(h) = side {
            frame = self.side_head(frame, h);
        }
        if let Some(tip) = &self.branch_from {
            frame = frame.branch_point(tip.clone(), self.emit_click(WinEvent::BranchPoint(id)));
        }
        if let Some(m) = tab_meta(w).filter(|_| tile.is_none()) {
            frame = frame.meta(m);
        }
        let cut = self.cut_label().filter(|_| tile.is_some());
        if let Some((false, o)) = cut {
            frame = frame
                .branch_point(
                    crate::derive::BRANCH_POINT_TIP,
                    self.emit_click(WinEvent::BranchPoint(id)),
                )
                .label_opacity(o);
        } else if let Some(m) = w.meta.clone().filter(|_| tile.is_some()) {
            frame = frame
                .cut_from(m, crate::derive::CUT_TIP)
                .label_opacity(cut.map_or(1., |c| c.1));
        }
        match pill(&w.status) {
            Some(Pill::Waiting) if tile.is_some() => frame = frame.waiting(true),
            Some(p) if tile.is_none() => frame = frame.pill(p),
            _ => {}
        }
        if let Some(t) = w.turn_time.as_ref().filter(|_| tile.is_none()) {
            frame = frame.time(t.clone());
        }
        if let Some(l) = look {
            frame = frame.fill(l.fill);
        }
        let body = if look.is_some() {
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
        let size = (rect.w / win_scale, rect.h / win_scale);
        if !self.win.folded {
            frame = frame.floating_scroll_v(self.pill_bars(size, zoom * win_scale, window, cx));
        }
        outer
            .child(scaled(frame.child(body).into_any_element()))
            .children(handles.into_iter().flatten())
    }
}
