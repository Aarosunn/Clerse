#![cfg(target_os = "linux")]

use clerse_shells::Kept;
use clerse_term::{
    Color, CursorShape, Direction, Focus, Key, KeyAction, KeyEvent, Modifiers, MouseAction,
    MouseButton, MouseEvent, Screen, Size, Style, Terminal, Text, Width,
};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

const SIZE: Size = Size {
    columns: 20,
    rows: 6,
};
const BEHIND_THE_CUT: &str = "\r\nwhat is left";
const LAST: &str = "\x1b[2J\x1b[Hlast 漢 q";
const NO_MOUSE_BUT_ITS_WHEEL: &str = "\x1b[?1000l\x1b[?1007h";
const RESTORE_CURSOR: &str = "\x1b8";
const LEAVE_FULL_SCREEN: &str = "\x1b[?1049l";

#[derive(Clone, Debug)]
enum Step {
    Print(String),
    Resize(Size),
}

#[derive(Debug, PartialEq)]
struct Shown {
    rows: Vec<Vec<(String, Style)>>,
    cursor: Option<(u16, u16, CursorShape)>,
    up: String,
    other_keys: Vec<String>,
    paste: String,
    click: String,
    focus: String,
    rows_after_more_lines: Vec<Vec<(String, Style)>>,
    is_full_screen: bool,
}

fn runs(screen: &Screen) -> Vec<Vec<(String, Style)>> {
    let of_a_row = |row: &clerse_term::Row| {
        let mut runs: Vec<(String, Style)> = vec![];
        for cell in &row.cells {
            let text = match (cell.text.as_str(), cell.width) {
                (_, Width::CoveredByTheCellBefore) => continue,
                ("", _) => " ",
                (text, _) => text,
            };
            match runs.last_mut() {
                Some((run, style)) if *style == cell.style => run.push_str(text),
                _ => runs.push((text.into(), cell.style)),
            }
        }
        runs
    };
    screen.rows.iter().map(of_a_row).collect()
}

fn print(terminal: &mut Terminal, printed: &str) {
    drop(terminal.write(printed.as_bytes()));
}

