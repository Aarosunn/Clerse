//! Opt-in frame statistics for measuring streaming cost (the P3.3 streaming-cost check).
//!
//! `CLERSE_FRAME_STATS=<path>`: the live workbench records, per frame, the time spent in its
//! render path and in `derive`, and how many daemon events arrived since the previous frame.
//! After the turn's `result` plus 2 s of quiet (or when the window goes away) it writes one JSON
//! object to `<path>`. Until then it rewrites that file every second with the frames so far, so a
//! session with no turn (pan, zoom, scroll, typing) is measured too: `gap_ms` is the time between
//! frames that follow each other closely (< 250 ms, i.e. while something moves) and
//! `cpu_ms_per_frame` the process CPU (all threads: layout, paint, GPU submit) per frame from the
//! first frame to the last. `counts` is what the frames cost in work ([`Counts`]): the same on
//! every machine and under any load, which time is not. Unset: nothing is recorded.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::DrawCounters;
use serde_json::json;

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// Record process start at the top of `main()` so `FrameStats` can measure `startup_ms`
/// (process start to first rendered frame).
pub fn mark_process_start() {
    let _ = PROCESS_START.set(Instant::now());
}

fn process_start() -> Instant {
    *PROCESS_START.get_or_init(Instant::now)
}

/// Running totals of the work of drawing, read once per frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    draw: DrawCounters,
    /// Heap allocations of the process (0 in a build that does not count them).
    allocs: u64,
}

impl Counts {
    pub fn read(window: &gpui::Window) -> Self {
        Counts {
            draw: window.draw_counters(),
            allocs: super::allocs::count().unwrap_or(0),
        }
    }

    /// Each total by name. Outside of tests the batches are not counted: 0.
    pub fn named(&self) -> [(&'static str, u64); 10] {
        let d = &self.draw;
        [
            ("draws", d.draws),
            ("views", d.views),
            ("reused_views", d.reused_views),
            ("layouts", d.layouts),
            ("shapes", d.shapes),
            ("glyphs", d.glyphs),
            ("primitives", d.primitives),
            ("batches", d.batches),
            ("path_batches", d.path_batches),
            ("allocs", self.allocs),
        ]
    }
}

struct Frame {
    at: Instant,
    /// The totals when the frame started.
    counts: Counts,
    /// Process CPU ns when the frame started.
    cpu: u64,
    render_ms: f64,
    derive_ms: Option<f64>,
    events: u32,
}

pub struct FrameStats {
    path: PathBuf,
    frames: Vec<Frame>,
    events: u32,
    events_since_frame: u32,
    deltas: u32,
    /// (when, process CPU ns) at the first and the latest delta.
    first_delta: Option<(Instant, u64)>,
    last_delta: Option<(Instant, u64)>,
    result_at: Option<Instant>,
    /// Main-thread time spent applying daemon messages (model + view follow-up), all frames.
    handle_ms: f64,
    /// Elapsed ms from process start (`mark_process_start`) to the end of the first rendered frame.
    startup_ms: Option<f64>,
    written: bool,
}

impl FrameStats {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os("CLERSE_FRAME_STATS")?;
        Some(FrameStats {
            path: path.into(),
            frames: vec![],
            events: 0,
            events_since_frame: 0,
            deltas: 0,
            first_delta: None,
            last_delta: None,
            result_at: None,
            handle_ms: 0.,
            startup_ms: None,
            written: false,
        })
    }

    /// A daemon event was applied to the model.
    pub fn event(&mut self, delta: bool, result: bool) {
        self.events += 1;
        self.events_since_frame += 1;
        if delta {
            self.deltas += 1;
            let now = (Instant::now(), cpu_ns());
            self.first_delta.get_or_insert(now);
            self.last_delta = Some(now);
        }
        if result {
            self.result_at = Some(Instant::now());
        }
    }

    /// One daemon message was handled, starting at `start`.
    pub fn handled(&mut self, start: Instant) {
        self.handle_ms += start.elapsed().as_secs_f64() * 1e3;
    }

