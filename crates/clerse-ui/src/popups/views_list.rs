//! The Views panel (V010 §4 collection): every View of the selected chat with its state, left of
//! the chat; a row's click opens that View. `a` toggles it (`Model::collection_open`, also the
//! hook for G3's left radial), Esc and its x close it, its Tile button (or `g`) tiles. A child
//! module of the workbench.

use std::rc::Rc;

use clerse_protocol::{NodeId, ViewState};
use clerse_theme::components as ui;
use clerse_theme::tokens::{VIEWS_PANEL_GAP, VIEWS_PANEL_W};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, px};

use crate::app::workbench::Workbench;
use crate::viewer;

impl Workbench {
    /// The panel beside the selected chat, while it is open on the canvas.
    pub(crate) fn collection_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let none = || div().into_any_element();
        let Some(l) = self
            .live_ref()
            .filter(|l| l.model.collection_open && self.on_canvas())
        else {
            return none();
        };
        let Some(chat) = self.scene.selected else {
            return none();
        };
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == chat)
            .map(|w| w.rect)
        else {
            return none();
        };
        let rows = viewer::collection(&l.model, viewer::root(&l.model, chat as NodeId));
        let ids: Vec<_> = rows.iter().map(|r| r.view).collect();
        let rows = rows
            .into_iter()
            .map(|r| ui::ViewsRow {
                name: r.name.into(),
                state: viewer::state_word(r.state),
                open: r.state == ViewState::Open,
            })
            .collect();
        let (a, b, c) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let panel = ui::views_panel(
            rows,
            Rc::new(move |i, _, cx| {
                if let Some(&v) = ids.get(i) {
                    a.update(cx, |t, cx| t.open_view(v, cx)).ok();
                }
            }),
            Rc::new(move |_, cx| {
                b.update(cx, |t, cx| t.tile(cx)).ok();
            }),
            Rc::new(move |_, cx| {
                c.update(cx, |t, cx| {
                    if let Some(l) = t.live_mut() {
                        l.model.collection_open = false;
                        l.dirty = true;
                    }
                    cx.notify();
                })
                .ok();
            }),
        );
        // Screen px of the chat's left edge; the panel sits left of it at canvas scale 1, but
        // never over the rail (F verify4 32): a chat near the canvas's left edge has it overlap.
        let cam = self.camera;
        let (x, y) = (cam.pan.x + r.x * cam.zoom, cam.pan.y + r.y * cam.zoom);
        let left = crate::canvas::fit::canvas_rect(0., 0.).x + VIEWS_PANEL_GAP;
        div()
            .debug_selector(|| "views-panel".into())
            .absolute()
            .left(px((x - VIEWS_PANEL_W - VIEWS_PANEL_GAP).max(left)))
            .top(px(y + 24.))
            .child(panel)
            .into_any_element()
    }

    /// A row of the panel: that View opens (undoable when it was closed or hidden) and is the
    /// selected View.
    pub(crate) fn open_view(&mut self, v: clerse_protocol::ViewId, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let calls = viewer::set_state(&mut l.model, v, ViewState::Open, "open view");
        l.send_all(calls);
        l.ui.view_sel = Some(v);
        l.dirty = true;
        cx.notify();
    }
}
