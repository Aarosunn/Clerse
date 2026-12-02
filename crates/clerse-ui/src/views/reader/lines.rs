//! The selection line from a side item to its reply, and the pins.

use super::*;

impl ReaderView {
    /// The line from the selected side item to its reply (V010 §8): the canvas connector's
    /// look (orthogonal, rounded corners, same stroke, no end dots). It follows both scrolls and
    /// ends at the column's or the thread's edge when an end is out of view.
    pub(super) fn selection_line(&self, g: ReaderFit) -> Option<AnyElement> {
        let p = *self.placed.borrow().get(self.sel.as_ref()?)?;
        let col_shown = match p.side {
            Side::Left => g.left.is_some(),
            Side::Right => g.right.is_some(),
        };
        let reply = self.tops.borrow().get(p.anchor?).copied().flatten()?;
        let list = (*self.list_box.borrow())?;
        if !col_shown {
            return None;
        }
        let pts = sel_points(
            p,
            (g.thread_x, g.thread_w),
            reply,
            (f32::from(list.top()), f32::from(list.bottom())),
        );
        let (kind, linked) = (p.kind, p.linked);
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let pts: Vec<_> = pts.iter().map(|&(x, y)| point(px(x), px(y))).collect();
                    match (kind, linked) {
                        (SideKind::Branch, _) => shapes::paint_boxy_line(
                            window,
                            &pts,
                            px(10.),
                            px(LINE_BRANCH_WIDTH),
                            color(LINE_BRANCH),
                        ),
                        (SideKind::View, true) => shapes::paint_boxy_line(
                            window,
                            &pts,
                            px(VIEWER_LINK_RADIUS),
                            px(VIEWER_LINK_WIDTH),
                            color(VIEW_LINK_ON),
                        ),
                        // An unlinked View or a btw sends nothing: dotted, as on the canvas.
                        _ => shapes::paint_dashed_line(
                            window,
                            &pts,
                            VIEW_DOT,
                            px(VIEWER_LINK_WIDTH),
                            color(VIEW_LINK_OFF),
                        ),
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    /// The pinned collection button, bottom left of the left column (the left radial's icon and
    /// a count), and the collection panel it opens over the column. Live only; not while a
    /// branch is read.
    pub(super) fn pins(&self, rect: Rect) -> Option<AnyElement> {
        let on = self.on_event.clone()?;
        if self.scene.thread.from.is_some() {
            return None;
        }
        let n = self.scene.pins.len();
        let toggle = on.clone();
        let button =
            div()
                .id("reader-pins")
                .debug_selector(|| "reader-pins".into())
                .absolute()
                .left(u(rect.x + 14.))
                .top(u(rect.y + rect.h - 52.))
                .h(u(36.))
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(7.))
                .rounded(u(10.))
                .bg(color(if self.scene.pins_open {
                    VIEW_TAB_PICKED
                } else {
                    WINDOW_RAISED
                }))
                .hover(|s| s.bg(color(VIEW_TAB_PICKED)))
                .cursor_pointer()
                .tooltip(ui::text_tip(
                    "Collection: every View of this chat with its state (a)".to_string(),
                ))
                .child(clerse_theme::icon(
                    Icon::ViewsPanel,
                    u(16.),
                    color(TEXT_SECONDARY),
                ))
                .children((n > 0).then(|| {
                    ui::text(TYPE_LABEL, TEXT_HINT).child(SharedString::from(n.to_string()))
                }))
                .on_click(move |_, w, cx| toggle(ReaderEvent::TogglePins, w, cx));
        let panel = self.scene.pins_open.then(|| {
            let ids: Vec<_> = self.scene.pins.iter().map(|r| r.view).collect();
            let rows = self
                .scene
                .pins
                .iter()
                .map(|r| ui::ViewsRow {
                    name: r.name.clone().into(),
                    state: r.state,
                    open: r.open,
                })
                .collect();
            let (a, b, c) = (on.clone(), on.clone(), on.clone());
            div()
                .absolute()
                .left(u(rect.x))
                .top(u(rect.y))
                .debug_selector(|| "reader-pins-panel".into())
                .child(ui::views_panel(
                    rows,
                    Rc::new(move |i, w, cx| {
                        if let Some(&v) = ids.get(i) {
                            a(ReaderEvent::OpenView(v), w, cx);
                        }
                    }),
                    Rc::new(move |w, cx| b(ReaderEvent::Tile, w, cx)),
                    Rc::new(move |w, cx| c(ReaderEvent::TogglePins, w, cx)),
                ))
        });
        Some(
            div()
                .absolute()
                .size_full()
                .children(panel)
                .child(button)
                .into_any_element(),
        )
    }
}

/// The selection line's corners: out of the item's edge that faces the thread (clamped into its
/// column), across the gap to the thread's edge at its reply (clamped into the visible list).
pub(super) fn sel_points(
    p: Placed,
    thread: (f32, f32),
    reply_top: f32,
    list: (f32, f32),
) -> [(f32, f32); 4] {
    let left = p.side == Side::Left;
    let x1 = if left {
        (p.rect.x + p.rect.w).min(p.col.x + p.col.w)
    } else {
        p.rect.x.max(p.col.x)
    };
    let clamp = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo);
    let y1 = clamp(p.rect.y + 17., p.col.y + 6., p.col.y + p.col.h - 6.);
    let x2 = if left { thread.0 } else { thread.0 + thread.1 };
    let y2 = clamp(reply_top + 11., list.0 + 6., list.1 - 6.);
    let mx = (x1 + x2) / 2.;
    [(x1, y1), (mx, y1), (mx, y2), (x2, y2)]
}
