use std::fmt::Debug;
use std::ops::Range;

use clerse_term::{Place, Size, Taken, Terminal};
use proptest::collection::vec;
use proptest::prelude::*;

const HISTORY: usize = 10_000_000;
const MESSAGE: usize = 256 * 1024;
const PROMPT: &str = "\x1b]133;A\x07$ \x1b]133;B\x07";
const RUNS: &str = "\r\n\x1b]133;C\x07";
const ENDS: &str = "\x1b]133;D;0\x07";

fn terminal(columns: u16, rows: u16, printed: &str) -> Terminal {
    let mut terminal = Terminal::new(Size { columns, rows }, HISTORY).unwrap();
    print(&mut terminal, printed);
    terminal
}

fn print(terminal: &mut Terminal, printed: &str) {
    assert_eq!(terminal.write(printed.as_bytes()), b"");
}

fn resize(terminal: &mut Terminal, columns: u16, rows: u16) {
    let size = Size { columns, rows };
    assert_eq!(terminal.resize(size).unwrap(), b"");
}

fn at((column, row): (u16, u16)) -> Place {
    Place { column, row }
}

fn select(terminal: &mut Terminal, from: (u16, u16), to: (u16, u16)) {
    terminal.select(at(from), at(to)).unwrap();
}

fn selected(terminal: &Terminal) -> Option<String> {
    terminal.selected_text().unwrap()
}

fn columns(terminal: &Terminal) -> Vec<Range<u16>> {
    terminal.selected_columns().unwrap()
}

fn assert_nothing_selected(terminal: &Terminal, why: &str) {
    assert_eq!(selected(terminal), None, "{why}");
    assert!(columns(terminal).iter().all(Range::is_empty), "{why}");
}

fn ran(command: &str, output: &str) -> String {
    format!("{PROMPT}{command}{RUNS}{output}{ENDS}{PROMPT}")
}

fn numbered(lines: usize) -> String {
    (1..=lines).map(|n| format!("line {n}\r\n")).collect()
}

type Parts = (String, String, usize, usize);

fn parts(taken: Option<Taken>) -> Option<Parts> {
    taken.map(|t| (t.name, t.text, t.lines, t.lines_left_out))
}

fn taken(terminal: &Terminal) -> Option<Parts> {
    parts(terminal.take(MESSAGE).unwrap())
}

fn whole(name: &str, text: &str, lines: usize) -> Parts {
    (name.into(), text.into(), lines, 0)
}

#[test]
fn a_selection_is_the_same_in_both_directions() {
    let mut terminal = terminal(20, 5, "one two\r\nthree   \r\nfour five");
    for (from, to) in [((4, 0), (3, 2)), ((3, 2), (4, 0))] {
        select(&mut terminal, from, to);
        assert_eq!(selected(&terminal).unwrap(), "two\nthree\nfour");
        assert_eq!(columns(&terminal), [4..20, 0..20, 0..4, 0..0, 0..0]);
    }
    select(&mut terminal, (1, 1), (1, 1));
    assert_eq!(selected(&terminal).unwrap(), "h");
    terminal.unselect();
    assert_nothing_selected(&terminal, "taken away");
}

#[test]
fn a_line_that_only_wraps_is_one_line() {
    let line: String = ('a'..='z').cycle().take(200).collect();
    let mut terminal = terminal(80, 5, &format!("{line}\r\nnext"));
    select(&mut terminal, (0, 0), (3, 3));
    assert_eq!(selected(&terminal).unwrap(), format!("{line}\nnext"));
    for row in 0..3 {
        terminal.select_line(at((5, row))).unwrap();
        assert_eq!(selected(&terminal).unwrap(), line);
        assert_eq!(columns(&terminal), [0..80, 0..80, 0..40, 0..0, 0..0]);
    }
}

