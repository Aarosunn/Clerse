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
