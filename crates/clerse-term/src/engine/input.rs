use super::*;
use crate::input::{
    self, Direction, Focus, KeyAction, KeyEvent, Modifiers, MouseAction, MouseButton, MouseEvent,
    Text,
};

impl Terminal {
    pub fn key(&self, typed: &KeyEvent) -> Result<Vec<u8>, EngineError> {
        let mut event = key_event(match typed.action {
            KeyAction::Release => GHOSTTY_KEY_ACTION_RELEASE,
            KeyAction::Press => GHOSTTY_KEY_ACTION_PRESS,
            KeyAction::Repeat => GHOSTTY_KEY_ACTION_REPEAT,
        })?;
        let (key, modifiers) = (typed.key, typed.modifiers);
        check(ghostty_key_event_set_key(event.as_mut(), key_number(key)))?;
        check(ghostty_key_event_set_mods(event.as_mut(), bits(modifiers)))?;

        let is_text = typed.text.0.contains(|c: char| !c.is_control());
        let text = if is_text { &typed.text.0 } else { "" };
        let input::Key::Character(character) = key else {
            return self.encoded_key(event, text);
        };
        let waits_for_text = text.is_empty()
            && typed.action != KeyAction::Release
            && !(modifiers.ctrl || modifiers.alt || modifiers.super_key);
        if waits_for_text {
            return Ok(vec![]);
        }
        let unshifted = character.to_lowercase().next().unwrap_or(character);
        check(ghostty_key_event_set_unshifted_codepoint(
            event.as_mut(),
            unshifted.into(),
        ))?;
        check(ghostty_key_event_set_consumed_mods(
            event.as_mut(),
            GHOSTTY_MODS_SHIFT,
        ))?;
        if modifiers.ctrl && text.len() != 1 {
            return self.encoded_key(event, &character.to_string());
        }
        self.encoded_key(event, text)
    }

    pub fn text(&self, text: &Text) -> Result<Vec<u8>, EngineError> {
        self.encoded_key(key_event(GHOSTTY_KEY_ACTION_PRESS)?, &text.0)
    }

    fn encoded_key(&self, event: Owned<RawKeyEvent>, text: &str) -> Result<Vec<u8>, EngineError> {
        let mut encoder = Owned::new(ghostty_key_encoder_free, |raw| {
            ghostty_key_encoder_new(None, raw)
        })?;
        check(ghostty_key_encoder_set_from_terminal(
            encoder.as_mut(),
            self.raw.as_ref(),
        ))?;
        GHOSTTY_KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT
            .set(encoder.as_ptr(), GHOSTTY_OPTION_AS_ALT_TRUE)?;
        encoded(RawInput::Key {
            encoder,
            event,
            text,
        })
    }

    pub fn paste(&self, text: &Text) -> Result<Vec<u8>, EngineError> {
        let is_marked = self.is_on(GHOSTTY_MODE_BRACKETED_PASTE)?;
        let text = if is_marked {
            text.0.clone()
        } else {
            text.0.replace("\r\n", "\n")
        };
        encoded(RawInput::Paste {
            data: text.into_bytes(),
            is_marked,
        })
    }