fn string(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

fn key(terminal: &Terminal, key: Key, ctrl: bool, action: KeyAction) -> String {
    let modifiers = Modifiers {
        ctrl,
        ..Modifiers::default()
    };
    let event = KeyEvent {
        key,
        modifiers,
        action,
        text: Text::default(),
    };
    string(terminal.key(&event).unwrap())
}

fn mouse(terminal: &mut Terminal, action: MouseAction) -> String {
    let event = MouseEvent {
        action,
        column: 3,
        row: 0,
        modifiers: Modifiers::default(),
    };
    string(terminal.mouse(event).unwrap())
}

fn shown(terminal: &mut Terminal, rows: u16) -> Shown {
    print(terminal, LAST);
    let screen = terminal.look().unwrap().0.clone();
    let click = [
        MouseAction::Press(MouseButton::Left),
        MouseAction::Move {
            held: Some(MouseButton::Left),
        },
        MouseAction::Release(MouseButton::Left),
        MouseAction::Move { held: None },
    ];
    let other_keys = [
        (Key::Up, false, KeyAction::Release),
        (Key::Escape, false, KeyAction::Press),
        (Key::Backspace, false, KeyAction::Press),
        (Key::Character('i'), true, KeyAction::Press),
    ];
    let up = key(terminal, Key::Up, false, KeyAction::Press);
    let other_keys = other_keys.map(|(name, ctrl, action)| key(terminal, name, ctrl, action));
    let paste = string(terminal.paste(&Text("a\nb".into())).unwrap());
    let click = click.map(|action| mouse(terminal, action)).concat();
    let focus = [Focus::Gained, Focus::Lost].map(|focus| string(terminal.focus(focus).unwrap()));
    for number in 0..rows + 2 {
        print(terminal, &format!("\r\n{number} and more"));
    }
    let rows_after_more_lines = runs(terminal.look().unwrap().0);
    print(terminal, NO_MOUSE_BUT_ITS_WHEEL);
    let wheel = mouse(terminal, MouseAction::WheelStep(Direction::Up));
    Shown {
        rows: runs(&screen),
        cursor: screen.cursor.map(|c| (c.column, c.row, c.shape)),
        up,
        other_keys: other_keys.into(),
        paste,
        click,
        focus: focus.concat(),
        rows_after_more_lines,
        is_full_screen: !wheel.is_empty(),
    }
}

fn terminal(size: Size) -> Terminal {
    Terminal::new(size, 1_000_000).unwrap()
}

fn whole_and_late(steps: &[Step], limit: usize, more: &str) -> (Shown, Shown) {
    let mut size = SIZE;
    let mut whole = terminal(size);
    let mut kept = Kept::new(limit, size.columns, size.rows);
    for step in steps {
        match step {
            Step::Print(printed) => {
                print(&mut whole, printed);
                kept.add(printed.as_bytes());
            }
            Step::Resize(new) => {
                size = *new;
                drop(whole.resize(size).unwrap());
                kept.resized(size.columns, size.rows);
            }
        }
    }
    let pieces = kept.since(0).pieces;
    let first = pieces.first().map_or(size, |piece| Size {
        columns: piece.size.cols,
        rows: piece.size.rows,
    });
    let mut late = terminal(first);
    drop(late.write(&kept.start()));
    for piece in pieces {
        let size = Size {
            columns: piece.size.cols,
            rows: piece.size.rows,
        };
        drop(late.resize(size).unwrap());
        drop(late.write(&piece.bytes));
    }
    drop(late.resize(size).unwrap());
    let [whole, late] = [whole, late].map(|mut terminal| {
        print(&mut terminal, more);
        shown(&mut terminal, size.rows)
    });
    (whole, late)
}

fn in_both_after<T: PartialEq + std::fmt::Debug>(
    printed: &str,
    more: &str,
    look_at: fn(Shown) -> T,
) -> T {
    let steps = [printed, BEHIND_THE_CUT].map(|text| Step::Print(text.into()));
    let (whole, late) = whole_and_late(&steps, BEHIND_THE_CUT.len() - 2, more);
    let (whole, late) = (look_at(whole), look_at(late));
    assert_eq!(late, whole, "late and whole differ after {printed:?}");
    late
}

fn in_both<T: PartialEq + std::fmt::Debug>(printed: &str, look_at: fn(Shown) -> T) -> T {
    in_both_after(printed, "", look_at)
}

fn first_style(shown: Shown) -> Style {
    shown.rows[0][0].1
}

fn texts(rows: Vec<Vec<(String, Style)>>) -> Vec<String> {
    let text = |row: Vec<(String, Style)>| row.into_iter().map(|(text, _)| text).collect();
    rows.into_iter()
        .map(text)
        .map(|text: String| text.trim_end().into())
        .collect()
}

#[test]
fn colour_and_style() {
    let style = in_both("\x1b[1;3;4;7;9;31;48;2;1;2;3m", first_style);
    let all = Style {
        text: Color::Palette(1),
        background: Color::Rgb([1, 2, 3]),
        bold: true,
        italic: true,
        underline: true,
        inverse: true,
        strikethrough: true,
    };
    assert_eq!(style, all);
}

#[test]
fn the_letter_set() {
    let first_row = |shown: Shown| texts(shown.rows).swap_remove(0);
    assert_eq!(in_both("\x1b(0", first_row), "┌▒⎽├ 漢 ─");
    assert_eq!(in_both("\x1b)0\x0e", first_row), "┌▒⎽├ 漢 ─");
}

#[test]
fn the_full_screen() {
    for number in [47, 1047, 1049] {
        let enter = format!("\x1b[?{number}h");
        assert!(in_both(&enter, |shown| shown.is_full_screen));
        let left = format!("{enter}\x1b[?{number}l");
        assert!(!in_both(&left, |shown| shown.is_full_screen));
        let again = format!("{left}{enter}");
        assert!(in_both(&again, |shown| shown.is_full_screen));
    }
}

#[test]
fn whether_the_cursor_is_seen() {
    assert_eq!(in_both("\x1b[?25l", |shown| shown.cursor), None);
}

#[test]
fn the_shape_of_the_cursor() {
    for (number, shape) in [
        (2, CursorShape::Block),
        (4, CursorShape::Underline),
        (5, CursorShape::Bar),
    ] {
        let set = format!("\x1b[{number} q");
        let cursor = in_both(&set, |shown| shown.cursor);
        assert_eq!(cursor, Some((9, 0, shape)));
    }
}

#[test]
fn the_up_arrow() {
    assert_eq!(in_both("\x1b[?1h", |shown| shown.up), "\x1bOA");
}

#[test]
fn the_keyboard_modes() {
    let keys = |shown: Shown| shown.other_keys;
    let kitty = in_both("\x1b[>3u", keys);
    assert_eq!(
        kitty,
        ["\x1b[1;1:3A", "\x1b[27u", "\x7f", "\x1b[105;5u"].map(String::from)
    );
    assert_eq!(in_both("\x1b[?67h", keys)[2], "\x08");
    assert_eq!(in_both("\x1b[>4;2m", keys)[3], "\x1b[27;5;105~");
}

#[test]
fn a_paste() {
    let paste = in_both("\x1b[?2004h", |shown| shown.paste);
    assert_eq!(paste, "\x1b[200~a\nb\x1b[201~");
}

#[test]
fn a_click() {
    let click = in_both("\x1b[?1000h\x1b[?1006h", |shown| shown.click);
    assert_eq!(click, "\x1b[<0;4;1M\x1b[<0;4;1m");
}

#[test]
fn the_focus() {
    assert_eq!(in_both("\x1b[?1004h", |shown| shown.focus), "\x1b[I\x1b[O");
}

#[test]
fn the_scroll_area() {
    let rows = in_both("\x1b[1;3r", |shown| texts(shown.rows_after_more_lines));
    assert_eq!(rows, ["5 and more", "6 and more", "7 and more", "", "", ""]);
}

#[test]
fn the_scroll_area_between_columns() {
    let rows = in_both("\x1b[?69h\x1b[1;5s\x1b[1;3r", |shown| {
        texts(shown.rows_after_more_lines)
    });
    assert_eq!(rows, [" more", "7 and", " more", "", "", ""]);
}

#[test]
fn a_scroll_area_outside_the_screen_changes_nothing() {
    let rows = |shown: Shown| texts(shown.rows_after_more_lines);
    for ignored in ["\x1b[6;9r", "\x1b[7r", "\x1b[9;12r"] {
        let printed = format!("\x1b[1;3r{ignored}");
        assert_eq!(in_both(&printed, rows)[0], "5 and more", "{ignored:?}");
    }
    for ignored in ["\x1b[20;30s", "\x1b[21;0s"] {
        in_both(&format!("\x1b[?69h\x1b[1;5s{ignored}"), rows);
    }
}

#[test]
fn a_test_of_the_screen_ends_the_scroll_area_and_most_of_the_style() {
    let printed = "\x1b[1;31m\x1b[2;4r\x1b[?6h\x1b#8";
    let red = Style {
        text: Color::Palette(1),
        ..Style::default()
    };
    assert_eq!(in_both(printed, first_style), red);
    let rows = in_both(printed, |shown| texts(shown.rows_after_more_lines));
    assert_eq!(rows[0], "2 and more");
}

#[test]
fn colours_with_colons_that_are_not_complete() {
    assert!(in_both("\x1b[38:7m", first_style).inverse);
    let color = in_both("\x1b[38:5;200;1m", first_style);
    assert_eq!((color.text, color.bold), (Color::Palette(200), true));
    assert!(in_both("\x1b[38:5:200:3m", first_style).italic);
}

#[test]
fn what_ends_the_bytes_for_other_keys() {
    for ends in ["\x1b[>4;4m", "\x1b[>1;2m", "\x1b[>0m", "\x1b[>1n"] {
        let printed = format!("\x1b[>4;2m{ends}");
        let keys = in_both(&printed, |shown| shown.other_keys);
        assert_eq!(keys[3], "\x1b[105;5u", "after {ends:?}");
    }
}

#[test]
fn what_a_saved_cursor_brings_back() {
    let printed = "\x1b[3m\x1b7\x1b[0m";
    assert!(!in_both(printed, first_style).italic);
    assert!(in_both_after(printed, RESTORE_CURSOR, first_style).italic);
}

#[test]
fn what_the_end_of_a_full_screen_brings_back() {
    let printed = "\x1b[3m\x1b[6 q\x1b[>1u\x1b[?1049h\x1b[0m\x1b[2 q\x1b[>0u";
    let left = in_both_after(printed, LEAVE_FULL_SCREEN, |shown| shown);
    assert!(!left.is_full_screen);
    assert_eq!(left.cursor, Some((9, 0, CursorShape::Bar)));
    assert_eq!(left.other_keys[1], "\x1b[27u");
    assert!(first_style(left).italic);
}

#[test]
fn a_very_long_text_that_is_not_over_is_not_drawn() {
    const LENGTH: usize = 200 * 1024;
    let printed = format!("\x1b[31m\x1b]0;{}", "a".repeat(LENGTH));
    let steps = [Step::Print(printed)];
    let (whole, late) = whole_and_late(&steps, LENGTH / 4, "");
    assert_eq!(late, whole);
    assert_eq!(first_style(late).text, Color::Palette(1));
}

fn style_numbers() -> impl Strategy<Value = String> {
    let whole = select(vec![
        "38;5;200",
        "48;5;17",
        "38;2;1;2;3",
        "48:2::4:5:6",
        "38:2:7:8:9",
        "48:5:9",
        "58;5;4",
        "58:2::1:2:3",
        "4:3",
        "4:0",
        "",
    ]);
    let number = prop_oneof![
        3 => whole.prop_map(String::from),
        5 => (0..=110u16).prop_map(|number| number.to_string()),
        1 => select(vec!["38", "48;5", "38;2;1", "999", "70000", "1:2", "38:5", "48:2:1"])
            .prop_map(String::from),
    ];
    vec(number, 0..5).prop_map(|numbers| format!("\x1b[{}m", numbers.join(";")))
}

fn mode() -> impl Strategy<Value = String> {
    let numbers = vec![
        1, 5, 6, 7, 12, 25, 45, 47, 66, 67, 69, 9, 1000, 1002, 1003, 1004, 1005, 1006, 1007, 1015,
        1016, 1035, 1036, 1039, 1045, 1047, 1048, 1049, 2004, 2026, 2027, 2031, 2033, 2048, 5522,
        9001, 4321,
    ];
    let private = (vec(select(numbers), 1..3), any::<bool>()).prop_map(|(numbers, is_on)| {
        let numbers: Vec<_> = numbers.iter().map(u16::to_string).collect();
        format!(
            "\x1b[?{}{}",
            numbers.join(";"),
            if is_on { 'h' } else { 'l' }
        )
    });
    let others = [
        "\x1b[4h", "\x1b[4l", "\x1b[20h", "\x1b[20l", "\x1b[2h", "\x1b[2l",
    ];
    prop_oneof![
        9 => private,
        1 => select(others.to_vec()).prop_map(String::from),
    ]
}

fn edges() -> impl Strategy<Value = String> {
    let ends = select(vec!['r', 'r', 's']);
    prop_oneof![
        4 => (0..12u16, 0..12u16, ends.clone()).prop_map(|(a, b, end)| format!("\x1b[{a};{b}{end}")),
        1 => (0..32u16, ends.clone()).prop_map(|(a, end)| format!("\x1b[{a}{end}")),
        1 => ends.prop_map(|end| format!("\x1b[{end}")),
        1 => Just("\x1b[?69h\x1b[3;9s".into()),
    ]
}

fn keyboard() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (0..34u8).prop_map(|flags| format!("\x1b[>{flags}u")),
        2 => (0..10u8).prop_map(|count| format!("\x1b[<{count}u")),
        2 => (0..34u8, 0..5u8).prop_map(|(flags, how)| format!("\x1b[={flags};{how}u")),
        1 => (0..5u8).prop_map(|level| format!("\x1b[>4;{level}m")),
        1 => (0..6u8, 0..5u8).prop_map(|(which, level)| format!("\x1b[>{which};{level}m")),
        1 => select(vec!["\x1b[>u", "\x1b[<u", "\x1b[=u", "\x1b[>4m", "\x1b[>m", "\x1b[>4n",
    "\x1b[>1n"])
            .prop_map(String::from),
    ]
}

