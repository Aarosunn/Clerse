//! Going to another window on the canvas (M51 the branch point chip, M55 "also edited in X"):
//! the camera follows the selection, so a jump selects.

use super::*;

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
        if let Some(e) = self.windows.get(&win).cloned() {
            e.update(cx, |t, cx| {
                t.ring_at = Some(clerse_theme::components::now_ms());
                cx.notify();
            });
        }
        if let Some(l) = self.live_mut() {
            l.model.select(Some(win as clerse_protocol::NodeId));
            l.dirty = true;
        }
        cx.notify();
    }
}
