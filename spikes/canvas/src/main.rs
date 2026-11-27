//! Canvas spike: thin viewport on upstream gpui 0.2.2. Throwaway; see docs/spikes/canvas-spike.md.
//!
//! Args (all optional):
//!   --windows N      number of windows (30)
//!   --zoom Z         initial zoom (1.0)
//!   --center X:Y     world point to center on (no comma: sway splits commands on ',')
//!   --focus I        focus window I's input at startup
//!   --scroll PX      pre-scroll window 0's body by PX design px
//!   --bench SECS     animate pan + zoom for SECS, log frame stats
//!   --bench-mode M   pan | zoom | both (both)
//!   --bench-zoom LO:HI  zoom range of the animation (0.3:0.55)
//!   --quantize PX    round the canvas rem size to PX steps
//!   --lod            draw text as bars below 60% zoom
//!   --log PATH       append event lines (selection, focus, bench stats) to PATH

mod canvas;
mod input;
mod shapes;

use std::{cell::RefCell, io::Write, rc::Rc, time::Instant};

use gpui::{
    App, Application, Bounds, KeyBinding, WindowBounds, WindowOptions, point, prelude::*, px, size,
};

use canvas::*;

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter()
        .position(|x| x == name)
        .and_then(|i| a.get(i + 1).cloned())
}

/// App keymap. Single-letter app keys must not fire while typing: exclude the input context.
fn bind_keys(cx: &mut App) {
    // App keys must not fire while typing: exclude the input's key context.
    let app = Some("Canvas && !TextInput");
    cx.bind_keys([
        KeyBinding::new("j", SelectNext, app),
        KeyBinding::new("k", SelectPrev, app),
        KeyBinding::new("f", FocusInput, app),
        KeyBinding::new("left", PanLeft, app),
        KeyBinding::new("right", PanRight, app),
        KeyBinding::new("up", PanUp, app),
        KeyBinding::new("down", PanDown, app),
        KeyBinding::new("=", ZoomIn, app),
        KeyBinding::new("-", ZoomOut, app),
        KeyBinding::new("escape", Unfocus, Some("Canvas")),
        KeyBinding::new("backspace", input::Backspace, Some(input::CONTEXT)),
        KeyBinding::new("left", input::Left, Some(input::CONTEXT)),
        KeyBinding::new("right", input::Right, Some(input::CONTEXT)),
        KeyBinding::new("home", input::Home, Some(input::CONTEXT)),
        KeyBinding::new("end", input::End, Some(input::CONTEXT)),
    ]);
}

fn main() {
    let log_path = arg("--log");
    let log: Box<dyn Fn(String)> = Box::new(move |line| {
        eprintln!("{line}");
        if let Some(p) = &log_path
            && let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
        {
            let _ = writeln!(f, "{line}");
        }
    });

    Application::new().run(move |cx: &mut App| {
        bind_keys(cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1600.), px(1000.)),
                cx,
            ))),
            app_id: Some("clerse".into()),
            ..Default::default()
        };
        cx.open_window(opts, move |window, cx| {
            cx.new(|cx| {
                let n = arg("--windows").and_then(|s| s.parse().ok()).unwrap_or(30);
                let mut c = Canvas::new(n, log, window, cx);
                if let Some(z) = arg("--zoom").and_then(|s| s.parse().ok()) {
                    c.zoom = z;
                }
                if let Some((x, y)) = arg("--center").as_deref().and_then(|s| s.split_once(':')) {
                    let world = point(x.parse().unwrap_or(0.), y.parse().unwrap_or(0.));
                    c.center_on(world, point(1564., 964.)); // viewport = window - 2 * 18px frame
                }
                if let Some(px_) = arg("--scroll").and_then(|s| s.parse::<f32>().ok()) {
                    let s = c.windows[0].view.read(cx).scroll.clone();
                    s.set_offset(point(px(0.), px(-px_ * c.zoom)));
                }
                LOD.store(
                    std::env::args().any(|a| a == "--lod"),
                    std::sync::atomic::Ordering::Relaxed,
                );
                c.quantize = arg("--quantize").and_then(|s| s.parse().ok());
                if let Some(i) = arg("--focus").and_then(|s| s.parse().ok()) {
                    c.focus_input(i, window, cx);
                }
                if let Some(secs) = arg("--bench").and_then(|s| s.parse().ok()) {
                    c.bench = Some(Bench {
                        start: Instant::now(),
                        secs,
                        last: None,
                        deltas_ms: vec![],
                        cpu_ms: Rc::new(RefCell::new(vec![])),
                        mode: arg("--bench-mode").unwrap_or("both".into()),
                        zoom_range: arg("--bench-zoom")
                            .and_then(|s| {
                                s.split_once(':')
                                    .map(|(a, b)| (a.parse().ok(), b.parse().ok()))
                            })
                            .and_then(|(a, b)| Some((a?, b?)))
                            .unwrap_or((0.3, 0.55)),
                    });
                }
                c
            })
        })
        .unwrap();
    });
}

