use clerse_term::{Key, Modifiers, MouseButton};
use gpui::Keystroke;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ForCard {
    CopyOrInterrupt,
    Copy,
    Paste,
    PageUp,
    PageDown,
}

pub(super) fn for_card(typed: &Keystroke) -> Option<ForCard> {
    let held = typed.modifiers;
    let ctrl = held.control && !held.alt && !held.platform;
    let only_shift = held == gpui::Modifiers::shift();
    match typed.key.as_str() {
        "c" if ctrl && held.shift => Some(ForCard::Copy),
        "c" if ctrl => Some(ForCard::CopyOrInterrupt),
        "v" if ctrl => Some(ForCard::Paste),
        "pageup" if only_shift => Some(ForCard::PageUp),
        "pagedown" if only_shift => Some(ForCard::PageDown),
        _ => None,
    }
}

pub(super) fn key(typed: &Keystroke) -> Option<Key> {
    Some(match typed.key.as_str() {
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "escape" => Key::Escape,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "insert" => Key::Insert,
        "delete" => Key::Delete,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        "space" => Key::Character(' '),
        name => Key::Character(character(typed, name)?),
    })
}

fn character(typed: &Keystroke, name: &str) -> Option<char> {
    let held = typed.modifiers;
    let is_text = !(held.control || held.alt || held.platform);
    let written = typed.key_char.as_deref().filter(|_| is_text);
    let character = written.and_then(only_char).or_else(|| only_char(name))?;
    character.to_lowercase().next()
}

fn only_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

pub(super) fn modifiers(held: gpui::Modifiers) -> Modifiers {
    Modifiers {
        shift: held.shift,
        ctrl: held.control,
        alt: held.alt,
        super_key: held.platform,
    }
}

pub(super) fn mouse_button(button: gpui::MouseButton) -> Option<MouseButton> {
    match button {
        gpui::MouseButton::Left => Some(MouseButton::Left),
        gpui::MouseButton::Middle => Some(MouseButton::Middle),
        gpui::MouseButton::Right => Some(MouseButton::Right),
        gpui::MouseButton::Navigate(_) => None,
    }
}
