//! `CLERSE_FRAME_STATS=<path>`: frame times and counts as one JSON object, for
//! `dev/scripts/tools/perf.sh`. `gap_ms` has only frames less than 250 ms apart; `counts` leaves
//! the first frame out.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::DrawCounters;
use serde_json::json;

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

pub fn mark_process_start() {
    let _ = PROCESS_START.set(Instant::now());
}

fn process_start() -> Instant {
    *PROCESS_START.get_or_init(Instant::now)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    draw: DrawCounters,
    allocs: u64,
}

impl Counts {
    pub fn read(window: &gpui::Window) -> Self {
        Counts {
            draw: window.draw_counters(),
            allocs: super::allocs::count().unwrap_or(0),
        }
    }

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
    counts: Counts,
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
    first_delta: Option<(Instant, u64)>,
    last_delta: Option<(Instant, u64)>,
    result_at: Option<Instant>,
    handle_ms: f64,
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
        let cpu_per_frame = match (self.frames.first(), self.frames.last()) {
            (Some(a), Some(b)) if self.frames.len() > 1 => {
                b.cpu.saturating_sub(a.cpu) as f64 / 1e6 / (self.frames.len() - 1) as f64
            }
            _ => 0.,
        };
        let stream = match (self.first_delta, self.last_delta) {
            (Some((t0, c0)), Some((t1, c1))) => {
                let n = self
                    .frames
                    .iter()
                    .filter(|f| f.at >= t0 && f.at <= t1)
                    .count();
                let cpu_ms = c1.saturating_sub(c0) as f64 / 1e6;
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

fn cpu_ns() -> u64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the call writes one `timespec`, into `t`, which lives across it.
    if unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t) } != 0 {
        return 0;
    }
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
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
    fn the_cpu_clock_keeps_the_time_of_threads_that_ended() {
        let tasks = || std::fs::read_dir("/proc/self/task").unwrap().count();
        let alone = tasks();
        let a = cpu_ns();
        let busy = std::thread::spawn(|| {
            let start = cpu_ns();
            let mut x = 0u64;
            for i in 0..20_000_000u64 {
                x = std::hint::black_box(x.wrapping_add(i * i));
            }
            cpu_ns() - start
        });
        let used = busy.join().unwrap();
        let until = Instant::now() + std::time::Duration::from_secs(5);
        while tasks() > alone && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(used > 1_000_000, "the thread ran: {used} ns");
        assert!(cpu_ns() - a >= used, "{} ns kept of {used}", cpu_ns() - a);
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
