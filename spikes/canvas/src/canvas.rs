//! Thin viewport on plain gpui 0.2.2.
//!
//! Zoom: every canvas size is written in rems (`u(design_px)` = design_px/16 rem) and the
//! whole world subtree is laid out, prepainted and painted inside `ZoomScope`, which pushes
//! `rem = 16px * zoom` with `Window::with_rem_size`. Text is shaped at the real zoomed size
//! (crisp), and hit-testing needs no inverse transform because layout itself is zoomed.
//! Pan: one px offset on the world container.
//! Anchors: zero-cost `canvas()` probes inside the windows record their *screen* bounds during
//! prepaint (already scrolled + zoomed). The lines element is the last child of the world, so
//! its prepaint runs after every window's: anchors are read in the same frame, never late.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Instant,
};

use gpui::{
    AnyElement, App, Bounds, Context, ElementId, Entity, FocusHandle, Focusable, GlobalElementId,
    Hsla, InteractiveElement, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    Pixels, Point, Rems, Render, ScrollHandle, ScrollWheelEvent, Window, actions, canvas, div,
    point, prelude::*, px, rems, rgb,
};

use crate::{input::TextInput, shapes};

actions!(
    canvas,
    [
        SelectNext, SelectPrev, FocusInput, Unfocus, PanLeft, PanRight, PanUp, PanDown, ZoomIn,
        ZoomOut
    ]
);

/// Design px -> rems. Under `ZoomScope` one rem is `16px * zoom`.
fn u(design_px: f32) -> Rems {
    rems(design_px / 16.)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Window(usize),
    Body(usize),
    Tab(usize),
    Msg(usize, usize),
    Icon(usize, usize),
}

/// Screen-space bounds of every probe painted this frame.
pub type Anchors = Rc<RefCell<HashMap<Key, Bounds<Pixels>>>>;

/// An invisible element filling its parent that records the parent's screen bounds.
fn probe(anchors: &Anchors, key: Key) -> impl IntoElement {
    let anchors = anchors.clone();
    canvas(
        move |b, _, _| anchors.borrow_mut().insert(key, b),
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

// ---------------------------------------------------------------- ZoomScope

/// Lays out, prepaints and paints its child with an overridden rem size.
struct ZoomScope {
    rem: Pixels,
    child: Option<AnyElement>,
}

impl IntoElement for ZoomScope {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for ZoomScope {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self.child.take().expect("laid out once");
        let id = window.with_rem_size(Some(self.rem), |w| child.request_layout(w, cx));
        (id, child)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem), |w| child.prepaint(w, cx));
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem), |w| child.paint(w, cx));
    }
}

// ---------------------------------------------------------------- ThreadWindow

/// Level of detail: below 60% zoom, draw grey bars instead of shaping text.
pub static LOD: AtomicBool = AtomicBool::new(false);

/// Messages that carry line anchors (spike: the same for every window).
const ANCHORED: [usize; 3] = [2, 5, 8];

/// Low-zoom body: ONE element painting grey bars as quads, instead of ~40 divs of text.
fn body_bars() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |b, _, w, _| {
            let z = f32::from(w.rem_size()) / 16.;
            let (x, mut y) = (b.left() + px(18. * z), b.top() + px(16. * z));
            let full = b.size.width - px(64. * z);
            for (i, text) in MESSAGES.iter().enumerate() {
                let lines = text.len() / 50 + 1;
                for l in 0..lines {
                    let wdt = if l + 1 == lines { full * 0.55 } else { full };
                    let bar = gpui::Bounds::new(gpui::point(x, y), gpui::size(wdt, px(10. * z)));
                    w.paint_quad(
                        gpui::fill(bar, rgb(if i % 2 == 0 { 0x3A3836 } else { 0x2E2D2B }))
                            .corner_radii(px(4. * z)),
                    );
                    y += px(21. * z);
                }
                y += px(14. * z);
            }
        },
    )
    .w_full()
    .h(u(600.))
}

const MESSAGES: &[&str] = &[
    "Show permission requests on the canvas instead of denying them in headless mode.",
    "Requests now appear as an inline card with the command, a countdown and three choices.",
    "Requests from Claude should time out after 60 seconds and be denied automatically.",
    "Each pending request now gets a deadline. If you haven't answered when it passes, the daemon writes a deny back to Claude and the turn carries on.",
    "Make the timeout configurable, up to 120 seconds.",
    "Added permission.timeout to settings, clamped to 10-120 s. I'd like to run clippy before finishing.",
    "cargo clippy -p clerse-daemon -- -D warnings passed with no findings.",
    "Next: surface the countdown in the window tab so it is visible when zoomed out.",
    "Should parked threads keep their timers running?",
    "No: parked threads release their pending requests as denied, with a note in the transcript.",
];

