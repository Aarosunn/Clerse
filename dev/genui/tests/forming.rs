//! Real recorded replies (`samples/`), formed at 60 fps without a window.

use std::collections::HashMap;

use clerse_genui::build::{Look, reply};
use clerse_genui::lang::split;
use clerse_genui::motion::Motion;
use clerse_genui::node::{Font, Kind, Measure, Node, P};
use clerse_genui::pace::{LAG, Pace};

/// The old way of forming and the new one hold to the same rules.
const LOOKS: [Look; 2] = [Look::Direct, Look::Drawn];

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
                // Drawn as source text.
                fn fell_back(n: &Node) -> bool {
                    n.key.ends_with('!') || n.children.iter().any(fell_back)
                }
                let text: String = d.into_iter().map(|d| d.1).collect();
                for (i, _) in text.char_indices() {
                    for (w, look) in [760., 300.].into_iter().flat_map(|w| LOOKS.map(|l| (w, l))) {
                        let tree = reply(&split(&text[..i], false), false, &Rough, w, look);
                        check(&tree, &format!("{name} cut at {i}"));
                        // Not even for a moment, while what it names is still on its way.
                        assert!(!fell_back(&tree), "{name} cut at {i}: shows its source");
                    }
                }
                let end = split(&text, true);
                let _ = LOOKS.map(|l| check(&reply(&end, true, &Rough, 760., l), &name));
                for look in LOOKS {
                    assert!(
                        !fell_back(&reply(&end, true, &Rough, 760., look)),
                        "{name}: a statement did not draw"
                    );
                }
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
                    for look in LOOKS {
                        check(&reply(&split(&t, true), true, &Rough, 760., look), &name);
                    }
                }
            });
        }
    });
}

/// Place, step and opacity on the frame before.
type Was = ((f32, f32), Option<(f32, f32)>, f32);

/// Plays a reply at 60 fps the way the player does: (what is on screen, ms) after every frame until
/// 3 s after its last text, and the motion as it ended.
fn play(d: &[(f32, String)], look: Look, mut each: impl FnMut(&Motion, f32)) -> Motion {
    let (mut m, mut pace) = (Motion::default(), Pace::default());
    let (mut text, mut used, mut t) = (String::new(), 0, d[0].0 - 50.);
    let mut was_done = false;
    if look == Look::Drawn {
        pace.until(t);
        m.aim(&reply(&[], false, &Rough, 760., look));
    }
    while t < d[d.len() - 1].0 + 3000. {
        t += 1000. / 60.;
        let from = text.len();
        while used < d.len() && d[used].0 <= t {
            match look {
                Look::Drawn => {
                    pace.until(d[used].0);
                    pace.push(&d[used].1);
                }
                Look::Direct => text.push_str(&d[used].1),
            }
            used += 1;
        }
        let mut done = used == d.len();
        if look == Look::Drawn {
            if done {
                pace.end();
            }
            pace.until(t);
            text = pace.text().into();
            done = pace.done();
        }
        if text.len() != from || done != was_done {
            was_done = done;
            m.aim(&reply(&split(&text, done), done, &Rough, 760., look));
        }
        m.step(1. / 60.);
        each(&m, t);
    }
    m
}

/// Played as recorded: nothing visible jumps, and the finished picture stands still. A jump is a
/// sudden change of speed: a spring sets off on a 600 px move with 12 px in its first frame, a
/// teleport of 30 px is 30.
#[test]
fn nothing_jumps_while_forming() {
    for (name, d) in samples() {
        for look in LOOKS {
            let mut last: HashMap<u64, Was> = HashMap::new();
            let mut worst = (0f32, String::new());
            let mut m = play(&d, look, |m, t| {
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
            });
            assert!(
                !m.step(1. / 60.),
                "{name} {look:?}: still moving 3 s after its end"
            );
            println!(
                "{name:<18} {look:?} worst change {:>5.1} px/frame  {}",
                worst.0, worst.1
            );
            assert!(
                worst.0 < 16.,
                "{name} {look:?}: speed changed by {} px in one frame: {}",
                worst.0,
                worst.1
            );
        }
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
        .filter_map(|n| {
            cols(&reply(
                &split(&text[..n], false),
                false,
                &Rough,
                760.,
                Look::Direct,
            ))
        })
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
        m.aim(&reply(
            &split(&text[..n], false),
            false,
            &Rough,
            760.,
            Look::Direct,
        ));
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
        LOOKS.map(|look| {
            let mut m = Motion::default();
            m.still = true;
            m.aim(&reply(
                &split(&format!("```ui\n{body}\n```"), true),
                true,
                &Rough,
                760.,
                look,
            ));
            m.frame().len()
        })
    };
    let whole = count(
        r#"root = Circuit("t", [Down([V("V", "5 V")]), Down([R("R1", "1 k"), Par([L("M"), DUp("D")])])])"#,
    );
    let parts = "root = Circuit(\"t\", [src, load])\nsrc = Down([V(\"V\", \"5 V\")])\nload = Down([r, Par([m, d])])\nr = R(\"R1\", \"1 k\")\nm = L(\"M\")\nd = DUp(\"D\")";
    assert!(whole.iter().all(|n| *n > 10));
    assert_eq!(count(parts), whole);
    // Names that go in circles end.
    count("root = Circuit(\"t\", [a, a, a])\na = Down([b, b, b, b])\nb = Par([a, a, a, a])");
}