#[test]
fn a_word_or_a_whole_line_at_a_place_is_selected() {
    let mut terminal = terminal(30, 4, "  say 日本 (src/a.rs)  \r\n\tb");
    for (column, word, its_columns) in [
        (3, "say", 2..5),
        (6, "日本", 6..10),
        (7, "日本", 6..10),
        (9, "日本", 6..10),
        (15, "src/a.rs", 12..20),
    ] {
        terminal.select_word(at((column, 0))).unwrap();
        assert_eq!(selected(&terminal).unwrap(), word);
        assert_eq!(columns(&terminal)[0], its_columns);
    }
    for (row, line, its_columns) in [(0, "  say 日本 (src/a.rs)", 0..21), (1, "        b", 0..9)]
    {
        for column in [0, 7, 29] {
            terminal.select_line(at((column, row))).unwrap();
            assert_eq!(selected(&terminal).unwrap(), line);
            assert_eq!(columns(&terminal)[usize::from(row)], its_columns);
        }
    }
}

#[test]
fn where_no_text_is_nothing_is_selected() {
    let mut terminal = terminal(20, 4, "a   b   \r\n\r\nc");
    for blank in [(2, 0), (6, 0), (15, 0), (0, 1), (5, 3)] {
        terminal.select_word(at((0, 0))).unwrap();
        terminal.select_word(at(blank)).unwrap();
        assert_nothing_selected(&terminal, &format!("the word at {blank:?}"));
        select(&mut terminal, blank, blank);
        assert_nothing_selected(&terminal, &format!("only {blank:?}"));
    }
    terminal.select_line(at((0, 0))).unwrap();
    terminal.select_line(at((3, 1))).unwrap();
    assert_nothing_selected(&terminal, "an empty line");
}

#[test]
fn a_wide_sign_is_taken_whole() {
    let mut terminal = terminal(9, 3, "a日本b👩‍👩‍👧‍👦e\u{301}");
    for (from, to, text, its_columns) in [
        ((2, 0), (3, 0), "日本", 1..5),
        ((4, 0), (4, 0), "本", 3..5),
        ((6, 0), (6, 0), "👩‍👩‍👧‍👦", 6..8),
        ((7, 0), (8, 0), "👩‍👩‍👧‍👦e\u{301}", 6..9),
    ] {
        select(&mut terminal, from, to);
        assert_eq!(selected(&terminal).unwrap(), text);
        assert_eq!(columns(&terminal)[0], its_columns);
    }
    let mut wrapped = self::terminal(4, 3, "abc日d");
    select(&mut wrapped, (2, 0), (1, 1));
    assert_eq!(selected(&wrapped).unwrap(), "c日");
    select(&mut wrapped, (2, 0), (3, 0));
    assert_eq!(selected(&wrapped).unwrap(), "c");
}

#[test]
fn a_place_out_of_sight_is_an_error_and_changes_nothing() {
    let mut terminal = terminal(9, 3, "abc");
    select(&mut terminal, (0, 0), (1, 0));
    for outside in [at((9, 0)), at((0, 3)), at((u16::MAX, u16::MAX))] {
        assert!(terminal.select(at((0, 0)), outside).is_err());
        assert!(terminal.select(outside, at((0, 0))).is_err());
        assert!(terminal.select_word(outside).is_err());
        assert!(terminal.select_line(outside).is_err());
        assert_eq!(selected(&terminal).unwrap(), "ab");
    }
}

#[test]
fn the_selected_columns_are_those_in_sight() {
    let mut terminal = terminal(10, 3, "one\r\ntwo\r\nthree\r\nfour\r\nfive");
    select(&mut terminal, (2, 0), (1, 1));
    assert_eq!(columns(&terminal), [2..10, 0..2, 0..0]);
    terminal.scroll(-1).unwrap();
    assert_eq!(columns(&terminal), [0..0, 2..10, 0..2]);
    assert_eq!(selected(&terminal).unwrap(), "ree\nfo");
    terminal.scroll(isize::MIN).unwrap();
    assert_eq!(columns(&terminal), [0..0, 0..0, 2..10]);
    select(&mut terminal, (0, 0), (0, 0));
    terminal.scroll_to_end().unwrap();
    assert_eq!(columns(&terminal), [0..0, 0..0, 0..0]);
    assert_eq!(selected(&terminal).unwrap(), "o");
    terminal.scroll(-1).unwrap();
    select(&mut terminal, (0, 0), (3, 2));
    print(&mut terminal, "\r\nsix");
    terminal.scroll_to_end().unwrap();
    assert_eq!(columns(&terminal), [0..4, 0..0, 0..0]);
}

