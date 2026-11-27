//! Clerse GPUI client: one window over the daemon socket.
//!
//! Data flow: daemon → `client` reader thread → channel → `run_connection`
//! (foreground task) → `Model::apply` / `Model::on_response` → `cx.notify()`
//! → `render`. Keys: `on_key_down` → `Model::key` → calls → socket. The view
//! only draws `Model`; every rule lives in `state.rs`.

mod client;
mod state;

use clerse_protocol::{NodeStatus, Outcome, Role, ServerMsg, socket_path};
use client::{Conn, Incoming};
use futures::StreamExt;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, HighlightStyle, Hsla, KeyDownEvent, Keystroke,
    PathBuilder, Pixels, Point, ScrollWheelEvent, SharedString, StyledText, Task, TitlebarOptions,
    Window, WindowBounds, WindowOptions, canvas, div, point, prelude::*, px, rgb, size,
};
use state::{CARD_H, CARD_W, Mode, Model, Rect};
use std::time::{Duration, Instant};

// Dark theme. One place so the palette stays consistent.
const BG: u32 = 0x0d1014;
const PANEL: u32 = 0x13171d;
const CARD: u32 = 0x181d25;
const CARD_HI: u32 = 0x1d2430;
const BORDER: u32 = 0x262d38;
const TEXT: u32 = 0xd5dbe3;
const DIM: u32 = 0x7b8594;
const FAINT: u32 = 0x4a5361;
const ACCENT: u32 = 0x7aa2f7;
const USER: u32 = 0x9ece6a;
const ASSISTANT: u32 = 0xbb9af7;
const WARN: u32 = 0xe0af68;
const ERROR: u32 = 0xf7768e;

const SIDEBAR_W: f32 = 264.0;
const BOTTOM_H: f32 = 58.0;

struct Clerse {
    model: Model,
    conn: Option<Conn>,
    focus: FocusHandle,
    font: SharedString,
    /// Set when we could not connect at all; drawn over the canvas.
    fatal: Option<String>,
    guard: state::ModalGuard,
    started: Instant,
    _tasks: Vec<Task<()>>,
}

impl Clerse {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        // TitlebarOptions alone leaves the title empty on Wayland.
        window.set_window_title("Clerse");
        let cwd = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let tasks = vec![run_connection(cx), run_ticker(cx)];
        Clerse {
            model: Model::new(&cwd),
            conn: None,
            focus,
            font: pick_mono_font(cx),
            fatal: None,
            guard: state::ModalGuard::default(),
            started: Instant::now(),
            _tasks: tasks,
        }
    }

    fn send_all(&mut self, calls: Vec<clerse_protocol::Call>) {
        for call in calls {
            let res = match self.conn.as_mut() {
                Some(conn) => conn
                    .send(call.clone())
                    .map_err(|e| format!("send failed: {e}")),
                None => Err("not connected".to_string()),
            };
            if let Err(msg) = res {
                self.model.on_send_failed(&call); // prompts come back
                self.model.set_error(msg);
            }
        }
    }

    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Tell the modal guard what is in front, so its grace period starts when
    /// the request appears, not at the first keypress.
    fn sync_guard(&mut self) {
        let now = self.now_ms();
        self.guard.sync(self.model.front_request(), now);
    }

    fn on_incoming(&mut self, msg: Incoming) {
        self.handle_incoming(msg);
        self.sync_guard();
    }

    fn handle_incoming(&mut self, msg: Incoming) {
        match msg {
            Incoming::Msg(ServerMsg::Event(ev)) => self.model.apply(ev),
            Incoming::Msg(ServerMsg::Response(r)) => {
                let Some(call) = self.conn.as_mut().and_then(|c| c.take(r.id)) else {
                    return;
                };
                let result = match r.outcome {
                    Outcome::Result(v) => Ok(v),
                    Outcome::Error(e) => Err(e),
                };
                let next = self.model.on_response(&call, result);
                self.send_all(next);
            }
            Incoming::Closed(why) => {
                if let Some(mut conn) = self.conn.take() {
                    for call in conn.drain() {
                        self.model.on_send_failed(&call);
                    }
                }
                self.model.on_disconnected(&why);
            }
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(key) = key_name(&ev.keystroke) else {
            return;
        };
        self.sync_guard();
        if key == "ctrl-q" || key == "cmd-q" {
            return cx.quit();
        }
        // A permission modal must not take a keystroke meant for something else:
        // ignore keys just after it appears/advances, and held keys.
        if self.model.mode == Mode::Modal && (ev.is_held || self.guard.blocks(self.now_ms())) {
            return;
        }
        match key.as_str() {
            "ctrl-v" | "cmd-v" => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.model.paste(&text);
                }
            }
            _ => {
                let calls = self.model.key(&key);
                self.send_all(calls);
            }
        }
        self.sync_guard();
        cx.notify();
    }
}

