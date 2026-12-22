//! What happens once a window has stopped drawing: it lets go of the room its last frames were
//! made in, and the app may do the same with its own ([`App::on_quiet`]). A frame that only runs
//! live painters (`elements/live.rs`) does not count as drawing: a mark can move for hours.

use crate::{App, Frame, TaffyLayoutEngine, Window, key_dispatch::DispatchTree, window::ELEMENT_ARENA};
use std::{mem, rc::Rc, time::Duration};

/// See [`App::on_quiet`].
pub(crate) type OnQuiet = (Duration, Rc<dyn Fn(&mut App)>);

/// Whether a window's end of drawing is waited for.
#[derive(Default)]
pub(crate) struct QuietWatch {
    waiting: bool,
    drawn: bool,
}

impl App {
    /// Has `then` run each time a window has not been drawn for `after`, once its own room is freed.
    pub fn on_quiet(&mut self, after: Duration, then: impl Fn(&mut App) + 'static) {
        self.on_quiet = Some((after, Rc::new(then)));
    }
}

impl Window {
    /// The window was drawn: waits until it no longer is, unless that is already waited for.
    pub(crate) fn wait_for_quiet(&mut self, cx: &mut App) {
        let Some((after, then)) = cx.on_quiet.clone() else {
            return;
        };
        self.quiet.drawn = true;
        if mem::replace(&mut self.quiet.waiting, true) {
            return;
        }
        self.spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(after).await;
                let quiet = cx.update(|window, cx| {
                    let quiet = !mem::take(&mut window.quiet.drawn);
                    if quiet {
                        window.quiet.waiting = false;
                        window.free_frame_room();
                        then(cx);
                    }
                    quiet
                });
                if quiet.unwrap_or(true) {
                    return; // or the window is gone
                }
            }
        })
        .detach();
    }

    /// The lists a frame is made in keep the size of the largest one drawn, and the last frame's are
    /// there beside those of the frame on screen. The next frame makes them again.
    fn free_frame_room(&mut self) {
        self.layout_engine = Some(TaffyLayoutEngine::new());
        let tree = DispatchTree::new(
            self.next_frame.dispatch_tree.keymap.clone(),
            self.next_frame.dispatch_tree.action_registry.clone(),
        );
        self.next_frame = Frame::new(tree);
        ELEMENT_ARENA.with_borrow_mut(|arena| arena.free());
    }

    /// Elements the window has room to lay out, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn layout_room(&self) -> usize {
        self.layout_engine.as_ref().map_or(0, |e| e.room())
    }
}
