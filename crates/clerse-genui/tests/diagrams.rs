use clerse_genui::figure::Figure;
use clerse_genui::motion::Drawn;
use clerse_genui::node::{Font, Kind, Measure, P};

struct Rough;
impl Measure for Rough {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * 0.55
    }
}

fn drawn_in(width: f32, source: &str) -> Vec<Drawn> {
    let mut f = Figure::new(width, true);
    f.read(&format!("root = {source}"), true, false, &Rough);
    assert!(f.draws(), "{source}");
    let frame = f.frame();
    let height = f.size().1;
    let fits = |v: f32, most: f32| (-0.5..=most + 0.5).contains(&v);
    let within = |p: &P| fits(p.0, width) && fits(p.1, height);
    for d in &frame {
        let corners = vec![(d.x, d.y), (d.x + d.w, d.y + d.h)];
        let pts = match &d.kind {
            Kind::Line { pts, .. } => pts,
            _ => &corners,
        };
        assert!(pts.iter().all(within), "{pts:?} is cut off: {source}");
    }
    frame
}

fn drawn(source: &str) -> Vec<Drawn> {
    drawn_in(20_000., source)
}

fn random(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |n| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    }
}

fn texts(frame: &[Drawn]) -> Vec<&str> {
    let mut out = Vec::new();
    for d in frame {
        if let Kind::Text { text, .. } = &d.kind {
            out.push(text.as_str());
        }
    }
    out
}

fn text<'a>(frame: &'a [Drawn], wanted: &str) -> &'a Drawn {
    let is = |d: &&Drawn| matches!(&d.kind, Kind::Text { text, .. } if text == wanted);
    let mut found = frame.iter().filter(is);
    let one = found.next();
    let one = one.unwrap_or_else(|| panic!("no {wanted:?} in {:?}", texts(frame)));
    assert!(found.next().is_none(), "{wanted:?} is drawn twice");
    one
}

fn boxes(frame: &[Drawn]) -> Vec<&Drawn> {
    let framed = |d: &&Drawn| match d.kind {
        Kind::Rect { stroke, .. } => stroke.is_some(),
        _ => false,
    };
    frame.iter().filter(framed).skip(1).collect()
}

fn box_of<'a>(frame: &'a [Drawn], name: &str) -> &'a Drawn {
    let t = text(frame, name);
    let holds = |b: &&Drawn| b.x <= t.x && t.x + t.w <= b.x + b.w && b.y <= t.y && t.y < b.y + b.h;
    boxes(frame).into_iter().find(holds).expect("a box")
}

fn lines(frame: &[Drawn]) -> Vec<Vec<P>> {
    let line = |d: &Drawn| match &d.kind {
        Kind::Line { pts, .. } => Some(pts.clone()),
        _ => None,
    };
    frame.iter().filter_map(line).collect()
}

fn apart(a: &Drawn, b: &Drawn) -> bool {
    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
}

