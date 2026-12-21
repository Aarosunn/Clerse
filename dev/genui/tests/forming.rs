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

/// Place, step and opacity on the frame before.
type Was = ((f32, f32), Option<(f32, f32)>, f32);

/// Played as recorded: nothing visible jumps, and the finished picture stands still. A jump is a
/// sudden change of speed: a spring sets off on a 600 px move with 12 px in its first frame, a
/// teleport of 30 px is 30.
#[test]
fn nothing_jumps_while_forming() {
    for (name, d) in samples() {
        let mut m = Motion::default();
        let (mut text, mut used, mut t) = (String::new(), 0, d[0].0 - 50.);
        let mut last: HashMap<u64, Was> = HashMap::new();
        let mut worst = (0f32, String::new());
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
                let mut step = None;
                if let Some((at, before, alpha)) = last.get(&n.id) {
                    let s = (n.x - at.0, n.y - at.1);
                    step = Some(s);
                    // What has just come has no speed to compare with: it joins its neighbours'.
                    let jerk = before.map_or(0., |b| (s.0 - b.0).hypot(s.1 - b.1));
                    // Words re-wrap at once, by design.
                    if *alpha > 0.05 && !matches!(n.kind, Kind::Text { .. }) && jerk > worst.0 {
                        let what: String = format!("{:?}", n.kind).chars().take(80).collect();
                        worst = (jerk, format!("{what} at {t:.0} ms"));
                    }
                }
                now.insert(n.id, ((n.x, n.y), step, n.alpha));
            }
            last = now;
        }
        assert!(!m.step(1. / 60.), "{name}: still moving 3 s after its end");
        println!(
            "{name:<18} worst change {:>5.1} px/frame  {}",
            worst.0, worst.1
        );
        assert!(
            worst.0 < 16.,
            "{name}: speed changed by {} px in one frame: {}",
            worst.0,
            worst.1
        );
    }
}

/// A row must know its columns from the start: finding out halfway sends its panels across each other.
#[test]
fn a_row_keeps_its_columns_while_it_is_written() {
    let text = "```ui\nroot = Row([a, b, c, d])\na = Stat(\"A\", 1)\nb = Stat(\"B\", 2)\nc = Stat(\"C\", 3)\nd = Stat(\"D\", 4)\n```";
    fn cols(n: &clerse_genui::node::Node) -> Option<Vec<i32>> {
        let is = |k: &str| k.starts_with('#');
        if n.children.iter().filter(|c| is(&c.key)).count() > 1 {
            return Some(n.children.iter().map(|c| c.x as i32).collect());
        }
        n.children.iter().find_map(cols)
    }
    let mut seen: Vec<Vec<i32>> = (1..=text.len())
        .filter_map(|n| cols(&reply(&split(&text[..n], false), false, &Rough, 760.)))
        .collect();
    assert!(seen.len() > 20);
    seen.dedup();
    assert_eq!(seen.len(), 1, "{seen:?}");
}

/// Bars that come while the scale changes under them.
#[test]
fn bars_never_leave_their_axis() {
    let text =
        "```ui\nroot = Bar(\"t\", [\"a\", \"b\", \"c\", \"d\", \"e\"], [3, 8, 40, 90, 700])\n```";
    let mut m = Motion::default();
    for n in 1..=text.len() {
        m.aim(&reply(&split(&text[..n], false), false, &Rough, 760.));
        m.step(1. / 60.);
        let feet: Vec<f32> = m
            .frame()
            .iter()
            .filter(|d| matches!(d.kind, Kind::Rect { stroke: None, .. }) && d.alpha > 0.01)
            .map(|d| d.y + d.h)
            .collect();
        for f in &feet {
            assert!((f - feet[0]).abs() < 0.05, "at {n}: {feet:?}");
        }
    }
    assert!(
        m.frame()
            .iter()
            .filter(|d| matches!(d.kind, Kind::Rect { stroke: None, .. }))
            .count()
            >= 5
    );
}

/// Models like to name a figure's parts first and put them together after.
#[test]
fn a_figure_finds_its_named_parts() {
    let count = |body: &str| {
        let mut m = Motion::default();
        m.still = true;
        m.aim(&reply(
            &split(&format!("```ui\n{body}\n```"), true),
            true,
            &Rough,
            760.,
        ));
        m.frame().len()
    };
    let whole = count(
        r#"root = Circuit("t", [Down([V("V", "5 V")]), Down([R("R1", "1 k"), Par([L("M"), DUp("D")])])])"#,
    );
    let parts = "root = Circuit(\"t\", [src, load])\nsrc = Down([V(\"V\", \"5 V\")])\nload = Down([r, Par([m, d])])\nr = R(\"R1\", \"1 k\")\nm = L(\"M\")\nd = DUp(\"D\")";
    assert!(whole > 10);
    assert_eq!(count(parts), whole);
    // Names that go in circles end.
    count("root = Circuit(\"t\", [a, a, a])\na = Down([b, b, b, b])\nb = Par([a, a, a, a])");
}
