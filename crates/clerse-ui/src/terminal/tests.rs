use super::{CANNOT_SHOW, CardTerminal, Questions, ShownOutput};
use clerse_theme::components::{
    CursorShape, TerminalCell, TerminalCursor, TerminalPiece, TerminalRow, TerminalSize,
};
use clerse_theme::tokens::{TERMINAL_BG, TERMINAL_COLOURS, TERMINAL_TEXT};
use std::rc::Rc;

fn size(columns: usize, rows: usize) -> TerminalSize {
    TerminalSize { columns, rows }
}

fn shown(columns: usize, rows: usize, printed: &str) -> CardTerminal {
    CardTerminal::open(printed.as_bytes(), &[], size(columns, rows))
}

fn print(card: &mut CardTerminal, printed: &str) {
    assert_eq!(card.print(printed.as_bytes(), Questions::Answer), b"");
}

fn rows(card: &CardTerminal) -> Vec<TerminalRow> {
    card.lines().into_iter().map(|line| line.row).collect()
}

fn pieces(printed: &str) -> Vec<TerminalPiece> {
    rows(&shown(20, 2, printed))[0].to_vec()
}

fn texts(card: &CardTerminal) -> Vec<String> {
    let text = |row: &TerminalRow| row.iter().map(|piece| piece.text.as_str()).collect();
    rows(card).iter().map(text).collect()
}

fn numbered(numbers: std::ops::Range<usize>) -> String {
    numbers.map(|n| format!("\r\nline {n}")).collect()
}

fn same_rows(before: &[TerminalRow], after: &[TerminalRow]) -> Vec<bool> {
    assert_eq!(before.len(), after.len());
    let both = before.iter().zip(after);
    both.map(|(before, after)| Rc::ptr_eq(before, after))
        .collect()
}

#[test]
fn red_bold_and_swapped_text_are_pieces_with_their_colours() {
    let printed = "a \x1b[31mred\x1b[m\x1b[1mbold\x1b[m\x1b[7mswap\x1b[m z";
    let expected = [
        TerminalPiece::new(0, 2, "a "),
        TerminalPiece {
            ink: TERMINAL_COLOURS[1],
            ..TerminalPiece::new(2, 3, "red")
        },
        TerminalPiece {
            bold: true,
            ..TerminalPiece::new(5, 4, "bold")
        },
        TerminalPiece {
            ink: TERMINAL_BG,
            ground: Some(TERMINAL_TEXT),
            ..TerminalPiece::new(9, 4, "swap")
        },
        TerminalPiece::new(13, 2, " z"),
    ];
    assert_eq!(pieces(printed), expected);
}

#[test]
fn all_kinds_of_colours_come_through_and_can_be_swapped() {
    let with = |ink, ground| TerminalPiece {
        ink,
        ground,
        ..TerminalPiece::new(0, 1, "x")
    };
    let mixed = |r, g, b| u32::from_be_bytes([0, r, g, b]);
    let (cube, grey, rgb) = (mixed(255, 135, 0), mixed(8, 8, 8), mixed(1, 2, 3));
    let red = TERMINAL_COLOURS[1];
    for (codes, expected) in [
        ("38;5;208;48;5;232", with(cube, Some(grey))),
        ("38;2;1;2;3;41", with(rgb, Some(red))),
        ("38;2;1;2;3;41;7", with(red, Some(rgb))),
        ("31;7", with(TERMINAL_BG, Some(red))),
        ("41;7", with(red, Some(TERMINAL_TEXT))),
    ] {
        assert_eq!(pieces(&format!("\x1b[{codes}mx")), [expected], "{codes}");
    }
}

#[test]
fn italic_underlined_and_struck_text_keep_their_look() {
    let plain = |column, text: &'static str| TerminalPiece::new(column, 1, text);
    let expected = [
        TerminalPiece {
            italic: true,
            ..plain(0, "i")
        },
        TerminalPiece {
            underline: true,
            ..plain(1, "u")
        },
        TerminalPiece {
            struck: true,
            ..plain(2, "s")
        },
    ];
    let printed = "\x1b[3mi\x1b[m\x1b[4mu\x1b[m\x1b[9ms";
    assert_eq!(pieces(printed), expected);
}

#[test]
fn a_wide_sign_takes_two_columns_and_its_covered_cell_none() {
    let red = TerminalPiece {
        ink: TERMINAL_COLOURS[1],
        ..TerminalPiece::new(1, 2, "漢")
    };
    let expected = [
        TerminalPiece::new(0, 1, "a"),
        red,
        TerminalPiece::new(3, 1, "b"),
    ];
    assert_eq!(pieces("a\x1b[31m漢\x1b[mb"), expected);
    assert_eq!(pieces("a漢b"), [TerminalPiece::new(0, 4, "a漢b")]);
    assert_eq!(pieces("a漢"), [TerminalPiece::new(0, 3, "a漢")]);
}

