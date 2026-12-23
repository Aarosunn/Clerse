use gpui::Context;

use crate::app::workbench::Workbench;
use crate::canvas::scene::WinId;

impl Workbench {
    pub(crate) fn minimise(&mut self, id: WinId, cx: &mut Context<Self>) {
        self.pick_view(id, cx);
        if let Some(l) = self.live_mut() {
            if let Some(v) = crate::viewer::view_of_win(id) {
                let calls = crate::viewer::set_state(
                    &mut l.model,
                    v,
                    clerse_protocol::ViewState::Minimised,
                    "minimise view",
                );
                l.send_all(calls);
            }
            l.dirty = true;
            cx.notify();
        }
    }
}