/// Every figure of a finished tree that is drawn by hand, with its place.
fn drawings<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
    if n.play.is_some() {
        out.push(n);
    }
    n.children.iter().for_each(|c| drawings(c, out));
}

/// The part of `n` that holds the wires and boxes.
fn board(n: &Node) -> Option<&Node> {
    if ["tree", "logic", "circuit"].contains(&n.key.as_str()) {
        return Some(n);
    }
    n.children.iter().find_map(board)
}

/// Lines (absolute) and boxes (l, t, r, b) in a node, and the first and last moment of its cues.
#[derive(Default)]
struct Ink {
    lines: Vec<Vec<P>>,
    boxes: Vec<[f32; 4]>,
    from: Option<f32>,
    till: f32,
}

impl Ink {
    fn of(n: &Node) -> Self {
        let mut i = Self::default();
        i.add(n, (0., 0.));
        i
    }
    fn add(&mut self, n: &Node, at: P) {
        let at = (at.0 + n.x, at.1 + n.y);
        if let Some(c) = n.cue {
            self.from = Some(self.from.map_or(c.at, |f| f.min(c.at)));
            self.till = self.till.max(c.at + c.dur);
        }
        match &n.kind {
            Kind::Line { pts, .. } => self
                .lines
                .push(pts.iter().map(|p| (p.0 + at.0, p.1 + at.1)).collect()),
            Kind::Rect { .. } => self.boxes.push([at.0, at.1, at.0 + n.w, at.1 + n.h]),
            _ => {}
        }
        n.children.iter().for_each(|c| self.add(c, at));
    }
    fn at(&self, p: P) -> bool {
        self.boxes
            .iter()
            .any(|b| p.0 > b[0] - 3. && p.0 < b[2] + 3. && p.1 > b[1] - 3. && p.1 < b[3] + 3.)
            || self.lines.iter().any(|l| {
                l.windows(2).any(|w| {
                    let d = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                    let len = (d.0 * d.0 + d.1 * d.1).max(1e-3);
                    let t = (((p.0 - w[0].0) * d.0 + (p.1 - w[0].1) * d.1) / len).clamp(0., 1.);
                    (p.0 - w[0].0 - d.0 * t).hypot(p.1 - w[0].1 - d.1 * t) < 4.
                })
            })
    }
    fn touches(&self, o: &Self) -> bool {
        let ends = |i: &Self| -> Vec<P> {
            i.lines
                .iter()
                .flat_map(|l| [l[0], l[l.len() - 1]])
                .collect()
        };
        ends(self).iter().any(|p| o.at(*p))
            || ends(o).iter().any(|p| self.at(*p))
            // The bars of a ground sign hang under each other.
            || self.lines.len() == 1 && {
                let l = &self.lines[0];
                let c = ((l[0].0 + l[l.len() - 1].0) / 2., (l[0].1 + l[l.len() - 1].1) / 2.);
                o.at((c.0, c.1 - 5.))
            }
            || self
                .boxes
                .iter()
                .any(|b| o.at(((b[0] + b[2]) / 2., (b[1] + b[3]) / 2.)))
    }
}