#[test]
fn blanks_behind_the_text_are_drawn_only_where_they_show() {
    assert_eq!(pieces("  a  "), [TerminalPiece::new(0, 3, "  a")]);
    assert_eq!(pieces("   "), []);
    assert_eq!(pieces("a\x1b[3Cb"), [TerminalPiece::new(0, 5, "a   b")]);
    let to_the_edge = TerminalPiece {
        ground: Some(TERMINAL_COLOURS[4]),
        ..TerminalPiece::new(1, 19, " ".repeat(19))
    };
    let expected = [TerminalPiece::new(0, 1, "a"), to_the_edge];
    assert_eq!(pieces("a\x1b[44m\x1b[K"), expected);
    let underlined = TerminalPiece {
        underline: true,
        ..TerminalPiece::new(0, 2, "  ")
    };
    assert_eq!(pieces("\x1b[4m  "), [underlined]);
    let struck = TerminalPiece {
        struck: true,
        ..TerminalPiece::new(0, 2, "  ")
    };
    assert_eq!(pieces("\x1b[9m  "), [struck]);
}

#[test]
fn a_late_window_shows_what_one_that_saw_all_of_it_live_shows() {
    let long = "a long line of words that a card of forty columns has to wrap somewhere";
    let wide = format!("{long}\r\n\x1b[1;78Hx\r\n\n");
    let narrow = "\x1b[1;38Hy\r\n\x1b[31mred\x1b[m";
    let start = "\x1b[32m";
    let late = CardTerminal::open(
        start.as_bytes(),
        &[
            ShownOutput {
                size: size(80, 6),
                bytes: wide.as_bytes(),
            },
            ShownOutput {
                size: size(40, 6),
                bytes: narrow.as_bytes(),
            },
        ],
        size(60, 6),
    );
    let mut live = shown(80, 6, start);
    print(&mut live, &wide);
    live.resize(size(40, 6), Questions::Answer);
    print(&mut live, narrow);
    live.resize(size(60, 6), Questions::Answer);
    assert_eq!(rows(&late), rows(&live));
    assert_eq!(late.cursor(true), live.cursor(true));

    let mut at_one_size = shown(60, 6, start);
    print(&mut at_one_size, &wide);
    print(&mut at_one_size, narrow);
    assert_ne!(rows(&late), rows(&at_one_size));
}

#[test]
fn only_a_question_that_comes_after_the_opening_is_answered() {
    let question = b"\x1b[6n";
    let asked = ShownOutput {
        size: size(20, 4),
        bytes: b"ab\x1b[6n",
    };
    let mut card = CardTerminal::open(question, &[asked], size(20, 4));
    assert_eq!(card.print(b"", Questions::Answer), b"");
    assert_eq!(card.print(question, Questions::Answer), b"\x1b[1;3R");
    assert_eq!(card.print(question, Questions::LeaveUnanswered), b"");
    assert_eq!(card.print(b"", Questions::Answer), b"");
}

#[test]
fn a_program_that_asked_for_each_size_is_told_only_by_the_window_that_answers() {
    let mut card = shown(20, 4, "\x1b[?2048h");
    let told = card.resize(size(30, 5), Questions::Answer);
    assert_eq!(told, b"\x1b[48;5;30;0;0t");
    assert_eq!(card.resize(size(30, 5), Questions::Answer), b"");
    assert_eq!(card.resize(size(20, 4), Questions::LeaveUnanswered), b"");
    assert_eq!(rows(&card).len(), 4);
}

#[test]
fn a_changed_row_leaves_the_other_23_as_they_are() {
    let mut card = shown(80, 24, &numbered(0..24));
    let before = rows(&card);
    print(&mut card, "\x1b[5;1Hother");
    let after = rows(&card);
    let expected: Vec<bool> = (0..24).map(|row| row != 4).collect();
    assert_eq!(same_rows(&before, &after), expected);
    assert_eq!(after[4].to_vec(), [TerminalPiece::new(0, 6, "other4")]);
}

#[test]
fn rows_stay_as_they_are_while_more_comes_below_the_view() {
    let mut card = shown(80, 24, &numbered(0..100));
    card.scroll(-5);
    let before = rows(&card);
    print(&mut card, &numbered(100..103));
    assert_eq!(same_rows(&before, &rows(&card)), [true; 24]);
}

