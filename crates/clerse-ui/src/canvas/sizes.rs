//! A new chat's size follows the canvas (preview `homeSize`, measured when the chat is made);
//! a chat already laid out keeps its size (`UiState::chat_size`). Impls on the workbench.

use gpui::Window;

use crate::app::chrome;
use crate::app::workbench::{Source, Workbench};
use crate::canvas::camera::home_size;
use crate::canvas::paint::size_f;

impl Workbench {
    /// Before each derive: measure a new chat's size from the canvas. A change re-derives, so
    /// the empty project's "New chat" follows the canvas; chats already laid out keep theirs.
    pub(crate) fn measure_new_chat(&mut self, window: &Window) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let (w, h) = size_f(window.viewport_size());
        if w <= 0. || h <= 0. {
            return;
        }
        let size = Some(home_size(chrome::canvas_rect(w, h)));
        if l.ui.new_chat_size != size {
            l.ui.new_chat_size = size;
            l.dirty = true;
        }
    }
}
