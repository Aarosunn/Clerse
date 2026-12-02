//! gpui views: draw a `Scene` with `clerse-theme` components and turn input into camera moves
//! and selection changes (ADR 0004 "UI layers", layer 3). Protocol knowledge stays in the model; `live` only
//! moves its calls over the socket.

pub mod camera;
pub mod canvas;
pub mod chrome;
pub mod fit;
pub mod input;
pub mod items;
pub mod live;
pub mod menu;
pub mod queue;
pub mod reader;
pub mod stats;
pub mod stream;
pub mod switcher;
pub mod window;
pub mod workbench;

use gpui::{App, KeyBinding, actions};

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
        TogglePlanMode,
        PasteAttach,
    ]
);

/// Key context of the workbench (and the fixture Reader) while a popover is open: no canvas key
/// fires; the view's key handler feeds `ui_state::popover_key`.
pub const POPOVER: &str = "Popover";

/// Key context of the workbench root.
pub const CONTEXT: &str = "Canvas";

/// Canvas keys (SPEC §7.3). Letters live in "Canvas && !TextInput", so they never fire while the
/// composer's input has focus: typed text reaches the input through the IME path instead.
pub fn bind_keys(cx: &mut App) {
    let canvas = Some("Canvas && !TextInput");
    let text = Some(input::CONTEXT);
    cx.bind_keys([
        KeyBinding::new("j", SelectNext, canvas),
        KeyBinding::new("k", SelectPrev, canvas),
        KeyBinding::new("enter", FocusComposer, canvas),
        KeyBinding::new("i", FocusComposer, canvas),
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
        // Chords, so they work while typing too (SPEC §7.3).
        KeyBinding::new("ctrl-m", OpenModelPicker, Some(CONTEXT)),
        KeyBinding::new("ctrl-u", OpenAttachMenu, Some(CONTEXT)),
        KeyBinding::new("ctrl-m", OpenModelPicker, Some(reader::CONTEXT)),
        KeyBinding::new("ctrl-u", OpenAttachMenu, Some(reader::CONTEXT)),
        // The context panel (g = gauge) and the ask / plan pill (l).
        KeyBinding::new("ctrl-g", OpenContextPanel, Some(CONTEXT)),
        KeyBinding::new("ctrl-l", TogglePlanMode, Some(CONTEXT)),
        KeyBinding::new("ctrl-g", OpenContextPanel, Some(reader::CONTEXT)),
        KeyBinding::new("ctrl-l", TogglePlanMode, Some(reader::CONTEXT)),
        KeyBinding::new("ctrl-v", PasteAttach, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", PasteAttach, Some(reader::CONTEXT)),
        KeyBinding::new("escape", FocusCanvas, Some(CONTEXT)),
        KeyBinding::new("enter", input::Submit, text),
        KeyBinding::new("backspace", input::Backspace, text),
        KeyBinding::new("left", input::Left, text),
        KeyBinding::new("right", input::Right, text),
        KeyBinding::new("home", input::Home, text),
        KeyBinding::new("end", input::End, text),
        // The input is one line: up / down step through sent messages (never the canvas pan,
        // which lives in "Canvas && !TextInput").
        KeyBinding::new("up", input::Up, text),
        KeyBinding::new("down", input::Down, text),
    ]);
}