    pub fn frame(&mut self, start: Instant, derive_ms: Option<f64>, counts: Counts) {
        let first = self.startup_ms.is_none();
        let render_ms = start.elapsed().as_secs_f64() * 1e3;
        if first {
            self.startup_ms = Some(process_start().elapsed().as_secs_f64() * 1e3);
        }
        self.frames.push(Frame {
            at: start,
            counts,
            cpu: cpu_ns(),
            render_ms,
            derive_ms,
            events: std::mem::take(&mut self.events_since_frame),
        });
        if first && !self.path.as_os_str().is_empty() {
            self.snapshot();
        }
    }

    /// Write once the turn has ended and 2 s have passed with no event (called every second).
    pub fn maybe_write(&mut self) {
        let quiet = self
            .result_at
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(2));
        if quiet && !self.written {
            self.write();
        } else if !self.written {
            self.snapshot();
        }
    }

    fn write(&mut self) {
        self.written = true;
        self.snapshot();
    }

    fn snapshot(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let body = self.summary().to_string();
        let mut tmp = self.path.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        if let Err(e) = std::fs::write(&tmp, &body).and_then(|()| std::fs::rename(&tmp, &self.path))
        {
            eprintln!("clerse: frame stats to {}: {e}", self.path.display());
        }
    }

    /// Per count: the total over the session and the spread over its frames. The first frame is
    /// left out, as it lays out everything once.
    fn counts(&self) -> serde_json::Value {
        let frames = self.frames.get(1..).unwrap_or_default();
        let (Some(a), Some(b)) = (frames.first(), frames.last()) else {
            return serde_json::Value::Null;
        };
        let names = a.counts.named().into_iter().zip(b.counts.named());
        let rows = names.enumerate().map(|(i, ((name, from), (_, to)))| {
            let per_frame = (frames.windows(2))
                .map(|w| (w[1].counts.named()[i].1 - w[0].counts.named()[i].1) as f64)
                .collect();
            let row = json!({ "total": to - from, "per_frame": spread(per_frame) });
            (name.to_string(), row)
        });
        serde_json::Value::Object(rows.collect())
    }

    fn summary(&self) -> serde_json::Value {
        let render: Vec<f64> = self.frames.iter().map(|f| f.render_ms).collect();
        let derive: Vec<f64> = self.frames.iter().filter_map(|f| f.derive_ms).collect();
        let gaps: Vec<f64> = self
            .frames
            .windows(2)
            .map(|w| (w[1].at - w[0].at).as_secs_f64() * 1e3)
            .filter(|g| *g < 250.)
            .collect();
        // ms of CPU per frame over the whole session (all threads)
        let cpu_per_frame = match (self.frames.first(), self.frames.last()) {
            (Some(a), Some(b)) if self.frames.len() > 1 => {
                // saturating: a thread that exited takes its CPU out of the sum
                b.cpu.saturating_sub(a.cpu) as f64 / 1e6 / (self.frames.len() - 1) as f64
            }
            _ => 0.,
        };
        // CPU per frame while the deltas streamed: all threads, divided by frames in that span.
        let stream = match (self.first_delta, self.last_delta) {
            (Some((t0, c0)), Some((t1, c1))) => {
                let n = self
                    .frames
                    .iter()
                    .filter(|f| f.at >= t0 && f.at <= t1)
                    .count();
                let cpu_ms = (c1 - c0) as f64 / 1e6;
                json!({
                    "span_ms": (t1 - t0).as_secs_f64() * 1e3,
                    "frames": n,
                    "derives": self.frames.iter()
                        .filter(|f| f.at >= t0 && f.at <= t1 && f.derive_ms.is_some())
                        .count(),
                    "cpu_ms": cpu_ms,
                    "cpu_ms_per_frame": if n > 0 { cpu_ms / n as f64 } else { 0. },
                    "max_events_in_a_frame": self.frames.iter()
                        .filter(|f| f.at >= t0 && f.at <= t1)
                        .map(|f| f.events).max().unwrap_or(0),
                })
            }
            _ => serde_json::Value::Null,
        };
        json!({
            "frames": self.frames.len(),
            "derives": derive.len(),
            "events": self.events,
            "deltas": self.deltas,
            "handle_ms_total": self.handle_ms,
            "startup_ms": self.startup_ms,
            "render_ms": spread(render),
            "derive_ms": spread(derive),
            "gap_ms": spread(gaps),
            "cpu_ms_per_frame": cpu_per_frame,
            "counts": self.counts(),
            "stream": stream,
        })
    }
}