#[test]
fn a_selection_stays_on_its_text_when_more_is_printed_and_the_width_changes() {
    let long = "0123456789".repeat(5);
    let text = format!("first\n{long}\n日本 last");
    let mut terminal = terminal(20, 9, &text.replace('\n', "\r\n"));
    select(&mut terminal, (0, 0), (8, 4));
    for width in [20, 7, 80, 3, 20] {
        print(&mut terminal, &format!("!\r\n{}", numbered(50)));
        resize(&mut terminal, width, 9);
        assert_eq!(selected(&terminal).unwrap(), text, "{width}");
    }
    resize(&mut terminal, 20, 300);
    assert_eq!(selected(&terminal).unwrap(), text);
    assert_eq!(columns(&terminal)[..5], [0..20, 0..20, 0..20, 0..20, 0..9]);
}

#[test]
fn a_selection_is_gone_when_a_width_has_no_room_for_its_signs() {
    let mut terminal = terminal(20, 4, "a日b\r\nc");
    select(&mut terminal, (0, 0), (0, 1));
    print(&mut terminal, &numbered(9));
    resize(&mut terminal, 2, 4);
    assert_eq!(selected(&terminal).unwrap(), "a日b\nc");
    resize(&mut terminal, 1, 4);
    assert_nothing_selected(&terminal, "a wide sign in one column");
}

#[test]
fn a_selection_begins_with_the_first_line_it_takes_text_of() {
    let mut terminal = terminal(20, 5, "one\r\n\r\n  two");
    for from in [(3, 0), (9, 0), (0, 1), (0, 2)] {
        select(&mut terminal, from, (4, 2));
        assert_eq!(selected(&terminal).unwrap(), "  two");
        assert_eq!(columns(&terminal), [0..0, 0..0, 0..5, 0..0, 0..0]);
    }
}

#[test]
fn what_is_printed_behind_its_text_does_not_join_a_selection() {
    let mut terminal = terminal(20, 5, "one\r\ntwo  ");
    select(&mut terminal, (0, 0), (9, 3));
    assert_eq!(columns(&terminal), [0..20, 0..3, 0..0, 0..0, 0..0]);
    print(&mut terminal, "more\r\nand more");
    assert_eq!(selected(&terminal).unwrap(), "one\ntwo");
}

#[test]
fn a_selection_is_gone_when_its_text_leaves_the_history() {
    let size = Size {
        columns: 20,
        rows: 5,
    };
    for history in [0, 100_000] {
        let mut terminal = Terminal::new(size, history).unwrap();
        print(&mut terminal, "one\r\ntwo\r\n");
        select(&mut terminal, (0, 0), (2, 1));
        print(&mut terminal, "three");
        assert_eq!(selected(&terminal).unwrap(), "one\ntwo");
        print(&mut terminal, &numbered(100_000));
        assert_nothing_selected(&terminal, &format!("{history} bytes of history"));
    }
}

#[test]
fn a_selection_is_gone_when_its_text_is_written_over_or_wiped() {
    for change in [
        "\x1b[2;2HX",
        "\x1b[2;1H\x1b[K",
        "\x1b[2;1H\x1b[M",
        "\x1b[2;1H\x1b[L",
        "\x1b[H\x1b[J",
        "\x1bc",
        "\x1b[?1049h",
    ] {
        let mut terminal = terminal(20, 5, "one\r\ntwo\r\nthree\r\nfour");
        select(&mut terminal, (0, 0), (4, 2));
        print(&mut terminal, "\x1b[4;1Hfive\x1b[1;9H");
        assert_eq!(selected(&terminal).unwrap(), "one\ntwo\nthree");
        print(&mut terminal, change);
        assert_nothing_selected(&terminal, &format!("{change:?}"));
        print(&mut terminal, "\x1b[?1049l\x1b[2;1Htwo");
        assert_nothing_selected(&terminal, &format!("{change:?} and back"));
    }
}

#[test]
fn a_selection_in_a_full_screen_program_goes_with_its_screen() {
    let mut terminal = terminal(20, 5, "under\x1b[?1049h\x1b[Hover");
    terminal.select_word(at((0, 0))).unwrap();
    print(&mut terminal, "\x1b[4;1Hstatus");
    assert_eq!(selected(&terminal).unwrap(), "over");
    print(&mut terminal, "\x1b[?1049l");
    assert_nothing_selected(&terminal, "the program ended");
}

