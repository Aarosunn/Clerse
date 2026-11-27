//! Visual proof for `clerse_theme::shapes`, laid out on canvas-1-workbench's coordinates (1x px) so
//! crops compare 1:1 with the mockup: `cargo run -p clerse-theme --example shapes`.
use clerse_theme::shapes::*;
use clerse_theme::tokens::*;
use gpui::{
    App, Application, Bounds, Context, Corners, Pixels, SharedString, Window, WindowBounds,
    WindowOptions, canvas, div, point, prelude::*, px, size,
};

fn bx(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}
fn pts(v: &[(f32, f32)]) -> Vec<gpui::Point<Pixels>> {
    v.iter().map(|&(x, y)| point(px(x), px(y))).collect()
}
fn r4(tl: f32, r: f32) -> Corners<Pixels> {
    Corners {
        top_left: px(tl),
        top_right: px(r),
        bottom_right: px(r),
        bottom_left: px(r),
    }
}

/// Canvas rect and frame pieces measured from canvas-1 (see shapes.rs header).
fn canvas_shape() -> Outline {
    let n = [
        Notch::Edge {
            edge: Edge::Top,
            start: px(505.),
            length: px(500.),
            depth: px(50.),
            corner: px(16.),
            fillet: px(16.),
        },
        Notch::Edge {
            edge: Edge::Bottom,
            start: px(505.),
            length: px(500.),
            depth: px(54.),
            corner: px(16.),
            fillet: px(16.),
        },
        Notch::Corner {
            corner: Corner::BottomRight,
            width: px(250.),
            height: px(148.),
            radius: px(20.),
            fillet: px(20.),
        },
    ];
    canvas_outline(
        bx(
            RAIL_WIDTH,
            FRAME_THICKNESS,
            1582. - RAIL_WIDTH,
            1000. - 2. * FRAME_THICKNESS,
        ),
        px(FRAME_RADIUS),
        &n,
    )
    .expect("canvas outline")
}

const FOLDED: [(f32, &str); 4] = [
    (118., "design-v0.pdf"),
    (174., "Files"),
    (324., ":set modal"),
    (380., "Hot-reload"),
];

struct Demo;

