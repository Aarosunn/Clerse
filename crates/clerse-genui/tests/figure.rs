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
    f.write(block(ADDER), true, false, &Rough);
    let drawing = seconds_to_rest(&mut f);
    assert!(drawing > 1., "{drawing}");
    f.write(block(CARRY), true, true, &Rough);
    let morph = seconds_to_rest(&mut f);
    assert!(morph > 0.1 && morph < drawing / 2., "{morph} of {drawing}");
    assert!(f.frame().iter().any(|d| d.alpha > 0.99));
}

#[test]
fn a_line_of_equal_values_lies_within_its_chart() {
    for values in ["[2, 2]", "[5]", "[0, 0]", "[-2, -2]"] {
        let mut f = Figure::new(600., true);
        let source = format!(r#"root = Line("a", ["b", "c"], {values})"#);
        f.write(block(&source), true, false, &Rough);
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
    f.write(block(ADDER), true, false, &Rough);
    let first = format!("{:?}", f.frame());
    seconds_to_rest(&mut f);
    assert_eq!(format!("{:?}", f.frame()), first);
}

#[test]
fn a_figure_waits_only_while_its_text_is_on_the_way() {
    let mut f = Figure::new(600., false);
    let half = ADDER.split_once('[').unwrap().0;
    f.write(format!("```ui\n{half}"), false, false, &Rough);
    seconds_to_rest(&mut f);
    assert!(waits(&f.frame()));
    f.write(block(ADDER), true, false, &Rough);
    seconds_to_rest(&mut f);
    assert!(!waits(&f.frame()));
}
