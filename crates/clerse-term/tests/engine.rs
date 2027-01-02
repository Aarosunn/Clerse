use std::fmt::Debug;

use clerse_term::{
    Cell, Color, Command, Cursor, CursorShape, Row, Screen, Size, Style, Terminal, Width,
};
use proptest::collection::vec;
use proptest::prelude::*;

const HISTORY: usize = 10_000_000;

fn terminal(columns: u16, rows: u16) -> Terminal {
    Terminal::new(Size { columns, rows }, HISTORY).unwrap()
}

fn printed(columns: u16, rows: u16, printed: &str) -> Terminal {
    let mut terminal = terminal(columns, rows);
    print(&mut terminal, printed.as_bytes());
    terminal
}

fn print(terminal: &mut Terminal, printed: &[u8]) {
    assert_eq!(terminal.write(printed), b"");
}

fn resize(terminal: &mut Terminal, columns: u16, rows: u16) {
    let size = Size { columns, rows };
    assert_eq!(terminal.resize(size).unwrap(), b"");
}

fn seen(terminal: &mut Terminal) -> Screen {
    terminal.look().unwrap().0.clone()
}

fn row_text(row: &Row) -> String {
    let sign = |cell: &Cell| match (cell.text.as_str(), cell.width) {
        (_, Width::CoveredByTheCellBefore) => String::new(),
        ("", _) => " ".into(),
        (text, _) => text.into(),
    };
    let text: String = row.cells.iter().map(sign).collect();
    text.trim_end().into()
}

fn text(terminal: &mut Terminal) -> String {
    let rows: Vec<_> = seen(terminal).rows.iter().map(row_text).collect();
    rows.join("\n").trim_end().into()
}

fn text_with_history(terminal: &mut Terminal) -> String {
    terminal.scroll(isize::MIN).unwrap();
    let mut screens = vec![text(terminal)];
    loop {
        terminal.scroll(1).unwrap();
        let next = text(terminal);
        if screens.last() == Some(&next) {
            break;
        }
        screens.push(next);
    }
    let first_rows = screens.iter().map(|s| s.lines().next().unwrap_or_default());
    let mut rows: Vec<_> = first_rows.collect();
    rows.pop();
    rows.extend(screens.last().unwrap().lines());
    rows.join("\n")
}

fn screen(columns: u16, rows: u16, text_printed: &str) -> String {
    text(&mut printed(columns, rows, text_printed))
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
        assert!(Terminal::new(size, 0).is_err(), "{size:?}");
    }
}

#[test]
fn each_cell_has_its_colours_and_its_style() {
    let plain = Style::default();
    let palette = |index| Style {
        text: Color::Palette(index),
        ..plain
    };
    let on = |background| Style {
        background,
        ..plain
    };
    let both = Style {
        background: Color::Rgb([4, 5, 6]),
        text: Color::Rgb([1, 2, 255]),
        ..plain
    };
    let cases = [
        ("0", plain),
        ("31", palette(1)),
        ("97", palette(15)),
        ("44", on(Color::Palette(4))),
        ("103", on(Color::Palette(11))),
        ("38;5;200", palette(200)),
        ("48;5;17", on(Color::Palette(17))),
        ("38;2;1;2;255;48;2;4;5;6", both),
        (
            "1",
            Style {
                bold: true,
                ..plain
            },
        ),
        (
            "3",
            Style {
                italic: true,
                ..plain
            },
        ),
        (
            "4",
            Style {
                underline: true,
                ..plain
            },
        ),
        (
            "4:3",
            Style {
                underline: true,
                ..plain
            },
        ),
        (
            "7",
            Style {
                inverse: true,
                ..plain
            },
        ),
        (
            "9",
            Style {
                strikethrough: true,
                ..plain
            },
        ),
    ];
    let letters = ('a'..).zip(cases);
    let sequence: String = letters
        .clone()
        .map(|(letter, (code, _))| format!("\x1b[0;{code}m{letter}"))
        .collect();
    let screen = seen(&mut printed(20, 2, &sequence));
    let cells = &screen.rows[0].cells;
    assert_eq!(cells.len(), 20);
    for (cell, (letter, (code, style))) in cells.iter().zip(letters) {
        assert_eq!(cell.text, letter.to_string());
        assert_eq!((cell.width, cell.style), (Width::One, style), "{code}");
    }
    assert!(cells[19] == Cell::default());
}

