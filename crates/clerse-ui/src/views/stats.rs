//! Opt-in frame statistics for measuring streaming cost (the P3.3 streaming-cost check).
//!
//! `CLERSE_FRAME_STATS=<path>`: the live workbench records, per frame, the time spent in its
//! render path and in `derive`, and how many daemon events arrived since the previous frame.
//! After the turn's `result` plus 2 s of quiet (or when the window goes away) it writes one JSON
//! object to `<path>`. Unset: nothing is recorded.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::json;

struct Frame {
    at: Instant,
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

    pub fn frame(&mut self, start: Instant, derive_ms: Option<f64>) {
        self.frames.push(Frame {
            at: start,
            render_ms: start.elapsed().as_secs_f64() * 1e3,
            derive_ms,
            events: std::mem::take(&mut self.events_since_frame),
        });
    }

    /// Write once the turn has ended and 2 s have passed with no event (called every second).
    pub fn maybe_write(&mut self) {
        let quiet = self
            .result_at
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(2));
        if quiet && !self.written {
            self.write();
        }
    }

    fn write(&mut self) {
        self.written = true;
        if let Err(e) = std::fs::write(&self.path, self.summary().to_string()) {
            eprintln!("clerse: frame stats to {}: {e}", self.path.display());
        }
    }

    fn summary(&self) -> serde_json::Value {
        let render: Vec<f64> = self.frames.iter().map(|f| f.render_ms).collect();
        let derive: Vec<f64> = self.frames.iter().filter_map(|f| f.derive_ms).collect();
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
            "render_ms": spread(render),
            "derive_ms": spread(derive),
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
}
