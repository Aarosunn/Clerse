//! What happens once a window has stopped drawing, or draws no more than a tick now and then (a
//! running turn's seconds): it lets go of the room its last frames were made in, and the app may do
//! the same with its own ([`App::on_quiet`]). A frame that only runs live painters
//! (`elements/live.rs`) does not count as drawing: a mark can move for hours.

use crate::{
    App, Frame, TaffyLayoutEngine, Window, key_dispatch::DispatchTree, window::ELEMENT_ARENA,
};
use std::{
    mem,
    rc::Rc,
    time::{Duration, Instant},
};

/// See [`App::on_quiet`].
pub(crate) type OnQuiet = (Duration, Rc<dyn Fn(&mut App)>);

/// More frames than this in a second are work, not ticks.
const TICKS_PER_SECOND: f32 = 2.;

/// A window whose picture has not been painted for this long is still.
const STILL: Duration = Duration::from_secs(2);

/// A window's wait for the end of its work.
#[derive(Default)]
pub(crate) struct QuietWatch {
    waiting: bool,
    /// There was work since the room was last freed.
    worked: bool,
    /// Frames since the last look.
    drawn: u32,
    waiting_for_still: bool,
    /// When the picture was last painted, by live painters or after an input too.
    painted_at: Option<Instant>,
}

impl App {
    /// Has `then` run each time a window has hardly been drawn for `after` following some work, once
    /// its own room is freed.
    pub fn on_quiet(&mut self, after: Duration, then: impl Fn(&mut App) + 'static) {
        self.on_quiet = Some((after, Rc::new(then)));
    }
}

impl Window {
    /// The window was drawn: from now on it is looked at every so often, until it no longer is.
    pub(crate) fn wait_for_quiet(&mut self, cx: &mut App) {
        let Some((after, then)) = cx.on_quiet.clone() else {
            return;
        };
        self.quiet.drawn += 1;
        if mem::replace(&mut self.quiet.waiting, true) {
            return;
        }
        self.quiet.worked = true;
        self.spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(after).await;
                let ended = cx.update(|window, cx| {
                    let drawn = mem::take(&mut window.quiet.drawn);
                    if drawn as f32 > TICKS_PER_SECOND * after.as_secs_f32() {
                        window.quiet.worked = true;
                    } else if mem::take(&mut window.quiet.worked) {
                        window.free_frame_room();
                        then(cx);
                    }
                    window.quiet.waiting = drawn > 0;
                    drawn == 0
                });
                if ended.unwrap_or(true) {
                    return; // or the window is gone
                }
            }
        })
        .detach();
    }

    /// The picture was painted: once it no longer is, not even by live painters, the platform frees
    /// what it paints with.
    pub(crate) fn wait_for_still(&mut self, cx: &mut App) {
        self.quiet.painted_at = Some(crate::motion_now());
        if mem::replace(&mut self.quiet.waiting_for_still, true) {
            return;
        }
        self.spawn(cx, async move |cx| {
            let mut left = STILL;
            while !left.is_zero() {
                cx.background_executor().timer(left).await;
                let looked = cx.update(|window, _| {
                    let still_for = (window.quiet.painted_at).map_or(STILL, |at| {
                        crate::motion_now().saturating_duration_since(at)
                    });
                    let left = STILL.saturating_sub(still_for);
                    if left.is_zero() {
                        window.quiet.waiting_for_still = false;
                        window.platform_window.free_drawing_room();
                    }
                    left
                });
                left = looked.unwrap_or_default(); // the window is gone
            }
        })
        .detach();
    }

    /// The lists a frame is made in keep the size of the largest one drawn, and the last frame's are
    /// there beside those of the frame on screen. The next frame makes them again. Shaped texts that
    /// no frame shows go too.
    fn free_frame_room(&mut self) {
        self.layout_engine = Some(TaffyLayoutEngine::new());
        let tree = DispatchTree::new(
            self.next_frame.dispatch_tree.keymap.clone(),
            self.next_frame.dispatch_tree.action_registry.clone(),
        );
        self.next_frame = Frame::new(tree);
        self.text_system().forget_shaped();
        ELEMENT_ARENA.with_borrow_mut(|arena| arena.free());
    }

    /// Elements the window has room to lay out, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn layout_room(&self) -> usize {
        self.layout_engine.as_ref().map_or(0, |e| e.room())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Empty, TestAppContext};

    #[crate::test]
    fn what_a_window_paints_with_goes_once_it_is_still(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Empty);
        let window = cx.update(|window, _| window.window_handle());
        let paint = |cx: &mut crate::VisualTestContext| {
            cx.update(|window, cx| window.wait_for_still(cx));
        };
        let mut freed_after = |cx: &mut crate::VisualTestContext, time| {
            cx.executor().advance_clock(time);
            cx.run_until_parked();
            cx.test_window(window).0.lock().rooms_freed
        };
        for _ in 0..10 {
            paint(cx);
            assert_eq!(freed_after(cx, STILL / 2), 0, "it is still painted");
        }
        assert_eq!(freed_after(cx, STILL * 2), 1);
        assert_eq!(freed_after(cx, STILL * 9), 1, "nobody looks any more");
        paint(cx);
        assert_eq!(freed_after(cx, STILL * 2), 2, "and again");
    }

    #[crate::test]
    fn after_a_single_frame_it_goes_as_soon(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Empty);
        let window = cx.update(|window, _| window.window_handle());
        cx.executor().advance_clock(STILL * 9);
        cx.run_until_parked();
        let freed = |cx: &mut crate::VisualTestContext| cx.test_window(window).0.lock().rooms_freed;
        let before = freed(cx);
        cx.update(|window, cx| window.wait_for_still(cx));
        cx.executor().advance_clock(STILL);
        cx.run_until_parked();
        assert_eq!(freed(cx), before + 1);
    }
}
