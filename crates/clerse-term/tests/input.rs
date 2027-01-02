use clerse_term::{
    Direction, Focus, Key, KeyAction, KeyEvent, Modifiers, MouseAction, MouseButton, MouseEvent,
    Size, Terminal, Text,
};
use proptest::collection::vec;
use proptest::prelude::*;

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    super_key: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
const ALT: Modifiers = Modifiers { alt: true, ..NONE };
const SUPER: Modifiers = Modifiers {
    super_key: true,
    ..NONE
};
const NAMED_KEYS: [(Key, &str); 26] = [
    (Key::Enter, "\r"),
    (Key::Tab, "\t"),
    (Key::Backspace, "\x7f"),
    (Key::Escape, "\x1b"),
    (Key::Up, "\x1b[A"),
    (Key::Down, "\x1b[B"),
    (Key::Right, "\x1b[C"),
    (Key::Left, "\x1b[D"),
    (Key::Home, "\x1b[H"),
    (Key::End, "\x1b[F"),
    (Key::PageUp, "\x1b[5~"),
    (Key::PageDown, "\x1b[6~"),
    (Key::Insert, "\x1b[2~"),
    (Key::Delete, "\x1b[3~"),
    (Key::F1, "\x1bOP"),
    (Key::F2, "\x1bOQ"),
    (Key::F3, "\x1bOR"),
    (Key::F4, "\x1bOS"),
    (Key::F5, "\x1b[15~"),
    (Key::F6, "\x1b[17~"),
    (Key::F7, "\x1b[18~"),
    (Key::F8, "\x1b[19~"),
    (Key::F9, "\x1b[20~"),
    (Key::F10, "\x1b[21~"),
    (Key::F11, "\x1b[23~"),
    (Key::F12, "\x1b[24~"),
];
const CLICKS: &str = "\x1b[?1000h\x1b[?1006h";
const DRAGS: &str = "\x1b[?1002h\x1b[?1006h";
const MOVES: &str = "\x1b[?1003h\x1b[?1006h";
const FULL_SCREEN: &str = "\x1b[?1049h";

fn after(printed: &str) -> Terminal {
    let size = Size {
        columns: 80,
        rows: 24,
    };
    let mut terminal = Terminal::new(size, 1_000_000).unwrap();
    print(&mut terminal, printed);
    terminal
}

fn print(terminal: &mut Terminal, printed: &str) {
    assert_eq!(terminal.write(printed.as_bytes()), b"");
}