fn other_sequence() -> impl Strategy<Value = String> {
    let sequences = [
        "\x1b7", "\x1b8", "\x1b[s", "\x1b[u", "\x1b=", "\x1b>", "\x1bc", "\x1b[!p", "\x0e", "\x0f",
        "\x1bn", "\x1bo", "\x1b(0", "\x1b(B", "\x1b(A", "\x1b)0", "\x1b)B", "\x1b*0", "\x1b+0",
        "\x1b(K", "\x1b[ q", "\x1b[0 q", "\x1b[1 q", "\x1b[2 q", "\x1b[3 q", "\x1b[4 q",
        "\x1b[5 q", "\x1b[6 q", "\x1b[7 q",
    ];
    select(sequences.to_vec()).prop_map(String::from)
}

fn text() -> impl Strategy<Value = String> {
    let texts = [
        "ls -l",
        "漢",
        "ü😀",
        "e\u{301}",
        "\r\n",
        "\r\n",
        "\t",
        "\x07",
        "\x08",
        "\x1b[H",
        "\x1b[3;4H",
        "\x1b[2J",
        "\x1b[K",
        "\x1bM",
        "\x1b[2L",
        "\x1b]0;a [1m title\x07",
        "\x1b]2;漢\n\x1b\\",
        "\x1b]7;file:///tmp\x1b\\",
        "\x1bPq[1m\x07\n\x1b\\",
        "\x1b_G[1m\x1b\\",
        "\x1b^[1m\x1b\\",
        "\x1bX[1m\x1b\\",
        "\x1b[31$m",
        "\x1b[?31m",
        "\x1b[3?1h",
        "\x1b[1:2h",
        "\x1b[>9;9z",
        "\x1b#8",
        "\x1b%G",
        "\x1b[31\x18",
        "\x1b]0;b\x1a",
    ];
    select(texts.to_vec()).prop_map(String::from)
}

