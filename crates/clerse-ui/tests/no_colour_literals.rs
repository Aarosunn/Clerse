//! UI code takes every colour from `clerse_theme::tokens`; a literal here is a design-system leak.
//!
//! Scanned: every `.rs` file under `src/` (views included) except, in `state.rs`, everything
//! from `#[cfg(test)]` on. Banned: `rgb(0x`, `rgba(0x`, `hsla(` and `#RRGGBB` strings.

use std::fs;
use std::path::Path;

fn has_hex_colour(line: &str) -> bool {
    let b = line.as_bytes();
    (0..b.len()).any(|i| {
        b[i] == b'#' && b.len() >= i + 7 && b[i + 1..i + 7].iter().all(u8::is_ascii_hexdigit)
    })
}

fn offences(text: &str) -> Vec<(usize, String)> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| {
            let l = l.trim_start();
            !l.starts_with("//")
                && (l.contains("rgb(0x")
                    || l.contains("rgba(0x")
                    || l.contains("hsla(")
                    || has_hex_colour(l))
        })
        .map(|(i, l)| (i + 1, l.trim().to_string()))
        .collect()
}

#[test]
fn no_colour_literals_outside_state_tests() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut bad = vec![];
    let mut dirs = vec![src];
    let mut files = vec![];
    while let Some(d) = dirs.pop() {
        for entry in fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                files.push(path);
            }
        }
    }
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") {
            continue;
        }
        let mut text = fs::read_to_string(&path).unwrap();
        if let Some(i) = text.find("#[cfg(test)]").filter(|_| name == "state.rs") {
            text.truncate(i);
        }
        for (n, l) in offences(&text) {
            bad.push(format!("{name}:{n}: {l}"));
        }
    }
    assert!(
        bad.is_empty(),
        "colour literals in UI code:\n{}",
        bad.join("\n")
    );
}

#[test]
fn the_scanner_catches_each_pattern() {
    for bad in [
        "let c = rgb(0xAABBCC);",
        "let c = rgba(0xAABBCC11);",
        "let c = hsla(0., 0., 0., 1.);",
        r##"let c = "#8A4A3B";"##,
    ] {
        assert_eq!(offences(bad).len(), 1, "{bad}");
    }
    assert!(offences("let n = 3; // #123 is fine").is_empty());
}