#[test]
fn a_line_erased_in_a_colour_has_that_background() {
    for (code, background) in [
        ("44", Color::Palette(4)),
        ("48;5;200", Color::Palette(200)),
        ("48;2;1;2;3", Color::Rgb([1, 2, 3])),
    ] {
        let screen = seen(&mut printed(3, 2, &format!("\x1b[{code}m\x1b[K")));
        for cell in &screen.rows[0].cells {
            assert_eq!(cell.text, "");
            assert_eq!(cell.style.background, background, "{code}");
        }
        assert!(screen.rows[1].cells[0] == Cell::default(), "{code}");
    }
}

#[test]
fn an_emoji_of_several_code_points_and_a_chinese_sign_take_two_cells() {
    let two = |sign| [(sign, Width::Two), ("", Width::CoveredByTheCellBefore)];
    let signs = ["👩‍👩‍👧‍👦", "👍🏽", "🇩🇪", "中"];
    let mut expected: Vec<_> = signs.into_iter().flat_map(two).collect();
    expected.extend([("e\u{301}", Width::One), ("x", Width::One)]);
    let screen = seen(&mut printed(10, 2, "👩‍👩‍👧‍👦👍🏽🇩🇪中e\u{301}x"));
    let cells = screen.rows[0].cells.iter();
    let found: Vec<_> = cells.map(|c| (c.text.as_str(), c.width)).collect();
    assert_eq!(found, expected);
}

#[test]
fn a_wide_sign_that_does_not_fit_goes_to_the_next_row() {
    let screen = seen(&mut printed(3, 2, "ab中"));
    let widths = screen.rows.iter().map(|r| r.cells.iter().map(|c| c.width));
    let widths: Vec<Vec<_>> = widths.map(Iterator::collect).collect();
    assert_eq!(widths[0], [Width::One; 3]);
    let wide = [Width::Two, Width::CoveredByTheCellBefore, Width::One];
    assert_eq!(widths[1], wide);
}

#[test]
fn only_the_rows_that_changed_are_named() {
    let mut terminal = printed(10, 4, "one\r\ntwo\r\nthree");
    let mut changed = |printed: &str| {
        print(&mut terminal, printed.as_bytes());
        terminal.look().unwrap().1
    };
    assert_eq!(changed(""), [0, 1, 2, 3]);
    assert_eq!(changed(""), [0; 0]);
    assert_eq!(changed("!"), [2]);
    let left_by_the_cursor = 2;
    assert_eq!(changed("\x1b[1;1Hx\x1b[4;1Hy"), [0, left_by_the_cursor, 3]);
    assert_eq!(changed(""), [0; 0]);
    assert_eq!(text(&mut terminal), "xne\ntwo\nthree!\ny");
}

#[test]
fn all_rows_have_changed_after_a_resize_or_a_look_into_the_history() {
    let mut terminal = printed(10, 3, "1\r\n2\r\n3\r\n4\r\n5");
    terminal.look().unwrap();
    terminal.scroll(-1).unwrap();
    assert_eq!(terminal.look().unwrap().1, [0, 1, 2]);
    resize(&mut terminal, 9, 4);
    let (screen, changed) = terminal.look().unwrap();
    assert_eq!(changed, [0, 1, 2, 3]);
    let columns: Vec<_> = screen.rows.iter().map(|r| r.cells.len()).collect();
    assert_eq!(columns, [9; 4]);
}

