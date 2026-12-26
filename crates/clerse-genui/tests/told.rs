use clerse_genui::build::KINDS;
use clerse_genui::figure::Figure;
use clerse_genui::node::{Font, Measure};

const TOLD: &str = include_str!("../../clerse-daemon/src/features/figures.md");

struct Rough;
impl Measure for Rough {
    fn width(&self, text: &str, f: Font) -> f32 {
        text.chars().count() as f32 * f.size * 0.55
    }
}

fn draws(source: &str) -> bool {
    let mut f = Figure::new(600., true);
    f.read(source, true, false, &Rough);
    f.draws()
}

fn quoted() -> impl Iterator<Item = &'static str> {
    let lines = TOLD.lines().filter(|l| l.trim_start().starts_with("- "));
    lines.flat_map(|l| l.split('`').skip(1).step_by(2))
}

#[test]
fn agents_are_told_of_every_kind_and_of_no_other() {
    let told =
        |kind: &&str| TOLD.contains(&format!("`{kind}")) || TOLD.contains(&format!("{kind}("));
    let missing: Vec<_> = KINDS.iter().filter(|k| !told(k)).collect();
    assert_eq!(
        missing,
        [&"Column", &"Markdown"],
        "other names of Col and Text"
    );
}

#[test]
fn what_agents_are_told_can_be_drawn() {
    let block = TOLD.split("```ui\n").nth(1).unwrap();
    assert!(draws(block.split("```").next().unwrap()));
    let whole = quoted().filter(|q| q.contains("(\"title\"") && !q.contains('\u{2026}'));
    let whole: Vec<_> = whole
        .filter(|q| q.ends_with(')') && !q.contains("[parts]") && !q.contains("[items]"))
        .collect();
    assert!(whole.len() >= 8, "{whole:?}");
    for figure in whole {
        assert!(draws(&format!("root = {figure}")), "{figure}");
    }
    let circuits: Vec<_> = quoted().filter(|q| q.starts_with("[Down(")).collect();
    assert_eq!(circuits.len(), 2);
    for parts in circuits {
        assert!(draws(&format!("root = Circuit(\"t\", {parts})")), "{parts}");
    }
}
