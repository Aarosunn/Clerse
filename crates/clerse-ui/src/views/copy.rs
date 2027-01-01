use std::path::Path;

use clerse_protocol::NodeId;
use gpui::Context;

use super::window;
use crate::app::workbench::Workbench;
use crate::canvas::scene::WinId;
use crate::chat::live::Live;
use crate::viewer::copy_folder::branch_of_main_folder;

impl Live {
    pub(crate) fn ask_for_copies(&mut self) {
        if !self.model.open_copy_cards().is_empty() {
            let ask = self.model.copies_request();
            self.send_all(ask.into_iter().collect());
        }
    }
}

impl Workbench {
    pub(crate) fn open_copy(&mut self, from: WinId, path: &str, cx: &mut Context<Self>) {
        self.leave_full_screen(cx);
        let Some(l) = self.live_mut() else {
            return;
        };
        let chat = l.line_in(from) as NodeId;
        let (held, calls) = l.model.open_copy(chat, path);
        l.send_all(calls);
        if let Some(v) = held {
            window::reveal(l, v);
        }
        l.dirty = true;
        if let Some(v) = held {
            self.show_abroad(v, from, cx);
        }
        cx.notify();
    }

    pub(crate) fn read_open_copies(&mut self) {
        if let Some(l) = self.live_mut() {
            let calls = l.model.copies_to_read();
            l.send_all(calls);
        }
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