#[test]
fn the_cursor_has_a_place_and_a_shape_or_does_not_show() {
    let cursor = |terminal: &mut Terminal, printed: &str| {
        print(terminal, printed.as_bytes());
        seen(terminal).cursor
    };
    let at = |column, row, shape| Some(Cursor { column, row, shape });
    let mut terminal = terminal(10, 3);
    assert_eq!(cursor(&mut terminal, ""), at(0, 0, CursorShape::Block));
    assert_eq!(
        cursor(&mut terminal, "ab\r\nc"),
        at(1, 1, CursorShape::Block)
    );
    assert_eq!(
        cursor(&mut terminal, "\x1b[6 q"),
        at(1, 1, CursorShape::Bar)
    );
    let underline = at(1, 1, CursorShape::Underline);
    assert_eq!(cursor(&mut terminal, "\x1b[4 q"), underline);
    assert_eq!(cursor(&mut terminal, "\x1b[?25l"), None);
    assert_eq!(cursor(&mut terminal, "\x1b[?25h"), underline);
    cursor(&mut terminal, "\r\n1\r\n2\r\n3");
    terminal.scroll(-3).unwrap();
    assert_eq!(cursor(&mut terminal, ""), None);
}

#[test]
fn a_long_line_stays_whole_at_every_width() {
    let line: String = ('a'..='z').cycle().take(79).collect::<String>() + " ends with 20 letters";
    assert_eq!(line.len(), 100);
    let mut terminal = printed(80, 5, &line);
    for (columns, rows) in [(80, 2), (120, 1), (40, 3), (80, 2)] {
        resize(&mut terminal, columns, 5);
        let screen = seen(&mut terminal);
        let signs = screen.rows.iter().flat_map(|row| &row.cells);
        let whole: String = signs.map(|cell| cell.text.as_str()).collect();
        assert_eq!(whole, line, "{columns}");
        let used = screen.rows.iter().filter(|row| !row_text(row).is_empty());
        assert_eq!(used.count(), rows, "{columns}");
    }
}

#[test]
fn a_resize_loses_nothing_of_the_history() {
    let lines: Vec<_> = (0..300).map(|n| format!("line {n}")).collect();
    let mut terminal = printed(80, 10, &lines.join("\r\n"));
    for (columns, rows) in [(80, 3), (20, 30), (120, 10)] {
        resize(&mut terminal, columns, rows);
        assert!(text_with_history(&mut terminal) == lines.join("\n"));
    }
}

#[test]
fn one_can_look_up_into_the_history_and_come_back() {
    let mut terminal = printed(10, 2, "1\r\n2\r\n3\r\n4\r\n5");
    terminal.scroll(-2).unwrap();
    assert_eq!(text(&mut terminal), "2\n3");
    print(&mut terminal, b"\r\n6");
    assert_eq!(text(&mut terminal), "2\n3");
    terminal.scroll(1).unwrap();
    assert_eq!(text(&mut terminal), "3\n4");
    terminal.scroll(isize::MIN).unwrap();
    assert_eq!(text(&mut terminal), "1\n2");
    terminal.scroll_to_end().unwrap();
    assert_eq!(text(&mut terminal), "5\n6");
    terminal.scroll(isize::MAX).unwrap();
    assert_eq!(text(&mut terminal), "5\n6");
}

#[test]
fn the_history_drops_the_oldest_lines_at_its_limit() {
    let size = Size {
        columns: 80,
        rows: 24,
    };
    let mut terminal = Terminal::new(size, 1_000_000).unwrap();
    for n in 0..200_000 {
        print(&mut terminal, format!("line {n}\r\n").as_bytes());
    }
    assert!(text(&mut terminal).ends_with("line 199998\nline 199999"));
    terminal.scroll(isize::MIN).unwrap();
    let oldest = text(&mut terminal);
    let oldest = oldest.lines().next().unwrap().strip_prefix("line ");
    let oldest: u32 = oldest.unwrap().parse().unwrap();
    assert!((190_000..199_900).contains(&oldest), "{oldest}");
}

#[test]
fn without_a_history_only_the_screen_is_kept() {
    let mut terminal = Terminal::new(
        Size {
            columns: 9,
            rows: 2,
        },
        0,
    )
    .unwrap();
    print(&mut terminal, b"1\r\n2\r\n3");
    terminal.scroll(isize::MIN).unwrap();
    assert_eq!(text(&mut terminal), "2\n3");
}

const PROMPT: &str = "\x1b]133;A\x07$ \x1b]133;B\x07";
const RUNS: &str = "\r\n\x1b]133;C\x07";
const ENDS: &str = "\x1b]133;D;0\x07";

fn ran(command: &str, output: &str) -> String {
    format!("{PROMPT}{command}{RUNS}{output}{ENDS}")
}