#[test]
fn a_selection_in_the_history_is_gone_when_a_full_screen_program_starts() {
    let mut terminal = terminal(20, 5, "one\r\ntwo\r\n");
    select(&mut terminal, (0, 0), (2, 1));
    print(&mut terminal, &numbered(50));
    assert_eq!(selected(&terminal).unwrap(), "one\ntwo");
    print(&mut terminal, "\x1b[?1049h\x1b[Hvim");
    assert_nothing_selected(&terminal, "the screen of the program");
    assert_eq!(taken(&terminal), Some(whole("Screen", "vim", 1)));
}

#[test]
fn half_scrolled_away_a_selection_still_hears_of_a_change() {
    let mut terminal = terminal(20, 3, "1\r\n2\r\n3");
    select(&mut terminal, (0, 0), (0, 2));
    print(&mut terminal, "\r\n4");
    assert_eq!(selected(&terminal).unwrap(), "1\n2\n3");
    print(&mut terminal, "\x1b[1;1Hx");
    assert_nothing_selected(&terminal, "a row still on the screen was written over");
}

#[test]
fn the_selection_goes_before_the_last_command_and_that_before_the_screen() {
    let mut terminal = terminal(30, 9, &ran("ls  -l", "a  b\r\n\r\nc\r\n"));
    assert_eq!(
        taken(&terminal),
        Some(whole("ls  -l", "$ ls  -l\na  b\n\nc", 3))
    );
    terminal.select_word(at((3, 1))).unwrap();
    assert_eq!(taken(&terminal), Some(whole("Selection", "b", 1)));
    terminal.unselect();
    print(&mut terminal, &format!("true{RUNS}{ENDS}{PROMPT}"));
    assert_eq!(taken(&terminal), Some(whole("true", "$ true", 0)));
    print(&mut terminal, "vim\x1b[?1049h\x1b[H~\r\n~  x");
    assert_eq!(taken(&terminal), Some(whole("Screen", "~\n~  x", 2)));
    terminal.select_word(at((3, 1))).unwrap();
    assert_eq!(taken(&terminal), Some(whole("Selection", "x", 1)));
}

#[test]
fn without_marks_only_what_is_in_sight_is_taken() {
    let mut terminal = terminal(20, 3, "1\r\n2\r\n3\r\n4\r\n5");
    assert_eq!(taken(&terminal), Some(whole("Screen", "3\n4\n5", 3)));
    terminal.scroll(-1).unwrap();
    assert_eq!(taken(&terminal), Some(whole("Screen", "2\n3\n4", 3)));
    terminal.scroll_to_end().unwrap();
    print(&mut terminal, "\x1b[H\x1b[Ja\r\n   \r\n   ");
    assert_eq!(taken(&terminal), Some(whole("Screen", "a", 1)));
    for nothing in ["", "   \r\n  ", "a\r\x1b[K"] {
        assert_eq!(taken(&self::terminal(20, 3, nothing)), None);
    }
}

#[test]
fn a_text_of_more_than_200_lines_is_cut_in_the_middle() {
    for (lines, left_out) in [
        (200, ""),
        (201, "… 1 line left out …"),
        (202, "… 2 lines left out …"),
        (343, "… 143 lines left out …"),
        (5000, "… 4800 lines left out …"),
    ] {
        let taken = taken(&terminal(20, 5, &ran("seq", &numbered(lines)))).unwrap();
        let (name, text, all, left) = taken;
        assert_eq!((name.as_str(), all, left), ("seq", lines, lines - 200));
        let line = |n| format!("line {n}");
        let mut expected = vec!["$ seq".to_owned()];
        expected.extend((1..=80).map(line));
        expected.extend((!left_out.is_empty()).then(|| left_out.to_owned()));
        expected.extend((lines - 119..=lines).map(line));
        assert_eq!(text, expected.join("\n"));
    }
}

