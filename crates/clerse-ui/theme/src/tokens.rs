//! Design tokens (dark mode only). Colours are `0xRRGGBB`, or `0xRRGGBBAA` for the `_A` ones;
//! lengths are design px.

use gpui::{FontWeight, Hsla, Rems, rems};

/// `0xRRGGBB`.
pub fn color(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

/// `0xRRGGBBAA`.
pub fn color_a(hex: u32) -> Hsla {
    gpui::rgba(hex).into()
}

/// Design px to rems. Every size in UI code goes through this, so that the canvas can zoom by
/// overriding the rem size. `px()` is only for hairlines.
pub fn u(design_px: f32) -> Rems {
    rems(design_px / 16.0)
}

/// The clay round the canvas, and the popouts that grow from it.
pub const FRAME: u32 = 0x2F221E;
/// The frame as painted: the canvas, its dots and the windows that slide under it show through.
pub const FRAME_A: u32 = 0x2F221E80;
pub const CANVAS: u32 = 0x161211;
pub const CANVAS_DOT: u32 = 0x24201F;
/// Of a fresh dot on the stroke's centre line; weaker and older dots are fainter.
pub const STREAM_ALPHA: f32 = 0.9;
/// A faded dot is the size of a grid dot, a fresh one on the centre line is the largest.
pub const STREAM_DOT_MIN: f32 = 2.6;
pub const STREAM_DOT_MAX: f32 = 7.0;
pub const WINDOW: u32 = 0x221E1D;
pub const WINDOW_RAISED: u32 = 0x2C2725;
pub const SECTION_FILL_A: u32 = 0xA880740B;
pub const SECTION_BOX_A: u32 = 0x2F221E38;
pub const SECTION_LINE: u32 = 0x6B554C;
pub const SECTION_TITLE: u32 = 0xD9C2B4;
/// The box of an unselected chat.
pub const SECTION_BOX_DIM_A: u32 = 0x2F221E50;
/// A chat that stands alone in its section, and the same when it is not selected.
pub const SECTION_ALONE_A: u32 = 0x2F221E42;
pub const SECTION_ALONE_LINE: u32 = 0x6A4538;
pub const SECTION_ALONE_DIM_A: u32 = 0x2F221E1F;
pub const SECTION_DOT_IDLE: u32 = 0x5A5450;
pub const SECTION_DOT_WAITING: u32 = 0xD8A657;
pub const GUTTER_BAR: u32 = 0x7A655B;
pub const LANDING_FILL_A: u32 = 0xE0705A12;
pub const LANDING_LINE_A: u32 = 0xE0705ABF;
pub const LANDING_LINE_W: f32 = 2.;
pub const LANDING_RADIUS: f32 = 12.;
/// A shade off its chat's [`WINDOW`].
pub const BRANCH_WINDOW: u32 = 0x221D1C;
pub const MENU_APP: u32 = 0x151110;
pub const MENU_CARD: u32 = 0x1D1918;
/// [`MENU_CARD`] as a veil over [`MENU_APP`]: while the Hub fades it does not hide the canvas a
/// second time.
pub const MENU_CARD_OVER_APP_A: u32 = 0xFFFFFF09;

pub const BRICK: u32 = 0xB4473A;
pub const CREAM: u32 = 0xF1E3C8;

pub const TEXT: u32 = 0xF0EAE1;
pub const TEXT_SECONDARY: u32 = 0xACA69F;
pub const TEXT_HINT: u32 = 0x7B7570;
pub const TEXT_PLACEHOLDER: u32 = 0x908983;
pub const NOTE_PLACEHOLDER: u32 = 0x706A66;
/// Dimmer than [`TEXT_HINT`].
pub const TEXT_FAINT: u32 = 0x5A5450;

/// The selected window's tab; the cursor row in the menu.
pub const ACCENT: u32 = 0x8A4A3B;
/// Selected tab, marked rows, keyboard focus.
pub const ACCENT_OUTLINE: u32 = 0xB0614C;
/// What waits for the user.
pub const ACCENT_TEXT: u32 = 0xE0A08C;
/// The agent mark on the cursor row.
pub const AGENT_MARK_ON_ACCENT: u32 = 0xF5EFE6;

pub const SUCCESS: u32 = 0x8DB592;
pub const DANGER: u32 = 0xDA8A7E;

pub const VIEWER_SURFACE: u32 = VIEW_CODE;
pub const VIEWER_LINK_WIDTH: f32 = 2.0;
pub const VIEWER_LINK_DOT: f32 = 7.0;
pub const VIEWER_LINK_RADIUS: f32 = 80.0;
/// The line to a branch.
pub const LINE_BRANCH: u32 = 0x8C4A3E;
pub const LINE_BRANCH_SELECTED: u32 = 0xB4473A;
pub const LINE_BRANCH_RADIUS: f32 = 14.;

pub const WINDOW_HAIRLINE: u32 = 0x3B3634;
pub const DIFF_NUM_W: f32 = 40.0;
pub const DIFF_CODE_PAD: f32 = 10.0;
pub const DIFF_WIN_W: f32 = 720.0;
/// Over the side of a diff row that has no line.
pub const DIFF_NIL_STRIPE: u32 = 0xFFFFFF06;
pub const DIFF_ADDED_BG: u32 = 0x1F2A21;

pub const RAIL_GROUP: u32 = 0x3B2E29;
pub const RAIL_BUTTON: u32 = 0x3D302B;
pub const RAIL_SELECTED: u32 = 0x544640;
pub const FRAME_DIVIDER: u32 = 0x443631;
/// A lighter orange than [`ACCENT`]; never a selection.
pub const PRIMARY_WARM: u32 = 0x9C5040;
pub const BADGE_TEXT: u32 = 0xF0EAE1;
pub const NEW_HOVER: u32 = 0x9A5545;
pub const NEW_PRESS: u32 = 0x7F4132;
pub const PILL_ROW_WAITING_CURSOR: u32 = 0xC9553F;
pub const TOOL_OK: u32 = 0x9DB38C;
pub const RAISED_CARD: u32 = 0x2A2523;
pub const PILL: u32 = 0x2D2826;
/// The full composer while you type in it.
pub const PILL_FOCUS: u32 = 0x302B29;
pub const COMPOSER_EMPTY_SHADOW_A: u32 = 0x00000059;
pub const DROP_OVERLAY_BG_A: u32 = 0x201F1EDB;
pub const DROP_OVERLAY_TEXT: u32 = 0xE9C9BC;
pub const CTX_MSG: u32 = 0xD08A6E;
pub const CTX_TOOLS: u32 = 0x8FA7BC;
pub const CTX_SKILLS: u32 = 0xB5C98E;
pub const CTX_PROMPT: u32 = 0xE3C27D;
pub const CTX_MEMORY: u32 = 0xC79BC0;
pub const CTX_MCP: u32 = 0x7FB8A8;
pub const CTX_AGENTS: u32 = 0xA9A7A2;
pub const CTX_PANEL_W: f32 = 340.;
pub const CTX_PANEL_BG: u32 = CHOICE_MENU;
pub const CTX_PANEL_SHADOW_A: u32 = 0x00000080;
pub const CTX_PANEL_BORDER: u32 = CONTROL_BORDER;
pub const CTX_TRACK: u32 = WINDOW;
/// The auto-compact reserve.
pub const CTX_HATCH: u32 = 0x4A4542;
pub const CTX_SWATCH_BORDER: u32 = 0x45423F;
pub const SEND_HOVER: u32 = 0xC6523F;
pub const CONTROL_FILL: u32 = 0x35302E;
pub const CONTROL_BORDER: u32 = 0x35302E;
pub const KEYCAP_BORDER: u32 = 0x3B3634;
pub const SEGMENT_TRACK: u32 = 0x24201F;
pub const SEGMENT_SELECTED: u32 = 0x393532;
pub const SPLASH_BG: u32 = 0x141313;
/// The context meter: its width, height, a bar and the step from one to the next, what is always
/// lit of what is known, the bars' colour, and the grey of what a branch began with (at least so
/// wide).
pub const METER_W: f32 = 46.;
pub const METER_H: f32 = 11.;
pub const METER_BAR: f32 = 3.;
pub const METER_STEP: f32 = 5.2;
pub const METER_TRACK: u32 = 0x45403D;
pub const METER_BASE: u32 = 0x8D8A85;
pub const METER_BASE_MIN: f32 = 2.;
pub const TAG_FILL: u32 = 0x3B3634;
pub const MODE_INSERT_TEXT: u32 = 0xF7EEEA;
pub const MODE_REQUEST: u32 = 0xD7754F;
pub const MODE_REQUEST_TEXT: u32 = 0x201C1B;
/// The live and the stopped pill, over a tab.
pub const PILL_DARK_A: u32 = 0x00000033;
pub const PILL_LIVE_TEXT: u32 = 0xF5EFE6;
pub const PILL_STOPPED_TEXT: u32 = 0xD4CDC4;
/// What waits for the user: brighter than [`ACCENT`]. With motion off the frame is solid `WAITING`;
/// otherwise its border pulses between the two below.
pub const WAITING: u32 = 0xC27A4E;
pub const WAIT_PULSE_HI: u32 = 0xD45A46;
pub const WAIT_PULSE_LO: u32 = 0x5E2C25;
pub const FOLD_TAB: f32 = 32.0;
/// A folded chat is its head on a strip of its body this tall.
pub const FOLD_STRIP: f32 = 32.0;
pub const FOLD_RADIUS: f32 = 10.0;
pub const FOLD_SHADOW_A: u32 = 0x00000066;
pub const FOLD_SHADOW_Y: f32 = 6.;
pub const FOLD_SHADOW_BLUR: f32 = 16.;
/// Its tab plus restore and close.
pub const MIN_VIEW_W: f32 = 240.;

/// A streaming chat keeps following its end while the view is within this many px of it.
pub const FOLLOW_SLACK: f32 = 40.;
pub const PILL_WAITING_RING_A: u32 = 0x2A1A1280;
pub const PILL_FAILED_A: u32 = 0x1E060461;
pub const PILL_FAILED_TEXT: u32 = 0xFFC2B5;
pub const PILL_FAILED_DOT: u32 = 0xFF7B66;
pub const TITLE_SELECTION_A: u32 = 0xF1E3C859;
pub const CHECKBOX_FILL: u32 = 0xE1DBD2;
pub const CHECKBOX_BORDER: u32 = 0x4D4744;
pub const TOGGLE_ON: u32 = 0xDCD6CD;
pub const SLIDER_TRACK: u32 = 0x35302E;
pub const MINIMAP_TILE: u32 = 0x35302E;
pub const MINIMAP_TILE_ACTIVE: u32 = 0x918A84;
pub const MINIMAP_VIEWPORT: u32 = 0xA39C95;

pub const ROW_DIVIDER: u32 = 0x24201F;
pub const STATUS_RULE: u32 = 0x2F2A28;

pub const TAB_META_ON_ACCENT: u32 = 0xD1B4AB;
pub const TAB_TIME_ON_ACCENT: u32 = 0xEBD3CB;
/// What a high tab keeps right of its label for its slope.
pub const WINDOW_TAB_TAIL: f32 = 84.;

pub const TEXT_PROSE: u32 = 0xDED8CF;
pub const DIFF_REMOVED_BG: u32 = 0x2F2221;

pub const MINIMAP_TILE_IN_VIEW: u32 = 0x514B48;
pub const RAISED_BUTTON_FILL: u32 = 0x3C3735;

pub const ATTACH_OPEN: u32 = 0x403B39;
pub const WINDOW_SHADOW_A: u32 = 0x00000073;
pub const BODY_SHADOW_Y: f32 = 10.;
/// CSS blur radius: twice the Gaussian's sigma.
pub const BODY_SHADOW_BLUR: f32 = 28.;
pub const EXPANDED_SHADOW_A: u32 = 0x0000008C;
pub const FOCUS_PILL: u32 = 0x453833;
pub const FOCUS_PILL_HOVER: u32 = 0x4F413B;
pub const SCRIM_A: u32 = 0x00000070;
pub const SCRIM_MENU_A: u32 = 0x0F0B_0AAD;
/// A sheet alone over the canvas, with no Hub behind.
pub const SCRIM_ONLY_A: u32 = 0x0F0B_0AA3;
/// Windows that recede in the focus stage.
pub const DIM_OPACITY: f32 = 0.55;
pub const COMPOSER_TAB_H: f32 = 24.;
/// A composer nobody can type in.
pub const COMPOSER_OFF_OPACITY: f32 = 0.5;
/// `CLAY_*`: a window of a chat that is not the selected one.
pub const DIFF_GAP_INK: u32 = 0x706A66;
pub const DIFF_GAP_BG: u32 = 0x201C1B;
pub const CLAY_INK: u32 = 0x8F8076;
pub const CLAY_HAIRLINE: u32 = 0x2F2824;
pub const CLAY_CONTROL: u32 = 0x57524E;
/// Everything but the focused window, in the focus stage.
pub const STAGE_OPACITY: f32 = 0.18;

/// Right of the canvas.
pub const FRAME_THICKNESS: f32 = 18.0;
/// Above and below the canvas.
pub const FRAME_TOP: f32 = 12.0;
pub const FRAME_RADIUS: f32 = 30.0;
pub const RAIL_WIDTH: f32 = 64.0;
pub const RAIL_GLYPH: f32 = 16.0;
pub const WINDOW_RADIUS: f32 = 12.0;
pub const WINDOW_BORDER: f32 = 2.0;
pub const DOT_GRID: f32 = 24.0;
pub const LINE_BRANCH_WIDTH: f32 = 2.;
pub const TAB_SELECTED: f32 = 50.0;
pub const TAB_WINDOW: f32 = 31.0;
pub const TAB_SELECTED_FILL: u32 = BRICK;
pub const TAB_UNSELECTED_FILL: u32 = 0x3A3533;
pub const TAB_AGE: u32 = 0xE3C9C1;
pub const TAB_AGE_OPACITY: f32 = 0.8;
pub const WIN_CTL_GLYPH: f32 = 13.0;
pub const WIN_CTL_PAD: f32 = 4.0;
pub const WIN_CTL_RADIUS: f32 = 5.0;
pub const WIN_CTL_HOVER: u32 = 0x2D2826;
/// A band that never scrolls, then the fade the messages scroll under.
pub const LIST_BAND: f32 = 14.0;
pub const LIST_FADE: f32 = 28.0;
pub const TILE_TAB: f32 = 26.0;
/// `SECTION_*`: a section's folder tab, its corners, its line and its title.
pub const SECTION_TAB: f32 = 32.0;
pub const SECTION_RADIUS: f32 = 22.0;
pub const SECTION_LINE_WIDTH: f32 = 1.5;
pub const TYPE_SECTION: f32 = 13.5;
pub const TAB_STACK: f32 = 34.0;
pub const STACK_STEP: f32 = 38.0;
/// Relative to the text size.
pub const PROSE_LINE: f32 = 1.58;
pub const TYPE_BUBBLE: f32 = 15.0;
pub const BUBBLE_LINE: f32 = 1.45;
pub const BUBBLE_PAD_X: f32 = 16.0;
pub const BUBBLE_PAD_Y: f32 = 10.0;
pub const BUBBLE_RADIUS: f32 = 18.0;
pub const BUBBLE_FILL: u32 = 0x2E2927;
/// `ATTEMPTS_*`: left of the bubble, centred on its first px, and the room the bubble leaves clear.
pub const ATTEMPTS_BESIDE_GAP: f32 = 6.0;
pub const ATTEMPTS_ALIGN_H: f32 = 44.0;
pub const ATTEMPTS_ROOM: f32 = 118.0;
pub const RMARK_ON: u32 = 0xC9A27E;
pub const RMARK_ON_FILL: u32 = 0x2A2624;
pub const RMARK_HOVER: u32 = 0x35302E;
pub const ATTACH_SIZE: f32 = 26.0;
pub const ATTACH_GAP: f32 = 4.0;

pub const TYPE_CRUMB: f32 = 15.0;
/// Drawn in Geist Bold, the heaviest bundled face.
pub const TYPE_WINDOW_TITLE: f32 = 18.5;
pub const TAB_PILL: f32 = 23.0;
pub const TAB_PILL_RADIUS: f32 = 12.0;
pub const TYPE_TAB_PILL: f32 = 12.0;
pub const TAB_PILL_DOT: f32 = 6.0;
pub const TAB_PILL_SMALL: f32 = 19.0;
pub const TYPE_TAB_PILL_SMALL: f32 = 11.0;
pub const TAB_PILL_DOT_SMALL: f32 = 5.0;
pub const ROW_PILL: f32 = 20.0;
pub const ROW_PILL_RADIUS: f32 = 5.0;
pub const TYPE_ROW_PILL: f32 = 11.5;
pub const TYPE_BODY: f32 = 14.0;
pub const TYPE_LABEL: f32 = 13.0;
pub const TYPE_META: f32 = 12.0;
pub const TYPE_MONO_SMALL: f32 = 12.0;
pub const TYPE_MENU_TITLE: f32 = 24.0;
pub const TYPE_TABLE_ROW: f32 = 14.0;

pub const TYPE_SMALL_WINDOW: f32 = 11.0;
pub const TYPE_MONO_CODE: f32 = 12.5;
pub const TYPE_CONTROL: f32 = 12.7;
pub const TYPE_CONTROL_LARGE: f32 = 14.0;
pub const TYPE_MODE_TAG: f32 = 12.0;
pub const MODE_TAG: f32 = 22.0;
pub const TYPE_KEYCAP: f32 = 11.0;

pub const TYPE_MONO_TINY: f32 = 10.5;
pub const TYPE_TOOL_LINE: f32 = 9.4;

/// Small windows use [`TYPE_TOOL_LINE`].
pub const TYPE_TOOL_ROW: f32 = 13.0;
/// The size the tool row's metrics are given at: `tool_row` scales them by its size.
pub const TOOL_ROW_TYPE: f32 = 13.0;
pub const TOOL_SPIN: f32 = 9.0;
pub const TOOL_SPIN_TRACK: u32 = 0x4C4643;
pub const TOOL_BAD: u32 = 0xE07A5F;
pub const TOOL_FAILED_TEXT: u32 = 0xE9B4A4;
pub const TOOL_SAID: u32 = 0xC4BDB5;
pub const TOOL_FOLD_HOVER: u32 = 0x3C3735;
pub const TOOL_WRENCH_W: f32 = 22.0;
pub const TOOL_WRENCH_H: f32 = 20.0;
pub const TOOL_WRENCH_GAP: f32 = 2.0;
pub const TOOL_WRENCH_HOVER: u32 = 0x2E2927;
/// The time and mark of minimised tools at their sentence's right end; the sentence keeps the
/// tail's width and `GAP` more clear.
pub const TOOL_TAIL_TYPE: f32 = 12.0;
pub const TOOL_TAIL_GAP: f32 = 9.0;
pub const TOOL_TAIL_MARK_W: f32 = 14.0;
pub const TOOL_TAIL_ROOM: f32 = 14.0;
pub const PLAN_NOTE_INLINE_GAP: f32 = 8.0;
pub const PLAN_NOTE_INLINE_PAD: f32 = 4.0;
pub const RMARK_GAP: f32 = 6.0;
pub const FAILED_ICON: u32 = 0xD9736A;
pub const FAILED_WORD: u32 = 0xE08A7E;
pub const FAILED_RETRY_LINE: u32 = 0x3B3634;
/// The row's first line, as tall as its Retry button, and the lines of a reason that goes on below.
pub const FAILED_LINE_H: f32 = 21.;
pub const FAILED_WHY_LINE: f32 = 16.25;
pub const FAILED_RETRY_HOVER: u32 = 0x2E2927;
pub const STOPPED_TEXT: u32 = 0xB3ADA5;
pub const PLAN_NOTE_LEAD: u32 = 0xCCC6BE;
pub const PERM_CARD_BG: u32 = 0x272221;
pub const PERM_CARD_LINE: u32 = 0x5A3A32;
pub const PERM_CARD_TEXT: u32 = 0xE5DFD6;
pub const PERM_CODE_BG: u32 = 0x00000040;
pub const PERM_MUTED: u32 = 0xB3ADA5;
pub const PERM_HOVER: u32 = 0x00000040;
pub const PERM_INDENT: f32 = 19.;
/// From the box of that line to the card.
pub const PERM_UNDER_TOOL: f32 = 2.;
pub const TYPE_PERM: f32 = 13.5;
pub const PERM_LINE: f32 = 1.45;
/// Puts the countdown on the title's baseline.
pub const PERM_TIME_DROP: f32 = 3.;
/// With less than this beside the time, the time goes under the title.
pub const PERM_TITLE_MIN: f32 = 150.;
pub const TYPE_PERM_CODE: f32 = 12.5;
pub const TYPE_PERM_KEY: f32 = 12.5;
pub const QUESTION_OPTION: u32 = 0xD4CEC5;
pub const PERM_DIFF_BG: u32 = 0x1C1817;
pub const PERM_DIFF_ADD: u32 = 0x8FBF7F;
pub const PERM_DIFF_DEL: u32 = 0xE07F72;
pub const PERM_DIFF_MORE: u32 = 0x706A66;
pub const PERM_DIFF_ADD_BG: u32 = 0x8FBF7F17;
pub const PERM_DIFF_DEL_BG: u32 = 0xE07F7217;
pub const TYPE_PERM_DIFF: f32 = 12.;
pub const TYPE_PERM_MORE: f32 = 11.5;
pub const PLAN_FLOAT_W: f32 = 300.;
pub const PLAN_FLOAT_BG: u32 = 0x292423F0;
pub const PLAN_FLOAT_LINE: u32 = 0x3A3533;
pub const PLAN_FLOAT_SHADOW: u32 = 0x00000059;
pub const PLAN_RING_TRACK: u32 = 0x403A38;
pub const PLAN_DONE: u32 = 0x8FBF7F;
pub const PLAN_MUTED: u32 = 0x908983;
pub const PLAN_BUTTON: u32 = 0x312C2A;
pub const PLAN_BUTTON_HOVER: u32 = 0x3C3735;
pub const TYPE_PLAN_HEAD: f32 = 12.5;
pub const TYPE_PLAN_STEP: f32 = 13.;
/// Kept free above the first message.
pub const PLAN_FLOAT_ROOM: f32 = 46.;

/// Small windows use [`TYPE_TOOL_LINE`].
pub const TYPE_TURN_TIME: f32 = 11.5;
/// What a finished turn's time adds to the distance to the next message.
pub const TURN_TIME_ROOM: f32 = 25.;
/// How far under its reply it starts.
pub const TURN_TIME_DROP: f32 = 10.;

pub const TYPE_MONO_DIFF: f32 = 11.0;
pub const TYPE_TAB_META: f32 = 11.0;
pub const TYPE_SETTING_DESC: f32 = 12.6;

pub const WEIGHT_REGULAR: FontWeight = FontWeight::NORMAL;
pub const WEIGHT_MEDIUM: FontWeight = FontWeight::MEDIUM;
pub const WEIGHT_SEMIBOLD: FontWeight = FontWeight::SEMIBOLD;
pub const WEIGHT_BOLD: FontWeight = FontWeight::BOLD;

pub fn ui_font() -> gpui::SharedString {
    crate::fonts::UI_FAMILY.into()
}

pub fn mono_font() -> gpui::SharedString {
    crate::fonts::MONO_FAMILY.into()
}

/// What the close or delete control of a chat or branch window takes of the tab row.
pub const WIN_CLOSE_SLOT: f32 = 26.;
pub const CRUMB_CARET: f32 = 10.;
/// How far the caret's box reaches back over the gap to the title.
pub const CRUMB_CARET_PULL: f32 = 6.;
pub const CRUMB_BRANCH: u32 = 0xA9BA9B;
pub const CRUMB_BRANCH_MAX_W: f32 = 170.;
pub const CRUMB_CARET_BOX: f32 = 18.;
pub const CRUMB_CARET_RADIUS: f32 = 6.;
pub const CRUMB_CARET_BG: u32 = 0x3D302B;
pub const CRUMB_CARET_LIT: u32 = 0xECEBE7;
pub const CRUMB_TITLE_HOVER: u32 = 0xFFFFFF;
pub const SWITCHER_MIN_W: f32 = 300.;
pub const SWITCHER_LINE: f32 = 18.;
pub const SWITCHER_DOT: f32 = 8.;
pub const SWITCHER_STATUS_W: f32 = 74.;
pub const SWITCHER_INK: u32 = 0xBBB4AD;
pub const SWITCHER_ROW_ON: u32 = 0x3D302B;
pub const SWITCHER_SHADOW_A: u32 = 0x00000059;
/// Below the canvas's top.
pub const SWITCHER_TOP: f32 = 46.;

pub const POPOUT_BG: u32 = 0x221E1D;
pub const POPOUT_LINE: u32 = 0x3B3634;
pub const POPOUT_LINE_FOCUS: u32 = 0x5C5652;
pub const POPOUT_LINE_W: f32 = 2.;
pub const RADIAL_BADGE: u32 = 0x3A3533;
pub const RADIAL_BADGE_TEXT: u32 = 0xCCC6BE;
/// The zone that opens a fan: its width and its gap from the window's edge.
pub const RADIAL_ZONE: f32 = 28.;
pub const RADIAL_ZONE_GAP: f32 = 6.;
pub const BTW_INPUT: u32 = 0x2C2725;
pub const BTW_INPUT_FOCUS: u32 = 0x302B29;
pub const BTW_BUTTON: u32 = 0x3C3735;
pub const BTW_PIN: u32 = 0xB4473A;
pub const BTW_PIN_TEXT: u32 = 0xF1E3C8;
pub const BTW_ANSWER: u32 = 0xDED8CF;
pub const BTW_NOTE: u32 = 0x908983;
/// Where the panel's bottom sits above the chat's.
pub const BTW_LIFT: f32 = 130.;
pub const HISTORY_ROW_HOVER: u32 = 0x2E2927;
pub const HISTORY_ROW_OPEN: u32 = 0x1D1918;
pub const HISTORY_ANSWER: u32 = 0xA8A19A;
pub const HISTORY_TAG: u32 = 0x7F8F72;
pub const HISTORY_TAG_TEXT: u32 = 0x1B1716;
pub const HISTORY_TAG_FONT: f32 = 11.5;
pub const HISTORY_ACTION_HOVER: u32 = 0x373230;
pub const TYPE_BTW_ACTION: f32 = 12.5;
pub const HISTORY_DELETE: u32 = 0xE0A08C;

pub const VIEW_TAB: u32 = 0x3A3533;
pub const VIEW_TAB_PICKED: u32 = 0x4A4542;
pub const VIEW_CODE: u32 = 0x1F1D1C;
pub const VIEW_LINK_ON: u32 = 0x8D8781;
pub const VIEWS_DOT_OPEN: u32 = 0xACA69F;
pub const VIEWS_DOT_IDLE: u32 = 0x5A5450;
pub const VIEWS_ROW_TEXT: f32 = 13.5;
pub const TYPE_CLOSE_X: f32 = 15.;
pub const LEFT_POPUP_X_HOVER: u32 = 0x2E2927;
pub const TYPE_LEFT_POPUP_TAG: f32 = 15.;
pub const TYPE_TOOL_PANEL: f32 = 12.5;
/// Narrower than this (canvas px) a View's diff stacks its rows.
pub const VIEW_DIFF_STACK_W: f32 = 480.;

pub const KEYCAP_SOFT: u32 = 0x302B29;
/// A gap in the app's dark, then the text colour.
pub const FOCUS_RING_GAP: u32 = 0x171312;
pub const CANVAS_ROW_MARK: u32 = 0xC2553F;
pub const TOAST_SHADOW_A: u32 = 0x00000066;
/// Above the Hub's bottom.
pub const TOAST_BOTTOM: f32 = 62.;
pub const TYPE_BRAND: f32 = 16.4;
pub const TYPE_SEARCH_HINT: f32 = 13.5;

pub const TYPE_TABLE_NAME: f32 = 13.8;
pub const TYPE_LIST_HEAD: f32 = 13.2;
pub const TYPE_EMPTY_SUB: f32 = 12.5;
pub const SEARCH_CARET: u32 = PILL_ROW_WAITING_CURSOR;
pub const CUT_OPACITY: f32 = 0.42;
/// Where stacked lines must keep the Hub's own distance; [`text`](crate::components::text) sets
/// 1.25.
pub const HUB_LINE_HEIGHT: f32 = 1.3;
pub const MARK_DOT: f32 = 5.;
pub const MARK_DOT_LEFT: f32 = 4.;

pub const SHEET_NAV_CURRENT_A: u32 = 0x8A4A3B38;
/// How far the canvas's keys sheet stands off the window's bottom.
pub const KEYS_CANVAS_BOTTOM: f32 = 34.;
pub const KEYS_SCRIM_A: u32 = 0x0F0B0A59;
pub const KEYS_SHADOW_A: u32 = 0x0000008C;
pub const TYPE_KEYCAP_LARGE: f32 = 12.0;

pub const PAGE_ROW_FOCUS_A: u32 = 0xFFFFFF0B;
pub const PAGE_ROW_RADIUS: f32 = 10.;
pub const CHOICE_MENU: u32 = 0x272221;
pub const CHOICE_SHADOW_A: u32 = 0x00000073;
pub const CHOICE_HOVER_A: u32 = 0xFFFFFF0F;
pub const CHOICE_MENU_W: f32 = 300.;
pub const CHOICE_MENU_TOP: f32 = 40.;
pub const RULE_ROW_H: f32 = 52.;
pub const TYPE_RULE_TOOL: f32 = 13.5;
pub const RULES_MAX_H: f32 = 208.;

pub const CLAUDE_BRAND: u32 = 0xD97757;
pub const USAGE_HEADER_H: f32 = 32.;
pub const USAGE_ROW_H: f32 = 44.;
pub const USAGE_BAR_W: f32 = 160.;
pub const USAGE_BAR_H: f32 = 6.;
pub const USAGE_BAR_RADIUS: f32 = 3.;
pub const USAGE_PCT_W: f32 = 36.;
pub const CODEX_FROM: u32 = 0x5B8CFF;
pub const CODEX_TO: u32 = 0xA57BFF;
pub const ANTIGRAVITY_BLUE: u32 = 0x4285F4;
pub const ANTIGRAVITY_GREEN: u32 = 0x34A853;
pub const ANTIGRAVITY_YELLOW: u32 = 0xFBBC05;
pub const ANTIGRAVITY_RED: u32 = 0xEA4335;

pub const AGENTS_PILL_MARK: f32 = 13.;
pub const AGENTS_PILL_GAP: f32 = 7.;
pub const AGENTS_PILL_PAD_X: f32 = 8.;
pub const AGENTS_PILL_PAD_Y: f32 = 3.;
pub const AGENTS_PILL_LEFT: f32 = 10.;

pub const COST_GRIDLINE_A: u32 = 0xFFFFFF0D;
pub const COST_TIP_BG: u32 = 0x272221;
pub const COST_TIP_BORDER: u32 = 0x373230;
pub const COST_TIP_SHADOW_A: u32 = 0x00000080;
pub const COST_TIP_SHADOW_NEAR_A: u32 = 0x0000004D;
pub const COST_ABOVE: u32 = 0xE6957A;
pub const COST_BELOW: u32 = 0x8FD3B6;
/// The other columns while the pointer is on one.
pub const COST_DIM_OPACITY: f32 = 0.55;
pub const TYPE_COST_BIG: f32 = 36.;
pub const TYPE_COST_TOK: f32 = 18.;
pub const TYPE_COST_TIP_TOTAL: f32 = 17.;
pub const TYPE_COST_SMALL: f32 = 11.5;
pub const TYPE_COST_SUB: f32 = 11.;
pub const TYPE_COST_YMAX: f32 = 10.5;
pub const COST_ICON: f32 = 14.;
pub const COST_PROV_BAR_H: f32 = 4.;
pub const COST_PLOT_H: f32 = 236.;
pub const COST_COLS_H: f32 = 210.;
pub const COST_COL_GAP: f32 = 4.;
pub const COST_BLOCK_MIN_H: f32 = 4.;
pub const COST_HALO_PAD: f32 = 3.;
pub const COST_HALO_RADIUS: f32 = 6.;
pub const COST_TIP_W: f32 = 256.;
pub const COST_TIP_GAP: f32 = 10.;
pub const COST_TIP_PCT_W: f32 = 34.;
pub const COST_ROW_H: f32 = 56.;
pub const COST_SEG_H: f32 = 26.;
pub const COST_COL_COST_W: f32 = 84.;
pub const COST_COL_NUM_W: f32 = 54.;

pub const WAIT_SHADOW_A: u32 = 0x00000099;
pub const WAIT_ROW_HOVER: u32 = 0x211D1C;
/// The body of the selected row; its header is [`ACCENT`].
pub const WAIT_ROW_OPEN: u32 = 0x201C1A;
pub const WAIT_PLACE_ON_ACCENT: u32 = 0xF3E1DA;
/// The selected row's clock, and the lit part of an edit or fetch line.
pub const WAIT_LIT: u32 = 0xF6D9CC;
pub const WAIT_MUTED: u32 = 0xB3ADA5;
/// The countdown: its bar, a clock under a minute, and the code box's operators.
pub const WAIT_COUNTDOWN: u32 = 0xE07A5F;
pub const WAIT_TRACK_A: u32 = 0x00000040;
pub const WAIT_REASON: u32 = 0xE5DFD6;
pub const WAIT_KBD: u32 = 0x45403D;
pub const WAIT_CODE: u32 = 0x191514;
pub const WAIT_COPY: u32 = 0x25201F;
pub const WAIT_COPY_HOVER: u32 = 0x2C2726;
/// Shell colours in the code box; a command word is [`CREAM`], a keyword [`ACCENT_TEXT`].
pub const WAIT_FLAG: u32 = 0xA9BA9B;
pub const WAIT_STRING: u32 = 0xD9A97A;
pub const WAIT_VAR: u32 = 0xC9A3C9;
pub const WAIT_COMMENT: u32 = 0x706A66;
pub const WAIT_REPLY_A: u32 = 0x00000047;
pub const WAIT_CAPTION: u32 = 0x87807B;
pub const WAIT_W: f32 = 800.;
pub const WAIT_TOP: f32 = 72.;
pub const WAIT_ROW_H: f32 = 48.;
pub const WAIT_CODE_LINE: f32 = 20.;
pub const TYPE_WAIT_REASON: f32 = 13.5;

pub const LEFT_POPUP_BG: u32 = 0x221E1D;
pub const LEFT_POPUP_SHADOW_A: u32 = 0x00000059;
/// Width, overlap with the chat, outer corners, concave joins, padding (top, right, bottom, left)
/// and the gap between rows.
pub const LEFT_POPUP_W: f32 = 300.;
pub const LEFT_POPUP_OVERLAP: f32 = 4.;
pub const LEFT_POPUP_RADIUS: f32 = 18.;
pub const LEFT_POPUP_JOIN: f32 = 20.;
pub const LEFT_POPUP_PAD: (f32, f32, f32, f32) = (12., 12., 12., 14.);
pub const LEFT_POPUP_GAP: f32 = 8.;

pub const FAN_BUTTON_FILL: u32 = 0x2C2725;
pub const FAN_BUTTON_LINE: u32 = 0x3B3634;
pub const FAN_BUTTON_HOVER: u32 = 0x373230;
pub const FAN_BUTTON_ON: u32 = 0x3C3735;
pub const FAN_BUTTON_ON_LINE: u32 = 0x5C5652;
pub const FAN_BUTTON_SHADOW_A: u32 = 0x00000059;
pub const FAN_BADGE_LINE: u32 = 0x161211;
/// The bump is a cap of a `FAN_BUMP_DISC` radius disc centred `FAN_BUMP_INSET` inside the window's
/// edge, with `FAN_BUMP_JOIN` concave joins; buttons sit on an arc of `FAN_RADIUS`; `FAN_HIT_R` is
/// the half disc that keeps it open.
pub const FAN_BUMP_DISC: f32 = 40.;
pub const FAN_BUMP_INSET: f32 = 10.;
pub const FAN_BUMP_JOIN: f32 = 10.;
pub const FAN_RADIUS: f32 = 74.;
pub const FAN_ANGLE_DEG: f32 = 42.;
/// With three buttons, and with four.
pub const FAN_ANGLE_3_DEG: f32 = 50.;
pub const FAN_ANGLE_4_DEG: f32 = 66.;
pub const FAN_BUTTON: f32 = 36.;
pub const FAN_BUTTON_LINE_W: f32 = 1.5;
pub const FAN_GLYPH: f32 = 17.;
pub const FAN_HIT_R: f32 = 108.;
pub const CHIP_THUMB: f32 = 18.;
pub const CHIP_THUMB_RADIUS: f32 = 4.;
pub const SENT_FILE_FILL: u32 = 0x373230;
pub const SENT_PICTURE: (f32, f32) = (220., 160.);
pub const SENT_PICTURE_RADIUS: f32 = 6.;
pub const TYPE_SENT_PICTURE: f32 = 11.;
/// The box's fill, which has the focus while the list is open, so that no seam shows.
pub const SUGGEST_BG: u32 = PILL_FOCUS;
pub const SUGGEST_ROW_ON: u32 = 0x3C3735;
pub const SUGGEST_TEXT: u32 = 0xCCC6BE;
/// Inset from the composer's right edge, least width, room kept free on the composer's left,
/// corners, joins, padding (top, right, bottom, left), a row's height, the gap between rows, how
/// many rows show, a row's corners and padding.
pub const SUGGEST_RIGHT: f32 = 34.;
/// The composer's `+` menu: its width, and how far it stands left of and above the button's corner.
pub const ATTACH_MENU_W: f32 = 213.;
pub const ATTACH_MENU_NUDGE: (f32, f32) = (-10., 6.);
pub const SUGGEST_MIN_W: f32 = 300.;
pub const SUGGEST_KEEP_LEFT: f32 = 110.;
pub const SUGGEST_RADIUS: f32 = 12.;
pub const SUGGEST_JOIN: f32 = 14.;
pub const SUGGEST_PAD: (f32, f32, f32, f32) = (6., 6., 4., 6.);
pub const SUGGEST_ROW_H: f32 = 29.;
/// The sixth row is cut.
pub const SUGGEST_LIST_MAX_H: f32 = 168.;
pub const SUGGEST_ROW_GAP: f32 = 1.;
pub const SUGGEST_MAX_ROWS: usize = 6;
pub const SUGGEST_ROW_RADIUS: f32 = 6.;
pub const SUGGEST_ROW_PAD: (f32, f32) = (5., 9.);
/// Padding (vertical, horizontal), text size, line height.
pub const SUGGEST_MSG_PAD: (f32, f32) = (7., 10.);
pub const SUGGEST_MSG_SIZE: f32 = 13.;
pub const SUGGEST_MSG_LINE: f32 = 19.5;
pub const SUGGEST_CLOSE_MS: u64 = crate::motion::SUGGEST_OUT.ms;

pub const ATTEMPTS_TEXT: u32 = 0x908983;
pub const ATTEMPTS_HOVER: u32 = 0x2E2927;
pub const UNSENT_TEXT: u32 = 0x908983;
pub const UNSENT_LINE: u32 = 0x3B3634;

pub const WARN_AMBER: u32 = 0xE3A857;
pub const WARN_AMBER_HOVER: u32 = 0xF2C27E;
pub const WARN_ON_AMBER: u32 = 0x3A2410;

pub const BRANCH_CHIP_FILL_A: u32 = 0x00000038;
pub const BRANCH_CHIP_HOVER_A: u32 = 0x00000061;
pub const BRANCH_CHIP_ICON: u32 = 0xEFE3D7;
/// The message a branch point jumped to, lit for a moment.
pub const MESSAGE_FLASH: u32 = 0x403B39;
/// The message j / k picked.
pub const MESSAGE_MARK: u32 = TEXT_HINT;
pub const ATTEMPTS_H: f32 = 26.;
pub const ATTEMPTS_ARROW: f32 = 22.;
pub const ATTEMPTS_COUNT_W: f32 = 26.;
pub const ATTEMPTS_DISABLED_OPACITY: f32 = 0.35;

pub const MSG_ACTION_TEXT: u32 = 0x908983;
pub const MSG_ACTION_HOVER: u32 = 0x2E2927;
pub const MSG_ACTION: f32 = 26.;
pub const MSG_ACTION_GAP: f32 = 2.;
pub const MSG_ACTION_ICON: f32 = 14.;
pub const MSG_ACTIONS_DROP: f32 = 2.;
/// Over a tool line that follows reply text: the reply's action row does not sit on it.
pub const TOOL_AFTER_REPLY_ROOM: f32 = 14.;
pub const MSG_ACTIONS_HIDE_MS: u64 = 260;
/// For the buttons and the attempts pill, on top of the gap between messages.
pub const MSG_BUBBLE_MB: f32 = 12.;
pub use crate::motion::MSG_COPIED_MS;
pub const MSG_EDIT_MAX_W: f32 = 560.;
pub const MSG_EDIT_NOTE_SIZE: f32 = 12.;
pub const MSG_EDIT_BUTTON_SIZE: f32 = 13.;
pub const MSG_EDIT_BUTTON_HOVER: u32 = 0x3C3735;
pub const MSG_EDIT_SAVE: u32 = CREAM;
pub const MSG_EDIT_SAVE_HOVER: u32 = 0xFFF3DC;
pub const MSG_EDIT_SAVE_TEXT: u32 = 0x201C1B;

/// The quiet look, and approvals off.
pub const MODE_PILL_BG: u32 = 0x292423;
pub const MODE_PILL_TEXT: u32 = 0xACA69F;
pub const MODE_PILL_HOVER: u32 = 0x322D2B;
pub const MODE_PILL_OFF_HOVER: u32 = 0xC6523F;
pub const MODE_PILL_H: f32 = 22.;
pub const MODE_PILL_PAD: f32 = 9.;
pub const MODE_PILL_DOT: f32 = 6.;
pub const MODE_PILL_GAP: f32 = 6.;

pub const IMAGE_CHECK_A: u32 = 0x1F1B1A;
pub const IMAGE_CHECK_B: u32 = 0x1C1817;
pub const IMAGE_CHECK_CELL: f32 = 8.;
pub const IMAGE_SHADOW_A: u32 = 0x00000066;
pub const IMAGE_BAR_TEXT: u32 = 0x908983;
pub const IMAGE_BAR_BTN: u32 = 0x2E2927;
pub const IMAGE_BAR_BTN_HOVER: u32 = 0x3C3735;

pub const SYN_COMMENT: u32 = 0x706A66;
pub const SYN_STRING: u32 = 0xB5C98E;
pub const SYN_KEYWORD: u32 = 0xE0A08C;
pub const SYN_TYPE: u32 = 0xE3C27D;
pub const SYN_MACRO: u32 = 0xD99A73;
pub const SYN_NUMBER: u32 = 0xD7A65F;
pub const SYN_ATTR: u32 = 0x8FA7BC;
pub const SYN_HEADING: u32 = 0xE0A08C;
pub const SYN_PROMPT: u32 = 0x8FA7BC;
pub const SYN_OK: u32 = 0x9DB38C;
pub const CODE_SIZE: f32 = 12.;
pub const CODE_LINE: f32 = 1.6;
pub const CODE_PAD_X: f32 = 16.;
pub const CODE_NUM_W: f32 = 26.;
pub const CODE_GAP: f32 = 14.;
pub const CODE_TEXT: u32 = 0xCCC6BE;
pub const CODE_NUM: u32 = 0x5C5653;
pub const DIFF_BADGE_BG: u32 = 0x8FBF7F24;
pub const BLANK_BG: u32 = 0x1C1817;
pub const BLANK_MIN_H: f32 = 200.;

pub const ABOUT_SIZE: f32 = 12.5;
pub const ABOUT_LINE: f32 = 1.45;
pub const ABOUT_NOTE_SIZE: f32 = 11.;
pub const ABOUT_PAD_TOP: f32 = 9.;
pub const ABOUT_PAD_X: f32 = 20.;
pub const ABOUT_FIELD_BG: u32 = 0x2D2826;
pub const ABOUT_FIELD_ROWS: f32 = 2.;
/// The most rows before it scrolls: the messages are not pushed off the window.
pub const ABOUT_FIELD_MAX_ROWS: f32 = 6.;

pub const AGENT_DOT_LIVE: u32 = 0xC4553F;

pub const CURSOR_TEXT: u32 = 0xF5EFE6;
pub const SHEET_SHADOW_A: u32 = 0x00000080;
pub const SHEET_SIDE: u32 = 0x1A1615;
pub const SHEET_BORDER: u32 = 0x312C2A;
pub const SHEET_CARD_BORDER: u32 = 0x2F2A28;

pub const VIEWS_WIN_BORDER: u32 = 0x3B3634;
pub const VIEWS_WIN_BORDER_W: f32 = 2.;
pub const VIEWS_WIN_BG: u32 = 0x131110;
pub const VIEWS_WIN_RADIUS: f32 = 12.;
pub const VIEWS_WIN_BTN: f32 = 22.;
pub const VIEWS_WIN_BTN_FG: u32 = 0xA9A7A2;
pub const VIEWS_WIN_BTN_HOVER_BG: u32 = 0x2B2A29;
pub const VIEWS_WIN_LABEL: u32 = 0xF1E3C8;
pub const TYPE_VIEWS_WIN_LABEL: f32 = 13.;
/// What the tab leaves on its right for the three buttons.
pub const VIEWS_WIN_TAB_KEEP: f32 = 92.;
/// A stack's row of tabs: resting tabs are lower and darker than the shown one.
pub const STACK_TAB_H: f32 = 23.;
pub const STACK_TAB_FILL: u32 = 0x262422;
pub const STACK_TAB_TEXT: u32 = 0x8D8A85;
pub const STACK_TAB_HOVER_FILL: u32 = 0x2F2C2A;
pub const STACK_TAB_HOVER_TEXT: u32 = 0xC9C7C2;
pub const STACK_TAB_DIM_FILL: u32 = 0x2F221E;
pub const STACK_TAB_DIM_TEXT: u32 = 0x8F8076;
pub const TYPE_STACK_TAB: f32 = 12.5;
pub const STACK_TAB_MIN: f32 = 88.;
pub const STACK_TAB_MAX: f32 = 190.;
pub const STACK_TAB_SHOWN_MAX: f32 = 200.;
/// The room right of a tab, which its tail takes: resting, and shown.
pub const STACK_TAB_ROOM: f32 = 11.;
pub const STACK_TAB_SHOWN_ROOM: f32 = 30.;
/// On the shown tab, and its scale on a resting one.
pub const STACK_TAIL: f32 = 31.;
pub const STACK_TAIL_REST: f32 = 0.7;
/// To drag the whole place by.
pub const STACK_ROW_FREE: f32 = 22.;
pub const STACK_X: f32 = 18.;
pub const STACK_X_HOVER_BG: u32 = 0x45403D;
pub const SIDE_MARK: f32 = 15.;
pub const SIDE_MARK_EYE: f32 = 8.;
pub const SIDE_MARK_EYE_RADIUS: f32 = 2.5;
pub const TYPE_SIDE_MARK: f32 = 10.5;
pub const SIDE_DONE_SHOWN: u32 = 0xA9C9A4;
pub const SIDE_DONE: u32 = 0x8FB98A;
pub const SIDE_STOPPED: u32 = 0x8D8A85;
/// What is stuck, asks or failed, as text.
pub const SIDE_HOT_TEXT: u32 = 0xE8A48F;
pub const SIDE_CHIP_BG: u32 = 0x262524;
pub const SIDE_CHIP_ON: u32 = 0x38322F;
pub const SIDE_CHIP_TEXT: u32 = 0xA9A7A2;
pub const SIDE_CHIP_EYE: f32 = 7.;
pub const SIDE_CHIP_EYE_RADIUS: f32 = 2.;
pub const SIDE_CHIP_EYE_REST: u32 = 0x6F6C68;
pub const SIDE_NOTE: u32 = 0xA5A29D;
pub const SIDE_ROW_HOVER: u32 = 0x2B2A29;
pub const SIDE_ROW_ON: u32 = 0x1C1A19;
pub const TYPE_SIDE_FACTS: f32 = 12.5;
pub const SIDE_FACTS_LINE: u32 = 0x3B302B;
pub const SIDE_STEP_TODO: u32 = 0x7B7570;
pub const SIDE_STEP_TODO_DOT: u32 = 0x5A5754;
pub const SIDE_STEP_DOING: u32 = 0xF0EAE1;
pub const SIDE_STEP_DOING_DOT: u32 = 0xE0A08C;
/// A minimised window's symbol: from the section's right edge and above its top, the gap between
/// two, its fill in a selected section and in another.
pub const SYMBOL: f32 = 24.;
pub const SYMBOL_RIGHT: f32 = 14.;
pub const SYMBOL_ABOVE: f32 = 5.;
pub const SYMBOL_GAP: f32 = 7.;
pub const SYMBOL_FILL: u32 = 0xD9CDB8;
pub const SYMBOL_FILL_DIM: u32 = 0x8C8375;
pub const SYMBOL_INK: u32 = 0x2A201D;
/// Its two rings: how far each reaches out.
pub const SYMBOL_RING_IN: f32 = 2.;
pub const SYMBOL_RING_OUT: f32 = 3.5;
pub const SYMBOL_RING_BG: u32 = 0x171514;
pub const SYMBOL_TIP_ABOVE: f32 = 8.;
pub const TYPE_SYMBOL_TIP: f32 = 12.5;
pub const VIEW_CARD_OWN_TAB: u32 = 0x5A3029;
pub const VIEW_CARD_OWN_TEXT: u32 = 0xF1E3C8;
pub const VIEW_CARD_OWNER: u32 = 0x78766F;
pub const VIEW_CARD_OWN_OWNER: u32 = 0xC9A79A;
pub const TYPE_VIEW_CARD_OWNER: f32 = 11.;
pub const SEND_QUIET: u32 = 0x3A3836;
pub const SEND_QUIET_INK: u32 = 0xC9C7C2;
/// A window lit after a jump to it: a branch's fill, ring and body ring; a View card's fill, its
/// line and the ring behind that.
pub const FLASH_FILL: u32 = 0xB4473A29;
pub const FLASH_RING: u32 = 0xB4473A4D;
pub const FLASH_BODY_RING: u32 = 0xB4473A80;
pub const FLASH_CARD: u32 = 0xB4473A4D;
pub const FLASH_CARD_LINE: u32 = 0xD0604F;
pub const FLASH_CARD_RING: u32 = 0xB4473A47;
/// What the pointer carries: its size and opacity in the hand.
pub const HELD_SCALE: f32 = 0.55;
pub const HELD_OPACITY: f32 = 0.9;
/// Its size when it has gone into a symbol.
pub const HELD_GONE_SCALE: f32 = 0.2;
/// A miniature as it leaves the message it grows out of; that message, or a held tab, meanwhile.
pub const PULL_OPACITY: f32 = 0.25;
pub const PULLED_OPACITY: f32 = 0.45;
/// Where a miniature is held, from its corner.
pub const PULL_GRAB: (f32, f32) = (90., 14.);
pub const TAB_GRAB: (f32, f32) = (70., TILE_TAB - 12.);
pub const SCROLL_THUMB_A: u32 = 0xECEBE766;
pub const SCROLL_THUMB_HOVER_A: u32 = 0xECEBE7A6;
pub const SCROLL_TRACK_W: f32 = 14.;
pub const SCROLL_THUMB_W: f32 = 3.;
pub const SCROLL_THUMB_HOVER_W: f32 = 5.;
pub const SCROLL_GAP: f32 = 2.;
pub const SCROLL_INSET: f32 = 8.;
pub const SCROLL_THUMB_MIN: f32 = 24.;
pub const THIN_THUMB_W: f32 = 6.;
pub const THIN_THUMB_A: u32 = 0xECEBE74D;
pub const SCROLL_TRACK_MIN: f32 = 20.;
pub const SCROLL_PAGE_FRAC: f32 = 0.9;
pub const LIST_THUMB_W: f32 = 5.;
pub const LIST_THUMB_INSET: f32 = 2.;
pub const LIST_THUMB_A: u32 = 0xECEBE742;

pub const VIEW_CARD_TAB: u32 = 0x262422;
pub const VIEW_CARD_TAB_TEXT: u32 = 0x8D8A85;
pub const VIEW_CARD_TAB_H: f32 = 28.;
/// The room right of the tab for the card's buttons.
pub const VIEW_CARD_KEEP: f32 = 85.;
/// The tab with its tail in a narrow card: a short name still shows.
pub const VIEW_CARD_TAB_MIN: f32 = 109.;
pub const VIEW_CARD_BTN: f32 = 26.;
pub const VIEW_CHAIN_ON: u32 = 0xD9A592;
pub const VIEW_CHAIN_OFF: u32 = 0x706A66;
pub const VIEWS_WIN_TAB_PAD_R: f32 = 44.;
pub const VIEWS_WIN_MENU_W: f32 = 230.;
pub const NAME_FIELD_FILL: u32 = 0x171514;
pub const NAME_FIELD_RING: u32 = 0xA9A7A2;
pub const TYPE_NAME_FIELD: f32 = 12.5;
pub const DIFF_CARD_ADD_A: u32 = 0x62966829;
pub const DIFF_CARD_DEL_A: u32 = 0xBE544229;
pub const DIFF_DEL_FADE: f32 = 0.2;
pub const DIFF_CODE_PAD_R: f32 = 12.;
pub const DIFF_HEAD_GAP: f32 = 10.;
pub const TYPE_DIFF_GAP: f32 = 11.5;
pub const DIFF_BANNER_BG: u32 = 0x282322;
pub const DIFF_BANNER_BAD_A: u32 = 0xE07F721A;
pub const DIFF_BANNER_BAD_INK: u32 = 0xE9B1A8;
/// In ems.
pub const MONO_ADVANCE: f32 = 0.6;
pub const OUTPUT_PAD_X: f32 = 14.;
pub const OUTPUT_PAD_Y: f32 = 16.;
pub const SHELL_PAD_X: f32 = 20.;
pub const SHELL_PAD_Y: f32 = 12.;
pub const SHELL_SURFACE: u32 = 0x121110;
pub const SHELL_TEXT: u32 = 0xC9C7C2;
pub const SHELL_COMMAND: u32 = 0xC9C7C2;
pub const SHELL_ROW_H: f32 = 24.;
pub const SHELL_LIST_LINE: f32 = 17.;
pub const RUN_CLOCK_W: f32 = 64.;
/// Within this of its end the output follows what is written.
pub const SHELL_FOLLOW_SLACK: f32 = 8.;
pub const QUIET_BUTTON_HOVER: u32 = 0x3A3633;
pub const TO_END_BG: u32 = 0x2E2927;
pub const TO_END_SHADOW_A: u32 = 0x00000066;
pub const SHELL_NEWS: u32 = 0x8D8A85;
pub const SHELL_TELL: u32 = 0xE0A08C;
pub const QUESTION_SHEET_W: f32 = 440.;
pub const CODE_PAD_Y: f32 = 12.;
pub const BLANK_DROP_BG: u32 = 0x25211F;
/// Of a left popup whose parts pad themselves.
pub const LEFT_POPUP_BARE: (f32, f32, f32, f32) = (0., 0., 0., 0.);
pub const TOOLS_ROW_HOVER: u32 = 0x292423;
pub const TOOLS_ROW_PICKED: u32 = 0x2E2927;
pub const BTW_BUTTON_HOVER: u32 = 0x47423F;
pub const HISTORY_TAG_HOVER: u32 = 0x8C9D7D;
pub const BTW_EYE: f32 = 9.;
pub const BTW_EYE_RADIUS: f32 = 2.5;
pub const TYPE_TOOL_PANEL_TARGET: f32 = 12.;

#[cfg(test)]
mod tests;
