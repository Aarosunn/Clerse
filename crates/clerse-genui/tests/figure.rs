use clerse_genui::build::KINDS;
use clerse_genui::figure::{Figure, waits};
use clerse_genui::node::{Font, Kind, Measure};

struct Rough;
impl Measure for Rough {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * 0.55
    }
}

const ADDER: &str = r#"root = Logic("Adder", ["S = XOR(A, B)", "C = AND(A, B)"])"#;
const CARRY: &str = r#"root = Logic("Adder", ["S = XOR(A, B)", "C = NAND(A, B)"])"#;

fn block(source: &str) -> String {
    format!("```ui\n{source}\n```")
}

fn seconds_to_rest(f: &mut Figure) -> f32 {
    let mut frames = 0;
    while f.step(1. / 60.) {
        frames += 1;
        assert!(frames < 60 * 20, "never comes to rest");
    }
    frames as f32 / 60.
}

#[test]
fn a_figure_is_drawn_once_and_an_edit_only_moves_it() {
    let mut f = Figure::new(600., false);
    f.write(&block(ADDER), true, false, &Rough);
    let drawing = seconds_to_rest(&mut f);
    assert!(drawing > 1., "{drawing}");
    f.write(&block(CARRY), true, true, &Rough);
    let morph = seconds_to_rest(&mut f);
    assert!(morph > 0.1 && morph < drawing / 2., "{morph} of {drawing}");
    assert!(f.frame().iter().any(|d| d.alpha > 0.99));
}