#[test]
fn a_selection_over_the_history_is_cut_like_the_rest_but_copied_whole() {
    let mut terminal = terminal(20, 5, &numbered(300));
    terminal.scroll(isize::MIN).unwrap();
    resize(&mut terminal, 20, 250);
    terminal.scroll(isize::MIN).unwrap();
    select(&mut terminal, (0, 0), (19, 249));
    let copied = selected(&terminal).unwrap();
    assert_eq!(copied, numbered(250).trim_end().replace("\r\n", "\n"));
    let (name, text, lines, left_out) = taken(&terminal).unwrap();
    assert_eq!((name.as_str(), lines, left_out), ("Selection", 250, 50));
    assert!(text.contains("line 80\n… 50 lines left out …\nline 131\n"));
}

#[test]
fn a_line_longer_than_the_limit_keeps_its_two_ends() {
    let line: String = ('a'..='z').cycle().take(1_000_000).collect();
    let terminal = terminal(80, 24, &ran("cat", &format!("{line}\r\n")));
    let (_, text, lines, left_out) = taken(&terminal).unwrap();
    assert!(text.len() <= MESSAGE && text.len() > MESSAGE - 100);
    assert_eq!((lines, left_out), (1, 0));
    let output = text.strip_prefix("$ cat\n").unwrap();
    let (start, end) = output.split_once("\n… part left out …\n").unwrap();
    assert!(line.starts_with(start) && line.ends_with(end));
    assert!(start.len().abs_diff(end.len()) < 10);
}

#[test]
fn under_a_small_limit_whole_lines_are_left_out_and_counted() {
    let output: String = (100..200)
        .map(|n| format!("{n} {}\r\n", "é".repeat(20)))
        .collect();
    let terminal = terminal(80, 24, &ran("cat", &output));
    let (_, text, lines, left_out) = parts(terminal.take(1000).unwrap()).unwrap();
    assert!(text.len() <= 1000 && text.len() > 850, "{}", text.len());
    let shown: Vec<_> = text.lines().skip(1).collect();
    let said = format!("… {left_out} lines left out …");
    let at = shown.iter().position(|line| *line == said).unwrap();
    assert_eq!((lines, shown.len() - 1 + left_out), (100, 100));
    let all: Vec<_> = output.lines().collect();
    assert_eq!(shown[..at], all[..at]);
    assert_eq!(shown[at + 1..], all[at + left_out..]);
}

#[test]
fn room_the_end_does_not_need_goes_to_the_beginning() {
    let output = format!(
        "{}{}",
        "a long first line\r\n".repeat(80),
        "x\r\n".repeat(200)
    );
    let terminal = terminal(80, 24, &ran("cat", &output));
    let (_, text, _, left_out) = parts(terminal.take(1800).unwrap()).unwrap();
    assert_eq!(text.matches("a long first line\n").count(), 80);
    assert_eq!((text.matches("x").count(), left_out), (120, 80));
}

#[test]
fn a_command_longer_than_the_limit_is_cut_too() {
    let typed = "echo ".repeat(1000);
    let terminal = terminal(80, 24, &ran(&typed, "a\r\nb\r\n"));
    let (name, text, lines, left_out) = parts(terminal.take(500).unwrap()).unwrap();
    assert_eq!((name.as_str(), lines, left_out), (typed.trim_end(), 2, 0));
    assert!(text.len() <= 500 && text.starts_with("$ echo echo"));
    assert!(text.contains("\n… part left out …\n") && text.ends_with("echo\na\nb"));
}

#[test]
fn no_limit_is_passed_and_no_letter_is_cut() {
    let lines = "日本é🦀 abc\r\n".repeat(300);
    let sessions = [
        "é🦀日本".repeat(100),
        lines.clone(),
        ran("日本é🦀 abc", &lines),
        ran(&"日本é🦀 ".repeat(20), &"é🦀日本".repeat(100)),
    ];
    for session in sessions {
        let terminal = terminal(30, 24, &session);
        let all = terminal.take(usize::MAX).unwrap().unwrap();
        for most in 0..1200 {
            let Some(taken) = terminal.take(most).unwrap() else {
                assert!(most < 100, "{most}");
                continue;
            };
            assert!(taken.text.len() <= most, "{most}");
            assert!(!taken.text.contains('\u{fffd}'), "{most}");
            assert_eq!((&taken.name, taken.lines), (&all.name, all.lines));
        }
    }
}

