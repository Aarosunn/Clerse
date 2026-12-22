//! `genui [sample.json …]`: plays recorded Claude replies and forms their UI as the text arrives.
//!
//! No arguments: every file in `dev/genui/samples`. A sample is
//! `{"prompt", "model", "deltas": [[ms since the request, "text"], …]}`, recorded from the real CLI
//! by `dev/genui/record.py`.
//!
//! Keys: left / right another sample, space again, s slow motion, t skip to the end, r raw text,
//! o the old way of forming (every part at once, as the text arrives) and back.
//! For checks: `--at <ms>` runs to that moment in 60 fps steps and holds it; `--stats <file>` plays
//! the sample once, writes frame times and quits; `--size <w>x<h>`; `--no-wait` cuts the time
//! before the first word; `--old` starts the old way.

use std::path::PathBuf;
use std::time::Instant;

use clerse_genui::build::{Look, reply};
use clerse_genui::lang::split;
use clerse_genui::motion::{Motion, Spring};
use clerse_genui::pace::Pace;
use clerse_genui::paint::{Ruler, paint};
use clerse_theme::motion::breath;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, App, AppContext, Application, Bounds, Context, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, ScrollWheelEvent, SharedString,
    StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowBounds, WindowOptions,
    canvas, div, px, size,
};

const COLUMN: f32 = 760.;
const HEAD: f32 = 52.;
/// Waiting for the owner's look: played first, under a notice. Empty this once approved.
const REVIEW: [&str; 3] = ["6a-bst", "7a-adder", "7b-lowpass"];
const NOTICE: f32 = 40.;

struct Sample {
    name: String,
    prompt: String,
    model: String,
    /// (ms, text)
    deltas: Vec<(f32, String)>,
}

impl Sample {
    fn load(path: &PathBuf) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let deltas = v["deltas"].as_array().ok_or("no deltas")?.iter();
        Ok(Self {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into())
                .unwrap_or_default(),
            prompt: v["prompt"].as_str().unwrap_or("").into(),
            model: v["model"].as_str().unwrap_or("").into(),
            deltas: deltas
                .filter_map(|d| Some((d[0].as_f64()? as f32, d[1].as_str()?.to_string())))
                .collect(),
        })
    }
    /// Its place among those to review.
    fn review(&self) -> Option<usize> {
        REVIEW.iter().position(|r| *r == self.name)
    }
    fn end(&self) -> f32 {
        self.deltas.last().map_or(0., |d| d.0)
    }
}

#[derive(Default)]
struct Stats {
    path: Option<String>,
    /// ms between frames, and spent in parse + layout + springs, and in painting.
    gaps: Vec<f32>,
    work: Vec<f32>,
    paint: Vec<f32>,
}

struct Player {
    samples: Vec<Sample>,
    at: usize,
    /// Playback position, ms.
    t: f32,
    slow: bool,
    raw: bool,
    skip_wait: bool,
    look: Look,
    /// The text as it is let out; the old way shows it as it arrives.
    pace: Pace,
    text: String,
    used: usize,
    ended: bool,
    motion: Motion,
    ruler: Option<Ruler>,
    width: f32,
    scroll: Spring,
    /// Following the newest line; off once the wheel moves up.
    follow: bool,
    last: Option<Instant>,
    freeze: Option<f32>,
    stats: Stats,
    clock: f32,
    focus: FocusHandle,
}

impl Player {
    fn restart(&mut self) {
        self.text.clear();
        self.pace = Pace::default();
        self.used = 0;
        self.ended = false;
        self.motion = Motion::default();
        self.motion.still = clerse_theme::motion::disabled();
        self.scroll = Spring::default();
        self.follow = true;
        self.last = None;
        self.t = if self.skip_wait { self.first() } else { 0. };
        self.pace.until(self.t);
        self.build();
    }
    fn first(&self) -> f32 {
        self.samples[self.at]
            .deltas
            .first()
            .map_or(0., |d| (d.0 - 300.).max(0.))
    }
    /// The same reply again, the other way.
    fn other_look(&mut self) {
        self.look = match self.look {
            Look::Drawn => Look::Direct,
            Look::Direct => Look::Drawn,
        };
        self.restart();
    }
    fn go(&mut self, by: isize) {
        let n = self.samples.len() as isize;
        self.at = (self.at as isize + by).rem_euclid(n) as usize;
        self.restart();
    }