/// A part never comes before the line that leads to it, and everything is in at the end.
#[test]
fn a_drawing_goes_along_its_lines() {
    let mut seen = 0;
    for (name, d) in samples() {
        let text: String = d.into_iter().map(|d| d.1).collect();
        let tree = reply(&split(&text, true), true, &Rough, 760., Look::Drawn);
        let mut all = Vec::new();
        drawings(&tree, &mut all);
        for f in all {
            let secs = f.play.unwrap();
            assert!((0.5..=1.5).contains(&secs), "{name}: {secs} s");
            let whole = Ink::of(f);
            assert!(whole.till <= 1.001, "{name}: ends at {}", whole.till);
            fn uncued(n: &Node) -> bool {
                !matches!(n.kind, Kind::Group) && n.cue.is_none() || n.children.iter().any(uncued)
            }
            assert!(!uncued(f), "{name}: a part has no moment");
            let Some(b) = board(f) else { continue };
            seen += 1;
            let ink: Vec<Ink> = b.children.iter().map(Ink::of).collect();
            let is_line = |i: usize| matches!(b.children[i].kind, Kind::Line { .. });
            let start = |i: usize| ink[i].from.unwrap_or(0.);
            if b.key == "circuit" {
                // Whatever is drawn touches something that is there already; only one part begins.
                let alone = (0..ink.len())
                    .filter(|i| !matches!(b.children[*i].kind, Kind::Text { .. }))
                    .filter(|i| {
                        !(0..ink.len()).any(|j| {
                            j != *i
                                && start(j) < start(*i) + 1e-4
                                && ink[*i].touches(&ink[j])
                                && (start(j) < start(*i) || j < *i)
                        })
                    })
                    .map(|i| b.children[i].key.clone())
                    .collect::<Vec<_>>();
                assert_eq!(alone.len(), 1, "{name}: out of nowhere: {alone:?}");
                continue;
            }
            for l in (0..ink.len()).filter(|i| is_line(*i)) {
                let pts = &ink[l].lines[0];
                let (a, z) = (pts[0], pts[pts.len() - 1]);
                // Feedback comes back from the right, to a gate that has to be there first.
                if b.key == "logic" && a.0 > z.0 {
                    continue;
                }
                for p in (0..ink.len()).filter(|i| !is_line(*i)) {
                    let c = &b.children[p];
                    let (x, y) = (z.0 - c.x, z.1 - c.y);
                    let small = c.w < 8.;
                    if !small && x > -3. && x < c.w + 3. && y > -3. && y < c.h + 3. {
                        assert!(
                            start(p) >= ink[l].till - 1e-3,
                            "{name}: {} at {} before {} is there at {}",
                            c.key,
                            start(p),
                            b.children[l].key,
                            ink[l].till
                        );
                    }
                }
            }
        }
    }
    assert!(seen > 0 || std::env::var("GENUI_SAMPLES").is_ok());
}

/// From its first ink on, every part of a drawing is where it stays, and the drawing takes as long
/// as it should.
#[test]
fn a_drawing_never_moves() {
    // (first place, last place, first seen, whole since)
    type Seen = (P, P, f32, f32);
    for (name, d) in samples() {
        let mut parts: HashMap<u64, Seen> = HashMap::new();
        play(&d, Look::Drawn, |m, t| {
            for n in m.frame().iter().filter(|n| n.placed && n.alpha > 0.02) {
                if matches!(n.kind, Kind::Group | Kind::Outline) {
                    continue;
                }
                let at = match &n.kind {
                    Kind::Line { pts, .. } | Kind::Poly { pts, .. } => pts[0],
                    _ => (n.x + n.w / 2., n.y + n.h / 2.),
                };
                let whole = n.alpha > 0.99 && n.show >= 1.;
                let p = parts.entry(n.id).or_insert((at, at, t, f32::MAX));
                p.1 = at;
                p.3 = if whole { p.3.min(t) } else { f32::MAX };
            }
        });
        if parts.is_empty() {
            continue;
        }
        let first = parts.values().map(|p| p.2).fold(f32::MAX, f32::min);
        let last = parts.values().map(|p| p.3).fold(0., f32::max);
        let moved = parts
            .values()
            .map(|p| (p.0.0 - p.1.0).hypot(p.0.1 - p.1.1))
            .fold(0., f32::max);
        let end = d[d.len() - 1].0;
        println!(
            "{name:<18} drawn in {:.0} ms, whole {:.0} ms after the last text, moved {moved:.2} px",
            last - first,
            last - end
        );
        assert!(last < end + 3000., "{name}: never whole");
        assert!(moved < 1., "{name}: a part moved {moved} px");
        // The three the drawing was made for; a second figure (7b) counts in.
        if ["6a-bst", "7a-adder", "7b-lowpass"].contains(&name.as_str()) {
            let took = last - first;
            assert!(
                (700. ..=1500.).contains(&took),
                "{name}: drawn in {took} ms"
            );
        }
    }
}

/// On the real replies: nothing is lost, nothing waits long, and the end is quick.
#[test]
fn text_is_let_out_whole_in_order_and_soon() {
    for (name, d) in samples() {
        let all: String = d.iter().map(|d| d.1.as_str()).collect();
        let (mut p, mut used, mut t) = (Pace::default(), 0, 0.);
        let mut worst = 0f32;
        let mut done = None;
        while done.is_none() {
            t += 1000. / 60.;
            while used < d.len() && d[used].0 <= t {
                p.until(d[used].0);
                p.push(&d[used].1);
                used += 1;
            }
            if used == d.len() {
                p.end();
            }
            p.until(t);
            assert!(all.starts_with(p.text()), "{name}");
            // How long the oldest text still inside has waited.
            let mut n = 0;
            if let Some(x) = d.iter().find(|x| {
                n += x.1.len();
                n > p.text().len()
            }) {
                worst = worst.max(t - x.0);
            }
            done = p.done().then_some(t);
        }
        assert_eq!(p.text(), all);
        let after = done.unwrap() - d[d.len() - 1].0;
        println!("{name:<18} at most {worst:.0} ms behind, done {after:.0} ms after the end");
        assert!(worst < LAG * 1000. * 3., "{name}: {worst} ms behind");
        assert!(after < 400., "{name}: {after} ms after the end");
    }
}