fn last(terminal: &Terminal) -> Option<(String, String)> {
    let command = terminal.last_command().unwrap();
    command.map(|Command { text, output }| (text, output))
}

fn known(text: &str, output: &str) -> (String, String) {
    (text.into(), output.into())
}

#[test]
fn the_last_command_has_its_text_and_all_of_its_output() {
    let session = ran("echo one", "one\r\n") + &ran("ls -l", "a  b\r\n\r\nc\r\n");
    let mut terminal = printed(20, 10, &(session + PROMPT));
    assert_eq!(last(&terminal), Some(known("ls -l", "a  b\n\nc")));
    print(&mut terminal, b"half ty\x03");
    assert_eq!(last(&terminal), Some(known("ls -l", "a  b\n\nc")));
    print(&mut terminal, format!("\r\n{PROMPT}").as_bytes());
    assert_eq!(last(&terminal), Some(known("ls -l", "a  b\n\nc")));
}

#[test]
fn an_output_longer_than_the_screen_is_whole() {
    let lines: Vec<_> = (0..500).map(|n| format!("line {n}")).collect();
    let output = lines.join("\r\n") + "\r\n";
    let session = ran("true", "") + &ran("seq", &output) + PROMPT;
    let mut terminal = printed(20, 5, &session);
    let expected = Some(known("seq", &lines.join("\n")));
    assert_eq!(last(&terminal), expected);
    terminal.scroll(isize::MIN).unwrap();
    assert_eq!(last(&terminal), expected);
    resize(&mut terminal, 4, 9);
    assert_eq!(last(&terminal), expected);
}

#[test]
fn a_command_and_an_output_of_long_lines_come_without_the_wraps() {
    let (command, line) = ("echo ".repeat(9), "0123456789".repeat(3));
    let session = ran(&command, &line) + PROMPT;
    let mut terminal = printed(10, 20, &session);
    let expected = Some(known(command.trim_end(), &line));
    for columns in [10, 7, 30, 31, 80] {
        resize(&mut terminal, columns, 20);
        assert_eq!(last(&terminal), expected, "{columns}");
    }
}

#[test]
fn the_output_of_a_command_that_still_runs_is_the_one_so_far() {
    let session = ran("one", "1\r\n") + PROMPT + "make" + RUNS;
    let mut terminal = printed(20, 9, &session);
    assert_eq!(last(&terminal), Some(known("make", "")));
    print(&mut terminal, b"cc a.c\r\ncc");
    assert_eq!(last(&terminal), Some(known("make", "cc a.c\ncc")));
    print(&mut terminal, b" b.c");
    assert_eq!(last(&terminal), Some(known("make", "cc a.c\ncc b.c")));
}

#[test]
fn a_command_over_several_lines_comes_without_the_prompts_between_them() {
    let more = "\r\n\x1b]133;P;k=s\x07> \x1b]133;B\x07";
    let typed = format!("for a in 1 2{more}do echo $a{more}done");
    let terminal = printed(20, 9, &(ran(&typed, "1\r\n2\r\n") + PROMPT));
    let command = "for a in 1 2\ndo echo $a\ndone";
    assert_eq!(last(&terminal), Some(known(command, "1\n2")));
}

#[test]
fn a_command_is_known_when_its_prompt_begins_behind_the_last_column() {
    let session = "12345\x1b]133;P;k=i\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07a\r\n";
    assert_eq!(last(&printed(5, 9, session)), Some(known("ls", "a")));
}

#[test]
fn an_output_that_begins_behind_the_last_column_is_whole() {
    let session = format!("{PROMPT}cat\x1b]133;C\x07abc\r\nd");
    assert_eq!(last(&printed(5, 9, &session)), Some(known("cat", "abc\nd")));
}

#[test]
fn a_prompt_at_the_right_edge_is_no_part_of_the_command() {
    let session = format!("{PROMPT}ls\x1b]133;P;k=r\x07   12:00{RUNS}a\r\n{ENDS}{PROMPT}");
    assert_eq!(last(&printed(20, 9, &session)), Some(known("ls", "a")));
}

