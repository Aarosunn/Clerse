//! Chats on the canvas: a chat window's x closes the chat (off the canvas,
//! kept in the Hub). No confirm: `u` takes it back (`Model::close_chat`). Impls on the workbench.

use clerse_protocol::NodeId;
use gpui::{Context, Window};

use crate::app::workbench::{FieldAt, Workbench};
use crate::canvas::scene::WinId;

impl Workbench {
    /// Whose composer history the input steps through: the chat (root node) of the window the
    /// composer is in, so a chat and its branches share one list. Fixtures: the
    /// window itself.
    pub(crate) fn history_key(&self) -> WinId {
        let win = self.composer_win.unwrap_or(crate::derive::EMPTY_WIN);
        let Some(l) = self.live_ref() else {
            return win;
        };
        crate::btw::root_of(&l.model.nodes, win as NodeId) as WinId
    }

    /// The x of chat window `id` (its root node), one `/clear` cut loose too. A branch has none: it
    /// is minimised.
    pub(crate) fn close_window(&mut self, id: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| {
            let node = id as NodeId;
            let m = &mut l.model;
            if !m.nodes.iter().any(|n| n.id == node && n.is_chat()) {
                return;
            }
            let calls = m.close_chat(node);
            l.send_all(calls);
            l.dirty = true;
        });
        // The camera goes there once, when the chat is gone (`section::chats_changed`), not first
        // for the new selection.
        self.keep_camera = self
            .live_ref()
            .is_some_and(|l| l.model.left == Some(id as NodeId));
        cx.notify();
    }
}

// ---- the crumb's chat switcher (rows and keys in `app::switcher`)

use std::rc::Rc;

use gpui::{AnyElement, IntoElement, div};

use crate::app::switcher;
use crate::canvas::scene::Rect;
use clerse_theme::tokens::SWITCHER_TOP;

/// A dismiss this soon after opening was the second click of a double click on the title.
const DOUBLE_CLICK_MS: f64 = 400.;

impl Workbench {
    /// Live canvas only: a click on the crumb's chat title toggles the list; a double click
    /// closes it and renames the chat it shows, there.
    pub(crate) fn switcher_handler(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<clerse_theme::components::ThreadHandler> {
        self.live_ref()?;
        let this = cx.entity().downgrade();
        Some(Rc::new(move |clicks, w, cx| {
            this.update(cx, |t, cx| {
                // The crumb occludes the canvas press that would focus the workbench.
                w.focus(&t.focus);
                if clicks >= 2 {
                    t.rename_chat(w, cx);
                } else {
                    t.toggle_switcher();
                }
                cx.notify();
            })
            .ok();
        }))
    }

    /// Close the list and edit the chat's name in the crumb: the selected branch's chat's, whose
    /// name stands there.
    fn rename_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher = None;
        let root = self.live_ref().and_then(|l| {
            let win = (self.scene.selected).map(|w| w as NodeId);
            Some(crate::btw::root_of(
                &l.model.nodes,
                win.or(l.model.selected)?,
            ))
        });
        if let Some(root) = root {
            self.start_chat_rename(root, FieldAt::Crumb, window, cx);
        }
    }

    fn toggle_switcher(&mut self) {
        self.switcher_at = self.now_ms();
        let rows = switcher::rows(&self.scene);
        self.switcher = match self.switcher {
            Some(_) => None,
            None if rows.is_empty() || !self.on_canvas() => None,
            None => Some(rows.iter().position(|r| r.current).unwrap_or(0)),
        };
    }

    /// The open list under the crumb (an empty element while it is closed).
    pub(crate) fn switcher_overlay(&self, c: Rect, cx: &mut Context<Self>) -> AnyElement {
        let Some(cursor) = self.switcher.filter(|_| self.on_canvas()) else {
            return div().into_any_element();
        };
        let rows = switcher::rows(&self.scene);
        let (a, b) = (cx.entity().downgrade(), cx.entity().downgrade());
        switcher::list(
            &rows,
            cursor.min(rows.len().saturating_sub(1)),
            (c.x, c.y + SWITCHER_TOP, c.w),
            Rc::new(move |i, w, cx| {
                a.update(cx, |t, cx| t.switcher_pick(i, w, cx)).ok();
            }),
            // The list opens under the pointer, so its backdrop takes a double click's second
            // click: that one renames, as a double click on the title does.
            Rc::new(move |w, cx| {
                b.update(cx, |t, cx| {
                    if t.now_ms() - t.switcher_at < DOUBLE_CLICK_MS {
                        t.rename_chat(w, cx);
                    }
                    t.switcher = None;
                    cx.notify();
                })
                .ok();
            }),
        )
    }

    /// Keys while the list is open: arrows / j k move, Enter picks, Esc closes; the rest close
    /// it too, so nothing reaches the canvas behind it.
    pub(crate) fn switcher_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cursor) = self.switcher else {
            return;
        };
        let n = switcher::rows(&self.scene).len();
        match (key, switcher::step(cursor, n, key)) {
            (_, Some(next)) => self.switcher = Some(next),
            ("enter", _) => return self.switcher_pick(cursor, window, cx),
            _ => self.switcher = None,
        }
        cx.notify();
    }

    /// Select chat row `i` (its newest reply) and close the list. The camera shows the chat whole
    /// (UX page: `CHS.select(C); window.__demo.fitCur()`), at the zoom held if that can be read.
    fn switcher_pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher = None;
        let Some(row) = switcher::rows(&self.scene).get(i).cloned() else {
            return cx.notify();
        };
        // As a click on its window: the chat's newest reply, where a prompt continues it.
        self.with_live(window, cx, |l| {
            let pick =
                crate::btw::pick_node(&l.model.nodes, &l.win_of_node, l.model.selected, row.win);
            l.model.select(pick.or(Some(row.win as NodeId)));
            l.dirty = true;
        });
        let section = (self.scene.windows.iter())
            .find(|w| w.id == row.win)
            .and_then(|w| w.section);
        if let Some(s) =
            (self.live_ref()).and_then(|l| l.sections.iter().find(|s| Some(s.id) == section))
        {
            self.section_fit = Some((s.footprint(), true));
        }
        cx.notify();
    }
}
