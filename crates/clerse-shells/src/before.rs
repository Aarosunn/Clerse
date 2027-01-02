use crate::Size;

const BELL: u8 = 0x07;
const SHIFT_OUT: u8 = 0x0e;
const SHIFT_IN: u8 = 0x0f;
const CANCEL: u8 = 0x18;
const SUBSTITUTE: u8 = 0x1a;
const ESC: u8 = 0x1b;
const MOST_PASSED_OVER: u32 = 64 * 1024;
const NUMBERS_THE_ENGINE_READS: usize = 24;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Inside {
    #[default]
    LineStart,
    Line,
    LetterThatMisses(u8),
    Escape,
    EscapeWithSign,
    Csi,
    TextOpenedBy(u8),
}

impl Inside {
    fn is_outside(self) -> bool {
        matches!(self, Self::LineStart | Self::Line)
    }

    fn after(self, byte: u8) -> Self {
        match (self, byte) {
            (_, ESC) => Self::Escape,
            (_, CANCEL | SUBSTITUTE) | (Self::TextOpenedBy(b']'), BELL) => Self::Line,
            (Self::TextOpenedBy(_), _) => self,
            (Self::Escape, b'[') => Self::Csi,
            (Self::Escape, b']' | b'P' | b'_' | b'^' | b'X') => Self::TextOpenedBy(byte),
            (Self::Escape | Self::EscapeWithSign, b' '..=b'/') => Self::EscapeWithSign,
            (Self::Escape | Self::EscapeWithSign, b'0'..=b'~') => Self::Line,
            (Self::Csi, b'@'..=b'~') => Self::Line,
            (Self::Escape | Self::EscapeWithSign | Self::Csi, _) => self,
            (Self::LetterThatMisses(count @ 2..), 0x80..=0xbf) => Self::LetterThatMisses(count - 1),
            (_, b'\n') => Self::LineStart,
            (_, 0xc2..=0xdf) => Self::LetterThatMisses(1),
            (_, 0xe0..=0xef) => Self::LetterThatMisses(2),
            (_, 0xf0..=0xf4) => Self::LetterThatMisses(3),
            _ => Self::Line,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Place {
    inside: Inside,
    passed: u32,
}

impl Place {
    fn after(self, byte: u8) -> Self {
        let inside = self.inside.after(byte);
        let goes_on = byte != ESC && !inside.is_outside();
        Self {
            inside,
            passed: if goes_on {
                self.passed.saturating_add(1)
            } else {
                0
            },
        }
    }

    fn can_be_cut(self) -> bool {
        self.inside.is_outside() || self.passed >= MOST_PASSED_OVER
    }

    fn opening(self) -> String {
        match self.inside {
            Inside::LineStart | Inside::Line | Inside::LetterThatMisses(_) => String::new(),
            Inside::Escape => "\x1b".into(),
            Inside::EscapeWithSign => "\x1b  ".into(),
            Inside::Csi => "\x1b[??".into(),
            Inside::TextOpenedBy(opener) => format!("\x1b{}x", char::from(opener)),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Sequence {
    sign: Option<u8>,
    numbers: [u16; NUMBERS_THE_ENGINE_READS],
    count: usize,
    joined: u32,
    has_digit: bool,
    is_broken: bool,
}

impl Sequence {
    fn add(&mut self, byte: u8) {
        let is_behind_a_sign = matches!(self.sign, Some(b' '..=b'/'));
        let is_first = self.count == 0 && !self.has_digit && self.sign.is_none();
        match byte {
            b'0'..=b'9' if !is_behind_a_sign => {
                if let Some(number) = self.numbers.get_mut(self.count) {
                    let digit = u16::from(byte - b'0');
                    *number = number.saturating_mul(10).saturating_add(digit);
                }
                self.has_digit = true;
            }
            b';' | b':' if !is_behind_a_sign => {
                if self.count < NUMBERS_THE_ENGINE_READS {
                    self.joined |= u32::from(byte == b':') << self.count;
                    self.count += 1;
                }
                self.has_digit = false;
            }
            b'<'..=b'?' if is_first => self.sign = Some(byte),
            b' '..=b'/' if self.sign.is_none() => self.sign = Some(byte),
            _ => self.is_broken = true,
        }
    }

    fn numbers(&self) -> Option<&[u16]> {
        let is_read = !self.is_broken && self.count < NUMBERS_THE_ENGINE_READS;
        is_read.then(|| &self.numbers[..self.count + usize::from(self.has_digit)])
    }

    fn joined_from(&self, at: usize) -> usize {
        (self.joined >> at).trailing_ones() as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Color {
    Numbered(u8),
    Mixed([u8; 3]),
}

const SWITCHED_ON_AND_OFF_BY: [(u16, u16); 8] = [
    (1, 22),
    (2, 22),
    (3, 23),
    (5, 25),
    (7, 27),
    (8, 28),
    (9, 29),
    (53, 55),
];
const COLORED_BY: [u16; 3] = [38, 48, 58];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Style {
    is_on: [bool; SWITCHED_ON_AND_OFF_BY.len()],
    underline: u16,
    colors: [Option<Color>; COLORED_BY.len()],
}

impl Style {
    fn change(&mut self, sequence: &Sequence, numbers: &[u16]) {
        if numbers.is_empty() {
            *self = Self::default();
        }
        let mut at = 0;
        while at < numbers.len() {
            at += self.change_first(&numbers[at..], sequence.joined_from(at));
        }
    }

    fn change_first(&mut self, numbers: &[u16], joined: usize) -> usize {
        match *numbers {
            [by @ (38 | 48 | 58), 2, a, b, c, ref rest @ ..] => {
                let joined = joined.min(numbers.len() - 1);
                let parts = match (joined, rest) {
                    (0 | 4, _) => Some([a, b, c]),
                    (5, [d, ..]) => Some([b, c, *d]),
                    _ => None,
                };
                if let Some(parts) = parts {
                    self.color(by, Color::Mixed(parts.map(|part| part as u8)));
                }
                return if joined == 0 { 5 } else { joined + 1 };
            }
            [by @ (38 | 48 | 58), 5, number, ..] => {
                self.color(by, Color::Numbered(number as u8));
                return 3;
            }
            [38 | 48 | 58, ..] => return 1,
            [4, kind, ..] if joined == 1 => self.underline = if kind > 5 { 1 } else { kind },
            [number, ..] if joined == 0 => self.change_one(number),
            _ => {}
        }
        joined + 1
    }

    fn change_one(&mut self, number: u16) {
        match number {
            0 => *self = Self::default(),
            4 => self.underline = 1,
            6 => self.change_one(5),
            21 => self.underline = 2,
            24 => self.underline = 0,
            30..=37 => self.color(38, Color::Numbered((number - 30) as u8)),
            40..=47 => self.color(48, Color::Numbered((number - 40) as u8)),
            90..=97 => self.color(38, Color::Numbered((number - 82) as u8)),
            100..=107 => self.color(48, Color::Numbered((number - 92) as u8)),
            39 | 49 | 59 => self.colors[usize::from((number - 39) / 10)] = None,
            _ => {
                for (is_on, (on, off)) in self.is_on.iter_mut().zip(SWITCHED_ON_AND_OFF_BY) {
                    *is_on = number == on || *is_on && number != off;
                }
            }
        }
    }

    fn color(&mut self, by: u16, color: Color) {
        if let Some(place) = COLORED_BY.iter().position(|&known| known == by) {
            self.colors[place] = Some(color);
        }
    }

    fn write(&self, out: &mut String) {
        *out += "\x1b[0m";
        for (is_on, (on, _)) in self.is_on.iter().zip(SWITCHED_ON_AND_OFF_BY) {
            if *is_on {
                *out += &format!("\x1b[{on}m");
            }
        }
        if self.underline > 0 {
            *out += &format!("\x1b[4:{}m", self.underline);
        }
        for (color, by) in self.colors.iter().zip(COLORED_BY) {
            match color {
                Some(Color::Numbered(number)) => *out += &format!("\x1b[{by};5;{number}m"),
                Some(Color::Mixed([r, g, b])) => *out += &format!("\x1b[{by};2;{r};{g};{b}m"),
                None => {}
            }
        }
    }
}

const LETTER_SETS_CHOSEN_BY: [u8; 4] = *b"()*+";
const LETTER_SETS_USED_BY: [&str; 4] = ["\x0f", "\x0e", "\x1bn", "\x1bo"];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cursor {
    style: Style,
    letter_sets: [u8; 4],
    used_letter_set: usize,
    is_in_scroll_area: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            style: Style::default(),
            letter_sets: [b'B'; 4],
            used_letter_set: 0,
            is_in_scroll_area: false,
        }
    }
}

impl Cursor {
    fn write_change(&self, from: &Self, out: &mut String) {
        if self.style != from.style {
            self.style.write(out);
        }
        for (slot, by) in LETTER_SETS_CHOSEN_BY.into_iter().enumerate() {
            if self.letter_sets[slot] != from.letter_sets[slot] {
                let letters = char::from(self.letter_sets[slot]);
                *out += &format!("\x1b{}{letters}", char::from(by));
            }
        }
        if self.used_letter_set != from.used_letter_set {
            *out += LETTER_SETS_USED_BY[self.used_letter_set];
        }
        if self.is_in_scroll_area != from.is_in_scroll_area {
            *out += if self.is_in_scroll_area {
                "\x1b[?6h"
            } else {
                "\x1b[?6l"
            };
        }
    }
}

#[derive(Clone, Copy, Default)]
struct KeyboardModes([u8; 8]);

impl KeyboardModes {
    fn change(&mut self, sign: u8, numbers: &[u16]) {
        let flags = numbers.first().copied().unwrap_or(0);
        let Self([.., last]) = self;
        match (sign, u8::try_from(flags), numbers) {
            (b'<', ..) => {
                let count = usize::from(numbers.first().copied().unwrap_or(1)).min(8);
                self.0[8 - count..].fill(0);
                self.0.rotate_right(count);
            }
            (b'>', Ok(flags @ ..32), _) => {
                self.0.rotate_left(1);
                self.0[7] = flags;
            }
            (b'=', Ok(flags @ ..32), [] | [_] | [_, 1, ..]) => *last = flags,
            (b'=', Ok(flags @ ..32), [_, 2, ..]) => *last |= flags,
            (b'=', Ok(flags @ ..32), [_, 3, ..]) => *last &= !flags,
            _ => {}
        }
    }

    fn write(&self, out: &mut String) {
        for flags in self.0.iter().skip_while(|&&flags| flags == 0) {
            *out += &format!("\x1b[>{flags}u");
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Screen {
    saved: Cursor,
    keyboard: KeyboardModes,
    shape: Shape,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Shape {
    #[default]
    Unset = 0,
    Block = 2,
    Underline = 4,
    Bar = 6,
}

impl Shape {
    fn write_change(self, from: Self, is_steady: bool, out: &mut String) {
        if self != from {
            let blinking = u8::from(self != Self::Unset && !is_steady);
            *out += &format!("\x1b[{} q", self as u8 - blinking);
        }
    }
}

type Mode = (Option<u8>, u16);

const PRIVATE: Option<u8> = Some(b'?');
const KEYPAD: Mode = (PRIVATE, 66);

const MODES_UNTIL_A_SOFT_RESET: [Mode; 8] = [
    (None, 2),
    (None, 4),
    (PRIVATE, 1),
    (PRIVATE, 7),
    (PRIVATE, 25),
    (PRIVATE, 45),
    KEYPAD,
    (PRIVATE, 1045),
];
const MODES_UNTIL_A_FULL_RESET: [Mode; 15] = [
    (None, 20),
    (PRIVATE, 5),
    (PRIVATE, 67),
    (PRIVATE, 1004),
    (PRIVATE, 1007),
    (PRIVATE, 1035),
    (PRIVATE, 1036),
    (PRIVATE, 1039),
    (PRIVATE, 2004),
    (PRIVATE, 2027),
    (PRIVATE, 2031),
    (PRIVATE, 2033),
    (PRIVATE, 2048),
    (PRIVATE, 5522),
    (PRIVATE, 9001),
];

fn switch(modes: &[Mode], values: &mut [Option<bool>], mode: Mode, is_on: bool) {
    if let Some(place) = modes.iter().position(|&known| known == mode) {
        values[place] = Some(is_on);
    }
}

fn write_modes(modes: &[Mode], values: &[Option<bool>], out: &mut String) {
    for ((sign, number), is_on) in modes.iter().zip(values) {
        if let Some(is_on) = is_on {
            let sign = sign.map(char::from).map_or(String::new(), String::from);
            let end = if *is_on { 'h' } else { 'l' };
            *out += &format!("\x1b[{sign}{number}{end}");
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Edges {
    first: u16,
    last: u16,
}

impl Edges {
    fn change(&mut self, numbers: &[u16], length: u16) {
        let (first, last) = match *numbers {
            [] => (0, 0),
            [first] => (first, 0),
            [first, last] => (first, last),
            _ => return,
        };
        let end = if last == 0 { length } else { last.min(length) };
        if last == 0 && first <= 1 {
            *self = Self::default();
        } else if first.max(1) < end {
            *self = Self { first, last };
        }
    }

    fn write(self, end: char, out: &mut String) {
        if self != Self::default() {
            *out += &format!("\x1b[{};{}{end}", self.first, self.last);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct UntilASoftReset {
    cursor: Cursor,
    modes: [Option<bool>; MODES_UNTIL_A_SOFT_RESET.len()],
    rows: Edges,
    columns: Option<Edges>,
    blinks: Option<bool>,
    has_other_keys: bool,
}

#[derive(Clone, Copy, Default)]
struct State {
    main: Screen,
    full: Option<Screen>,
    soft: UntilASoftReset,
    modes: [Option<bool>; MODES_UNTIL_A_FULL_RESET.len()],
    mouse: Option<u16>,
    mouse_format: Option<u16>,
}

impl State {
    fn screen(&mut self) -> &mut Screen {
        self.full.as_mut().unwrap_or(&mut self.main)
    }

    fn save_cursor(&mut self) {
        self.screen().saved = self.soft.cursor;
    }

    fn restore_cursor(&mut self) {
        self.soft.cursor = self.screen().saved;
    }

    fn soft_reset(&mut self) {
        self.soft = UntilASoftReset::default();
        self.save_cursor();
        self.screen().shape = Shape::Unset;
    }

    fn whole_scroll_area(&mut self) {
        self.soft.rows = Edges::default();
        self.soft.columns = self.soft.columns.map(|_| Edges::default());
    }

    fn screen_alignment_test(&mut self) {
        self.whole_scroll_area();
        self.soft.cursor.is_in_scroll_area = false;
        let [text, background, _] = self.soft.cursor.style.colors;
        self.soft.cursor.style = Style {
            colors: [text, background, None],
            ..Style::default()
        };
    }

    fn shape(&mut self, shape: Shape, blinks: Option<bool>) {
        self.screen().shape = shape;
        self.soft.blinks = blinks;
    }

    fn control(&mut self, sequence: &Sequence, end: u8, size: Size) {
        let Some(numbers) = sequence.numbers() else {
            return;
        };
        if sequence.sign.is_none() && end == b'm' {
            return self.soft.cursor.style.change(sequence, numbers);
        }
        if sequence.joined != 0 {
            return;
        }
        match (sequence.sign, numbers, end) {
            (sign @ (None | PRIVATE), _, b'h' | b'l') => {
                for &number in numbers {
                    self.switch((sign, number), end == b'h');
                }
            }
            (None, _, b'r') => self.soft.rows.change(numbers, size.rows),
            (None, _, b's') => match &mut self.soft.columns {
                Some(columns) => columns.change(numbers, size.cols),
                None if numbers.is_empty() => self.save_cursor(),
                None => {}
            },
            (None, _, b'u') => self.restore_cursor(),
            (Some(sign @ (b'<' | b'=' | b'>')), _, b'u') => {
                self.screen().keyboard.change(sign, numbers);
            }
            (Some(b'>'), [] | [0 | 1 | 2 | 4] | [0 | 1 | 2 | 4, _], b'm') => {
                self.soft.has_other_keys = *numbers == [4, 2];
            }
            (Some(b'>'), _, b'n') => self.soft.has_other_keys = false,
            (Some(b' '), [] | [0], b'q') => self.shape(Shape::Unset, None),
            (Some(b' '), [number @ (1 | 2)], b'q') => self.shape(Shape::Block, Some(*number == 1)),
            (Some(b' '), [number @ (3 | 4)], b'q') => {
                self.shape(Shape::Underline, Some(*number == 3));
            }
            (Some(b' '), [number @ (5 | 6)], b'q') => self.shape(Shape::Bar, Some(*number == 5)),
            (Some(b'!'), [], b'p') => self.soft_reset(),
            _ => {}
        }
    }

    fn switch(&mut self, mode: Mode, is_on: bool) {
        switch(&MODES_UNTIL_A_SOFT_RESET, &mut self.soft.modes, mode, is_on);
        switch(&MODES_UNTIL_A_FULL_RESET, &mut self.modes, mode, is_on);
        let (PRIVATE, number) = mode else {
            return;
        };
        match (number, is_on) {
            (6, _) => self.soft.cursor.is_in_scroll_area = is_on,
            (12, _) => self.soft.blinks = Some(is_on),
            (69, true) => {
                self.soft.columns.get_or_insert_default();
            }
            (69, false) => self.soft.columns = None,
            (9 | 1000 | 1002 | 1003, _) => self.mouse = is_on.then_some(number),
            (1005 | 1006 | 1015 | 1016, _) => self.mouse_format = is_on.then_some(number),
            (1048, true) => self.save_cursor(),
            (1048, false) => self.restore_cursor(),
            (47 | 1047 | 1049, true) => {
                if number == 1049 {
                    self.save_cursor();
                }
                self.full.get_or_insert(Screen {
                    shape: self.main.shape,
                    ..Screen::default()
                });
            }
            (1049, false) => {
                self.full = None;
                self.restore_cursor();
            }
            (47 | 1047, false) => {
                if let Some(full) = self.full.take() {
                    self.main.shape = full.shape;
                }
            }
            _ => {}
        }
    }

    fn escape(&mut self, sequence: &Sequence, end: u8) {
        if sequence.is_broken {
            return;
        }
        match (sequence.sign, end) {
            (None, b'c') => *self = Self::default(),
            (None, b'7') => self.save_cursor(),
            (None, b'8') => self.restore_cursor(),
            (Some(b'#'), b'8') => self.screen_alignment_test(),
            (None, b'=' | b'>') => self.switch(KEYPAD, end == b'='),
            (None, b'n') => self.soft.cursor.used_letter_set = 2,
            (None, b'o') => self.soft.cursor.used_letter_set = 3,
            (Some(sign), b'0' | b'A' | b'B') => {
                let slot = LETTER_SETS_CHOSEN_BY.iter().position(|&by| by == sign);
                if let Some(slot) = slot {
                    self.soft.cursor.letter_sets[slot] = end;
                }
            }
            _ => {}
        }
    }

    fn write(&self, out: &mut String) {
        let soft = &self.soft;
        let is_steady = soft.blinks == Some(false);
        let (mut cursor, mut shape) = (Cursor::default(), Shape::Unset);
        self.main.keyboard.write(out);
        if let Some(full) = &self.full {
            self.main.saved.write_change(&cursor, out);
            self.main.shape.write_change(shape, is_steady, out);
            (cursor, shape) = (self.main.saved, self.main.shape);
            *out += "\x1b[?1049h";
            full.keyboard.write(out);
        }
        let screen = self.full.as_ref().unwrap_or(&self.main);
        if screen.saved != Cursor::default() {
            screen.saved.write_change(&cursor, out);
            cursor = screen.saved;
            *out += "\x1b7";
        }
        soft.cursor.write_change(&cursor, out);
        write_modes(&MODES_UNTIL_A_SOFT_RESET, &soft.modes, out);
        write_modes(&MODES_UNTIL_A_FULL_RESET, &self.modes, out);
        for number in [self.mouse, self.mouse_format].into_iter().flatten() {
            *out += &format!("\x1b[?{number}h");
        }
        screen.shape.write_change(shape, is_steady, out);
        if let Some(blinks) = soft.blinks.filter(|_| screen.shape == Shape::Unset) {
            *out += if blinks { "\x1b[?12h" } else { "\x1b[?12l" };
        }
        if soft.has_other_keys {
            *out += "\x1b[>4;2m";
        }
        if let Some(columns) = soft.columns {
            *out += "\x1b[?69h";
            columns.write('s', out);
        }
        soft.rows.write('r', out);
    }
}

#[derive(Clone, Default)]
pub(crate) struct Before {
    place: Place,
    sequence: Sequence,
    state: State,
}

impl Before {
    pub(crate) fn read(&mut self, bytes: &[u8], size: Size) {
        let mut rest = bytes;
        while let [byte, others @ ..] = rest {
            let plain = rest.iter().take_while(|byte| matches!(byte, b' '..=b'~'));
            if self.place.inside.is_outside() && plain.clone().next().is_some() {
                self.place.inside = Inside::Line;
                rest = &rest[plain.count()..];
            } else {
                self.read_one(*byte, size);
                rest = others;
            }
        }
    }

    fn read_one(&mut self, byte: u8, size: Size) {
        let was = self.place.inside;
        self.place = self.place.after(byte);
        match (was, byte) {
            (_, ESC) => self.sequence = Sequence::default(),
            (Inside::TextOpenedBy(_), _) => {}
            (_, SHIFT_OUT) => self.state.soft.cursor.used_letter_set = 1,
            (_, SHIFT_IN) => self.state.soft.cursor.used_letter_set = 0,
            (Inside::Escape | Inside::EscapeWithSign, b' '..=b'/') | (Inside::Csi, b' '..=b'?') => {
                self.sequence.add(byte);
            }
            (Inside::Escape | Inside::EscapeWithSign, b'0'..=b'~') => {
                if self.place.inside == Inside::Line {
                    self.state.escape(&self.sequence, byte);
                }
            }
            (Inside::Csi, b'@'..=b'~') => self.state.control(&self.sequence, byte, size),
            _ => {}
        }
    }

    pub(crate) fn resized(&mut self) {
        self.state.whole_scroll_area();
    }

    pub(crate) fn to_the_cut(
        &self,
        coming: impl Iterator<Item = u8> + Clone,
        line_sought: usize,
    ) -> usize {
        self.to_a_line(coming.clone().take(line_sought))
            .unwrap_or_else(|| self.to_a_place_to_cut(coming))
    }

    fn to_a_line(&self, mut coming: impl Iterator<Item = u8>) -> Option<usize> {
        if self.place.inside == Inside::LineStart {
            return Some(0);
        }
        let mut place = self.place;
        let line_feed = coming.position(|byte| {
            place = place.after(byte);
            place.inside == Inside::LineStart
        })?;
        Some(line_feed + 1)
    }

    fn to_a_place_to_cut(&self, coming: impl Iterator<Item = u8>) -> usize {
        let mut place = self.place;
        let is_passed_over = |byte: &u8| {
            let goes_on = !place.can_be_cut();
            place = place.after(*byte);
            goes_on
        };
        coming.take_while(is_passed_over).count()
    }

    pub(crate) fn start(&self) -> Vec<u8> {
        let mut out = String::new();
        self.state.write(&mut out);
        out += &self.place.opening();
        out.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size { cols: 80, rows: 24 };
    const STYLE: &str = "\x1b[1;4:3;38;5;200;48:2::1:2:3m";
    const ONE_OF_EACH: [&str; 41] = [
        "\x1b[0m",
        STYLE,
        "\x1b[3;91;58;2;9;8;7m",
        "\x1b7",
        "\x1b8",
        "\x1b[s",
        "\x1b[u",
        "\x1b[?1048h",
        "\x1b[?1048l",
        "\x1b[?47h",
        "\x1b[?47l",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1b[?1;25;2004h",
        "\x1b[?1;25;2004l",
        "\x1b[?7l",
        "\x1b[4h",
        "\x1b[?6h",
        "\x1b[?6l",
        "\x1b[?12l",
        "\x1b[?69h",
        "\x1b[?69l",
        "\x1b[5;70s",
        "\x1b[3;20r",
        "\x1b[r",
        "\x1b[?1002h",
        "\x1b[?1006h",
        "\x1b[?1000l",
        "\x1b[?1006l",
        "\x1b=",
        "\x1b(0",
        "\x1b)A",
        "\x0e",
        "\x0f",
        "\x1bo",
        "\x1b[4 q",
        "\x1b[>5u",
        "\x1b[<u",
        "\x1b[=8;2u",
        "\x1b[>4;2m",
        "\x1b[!p",
    ];

    fn reader(printed: &str) -> Before {
        let mut before = Before::default();
        before.read(printed.as_bytes(), SIZE);
        before
    }

    fn start(printed: &str) -> String {
        String::from_utf8(reader(printed).start()).unwrap()
    }

    fn assert_starts(expected: &[(&str, &str)]) {
        for (printed, expected) in expected {
            assert_eq!(start(printed), *expected, "after {printed:?}");
        }
    }

    #[test]
    fn plain_text_needs_no_start() {
        assert_starts(&[("", ""), ("ls\r\nü漢😀\r\n", "")]);
    }

    #[test]
    fn colors_and_style_last_until_they_are_reset() {
        assert_starts(&[
            ("\x1b[1;31mred", "\x1b[0m\x1b[1m\x1b[38;5;1m"),
            ("\x1b[1;31mred\x1b[0m", ""),
            ("\x1b[1;31mred\x1b[m", ""),
            ("\x1b[31;m", "\x1b[0m\x1b[38;5;1m"),
            ("\x1b[31m\x1b[;1m", "\x1b[0m\x1b[1m"),
            ("\x1b[1;31m\x1b[39m", "\x1b[0m\x1b[1m"),
            ("\x1b[1;31m\x1b[22m", "\x1b[0m\x1b[38;5;1m"),
            ("\x1b[41;97m", "\x1b[0m\x1b[38;5;15m\x1b[48;5;1m"),
            ("\x1b[41;97m\x1b[49m", "\x1b[0m\x1b[38;5;15m"),
            ("\x1b[107m", "\x1b[0m\x1b[48;5;15m"),
            ("\x1b[38;5;200;1m", "\x1b[0m\x1b[1m\x1b[38;5;200m"),
            ("\x1b[38:5:200;1m", "\x1b[0m\x1b[1m\x1b[38;5;200m"),
            ("\x1b[48;2;1;2;3;1m", "\x1b[0m\x1b[1m\x1b[48;2;1;2;3m"),
            ("\x1b[48:2:1:2:3;1m", "\x1b[0m\x1b[1m\x1b[48;2;1;2;3m"),
            ("\x1b[48:2::1:2:3;1m", "\x1b[0m\x1b[1m\x1b[48;2;1;2;3m"),
            ("\x1b[58;5;9m", "\x1b[0m\x1b[58;5;9m"),
            ("\x1b[58;5;9m\x1b[59m", ""),
            ("\x1b[4m", "\x1b[0m\x1b[4:1m"),
            ("\x1b[21m", "\x1b[0m\x1b[4:2m"),
            ("\x1b[4:3m", "\x1b[0m\x1b[4:3m"),
            ("\x1b[4:3m\x1b[4:0m", ""),
            ("\x1b[4:3m\x1b[24m", ""),
            ("\x1b[38:7m", "\x1b[0m\x1b[7m"),
            ("\x1b[38:5;200;1m", "\x1b[0m\x1b[1m\x1b[38;5;200m"),
            ("\x1b[38:5:200:3;1m", "\x1b[0m\x1b[1m\x1b[3m\x1b[38;5;200m"),
            ("\x1b[38:2:1;2;3;1m", "\x1b[0m\x1b[1m\x1b[2m\x1b[3m"),
        ]);
        for (on, off) in [
            (1, 22),
            (2, 22),
            (3, 23),
            (5, 25),
            (7, 27),
            (8, 28),
            (9, 29),
            (53, 55),
        ] {
            let switched_on = format!("\x1b[{on}m");
            assert_eq!(start(&switched_on), format!("\x1b[0m\x1b[{on}m"));
            assert_eq!(start(&format!("{switched_on}\x1b[{off}m")), "");
        }
    }

    #[test]
    fn a_mode_keeps_its_last_value() {
        for mode in ["?1", "?7", "?25", "?1004", "?1007", "?2004", "?66", "4"] {
            let on = format!("\x1b[{mode}h");
            let off = format!("\x1b[{mode}l");
            assert_eq!(start(&on), on);
            assert_eq!(start(&off), off);
            assert_eq!(start(&format!("{on}{off}")), off);
            assert_eq!(start(&format!("{off}{on}")), on);
        }
        assert_starts(&[
            ("\x1b=", "\x1b[?66h"),
            ("\x1b=\x1b>", "\x1b[?66l"),
            ("\x1b[?2004;1h", "\x1b[?1h\x1b[?2004h"),
            ("\x1b[?4h\x1b[1h", ""),
        ]);
    }

    #[test]
    fn the_picture_is_never_held_back() {
        assert_starts(&[("\x1b[?2026h", ""), ("\x1b[?1;2026h", "\x1b[?1h")]);
    }

    #[test]
    fn the_mouse_has_one_mode_and_one_format() {
        assert_starts(&[
            ("\x1b[?1000h\x1b[?1006h", "\x1b[?1000h\x1b[?1006h"),
            ("\x1b[?1000;1002;1003;1015;1006h", "\x1b[?1003h\x1b[?1006h"),
            ("\x1b[?1000;1006h\x1b[?1000l", "\x1b[?1006h"),
            ("\x1b[?1003;1006h\x1b[?1006;1003l", ""),
        ]);
    }

    #[test]
    fn the_full_screen_comes_before_what_belongs_to_it() {
        assert_starts(&[
            ("\x1b[?1049h", "\x1b[?1049h"),
            ("\x1b[?1047h", "\x1b[?1049h"),
            ("\x1b[?47h", "\x1b[?1049h"),
            ("\x1b[?1049h\x1b[?1049l", ""),
            ("\x1b[?1047h\x1b[?1047l", ""),
            ("\x1b[?47h\x1b[?47l", ""),
            (
                "\x1b[>1u\x1b[?1049h\x1b[>3u\x1b[2;9r\x1b[7m",
                "\x1b[>1u\x1b[?1049h\x1b[>3u\x1b[0m\x1b[7m\x1b[2;9r",
            ),
            ("\x1b[>1u\x1b[?1049h\x1b[>3u\x1b[?1049l", "\x1b[>1u"),
        ]);
    }

    #[test]
    fn leaving_the_full_screen_brings_the_old_style_back() {
        let in_vim = "\x1b[3m\x1b[?1049h\x1b[0;7m";
        assert_starts(&[
            (in_vim, "\x1b[0m\x1b[3m\x1b[?1049h\x1b[0m\x1b[7m"),
            (&format!("{in_vim}\x1b[?1049l"), "\x1b[0m\x1b[3m\x1b7"),
            (
                &format!("{in_vim}\x1b[?47l"),
                "\x1b[0m\x1b[3m\x1b7\x1b[0m\x1b[7m",
            ),
        ]);
    }

    #[test]
    fn a_saved_cursor_brings_its_style_and_letter_set_back() {
        for (save, restore) in [
            ("\x1b7", "\x1b8"),
            ("\x1b[s", "\x1b[u"),
            ("\x1b[?1048h", "\x1b[?1048l"),
        ] {
            let saved = format!("\x1b[3m\x1b(0\x1b[?6h{save}");
            let state = "\x1b[0m\x1b[3m\x1b(0\x1b[?6h\x1b7";
            assert_eq!(start(&saved), state);
            let changed = format!("{saved}\x1b[0m\x1b(B\x1b[?6l");
            assert_eq!(start(&changed), format!("{state}\x1b[0m\x1b(B\x1b[?6l"),);
            assert_eq!(start(&format!("{changed}{restore}")), state);
            assert_eq!(start(&format!("\x1b[3m{restore}")), "");
        }
    }

    #[test]
    fn the_scroll_area_lasts_until_it_is_the_whole_screen() {
        assert_starts(&[
            ("\x1b[3;20r", "\x1b[3;20r"),
            ("\x1b[3r", "\x1b[3;0r"),
            ("\x1b[3;20r\x1b[r", ""),
            ("\x1b[3;20r\x1b[1r", ""),
            ("\x1b[3;20r\x1b[9;9r", "\x1b[3;20r"),
            ("\x1b[3;20r\x1b[0;1r", "\x1b[3;20r"),
            ("\x1b[3;20r\x1b[1;2;3r", "\x1b[3;20r"),
            ("\x1b[3;20r\x1b[23;99r", "\x1b[23;99r"),
            ("\x1b[3;20r\x1b[24;99r", "\x1b[3;20r"),
            ("\x1b[3;20r\x1b[23r", "\x1b[23;0r"),
            ("\x1b[3;20r\x1b[24r", "\x1b[3;20r"),
            ("\x1b[?69h\x1b[5;70s\x1b[80;99s", "\x1b[?69h\x1b[5;70s"),
            ("\x1b[?69h\x1b[5;70s\x1b[79;99s", "\x1b[?69h\x1b[79;99s"),
            ("\x1b[5;70s", ""),
            ("\x1b[?69h\x1b[5;70s", "\x1b[?69h\x1b[5;70s"),
            ("\x1b[?69h\x1b[5;70s\x1b[s", "\x1b[?69h"),
            ("\x1b[?69h\x1b[5;70s\x1b[?69h", "\x1b[?69h\x1b[5;70s"),
            ("\x1b[?69h\x1b[5;70s\x1b[?69l", ""),
        ]);
    }

    #[test]
    fn a_test_of_the_screen_ends_the_scroll_area_and_most_of_the_style() {
        assert_starts(&[
            ("\x1b[3;20r\x1b[?6h\x1b#8", ""),
            ("\x1b[?69h\x1b[5;70s\x1b#8", "\x1b[?69h"),
            (
                "\x1b[1;4;31;42;58;5;9m\x1b#8",
                "\x1b[0m\x1b[38;5;1m\x1b[48;5;2m",
            ),
        ]);
    }

    #[test]
    fn a_new_size_ends_the_scroll_area() {
        let mut before = reader("\x1b[?1h\x1b[3;20r\x1b[?69h\x1b[5;70s");
        before.resized();
        assert_eq!(before.start(), b"\x1b[?1h\x1b[?69h");
    }

    #[test]
    fn letter_sets_and_which_one_is_used() {
        assert_starts(&[
            ("\x1b(0", "\x1b(0"),
            ("\x1b(0\x1b(B", ""),
            ("\x1b)0\x0e", "\x1b)0\x0e"),
            ("\x1b)0\x0e\x0f", "\x1b)0"),
            ("\x1b*A\x1bn", "\x1b*A\x1bn"),
            ("\x1b+A\x1bo", "\x1b+A\x1bo"),
            ("\x1b(0\x1b(K", "\x1b(0"),
            ("\x1b[3\x0e1m", "\x1b[0m\x1b[38;5;1m\x0e"),
            ("\x1b]0;\x0e\x07", ""),
        ]);
    }

    #[test]
    fn the_shape_of_the_cursor() {
        assert_starts(&[
            ("\x1b[5 q", "\x1b[5 q"),
            ("\x1b[5 q\x1b[0 q", ""),
            ("\x1b[5 q\x1b[ q", ""),
            ("\x1b[5 q\x1b[7 q", "\x1b[5 q"),
            ("\x1b[5 q\x1b[?12l", "\x1b[6 q"),
            ("\x1b[?12l", "\x1b[?12l"),
            ("\x1b[?12h\x1b[4 q", "\x1b[4 q"),
        ]);
        for number in 1..=6 {
            let shape = format!("\x1b[{number} q");
            assert_eq!(start(&shape), shape);
        }
    }

    #[test]
    fn each_screen_has_its_own_cursor_shape() {
        let in_vim = "\x1b[6 q\x1b[?1049h\x1b[2 q";
        assert_starts(&[
            (in_vim, in_vim),
            ("\x1b[6 q\x1b[?1049h", "\x1b[6 q\x1b[?1049h"),
            (
                "\x1b[6 q\x1b[?1049h\x1b[0 q\x1b[?12l",
                "\x1b[6 q\x1b[?1049h\x1b[0 q\x1b[?12l",
            ),
            (&format!("{in_vim}\x1b[?1049l"), "\x1b[6 q"),
            (&format!("{in_vim}\x1b[?47l"), "\x1b[2 q"),
        ]);
    }

    #[test]
    fn keyboard_modes_are_a_stack_of_eight() {
        assert_starts(&[
            ("\x1b[>5u", "\x1b[>5u"),
            ("\x1b[>5u\x1b[<u", ""),
            ("\x1b[=5u", "\x1b[>5u"),
            ("\x1b[=5u\x1b[=0u", ""),
            ("\x1b[=5u\x1b[=2;2u", "\x1b[>7u"),
            ("\x1b[=5u\x1b[=4;3u", "\x1b[>1u"),
            ("\x1b[=5u\x1b[=4;9u", "\x1b[>5u"),
            ("\x1b[>1u\x1b[>u\x1b[>3u", "\x1b[>1u\x1b[>0u\x1b[>3u"),
            ("\x1b[>1u\x1b[>2u\x1b[>3u\x1b[<2u", "\x1b[>1u"),
            ("\x1b[>1u\x1b[>2u\x1b[<65535u", ""),
            ("\x1b[>32u", ""),
            ("\x1b[>4;2m", "\x1b[>4;2m"),
            ("\x1b[>4;2m\x1b[>4;0m", ""),
            ("\x1b[>4;2m\x1b[>4m", ""),
            ("\x1b[>4;2m\x1b[>m", ""),
            ("\x1b[>4;2m\x1b[>4n", ""),
            ("\x1b[>4;2m\x1b[>1n", ""),
            ("\x1b[>4;2m\x1b[>4;4m", ""),
            ("\x1b[>4;2m\x1b[>1;2m", ""),
            ("\x1b[>4;2m\x1b[>3;2m", "\x1b[>4;2m"),
            ("\x1b[>4;2m\x1b[>4;2;1m", "\x1b[>4;2m"),
        ]);
        let nine: String = (1..=9).map(|flags| format!("\x1b[>{flags}u")).collect();
        let last_eight: String = (2..=9).map(|flags| format!("\x1b[>{flags}u")).collect();
        assert_eq!(start(&nine), last_eight);
    }

    #[test]
    fn a_full_reset_clears_all_and_a_soft_reset_its_part() {
        let all = ONE_OF_EACH[..ONE_OF_EACH.len() - 1].concat();
        assert_eq!(start(&format!("{all}\x1bc")), "");
        let soft = "\x1b[1m\x1b7\x1b[?1;45;66;1045h\x1b[?7;25;12l\x1b[2;4h\x1b[?6h\
                    \x1b[?69h\x1b[5;70s\x1b[3;20r\x1b(0\x0e\x1b[4 q\x1b[>4;2m";
        assert_eq!(start(&format!("{soft}\x1b[!p")), "");
        let stays = "\x1b[>1u\x1b[?1049h\x1b[>5u\x1b[?1004h\x1b[?2004h\x1b[?1002h\x1b[?1006h";
        assert_eq!(start(&format!("{stays}\x1b[!p")), stays);
    }

    #[test]
    fn a_new_reader_of_the_start_comes_to_the_same_state() {
        for one in ONE_OF_EACH {
            for two in ONE_OF_EACH {
                for three in ONE_OF_EACH {
                    let printed = [STYLE, one, two, three].concat();
                    let state = start(&printed);
                    assert_eq!(start(&state), state, "after {printed:?}");
                }
            }
        }
    }

    #[test]
    fn what_is_unknown_or_broken_changes_nothing() {
        for skipped in [
            "\x1b[31",
            "\x1b[31\x18",
            "\x1b[31\x1a",
            "\x1b[31\x1b\\",
            "\x1b[?31m",
            "\x1b[31$m",
            "\x1b[ 31m",
            "\x1b[3?1h",
            "\x1b[1:2h",
            "\x1b[99m",
            "\x1b[4:m",
            "\x1b[1:31m",
            "\x1b[!0p",
            "\x1b]0;\x1b\\",
            "\x1b]0;[1m\x07",
            "\x1bP[1m\x07c\x1b\\",
            "\x1b_[1m\x1b\\",
            "\x1b^[1m\x1b\\",
            "\x1bX[1m\x1b\\",
            "\x1b#8\x1b%G\x1b$(0",
        ] {
            let before = reader(&format!("\x1b[?1h{skipped}\x1b\\"));
            assert_eq!(before.start(), b"\x1b[?1h", "after {skipped:?}");
        }
    }

    #[test]
    fn a_sequence_that_is_not_over_is_opened_again() {
        assert_starts(&[
            ("\x1b", "\x1b"),
            ("\x1b(", "\x1b  "),
            ("\x1b[3", "\x1b[??"),
            ("\x1b]0;a", "\x1b]x"),
            ("\x1bPq", "\x1bPx"),
            ("\x1b_G", "\x1b_x"),
            ("\x1b^a", "\x1b^x"),
            ("\x1bXa", "\x1bXx"),
            ("\x1b[?1h\x1b]0;a", "\x1b[?1h\x1b]x"),
        ]);
    }

    #[test]
    fn what_a_program_can_make_it_remember_has_a_limit() {
        let mut before = Before::default();
        let mut read = |printed: String| before.read(printed.as_bytes(), SIZE);
        for number in 0..100_000 {
            read(format!(
                "\x1b[?{number}h\x1b[{number}h\x1b[>{}u",
                number % 32
            ));
        }
        read(format!("\x1b[{}m", "1;".repeat(100_000)));
        read(format!("\x1b[{}m", "9".repeat(100_000)));
        read(format!("\x1b{}B", "(".repeat(100_000)));
        assert!(
            !std::mem::needs_drop::<Before>(),
            "it holds memory of its own"
        );
        assert!(size_of::<Before>() <= 512, "{}", size_of::<Before>());
        let start = before.start();
        assert!(start.len() <= 512, "{}", start.len());
        assert!(!String::from_utf8(start).unwrap().contains("[1m"));
    }

    #[test]
    fn as_many_numbers_as_the_engine_reads() {
        let bold_after = |zeros: usize| start(&format!("\x1b[{}1m", "0;".repeat(zeros)));
        assert_eq!(bold_after(23), "\x1b[0m\x1b[1m");
        assert_eq!(bold_after(24), "");
    }
}
