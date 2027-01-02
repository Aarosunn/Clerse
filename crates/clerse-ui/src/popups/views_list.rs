use std::rc::Rc;

use clerse_protocol::{ViewId, ViewState};
use clerse_theme::components as ui;
use clerse_theme::motion::FLASH_MS;
use clerse_theme::tokens::LEFT_POPUP_PAD;
use gpui::{AnyElement, Context, InteractiveElement, IntoElement};

use crate::app::workbench::{FlashAt, Workbench};
use crate::canvas::paint::shown_agent;
use crate::canvas::room::Beside;
use crate::canvas::scene::{Rect, WinId, WinKind};
use crate::popups::open_close::OpenClose;
use crate::viewer::{self, CollectionRow};

#[derive(Default)]
pub(crate) struct ViewsPopup {
    open: OpenClose<WinId>,
    fixture: Option<Vec<CollectionRow>>,
}

impl ViewsPopup {
    pub(crate) fn stands(&self) -> bool {
        self.open.stands()
    }

    #[cfg(test)]
    pub(crate) fn is_drawn(&self) -> bool {
        self.open.shown().is_some()
    }

    #[cfg(test)]
    pub(crate) fn serial(&self) -> Option<usize> {
        self.open.shown().map(|s| s.serial)
    }
}

fn empty_text(branch: bool) -> &'static str {
    if branch {
        "No Views opened from this branch yet."
    } else {
        "No Views yet in this chat."
    }
}

impl Workbench {
    pub(crate) fn shut_left_popups(&mut self) {
        self.views.fixture = None;
        self.views.open.drop_now();
        self.side_list.drop_now();
        self.remote.drop_now();
        self.btw.panel = None;
        if let Some(l) = self.live_mut()
            && l.model.left_popup.is_some()
        {
            l.model.close_left_popup();
            l.dirty = true;
        }
    }

    pub fn show_views_list(&mut self, rows: Vec<CollectionRow>) {
        self.views.fixture = Some(rows);
    }

    pub(crate) fn views_owner(&self) -> Option<WinId> {
        let open = match self.live_ref() {
            Some(l) => l.model.views_open(),
            None => self.views.fixture.is_some(),
        };
        let win = self.scene.selected?;
        (open
            && self.on_canvas()
            && !self.scene.is_expanded()
            && self
                .scene
                .windows
                .iter()
                .any(|w| w.id == win && w.kind == WinKind::Thread))
        .then_some(win)
    }

    pub(crate) fn sync_views_popup(&mut self, cx: &mut Context<Self>) {
        if self.scene.is_expanded() {
            self.views.fixture = None;
            self.views.open.drop_now();
            if let Some(l) = self.live_mut()
                && l.model.views_open()
            {
                l.model.close_left_popup();
                l.dirty = true;
            }
        }
        let owner = self.views_owner();
        let opened = self.sync_left_popup(|t| &mut t.views.open, owner, |_, _| true, |_| {}, cx);
        if let (true, Some(win)) = (opened, owner) {
            self.pan_for_left_popup(win);
        }
    }
}

impl Workbench {
    fn views_rows(&self, win: WinId) -> (Vec<CollectionRow>, bool) {
        match self.live_ref() {
            Some(l) => {
                let branch = l
                    .model
                    .index_of(win as i64)
                    .is_some_and(|i| !l.model.nodes[i].is_chat());
                (
                    viewer::collection(&l.model, &l.win_of_node, &l.sections, win),
                    branch,
                )
            }
            None => (self.views.fixture.clone().unwrap_or_default(), false),
        }
    }

    pub(crate) fn collection_items(
        &self,
        rects: &[(WinId, Rect)],
        beside: &mut Vec<Beside>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(s) = self.views.open.shown() else {
            return vec![];
        };
        let Some((_, r)) = rects.iter().find(|(w, _)| *w == s.of) else {
            return vec![];
        };
        let (rows, branch) = self.views_rows(s.of);
        let ids: Vec<ViewId> = rows.iter().map(|r| r.view).collect();
        let rows = rows
            .into_iter()
            .map(|r| ui::ViewsRow {
                state: r.says().into(),
                name: r.name.into(),
                lit: r.state == ViewState::Open,
                dim: r.state == ViewState::Closed,
            })
            .collect();
        let (a, b) = (cx.entity().downgrade(), cx.entity().downgrade());
        let agent = shown_agent(&self.windows, s.of, cx);
        let body = ui::views_list(
            rows,
            empty_text(branch),
            agent,
            Rc::new(move |i, _, cx| {
                if let Some(&v) = ids.get(i) {
                    a.update(cx, |t, cx| t.open_view(v, cx)).ok();
                }
            }),
            Rc::new(move |_, cx| {
                b.update(
                    cx,
                    super::super::app::workbench::Workbench::close_views_list,
                )
                .ok();
            }),
        );
        let look = ui::LeftPopupLook {
            reveal: ("views-list", s.serial).into(),
            closing: s.closing,
            lit: false,
            pad: LEFT_POPUP_PAD,
            agent,
        };
        let shell = self.place_left_popup(s.of, *r, look, body, beside);
        vec![
            shell
                .debug_selector(|| "views-panel".into())
                .into_any_element(),
        ]
    }

    pub(crate) fn close_views_list(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.model.close_left_popup();
            l.dirty = true;
        }
        self.views.fixture = None;
        cx.notify();
    }

    pub(crate) fn open_view(&mut self, v: ViewId, cx: &mut Context<Self>) {
        let from = self
            .views
            .open
            .shown()
            .map(|s| s.of)
            .or(self.scene.selected);
        let Some(l) = self.live_mut() else {
            return;
        };
        let calls = viewer::set_state(&mut l.model, v, ViewState::Open, "open view");
        l.send_all(calls);
        crate::views::window::reveal(l, v);
        l.ui.view_sel = Some(v);
        let tiled = (l.model.views.iter()).any(|x| x.id == v && x.place.is_none());
        let tiled = crate::views::window::window_of(l, v).filter(|_| tiled);
        l.dirty = true;
        if from.is_none_or(|from| !self.show_abroad(v, from, cx)) {
            if let Some(key) = tiled {
                self.light_views(key);
            }
            self.flash_window(FlashAt::Window(viewer::view_win(v)), FLASH_MS, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::empty_text;

    #[test]
    fn an_empty_list_says_whose_it_is() {
        assert_eq!(empty_text(false), "No Views yet in this chat.");
        assert_eq!(empty_text(true), "No Views opened from this branch yet.");
    }
}