    /// Move time on by `ms`; `true` while there is more to come or something moves.
    fn advance(&mut self, ms: f32, view_h: f32) -> bool {
        self.t += ms;
        let s = &self.samples[self.at];
        let from = self.text.len();
        while let Some((at, d)) = s.deltas.get(self.used)
            && *at <= self.t
        {
            if self.look == Look::Drawn {
                self.pace.until(*at);
                self.pace.push(d);
            } else {
                self.text.push_str(d);
            }
            self.used += 1;
        }
        let mut ended = self.used == s.deltas.len();
        if self.look == Look::Drawn {
            if ended {
                self.pace.end();
            }
            self.pace.until(self.t);
            self.text.push_str(&self.pace.text()[from..]);
            ended = self.pace.done();
        }
        if self.text.len() != from || ended != self.ended {
            self.ended = ended;
            self.build();
        }
        let mut moving = self.motion.step(ms / 1000.);
        let most = (self.motion.size.1 - view_h).max(0.);
        self.scroll.to = if self.follow {
            most
        } else {
            self.scroll.to.clamp(0., most)
        };
        moving |= self.scroll.step(ms / 1000.);
        moving || !self.ended
    }

    fn build(&mut self) {
        let Some(ruler) = &self.ruler else { return };
        let tree = reply(
            &split(&self.text, self.ended),
            self.ended,
            ruler,
            self.width,
            self.look,
        );
        self.motion.aim(&tree);
    }

    fn write_stats(&self) {
        let Some(path) = &self.stats.path else { return };
        let sum = |v: &[f32]| {
            let mut v = v.to_vec();
            v.sort_by(f32::total_cmp);
            let at = |q: f32| {
                v.get(((v.len() as f32 - 1.) * q) as usize)
                    .copied()
                    .unwrap_or(0.)
            };
            serde_json::json!({"n": v.len(), "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": at(1.)})
        };
        let out = serde_json::json!({
            "sample": self.samples[self.at].name,
            "frame_gap_ms": sum(&self.stats.gaps),
            "work_ms": sum(&self.stats.work),
            "paint_ms": sum(&self.stats.paint),
        });
        if let Err(e) = std::fs::write(path, out.to_string()) {
            eprintln!("genui: {path}: {e}");
        }
    }

