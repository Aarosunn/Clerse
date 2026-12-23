//! The app shell: the `Workbench` entity (the gpui view that owns the scene and turns input into
//! camera moves and selection changes; ADR 0004 "UI layers", layer 3), the key bindings and
//! actions, the daemon socket client, route and UI-only state, chrome, switcher and stats.

pub mod allocs;
pub mod chrome;
pub mod client;
pub mod gpu;
pub mod memory;
pub mod picker;
pub mod prefs;
pub mod rename;
pub mod route;
pub mod signals;
pub mod stats;
pub mod switcher;
pub mod ui_map;
pub mod ui_state;
pub mod unsent;
pub mod workbench;

use gpui::{App, KeyBinding, actions};

use crate::chat::input;
use crate::chat::note_editor as note;

pub use workbench::Workbench;

actions!(
    canvas,
    [
        SelectNext,
        SelectPrev,
        FocusComposer,
        FocusCanvas,
        PanLeft,
        PanRight,
        PanUp,
        PanDown,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ToggleMinimap,
        ToggleAttachment,
        PinFile,
        ToggleFocus,
        Park,
        OpenModelPicker,
        OpenAttachMenu,
        OpenContextPanel,
        PasteAttach,
        EditAbout,
    ]
);

/// Key context of the workbench while a popover is open: no canvas key
/// fires; the view's key handler feeds `ui_state::popover_key`.
pub const POPOVER: &str = "Popover";

/// Key context of the workbench root.
pub const CONTEXT: &str = "Canvas";

/// The same while a request has the keys: Enter and `i` come to the view's key handler, which knows
/// a held key from a press.
pub const ASKED_CONTEXT: &str = "Canvas Asked";

/// Canvas keys. Letters live in "Canvas && !TextInput", so they never fire while the
/// composer's input has focus: typed text reaches the input through the IME path instead.
pub fn bind_keys(cx: &mut App) {
    let canvas = Some("Canvas && !TextInput");
    let write = Some("Canvas && !TextInput && !Asked");
    let text = Some(input::CONTEXT);
    let note = Some(note::NOTE_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("j", SelectNext, canvas),
        KeyBinding::new("k", SelectPrev, canvas),
        KeyBinding::new("enter", FocusComposer, write),
        KeyBinding::new("i", FocusComposer, write),
        KeyBinding::new("h", PanLeft, canvas),
        KeyBinding::new("l", PanRight, canvas),
        KeyBinding::new("left", PanLeft, canvas),
        KeyBinding::new("right", PanRight, canvas),
        KeyBinding::new("up", PanUp, canvas),
        KeyBinding::new("down", PanDown, canvas),
        KeyBinding::new("+", ZoomIn, canvas),
        KeyBinding::new("shift-=", ZoomIn, canvas),
        KeyBinding::new("=", ZoomIn, canvas),
        KeyBinding::new("-", ZoomOut, canvas),
        KeyBinding::new("0", ZoomReset, canvas),
        KeyBinding::new("m", ToggleMinimap, canvas),
        KeyBinding::new("o", ToggleAttachment, canvas),
        KeyBinding::new("shift-p", PinFile, canvas),
        KeyBinding::new("z", ToggleFocus, canvas),
        KeyBinding::new("p", Park, canvas),
        // Chords, so they work while typing too.
        KeyBinding::new("ctrl-m", OpenModelPicker, Some(CONTEXT)),
        KeyBinding::new("ctrl-u", OpenAttachMenu, Some(CONTEXT)),
        // The context panel (g = gauge) and the ask / plan pill (l).
        KeyBinding::new("ctrl-g", OpenContextPanel, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", PasteAttach, Some(CONTEXT)),
        KeyBinding::new("escape", FocusCanvas, Some(CONTEXT)),
        KeyBinding::new("enter", input::Submit, text),
        KeyBinding::new("backspace", input::Backspace, text),
        KeyBinding::new("left", input::Left, text),
        KeyBinding::new("right", input::Right, text),
        KeyBinding::new("home", input::Home, text),
        KeyBinding::new("end", input::End, text),
        // Up / down move the caret in a text box; a one-line input and a composer's first / last
        // row step through sent messages instead (never the canvas pan, which lives in
        // "Canvas && !TextInput").
        KeyBinding::new("up", input::Up, text),
        KeyBinding::new("down", input::Down, text),
        // The note editor's own keys (its context adds to "TextInput"); the deeper context
        // wins over the canvas chords, so ctrl-v pastes text there and in the composer (which attaches
        // an image when the clipboard holds no text).
        KeyBinding::new("delete", note::Delete, note),
        KeyBinding::new("shift-left", note::SelectLeft, note),
        KeyBinding::new("shift-right", note::SelectRight, note),
        KeyBinding::new("shift-up", note::SelectUp, note),
        KeyBinding::new("shift-down", note::SelectDown, note),
        KeyBinding::new("shift-home", note::SelectHome, note),
        KeyBinding::new("shift-end", note::SelectEnd, note),
        KeyBinding::new("ctrl-a", note::SelectAll, note),
        KeyBinding::new("ctrl-c", note::Copy, note),
        KeyBinding::new("ctrl-x", note::Cut, note),
        KeyBinding::new("ctrl-v", note::Paste, note),
        KeyBinding::new("ctrl-z", note::Undo, note),
        KeyBinding::new("ctrl-shift-z", note::Redo, note),
        KeyBinding::new("ctrl-y", note::Redo, note),
        // A field (a chat's description): Shift+Enter is its newline, Esc drops the edit (the
        // deeper context beats the canvas's Esc).
        KeyBinding::new("shift-enter", note::NewLine, note),
        KeyBinding::new("escape", note::Cancel, Some(note::FIELD_CONTEXT)),
        // Enter on the focused description row edits it (the deeper context beats the canvas's).
        KeyBinding::new("enter", EditAbout, Some(crate::chat::window::ABOUT_CONTEXT)),
    ]);
}