#[test]
fn a_line_of_equal_values_lies_within_its_chart() {
    for values in ["[2, 2]", "[5]", "[0, 0]", "[-2, -2]"] {
        let mut f = Figure::new(600., true);
        let source = format!(r#"root = Line("a", ["b", "c"], {values})"#);
        f.read(&source, true, false, &Rough);
        let height = f.size().1;
        for d in f.frame() {
            let mut ys = vec![d.y];
            if let Kind::Line { pts, .. } | Kind::Poly { pts, .. } = &d.kind {
                ys.extend(pts.iter().map(|p| p.1));
            }
            assert!(
                ys.iter().all(|y| (-1. ..=height).contains(y)),
                "{values}: {ys:?}"
            );
        }
    }
}

#[test]
fn a_still_figure_is_whole_from_the_first_frame() {
    let mut f = Figure::new(600., true);
    f.write(&block(ADDER), true, false, &Rough);
    let first = format!("{:?}", f.frame());
    seconds_to_rest(&mut f);
    assert_eq!(format!("{:?}", f.frame()), first);
}

#[test]
fn a_figure_waits_only_while_its_text_is_on_the_way() {
    let mut f = Figure::new(600., false);
    let half = ADDER.split_once('[').unwrap().0;
    f.write(&format!("```ui\n{half}"), false, false, &Rough);
    seconds_to_rest(&mut f);
    assert!(waits(&f.frame()));
    f.write(&block(ADDER), true, false, &Rough);
    seconds_to_rest(&mut f);
    assert!(!waits(&f.frame()));
}

const EACH: [&str; 27] = [
    r#"Col([Text("a")])"#,
    r#"Column([Text("a")])"#,
    r#"Stack([Text("a")])"#,
    r#"Row([Stat("a", 1), Stat("b", 2)])"#,
    r#"Card("a", [Text("b")])"#,
    r#"Text("a")"#,
    r#"Markdown("a")"#,
    r#"Stat("a", 1)"#,
    r#"Steps("a", [Step("b", "done")])"#,
    r#"Option("a", "b", ["c"], ["d"])"#,
    r#"Table("a", ["b"], [["c"]])"#,
    r#"Bar("a", ["b", "c"], [1, 2])"#,
    r#"Line("a", ["b", "c"], [1, 2])"#,
    r#"Plot("a", ["n^2"], [0, 9])"#,
    r#"Flow("a", ["b -> c"])"#,
    r#"Graph("a", ["b -> c"])"#,
    r#"Logic("a", ["S = XOR(A, B)"])"#,
    r#"Sequence("a", ["b -> c: d", "c -> c", "c -->> b*: e"])"#,
    r#"Timeline("a", ["1969: b", "c*"])"#,
    r#"Tree("a", ["8", "3", "9"])"#,
    r#"Heap("a", ["9", "7"])"#,
    r#"Array("a", ["1", "2"])"#,
    r#"LinkedList("a", ["1", "2"])"#,
    r#"Queue("a", ["1", "2"])"#,
    r#"HashTable("a", ["0: b", "1:"])"#,
    r#"Circuit("a", [Down([V("b", "5 V")]), R("c", "1 k"), Down([C("d", "1 F")])])"#,
    r#"Walkthrough("a", [Frame("b", Array("", ["1"])), Frame("c", Tree("", ["8", "3"]))])"#,
];

#[test]
fn every_kind_draws_and_no_other_does() {
    for (kind, call) in KINDS.iter().zip(EACH) {
        assert!(call.starts_with(&format!("{kind}(")), "{kind}: {call}");
        let mut f = Figure::new(600., true);
        f.read(&format!("root = {call}"), true, false, &Rough);
        assert!(f.draws(), "{call}");
    }
}

#[test]
fn text_that_is_no_figure_is_not_drawn() {
    let mut f = Figure::new(600., false);
    for (source, ended) in [
        ("", true),
        ("root = Canvas(1, 2)", true),
        ("root = Logic(\"a\", 7)", true),
        ("<div>hello</div>\n", false),
        ("root = Canvas([a])\na = ", false),
        ("fn main() {\n    let x = Col([1]);\n}\n", true),
    ] {
        f.read(source, ended, false, &Rough);
        assert!(!f.draws(), "{source}");
    }
    for part in ["", "ro", "root = ", "root = Lo", "root = Col([a, b])\n"] {
        f.read(part, false, false, &Rough);
        assert!(f.draws(), "{part}");
    }
    f.read(&format!("{ADDER}\nb = Canvas(1)"), true, false, &Rough);
    assert!(f.draws(), "the part that can be drawn is");
    f.read(&format!("{ADDER}\n").repeat(2000), true, false, &Rough);
    assert!(!f.draws(), "far too long");
}

#[test]
fn a_settled_figure_stands_in_its_new_width_at_once() {
    let mut f = Figure::new(600., false);
    f.read(ADDER, false, false, &Rough);
    f.settle(420., &Rough);
    f.read(ADDER, true, false, &Rough);
    f.settle(380., &Rough);
    let first = format!("{:?}", f.frame());
    assert!(!f.step(1. / 60.));
    assert_eq!(format!("{:?}", f.frame()), first);
    f.read(CARRY, true, true, &Rough);
    assert!(f.step(1. / 60.), "an edit still moves");
}

#[test]
fn cut_and_damaged_text_keeps_every_width_sound() {
    let mut seed = 11u64;
    let mut rnd = move |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for round in 0..1500 {
        let mut text: Vec<char> = Vec::new();
        for i in 0..1 + rnd(3) {
            let call = EACH[rnd(EACH.len())];
            text.extend(format!("x{i} = {call}\n").chars());
        }
        for _ in 0..rnd(8) {
            let (i, j) = (rnd(text.len()), rnd(text.len()));
            match rnd(4) {
                0 if text.len() > 1 => drop(text.remove(i)),
                1 => text.insert(i, text[j]),
                2 => text[i] = ['"', '[', ')', '(', ',', '\n', '9', '-', '*', 'é'][rnd(10)],
                _ => text.truncate(i.max(1)),
            }
        }
        let text: String = text.into_iter().collect();
        let ended = rnd(2) == 0;
        let mut f = Figure::new(40. + rnd(960) as f32, rnd(4) == 0);
        f.read(&text, ended, false, &Rough);
        for _ in 0..4 {
            f.step(0.1);
        }
        f.widen(40. + rnd(960) as f32, &Rough);
        f.step(0.3);
        let (w, h) = f.size();
        assert!(w.is_finite() && (0. ..1e5).contains(&h), "{round}: {text}");
        for d in f.frame() {
            let sound = [d.x, d.y, d.w, d.h, d.alpha, d.show];
            assert!(sound.iter().all(|v| v.is_finite()), "{round}: {text}");
            if let Kind::Line { pts, .. } | Kind::Poly { pts, .. } = &d.kind {
                assert!(
                    pts.iter().all(|p| p.0.is_finite() && p.1.is_finite()),
                    "{round}: {pts:?} {text}"
                );
            }
        }
    }
}