/// One chat thread. Its own entity: own focus (the input), own scroll state.
pub struct ThreadWindow {
    id: usize,
    title: String,
    pub selected: bool,
    pub scroll: ScrollHandle,
    pub input: Entity<TextInput>,
    anchors: Anchors,
}

impl ThreadWindow {
    fn new(id: usize, anchors: Anchors, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("Reply, or press / for commands", cx));
        Self {
            id,
            title: format!("Thread {id}"),
            selected: false,
            scroll: ScrollHandle::new(),
            input,
            anchors,
        }
    }
}

impl Render for ThreadWindow {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (id, a) = (self.id, &self.anchors);
        // Rendered inside ZoomScope, so rem_size() already carries the canvas zoom.
        let lod = LOD.load(Relaxed) && window.rem_size() < px(16. * 0.6);
        let tab_fill: Hsla = if self.selected {
            rgb(0x8A4A3B).into()
        } else {
            rgb(0x292827).into()
        };
        let messages = MESSAGES.iter().enumerate().map(|(i, text)| {
            let user = i % 2 == 0;
            div()
                .relative()
                .when(user, |d| {
                    d.bg(rgb(0x292827)).rounded(u(10.)).px(u(14.)).py(u(10.))
                })
                .text_color(rgb(if user { 0xECEBE7 } else { 0xA9A7A2 }))
                // Probes only where a line can start: each element costs layout every frame.
                .when(ANCHORED.contains(&i), |d| {
                    d.child(probe(a, Key::Msg(id, i)))
                })
                .child(text.to_string())
                // Attachment icon in the right margin of message 5.
                .when(i == 5, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .right(u(-30.))
                            .size(u(22.))
                            .rounded(u(6.))
                            .bg(rgb(0x292827))
                            .border_1()
                            .border_color(rgb(0x8C8985))
                            .child(probe(a, Key::Icon(id, i))),
                    )
                })
        });
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family("IBM Plex Sans")
            .text_size(u(14.))
            .line_height(u(21.))
            .child(probe(a, Key::Window(id)))
            // Wheel over a window must not pan the canvas: the body's own scroll listener does
            // not stop propagation (gpui div.rs:2417), so we stop it here, above the body.
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                // Folder tab: painted path + label on top.
                div()
                    .relative()
                    .h(u(34.))
                    .w(u(190.))
                    .child(probe(a, Key::Tab(id)))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |b, _, w, _| {
                                let z = f32::from(b.size.height) / 34.;
                                if let Some(p) = shapes::folder_tab(b, px(10.) * z, px(34.) * z) {
                                    w.paint_path(p, tab_fill);
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(u(16.))
                            .top(u(7.))
                            .text_color(rgb(0xECEBE7))
                            .child(self.title.clone()),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .flex_col()
                    .bg(rgb(0x201F1E))
                    .rounded_tr(u(14.))
                    .rounded_b(u(14.))
                    .when(self.selected, |d| d.border_1().border_color(rgb(0xB0614C)))
                    .child(
                        // The Body probe must sit OUTSIDE the scroll container: children of an
                        // overflow_scroll div are offset by the scroll, so a probe inside it
                        // would slide with the content instead of measuring the visible body.
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(probe(a, Key::Body(id)))
                            .child(
                                div()
                                    .id(("body", id))
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(u(12.))
                                            .pl(u(18.))
                                            .pr(u(46.))
                                            .py(u(14.))
                                            .map(|d| {
                                                if lod {
                                                    d.child(body_bars())
                                                } else {
                                                    d.children(messages)
                                                }
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .m(u(10.))
                            .px(u(14.))
                            .py(u(10.))
                            .rounded(u(10.))
                            .bg(rgb(0x292827))
                            .text_color(rgb(0xECEBE7))
                            .child(self.input.clone()),
                    ),
            )
    }
}

// ---------------------------------------------------------------- Canvas

#[derive(Clone, Copy)]
pub enum LinkKind {
    Attachment,
    Branch,
}

pub struct Link {
    pub from: Key,
    pub to: usize,
    pub kind: LinkKind,
    pub lane: usize,
}

pub struct Placed {
    pub view: Entity<ThreadWindow>,
    pub rect: Bounds<f32>,
}

/// Frame-time recorder for the programmatic pan/zoom benchmark.
pub struct Bench {
    pub start: Instant,
    pub secs: f32,
    pub last: Option<Instant>,
    pub deltas_ms: Vec<f32>,
    pub cpu_ms: Rc<RefCell<Vec<f32>>>,
    /// "pan", "zoom" or "both".
    pub mode: String,
    /// Zoom oscillates between these (default 0.30..0.55: all 30 windows on screen).
    pub zoom_range: (f32, f32),
}

pub struct Canvas {
    focus: FocusHandle,
    pub pan: Point<f32>,
    pub zoom: f32,
    pub windows: Vec<Placed>,
    pub(crate) selected: usize,
    pub links: Vec<Link>,
    pub(crate) anchors: Anchors,
    drag: Option<Point<Pixels>>,
    pub bench: Option<Bench>,
    /// Round the canvas rem size to this many px (None = exact). Bounds the number of distinct
    /// font sizes, so gpui's per-size line-layout and glyph caches stay warm while zooming.
    pub quantize: Option<f32>,
    pub log: Box<dyn Fn(String)>,
}

impl Canvas {
    pub fn new(
        count: usize,
        log: Box<dyn Fn(String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let anchors: Anchors = Rc::default();
        let (cols, w, h, gx, gy) = (6, 420., 520., 140., 80.);
        let windows = (0..count)
            .map(|i| {
                let a = anchors.clone();
                let view = cx.new(|cx| ThreadWindow::new(i, a, cx));
                let (c, r) = ((i % cols) as f32, (i / cols) as f32);
                Placed {
                    view,
                    rect: Bounds::new(point(c * (w + gx), r * (h + gy)), gpui::size(w, h)),
                }
            })
            .collect();
        let focus = cx.focus_handle();
        window.focus(&focus);
        let mut this = Self {
            focus,
            pan: point(40., 40.),
            zoom: 1.,
            windows,
            selected: 0,
            links: vec![
                Link {
                    from: Key::Msg(0, 2),
                    to: 1,
                    kind: LinkKind::Branch,
                    lane: 0,
                },
                Link {
                    from: Key::Msg(0, 8),
                    to: 7,
                    kind: LinkKind::Branch,
                    lane: 1,
                },
                Link {
                    from: Key::Icon(0, 5),
                    to: 6 + 1,
                    kind: LinkKind::Attachment,
                    lane: 2,
                },
            ],
            anchors,
            drag: None,
            bench: None,
            quantize: None,
            log,
        };
        this.select(0, cx);
        this
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.windows[self.selected]
            .view
            .update(cx, |w, _| w.selected = false);
        self.selected = ix.min(self.windows.len() - 1);
        self.windows[self.selected]
            .view
            .update(cx, |w, _| w.selected = true);
        (self.log)(format!("select {}", self.selected));
        cx.notify();
    }

    /// Zoom keeping the screen point `at` fixed. Scroll offsets are stored in px by gpui, so
    /// they must be rescaled too or every body jumps when the zoom changes.
    pub fn set_zoom(&mut self, zoom: f32, at: Point<f32>, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(0.15, 3.);
        let ratio = zoom / self.zoom;
        self.pan = point(
            at.x - (at.x - self.pan.x) * ratio,
            at.y - (at.y - self.pan.y) * ratio,
        );
        for w in &self.windows {
            let s = &w.view.read(cx).scroll;
            s.set_offset(s.offset() * ratio);
        }
        self.zoom = zoom;
        cx.notify();
    }

    pub fn center_on(&mut self, world: Point<f32>, viewport: Point<f32>) {
        self.pan = point(
            viewport.x / 2. - world.x * self.zoom,
            viewport.y / 2. - world.y * self.zoom,
        );
    }

    fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        self.pan.x += dx;
        self.pan.y += dy;
        cx.notify();
    }

    pub fn focus_input(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let f = self.windows[ix].view.read(cx).input.read(cx).focus.clone();
        window.focus(&f);
        (self.log)(format!("focus input {ix}"));
    }

    fn on_wheel(&mut self, e: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(20.));
        if e.modifiers.control {
            let at = point(e.position.x.into(), e.position.y.into());
            self.set_zoom(self.zoom * (1. - f32::from(d.y) * 0.002), at, cx);
        } else {
            self.pan_by(d.x.into(), d.y.into(), cx);
        }
        (self.log)(format!("canvas wheel -> pan {:?}", self.pan));
    }

    /// Paints every link. Runs in the lines element's prepaint/paint, after all windows have
    /// prepainted, so `anchors` holds this frame's positions.
    fn paint_links(
        anchors: &Anchors,
        links: &[(Key, usize, LinkKind, usize)],
        zoom: f32,
        w: &mut Window,
    ) {
        let a = anchors.borrow();
        for &(from, to, kind, lane) in links {
            let win = match from {
                Key::Msg(i, _) | Key::Icon(i, _) => i,
                _ => continue,
            };
            // Under LOD the message probes are gone; fall back to the top of the body.
            let (Some(body), Some(src), Some(dst)) = (
                a.get(&Key::Body(win)),
                a.get(&Key::Window(win)),
                a.get(&Key::Tab(to)),
            ) else {
                continue; // a window that wasn't rendered this frame (culled) has no probes
            };
            let anchor = a.get(&from).unwrap_or(body);
            let y = match kind {
                LinkKind::Branch => anchor.top() + px(2.) * zoom, // top of the message
                LinkKind::Attachment => anchor.center().y,        // middle of the icon
            };
            // Clamp to the visible body: an anchor scrolled out sticks to the window edge.
            let y = y.clamp(body.top() + px(4.) * zoom, body.bottom() - px(4.) * zoom);
            let from_pt = point(src.right(), y);
            let to_pt = point(dst.left(), dst.center().y);
            let lane_x = src.right() + (px(28.) + px(14.) * lane as f32) * zoom;
            let (width, color) = match kind {
                LinkKind::Attachment => (2.5, rgb(0x8C8985)),
                LinkKind::Branch => (1.75, rgb(0x86503F)),
            };
            let width = px((width * zoom).max(1.));
            if let Some(p) = shapes::boxy_line(from_pt, to_pt, lane_x, px(10.) * zoom, width) {
                w.paint_path(p, color);
            }
        }
    }
}

impl Focusable for Canvas {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Canvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_start = Instant::now();
        self.tick_bench(window, cx);
        self.anchors.borrow_mut().clear();

        let zoom = self.zoom;
        let world = div()
            .absolute()
            .left(px(self.pan.x))
            .top(px(self.pan.y))
            .size_full()
            .children(self.windows.iter().map(|p| {
                div()
                    .absolute()
                    .left(u(p.rect.origin.x))
                    .top(u(p.rect.origin.y))
                    .w(u(p.rect.size.width))
                    .h(u(p.rect.size.height))
                    .child(p.view.clone())
            }));

        let anchors = self.anchors.clone();
        let links: Vec<_> = self
            .links
            .iter()
            .map(|l| (l.from, l.to, l.kind, l.lane))
            .collect();
        let cpu = self.bench.as_ref().map(|b| b.cpu_ms.clone());
        let lines = canvas(
            |_, _, _| {},
            move |_, _, w, _| {
                Self::paint_links(&anchors, &links, zoom, w);
                if let Some(cpu) = cpu {
                    cpu.borrow_mut()
                        .push(frame_start.elapsed().as_secs_f32() * 1000.);
                }
            },
        )
        .absolute()
        .size_full();

        let pct = format!("{:.0}%", zoom * 100.);
        div()
            .size_full()
            .bg(rgb(0x2F221E))
            .p(px(18.))
            .font_family("IBM Plex Sans")
            .child(
                div()
                    .id("viewport")
                    .key_context("Canvas")
                    .track_focus(&self.focus)
                    .relative()
                    .size_full()
                    .rounded(px(30.))
                    .overflow_hidden()
                    .bg(rgb(0x141313))
                    .on_action(cx.listener(|t, _: &SelectNext, _, cx| t.select(t.selected + 1, cx)))
                    .on_action(cx.listener(|t, _: &SelectPrev, _, cx| {
                        t.select(t.selected.saturating_sub(1), cx)
                    }))
                    .on_action(
                        cx.listener(|t, _: &FocusInput, w, cx| t.focus_input(t.selected, w, cx)),
                    )
                    .on_action(cx.listener(|t, _: &Unfocus, w, _| {
                        w.focus(&t.focus);
                        (t.log)("focus canvas".into());
                    }))
                    .on_action(cx.listener(|t, _: &PanLeft, _, cx| t.pan_by(80., 0., cx)))
                    .on_action(cx.listener(|t, _: &PanRight, _, cx| t.pan_by(-80., 0., cx)))
                    .on_action(cx.listener(|t, _: &PanUp, _, cx| t.pan_by(0., 80., cx)))
                    .on_action(cx.listener(|t, _: &PanDown, _, cx| t.pan_by(0., -80., cx)))
                    .on_action(cx.listener(|t, _: &ZoomIn, _, cx| {
                        t.set_zoom(t.zoom * 1.2, point(782., 482.), cx)
                    }))
                    .on_action(cx.listener(|t, _: &ZoomOut, _, cx| {
                        t.set_zoom(t.zoom / 1.2, point(782., 482.), cx)
                    }))
                    .on_scroll_wheel(cx.listener(Self::on_wheel))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|t, e: &MouseDownEvent, w, _| {
                            t.drag = Some(e.position);
                            w.focus(&t.focus);
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|t, _, _, _| {
                            t.drag = None;
                            (t.log)(format!("drag end -> pan {:?}", t.pan));
                        }),
                    )
                    .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, _, cx| {
                        if let (Some(last), true) = (t.drag, e.dragging()) {
                            let d = e.position - last;
                            t.drag = Some(e.position);
                            t.pan_by(d.x.into(), d.y.into(), cx);
                        }
                    }))
                    .child(ZoomScope {
                        rem: px(match self.quantize {
                            Some(q) => (16. * zoom / q).round() * q,
                            None => 16. * zoom,
                        }),
                        child: Some(world.child(lines).into_any_element()),
                    })
                    .child(chrome(pct)),
            )
    }
}

