use clerse_term::{Size, screen_text};

fn screen(columns: u16, rows: u16, printed: &str) -> String {
    screen_text(Size { columns, rows }, printed.as_bytes()).unwrap()
}

#[test]
fn text_comes_back_without_its_colours() {
    let printed = "Hello, \x1b[1;32mworld\x1b[0m!";
    assert_eq!(screen(20, 3, printed), "Hello, world!");
}

#[test]
fn a_line_wraps_at_the_width_of_the_terminal() {
    assert_eq!(screen(5, 3, "abcde"), "abcde");
    assert_eq!(screen(5, 3, "abcdefg"), "abcde\nfg");
}

#[test]
fn only_the_last_rows_stay_on_the_screen() {
    let printed = "one\r\ntwo\r\nthree\r\nfour\r\nfive";
    assert_eq!(screen(20, 3, printed), "three\nfour\nfive");
}

#[test]
fn letters_of_several_bytes_come_back_whole() {
    assert_eq!(screen(20, 3, "grün 日本 🦀"), "grün 日本 🦀");
}

#[test]
fn an_empty_screen_is_empty_text() {
    assert_eq!(screen(20, 3, ""), "");
}

#[test]
fn a_terminal_without_columns_or_rows_is_an_error() {
    for (columns, rows) in [(0, 3), (20, 0)] {
        let size = Size { columns, rows };
        assert!(screen_text(size, b"a").is_err(), "{size:?}");
    }
}

#[test]
fn a_prompt_cleared_with_ctrl_l_leaves_only_the_new_prompt() {
    let prompt = "\x1b]133;A\x07$ ";
    let cleared = format!("o\r\no\r\n{prompt}\x1b[H\x1b[2J{prompt}");
    assert_eq!(screen(20, 3, &cleared), "$");
    let and_more = format!("{cleared}\r\n1\r\n2\r\n3\r\n4");
    assert_eq!(screen(20, 3, &and_more), "2\n3\n4");
}

#[test]
fn rows_a_program_scrolls_away_are_gone_on_both_screens() {
    let scrolled = "a\r\nb\r\nc\x1b[22J\x1b[Hx";
    assert_eq!(screen(20, 3, scrolled), "x");
    assert_eq!(screen(20, 3, &format!("\x1b[?1049h{scrolled}")), "x");
}

#[test]
fn of_a_long_line_only_the_rows_on_the_screen_come_back() {
    assert_eq!(screen(5, 3, "abcdefghijklmnopqrs"), "fghij\nklmno\npqrs");
}

#[test]
fn a_program_may_change_the_number_of_columns() {
    let line = "x".repeat(81);
    let wide = format!("\x1b[?40h\x1b[?3h{line}");
    assert_eq!(screen(20, 3, &wide), line);
    let narrow = format!("\x1b[?40h\x1b[?3l{line}");
    assert_eq!(screen(100, 3, &narrow), format!("{}\nx", &line[1..]));
}