#[test]
fn a_second_mark_for_the_start_of_the_output_changes_nothing() {
    let session = format!("{PROMPT}ls{RUNS}a\r\n\x1b]133;C\x07b\r\n{ENDS}");
    assert_eq!(last(&printed(20, 9, &session)), Some(known("ls", "a\nb")));
}

#[test]
fn a_shell_that_tells_its_command_is_believed() {
    let session =
        "\x1b]133;A\x1b\\> ls\r\n\x1b]133;C;cmdline_url=ls%20%2Dl\x1b\\a\r\n\x1b]133;D\x1b\\";
    let terminal = printed(20, 9, &(session.to_owned() + PROMPT));
    assert_eq!(last(&terminal), Some(known("ls -l", "a")));
}

#[test]
fn a_shell_that_does_not_mark_the_end_ends_its_command_at_the_prompt() {
    let session = format!("{PROMPT}ls{RUNS}a{PROMPT}not run");
    assert_eq!(last(&printed(20, 9, &session)), Some(known("ls", "a")));
}

#[test]
fn the_last_command_is_not_known_without_marks() {
    assert_eq!(last(&terminal(20, 5)), None);
    assert_eq!(last(&printed(20, 5, "$ ls\r\na\r\n$ ")), None);
    assert_eq!(last(&printed(20, 5, &format!("{PROMPT}ls"))), None);
    let mut terminal = printed(20, 9, &ran("ls", "a\r\n"));
    assert_eq!(last(&terminal), Some(known("ls", "a")));
    print(&mut terminal, format!("$ pwd{RUNS}b\r\n{ENDS}").as_bytes());
    assert_eq!(last(&terminal), None);
    let no_text = "\x1b]133;A\x07$ ls\r\n\x1b]133;C\x07a\r\n";
    assert_eq!(last(&printed(20, 9, no_text)), None);
}

#[test]
fn the_last_command_is_not_known_while_a_full_screen_program_runs() {
    let session = ran("ls", "a\r\n") + PROMPT + "vim" + RUNS;
    let mut terminal = printed(20, 9, &session);
    assert_eq!(last(&terminal), Some(known("vim", "")));
    print(&mut terminal, b"\x1b[?1049h~\r\n~");
    assert_eq!(last(&terminal), None);
    print(
        &mut terminal,
        format!("\x1b[?1049l{ENDS}{PROMPT}").as_bytes(),
    );
    assert_eq!(last(&terminal), Some(known("vim", "")));
}

#[test]
fn a_command_run_in_the_alternate_screen_leaves_none_known() {
    let mut terminal = printed(20, 9, &ran("one", "1\r\n"));
    assert_eq!(last(&terminal), Some(known("one", "1")));
    let inside = format!("\x1b[?1049h\x1b[H{}\x1b[?1049l", ran("ls", "b\r\n"));
    print(&mut terminal, inside.as_bytes());
    assert_eq!(last(&terminal), None);
}

#[test]
fn the_last_command_is_not_known_once_its_beginning_is_gone() {
    let mut terminal = Terminal::new(
        Size {
            columns: 20,
            rows: 5,
        },
        100_000,
    )
    .unwrap();
    print(&mut terminal, format!("{PROMPT}yes{RUNS}").as_bytes());
    print(&mut terminal, "y\r\n".repeat(100_000).as_bytes());
    assert_eq!(last(&terminal), None);
    print(&mut terminal, format!("{ENDS}{PROMPT}").as_bytes());
    assert_eq!(last(&terminal), None);
    print(
        &mut terminal,
        format!("ls{RUNS}a\r\n{ENDS}{PROMPT}").as_bytes(),
    );
    assert_eq!(last(&terminal), Some(known("ls", "a")));
}

#[test]
fn the_last_command_is_not_known_once_the_screen_is_wiped() {
    let told = "\r\n\x1b]133;C;cmdline=clear\x07";
    for wipe in ["\x1b[H\x1b[2J\x1b[3J", "\x1bc"] {
        for before in [String::new(), ran("one", "1\r\n")] {
            for after in ["", "1\r\n2\r\n3\r\n4\r\n"] {
                for runs in [RUNS, told] {
                    let session = format!("{before}{PROMPT}clear{runs}");
                    let mut terminal = printed(20, 9, &session);
                    assert_eq!(last(&terminal), Some(known("clear", "")));
                    let wiped = format!("{wipe}{after}{ENDS}{PROMPT}pw");
                    print(&mut terminal, wiped.as_bytes());
                    assert_eq!(last(&terminal), None, "{session:?} {wiped:?}");
                }
            }
        }
    }
}