/// Connects (spawning the daemon on first try), pumps messages into the model,
/// and reconnects every second after the daemon goes away.
fn run_connection(cx: &mut Context<Clerse>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let socket = socket_path();
        let mut first = true;
        loop {
            let path = socket.clone();
            let spawn_ok = first;
            let result = cx
                .background_executor()
                .spawn(async move {
                    if spawn_ok {
                        client::connect_or_spawn(&path)
                    } else {
                        client::connect(&path).map_err(|e| {
                            format!("can't reach clerse-daemon at {}: {e}", path.display())
                        })
                    }
                })
                .await;
            first = false;
            match result {
                Ok((conn, mut rx)) => {
                    let ok = this.update(cx, |v, cx| {
                        v.conn = Some(conn);
                        v.fatal = None;
                        let calls = v.model.on_connected();
                        v.send_all(calls);
                        cx.notify();
                    });
                    if ok.is_err() {
                        return; // window closed
                    }
                    while let Some(msg) = rx.next().await {
                        let ok = this.update(cx, |v, cx| {
                            v.on_incoming(msg);
                            cx.notify();
                        });
                        if ok.is_err() {
                            return;
                        }
                    }
                }
                Err(e) => {
                    let ok = this.update(cx, |v, cx| {
                        if v.fatal.is_none() {
                            v.model.set_error(e.clone());
                        }
                        v.fatal = Some(e);
                        cx.notify();
                    });
                    if ok.is_err() {
                        return;
                    }
                }
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }
    })
}

/// Redraws once a second while a permission is pending, for the countdown.
fn run_ticker(cx: &mut Context<Clerse>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let ok = this.update(cx, |v, cx| {
                if !v.model.permissions.is_empty() {
                    cx.notify();
                }
            });
            if ok.is_err() {
                return;
            }
        }
    })
}

/// gpui keystroke → the key names `Model::key` understands (see state.rs docs).
fn key_name(ks: &Keystroke) -> Option<String> {
    let m = &ks.modifiers;
    // Option-typed characters (macOS): alt alone with a produced char is text.
    if m.alt
        && !m.control
        && !m.platform
        && let Some(ch) = ks.key_char.as_ref().filter(|c| !c.is_empty())
    {
        return Some(ch.clone());
    }
    if m.control || m.alt || m.platform {
        let prefix = if m.control {
            "ctrl-"
        } else if m.alt {
            "alt-"
        } else {
            "cmd-"
        };
        return Some(format!("{prefix}{}", ks.key));
    }
    match ks.key.as_str() {
        "enter" | "escape" | "backspace" | "delete" | "left" | "right" | "up" | "down" | "home"
        | "end" | "tab" => Some(ks.key.clone()),
        "space" => Some(" ".into()),
        // ponytail: no IME composition; dead keys/compose still work through
        // key_char. Add an EntityInputHandler for CJK input.
        _ => ks.key_char.clone().filter(|c| !c.is_empty()),
    }
}

fn pick_mono_font(cx: &App) -> SharedString {
    let have = cx.text_system().all_font_names();
    for want in [
        "JetBrains Mono",
        "IBM Plex Mono",
        "Cascadia Code",
        "DejaVu Sans Mono",
        "Menlo",
        "SF Mono",
        "Consolas",
    ] {
        if have.iter().any(|f| f == want) {
            return want.into();
        }
    }
    "monospace".into()
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn alpha(hex: u32, a: f32) -> Hsla {
    let mut h = c(hex);
    h.a = a;
    h
}

/// First `max` lines of `text`, `…` if cut. Streaming cards show the tail
/// instead, so new text stays visible.
fn preview(text: &str, max_chars: usize, tail: bool) -> String {
    let text = text.trim();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_string();
    }
    if tail {
        let s: String = chars[chars.len() - max_chars..].iter().collect();
        format!("…{}", s.trim_start())
    } else {
        let s: String = chars[..max_chars].iter().collect();
        format!("{}…", s.trim_end())
    }
}

/// At most `max` chars of `text` around byte offset `cursor` (the tail before
/// it, a little after), with `…` where cut. Returns the text before and after the
/// cursor. Not `preview`: that trims, which would eat a just-typed space.
fn window_around(text: &str, cursor: usize, max: usize) -> (String, String) {
    let (before, after) = text.split_at(cursor.min(text.len()));
    let tail_room = max.min(8);
    let b: Vec<char> = before.chars().collect();
    let a: Vec<char> = after.chars().collect();
    let keep_b = b.len().min(max - tail_room.min(a.len()));
    let mut left: String = b[b.len() - keep_b..].iter().collect();
    if keep_b < b.len() {
        left.insert(0, '…');
    }
    let keep_a = a.len().min(max.saturating_sub(keep_b));
    let mut right: String = a[..keep_a].iter().collect();
    if keep_a < a.len() {
        right.push('…');
    }
    (left, right)
}