impl Drop for FrameStats {
    fn drop(&mut self) {
        if !self.written {
            self.write();
        }
    }
}

fn spread(mut v: Vec<f64>) -> serde_json::Value {
    if v.is_empty() {
        return serde_json::Value::Null;
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    json!({ "median": at(0.5), "p95": at(0.95), "max": v[v.len() - 1] })
}

/// CPU time of this process in ns: the sum over its live threads of `/proc/self/task/*/schedstat`
/// (first field, ns on CPU). Linux only; 0 elsewhere.
// ponytail: threads that already exited are not counted; fine for a span inside one session.
fn cpu_ns() -> u64 {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return 0;
    };
    tasks
        .flatten()
        .filter_map(|t| std::fs::read_to_string(t.path().join("schedstat")).ok())
        .filter_map(|s| s.split_whitespace().next()?.parse::<u64>().ok())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_and_cpu_clock() {
        let s = spread(vec![5., 1., 3., 2., 4.]);
        assert_eq!(s["median"], 3.);
        assert_eq!(s["max"], 5.);
        assert!(spread(vec![]).is_null());
        let a = cpu_ns();
        let mut x = 0u64;
        for i in 0..2_000_000u64 {
            x = x.wrapping_add(i * i);
        }
        assert!(x > 0 && cpu_ns() > a, "the CPU clock moves");
    }

    #[test]
    fn gaps_skip_idle_pauses() {
        let t0 = Instant::now();
        let mut st = FrameStats {
            path: PathBuf::new(),
            frames: vec![],
            events: 0,
            events_since_frame: 0,
            deltas: 0,
            first_delta: None,
            last_delta: None,
            result_at: None,
            handle_ms: 0.,
            startup_ms: None,
            written: true,
        };
        // 16 ms, 16 ms, then a 1 s idle pause (not a frame gap), then 32 ms
        for (ms, cpu) in [
            (0, 0),
            (16, 10_000_000),
            (32, 20_000_000),
            (1032, 30_000_000),
            (1064, 40_000_000),
        ] {
            st.frames.push(Frame {
                at: t0 + Duration::from_millis(ms),
                counts: Counts {
                    allocs: ms * 2,
                    ..Counts::default()
                },
                cpu,
                render_ms: 1.,
                derive_ms: None,
                events: 0,
            });
        }
        let s = st.summary();
        assert_eq!(s["gap_ms"]["max"], 32.);
        assert_eq!(s["gap_ms"]["median"], 16.);
        assert_eq!(s["cpu_ms_per_frame"], 10.);
        // The first frame is left out: 32, 64, 2064, 2128.
        assert_eq!(s["counts"]["allocs"]["total"], 2096);
        assert_eq!(s["counts"]["allocs"]["per_frame"]["median"], 64.);
        assert_eq!(s["counts"]["layouts"]["total"], 0);
    }

    #[test]
    fn first_frame_records_startup_ms_and_writes_snapshot() {
        mark_process_start();
        let path = std::env::temp_dir().join(format!(
            "clerse-frame-stats-test-{}.json",
            std::process::id()
        ));
        let mut st = FrameStats {
            path: path.clone(),
            frames: vec![],
            events: 0,
            events_since_frame: 0,
            deltas: 0,
            first_delta: None,
            last_delta: None,
            result_at: None,
            handle_ms: 0.,
            startup_ms: None,
            written: false,
        };
        st.frame(Instant::now(), None, Counts::default());
        let raw = std::fs::read_to_string(&path).expect("snapshot written on first frame");
        let v: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(v["frames"], 1);
        assert!(v["startup_ms"].as_f64().is_some_and(|ms| ms >= 0.));
        assert!(v["render_ms"]["median"].as_f64().is_some());
        let _ = std::fs::remove_file(&path);
    }
}