impl Render for Demo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let under = canvas(
            |_, _, _| {},
            |_, _, window, _| {
                window.paint_quad(gpui::fill(bx(0., 0., 1600., 1000.), color(CANVAS)));
                paint_dot_grid(
                    window,
                    bx(72., 18., 1510., 964.),
                    point(px(-0.25), px(-6.25)),
                    1.0,
                    color(CANVAS_DOT),
                );
                for b in [
                    bx(96., 104., 250., 148.),
                    bx(96., 312., 250., 266.),
                    bx(364., 104., 548., 830.),
                    bx(944., 104., 616., 444.),
                    bx(944., 600., 616., 212.),
                ] {
                    window.paint_quad(gpui::fill(b, color_a(SECTION_FILL_A)).corner_radii(px(16.)));
                }
                // Lines: two branches (left turns then right turns), one attachment (right then left).
                let br = (px(10.), px(LINE_BRANCH_WIDTH), color(LINE_BRANCH));
                paint_boxy_line(
                    window,
                    &pts(&[(895., 263.1), (913.9, 263.1), (913.9, 136.1), (960., 136.1)]),
                    br.0,
                    br.1,
                    br.2,
                );
                paint_boxy_line(
                    window,
                    &pts(&[
                        (895., 426.5),
                        (927.75, 426.5),
                        (927.75, 354.1),
                        (960., 354.1),
                    ]),
                    br.0,
                    br.1,
                    br.2,
                );
                paint_boxy_line(
                    window,
                    &pts(&[
                        (895., 571.25),
                        (921.0, 571.25),
                        (921.0, 639.75),
                        (960., 639.75),
                    ]),
                    px(10.),
                    px(LINE_ATTACHMENT_WIDTH),
                    color(LINE_ATTACHMENT),
                );
                // A many-segment line with all four turn directions, and a 1-segment line.
                paint_boxy_line(
                    window,
                    &pts(&[
                        (1090., 840.),
                        (1150., 840.),
                        (1150., 870.),
                        (1120., 870.),
                        (1120., 905.),
                        (1180., 905.),
                        (1180., 850.),
                        (1230., 850.),
                    ]),
                    px(10.),
                    px(LINE_ATTACHMENT_WIDTH),
                    color(LINE_ATTACHMENT),
                );
                paint_boxy_line(
                    window,
                    &pts(&[(1090., 920.), (1230., 920.)]),
                    px(10.),
                    px(LINE_BRANCH_WIDTH),
                    color(LINE_BRANCH),
                );
                // Unselected window bodies (the selected body is a div, below).
                let hair = color(WINDOW_HAIRLINE);
                for b in [bx(960., 152., 590., 155.5), bx(960., 370., 590., 155.)] {
                    paint_body(window, b, r4(0., 10.), color(WINDOW), hair, px(1.));
                }
                paint_body(
                    window,
                    bx(110., 498., 250., 60.),
                    r4(0., 14.),
                    color(WINDOW),
                    hair,
                    px(1.),
                );
            },
        );

        let over = canvas(
            |_, _, _| {},
            |_, _, window, _| {
                paint_tab(
                    window,
                    bx(382., 124., 294., 42.),
                    &TabGeom::for_height(px(42.)),
                    &TabStyle::selected(1.),
                );
                let un = TabStyle::unselected(1.);
                paint_tab(
                    window,
                    bx(960., 121., 265.5, 31.),
                    &TabGeom::for_height(px(31.)),
                    &un,
                );
                paint_tab(
                    window,
                    bx(960., 339., 220., 31.),
                    &TabGeom::for_height(px(31.)),
                    &un,
                );
                for (y, _) in FOLDED {
                    paint_folded(
                        window,
                        bx(110., y, 222., 46.),
                        px(196.),
                        px(32.),
                        px(6.),
                        &un,
                        color(WINDOW),
                        color(WINDOW_HAIRLINE),
                    );
                }
                // Stack of three (canvas-2 proportions), front body below it.
                let (o, h, step) = (point(px(960.), px(610.)), px(34.), px(38.));
                paint_body(
                    window,
                    bx(960., 610. + 2. * 38. + 34., 583., 70.),
                    r4(14., 10.),
                    color(WINDOW),
                    color(WINDOW_HAIRLINE),
                    px(1.),
                );
                paint_tab_stack(
                    window,
                    o,
                    px(583.),
                    &[
                        (px(0.), px(244.)),
                        (px(131.), px(230.)),
                        (px(281.), px(170.)),
                    ],
                    h,
                    step,
                    px(10.),
                    &[un],
                    color(WINDOW),
                    color(WINDOW_HAIRLINE),
                );
                // Reader tab (reading-1 size) over a short body.
                paint_tab(
                    window,
                    bx(110., 440., 251., 58.),
                    &TabGeom::reader(px(58.)),
                    &TabStyle::selected(1.),
                );
            },
        );

        let frame = canvas(
            |_, _, _| {},
            |_, _, window, _| {
                paint_frame(
                    window,
                    bx(0., 0., 1600., 1000.),
                    &canvas_shape(),
                    color(FRAME),
                );
            },
        );

        // Selected window body: a real div with scroll fades at both ends.
        let bars = (0..14).map(|i| {
            div()
                .mx(px(20.))
                .mt(px(18.))
                .h(px(34.))
                .w(px(if i % 3 == 0 { 430. } else { 380. }))
                .rounded(px(10.))
                .bg(color(WINDOW_RAISED))
        });
        let body = div()
            .absolute()
            .left(px(382.))
            .top(px(166.))
            .w(px(513.))
            .h(px(732.))
            .bg(color(WINDOW))
            .border_1()
            .border_color(color(WINDOW_HAIRLINE))
            .rounded_tr(px(14.))
            .rounded_br(px(14.))
            .rounded_bl(px(14.))
            .overflow_hidden()
            .child(div().flex().flex_col().children(bars))
            .child(scroll_fade(FadeEdge::Top, u(40.), color(WINDOW)))
            .child(scroll_fade(FadeEdge::Bottom, u(40.), color(WINDOW)));

        let text = |x: f32, y: f32, s: &str, size: f32, c: u32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .text_size(px(size))
                .font_family(ui_font())
                .font_weight(WEIGHT_SEMIBOLD)
                .text_color(color(c))
                .child(SharedString::from(s.to_string()))
        };
        let mut labels = vec![
            text(414., 135., "Permission timeouts", TYPE_WINDOW_TITLE, TEXT),
            text(985., 128., "Survive a daemon restart", 13., TEXT),
            text(985., 346., "Per-tool timeouts", 13., TEXT),
            text(985., 619., "settings.rs", 13., TEXT),
            text(1100., 657., "settings.rs", 13., TEXT),
            text(1260., 695., "lib.rs", 13., TEXT),
            text(128., 452., "Reader tab", 24., TEXT),
        ];
        labels.extend(
            FOLDED
                .iter()
                .map(|&(y, s)| text(142., y + 9., s, 13., TEXT)),
        );

        div()
            .size_full()
            .relative()
            .font_family(ui_font())
            .child(under.absolute().size_full())
            .child(body)
            .child(over.absolute().size_full())
            .children(labels)
            .child(frame.absolute().size_full())
            .child(text(759., 34., "Permission timeouts", TYPE_CRUMB, TEXT))
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        clerse_theme::init(cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1600.), px(1000.)),
                cx,
            ))),
            app_id: Some("clerse".into()),
            ..Default::default()
        };
        cx.open_window(opts, |_, cx| cx.new(|_| Demo))
            .expect("open window");
        cx.activate(true);
    });
}