impl Canvas {
    /// Programmatic pan + zoom animation; records frame deltas, then logs stats once.
    fn tick_bench(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.bench.as_mut() else { return };
        let now = Instant::now();
        if let Some(last) = b.last {
            b.deltas_ms.push((now - last).as_secs_f32() * 1000.);
        }
        b.last = Some(now);
        let t = (now - b.start).as_secs_f32();
        if t < b.secs {
            // Zoom 0.30..0.55 so all 30 windows stay on screen, pan a slow ellipse.
            if b.mode != "pan" {
                let (lo, hi) = b.zoom_range;
                self.zoom = lo + (hi - lo) * 0.5 * (1. + (t * 1.3).sin());
            }
            if b.mode != "zoom" {
                self.pan = point(60. + 80. * (t * 0.9).cos(), 30. + 40. * (t * 0.9).sin());
            }
            window.request_animation_frame();
            let _ = cx;
        } else {
            let b = self.bench.take().unwrap();
            (self.log)(format!(
                "bench mode={} quantize={:?}",
                b.mode, self.quantize
            ));
            (self.log)(format!("bench frames: {}", stats(&b.deltas_ms[1..])));
            (self.log)(format!(
                "bench cpu (render..lines paint): {}",
                stats(&b.cpu_ms.borrow()[1..])
            ));
        }
    }
}