#[test]
fn twelve_more_lines_are_twelve_new_ones_and_the_view_stays() {
    let mut card = shown(20, 4, &numbered(0..30));
    print(&mut card, &numbered(30..40));
    assert_eq!(card.new_lines(), None);
    card.scroll(-5);
    let view = ["line 31", "line 32", "line 33", "line 34"];
    assert_eq!(texts(&card), view);
    assert_eq!(card.new_lines(), Some(0));
    print(&mut card, &numbered(40..47));
    print(&mut card, &numbered(47..52));
    assert_eq!(card.new_lines(), Some(12));
    assert_eq!(texts(&card), view);

    card.scroll(-1);
    assert_eq!(card.new_lines(), Some(12));
    let one_up = ["line 30", "line 31", "line 32", "line 33"];
    assert_eq!(texts(&card), one_up);
    card.scroll_to_end();
    assert_eq!(card.new_lines(), None);
    let end = ["line 48", "line 49", "line 50", "line 51"];
    assert_eq!(texts(&card), end);
}

#[test]
fn the_view_is_at_the_end_again_however_it_got_there() {
    let scrolled_up = || {
        let mut card = shown(20, 4, &"\r\nsame".repeat(30));
        card.scroll(-5);
        print(&mut card, "\r\nsame");
        assert_eq!(card.new_lines(), Some(1));
        card
    };
    let mut card = scrolled_up();
    card.scroll(5);
    assert_eq!(card.new_lines(), Some(1));
    card.scroll(1);
    assert_eq!(card.new_lines(), None);

    let mut card = scrolled_up();
    print(&mut card, "\x1b[3J");
    assert_eq!(card.new_lines(), None);

    let mut card = scrolled_up();
    print(&mut card, "\x1b[?1049h");
    assert_eq!(card.new_lines(), None);

    let mut card = shown(20, 4, "one");
    card.scroll(-5);
    assert_eq!(card.new_lines(), None);
}

#[test]
fn the_cursor_has_its_place_its_shape_and_the_keys() {
    let cursor = |column, row, shape, keys| {
        let at = TerminalCell { column, row };
        Some(TerminalCursor { at, shape, keys })
    };
    let mut card = shown(20, 4, "one\r\ntwo\r\nthree\r\nfour\r\nab");
    assert_eq!(card.cursor(true), cursor(2, 3, CursorShape::Block, true));
    assert_eq!(card.cursor(false), cursor(2, 3, CursorShape::Block, false));
    print(&mut card, "\x1b[6 q");
    assert_eq!(card.cursor(true), cursor(2, 3, CursorShape::Bar, true));
    print(&mut card, "\x1b[4 q");
    let underline = cursor(2, 3, CursorShape::Underline, true);
    assert_eq!(card.cursor(true), underline);
    card.scroll(-1);
    assert_eq!(card.cursor(true), None);
    card.scroll_to_end();
    assert_eq!(card.cursor(true), underline);
    print(&mut card, "\x1b[?25l");
    assert_eq!(card.cursor(true), None);
}

#[test]
fn after_an_error_the_card_keeps_its_last_picture_and_says_so() {
    let mut card = shown(20, 2, "last\r\npicture");
    assert_eq!(card.trouble(), None);
    let before = rows(&card);
    assert_eq!(card.resize(size(0, 2), Questions::Answer), b"");
    assert_eq!(card.trouble(), Some(CANNOT_SHOW));
    assert_eq!(card.print(b"more\x1b[6n", Questions::Answer), b"");
    card.resize(size(20, 2), Questions::Answer);
    card.scroll(-1);
    card.scroll_to_end();
    assert_eq!(card.trouble(), Some(CANNOT_SHOW));
    assert_eq!(same_rows(&before, &rows(&card)), [true; 2]);

    let never_opened = shown(0, 2, "secret");
    assert_eq!(never_opened.trouble(), Some(CANNOT_SHOW));
    assert_eq!(rows(&never_opened), [] as [TerminalRow; 0]);
}

#[test]
fn debug_shows_nothing_of_what_the_shell_showed() {
    let card = shown(20, 4, "password: hunter2");
    assert_eq!(texts(&card)[0], "password: hunter2");
    let debug = format!("{card:?} {card:#?}");
    assert!(debug.contains("CardTerminal"), "{debug}");
    for part in ["password", "hunter2", "pass", "text"] {
        assert!(!debug.contains(part), "{debug}");
    }
}

#[test]
fn all_that_the_daemon_keeps_of_a_shell_fits_into_the_history() {
    let lines: String = (0..25_000).map(|n| format!("{n:078}\r\n")).collect();
    assert_eq!(lines.len(), 2_000_000);
    for columns in [80, 110] {
        let mut card = shown(columns, 24, &lines);
        card.scroll(isize::MIN);
        assert_eq!(texts(&card)[0], format!("{:078}", 0), "{columns} columns");
    }
}
