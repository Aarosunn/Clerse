//! The side columns: items, stacks and the column itself.

use super::*;

pub(super) fn wrap(size: f32, c: u32, lh: f32, s: &str) -> gpui::Div {
    ui::text(size, c)
        .whitespace_normal()
        .line_height(gpui::relative(lh))
        .child(SharedString::from(s.to_string()))
}

/// `w`: the item's width (user bubbles: at most 92 % of the inner width, as measured: 235 of 256, 180 of 196).
pub(super) fn body(b: &SideBody, w: f32) -> AnyElement {
    let inner = w - 26.;
    match b {
        SideBody::Hidden => div().into_any_element(),
        SideBody::Window(_) => div().into_any_element(),
        SideBody::Chat { bubbles } => div()
            // A definite width: 100 %-wide rows inside a percentage-sized box hug their content.
            .w(u(w - 2.))
            .h_full()
            .flex()
            .flex_col()
            .pt(u(12.))
            .px(u(13.))
            .pb(u(12.))
            .gap(u(11.))
            .children(bubbles.iter().map(|b| {
                if b.from_user {
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .child(
                            div()
                                .max_w(u(inner * 0.92))
                                .px(u(12.))
                                .py(u(8.))
                                .rounded(u(10.))
                                .bg(color(WINDOW_RAISED))
                                .child(wrap(12.5, TEXT, 1.5, &b.text)),
                        )
                        .into_any_element()
                } else {
                    div()
                        .pl(u(2.))
                        .pr(u(18.))
                        .child(wrap(12.75, TEXT_PROSE, 1.42, &b.text))
                        .into_any_element()
                }
            }))
            .into_any_element(),
    }
}

pub(super) fn lead(it: &SideItem) -> TabLead {
    match it.dot {
        Dot::None => TabLead::Icon(kind_icon(it.kind)),
        d => TabLead::Dot(dot_state(d)),
    }
}