fn first_line(text: &str) -> &str {
    text.trim().lines().next().unwrap_or("")
}

impl Render for Clerse {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let canvas_w = f32::from(viewport.width) - SIDEBAR_W;
        let canvas_h = f32::from(viewport.height) - BOTTOM_H;

        let rects = state::layout(&self.model.nodes, &self.model.depth);
        let zoom = self.model.zoom;
        let scaled = |r: &Rect| Rect {
            x: r.x * zoom,
            y: r.y * zoom,
            w: r.w * zoom,
            h: r.h * zoom,
        };
        if self.model.follow_pending {
            if let Some(i) = self.model.selected_index() {
                self.model.camera = state::follow(
                    self.model.camera,
                    scaled(&rects[i]),
                    canvas_w,
                    canvas_h,
                    40.0,
                );
            }
            self.model.follow_pending = false;
        }

        div()
            .id("root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.on_key(ev, cx)))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(c(BG))
            .text_color(c(TEXT))
            .font_family(self.font.clone())
            .text_size(px(13.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(canvas_h - 42.0))
                    .child(self.render_canvas(&rects, cx)),
            )
            .child(self.render_bottom(f32::from(viewport.width)))
            .when(!self.model.permissions.is_empty(), |d| {
                d.child(self.render_modal())
            })
            .when(self.model.help, |d| d.child(render_help()))
            .when(self.model.mode == Mode::AddProject, |d| {
                d.child(self.render_add_project())
            })
    }
}

