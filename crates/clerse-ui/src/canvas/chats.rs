use clerse_protocol::NodeId;
use gpui::{Context, Window};

use crate::app::workbench::{FieldAt, Workbench};
use crate::canvas::scene::WinId;

impl Workbench {
    pub(crate) fn history_key(&self, win: Option<WinId>) -> WinId {
        let win = win.unwrap_or(crate::derive::EMPTY_WIN);
        let Some(l) = self.live_ref() else {
            return win;
        };
        crate::btw::root_of(&l.model, win as NodeId) as WinId
    }

    pub(crate) fn toggle_pin(&mut self, id: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| {
            let calls = l.model.toggle_pin(id as NodeId);
            l.send_all(calls);
        });
    }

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
        self.keep_camera = self
            .live_ref()
            .is_some_and(|l| l.model.left == Some(id as NodeId));
        cx.notify();
    }
}

use std::rc::Rc;

use gpui::{AnyElement, IntoElement, div};

use crate::app::switcher;
use crate::canvas::scene::Rect;
use clerse_theme::tokens::SWITCHER_TOP;

const DOUBLE_CLICK_MS: f64 = 400.;

impl Workbench {
    pub(crate) fn switcher_clicked(
        &mut self,
        clicks: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        w.focus(&self.focus);
        if clicks >= 2 {
            self.rename_chat(w, cx);
        } else {
            self.toggle_switcher();
        }
        cx.notify();
    }

    fn rename_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher = None;
        let root = self.live_ref().and_then(|l| {
            let win = (self.scene.selected).map(|w| w as NodeId);
            Some(crate::btw::root_of(&l.model, win.or(l.model.selected)?))
        });
        if let Some(root) = root {
            self.start_chat_rename(root, FieldAt::Crumb, window, cx);
        }
    }

    pub(crate) fn read_switcher(&mut self) {
        self.switcher_away = self.live_ref().map_or_default(|l| l.model.away());
    }

    fn toggle_switcher(&mut self) {
        self.switcher_opened_at = self.now_ms();
        self.switcher_keyed = false;
        let rows = switcher::rows(&self.scene);
        self.switcher = match self.switcher {
            Some(_) => None,
            None if rows.is_empty() || !self.on_canvas() => None,
            None => Some(rows.iter().position(|r| r.current).unwrap_or(0)),
        };
        if self.switcher.is_some() {
            self.read_switcher();
            if let Some(l) = self.live_mut() {
                let lists = l.model.other_folders();
                l.send_all(lists);
            }
        }
    }

    pub(crate) fn switcher_overlay(&self, c: Rect, cx: &mut Context<Self>) -> AnyElement {
        let Some(cursor) = self.switcher.filter(|_| self.on_canvas()) else {
            return div().into_any_element();
        };
        let rows = switcher::rows(&self.scene);
        let (a, b) = (cx.entity().downgrade(), cx.entity().downgrade());
        switcher::list(
            &rows,
            &self.switcher_away,
            (self.switcher_keyed).then(|| cursor.min(self.switcher_len().saturating_sub(1))),
            Rect {
                y: c.y + SWITCHER_TOP,
                h: c.h - 2. * SWITCHER_TOP,
                ..c
            },
            Rc::new(move |i, w, cx| {
                a.update(cx, |t, cx| t.switcher_pick(i, w, cx)).ok();
            }),
            Rc::new(move |w, cx| {
                b.update(cx, |t, cx| {
                    if t.now_ms() - t.switcher_opened_at < DOUBLE_CLICK_MS {
                        t.rename_chat(w, cx);
                    }
                    t.switcher = None;
                    cx.notify();
                })
                .ok();
            }),
        )
    }

    fn switcher_len(&self) -> usize {
        switcher::rows(&self.scene).len() + self.switcher_away.shown().count()
    }

    pub(crate) fn switcher_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cursor) = self.switcher else {
            return;
        };
        let n = self.switcher_len();
        match (key, switcher::step(cursor, n, key)) {
            (_, Some(next)) => {
                self.switcher = Some(next);
                self.switcher_keyed = true;
            }
            ("enter", _) => return self.switcher_pick(cursor, window, cx),
            _ => self.switcher = None,
        }
        cx.notify();
    }

    fn switcher_pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher = None;
        let rows = switcher::rows(&self.scene);
        let Some(row) = rows.get(i).cloned() else {
            let picked = self.switcher_away.shown().nth(i - rows.len());
            if let Some(chat) = picked.map(|c| c.chat) {
                self.with_live(window, cx, |l| {
                    let calls = l.model.open_here(chat);
                    l.send_all(calls);
                });
            }
            return cx.notify();
        };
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