impl ReaderView {
    /// `w`: the item's drawn width (the column's, not the scene's).
    pub(super) fn side_item(
        &self,
        side: Side,
        it: &SideItem,
        w: f32,
        this: &gpui::WeakEntity<Self>,
    ) -> AnyElement {
        if let SideBody::Window(w) = &it.body {
            return match self.wins.get(&w.id) {
                Some(e) => div().size_full().child(e.clone()).into_any_element(),
                None => div().into_any_element(),
            };
        }
        let key = self.item_key(side, it);
        let id = ElementId::Name(format!("side-{side:?}-{}-{:?}", key.1, it.anchor).into());
        let flip = || {
            let (key, this) = (key.clone(), this.clone());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                this.update(cx, |t, cx| t.flip(key.clone(), cx)).ok();
            }
        };
        if !self.is_open(side, it) {
            // Reader tabs reach 7 px further right than the canvas's folded items. A click
            // unfolds it, as `o` does.
            return ui::folded_pad(lead(it), &it.title, it.meta.as_deref().unwrap_or(""), 7.)
                .id(id)
                .group(ui::TAB_GROUP)
                .cursor_pointer()
                .on_click(flip())
                .into_any_element();
        }
        // Open windows' tabs line up with the folded ones: icon at +17, title 8 after it.
        // Its tab and `–` fold it; the maximise control has no behaviour here.
        let mut f = ui::window_frame(false, it.title.clone())
            .id(id)
            .icon(kind_icon(it.kind))
            .tab_pads(17., 8., 7.)
            .big_controls()
            .on_tab_click(flip())
            .on_minimize(flip());
        if let Some(m) = &it.meta {
            f = f.meta(m.clone());
        }
        f.child(body(&it.body, w)).into_any_element()
    }

    /// `current`: the column's first stack, drawn with the strong front outline (reading-2).
    pub(super) fn stack(&self, members: &[SideItem], current: bool, w: f32) -> AnyElement {
        let x0 = members.first().map_or(0., |m| m.rect.x);
        let tabs = members
            .iter()
            .map(|m| StackTab {
                lead: lead(m),
                title: m.title.clone().into(),
                meta: m.meta.clone().map(Into::into),
                pill: None,
            })
            .collect();
        let xs = members
            .iter()
            .map(|m| m.tab.map_or(0., |t| t.x - x0))
            .collect();
        let front = members.iter().find(|m| m.front);
        ui::tab_stack(tabs)
            .row(xs, current)
            .children(front.map(|f| body(&f.body, w)))
            .into_any_element()
    }

    pub(super) fn column(&self, side: Side, rect: Rect, cx: &mut Context<Self>) -> AnyElement {
        let col = self.col(side);
        let handle = self.scroll(side);
        let scroll = -f32::from(handle.offset().y);
        let es = entries(col);
        // An item wants the height of its reply in the thread's content (the thread's own
        // scroll added back), so the column scrolls as a plain list of its own.
        let thread_scroll = -f32::from(self.thread_scroll.offset().y);
        let keys: Vec<Option<ItemKey>> = es
            .iter()
            .map(|e| match e {
                Entry::Item(it) => Some(self.item_key(side, it)),
                _ => None,
            })
            .collect();
        let tops = self.tops.borrow();
        let man = self.man_y.borrow();
        let wants: Vec<Want> = es
            .iter()
            .zip(&keys)
            .map(|(e, k)| {
                let at = e.anchor().map(|a| {
                    tops.get(a)
                        .copied()
                        .flatten()
                        .unwrap_or(self.scene.thread.items[a].rect.y)
                        - rect.y
                        + thread_scroll
                });
                let dragged = k.as_ref().and_then(|k| man.get(k).copied());
                Want {
                    at: dragged.or(at),
                    h: self.height(side, e),
                    manual: dragged.is_some(),
                }
            })
            .collect();
        drop((tops, man));
        let last = self
            .last_drop
            .borrow()
            .as_ref()
            .and_then(|l| keys.iter().position(|k| k.as_ref() == Some(l)));
        let mut placed = reader::place(&wants, COLUMN_PAD, SIDE_GAP, rect.h, last);
        if let Some(i) = last {
            // Keep where it landed, not the taken spot it was dropped on.
            if let Some(k) = self.last_drop.borrow_mut().take() {
                self.man_y.borrow_mut().insert(k, placed[i]);
            }
        }
        // The item being dragged follows the pointer; the others stay put until the drop.
        if let Some(d) = self.drag.as_ref().filter(|d| d.moved)
            && let Some(i) = keys.iter().position(|k| k.as_ref() == Some(&d.key))
        {
            placed[i] = (d.top0 + d.y - d.y0).max(COLUMN_PAD);
        }
        let bottom = placed
            .iter()
            .zip(&wants)
            .map(|(t, w)| t + w.h + COLUMN_PAD)
            .fold(0., f32::max)
            // Room to scroll the last item above the pinned button.
            + if side == Side::Left && self.on_event.is_some() { 52. } else { 0. };
        // The mockups' thumbs say there is more below than they show (9 counted, 7 drawn).
        let content_h = bottom.max(col.content_h);
        let (ix, iw) = item_x_w(rect);
        let first_stack = es.iter().position(|e| matches!(e, Entry::Stack(_)));
        let this = cx.entity().downgrade();
        {
            let mut p = self.placed.borrow_mut();
            p.retain(|k, _| k.0 != side);
            for ((e, k), (&top, w)) in es.iter().zip(&keys).zip(placed.iter().zip(&wants)) {
                if let (Entry::Item(it), Some(k)) = (e, k) {
                    let linked = matches!(&it.body, SideBody::Window(w) if w.linked);
                    p.insert(
                        k.clone(),
                        Placed {
                            rect: Rect {
                                x: ix,
                                y: rect.y + top - scroll,
                                w: iw,
                                h: w.h,
                            },
                            col: rect,
                            side,
                            anchor: it.anchor,
                            kind: it.kind,
                            linked,
                        },
                    );
                }
            }
        }
        let children = es
            .iter()
            .zip(&placed)
            .zip(&wants)
            .zip(&keys)
            .enumerate()
            .map(|(k, (((e, &top), w), key))| {
                let h = w.h;
                let at = div().absolute().top(u(top));
                match e {
                    Entry::Label(l) => at
                        .left(u(18.))
                        .h(u(LABEL_H))
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .child(ui::text(12., TEXT_HINT).child(SharedString::from(l.label.clone())))
                        .child(
                            ui::text(12., TEXT_FAINT).child(SharedString::from(l.detail.clone())),
                        )
                        .into_any_element(),
                    Entry::Item(it) => {
                        let key = key.clone().expect("an item has a key");
                        let grip = match &it.body {
                            SideBody::Window(w) if w.tabs.len() == 1 => 72.,
                            _ => 34.,
                        };
                        let branch = match &it.body {
                            SideBody::Window(w) if it.kind == SideKind::Branch => Some(w.id),
                            _ => None,
                        };
                        let item_top = rect.y + top - scroll;
                        let me = this.clone();
                        at.left(u(ix - rect.x))
                            .w(u(iw))
                            .h(u(h))
                            .when(self.sel.as_ref() == Some(&key), |d| {
                                d.debug_selector(|| "reader-selected".into())
                            })
                            // Capture: the window inside stops the press (it selects itself).
                            .capture_any_mouse_down(move |e, _, cx| {
                                if e.button != MouseButton::Left {
                                    return;
                                }
                                let y = f32::from(e.position.y);
                                let key = key.clone();
                                let grip = y - item_top < grip;
                                me.update(cx, |t, cx| {
                                    t.sel = Some(key.clone());
                                    t.drag = (grip || branch.is_some()).then_some(Drag {
                                        key,
                                        y0: y,
                                        top0: top,
                                        y,
                                        moved: false,
                                        grip,
                                        branch,
                                    });
                                    cx.notify();
                                })
                                .ok();
                            })
                            .child(self.side_item(side, it, iw, &this))
                            .into_any_element()
                    }
                    Entry::Stack(m) => at
                        .left(u(ix - rect.x))
                        .w(u(iw))
                        .h(u(h))
                        .child(self.stack(m, first_stack == Some(k), iw))
                        .into_any_element(),
                }
            });
        let id = match side {
            Side::Left => "reader-left",
            Side::Right => "reader-right",
        };
        let list = div()
            .id(id)
            .absolute()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(handle)
            .on_scroll_wheel(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(u(content_h))
                    .children(children)
                    .children((es.is_empty() && self.on_event.is_some()).then(|| {
                        let hint = match side {
                            Side::Left => "No btw items or notes yet. They show up next to the reply they belong to.",
                            Side::Right => "No branches or Views yet. They show up next to the reply they belong to.",
                        };
                        div()
                            .absolute()
                            .top(u(COLUMN_PAD))
                            .left(u(18.))
                            .right(u(24.))
                            .child(wrap(TYPE_LABEL, TEXT_FAINT, 1.5, hint))
                    })),
            );
        let fill =
            div()
                .absolute()
                .left(u(rect.x))
                .top(u(rect.y))
                .w(u(rect.w))
                .h(u(rect.h))
                .rounded(u(16.))
                .bg(color_a(SECTION_FILL_A))
                .overflow_hidden()
                .child(list)
                .children((scroll > 0.5).then(|| {
                    shapes::scroll_fade(FadeEdge::Top, u(24.), color(SECTION_OVER_CANVAS))
                }))
                // The panel and what it holds fade into the canvas: no hard bottom edge (mockups).
                .child(shapes::scroll_fade(FadeEdge::Bottom, u(44.), color(CANVAS)));
        let track = reader::thumb(rect, content_h, 0.).map(|_| {
            div()
                .absolute()
                .left(u(rect.x + rect.w - 12.))
                .top(u(rect.y + 16.5))
                .w(u(4.))
                .h(u(rect.h - 24.))
                .rounded_full()
                .bg(color(SCROLL_TRACK))
        });
        let thumb = reader::thumb(rect, content_h, scroll).map(|t| {
            div()
                .absolute()
                .left(u(t.x))
                .top(u(t.y))
                .w(u(4.))
                .h(u(t.h))
                .rounded_full()
                .bg(color(SCROLL_THUMB))
        });
        let mut head = div()
            .absolute()
            .left(u(rect.x + 6.))
            .top(u(rect.y - 27.))
            .h(u(17.))
            .flex()
            .items_center()
            .gap(u(8.))
            .child(
                ui::text(TYPE_LABEL + 0.5, TEXT_SECONDARY)
                    .child(SharedString::from(col.label.clone())),
            )
            .child(
                ui::text(TYPE_LABEL + 0.5, TEXT_FAINT)
                    .child(SharedString::from(col.count.to_string())),
            );
        if let (Some(h), true) = (&col.hint, self.wide && side == Side::Right) {
            head = head.child(
                div()
                    .ml(u(12.))
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child(ui::kbd(h.key.clone()))
                    .child(
                        ui::text(TYPE_LABEL, TEXT_FAINT).child(SharedString::from(h.label.clone())),
                    ),
            );
        }
        div()
            .absolute()
            .size_full()
            .child(head)
            .child(fill)
            .children(track)
            .children(thumb)
            .into_any_element()
    }
}