impl Clerse {
    fn render_sidebar(&self, avail: f32) -> impl IntoElement {
        let m = &self.model;
        let mut list = div().flex().flex_col().flex_shrink_0().gap(px(1.0));
        // Estimated row heights, to scroll the selected node into view.
        const PROJECT_ROW: f32 = 31.0;
        const NODE_ROW: f32 = 23.0;
        let mut y = 0.0_f32;
        let mut sel_rows = (0.0_f32, 0.0_f32);
        for p in &m.projects {
            y += PROJECT_ROW;
            let current = Some(p.id) == m.project;
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .py(px(4.0))
                    .mt(px(4.0))
                    .text_color(c(if current { TEXT } else { DIM }))
                    .child(
                        div()
                            .text_color(c(if current { ACCENT } else { FAINT }))
                            .child(if current { "▾" } else { "▸" }),
                    )
                    .child(div().truncate().child(p.name.clone())),
            );
            if !current {
                continue;
            }
            if m.nodes.is_empty() {
                y += NODE_ROW;
                list = list.child(
                    div()
                        .pl(px(28.0))
                        .text_color(c(FAINT))
                        .child("empty — Enter to start"),
                );
            }
            // ponytail: row heights are estimates (follows the selection only); a
            // uniform_list would be exact.
            // Indent by forks, not raw depth, so a long linear chat stays readable.
            let indents = state::fork_indent(&m.nodes);
            for (n, &depth) in m.nodes.iter().zip(&indents) {
                let selected = Some(n.id) == m.selected;
                if selected {
                    sel_rows = (y, y + NODE_ROW);
                }
                y += NODE_ROW;
                let (glyph, color) = match n.role {
                    Role::User => ("›", USER),
                    Role::Assistant => ("◆", ASSISTANT),
                };
                let label = match (n.status, first_line(&n.content.text)) {
                    (NodeStatus::Draft, _) => "draft".to_string(),
                    (NodeStatus::Streaming, "") => "…".to_string(),
                    (_, "") => "(empty)".to_string(),
                    (_, line) => line.to_string(),
                };
                // gpui's ellipsis doesn't kick in inside this nested flex row, so
                // cut to what fits: ~7.8px per monospace char at 13px.
                let room = (SIDEBAR_W - 90.0 - depth as f32 * 12.0) / 7.8;
                let label = preview(&label, room.max(4.0) as usize, false);
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .pl(px(24.0 + depth as f32 * 12.0))
                        .pr(px(8.0))
                        .py(px(2.0))
                        .when(selected, |d| {
                            d.bg(alpha(ACCENT, 0.14))
                                .border_l_2()
                                .border_color(c(ACCENT))
                        })
                        .child(div().text_color(c(color)).child(glyph))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(c(if selected { TEXT } else { DIM }))
                                .child(label),
                        ),
                );
            }
        }
        let offset = state::list_offset(sel_rows, y, avail);
        let mut list = list.mt(px(-offset));
        if m.projects.is_empty() {
            list = list.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .text_color(c(FAINT))
                    .child("no projects — ctrl-n"),
            );
        }

        div()
            .w(px(SIDEBAR_W))
            .h_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .overflow_hidden()
            .bg(c(PANEL))
            .border_r_1()
            .border_color(c(BORDER))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(c(BORDER))
                    .child(
                        div()
                            .text_color(c(DIM))
                            .text_size(px(11.0))
                            .child("PROJECTS"),
                    )
                    .child(
                        div()
                            .text_color(c(FAINT))
                            .text_size(px(11.0))
                            .child("[ ] switch"),
                    ),
            )
            .child(div().flex_1().min_h_0().overflow_hidden().child(list))
    }

    fn render_canvas(&self, rects: &[Rect], cx: &mut Context<Self>) -> impl IntoElement {
        let m = &self.model;
        let zoom = m.zoom;
        let (cam_x, cam_y) = m.camera;
        // Canvas units → screen pixels relative to the canvas area.
        let screen = |r: &Rect| Rect {
            x: r.x * zoom - cam_x,
            y: r.y * zoom - cam_y,
            w: r.w * zoom,
            h: r.h * zoom,
        };

        // Edges: parent's right-middle → child's left-middle, as straight
        // segments (an elbow when the child sits on a lower row).
        let mut edges: Vec<(Vec<(f32, f32)>, Hsla)> = vec![];
        for (i, n) in m.nodes.iter().enumerate() {
            let Some(p) = n.parent_id.and_then(|p| m.index_of(p)) else {
                continue;
            };
            let (a, b) = (screen(&rects[p]), screen(&rects[i]));
            let start = (a.x + a.w, a.y + a.h / 2.0);
            let end = (b.x, b.y + b.h / 2.0);
            let points = if (start.1 - end.1).abs() < 0.5 {
                vec![start, end]
            } else {
                let mid = start.0 + (end.0 - start.0) / 2.0;
                vec![start, (mid, start.1), (mid, end.1), end]
            };
            let hot = m.selected == Some(n.id) || m.selected == Some(m.nodes[p].id);
            edges.push((points, if hot { c(ACCENT) } else { c(0x3a4352) }));
        }
        // Draw hot edges last so they sit on top of the shared elbow segment.
        edges.sort_by_key(|(_, color)| *color == c(ACCENT));

        let edge_layer = canvas(
            move |_, _, _| edges,
            |bounds: Bounds<Pixels>, edges, window, _| {
                let o = bounds.origin;
                for (points, color) in edges {
                    let mut path = PathBuilder::stroke(px(1.0));
                    let at =
                        |(x, y): (f32, f32)| -> Point<Pixels> { point(o.x + px(x), o.y + px(y)) };
                    path.move_to(at(points[0]));
                    for &p in &points[1..] {
                        path.line_to(at(p));
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        )
        .absolute()
        .size_full();

        let mut area = div()
            .id("canvas")
            .flex_1()
            .h_full()
            .relative()
            .overflow_hidden()
            .bg(c(BG))
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                let d = ev.delta.pixel_delta(px(24.0));
                this.model.camera.0 -= f32::from(d.x);
                this.model.camera.1 -= f32::from(d.y);
                cx.notify();
            }))
            .child(edge_layer);

        // ponytail: every card is built each frame, visible or not; cull to the
        // viewport when trees reach the thousands.
        for (i, n) in m.nodes.iter().enumerate() {
            area = area.child(self.render_card(n, screen(&rects[i])));
        }

        if m.nodes.is_empty() {
            let hint = if !m.connected {
                "waiting for the daemon…"
            } else if m.project.is_none() {
                "ctrl-n to add a project"
            } else {
                "Enter to write the first prompt"
            };
            area = area.child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(c(FAINT))
                    .child(hint),
            );
        }
        if let Some(err) = &self.fatal {
            area = area.child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(520.0))
                            .p(px(16.0))
                            .bg(c(PANEL))
                            .border_1()
                            .border_color(c(ERROR))
                            .rounded(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(div().text_color(c(ERROR)).child("Can't reach the daemon"))
                            .child(div().text_color(c(DIM)).child(err.clone()))
                            .child(
                                div()
                                    .text_color(c(FAINT))
                                    .child("retrying every second · ctrl-q quits"),
                            ),
                    ),
            );
        }
        // Zoom badge, only when not at 100%.
        if (zoom - 1.0).abs() > 0.01 {
            area = area.child(
                div()
                    .absolute()
                    .top(px(8.0))
                    .right(px(10.0))
                    .text_size(px(11.0))
                    .text_color(c(FAINT))
                    .child(format!("{:.0}%", zoom * 100.0)),
            );
        }
        area
    }

    fn render_card(&self, n: &clerse_protocol::Node, r: Rect) -> impl IntoElement {
        let m = &self.model;
        let z = m.zoom;
        let selected = Some(n.id) == m.selected;
        let streaming = n.status == NodeStatus::Streaming;
        let (role, role_color) = match n.role {
            Role::User => ("you", USER),
            Role::Assistant => ("claude", ASSISTANT),
        };
        let badge = match n.status {
            NodeStatus::Draft => Some(("draft", DIM)),
            NodeStatus::Streaming => Some(("streaming", WARN)),
            NodeStatus::Error => Some(("error", ERROR)),
            NodeStatus::Done => None,
        };
        let body_text = match (&n.content.error, n.status) {
            (Some(e), NodeStatus::Error) if n.content.text.trim().is_empty() => e.clone(),
            // A streaming tail must fit in the 3 visible lines, or the cursor is clipped.
            _ => preview(&n.content.text, if streaming { 48 } else { 150 }, streaming),
        };
        let body_color = if n.status == NodeStatus::Error && n.content.text.trim().is_empty() {
            ERROR
        } else {
            TEXT
        };
        let placeholder = match n.status {
            NodeStatus::Draft => "empty draft — Enter to write",
            NodeStatus::Streaming => "thinking",
            _ => "(no text)",
        };
        let tools: Vec<String> = n
            .content
            .tools
            .iter()
            .map(|t| format!("{}{}", t.name, if t.is_error { " ✗" } else { "" }))
            .collect();
        let footer = match (tools.is_empty(), n.content.cost_usd) {
            (true, None) => None,
            (false, cost) => Some(format!(
                "⚙ {}{}",
                tools.join(" · "),
                cost.map(|c| format!("   ${c:.3}")).unwrap_or_default()
            )),
            (true, Some(cost)) => Some(format!("${cost:.3}")),
        };
        let s = |v: f32| px(v * z);

        let (text, color) = if body_text.is_empty() {
            (placeholder.to_string(), FAINT)
        } else {
            (body_text, body_color)
        };
        let body = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .line_clamp(3)
            .text_ellipsis()
            .line_height(s(16.0))
            .text_color(c(color));
        let body = if streaming {
            // Block cursor right after the live text, in the streaming colour.
            let at = text.len() + 1;
            let text = format!("{text} ▋");
            let cursor = HighlightStyle {
                color: Some(c(WARN)),
                ..Default::default()
            };
            body.child(StyledText::new(text).with_highlights([(at..at + "▋".len(), cursor)]))
        } else {
            body.child(text)
        };

        div()
            .absolute()
            .left(px(r.x))
            .top(px(r.y))
            .w(px(r.w))
            .h(px(r.h))
            .flex()
            .flex_col()
            .gap(s(4.0))
            .px(s(10.0))
            .py(s(8.0))
            .text_size(s(12.0))
            .bg(c(if selected { CARD_HI } else { CARD }))
            .rounded(s(6.0))
            .border_color(c(if selected { ACCENT } else { BORDER }))
            .when(selected, |d| d.border_2())
            .when(!selected, |d| d.border_1())
            // Role stripe on the left edge.
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(s(10.0))
                    .w(s(2.0))
                    .h(s(CARD_H - 20.0))
                    .bg(alpha(role_color, 0.7)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(s(6.0))
                    .text_size(s(10.5))
                    .child(div().text_color(c(role_color)).child(role))
                    .child(div().text_color(c(FAINT)).child(format!("#{}", n.id)))
                    .when_some(badge, |d, (label, color)| {
                        d.child(div().text_color(c(color)).child(label))
                    })
                    .child(div().flex_1())
                    .when(selected, |d| {
                        d.child(div().text_color(c(ACCENT)).child("▸"))
                    }),
            )
            .child(body)
            .when_some(footer, |d, f| {
                d.child(
                    div()
                        .text_size(s(10.5))
                        .text_color(c(DIM))
                        .truncate()
                        .child(f),
                )
            })
            .when(m.has_children(n.id), |d| {
                // Fork marker (◯) on the right edge, where the edges leave.
                d.child(
                    div()
                        .absolute()
                        .right(s(-6.0))
                        .top(s(CARD_H / 2.0 - 6.0))
                        .size(s(10.0))
                        .rounded_full()
                        .border_1()
                        .border_color(c(if selected { ACCENT } else { DIM }))
                        .bg(c(BG)),
                )
            })
            .w(px(CARD_W * z))
    }

    fn render_bottom(&self, width: f32) -> impl IntoElement {
        let m = &self.model;
        // ~7.8px per monospace char at 13px, minus padding and the mode badge.
        let width_chars = ((width - 150.0) / 7.8).max(20.0) as usize;
        let (mode, mode_color) = match m.mode {
            Mode::Normal => ("NORMAL", ACCENT),
            Mode::Insert => ("INSERT", USER),
            Mode::Modal => ("PERMIT", WARN),
            Mode::AddProject => ("ADD", WARN),
        };
        let input_line = if m.mode == Mode::Insert {
            text_with_cursor(&m.prompt.text, m.prompt.cursor, TEXT, width_chars)
        } else if m.prompt.text.is_empty() {
            div().text_color(c(FAINT)).child(match m.selected {
                Some(id) => format!("Enter to reply under #{id} · f to fork"),
                None => "Enter to write a prompt".to_string(),
            })
        } else {
            div()
                .text_color(c(DIM))
                .truncate()
                .child(format!("draft: {}", m.prompt.text))
        };

        let mut status = div()
            .flex()
            .flex_row()
            .gap(px(14.0))
            .text_size(px(11.5))
            .text_color(c(DIM));
        if let Some(p) = m.current_project() {
            status = status.child(div().text_color(c(TEXT)).child(p.name.clone()));
        }
        if m.selected.is_some() {
            status = status.child(format!("branch: {}", m.branch_label()));
        }
        status = status.child(format!(
            "model: {}",
            m.model_label().unwrap_or_else(|| "default".into())
        ));
        let status_color = if m.status_is_error() || !m.connected {
            ERROR
        } else {
            DIM
        };
        status = status
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(c(status_color))
                    .child(m.status.clone()),
            )
            .child(div().text_color(c(FAINT)).child(match m.mode {
                Mode::Insert => "Enter send · Esc normal",
                _ if m.nodes.iter().any(|n| n.status == NodeStatus::Streaming) => {
                    "ctrl-c cancel · j/k move · ? help"
                }
                _ => "j/k move · f fork · Enter prompt · [ ] project · ? help",
            }));

        div()
            .h(px(BOTTOM_H))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(5.0))
            .px(px(12.0))
            .bg(c(PANEL))
            .border_t_1()
            .border_color(c(if m.mode == Mode::Insert { USER } else { BORDER }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .rounded(px(3.0))
                            .bg(alpha(mode_color, 0.18))
                            .text_color(c(mode_color))
                            .text_size(px(11.0))
                            .child(format!("[{mode}]")),
                    )
                    .child(div().text_color(c(mode_color)).child(">"))
                    .child(input_line),
            )
            .child(status)
    }

    fn render_modal(&self) -> impl IntoElement {
        let m = &self.model;
        let req = &m.permissions[0];
        let more = m.permissions.len() - 1;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let left_s = (req.deadline_ms - now_ms).max(0) / 1000;

        let mut panel = div()
            .w(px(600.0))
            .max_h(px(520.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(16.0))
            .bg(c(PANEL))
            .border_1()
            .border_color(c(WARN))
            .rounded(px(8.0))
            .shadow_lg();

        let title = if state::is_question(req) {
            "Claude is asking".to_string()
        } else {
            format!("Allow {}?", req.tool_name)
        };
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(div().text_color(c(WARN)).text_size(px(15.0)).child(title))
                .child(div().flex_1())
                .when(more > 0, |d| {
                    d.child(div().text_color(c(DIM)).child(format!("+{more} queued")))
                })
                .when(req.deadline_ms > 0, |d| {
                    d.child(
                        div()
                            .text_color(c(if left_s < 15 { ERROR } else { DIM }))
                            .child(format!("auto-deny in {left_s}s")),
                    )
                }),
        );
        if Some(req.project_id) != m.project {
            let name = m
                .projects
                .iter()
                .find(|p| p.id == req.project_id)
                .map_or_else(
                    || format!("project #{}", req.project_id),
                    |p| p.name.clone(),
                );
            panel = panel.child(
                div()
                    .text_color(c(ACCENT))
                    .child(format!("from project: {name}")),
            );
        }
        if let Some(desc) = &req.description {
            panel = panel.child(div().text_color(c(TEXT)).child(desc.clone()));
        }
        if let Some(reason) = &req.decision_reason {
            panel = panel.child(div().text_color(c(DIM)).child(reason.clone()));
        }

        let hints: Vec<(&str, &str)>;
        if state::is_question(req) {
            let qs = state::questions(req);
            if let Some(q) = qs.get(m.question_index()) {
                let header = if q.header.is_empty() {
                    String::new()
                } else {
                    format!("{} · ", q.header)
                };
                panel = panel.child(div().text_color(c(TEXT)).child(format!(
                    "{header}{}{}",
                    q.question,
                    if qs.len() > 1 {
                        format!("  ({}/{})", m.question_index() + 1, qs.len())
                    } else {
                        String::new()
                    }
                )));
                let mut opts = div().flex().flex_col().gap(px(2.0));
                for (i, (label, desc)) in q.options.iter().enumerate() {
                    let on = i == m.option_cursor;
                    opts = opts.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(10.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(4.0))
                            .when(on, |d| d.bg(alpha(ACCENT, 0.18)))
                            .child(
                                div()
                                    .text_color(c(if on { ACCENT } else { FAINT }))
                                    .child(format!("{}", i + 1)),
                            )
                            .child(
                                div()
                                    .text_color(c(if on { TEXT } else { DIM }))
                                    .child(label.clone()),
                            )
                            .child(div().text_color(c(FAINT)).truncate().child(desc.clone())),
                    );
                }
                panel = panel.child(opts);
            }
            hints = vec![
                ("j/k", "move"),
                ("1-9", "pick"),
                ("Enter", "answer"),
                ("n", "decline"),
            ];
        } else {
            let pretty = serde_json::to_string_pretty(&req.input).unwrap_or_default();
            // Long values wrap (never cut): the user must read what they approve.
            const MAX_LINES: usize = 24;
            let total = pretty.lines().count();
            let mut lines: Vec<String> = pretty.lines().take(MAX_LINES).map(String::from).collect();
            if total > MAX_LINES {
                lines.push(format!("… {} more lines", total - MAX_LINES));
            }
            panel = panel.child(
                div()
                    .p(px(10.0))
                    .bg(c(BG))
                    .rounded(px(4.0))
                    .text_size(px(12.0))
                    .text_color(c(DIM))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .children(lines.into_iter().map(|l| div().w_full().child(l))),
            );
            hints = vec![
                ("y", "allow"),
                ("n", "deny"),
                ("a", "always"),
                ("d", "defer"),
            ];
        }
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(16.0))
                .children(hints.into_iter().map(|(k, what)| key_hint(k, what))),
        );

        div()
            .absolute()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(0x000000, 0.55))
            .child(panel)
    }

    fn render_add_project(&self) -> impl IntoElement {
        let input = &self.model.path_input;
        div()
            .absolute()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(0x000000, 0.45))
            .child(
                div()
                    .w(px(600.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(16.0))
                    .bg(c(PANEL))
                    .border_1()
                    .border_color(c(ACCENT))
                    .rounded(px(8.0))
                    .child(div().text_color(c(ACCENT)).child("Add project"))
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .bg(c(BG))
                            .rounded(px(4.0))
                            .child(text_with_cursor(&input.text, input.cursor, TEXT, 64)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(16.0))
                            .child(key_hint("Enter", "add"))
                            .child(key_hint("Esc", "cancel"))
                            .child(key_hint("ctrl-u", "clear")),
                    ),
            )
    }
}