    fn button(
        &self,
        id: &'static str,
        label: &str,
        on: bool,
        cx: &mut Context<Self>,
        f: fn(&mut Self),
    ) -> AnyElement {
        div()
            .id(id)
            .px_2()
            .py_1()
            .rounded_md()
            .text_size(px(12.5))
            .text_color(color(if on { TEXT } else { TEXT_SECONDARY }))
            .bg(color(if on { SEGMENT_SELECTED } else { WINDOW }))
            .hover(|s| s.bg(color(WIN_CTL_HOVER)))
            .child(SharedString::from(label.to_string()))
            .on_click(cx.listener(move |p, _, _, cx| {
                f(p);
                cx.notify();
            }))
            .into_any_element()
    }
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.ruler.is_none() {
            self.ruler = Some(Ruler::new(window));
            window.focus(&self.focus);
        }
        let view = window.viewport_size();
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));
        let width = (vw - 64.).clamp(240., COLUMN);
        // The prompt's lines are only known roughly here; the reply follows its end either way.
        let lines = (self.samples[self.at].prompt.len() as f32 * 6.9 / (width * 0.8 - 32.))
            .ceil()
            .max(1.);
        let head_h = 38. + lines * 23.;
        let review = self.samples[self.at].review();
        let view_h = vh - HEAD - head_h - 16. - review.map_or(0., |_| NOTICE);
        if (width - self.width).abs() > 0.5 {
            self.width = width;
            if self.freeze.is_some() {
                self.restart(); // the window took another size: form again at this one
            }
            self.build();
        }
        let now = Instant::now();
        let gap = self
            .last
            .replace(now)
            .map(|l| (now - l).as_secs_f32() * 1000.);
        let moving = if let Some(stop) = self.freeze {
            while self.t < stop {
                self.advance(1000. / 60., view_h);
            }
            false
        } else {
            // After an idle spell the clock starts again, it does not catch up.
            let ms = gap.unwrap_or(0.).min(100.);
            let ms = if self.slow { ms / 5. } else { ms };
            self.clock += ms;
            if self.stats.path.is_some() && self.stats.gaps.len() < 100_000 {
                self.stats.gaps.extend(gap);
            }
            self.advance(ms, view_h)
        };
        self.stats.work.push(now.elapsed().as_secs_f32() * 1000.);
        if moving {
            window.request_animation_frame();
        } else {
            self.last = None;
            if self.stats.path.is_some() && self.freeze.is_none() {
                self.write_stats();
                cx.quit();
            }
        }

        let s = &self.samples[self.at];
        let frame = self.motion.frame();
        let (scroll, pulse) = (self.scroll.at, breath((self.clock / 1400.).fract()));
        let me = cx.entity();
        let body: AnyElement = if self.raw {
            div()
                .id("raw")
                .overflow_y_scroll()
                .size_full()
                .p_8()
                .font_family(clerse_theme::fonts::MONO_FAMILY)
                .text_size(px(12.5))
                .text_color(color(TEXT_SECONDARY))
                .child(SharedString::from(self.text.clone()))
                .into_any_element()
        } else {
            canvas(
                |_, _, _| (),
                move |b: Bounds<gpui::Pixels>, (), window, cx| {
                    let start = Instant::now();
                    let x = f32::from(b.left()) + ((f32::from(b.size.width) - width) / 2.).round();
                    let y = f32::from(b.top()) + 16. - scroll;
                    let mask = gpui::ContentMask { bounds: b };
                    window
                        .with_content_mask(Some(mask), |w| paint(&frame, (x, y), b, pulse, w, cx));
                    let ms = start.elapsed().as_secs_f32() * 1000.;
                    me.update(cx, |p, _| p.stats.paint.push(ms));
                },
            )
            .size_full()
            .into_any_element()
        };
        let info = format!(
            "{} of {}  ·  {}  ·  {:.1} s{}",
            self.at + 1,
            self.samples.len(),
            s.model,
            self.t.min(s.end()) / 1000.,
            if self.ended { "" } else { " …" }
        );
        let head = div()
            .h(px(HEAD))
            .px_4()
            .flex()
            .items_center()
            .gap_1()
            .child(self.button("prev", "‹ Previous", false, cx, |p| p.go(-1)))
            .child(self.button("next", "Next ›", false, cx, |p| p.go(1)))
            .child(self.button("again", "Again", false, cx, Self::restart))
            .child(self.button("slow", "Slow", self.slow, cx, |p| p.slow = !p.slow))
            .child(self.button(
                "look",
                if self.look == Look::Drawn {
                    "New drawing"
                } else {
                    "Old drawing"
                },
                true,
                cx,
                Self::other_look,
            ))
            .child(self.button("raw", "Text", self.raw, cx, |p| p.raw = !p.raw))
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(color(TEXT_HINT))
                    .child(SharedString::from(info)),
            );
        let prompt = div()
            .h(px(head_h))
            .flex_none()
            .flex()
            .justify_center()
            .items_start()
            .child(
                div().w(px(width)).flex().justify_end().child(
                    div()
                        .max_w(px(width * 0.8))
                        .px_4()
                        .py_2()
                        .rounded(px(BUBBLE_RADIUS))
                        .bg(color(BUBBLE_FILL))
                        .text_color(color(TEXT))
                        .text_size(px(14.))
                        .child(SharedString::from(s.prompt.clone())),
                ),
            );
        let notice = review.map(|i| {
            div()
                .h(px(NOTICE))
                .flex_none()
                .flex()
                .justify_center()
                .child(
                    div()
                        .h(px(28.))
                        .px_3()
                        .flex()
                        .items_center()
                        .rounded_md()
                        .bg(color(WARN_AMBER))
                        .text_color(color(WARN_ON_AMBER))
                        .text_size(px(12.5))
                        .child(SharedString::from(format!(
                            "New: please review  ·  {} of {}  ·  O switches between new and old",
                            i + 1,
                            REVIEW.len()
                        ))),
                )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(WINDOW))
            .font_family(clerse_theme::fonts::UI_FAMILY)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|p, e: &KeyDownEvent, _, cx| {
                match e.keystroke.key.as_str() {
                    "left" => p.go(-1),
                    "right" => p.go(1),
                    "space" => p.restart(),
                    "o" => p.other_look(),
                    "s" => p.slow = !p.slow,
                    "r" => p.raw = !p.raw,
                    "t" => p.t = p.samples[p.at].end(),
                    _ => return,
                }
                cx.notify();
            }))
            .on_scroll_wheel(cx.listener(move |p, e: &ScrollWheelEvent, _, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(40.)).y);
                let most = (p.motion.size.1 - view_h).max(0.);
                let to = (p.scroll.to - dy).clamp(0., most);
                p.follow = to >= most - 2.;
                p.scroll = Spring::rest(to);
                cx.notify();
            }))
            .child(head)
            .children(notice)
            .child(prompt)
            .child(div().flex_1().min_h_0().child(body))
    }
}