#[test]
fn a_label_runs_to_the_end_of_its_line_or_to_the_next_edge() {
    for (line, want) in [
        (
            "s -> b: cargo build --release",
            &["cargo build --release", "s", "b"][..],
        ),
        (
            "s -> b: read - then write",
            &["read - then write", "s", "b"],
        ),
        ("s -> b: x->y:z", &["x->y:z", "s", "b"]),
        ("s -> b: read; then write", &["read; then write", "s", "b"]),
        ("s -> b: go; ls --all", &["go; ls --all", "s", "b"]),
        ("s -->|x -> y; z: 1| b", &["x -> y; z: 1", "s", "b"]),
        (
            "s -->|x: y| b -> c: d - e",
            &["x: y", "d - e", "s", "b", "c"],
        ),
        ("s[(x;y)] -> b", &["x;y", "b"]),
        ("s -> b; b -> c", &["s", "b", "c"]),
        ("s -> b: x; b -> c: y", &["x", "y", "s", "b", "c"]),
        ("s - b: 4; b - c: 2", &["4", "2", "s", "b", "c"]),
        (
            "s -> b: 1) x; b -> c: 2) y",
            &["1) x", "2) y", "s", "b", "c"],
        ),
        ("s -> b: x;", &["x", "s", "b"]),
        ("s; -> b; c", &["s", "c"]),
    ] {
        for kind in ["Flow", "Graph"] {
            let frame = drawn(&format!(r#"{kind}("", ["{line}"])"#));
            assert_eq!(texts(&frame), want, "{kind}: {line}");
        }
    }
}

#[test]
fn an_edge_from_a_node_to_itself_is_drawn_beside_it() {
    for kind in ["Flow", "Graph"] {
        let f = drawn(&format!(
            r#"{kind}("", ["q0 -> q0: insert or delete", "q0 -> q1: 1", "q0 -> q2", "q2 -> q2", "q1 -> q1: again"])"#
        ));
        let all = lines(&f);
        assert_eq!(all.len(), 5, "{kind}: {all:?}");
        for (name, label) in [
            ("q0", Some("insert or delete")),
            ("q1", Some("again")),
            ("q2", None),
        ] {
            let node = box_of(&f, name);
            let near = |p: &P| {
                let beside =
                    |v: f32, from: f32, size: f32| (from - 3. ..=from + size + 3.).contains(&v);
                beside(p.0, node.x, node.w) && beside(p.1, node.y, node.h)
            };
            let is_loop = |l: &&Vec<P>| near(&l[0]) && near(&l[l.len() - 1]);
            let own: Vec<_> = all.iter().filter(is_loop).collect();
            assert_eq!(own.len(), 1, "{kind}: {name} in {all:?}");
            let far = own[0].iter().filter(|p| !near(p)).count();
            assert_eq!(far, 2, "{kind}: {name} hides {own:?}");
            for other in boxes(&f) {
                let label = label.map(|l| text(&f, l));
                assert!(label.is_none_or(|l| apart(l, other)), "{kind}: {name}");
                let inside = |p: &&P| {
                    p.0 > other.x
                        && p.0 < other.x + other.w
                        && p.1 > other.y
                        && p.1 < other.y + other.h
                };
                let hidden = own[0].iter().filter(|p| !near(p)).find(inside);
                assert!(hidden.is_none(), "{kind}: {name} under a box");
            }
        }
    }
}

#[test]
fn a_long_label_below_a_node_keeps_the_next_ones_off() {
    let f = drawn(r#"Graph("", ["a -> a: insert or delete a letter", "a -> b", "a -> c"])"#);
    let label = text(&f, "insert or delete a letter");
    for next in ["b", "c"] {
        assert!(apart(label, box_of(&f, next)), "{next} covers the label");
    }
}

#[test]
fn nothing_runs_through_an_edge_from_a_box_to_itself() {
    let mut rnd = random(3);
    for _ in 0..300 {
        let nodes = 3 + rnd(5);
        let edges: String = (0..nodes + rnd(4))
            .map(|i| format!(r#", "n{} -> n{}""#, rnd(nodes), nodes - 1 - i % nodes))
            .collect();
        let (own, note) = (rnd(nodes), "w".repeat(rnd(12)));
        let source = format!(r#"Flow("", ["n{own} -> n{own}: 7{note}"{edges}])"#);
        drawn_in(300., &source);
        let f = drawn(&source);
        let node = box_of(&f, &format!("n{own}"));
        let is_label = |t: &&&str| t.starts_with('7');
        let label = text(&f, texts(&f).iter().find(is_label).expect("a label"));
        let (left, right) = (node.x + node.w + 1., label.x + label.w);
        let (top, low) = (label.y, label.y + label.h);
        for l in lines(&f) {
            let through = |w: &[P]| {
                w[0].0.max(w[1].0) > left
                    && w[0].0.min(w[1].0) < right
                    && w[0].1.max(w[1].1) > top
                    && w[0].1.min(w[1].1) < low
            };
            let is_own = (l[0].0 - l[l.len() - 1].0).abs() < 1. && l[0].0 >= left - 2.;
            let hit = !is_own && l.windows(2).any(through);
            assert!(!hit, "{l:?} runs through {left}-{right}: {source}");
        }
        for b in boxes(&f) {
            let clear = b.x >= right || b.x + b.w < left || b.y >= low || b.y + b.h <= top;
            assert!(clear, "{b:?} stands on the label: {source}");
        }
    }
}

#[test]
fn a_node_shows_all_its_edges_to_itself_as_one() {
    for kind in ["Flow", "Graph"] {
        let f = drawn(&format!(
            r#"{kind}("", ["q -> q: 0", "q -> r", "q -> q", "q -> q: 1", "q -> r"])"#
        ));
        assert_eq!(texts(&f), ["0, 1", "q", "r"], "{kind}");
        assert_eq!(lines(&f).len(), 3, "{kind}");
    }
}

#[test]
fn a_star_alone_is_a_value_like_any_other() {
    for source in [
        r#"Tree("", ["*", ["+", "2", "3"], "4"])"#,
        r#"Stack("", ["(", "*"])"#,
        r#"Queue("", ["2", "*"])"#,
        r#"Array("", ["2", "*"])"#,
        r#"LinkedList("", ["2", "*"])"#,
        r#"HashTable("", ["0: *"])"#,
        r#"Heap("", ["*"])"#,
        r#"Flow("", ["m[*] -> 2"])"#,
        r#"Graph("", ["* -> 2"])"#,
    ] {
        let shown = drawn(source);
        let plain = drawn(&source.replace('*', "x"));
        assert!(texts(&shown).contains(&"*"), "{source}");
        let looks = |f: &[Drawn]| -> Vec<Kind> {
            let kinds = f.iter().map(|d| d.kind.clone());
            kinds.filter(|k| matches!(k, Kind::Rect { .. })).collect()
        };
        assert_eq!(looks(&shown), looks(&plain), "{source} is highlighted");
    }
}

#[test]
fn no_node_of_a_tree_covers_its_neighbour() {
    let mut rnd = random(7);
    fn grow(rnd: &mut impl FnMut(usize) -> usize, depth: usize) -> String {
        let name = "w".repeat(1 + rnd(3) * rnd(12));
        let kids = if depth == 0 { 2 } else { rnd(4) };
        let kids = if depth > 3 { 0 } else { kids };
        let kids: String = (0..kids)
            .map(|_| format!(", {}", grow(rnd, depth + 1)))
            .collect();
        format!(r#"["{name}"{kids}]"#)
    }
    let ui = r#"["App", ["Header", ["Logo"]], ["NavigationSidebar", ["Item"]]]"#;
    let sources = std::iter::once(ui.into()).chain((0..300).map(|_| grow(&mut rnd, 0)));
    for source in sources {
        let f = drawn(&format!(r#"Tree("", {source})"#));
        let nodes = boxes(&f);
        assert_eq!(nodes.len(), source.matches('[').count());
        for (i, a) in nodes.iter().enumerate() {
            for b in &nodes[..i] {
                let level = (a.y - b.y).abs() < 1.;
                let gap = (a.x - b.x - b.w).max(b.x - a.x - a.w);
                assert!(!level || gap > 11., "{gap} px between two in {source}");
            }
        }
    }
}