fn string(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

fn pressed(key: Key, modifiers: Modifiers, text: &str) -> KeyEvent {
    KeyEvent {
        key,
        modifiers,
        action: KeyAction::Press,
        text: Text(text.into()),
    }
}

fn press(terminal: &Terminal, key: Key, modifiers: Modifiers, text: &str) -> String {
    string(terminal.key(&pressed(key, modifiers, text)).unwrap())
}

fn paste(terminal: &Terminal, text: &str) -> String {
    string(terminal.paste(&Text(text.into())).unwrap())
}

fn mouse(terminal: &mut Terminal, action: MouseAction, column: u16, row: u16) -> String {
    let event = MouseEvent {
        action,
        column,
        row,
        modifiers: NONE,
    };
    string(terminal.mouse(event).unwrap())
}

fn wheel(terminal: &mut Terminal, direction: Direction) -> String {
    mouse(terminal, MouseAction::WheelStep(direction), 4, 2)
}

#[test]
fn a_letter_and_the_keys_of_a_shell_give_the_usual_bytes() {
    let terminal = after("");
    let letter = Key::Character;
    assert_eq!(press(&terminal, letter('a'), NONE, "a"), "a");
    assert_eq!(press(&terminal, letter('a'), SHIFT, "A"), "A");
    assert_eq!(press(&terminal, letter(' '), NONE, " "), " ");
    for (key, bytes) in NAMED_KEYS {
        assert_eq!(press(&terminal, key, NONE, ""), bytes);
    }
}

#[test]
fn ctrl_gives_the_control_byte_whether_or_not_the_system_made_a_text() {
    let terminal = after("");
    for (character, byte) in [('c', "\x03"), ('d', "\x04"), (' ', "\0"), ('C', "\x03")] {
        for text in ["", byte, &character.to_string()] {
            let bytes = press(&terminal, Key::Character(character), CTRL, text);
            assert_eq!(bytes, byte, "{character} {text:?}");
        }
    }
    assert_eq!(press(&terminal, Key::Character('c'), CTRL, "с"), "\x03");
    let ctrl_shift = Modifiers {
        shift: true,
        ..CTRL
    };
    let underscore = press(&terminal, Key::Character('-'), ctrl_shift, "_");
    assert_eq!(underscore, "\x1f");
}

#[test]
fn alt_puts_an_escape_before_the_letter() {
    let terminal = after("");
    assert_eq!(press(&terminal, Key::Character('b'), ALT, "b"), "\x1bb");
    assert_eq!(press(&terminal, Key::Character('b'), ALT, ""), "\x1bb");
    assert_eq!(press(&terminal, Key::Character('ü'), ALT, "ü"), "\x1bü");
}

#[test]
fn a_named_key_tells_its_modifiers() {
    let terminal = after("");
    let bytes = |key, modifiers| press(&terminal, key, modifiers, "");
    assert_eq!(bytes(Key::Tab, SHIFT), "\x1b[Z");
    assert_eq!(bytes(Key::Right, SHIFT), "\x1b[1;2C");
    assert_eq!(bytes(Key::Right, ALT), "\x1b[1;3C");
    assert_eq!(bytes(Key::Right, CTRL), "\x1b[1;5C");
    assert_eq!(bytes(Key::Right, SUPER), "\x1b[1;9C");
}

#[test]
fn a_control_character_as_the_text_of_a_named_key_changes_nothing() {
    for printed in ["", "\x1b[=1u", "\x1b[=31u"] {
        let terminal = after(printed);
        let keys = [
            (Key::Enter, "\r"),
            (Key::Enter, "\n"),
            (Key::Tab, "\t"),
            (Key::Escape, "\x1b"),
            (Key::Backspace, "\x7f"),
            (Key::Delete, "\x7f"),
        ];
        for (key, text) in keys {
            let bytes = press(&terminal, key, NONE, text);
            assert_ne!(bytes, "", "{text:?}");
            assert_eq!(bytes, press(&terminal, key, NONE, ""), "{text:?}");
        }
    }
}

#[test]
fn the_arrow_keys_follow_each_change_of_the_program() {
    let mut terminal = after("");
    assert_eq!(press(&terminal, Key::Up, NONE, ""), "\x1b[A");
    print(&mut terminal, "\x1b[?1h");
    assert_eq!(press(&terminal, Key::Up, NONE, ""), "\x1bOA");
    print(&mut terminal, "\x1b[?1l");
    assert_eq!(press(&terminal, Key::Up, NONE, ""), "\x1b[A");
}

#[test]
fn a_key_is_repeated_and_a_release_is_told_only_to_a_program_that_asked() {
    let bytes = |terminal: &Terminal, action| {
        let event = KeyEvent {
            action,
            ..pressed(Key::Character('a'), NONE, "a")
        };
        string(terminal.key(&event).unwrap())
    };
    let shell = after("");
    assert_eq!(bytes(&shell, KeyAction::Repeat), "a");
    assert_eq!(bytes(&shell, KeyAction::Release), "");
    let asked = after("\x1b[=10u");
    assert_eq!(bytes(&asked, KeyAction::Press), "\x1b[97u");
    assert_eq!(bytes(&asked, KeyAction::Repeat), "\x1b[97;1:2u");
    assert_eq!(bytes(&asked, KeyAction::Release), "\x1b[97;1:3u");
}

#[test]
fn a_program_that_wants_exact_keys_still_gets_plain_text() {
    let terminal = after("\x1b[=1u");
    let letter = Key::Character;
    assert_eq!(press(&terminal, letter('a'), SHIFT, "A"), "A");
    assert_eq!(press(&terminal, letter('Ü'), SHIFT, "Ü"), "Ü");
    assert_eq!(press(&terminal, letter('c'), CTRL, ""), "\x1b[99;5u");
    assert_eq!(press(&terminal, letter('Ü'), ALT, "Ü"), "\x1b[252;3u");
    assert_eq!(press(&terminal, Key::Enter, SHIFT, ""), "\x1b[13;2u");
}

#[test]
fn letters_of_several_bytes_arrive_as_utf8() {
    let terminal = after("");
    for letter in ['ü', '漢'] {
        let text = letter.to_string();
        let bytes = press(&terminal, Key::Character(letter), NONE, &text);
        assert_eq!(bytes, text);
    }
}

#[test]
fn a_dead_key_that_made_no_text_yet_gives_nothing() {
    assert_eq!(press(&after(""), Key::Character('´'), NONE, ""), "");
}

#[test]
fn a_text_longer_than_any_key_arrives_whole() {
    let terminal = after("\x1b[?2004h");
    let long = "漢ü".repeat(10_000);
    assert_eq!(string(terminal.text(&Text(long.clone())).unwrap()), long);
    assert_eq!(press(&terminal, Key::Enter, NONE, &long), long);
    let marked = format!("\x1b[200~{long}\x1b[201~");
    assert_eq!(paste(&terminal, &long), marked);
}

#[test]
fn a_paste_has_marks_around_it_only_for_a_program_that_asked() {
    let mut terminal = after("");
    assert_eq!(paste(&terminal, "one\ntwo"), "one\rtwo");
    print(&mut terminal, "\x1b[?2004h");
    let marked = "\x1b[200~one\ntwo\x1b[201~";
    assert_eq!(paste(&terminal, "one\ntwo"), marked);
    print(&mut terminal, "\x1b[?2004l");
    assert_eq!(paste(&terminal, "one\ntwo"), "one\rtwo");
}

#[test]
fn a_line_break_of_windows_is_one_enter_in_a_paste_without_marks() {
    assert_eq!(paste(&after(""), "one\r\n\r\ntwo\r"), "one\r\rtwo\r");
}

#[test]
fn a_paste_cannot_end_itself() {
    let evil = "a\x1b[201~\nrm -rf /\n";
    let marked = "\x1b[200~a [201~\nrm -rf /\n\x1b[201~";
    assert_eq!(paste(&after("\x1b[?2004h"), evil), marked);
    assert_eq!(paste(&after(""), evil), "a [201~\rrm -rf /\r");
}

#[test]
fn a_click_is_told_only_to_a_program_that_asked_for_the_mouse() {
    let mut terminal = after("");
    let click = MouseAction::Press(MouseButton::Left);
    assert_eq!(mouse(&mut terminal, click, 4, 2), "");
    assert!(!terminal.wants_mouse().unwrap());
    print(&mut terminal, CLICKS);
    assert_eq!(mouse(&mut terminal, click, 4, 2), "\x1b[<0;5;3M");
    assert!(terminal.wants_mouse().unwrap());
    print(&mut terminal, "\x1b[?1000l");
    assert_eq!(mouse(&mut terminal, click, 4, 2), "");
    assert!(!terminal.wants_mouse().unwrap());
}

#[test]
fn a_program_that_gave_the_mouse_back_neither_gets_nor_wants_it() {
    let mut terminal = after("\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?1002l");
    let click = MouseAction::Press(MouseButton::Left);
    assert_eq!(mouse(&mut terminal, click, 4, 2), "");
    assert!(!terminal.wants_mouse().unwrap());
}

#[test]
fn each_button_and_wheel_direction_has_its_number() {
    let mut terminal = after(CLICKS);
    let buttons = [
        (MouseButton::Left, 0),
        (MouseButton::Middle, 1),
        (MouseButton::Right, 2),
    ];
    for (button, number) in buttons {
        let press = mouse(&mut terminal, MouseAction::Press(button), 0, 0);
        assert_eq!(press, format!("\x1b[<{number};1;1M"));
        let release = mouse(&mut terminal, MouseAction::Release(button), 79, 23);
        assert_eq!(release, format!("\x1b[<{number};80;24m"));
    }
    let directions = [
        (Direction::Up, 64),
        (Direction::Down, 65),
        (Direction::Left, 66),
        (Direction::Right, 67),
    ];
    for (direction, number) in directions {
        let step = wheel(&mut terminal, direction);
        assert_eq!(step, format!("\x1b[<{number};5;3M"));
    }
}

#[test]
fn a_click_tells_its_modifiers() {
    let mut terminal = after(CLICKS);
    for (modifiers, number) in [(SHIFT, 4), (ALT, 8), (CTRL, 16)] {
        let event = MouseEvent {
            action: MouseAction::Press(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers,
        };
        let bytes = string(terminal.mouse(event).unwrap());
        assert_eq!(bytes, format!("\x1b[<{number};1;1M"));
    }
}

#[test]
fn a_move_is_told_once_for_each_cell_and_only_as_far_as_the_program_asked() {
    let dragged = MouseAction::Move {
        held: Some(MouseButton::Left),
    };
    let moved = MouseAction::Move { held: None };
    let mut clicks = after(CLICKS);
    assert_eq!(mouse(&mut clicks, dragged, 4, 2), "");
    let mut drags = after(DRAGS);
    assert_eq!(mouse(&mut drags, moved, 4, 2), "");
    assert_eq!(mouse(&mut drags, dragged, 4, 2), "\x1b[<32;5;3M");
    assert!(drags.wants_mouse().unwrap());
    assert_eq!(mouse(&mut drags, dragged, 4, 2), "");
    assert_eq!(mouse(&mut drags, dragged, 5, 2), "\x1b[<32;6;3M");
    let mut moves = after(MOVES);
    assert_eq!(mouse(&mut moves, moved, 4, 2), "\x1b[<35;5;3M");
}

#[test]
fn outside_the_terminal_only_a_drag_is_told_at_the_last_cell() {
    let mut terminal = after(MOVES);
    let click = MouseAction::Press(MouseButton::Left);
    let dragged = MouseAction::Move {
        held: Some(MouseButton::Left),
    };
    let moved = MouseAction::Move { held: None };
    assert_eq!(mouse(&mut terminal, moved, 80, 0), "");
    assert_eq!(mouse(&mut terminal, moved, 0, 24), "");
    assert_eq!(
        mouse(&mut terminal, dragged, u16::MAX, u16::MAX),
        "\x1b[<32;80;24M"
    );
    let mut clicks = after(CLICKS);
    assert_eq!(mouse(&mut clicks, click, 80, 0), "");
    let size = Size {
        columns: 300,
        rows: 24,
    };
    assert_eq!(clicks.resize(size).unwrap(), b"");
    assert_eq!(mouse(&mut clicks, click, 299, 0), "\x1b[<0;300;1M");
}

#[test]
fn a_program_that_asks_for_pixels_gets_cells() {
    let mut terminal = after("\x1b[?1000h\x1b[?1016h");
    let click = MouseAction::Press(MouseButton::Left);
    assert_eq!(mouse(&mut terminal, click, 0, 0), "\x1b[<0;1;1M");
    assert_eq!(mouse(&mut terminal, click, 79, 23), "\x1b[<0;80;24M");
}

#[test]
fn the_wheel_gives_arrow_keys_only_in_a_full_screen_program() {
    let mut terminal = after("");
    assert_eq!(wheel(&mut terminal, Direction::Up), "");
    assert_eq!(wheel(&mut terminal, Direction::Down), "");
    print(&mut terminal, FULL_SCREEN);
    assert_eq!(wheel(&mut terminal, Direction::Up), "\x1b[A");
    assert_eq!(wheel(&mut terminal, Direction::Down), "\x1b[B");
    assert_eq!(wheel(&mut terminal, Direction::Left), "");
    assert_eq!(wheel(&mut terminal, Direction::Right), "");
    print(&mut terminal, "\x1b[?1h");
    assert_eq!(wheel(&mut terminal, Direction::Up), "\x1bOA");
    print(&mut terminal, "\x1b[?1049l");
    assert_eq!(wheel(&mut terminal, Direction::Up), "");
}

#[test]
fn a_full_screen_program_can_ask_for_the_wheel_itself_or_refuse_the_arrow_keys() {
    let mut terminal = after(FULL_SCREEN);
    print(&mut terminal, CLICKS);
    assert_eq!(wheel(&mut terminal, Direction::Up), "\x1b[<64;5;3M");
    print(&mut terminal, "\x1b[?1000l\x1b[?1007l");
    assert_eq!(wheel(&mut terminal, Direction::Up), "");
}

#[test]
fn focus_is_told_only_to_a_program_that_asked() {
    let mut terminal = after("");
    let told = |terminal: &Terminal| {
        [Focus::Gained, Focus::Lost].map(|focus| string(terminal.focus(focus).unwrap()))
    };
    assert_eq!(told(&terminal), ["", ""]);
    print(&mut terminal, "\x1b[?1004h");
    assert_eq!(told(&terminal), ["\x1b[I", "\x1b[O"]);
    print(&mut terminal, "\x1b[?1004l");
    assert_eq!(told(&terminal), ["", ""]);
}

#[test]
fn what_is_typed_or_pasted_is_not_in_the_debug_output() {
    let debug = |key, text: &str| format!("{:?}", pressed(key, NONE, text));
    let secret = debug(Key::Character('s'), "s");
    assert_eq!(secret, debug(Key::Character('漢'), "漢字"));
    assert_eq!(secret, debug(Key::Enter, ""));
    let hidden = |text: &str| format!("{:?}", Text(text.into()));
    assert_eq!(hidden("secret"), hidden(""));
}

fn any_modifiers() -> impl Strategy<Value = Modifiers> {
    any::<[bool; 4]>().prop_map(|[shift, ctrl, alt, super_key]| Modifiers {
        shift,
        ctrl,
        alt,
        super_key,
    })
}

fn any_key() -> impl Strategy<Value = KeyEvent> {
    let named = (0..NAMED_KEYS.len()).prop_map(|at| NAMED_KEYS[at].0);
    let actions = [KeyAction::Press, KeyAction::Repeat, KeyAction::Release];
    (
        prop_oneof![any::<char>().prop_map(Key::Character), named],
        any_modifiers(),
        prop::sample::select(actions.to_vec()),
        ".{0,3}|\\PC{0,3}|[\\x00-\\x7f]",
    )
        .prop_map(|(key, modifiers, action, text)| KeyEvent {
            key,
            modifiers,
            action,
            text: Text(text),
        })
}

fn any_mouse() -> impl Strategy<Value = MouseEvent> {
    let actions = vec![
        MouseAction::Press(MouseButton::Left),
        MouseAction::Release(MouseButton::Middle),
        MouseAction::Move { held: None },
        MouseAction::Move {
            held: Some(MouseButton::Right),
        },
        MouseAction::WheelStep(Direction::Up),
        MouseAction::WheelStep(Direction::Right),
    ];
    let places = prop_oneof![0..100u16, any::<u16>()];
    let action = prop::sample::select(actions);
    (action, places.clone(), places, any_modifiers()).prop_map(
        |(action, column, row, modifiers)| MouseEvent {
            action,
            column,
            row,
            modifiers,
        },
    )
}

fn any_request() -> impl Strategy<Value = String> {
    let modes = vec![
        1, 9, 66, 67, 1000, 1002, 1003, 1004, 1005, 1006, 1007, 1015, 1016, 1035, 1036, 1039, 1049,
        2004, 5522, 9001,
    ];
    let mode = (prop::sample::select(modes), any::<bool>());
    prop_oneof![
        4 => mode.prop_map(|(mode, on)| format!("\x1b[?{mode}{}", if on { 'h' } else { 'l' })),
        1 => (0..32).prop_map(|flags| format!("\x1b[={flags}u")),
        1 => (0..3).prop_map(|state| format!("\x1b[>4;{state}m")),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

    #[test]
    fn no_input_crashes_in_any_mode(
        requests in vec(any_request(), 0..8),
        keys in vec(any_key(), 1..8),
        moves in vec(any_mouse(), 1..8),
        text in any::<String>(),
    ) {
        let mut terminal = after(&requests.concat());
        for key in &keys {
            terminal.key(key).unwrap();
        }
        let wants_mouse = terminal.wants_mouse().unwrap();
        for event in moves {
            let is_wheel = matches!(event.action, MouseAction::WheelStep(_));
            let told = terminal.mouse(event).unwrap();
            prop_assert!(wants_mouse || is_wheel || told.is_empty());
        }
        terminal.focus(Focus::Gained).unwrap();
        let text = Text(text);
        prop_assert_eq!(&string(terminal.text(&text).unwrap()), &text.0);
        let pasted = string(terminal.paste(&text).unwrap());
        let inside = pasted.strip_prefix("\x1b[200~").and_then(|p| p.strip_suffix("\x1b[201~"));
        prop_assert!(!inside.unwrap_or(&pasted).contains('\x1b'));
    }
}
