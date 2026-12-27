use clerse_genui::build::KINDS;
use clerse_genui::figure::Figure;
use clerse_genui::node::{Font, Measure};
use std::collections::BTreeSet;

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

const PARTS: [&str; 17] = [
    "AND", "C", "DUp", "Down", "In", "L", "NMOS", "NPN", "Out", "Par", "R", "Series", "Step",
    "Tap", "V", "XOR", "log2",
];

fn block() -> &'static str {
    let rest = TOLD.split("```ui\n").nth(1).unwrap();
    rest.split("```").next().unwrap()
}

#[test]
fn every_name_that_is_called_is_a_kind_or_a_part_of_one() {
    let code = quoted().chain([block()]);
    let called = code.flat_map(|c| {
        let before = c.split('(').rev().skip(1);
        before.map(|b| b.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap())
    });
    let called: BTreeSet<_> = called.filter(|n| !n.is_empty()).collect();
    let parts: Vec<_> = called.into_iter().filter(|n| !KINDS.contains(n)).collect();
    assert_eq!(parts, PARTS);
}

#[test]
fn the_patterns_agents_are_told_can_be_drawn_once_filled_in() {
    let fill = |pattern: &str| {
        [
            (", \u{2026}", ""),
            ("[\u{2026}]", "[\"7\", \"8*\"]"),
            ("[numbers]", "[1, 2]"),
            ("[items]", "[Text(\"a\"), Text(\"b\")]"),
            (
                "[parts]",
                "[Down([V(\"V1\", \"5 V\")]), R(\"R1\", \"1 k\")]",
            ),
            ("value", "42"),
        ]
        .iter()
        .fold(pattern.to_string(), |s, (blank, with)| {
            s.replace(blank, with)
        })
    };
    let is_kind = |q: &&str| q.split_once('(').is_some_and(|(k, _)| KINDS.contains(&k));
    let patterns: Vec<_> = quoted().filter(is_kind).collect();
    let shown = |k: &&&str| patterns.iter().any(|p| p.starts_with(&format!("{k}(")));
    let left: Vec<_> = KINDS.iter().filter(|k| !shown(k)).collect();
    assert_eq!(left, [&"Column", &"Markdown", &"Line"], "Line is as Bar");
    for p in patterns {
        assert!(draws(&format!("root = {}", fill(p))), "{}", fill(p));
    }
}