fn sequence() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => style_numbers(),
        4 => mode(),
        2 => edges(),
        2 => keyboard(),
        3 => other_sequence(),
        5 => text(),
    ]
}

fn step() -> impl Strategy<Value = Vec<Step>> {
    let not_over = (sequence(), 1..6usize).prop_map(|(sequence, count)| {
        let begun: String = sequence.chars().take(count).collect();
        vec![Step::Print(begun)]
    });
    let size = (1..30u16, 1..9u16).prop_map(|(columns, rows)| Size { columns, rows });
    prop_oneof![
        20 => sequence().prop_map(|sequence| vec![Step::Print(sequence)]),
        1 => not_over,
        1 => size.prop_map(|size| vec![Step::Resize(size), Step::Print(".".into())]),
    ]
}

fn switches_the_full_screen(printed: &str) -> bool {
    let numbers = printed.trim_start_matches("\x1b[?");
    let mut numbers = numbers.trim_end_matches(['h', 'l']).split(';');
    printed.starts_with("\x1b[?") && numbers.any(|number| ["47", "1047", "1049"].contains(&number))
}

fn with_one_full_screen(steps: Vec<Vec<Step>>) -> Vec<Step> {
    let mut was_left = false;
    let stays = |step: &Step| {
        let Step::Print(printed) = step else {
            return true;
        };
        if printed == "\x1bc" {
            was_left = false;
        }
        let switches = switches_the_full_screen(printed);
        let enters = switches && printed.ends_with('h');
        let stays = !(enters && was_left);
        was_left |= switches && printed.ends_with('l');
        stays
    };
    steps.into_iter().flatten().filter(stays).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

    #[test]
    fn a_late_window_shows_what_the_first_one_does(
        steps in vec(step(), 1..24).prop_map(with_one_full_screen),
        limit in 0..160usize,
        more in select(vec!["", RESTORE_CURSOR, LEAVE_FULL_SCREEN]),
    ) {
        let (whole, late) = whole_and_late(&steps, limit, more);
        prop_assert_eq!(late, whole);
    }
}
