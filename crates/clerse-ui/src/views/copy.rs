use std::path::Path;

use clerse_protocol::{NodeId, ViewId, ViewState};
use gpui::Context;

use super::window;
use crate::app::workbench::Workbench;
use crate::canvas::placement::hardly_seen;
use crate::canvas::scene::WinId;
use crate::chat::live::Live;
use crate::viewer::copy_folder::branch_of_main_folder;
use crate::viewer::{state_call, view_win};

struct CardToShow {
    view: ViewId,
    is_here: bool,
    is_open: bool,
    is_loose: bool,
}

impl Live {
    fn card_to_show(&self, from: WinId, path: &str) -> Option<CardToShow> {
        let here = self.section_of(from as NodeId);
        let cards = self.model.cards_of_copies().filter(|(of, _)| *of == path);
        let on_canvas = cards.filter_map(|(_, v)| {
            Some(CardToShow {
                view: v.id,
                is_here: *self.section_of_copy_card.get(&v.id)? == here,
                is_open: v.state == ViewState::Open,
                is_loose: v.place.is_some(),
            })
        });
        on_canvas.max_by_key(|card| (card.is_here, card.is_open))
    }

    pub(crate) fn ask_for_copies(&mut self) {
        if !self.model.open_copy_cards().is_empty() {
            self.model.look_at_copies_again();
            let mut calls = self.model.copies_to_read();
            calls.extend(self.model.copies_request());
            self.send_all(calls);
            self.dirty = true;
        }
    }
}

impl Workbench {
    pub(crate) fn open_copy(&mut self, from: WinId, path: &str, cx: &mut Context<Self>) {
        self.leave_full_screen(cx);
        let Some(l) = self.live_mut() else {
            return;
        };
        l.dirty = true;
        cx.notify();
        let Some(card) = l.card_to_show(from, path) else {
            let chat = l.line_in(from) as NodeId;
            let calls = l.model.new_copy_card(chat, path);
            return l.send_all(calls);
        };
        if !card.is_open {
            l.send_all(vec![state_call(card.view, ViewState::Open)]);
        }
        window::reveal(l, card.view);
        let out_of_sight = || self.is_out_of_sight(card.view).unwrap_or(card.is_loose);
        if !card.is_here || out_of_sight() {
            self.go_to_card(card.view, cx);
        }
    }

    fn is_out_of_sight(&self, drawn: ViewId) -> Option<bool> {
        let canvas = self.last_canvas?;
        let win = (self.scene.windows.iter()).find(|w| w.id == view_win(drawn))?;
        let camera = self.target_camera();
        let at = ((camera.pan.x, camera.pan.y), camera.zoom);
        Some(hardly_seen(self.at_rest(win.section, win.rect), at, canvas))
    }

    pub(crate) fn read_open_copies(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let calls = l.model.copies_to_read();
        l.send_all(calls);
        for path in l.model.copies_going_in() {
            Self::merge_where_it_goes(path, cx);
        }
    }

    fn merge_where_it_goes(path: String, cx: &mut Context<Self>) {
        let of = path.clone();
        let look = cx
            .background_executor()
            .spawn(async move { branch_of_main_folder(Path::new(&of)) });
        let merge = async move |t: gpui::WeakEntity<Self>, cx: &mut gpui::AsyncApp| {
            let into = look.await;
            t.update(cx, |t, cx| {
                let Some(l) = t.live_mut() else { return };
                let calls = l.model.merge_copy(&path, into);
                l.send_all(calls);
                l.dirty = true;
                cx.notify();
            })
            .ok();
        };
        cx.spawn(merge).detach();
    }

    pub(crate) fn look_where_copies_go(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.live_ref().filter(|_| self.in_front) else {
            return;
        };
        let open = l.model.open_copy_cards();
        if open.is_empty() {
            return;
        }
        let look = cx.background_executor().spawn(async move {
            let into = |path: String| Some((branch_of_main_folder(Path::new(&path))?, path));
            open.into_iter().filter_map(into).collect::<Vec<_>>()
        });
        let show = async move |t: gpui::WeakEntity<Self>, cx: &mut gpui::AsyncApp| {
            let found = look.await;
            t.update(cx, |t, cx| {
                let Some(l) = t.live_mut() else { return };
                let changed = (found.into_iter()).fold(false, |any, (into, path)| {
                    l.model.copy_goes_into(&path, into) | any
                });
                if changed {
                    l.dirty = true;
                    cx.notify();
                }
            })
            .ok();
        };
        cx.spawn(show).detach();
    }
}
