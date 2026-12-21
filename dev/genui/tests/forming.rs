//! Real recorded replies (`samples/`), formed at 60 fps without a window.

use std::collections::HashMap;

use clerse_genui::build::reply;
use clerse_genui::lang::split;
use clerse_genui::motion::Motion;
use clerse_genui::node::{Font, Kind, Measure, Node};

struct Rough;
impl Measure for Rough {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * if f.mono { 0.6 } else { 0.54 }
    }
}

fn samples() -> Vec<(String, Vec<(f32, String)>)> {
    let mut out = Vec::new();
    // GENUI_SAMPLES: another folder of recordings.
    let dir = std::env::var("GENUI_SAMPLES")
        .unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/samples").into());
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let d = v["deltas"].as_array().unwrap().iter();
        let d = d
            .map(|d| {
                (
                    d[0].as_f64().unwrap() as f32,
                    d[1].as_str().unwrap().to_string(),
                )
            })
            .collect();
        out.push((p.file_stem().unwrap().to_string_lossy().into_owned(), d));
    }
    assert!(!out.is_empty());
    out.sort_by(|a: &(String, _), b| a.0.cmp(&b.0));
    out
}

fn check(n: &Node, at: &str) {
    let ok = [n.x, n.y, n.w, n.h]
        .iter()
        .all(|v| v.is_finite() && v.abs() < 1e5)
        && n.w >= 0.
        && n.h >= 0.;
    assert!(ok, "{at}: {} is at {} {} {} {}", n.key, n.x, n.y, n.w, n.h);
    if let Kind::Line { pts, .. } | Kind::Poly { pts, .. } = &n.kind {
        assert!(
            pts.iter().all(|p| p.0.is_finite() && p.1.is_finite()),
            "{at}: {}",
            n.key
        );
    }
    let mut keys: Vec<&str> = n.children.iter().map(|c| c.key.as_str()).collect();
    keys.sort_unstable();
    let all = keys.len();
    keys.dedup();
    assert_eq!(
        all,
        keys.len(),
        "{at}: two children of {} share a key",
        n.key
    );
    n.children.iter().for_each(|c| check(c, at));
}

/// Cut after every character, at a wide and a narrow width: always a sane tree.
#[test]
fn every_cut_of_every_reply_draws() {
    std::thread::scope(|s| {
        for (name, d) in samples() {
            s.spawn(move || {
                let text: String = d.into_iter().map(|d| d.1).collect();
                for (i, _) in text.char_indices() {
                    for w in [760., 300.] {
                        check(
                            &reply(&split(&text[..i], false), false, &Rough, w),
                            &format!("{name} cut at {i}"),
                        );
                    }
                }
                let end = split(&text, true);
                check(&reply(&end, true, &Rough, 760.), &name);
                // Nothing fell back to source text.
                fn fell_back(n: &Node) -> bool {
                    n.key.ends_with('!') || n.children.iter().any(fell_back)
                }
                assert!(
                    !fell_back(&reply(&end, true, &Rough, 760.)),
                    "{name}: a statement did not draw"
                );
            });
        }
    });
}

/// Damaged input: characters dropped, doubled and swapped. It may look odd, it may not panic.
#[test]
fn damaged_replies_never_panic() {
    std::thread::scope(|s| {
        for (k, (name, d)) in samples().into_iter().enumerate() {
            s.spawn(move || {
                let mut seed = 7 + k as u64;
                let mut rnd = move |n: usize| {
                    seed = seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    (seed >> 33) as usize % n
                };
                let text: Vec<char> = d.iter().flat_map(|d| d.1.chars()).collect();
                for round in 0..400 {
                    let mut t = text.clone();
                    for _ in 0..1 + round % 12 {
                        let i = rnd(t.len());
                        match rnd(4) {
                            0 => drop(t.remove(i)),
                            1 => t.insert(i, t[i]),
                            2 => {
                                t[i] = ['"', '[', ']', '(', ')', ',', '\n', '*', '-', '9', '`']
                                    [rnd(11)]
                            }
                            _ => {
                                let j = rnd(t.len());
                                t.swap(i, j);
                            }
                        }
                    }
                    let t: String = t.into_iter().collect();
                    check(&reply(&split(&t, true), true, &Rough, 760.), &name);
                }
            });
        }
    });
}

/// Played as recorded: nothing visible jumps, and the finished picture stands still.
#[test]
fn nothing_jumps_while_forming() {
    for (name, d) in samples() {
        let mut m = Motion::default();
        let (mut text, mut used, mut t) = (String::new(), 0, d[0].0 - 50.);
        let mut last: HashMap<u64, (f32, f32, f32)> = HashMap::new();
        let mut worst = (0f32, String::new());
        let mut travel = 0f32;
        let end = d[d.len() - 1].0 + 3000.;
        while t < end {
            t += 1000. / 60.;
            let from = used;
            while used < d.len() && d[used].0 <= t {
                text.push_str(&d[used].1);
                used += 1;
            }
            if used != from {
                let done = used == d.len();
                m.aim(&reply(&split(&text, done), done, &Rough, 760.));
            }
            m.step(1. / 60.);
            let mut now = HashMap::new();
            for n in m.frame() {
                if let Some((x, y, a)) = last.get(&n.id)
                    && *a > 0.15
                    // Words re-wrap at once, by design.
                    && !matches!(n.kind, Kind::Text { .. })
                {
                    let step = (n.x - x).hypot(n.y - y);
                    travel += step * n.alpha;
                    if step > worst.0 {
                        worst = (
                            step,
                            format!("{:?} at {t:.0} ms", n.kind)
                                .chars()
                                .take(90)
                                .collect(),
                        );
                    }
                }
                now.insert(n.id, (n.x, n.y, n.alpha));
            }
            last = now;
        }
        assert!(!m.step(1. / 60.), "{name}: still moving 3 s after its end");
        println!(
            "{name:<18} worst step {:>5.1} px/frame  travel {travel:>7.0}  {}",
            worst.0, worst.1
        );
        // The spring's own top speed for a move of 400 px is 32 px a frame.
        assert!(
            worst.0 < 32.,
            "{name}: {} px in one frame: {}",
            worst.0,
            worst.1
        );
    }
}