fn stats(v: &[f32]) -> String {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    let pick = |q: f32| s[((s.len() - 1) as f32 * q) as usize];
    let over = s.iter().filter(|&&d| d > 20.).count();
    format!(
        "n={} median={:.2}ms p95={:.2}ms p99={:.2}ms worst={:.2}ms frames>20ms={over}",
        s.len(),
        pick(0.5),
        pick(0.95),
        pick(0.99),
        s[s.len() - 1]
    )
}

/// Frame chrome drawn over the canvas: top crumb and bottom bar as popouts from the frame edge.
fn chrome(zoom_pct: String) -> impl IntoElement {
    div()
        .absolute()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                |b, _, w, _| {
                    let clay = rgb(0x2F221E);
                    let cx = b.center().x;
                    if let Some(p) = shapes::popout(
                        b.top(),
                        cx - px(380.),
                        cx + px(380.),
                        px(54.),
                        px(22.),
                        px(22.),
                        true,
                    ) {
                        w.paint_path(p, clay);
                    }
                    if let Some(p) = shapes::popout(
                        b.bottom(),
                        cx - px(380.),
                        cx + px(380.),
                        px(54.),
                        px(22.),
                        px(22.),
                        false,
                    ) {
                        w.paint_path(p, clay);
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .top(px(14.))
                .w_full()
                .flex()
                .justify_center()
                .gap(px(14.))
                .text_size(px(19.))
                .text_color(rgb(0x78766F))
                .child("clerse")
                .child("/")
                .child(div().text_color(rgb(0xECEBE7)).child("Permission timeouts"))
                .child("/")
                .child("main"),
        )
        .child(
            div()
                .absolute()
                .bottom(px(16.))
                .w_full()
                .flex()
                .justify_center()
                .gap(px(28.))
                .text_size(px(16.))
                .text_color(rgb(0xA9A7A2))
                .child("Section")
                .child("Tidy")
                .child(format!("-   {zoom_pct}   +")),
        )
}