#[cfg(test)]
mod tests {
    //! Pointer + keyboard routing through gpui's real hit-testing and key dispatch (test
    //! platform). Headless sway has no pointer device, so this is where pointer paths are proven.
    use super::*;
    use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase};

    #[gpui::test]
    fn wheel_drag_click_type_escape(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (canvas, cx) = cx.add_window_view(|w, cx| Canvas::new(30, Box::new(|_| {}), w, cx));
        let anchor = |cx: &mut gpui::VisualTestContext, k| {
            canvas.read_with(cx, |c, _| c.anchors.borrow()[&k])
        };
        let pan = |cx: &mut gpui::VisualTestContext| canvas.read_with(cx, |c, _| c.pan);
        let wheel = |at, dy: f32| ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        };

        // Wheel over window 0's body scrolls the body, not the canvas.
        let body = anchor(cx, Key::Body(0));
        let msg_before = anchor(cx, Key::Msg(0, 2));
        let pan0 = pan(cx);
        cx.simulate_event(wheel(body.center(), -60.));
        let off = canvas.read_with(cx, |c, cx| c.windows[0].view.read(cx).scroll.offset());
        assert!(off.y < px(0.), "body scrolled: {off:?}");
        assert_eq!(pan(cx), pan0, "canvas must not pan under a window");
        // The anchor probe moved by exactly the scroll delta in the frame after the event.
        let msg_after = anchor(cx, Key::Msg(0, 2));
        assert_eq!(
            msg_after.top() - msg_before.top(),
            off.y,
            "anchor follows body scroll"
        );
        // The clamp rect is the visible body: it must NOT move with the scroll.
        assert_eq!(
            anchor(cx, Key::Body(0)),
            body,
            "body rect stays put while content scrolls"
        );

        // Wheel over the empty gap between windows pans the canvas.
        let gap = point(body.right() + px(40.), body.center().y);
        cx.simulate_event(wheel(gap, -50.));
        assert_eq!(pan(cx).y, pan0.y - 50.);

        // Drag on empty canvas pans by the drag distance.
        let p1 = pan(cx);
        cx.simulate_mouse_down(gap, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            gap + point(px(30.), px(20.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            gap + point(px(30.), px(20.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        assert_eq!(pan(cx), point(p1.x + 30., p1.y + 20.));

        // App keys: j/k move selection while the canvas has focus.
        cx.simulate_keystrokes("j j k");
        assert_eq!(canvas.read_with(cx, |c, _| c.selected), 1);

        // Clicking a window's input focuses it (gpui focus-on-click, div.rs:2025)...
        let input_view = canvas.read_with(cx, |c, cx| c.windows[1].view.read(cx).input.clone());
        let win1 = anchor(cx, Key::Window(1));
        let in_input = point(win1.left() + px(60.), win1.bottom() - px(28.));
        cx.simulate_click(in_input, Modifiers::default());
        let focused = cx.update(|w, cx| input_view.read(cx).focus.is_focused(w));
        assert!(focused, "click focuses the input");
        // ...and j/k/f are typed as text, not eaten by the app keymap.
        cx.simulate_input("fjk ok");
        cx.simulate_keystrokes("backspace");
        assert_eq!(
            input_view.read_with(cx, |i, _| i.content.to_string()),
            "fjk o"
        );
        assert_eq!(
            canvas.read_with(cx, |c, _| c.selected),
            1,
            "j/k did not move selection"
        );

        // Esc returns focus to the canvas; then j works again.
        cx.simulate_keystrokes("escape j");
        assert_eq!(canvas.read_with(cx, |c, _| c.selected), 2);
    }
}
