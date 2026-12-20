//! Going to another window on the canvas (M51 the branch point chip, M55 "also edited in X"):
//! the camera follows the selection, so a jump selects.

use clerse_protocol::{AsideId, NodeId};
use clerse_theme::motion::FLASH_MS as WINDOW_FLASH_MS;

use super::*;

/// A window to light once it is on the canvas: the daemon may still be making it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlashAt {
    Window(WinId),
    /// The View card of tool `.1` of reply `.0`.
    Tool(NodeId, usize),
    /// The branch turned out of this btw.
    Aside(AsideId),
}

/// A jump whose window has not been lit yet.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingFlash {
    at: FlashAt,
    /// How long the page keeps the flash's class on it.
    hold_ms: u64,
    /// Dropped after this: the window never came (a refused call).
    until_ms: f64,
}

/// How long a jump waits for its window.
const PENDING_FLASH_MS: f64 = 5000.;

/// How long a message stays lit after a jump to it (ux.html `flashEl`).
const FLASH_MS: u64 = 1400;

impl Workbench {
    /// The branch point chip of branch `win`: select the message it forks, scroll it into view
    /// and light it for a moment (M51).
    pub(crate) fn jump_to_branch_point(
        &mut self,
        win: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((from, item, _)) =
            crate::derive::branch_point(&self.scene.windows, &self.scene.links, win)
        else {
            return;
        };
        if let Some(l) = self.live_mut() {
            if let Some(node) = l.node_of_item.get(&(from, item)).copied() {
                l.model.select(Some(node));
            }
            l.dirty = true;
        }
        self.scroll_to(from, item, cx);
        self.flash(from, item, window, cx);
        cx.notify();
    }

    /// Light message `item` of `win`, then put it out.
    fn flash(&mut self, win: WinId, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.windows.get(&win).cloned() else {
            return;
        };
        e.update(cx, |t, cx| {
            t.flash = Some(item);
            cx.notify();
        });
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(FLASH_MS))
                .await;
            e.update(cx, |t, cx| {
                if t.flash == Some(item) {
                    t.flash = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// "also edited in X": select window `win` (its first message) so the camera shows it (M55).
    pub(crate) fn go_to_window(&mut self, win: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.model.select(Some(win as clerse_protocol::NodeId));
            l.dirty = true;
        }
        let branch = (self.scene.windows.iter())
            .any(|w| w.id == win && w.kind == crate::canvas::scene::WinKind::Thread && !w.chat);
        if branch {
            self.flash_window(FlashAt::Window(win), WINDOW_FLASH_MS, cx);
        }
        cx.notify();
    }

    /// Light the window `at` names as soon as it is drawn (`flashEl` on a branch or a View).
    pub(crate) fn flash_window(&mut self, at: FlashAt, hold_ms: u64, cx: &mut Context<Self>) {
        self.pending_flash = Some(PendingFlash {
            at,
            hold_ms,
            until_ms: clerse_theme::components::now_ms() + PENDING_FLASH_MS,
        });
        self.sync_window_flash(cx);
        cx.notify();
    }

    /// Light the pending jump's window once it exists. Called every frame.
    pub(crate) fn sync_window_flash(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.pending_flash else {
            return;
        };
        let win = match (p.at, self.live_ref()) {
            (FlashAt::Window(w), _) => Some(w),
            (FlashAt::Tool(node, t), Some(l)) => {
                crate::viewer::find_tool(&l.model, node, t).map(crate::viewer::view_win)
            }
            (FlashAt::Aside(id), Some(l)) => (l.model.asides.iter())
                .find(|a| a.id == id)
                .and_then(|a| a.branch_node_id)
                .and_then(|n| l.win_of_node.get(&n).copied()),
            (_, None) => None,
        };
        let drawn = win
            .filter(|&w| self.scene.windows.iter().any(|x| x.id == w))
            .and_then(|w| self.windows.get(&w).cloned());
        if let Some(e) = drawn {
            self.pending_flash = None;
            e.update(cx, |t, cx| {
                t.light(p.hold_ms);
                cx.notify();
            });
        } else if clerse_theme::components::now_ms() > p.until_ms {
            self.pending_flash = None;
        }
    }
}
