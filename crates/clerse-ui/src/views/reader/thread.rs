//! The thread pane: messages, their copy / edit buttons, the thread column.

use super::*;

pub(super) fn kind_icon(k: SideKind) -> Icon {
    match k {
        SideKind::View => Icon::Note,
        SideKind::Branch => Icon::GitBranch,
        SideKind::Btw => Icon::MessageSquare,
    }
}

/// Records the screen top of message `i` into `tops`; asks for another frame when it moved.
pub(super) fn probe(tops: &Rc<RefCell<Vec<Option<f32>>>>, i: usize) -> impl IntoElement {
    let tops = tops.clone();
    canvas(
        move |b, window, _| {
            let y = f32::from(b.top());
            let mut t = tops.borrow_mut();
            if let Some(slot) = t.get_mut(i)
                && slot.is_none_or(|old| (old - y).abs() > 0.5)
            {
                *slot = Some(y);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Space between two messages of the thread.
pub(super) const MESSAGE_GAP: f32 = 16.;

impl ReaderView {
    /// The copy button under a message of the user's (live only: `on_event`).
    pub(super) fn copy(&self, i: usize, it: &ReaderItem) -> Option<AnyElement> {
        let (on, win) = (self.on_event.clone()?, self.win?);
        matches!(it.item, Item::User(_)).then(|| {
            super::window::copy_button(MESSAGE_GAP, format!("reader-copy-{i}"), move |_, w, cx| {
                on(ReaderEvent::Copy(win, i), w, cx)
            })
        })
    }

    /// The edit button, left of the copy button (live only).
    pub(super) fn edit(&self, i: usize, it: &ReaderItem) -> Option<AnyElement> {
        let (on, win) = (self.on_event.clone()?, self.win?);
        matches!(it.item, Item::User(_)).then(|| {
            super::window::edit_button(MESSAGE_GAP, format!("reader-edit-{i}"), move |_, w, cx| {
                on(ReaderEvent::Edit(win, i), w, cx)
            })
        })
    }

    pub(super) fn message(&self, i: usize, it: &ReaderItem, col_w: f32) -> AnyElement {
        let content: AnyElement = match &it.item {
            // On the right, as wide as its text (as on the canvas: `ui::bubble_with`).
            Item::User(blocks) => div()
                .w_full()
                .flex()
                .justify_end()
                .child(
                    div()
                        .max_w(gpui::relative(ui::BUBBLE_MAX))
                        .px(u(14.5))
                        .py(u(11.))
                        .rounded(u(18.))
                        .bg(color(WINDOW_RAISED))
                        // Cancels `Prose`'s 3 px right inset: reading-2 fits "them in" on one line.
                        .child(
                            div().mr(u(-3.)).child(
                                ui::markdown(blocks, TYPE_READER_BUBBLE)
                                    .color(TEXT)
                                    .line(1.5)
                                    .id(("md", i)),
                            ),
                        ),
                )
                .into_any_element(),
            Item::Assistant {
                blocks, streaming, ..
            } => {
                // The mockup's text runs 10 px past the bubbles' right edge before it wraps.
                div()
                    .mr(u(-10.))
                    .child(
                        ui::markdown(blocks, TYPE_READER_BODY)
                            .line(1.65)
                            .caret(*streaming)
                            .id(("md", i)),
                    )
                    .into_any_element()
            }
            Item::Tool(_)
            | Item::ToolGroup(_)
            | Item::ToolsFolded(_)
            | Item::Plan(_)
            | Item::PlanNote { .. }
            | Item::Description { .. }
            | Item::Stopped(_)
            | Item::Failed(_) => {
                let handler = (self.on_event.clone().zip(self.win)).map(|(on, win)| {
                    let h: super::window::ToolHandler =
                        Rc::new(move |c, w, cx| on(ReaderEvent::Tool(win, i, c), w, cx));
                    h
                });
                super::window::tool_view(&it.item, TYPE_TOOL_ROW, &format!("r{i}"), handler, false)
            }
            Item::Permission(p) => {
                let options = p
                    .options
                    .iter()
                    .map(|o| ui::PermOption {
                        key: o.key.clone().into(),
                        label: o.label.clone().into(),
                        kind: match option_role(o) {
                            OptionRole::Primary => ButtonKind::Warm,
                            OptionRole::Secondary => ButtonKind::Secondary,
                            OptionRole::Deny => ButtonKind::Ghost,
                        },
                        muted: false,
                    })
                    .collect();
                ui::permission_card(
                    &p.title,
                    &p.command,
                    &format!("{} s left", p.seconds_left),
                    options,
                    super::window::perm_preview(p),
                )
                .into_any_element()
            }
        };
        let icons = div()
            .absolute()
            .top(u(2.))
            .left(u(col_w + 10.5))
            .flex()
            .flex_col()
            .gap(u(4.))
            .children(
                it.icons
                    .iter()
                    .map(|m| ui::attach_icon(kind_icon(m.kind), self.icon_open(i, m)).w(u(27.5))),
            );
        div()
            .group(super::window::TURN_GROUP)
            .relative()
            .w(u(col_w))
            .flex_none()
            .child(content)
            .children(
                (self.turn_times.iter().find(|t| t.item == i))
                    .map(|t| super::window::turn_time(t, true)),
            )
            .children(self.copy(i, it))
            .children(self.edit(i, it))
            .child(probe(&self.tops, i))
            .children((self.cursor == Some(i)).then(|| {
                div()
                    .absolute()
                    .left(u(-11.))
                    .top(u(3.))
                    .bottom(u(3.))
                    .w(u(2.))
                    .rounded_full()
                    .bg(color(TEXT_HINT))
            }))
            .child(icons)
            .into_any_element()
    }

    pub(super) fn thread(&self, g: ReaderFit, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.scene.thread;
        let (x, w) = (g.thread_x, g.thread_w);
        // Hidden side columns, named with their counts at the meta row's right end.
        let hidden: Vec<String> = [(g.left, &self.scene.left), (g.right, &self.scene.right)]
            .iter()
            .filter(|(r, _)| r.is_none())
            .map(|(_, c)| format!("{} {}", c.label, c.count))
            .collect();
        let col_w = w - COL_LESS;
        let meta = &t.meta;
        let hint = |s: &str| {
            ui::text(TYPE_READER_META, TEXT_HINT).child(SharedString::from(s.to_string()))
        };
        let meta_row = div()
            .h(u(20.))
            .mt(u(16.))
            .pl(u(COL_INSET))
            .pr(u(COL_INSET))
            .flex_none()
            .flex()
            .items_center()
            .gap(u(13.))
            .overflow_hidden()
            .child(ui::mono(12., TEXT_HINT).child(SharedString::from(meta.branch.clone())))
            .child(hint(&meta.started))
            .child(hint(&meta.files_changed))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(9.))
                    .child(ui::dot(dot_state(meta.dot)))
                    .child(
                        ui::text(TYPE_READER_META, ACCENT_TEXT)
                            .child(SharedString::from(meta.status.clone())),
                    ),
            )
            .children((!hidden.is_empty()).then(|| {
                ui::text(TYPE_READER_META, TEXT_FAINT)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(format!("{} hidden", hidden.join(", "))))
            }));
        let list = div()
            .id("reader-thread")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.thread_scroll)
            .flex()
            .flex_col()
            .gap(u(MESSAGE_GAP))
            .pl(u(COL_INSET))
            .pt(u(18.))
            .pb(u(24.))
            .children(
                t.items
                    .iter()
                    .enumerate()
                    .map(|(i, it)| self.message(i, it, col_w)),
            );
        let composer = match &t.composer {
            Composer::Full {
                branch,
                mode,
                context_tokens,
                context_fill,
                context_rows,
                model,
                ..
            } => {
                let view = self.controls.composer(self.win.unwrap_or(0), model);
                let on_hit: ui::HitHandler = match self.on_event.clone() {
                    Some(f) => Rc::new(move |h, w, cx| f(ReaderEvent::Composer(h), w, cx)),
                    None => {
                        let this = cx.entity().downgrade();
                        Rc::new(move |h, w, cx| {
                            this.update(cx, |t, cx| t.composer_hit(h, w, cx)).ok();
                        })
                    }
                };
                full_composer(
                    self.input.clone().into_any_element(),
                    FullComposer {
                        busy: matches!(meta.dot, Dot::Running | Dot::Waiting),
                        branch: branch.clone().into(),
                        mode: mode.clone().into(),
                        context_filled: (context_fill.clamp(0., 1.) * 10.).round() as usize,
                        context_label: context_tokens.clone().into(),
                        model: model.clone().into(),
                        permission: "ask".into(),
                        status: None,
                    },
                    Some(&view),
                    context_rows,
                    move |h, w, cx| on_hit(h, w, cx),
                )
                .queue(
                    self.queue
                        .iter()
                        .map(|l| SharedString::from(l.clone()))
                        .collect(),
                )
            }
            Composer::Compact { .. } => ui::Composer::compact(self.input.clone()),
        };
        let body = div()
            .absolute()
            .left(u(x))
            .top(u(BODY_TOP))
            .w(u(w))
            .h(u(g.thread_h))
            .flex()
            .flex_col()
            .bg(color(WINDOW))
            .border_1()
            .border_color(color(SELECTED_BODY_BORDER))
            .rounded_tr(u(WINDOW_RADIUS))
            .rounded_br(u(WINDOW_RADIUS))
            .rounded_bl(u(WINDOW_RADIUS))
            .shadow(ui::window_shadow())
            .overflow_hidden()
            .children(t.from.as_ref().map(|f| {
                // Reading a branch: where it leaves its parent; a click goes back (Esc).
                let on = self.on_event.clone();
                div()
                    .id("reader-from")
                    .debug_selector(|| "reader-from".into())
                    .flex_none()
                    .mt(u(14.))
                    .ml(u(COL_INSET - 4.))
                    .px(u(4.))
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .cursor_pointer()
                    .text_color(color(TEXT_HINT))
                    .hover(|s| s.text_color(color(TEXT)))
                    .child(clerse_theme::icon(
                        Icon::ChevronLeft,
                        u(13.),
                        color(TEXT_HINT),
                    ))
                    .child(
                        ui::text(TYPE_READER_META, TEXT_HINT).child(SharedString::from(format!(
                            "from turn {} of {}",
                            f.turn, f.parent
                        ))),
                    )
                    .on_click(move |_, w, cx| {
                        if let Some(on) = &on {
                            on(ReaderEvent::Back, w, cx);
                        }
                    })
            }))
            .child(meta_row)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list)
                    .child({
                        // The visible list's screen bounds (the selection line ends inside them).
                        let b = self.list_box.clone();
                        canvas(
                            move |bounds, _, _| {
                                b.borrow_mut().replace(bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                    })
                    .child(shapes::scroll_fade(FadeEdge::Bottom, u(18.), color(WINDOW))),
            )
            .child(div().flex_none().px(u(15.)).pb(u(14.)).child(composer));
        // The one solid-accent element on screen (accent rule); everything else is grey.
        let tab = div()
            .absolute()
            .left(u(x))
            .top(u(TAB_TOP))
            .debug_selector(|| "reader-accent-tab".into())
            .child(
                ui::folder_tab(TAB_H, true)
                    .reader()
                    .pad_left(16.5)
                    .pad_right(66.)
                    .child(
                        // Long titles end in an ellipsis before the pane's controls.
                        ui::text_w(TYPE_READER_TITLE, TEXT, WEIGHT_SEMIBOLD)
                            .max_w(u((w - 150.).max(80.)))
                            .truncate()
                            .child(SharedString::from(t.title.clone())),
                    ),
            );
        // Controls keep their measured distance from the pane's right edge.
        let right = x + w;
        let controls = t.controls.iter().enumerate().map(|(k, c)| {
            let off = self.scene_pane_right() - c.x;
            let i = match c.kind {
                ControlKind::Canvas => Icon::Flow,
                ControlKind::Expand => Icon::Maximize2,
                ControlKind::Minimise => Icon::Minus,
            };
            let d = div()
                .absolute()
                .left(u(right - off - 7.))
                .top(u(c.y - 7.))
                .debug_selector(move || format!("reader-control-{k}"));
            // Live: each one leaves read mode = the rail's Canvas (`c`): the chat was expanded
            // to read it, so minimising or un-expanding it goes back (owner note, run 7).
            match (c.kind, self.on_event.clone()) {
                (_, Some(f)) => d
                    .id(("reader-control", k))
                    .cursor_pointer()
                    .child(
                        clerse_theme::icon(i, u(14.), color(TEXT_HINT))
                            .hover(|s| s.text_color(color(TEXT))),
                    )
                    .on_click(move |_, w, cx| f(ReaderEvent::Rail(ui::RailAction::Canvas), w, cx))
                    .into_any_element(),
                _ => d
                    .child(clerse_theme::icon(i, u(14.), color(TEXT_HINT)))
                    .into_any_element(),
            }
        });
        div()
            .absolute()
            .size_full()
            .child(body)
            .child(tab)
            .children(controls)
            .into_any_element()
    }

    pub(super) fn scene_pane_right(&self) -> f32 {
        let r = self.scene.thread.rect;
        r.x + r.w
    }
}
