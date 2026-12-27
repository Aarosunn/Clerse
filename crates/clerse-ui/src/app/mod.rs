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

pub const POPOVER: &str = "Popover";

pub const CONTEXT: &str = "Canvas";

pub const ASKED_CONTEXT: &str = "Canvas Asked";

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
        KeyBinding::new("ctrl-m", OpenModelPicker, Some(CONTEXT)),
        KeyBinding::new("ctrl-u", OpenAttachMenu, Some(CONTEXT)),
        KeyBinding::new("ctrl-g", OpenContextPanel, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", PasteAttach, Some(CONTEXT)),
        KeyBinding::new("escape", FocusCanvas, Some(CONTEXT)),
        KeyBinding::new("enter", input::Submit, text),
        KeyBinding::new("backspace", input::Backspace, text),
        KeyBinding::new("left", input::Left, text),
        KeyBinding::new("right", input::Right, text),
        KeyBinding::new("home", input::Home, text),
        KeyBinding::new("end", input::End, text),
        KeyBinding::new("up", input::Up, text),
        KeyBinding::new("down", input::Down, text),
        // gpui: a binding in the deeper key context wins (`keymap.rs`, `bindings_for_input`).
        KeyBinding::new("delete", note::Delete, note),
        KeyBinding::new("shift-left", note::SelectLeft, note),
        KeyBinding::new("shift-right", note::SelectRight, note),
        KeyBinding::new("shift-up", note::SelectUp, note),
        KeyBinding::new("shift-down", note::SelectDown, note),
        KeyBinding::new("shift-home", note::SelectHome, note),
        KeyBinding::new("shift-end", note::SelectEnd, note),
        KeyBinding::new("ctrl-home", note::TextStart, note),
        KeyBinding::new("ctrl-end", note::TextEnd, note),
        KeyBinding::new("ctrl-shift-home", note::SelectTextStart, note),
        KeyBinding::new("ctrl-shift-end", note::SelectTextEnd, note),
        KeyBinding::new("ctrl-a", note::SelectAll, note),
        KeyBinding::new("ctrl-c", note::Copy, note),
        KeyBinding::new("ctrl-x", note::Cut, note),
        KeyBinding::new("ctrl-v", note::Paste, note),
        KeyBinding::new("ctrl-z", note::Undo, note),
        KeyBinding::new("ctrl-shift-z", note::Redo, note),
        KeyBinding::new("ctrl-y", note::Redo, note),
        KeyBinding::new("ctrl-shift-m", note::SwitchMath, note),
        KeyBinding::new("shift-enter", note::NewLine, note),
        KeyBinding::new("escape", note::Cancel, Some(note::FIELD_CONTEXT)),
        KeyBinding::new("enter", EditAbout, Some(crate::chat::window::ABOUT_CONTEXT)),
    ]);
}
