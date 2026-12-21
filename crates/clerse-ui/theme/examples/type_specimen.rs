//! Visual check for fonts and tokens: `cargo run -p clerse-theme --example type_specimen`.
use clerse_theme::tokens::*;
use gpui::{
    App, Application, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    size,
};

struct Specimen;

impl Render for Specimen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let styles: [(&str, f32, gpui::FontWeight, u32); 8] = [
            (
                "crumb 16 regular",
                TYPE_CRUMB,
                WEIGHT_REGULAR,
                TEXT_SECONDARY,
            ),
            (
                "window title 15 semibold",
                TYPE_WINDOW_TITLE,
                WEIGHT_SEMIBOLD,
                TEXT,
            ),
            ("body 14 regular", TYPE_BODY, WEIGHT_REGULAR, TEXT),
            ("label 13 medium", TYPE_LABEL, WEIGHT_MEDIUM, TEXT_SECONDARY),
            ("meta 12 regular", TYPE_META, WEIGHT_REGULAR, TEXT_HINT),
            (
                "mono small 12 regular",
                TYPE_MONO_SMALL,
                WEIGHT_REGULAR,
                TEXT,
            ),
            (
                "menu title 24 semibold",
                TYPE_MENU_TITLE,
                WEIGHT_SEMIBOLD,
                TEXT,
            ),
            (
                "table row 13 regular",
                TYPE_TABLE_ROW,
                WEIGHT_REGULAR,
                TEXT_FAINT,
            ),
        ];
        let swatches: [(&str, u32); 17] = [
            ("FRAME", FRAME),
            ("CANVAS", CANVAS),
            ("CANVAS_DOT", CANVAS_DOT),
            ("WINDOW", WINDOW),
            ("WINDOW_RAISED", WINDOW_RAISED),
            ("MENU_APP", MENU_APP),
            ("MENU_CARD", MENU_CARD),
            ("ACCENT", ACCENT),
            ("ACCENT_OUTLINE", ACCENT_OUTLINE),
            ("ACCENT_TEXT", ACCENT_TEXT),
            ("SUCCESS", SUCCESS),
            ("DANGER", DANGER),
            ("LINE_ATTACHMENT", LINE_ATTACHMENT),
            ("LINE_BRANCH", LINE_BRANCH),
            ("WINDOW_HAIRLINE", WINDOW_HAIRLINE),
            ("DIFF_ADDED_BG", DIFF_ADDED_BG),
            ("TEXT", TEXT),
        ];
        let col = |mono: bool| {
            div()
                .flex()
                .flex_col()
                .gap(u(10.0))
                .children(styles.map(|(name, px_, w, c)| {
                    div()
                        .font_family(if mono { mono_font() } else { ui_font() })
                        .font_weight(w)
                        .text_size(u(px_))
                        .text_color(color(c))
                        .child(format!(
                            "{name}: Permission timeouts 4 min ago 0123 permission.respond"
                        ))
                }))
        };
        div()
            .size_full()
            .bg(color(CANVAS))
            .p(u(32.0))
            .flex()
            .flex_col()
            .gap(u(24.0))
            .child(div().flex().gap(u(40.0)).child(col(false)).child(col(true)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(10.0))
                    .children(swatches.map(|(n, c)| {
                        div()
                            .w(u(140.0))
                            .p(u(6.0))
                            .rounded(u(6.0))
                            .bg(color(c))
                            .border_1()
                            .border_color(color(WINDOW_HAIRLINE))
                            .font_family(ui_font())
                            .text_size(u(TYPE_META))
                            .text_color(color_a(SWATCH_LABEL_A))
                            .child(n)
                    })),
            )
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        clerse_theme::init(cx);
        let bounds = Bounds::centered(None, size(px(1600.0), px(1000.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Clerse".into()),
                    ..Default::default()
                }),
                app_id: Some("clerse".into()),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Specimen),
        )
        .unwrap();
        cx.activate(true);
    });
}