#[test]
fn the_last_command_stays_known_when_the_prompt_is_drawn_again_below_it() {
    let session = ran("ls", "a\r\nb\r\n") + PROMPT;
    for again in ["\r", "\x1b[H\x1b[2J"] {
        let mut terminal = printed(20, 9, &session);
        print(&mut terminal, format!("{again}{PROMPT}pw").as_bytes());
        assert_eq!(last(&terminal), Some(known("ls", "a\nb")), "{again:?}");
    }
}

#[test]
fn the_last_command_is_not_known_once_a_prompt_stands_in_its_place() {
    for lines_before in ["", "1\r\n2\r\n3\r\n"] {
        for wipe in ["\x1b[H\x1b[J", "\x1b[H\x1b[2J\x1b[3J"] {
            let session = lines_before.to_owned() + &ran("ls", "a\r\nb\r\n") + PROMPT;
            let mut terminal = printed(20, 9, &session);
            assert_eq!(last(&terminal), Some(known("ls", "a\nb")));
            print(&mut terminal, format!("{wipe}{PROMPT}pw").as_bytes());
            assert_eq!(last(&terminal), None, "{wipe:?} {lines_before:?}");
        }
    }
}

#[test]
fn questions_of_a_program_get_their_answers() {
    let mut terminal = printed(20, 9, "ab\r\ncd");
    assert_eq!(terminal.write(b"\x1b[6n"), b"\x1b[2;3R");
    assert_eq!(terminal.write(b"\x1b[c"), b"\x1b[?62;22c");
    assert_eq!(terminal.write(b"x\x1b[6n\x1b[5n"), b"\x1b[2;4R\x1b[0n");
    assert_eq!(terminal.write(b"x"), b"");
    let mut moved = Box::new(terminal);
    assert_eq!(moved.write(b"\x1b[6n"), b"\x1b[2;5R");
}

#[test]
fn a_program_that_wants_to_know_each_size_is_told_after_a_resize() {
    let mut terminal = printed(20, 9, "\x1b[?2048h");
    let size = Size {
        columns: 30,
        rows: 5,
    };
    assert_eq!(terminal.resize(size).unwrap(), b"\x1b[48;5;30;0;0t");
}

#[test]
fn a_flood_of_questions_gets_only_so_many_answers() {
    let mut terminal = terminal(20, 9);
    let answers = terminal.write(&b"\x1b[6n".repeat(1_000_000));
    let answer = b"\x1b[1;1R";
    assert!(answers.len() > 60_000 && answers.len() < 70_000);
    assert!(answers == answer.repeat(answers.len() / answer.len()));
    assert_eq!(terminal.write(b"\x1b[6n"), answer);
}

#[test]
fn clipboard_notifications_title_and_pictures_are_ignored() {
    let mut terminal = terminal(20, 3);
    for ignored in [
        "\x1b]52;c;aGk=\x07",
        "\x1b]52;c;?\x07",
        "\x1b]9;hello\x07",
        "\x1b]777;notify;a;b\x07",
        "\x1b]2;title\x07\x1b[21t",
        "\x1b_Gi=1,a=q,s=1,v=1,f=24;AAAA\x1b\\",
        "\x07",
    ] {
        assert_eq!(terminal.write(ignored.as_bytes()), b"", "{ignored:?}");
    }
    print(&mut terminal, b"still here");
    assert_eq!(text(&mut terminal), "still here");
}

trait HasNoDebug<Proof> {
    const PROVEN: () = ();
}
impl<T> HasNoDebug<()> for T {}
impl<T: Debug> HasNoDebug<u8> for T {}