#[test]
fn no_control_byte_comes_out() {
    let told = "\x1b]133;A\x07> \x1b]133;C;cmdline_url=a%1b%5b31m%09b%0ac%7f%c2%9b\x07";
    let session = format!("{told}1\x07\x08\u{9b}4m\u{85}\x7f2\t3\r\n{ENDS}{PROMPT}");
    let mut terminal = terminal(30, 9, &session);
    let is_clean = |text: &str| !text.chars().any(|c| c.is_control() && c != '\n');
    let (name, text, _, _) = taken(&terminal).unwrap();
    assert_eq!(name, "a[31m b\nc");
    assert!(
        text.starts_with("$ a[31m b\nc\n") && is_clean(&text),
        "{text:?}"
    );
    select(&mut terminal, (0, 0), (29, 8));
    assert!(is_clean(&selected(&terminal).unwrap()));
    let only_control = "\x1b]133;A\x07> \x1b]133;C;cmdline_url=%01\x07";
    let terminal = self::terminal(30, 9, only_control);
    assert_eq!(taken(&terminal), Some(whole("Screen", ">", 1)));
}

trait HasNoDebug<Proof> {
    const PROVEN: () = ();
}
impl<T> HasNoDebug<()> for T {}
impl<T: Debug> HasNoDebug<u8> for T {}

#[test]
fn a_taken_text_cannot_be_put_into_a_log() {
    let () = <Taken as HasNoDebug<_>>::PROVEN;
}

#[derive(Clone, Debug)]
enum Step {
    Print(&'static str),
    Resize(u16, u16),
    Scroll(isize),
    Select((u16, u16), (u16, u16)),
    Word((u16, u16)),
    Line((u16, u16)),
}

fn step() -> impl Strategy<Value = Step> {
    let pieces = [
        "日本 a",
        "👩‍👩‍👧‍👦e\u{301}",
        "some words of a longer line ",
        "\r\n",
        "\r\n\r\n\r\n\r\n",
        "\x1b[H",
        "\x1b[2J",
        "\x1b[3J",
        "\x1b[K",
        "\x1b[L",
        "\x1b[M",
        "\x1bM",
        "\x1b[2;4r",
        "\x1b[44m\x1b[K",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1bc",
        "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07a\r\n\x1b]133;D\x07",
    ];
    let place = || (0..40u16, 0..9u16);
    prop_oneof![
        8 => prop::sample::select(pieces.to_vec()).prop_map(Step::Print),
        1 => (1..30u16, 1..8u16).prop_map(|(columns, rows)| Step::Resize(columns, rows)),
        1 => (-9..9isize).prop_map(Step::Scroll),
        2 => (place(), place()).prop_map(|(from, to)| Step::Select(from, to)),
        1 => place().prop_map(Step::Word),
        1 => place().prop_map(Step::Line),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_selection_keeps_its_text_until_it_is_gone(steps in vec(step(), 1..40)) {
        let mut terminal = terminal(12, 4, "");
        let mut size = (12, 4);
        let mut before: Option<String> = None;
        for step in steps {
            let inside = |(column, row): (u16, u16)| at((column % size.0, row % size.1));
            let is_new = match step {
                Step::Print(printed) => { print(&mut terminal, printed); false }
                Step::Resize(columns, rows) => { resize(&mut terminal, columns, rows); size = (columns, rows); false }
                Step::Scroll(rows) => { terminal.scroll(rows).unwrap(); false }
                Step::Select(from, to) => { terminal.select(inside(from), inside(to)).unwrap(); true }
                Step::Word(place) => { terminal.select_word(inside(place)).unwrap(); true }
                Step::Line(place) => { terminal.select_line(inside(place)).unwrap(); true }
            };
            let now = selected(&terminal);
            prop_assert!(is_new || now.is_none() || now == before, "{:?} {:?}", before, now);
            let columns = columns(&terminal);
            prop_assert_eq!(columns.len(), usize::from(size.1));
            prop_assert!(columns.iter().all(|c| c.start <= c.end && c.end <= size.0));
            if let Some(text) = &now {
                prop_assert!(!text.trim().is_empty());
                prop_assert!(!text.lines().any(|line| line.ends_with(' ')));
                prop_assert_eq!(taken(&terminal).map(|t| (t.0, t.1)), Some(("Selection".into(), text.clone())));
            }
            before = now;
        }
    }
}
