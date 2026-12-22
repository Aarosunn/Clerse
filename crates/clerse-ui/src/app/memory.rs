//! Memory the app has freed goes back to the system. The allocator keeps it for later, and there is
//! a lot: opening a canvas of 100 chats left 27 MB free beside 30 MB in use.

use gpui::App;
use std::time::Duration;

/// So long after the last frame of some work.
const AFTER: Duration = Duration::from_secs(2);

/// From now on, each time the window has drawn no more than a tick now and then for a moment.
pub fn give_back(cx: &mut App) {
    cx.on_quiet(AFTER, |cx| {
        cx.background_executor().spawn(async { trim() }).detach()
    });
}

fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: takes no pointer of ours; it returns free pages of the heaps to the system, under the
    // allocator's own locks.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::allocs::held;
    use gpui::{
        Context, IntoElement, Render, TestAppContext, VisualTestContext, Window, div, prelude::*,
    };
    use std::{cell::Cell, rc::Rc};

    struct Rows;

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().children((0..500).map(|_| div().child("row")))
        }
    }

    fn draw(cx: &mut VisualTestContext, frames: u32, in_all: Duration) {
        for _ in 0..frames {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            cx.executor().advance_clock(in_all / frames);
            cx.run_until_parked();
        }
    }

    /// What frames were made in goes when the work ends, and only then; the next work counts again.
    #[gpui::test]
    fn a_window_that_stopped_drawing_frees_the_room_of_its_frames(cx: &mut TestAppContext) {
        let told = Rc::new(Cell::new(0));
        cx.update(|cx| {
            let told = told.clone();
            cx.on_quiet(AFTER, move |_| told.set(told.get() + 1));
        });
        let (_, cx) = cx.add_window_view(|_, _| Rows);
        for round in 1..=2 {
            draw(cx, 100, AFTER * 5);
            assert!(cx.update(|w, _| w.layout_room()) > 500);
            assert_eq!(told.get(), round - 1, "still drawing");
            cx.executor().advance_clock(AFTER);
            cx.run_until_parked();
            cx.executor().advance_clock(AFTER);
            cx.run_until_parked();
            assert_eq!(cx.update(|w, _| w.layout_room()), 0);
            cx.executor().advance_clock(AFTER * 3);
            cx.run_until_parked();
            assert_eq!(told.get(), round, "once, not every two seconds");
        }
        // A tick a second, as while a turn runs, is no work: told once, and not again.
        draw(cx, 20, Duration::from_secs(20));
        assert_eq!(told.get(), 3);
    }

    /// The fonts are in the program: there is no second copy of them.
    #[cfg(target_os = "linux")]
    #[test]
    fn bundled_fonts_are_not_copied() {
        let font = include_bytes!("../../theme/assets/fonts/Geist-Regular.ttf");
        let text = gpui::Application::headless().text_system();
        let (added, bytes) = held(|| text.add_fonts(vec![font.as_slice().into()]));
        added.unwrap();
        assert!(bytes < font.len() as isize / 4, "{bytes} of {}", font.len());
    }

    /// Every line ever drawn is remembered by the library that shapes text, until it is told not to.
    #[cfg(target_os = "linux")]
    #[test]
    fn shaped_lines_are_forgotten() {
        let text = gpui::WindowTextSystem::new(gpui::Application::headless().text_system());
        let font = include_bytes!("../../theme/assets/fonts/Geist-Regular.ttf");
        text.add_fonts(vec![font.as_slice().into()]).unwrap();
        let shape = |from: usize| {
            for i in from..from + 500 {
                let line = format!("line number {i} of a long chat");
                let run = gpui::TextRun {
                    len: line.len(),
                    font: gpui::font("Geist"),
                    color: gpui::Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                text.shape_line(line.into(), gpui::px(14.), &[run], None);
            }
        };
        shape(0);
        let (_, all) = held(|| shape(500));
        let (_, freed) = held(|| text.forget_shaped());
        assert!(-freed > all, "{all} for 500 lines, {freed} for 1000");
    }
}
