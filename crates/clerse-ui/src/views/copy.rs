use std::path::{Path, PathBuf};

use clerse_protocol::{NodeId, ViewId, ViewState};
use gpui::Context;

use super::window;
use crate::app::workbench::Workbench;
use crate::canvas::placement::hardly_seen;
use crate::canvas::scene::WinId;
use crate::viewer::copy_folder::branch_of_main_folder;
use crate::viewer::{state_call, view_win};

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
            let on_this_disk = l.model.on_this_disk(Path::new(&path)).ok();
            Self::merge_where_it_goes(path, on_this_disk, cx);
        }
    }

    fn merge_where_it_goes(path: String, on_this_disk: Option<PathBuf>, cx: &mut Context<Self>) {
        let look = cx
            .background_executor()
            .spawn(async move { branch_of_main_folder(&on_this_disk?) });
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
        let here = |path: String| Some((l.model.on_this_disk(Path::new(&path)).ok()?, path));
        let open: Vec<_> = (l.model.open_copy_cards().into_iter())
            .filter_map(here)
            .collect();
        if open.is_empty() {
            return;
        }
        let look = cx.background_executor().spawn(async move {
            let into = |(here, path): (PathBuf, _)| Some((branch_of_main_folder(&here)?, path));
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
