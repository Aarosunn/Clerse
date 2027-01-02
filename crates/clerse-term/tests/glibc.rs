#![cfg(all(target_os = "linux", target_env = "gnu"))]

use std::process::Command;

use clerse_term::{Size, Terminal};

#[test]
fn the_engine_asks_glibc_for_no_random_function_newer_than_2_35() {
    let size = Size {
        columns: 20,
        rows: 2,
    };
    let mut terminal = Terminal::new(size, 1000).unwrap();
    assert_eq!(terminal.write(b"word"), b"");
    let (screen, _) = terminal.look().unwrap();
    assert_eq!(screen.rows[0].cells[0].text.as_str(), "w");

    let program = std::env::current_exe().unwrap();
    let readelf = Command::new("readelf")
        .args(["--dyn-syms", "-W"])
        .arg(&program)
        .output()
        .unwrap();
    assert!(readelf.status.success(), "readelf: {readelf:?}");
    let symbols = String::from_utf8(readelf.stdout).unwrap();
    assert!(
        symbols.contains(" UND "),
        "readelf listed no symbols: {symbols}"
    );
    let asked: Vec<&str> = symbols
        .lines()
        .filter(|line| line.contains("arc4random_buf") && line.contains(" UND "))
        .collect();
    assert_eq!(
        asked,
        Vec::<&str>::new(),
        "glibc 2.35 has no arc4random_buf: src/random.rs has to provide it"
    );
}
