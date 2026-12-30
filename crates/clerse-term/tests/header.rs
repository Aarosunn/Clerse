use std::path::Path;
use std::process::Command;

const ENGINE: &str = include_str!("../src/engine.rs");

fn numbers_of_the_header() -> Vec<(String, i64)> {
    let named = ENGINE.split("\nconst GHOSTTY_").skip(1).map(|rest| {
        let (name, declared) = rest.split_once(':').unwrap();
        let (declared, _) = declared.split_once(';').unwrap();
        let is_part = |c: char| c.is_ascii_digit() || c == '-';
        let number = declared.rsplit(|c| !is_part(c)).find(|n| !n.is_empty());
        (format!("GHOSTTY_{name}"), number.unwrap().parse().unwrap())
    });
    named.collect()
}

fn sizes_and_offsets() -> Vec<(String, i64)> {
    let table = ENGINE.split_once("\nstructs_of_the_header! {\n");
    let table = table.map(|(_, rest)| rest.split_once("\n}").unwrap().0);
    let mut found = vec![];
    let mut name = "";
    for line in table.unwrap_or_default().lines().map(str::trim) {
        if let Some((_, declared)) = line.split_once(" as ") {
            let (theirs, size) = declared.split_once(" = ").unwrap();
            name = theirs;
            let size = size.strip_suffix(" {").unwrap();
            found.push((format!("sizeof({name})"), size.parse().unwrap()));
        } else if let Some((field, declared)) = line.split_once(": ") {
            let (_, offset) = declared.split_once(" = ").unwrap();
            let field = field.trim_start_matches("r#");
            let offset = offset.strip_suffix(',').unwrap();
            found.push((
                format!("offsetof({name}, {field})"),
                offset.parse().unwrap(),
            ));
        }
    }
    found
}

fn what_the_header_refuses(expected: &[(String, i64)], file: &str) -> Vec<String> {
    let checks = expected.iter().map(|(what, number)| {
        format!("_Static_assert((long long){what} == {number}, \"{what}\");\n")
    });
    let program = "#include <stddef.h>\n#include <ghostty/vt.h>\n\
        #define ghostty_mode_new(value, ansi) ((value) | ((ansi) << 15))\n"
        .to_owned();
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(file);
    std::fs::write(&file, program + &checks.collect::<String>()).unwrap();
    let compiler = Command::new("cc")
        .args(["-std=c11", "-fsyntax-only", "-fmax-errors=0", "-I"])
        .args([Path::new(env!("GHOSTTY_HEADERS")), &file])
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&compiler.stderr).into_owned();
    let refused = said
        .lines()
        .filter_map(|line| line.split_once("static assertion failed: "));
    let refused: Vec<_> = refused.map(|(_, what)| what.to_owned()).collect();
    assert_eq!(said.matches("error:").count(), refused.len(), "{said}");
    refused
}

#[test]
fn each_number_size_and_offset_is_the_one_of_the_header() {
    let numbers = numbers_of_the_header();
    let layouts = sizes_and_offsets();
    assert!(
        numbers.len() > 50 && layouts.len() > 40,
        "{numbers:?} {layouts:?}"
    );
    let all = [numbers, layouts].concat();
    assert_eq!(what_the_header_refuses(&all, "same.c"), [""; 0]);
}

#[test]
fn a_wrong_number_size_or_offset_is_refused() {
    let mut all = [numbers_of_the_header(), sizes_and_offsets()].concat();
    assert!(!all.is_empty());
    for (_, number) in &mut all {
        *number += 1;
    }
    assert_eq!(what_the_header_refuses(&all, "wrong.c").len(), all.len());
}