fn render_help() -> impl IntoElement {
    let rows = [
        ("j / k", "next / previous node (tree order)"),
        ("g g / G", "first / last node"),
        ("h / l, arrows", "pan the canvas (mouse wheel too)"),
        ("+ / - / 0", "zoom in / out / reset"),
        ("f", "fork: new branch under the selected node"),
        ("Enter or i", "write a prompt (insert mode)"),
        ("Enter (insert)", "send it · Esc back to normal"),
        ("[ / ]", "previous / next project"),
        ("ctrl-n", "add a project by path"),
        ("y n a d", "permission: allow · deny · always · defer"),
        ("ctrl-v", "paste · ctrl-q quit"),
        ("ctrl-c", "cancel the running turn"),
        (":", "command palette (not in v0)"),
    ];
    div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(alpha(0x000000, 0.55))
        .child(
            div()
                .w(px(520.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .p(px(16.0))
                .bg(c(PANEL))
                .border_1()
                .border_color(c(BORDER))
                .rounded(px(8.0))
                .child(div().text_color(c(ACCENT)).mb(px(6.0)).child("Keys"))
                .children(rows.into_iter().map(|(k, what)| {
                    div()
                        .flex()
                        .flex_row()
                        .child(div().w(px(150.0)).text_color(c(TEXT)).child(k))
                        .child(div().text_color(c(DIM)).child(what))
                }))
                .child(
                    div()
                        .mt(px(8.0))
                        .text_color(c(FAINT))
                        .child("any key closes"),
                ),
        )
}

fn key_hint(key: &str, what: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .gap(px(6.0))
        .child(
            div()
                .px(px(5.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(c(BORDER))
                .text_color(c(TEXT))
                .child(key.to_string()),
        )
        .child(div().text_color(c(DIM)).child(what.to_string()))
}

/// One line of text with a thin bar cursor at byte offset `cursor`.
fn text_with_cursor(text: &str, cursor: usize, color: u32, max_chars: usize) -> gpui::Div {
    let (before, after) = window_around(text, cursor, max_chars);
    div()
        .flex()
        .flex_row()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .text_color(c(color))
        .whitespace_nowrap()
        .when(!before.is_empty(), |d| d.child(before))
        .child(div().w(px(2.0)).h(px(15.0)).bg(c(USER)))
        .when(!after.is_empty(), |d| d.child(after))
}

/// Temporary `--fixture` view: the scene as monospace text.
struct ScenePlaceholder(clerse_ui::scene::Scene);

impl Render for ScenePlaceholder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use clerse_ui::scene::{Body, Item};
        let sc = &self.0;
        let mut out = String::new();
        let crumb: Vec<&str> = sc.crumb.iter().map(|c| c.text.as_str()).collect();
        out += &format!(
            "{}   zoom {}%  inbox {}  sample_data {}\n\n",
            crumb.join(" / "),
            sc.zoom_percent,
            sc.inbox,
            sc.sample_data
        );
        for s in &sc.sections {
            out += &format!("[{}] {}", s.id, s.label);
            if let Some(n) = s.count {
                out += &format!(" ({n})");
            }
            out += "\n";
            for w in sc.windows.iter().filter(|w| w.section == Some(s.id)) {
                let items = match &w.body {
                    Body::Thread { items, .. } => items.len(),
                    _ => 0,
                };
                let perm = match &w.body {
                    Body::Thread { items, .. } => {
                        items.iter().any(|i| matches!(i, Item::Permission(_)))
                    }
                    _ => false,
                };
                out += &format!(
                    "    #{} {:?} {:?} {} {:?} items={}{}{}{}\n",
                    w.id,
                    w.kind,
                    w.title,
                    w.meta.as_deref().unwrap_or(""),
                    w.dot,
                    items,
                    if perm { " +permission" } else { "" },
                    if w.folded { " folded" } else { "" },
                    if sc.selected == Some(w.id) {
                        " SELECTED"
                    } else {
                        ""
                    },
                );
            }
        }
        out += "\nlinks\n";
        for l in &sc.links {
            out += &format!(
                "    {:?}: #{} item {} att {:?} -> #{}\n",
                l.kind, l.from_win, l.from_item, l.from_attachment, l.to_win
            );
        }
        div()
            .size_full()
            .bg(rgb(0x141313))
            .text_color(rgb(0xece8e7))
            .font_family("monospace")
            .text_size(px(16.0))
            .p(px(24.0))
            .child(out)
    }
}

/// `--replay <tape>`: serve a recorded daemon session on a private socket and point this
/// process at it. The UI still talks NDJSON over a socket; only the peer is a tape.
fn start_replay(tape: &str) -> std::io::Result<()> {
    let tape = clerse_tape::Tape::load(std::path::Path::new(tape))?;
    let socket = std::env::temp_dir().join(format!("clerse-replay-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket)?;
    // SAFETY: no other thread exists yet; `socket_path()` reads this later.
    unsafe { std::env::set_var("CLERSE_SOCKET", &socket) };
    std::thread::spawn(move || {
        if let Err(e) = clerse_tape::serve(tape, listener, 1.0) {
            eprintln!("clerse: replay ended: {e}");
        }
    });
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // Gallery fixtures show the theme components instead of a scene: page 0 canvas, page 1 menu.
    let mut gallery_page = None;
    let fixture = args.iter().position(|a| a == "--fixture").and_then(|i| {
        let name = args.get(i + 1).cloned().unwrap_or_default();
        if let Some(p) = clerse_ui::fixtures::gallery_page(&name) {
            gallery_page = Some(p);
            return None;
        }
        Some(clerse_ui::fixtures::load(&name).unwrap_or_else(|| {
            eprintln!(
                "clerse: unknown fixture {name:?}; valid: {}",
                clerse_ui::fixtures::all_names().join(", ")
            );
            std::process::exit(2);
        }))
    });
    if let Some(i) = args.iter().position(|a| a == "--replay") {
        let tape = args.get(i + 1).cloned().unwrap_or_default();
        if let Err(e) = start_replay(&tape) {
            eprintln!("clerse: can't replay {tape:?}: {e}");
            std::process::exit(2);
        }
    }
    Application::new()
        .with_assets(clerse_theme::Assets)
        .run(move |cx: &mut App| {
            clerse_theme::init(cx);
            // Gallery pages are laid out at the mockups' 1600 x 1000.
            let (w, h) = if gallery_page.is_some() {
                (1600.0, 1000.0)
            } else {
                (1280.0, 800.0)
            };
            let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Clerse".into()),
                    ..Default::default()
                }),
                app_id: Some("clerse".into()),
                window_min_size: Some(size(px(640.0), px(400.0))),
                ..Default::default()
            };
            let opened = match fixture {
                _ if gallery_page.is_some() => {
                    let page = gallery_page.unwrap_or(0);
                    cx.open_window(options, |_, cx| {
                        cx.new(|_| clerse_theme::gallery::Gallery::new(page))
                    })
                    .map(|_| ())
                }
                Some(scene) => cx
                    .open_window(options, |_, cx| cx.new(|_| ScenePlaceholder(scene)))
                    .map(|_| ()),
                None => cx
                    .open_window(options, |window, cx| cx.new(|cx| Clerse::new(window, cx)))
                    .map(|_| ()),
            };
            if let Err(e) = opened {
                eprintln!("clerse: can't open a window: {e}");
                cx.quit();
            }
            // Closing the window ends the app (Linux keeps running otherwise).
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
}
