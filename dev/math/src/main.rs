mod board;
mod draw;

use std::borrow::Cow;

use clerse_math::font::{FILE, MathFont};
use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};

fn main() {
    let text = std::env::args().nth(1).unwrap_or_default();
    let Some(math) = MathFont::new() else {
        eprintln!("math: the maths font cannot be read");
        std::process::exit(1);
    };
    Application::new()
        .with_assets(clerse_theme::Assets)
        .run(move |cx: &mut App| {
            clerse_theme::init(cx);
            if let Err(e) = cx.text_system().add_fonts(vec![Cow::Borrowed(FILE)]) {
                eprintln!("math: the maths font cannot be used: {e}");
            }
            board::bind_keys(cx);
            let bounds = Bounds::centered(None, size(px(760.), px(780.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Clerse math".into()),
                    ..Default::default()
                }),
                app_id: Some("clerse-math".into()),
                ..Default::default()
            };
            let opened = cx.open_window(options, |window, cx| {
                cx.new(|cx| board::Board::new(math, &text, window, cx))
            });
            if let Err(e) = opened {
                eprintln!("math: no window: {e}");
                cx.quit();
            }
            cx.on_window_closed(|cx| cx.quit()).detach();
        });
}