#[test]
fn what_holds_text_of_the_terminal_cannot_be_put_into_a_log() {
    let () = <Terminal as HasNoDebug<_>>::PROVEN;
    let () = <Screen as HasNoDebug<_>>::PROVEN;
    let () = <Row as HasNoDebug<_>>::PROVEN;
    let () = <Cell as HasNoDebug<_>>::PROVEN;
    let () = <Command as HasNoDebug<_>>::PROVEN;
}

#[derive(Clone, Debug)]
enum Step {
    Print(Vec<u8>),
    Resize(Size),
    Scroll(isize),
}

fn piece() -> impl Strategy<Value = Vec<u8>> {
    let command = ran("ls 中", "a\r\n\x1b[31mb");
    let sequences = [
        PROMPT,
        RUNS,
        ENDS,
        "\x1b]133;P;k=s\x1b\\",
        "\x1b]133;C;cmdline=ls\x1b\\",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1b[H",
        "\x1b[2J",
        "\x1b[3J",
        "\x1bc",
        "\x1b[6n",
        "\x1b[2;4r",
        "\x1b[L",
        "\x1b[M",
        "\x1bM",
        "\x1b[?69h\x1b[2;5s",
        "\x1b[1;44m",
        "\x1b[K",
        "\r\n",
        "\r\n\r\n\r\n\r\n\r\n",
        "中👩‍👩‍👧‍👦",
        "e\u{301}",
        "a longer line of words",
    ];
    prop_oneof![
        4 => prop::sample::select(sequences.to_vec()).prop_map(|s| s.as_bytes().to_vec()),
        1 => Just(command.into_bytes()),
        1 => vec(any::<u8>(), 0..20),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    let size = (1..30u16, 1..8u16).prop_map(|(columns, rows)| Size { columns, rows });
    prop_oneof![
        8 => vec(piece(), 1..8).prop_map(|pieces| Step::Print(pieces.concat())),
        1 => size.prop_map(Step::Resize),
        1 => (-9..9isize).prop_map(Step::Scroll),
    ]
}

fn after(steps: &[Step], mut cuts: impl FnMut(usize) -> usize) -> (Terminal, Vec<u8>) {
    let mut terminal = terminal(12, 4);
    let mut answers = vec![];
    for step in steps {
        match step {
            Step::Print(bytes) => {
                let mut rest = bytes.as_slice();
                while !rest.is_empty() {
                    let (now, later) = rest.split_at(cuts(rest.len()));
                    answers.extend(terminal.write(now));
                    rest = later;
                }
            }
            Step::Resize(size) => answers.extend(terminal.resize(*size).unwrap()),
            Step::Scroll(rows) => terminal.scroll(*rows).unwrap(),
        }
        assert!(!terminal.look().unwrap().0.rows.is_empty());
        terminal.last_command().unwrap();
    }
    (terminal, answers)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_bytes_give_the_same_screen_wherever_they_are_cut(
        steps in vec(step(), 1..12),
        cuts in vec(1..9usize, 1..20),
    ) {
        let mut cuts = cuts.into_iter().cycle();
        let (mut whole, answers) = after(&steps, |len| len);
        let (mut cut, cut_answers) = after(&steps, |len| cuts.next().unwrap_or(1).min(len));
        prop_assert_eq!(answers, cut_answers);
        prop_assert_eq!(last(&whole), last(&cut));
        prop_assert!(seen(&mut whole) == seen(&mut cut));
        prop_assert_eq!(text_with_history(&mut whole), text_with_history(&mut cut));
    }

    #[test]
    fn the_rows_named_as_changed_are_enough_to_draw_the_screen(steps in vec(step(), 1..12)) {
        let mut terminal = terminal(12, 4);
        let mut drawn: Vec<Row> = vec![];
        for step in &steps {
            match step {
                Step::Print(bytes) => drop(terminal.write(bytes)),
                Step::Resize(size) => drop(terminal.resize(*size).unwrap()),
                Step::Scroll(rows) => terminal.scroll(*rows).unwrap(),
            }
            let (screen, changed) = terminal.look().unwrap();
            prop_assert!(!screen.rows.is_empty());
            drawn.resize_with(screen.rows.len(), Row::default);
            for row in changed {
                drawn[usize::from(row)] = screen.rows[usize::from(row)].clone();
            }
            prop_assert!(drawn == screen.rows);
        }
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
