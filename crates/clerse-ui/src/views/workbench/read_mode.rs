//! Read mode (V010-SPEC 8), a child module of the workbench: what the Reader's clicks and Esc
//! do. Reading a branch is selecting it (the Reader shows the selected thread); its "from turn
//! N" header and Esc select the reply it left from; a second Esc leaves read mode.

use gpui::{Context, Window};

use super::Workbench;
use super::reader::ReaderEvent;
use super::window::WinEvent;
use crate::scene::WinId;
use crate::state::View;

impl Workbench {
    /// The Reader's own events (the rest are the canvas's and handled where it calls this).
    pub(super) fn reader_event(
        &mut self,
        e: ReaderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match e {
            // A press on a View in a column picks it (its tab lights), as on the canvas.
            ReaderEvent::Win(WinEvent::Select(id)) => {
                self.pick_view(id);
                cx.notify();
            }
            ReaderEvent::Win(ev) => self.win_event(ev, window, cx),
            ReaderEvent::ReadBranch(win) => self.read_window(win, cx),
            ReaderEvent::Back => {
                self.reader_back(cx);
            }
            ReaderEvent::OpenView(v) => self.open_view(v, cx),
            ReaderEvent::TogglePins => {
                if let Some(l) = self.live_mut() {
                    l.model.collection_open = !l.model.collection_open;
                    l.dirty = true;
                }
                cx.notify();
            }
            ReaderEvent::Tile => self.tile(cx),
            ReaderEvent::Rail(_)
            | ReaderEvent::Composer(_)
            | ReaderEvent::Ui(_)
            | ReaderEvent::Copy(..)
            | ReaderEvent::Edit(..)
            | ReaderEvent::Tool(..) => {}
        }
    }

    /// Read chat or branch window `win`: its message is selected (the selection when it is in
    /// that window, else its newest reply) and read mode shows it.
    pub(super) fn read_window(&mut self, win: WinId, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        if let Some(n) =
            super::btw::pick_node(&l.model.nodes, &l.win_of_node, l.model.selected, win)
        {
            l.model.select(Some(n));
        }
        l.model.view = View::Reader;
        l.dirty = true;
        cx.notify();
    }

    /// Reading a branch: back to the window it leaves from, on that window's newest reply (where
    /// a prompt continues it; the fork reply would start another fork). False when no branch is
    /// read.
    fn reader_back(&mut self, cx: &mut Context<Self>) -> bool {
        let from = self.reader.as_ref().and_then(|r| {
            let t = &r.read(cx).scene.thread;
            t.from.as_ref().map(|f| f.node)
        });
        let (Some(n), Some(l)) = (from, self.live_mut()) else {
            return false;
        };
        let tip = l
            .win_of_node
            .get(&n)
            .and_then(|&w| super::btw::pick_node(&l.model.nodes, &l.win_of_node, None, w));
        l.model.select(tip.or(Some(n)));
        l.dirty = true;
        cx.notify();
        true
    }

    /// Esc in read mode: the collection panel closes; else a read branch goes back to its
    /// parent; else read mode ends (as `c`).
    pub(super) fn reader_escape(&mut self, cx: &mut Context<Self>) {
        if self.live_ref().is_some_and(|l| l.model.collection_open) {
            if let Some(l) = self.live_mut() {
                l.model.collection_open = false;
                l.dirty = true;
            }
        } else if !self.reader_back(cx)
            && let Some(l) = self.live_mut()
        {
            l.model.view = View::Canvas;
            l.dirty = true;
        }
        cx.notify();
    }
}
