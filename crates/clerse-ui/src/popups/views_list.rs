use std::rc::Rc;

use clerse_protocol::{ViewId, ViewState};
use clerse_theme::components as ui;
use clerse_theme::motion::FLASH_MS;
use clerse_theme::tokens::{LEFT_POPUP_PAD, u};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div};

use crate::app::workbench::{FlashAt, Workbench};
use crate::canvas::room::Beside;
use crate::canvas::scene::{Rect, WinId, WinKind};
use crate::popups::{after_close, popup_beside};
use crate::viewer::{self, CollectionRow};

#[derive(Clone, Copy)]
struct Shown {
    win: WinId,
    serial: usize,
    closing: bool,
}

#[derive(Default)]
pub(crate) struct ViewsPopup {
    shown: Option<Shown>,
    serial: usize,
    fixture: Option<Vec<CollectionRow>>,
}

impl ViewsPopup {
    pub(crate) fn stands(&self) -> bool {
        self.shown.is_some_and(|s| !s.closing)
    }

    #[cfg(test)]
    pub(crate) fn is_drawn(&self) -> bool {
        self.shown.is_some()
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
        self.views.shown = None;
        self.side_list.drop_now();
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
            self.views.shown = None;
            if let Some(l) = self.live_mut()
                && l.model.views_open()
            {
                l.model.close_left_popup();
                l.dirty = true;
            }
        }
        let owner = self.views_owner();
        match (owner, self.views.shown) {
            (Some(win), Some(s)) if !s.closing => {
                self.views.shown = Some(Shown { win, ..s });
            }
            (Some(win), _) => {
                self.views.serial += 1;
                let serial = self.views.serial;
                self.views.shown = Some(Shown {
                    win,
                    serial,
                    closing: false,
                });
                self.pan_for_left_popup(win);
            }
            (None, Some(s)) if !s.closing => {
                self.views.shown = Some(Shown { closing: true, ..s });
                after_close(cx, move |t| {
                    if t.views
                        .shown
                        .is_some_and(|n| n.serial == s.serial && n.closing)
                    {
                        t.views.shown = None;
                    }
                });
            }
            _ => {}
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
        let Some(s) = self.views.shown else {
            return vec![];
        };
        let Some((_, r)) = rects.iter().find(|(w, _)| *w == s.win) else {
            return vec![];
        };
        let r = self.under_tab(s.win, *r);
        let chat = gpui::Bounds::new(gpui::point(r.x, r.y), gpui::size(r.w, r.h));
        let (rows, branch) = self.views_rows(s.win);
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
        let body = ui::views_list(
            rows,
            empty_text(branch),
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
        let (top, max_h) = ui::left_popup_place(chat);
        let reveal = ("views-list", s.serial);
        let shell = if self.scene.expanded.is_some_and(|e| e.win == s.win) {
            div()
                .absolute()
                .left(u(r.x + ui::LEFT_POPUP_INSIDE_INSET))
                .top(u(top))
                .child(ui::left_popup_inside(
                    reveal,
                    s.closing,
                    false,
                    Some(max_h),
                    LEFT_POPUP_PAD,
                    body,
                ))
        } else {
            let o = ui::left_popup_origin(ui::left_popup_rect(chat, top, 0.));
            let reach = ui::Reached::default();
            beside.push(popup_beside(
                s.win,
                r,
                ui::Hang::Down(top),
                s.closing,
                &reach,
            ));
            div()
                .absolute()
                .left(u(o.x))
                .top(u(o.y))
                .child(ui::left_popup(
                    reveal,
                    s.closing,
                    false,
                    Some(max_h),
                    LEFT_POPUP_PAD,
                    &reach,
                    body,
                ))
        };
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
        let from = self.views.shown.map(|s| s.win).or(self.scene.selected);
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