    pub fn wants_mouse(&self) -> Result<bool, EngineError> {
        let click = MouseEvent {
            action: MouseAction::Press(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: Modifiers::default(),
        };
        let report = mouse_report(&self.raw, &mut mouse_encoder()?, click)?;
        Ok(!report.is_empty())
    }

    pub fn mouse(&mut self, event: MouseEvent) -> Result<Vec<u8>, EngineError> {
        match event.action {
            MouseAction::WheelStep(direction) if !self.wants_mouse()? => self.wheel_key(direction),
            _ => mouse_report(&self.raw, &mut self.mouse_encoder, event),
        }
    }

    fn wheel_key(&self, direction: Direction) -> Result<Vec<u8>, EngineError> {
        let key = match direction {
            Direction::Up => input::Key::Up,
            Direction::Down => input::Key::Down,
            Direction::Left | Direction::Right => return Ok(vec![]),
        };
        if !self.is_on_alternate_screen()? || !self.is_on(GHOSTTY_MODE_MOUSE_ALTERNATE_SCROLL)? {
            return Ok(vec![]);
        }
        self.key(&KeyEvent {
            key,
            modifiers: Modifiers::default(),
            action: KeyAction::Press,
            text: Text::default(),
        })
    }

    pub fn focus(&self, focus: Focus) -> Result<Vec<u8>, EngineError> {
        if !self.is_on(GHOSTTY_MODE_FOCUS_EVENT)? {
            return Ok(vec![]);
        }
        encoded(RawInput::Focus(match focus {
            Focus::Gained => GHOSTTY_FOCUS_GAINED,
            Focus::Lost => GHOSTTY_FOCUS_LOST,
        }))
    }

    fn is_on(&self, mode: u16) -> Result<bool, EngineError> {
        let mut asked = RawMode { mode, value: 0 };
        GHOSTTY_TERMINAL_DATA_MODE.call(self.raw.as_ptr(), &mut asked)?;
        Ok(asked.value != 0)
    }
}

pub(super) fn mouse_encoder() -> Result<Owned<RawMouseEncoder>, EngineError> {
    let encoder = Owned::new(ghostty_mouse_encoder_free, |raw| {
        ghostty_mouse_encoder_new(None, raw)
    })?;
    GHOSTTY_MOUSE_ENCODER_OPT_TRACK_LAST_CELL.set(encoder.as_ptr(), 1)?;
    Ok(encoder)
}

fn mouse_report(
    terminal: &Owned<RawTerminal>,
    encoder: &mut Owned<RawMouseEncoder>,
    event: MouseEvent,
) -> Result<Vec<u8>, EngineError> {
    let (action, button) = match event.action {
        MouseAction::Press(button) => (GHOSTTY_MOUSE_ACTION_PRESS, Some(button_number(button))),
        MouseAction::Release(button) => (GHOSTTY_MOUSE_ACTION_RELEASE, Some(button_number(button))),
        MouseAction::Move { held } => (GHOSTTY_MOUSE_ACTION_MOTION, held.map(button_number)),
        MouseAction::WheelStep(direction) => {
            (GHOSTTY_MOUSE_ACTION_PRESS, Some(wheel_number(direction)))
        }
    };
    let mut raw = Owned::new(ghostty_mouse_event_free, |raw| {
        ghostty_mouse_event_new(None, raw)
    })?;
    check(ghostty_mouse_event_set_action(raw.as_mut(), action))?;
    if let Some(button) = button {
        check(ghostty_mouse_event_set_button(raw.as_mut(), button))?;
    }
    let modifiers = bits(event.modifiers);
    check(ghostty_mouse_event_set_mods(raw.as_mut(), modifiers))?;
    let middle_of_cell = RawMousePosition {
        x: f32::from(event.column) + 0.5,
        y: f32::from(event.row) + 0.5,
    };
    check(ghostty_mouse_event_set_position(
        raw.as_mut(),
        middle_of_cell,
    ))?;

    check(ghostty_mouse_encoder_set_from_terminal(
        encoder.as_mut(),
        terminal.as_ref(),
    ))?;
    let cells_as_pixels = RawMouseSize {
        size: size_of::<RawMouseSize>(),
        screen_width: GHOSTTY_TERMINAL_DATA_COLS.get(terminal.as_ptr())?.into(),
        screen_height: GHOSTTY_TERMINAL_DATA_ROWS.get(terminal.as_ptr())?.into(),
        cell_width: 1,
        cell_height: 1,
        ..RawMouseSize::default()
    };
    GHOSTTY_MOUSE_ENCODER_OPT_SIZE.set(encoder.as_ptr(), cells_as_pixels)?;
    let is_drag = matches!(event.action, MouseAction::Move { held: Some(_) });
    GHOSTTY_MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED.set(encoder.as_ptr(), is_drag.into())?;
    encoded(RawInput::Mouse {
        encoder,
        event: raw,
    })
}

fn encoded(mut input: RawInput<'_>) -> Result<Vec<u8>, EngineError> {
    let mut bytes = vec![];
    let (mut result, len) = encode(&mut input, &mut bytes);
    if result == GHOSTTY_OUT_OF_SPACE {
        bytes.resize(len, 0);
        (result, _) = encode(&mut input, &mut bytes);
    }
    check(result).map(|()| bytes)
}

fn encode(input: &mut RawInput<'_>, bytes: &mut [u8]) -> (c_int, usize) {
    let mut len = 0;
    let encode = CallWithBytes::Encode {
        input,
        bytes,
        len: &mut len,
    };
    (encode.call(), len)
}

fn key_event(action: c_int) -> Result<Owned<RawKeyEvent>, EngineError> {
    let mut event = Owned::new(ghostty_key_event_free, |raw| {
        ghostty_key_event_new(None, raw)
    })?;
    check(ghostty_key_event_set_action(event.as_mut(), action)).map(|()| event)
}

fn bits(modifiers: Modifiers) -> u16 {
    let held = [
        (modifiers.shift, GHOSTTY_MODS_SHIFT),
        (modifiers.ctrl, GHOSTTY_MODS_CTRL),
        (modifiers.alt, GHOSTTY_MODS_ALT),
        (modifiers.super_key, GHOSTTY_MODS_SUPER),
    ];
    let held = held.into_iter().filter(|(is_held, _)| *is_held);
    held.map(|(_, bit)| bit).sum()
}

fn button_number(button: MouseButton) -> c_int {
    match button {
        MouseButton::Left => GHOSTTY_MOUSE_BUTTON_LEFT,
        MouseButton::Middle => GHOSTTY_MOUSE_BUTTON_MIDDLE,
        MouseButton::Right => GHOSTTY_MOUSE_BUTTON_RIGHT,
    }
}

fn wheel_number(direction: Direction) -> c_int {
    match direction {
        Direction::Up => GHOSTTY_MOUSE_BUTTON_FOUR,
        Direction::Down => GHOSTTY_MOUSE_BUTTON_FIVE,
        Direction::Left => GHOSTTY_MOUSE_BUTTON_SIX,
        Direction::Right => GHOSTTY_MOUSE_BUTTON_SEVEN,
    }
}

fn key_number(key: input::Key) -> c_int {
    match key {
        input::Key::Character(_) => GHOSTTY_KEY_UNIDENTIFIED,
        input::Key::Enter => GHOSTTY_KEY_ENTER,
        input::Key::Tab => GHOSTTY_KEY_TAB,
        input::Key::Backspace => GHOSTTY_KEY_BACKSPACE,
        input::Key::Escape => GHOSTTY_KEY_ESCAPE,
        input::Key::Up => GHOSTTY_KEY_ARROW_UP,
        input::Key::Down => GHOSTTY_KEY_ARROW_DOWN,
        input::Key::Left => GHOSTTY_KEY_ARROW_LEFT,
        input::Key::Right => GHOSTTY_KEY_ARROW_RIGHT,
        input::Key::Home => GHOSTTY_KEY_HOME,
        input::Key::End => GHOSTTY_KEY_END,
        input::Key::PageUp => GHOSTTY_KEY_PAGE_UP,
        input::Key::PageDown => GHOSTTY_KEY_PAGE_DOWN,
        input::Key::Insert => GHOSTTY_KEY_INSERT,
        input::Key::Delete => GHOSTTY_KEY_DELETE,
        input::Key::F1 => GHOSTTY_KEY_F1,
        input::Key::F2 => GHOSTTY_KEY_F2,
        input::Key::F3 => GHOSTTY_KEY_F3,
        input::Key::F4 => GHOSTTY_KEY_F4,
        input::Key::F5 => GHOSTTY_KEY_F5,
        input::Key::F6 => GHOSTTY_KEY_F6,
        input::Key::F7 => GHOSTTY_KEY_F7,
        input::Key::F8 => GHOSTTY_KEY_F8,
        input::Key::F9 => GHOSTTY_KEY_F9,
        input::Key::F10 => GHOSTTY_KEY_F10,
        input::Key::F11 => GHOSTTY_KEY_F11,
        input::Key::F12 => GHOSTTY_KEY_F12,
    }
}