fn main() {
    let mut files: Vec<PathBuf> = Vec::new();
    let (mut freeze, mut stats, mut wh, mut skip_wait) = (None, None, (900., 1000.), false);
    let mut look = Look::Drawn;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--at" => freeze = args.next().and_then(|v| v.parse().ok()),
            "--stats" => stats = args.next(),
            "--old" => look = Look::Direct,
            "--no-wait" => skip_wait = true,
            "--size" => {
                let v = args.next().unwrap_or_default();
                if let Some((w, h)) = v.split_once('x')
                    && let (Ok(w), Ok(h)) = (w.parse(), h.parse())
                {
                    wh = (w, h);
                }
            }
            f => files.push(f.into()),
        }
    }
    if files.is_empty() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/samples");
        files = std::fs::read_dir(dir)
            .map(|d| {
                d.filter_map(|e| Some(e.ok()?.path()))
                    .filter(|p| p.extension().is_some_and(|x| x == "json"))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
    }
    let mut samples: Vec<Sample> = files
        .iter()
        .filter_map(|f| {
            Sample::load(f)
                .map_err(|e| eprintln!("genui: {}: {e}", f.display()))
                .ok()
        })
        .collect();
    samples.sort_by_key(|s| s.review().unwrap_or(REVIEW.len()));
    if samples.is_empty() {
        eprintln!("genui: no samples to play");
        std::process::exit(2);
    }
    Application::new()
        .with_assets(clerse_theme::Assets)
        .run(move |cx: &mut App| {
            clerse_theme::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(wh.0), px(wh.1)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Clerse genui".into()),
                    ..Default::default()
                }),
                app_id: Some("clerse-genui".into()),
                ..Default::default()
            };
            let opened = cx.open_window(options, |_, cx| {
                cx.new(|cx| {
                    let mut p = Player {
                        samples,
                        at: 0,
                        t: 0.,
                        slow: false,
                        raw: false,
                        skip_wait,
                        look,
                        pace: Pace::default(),
                        text: String::new(),
                        used: 0,
                        ended: false,
                        motion: Motion::default(),
                        ruler: None,
                        width: 0.,
                        scroll: Spring::default(),
                        follow: true,
                        last: None,
                        freeze,
                        stats: Stats {
                            path: stats,
                            ..Stats::default()
                        },
                        clock: 0.,
                        focus: cx.focus_handle(),
                    };
                    p.restart();
                    p
                })
            });
            if let Err(e) = opened {
                eprintln!("genui: no window: {e}");
                cx.quit();
            }
            cx.on_window_closed(|cx| cx.quit()).detach();
        });
}
