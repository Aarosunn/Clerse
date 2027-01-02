//! Design tokens (dark mode only). Colours are `0xRRGGBB`, or `0xRRGGBBAA` for the `_A` ones;
//! lengths are design px.

use gpui::{FontWeight, Hsla, Rems, rems};

pub fn color(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

pub fn color_a(hex: u32) -> Hsla {
    gpui::rgba(hex).into()
}

pub fn u(design_px: f32) -> Rems {
    rems(design_px / 16.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grey {
    pub claude: u32,
    pub codex: u32,
    pub antigravity: u32,
}

impl Grey {
    const fn new(claude: u32, codex: u32, antigravity: u32) -> Self {
        Self {
            claude,
            codex,
            antigravity,
        }
    }

    const fn with_claude(self, claude: u32) -> Self {
        Self { claude, ..self }
    }
}

impl From<u32> for Grey {
    fn from(same: u32) -> Self {
        Self::new(same, same, same)
    }
}

pub const CHAT_WINDOW: Grey = Grey::new(WINDOW, 0x1F1F23, 0x1E2023);
pub const CHAT_LINE: Grey = Grey::new(WINDOW_HAIRLINE, 0x36363B, 0x34373B);
pub const CHAT_BOX: Grey = Grey::new(PILL, 0x292A2E, 0x282A2E);
pub const CHAT_RAISED: Grey = CHAT_BOX.with_claude(WINDOW_RAISED);
pub const CHAT_CONTROL: Grey = Grey::new(CONTROL_FILL, 0x34353B, 0x32363B);
pub const CHAT_LIFTED: Grey = Grey::new(0x3C3735, 0x3B3C42, 0x393C42);
pub const CHAT_METER: Grey = Grey::new(METER_TRACK, 0x404148, 0x3D4148);
pub const CHAT_PILL: Grey = Grey::new(MODE_PILL_BG, 0x252529, 0x232529);
pub const CHAT_PILL_HOVER: Grey = Grey::new(MODE_PILL_HOVER, 0x2C2D31, 0x2B2D31);
pub const CHAT_RULE: Grey = CHAT_WINDOW.with_claude(ROW_DIVIDER);

pub const FRAME: u32 = 0x2F221E;
pub const FRAME_A: u32 = 0x2F221E80;
pub const CANVAS: u32 = 0x161211;
pub const CANVAS_DOT: u32 = 0x24201F;
pub const STREAM_ALPHA: f32 = 0.9;
pub const STREAM_DOT_MIN: f32 = 2.6;
pub const STREAM_DOT_MAX: f32 = 7.0;
pub const WINDOW: u32 = 0x221E1D;
pub const WINDOW_RAISED: u32 = 0x2C2725;
pub const SECTION_FILL_A: u32 = 0xA880740B;
pub const SECTION_BOX_A: u32 = 0x2F221E38;
pub const SECTION_LINE: u32 = 0x6B554C;
pub const SECTION_LINE_WAITING: u32 = 0x8F3D33;
pub const SECTION_TITLE: u32 = 0xD9C2B4;
pub const SECTION_BOX_DIM_A: u32 = 0x2F221E50;
pub const SECTION_DOT_IDLE: u32 = 0x5A5450;
pub const SECTION_DOT_WAITING: u32 = 0xD8A657;
pub const GUTTER_BAR: u32 = 0x7A655B;
pub const LANDING_FILL_A: u32 = 0xE0705A12;
pub const LANDING_LINE_A: u32 = 0xE0705ABF;
pub const LANDING_LINE_W: f32 = 2.;
pub const LANDING_RADIUS: f32 = 12.;
pub const BRANCH_WINDOW: Grey = CHAT_WINDOW.with_claude(0x221D1C);
pub const MENU_APP: u32 = 0x151110;
pub const MENU_CARD: u32 = 0x1D1918;
pub const MENU_CARD_OVER_APP_A: u32 = 0xFFFFFF09;

pub const BRICK: u32 = 0xB4473A;
pub const CREAM: u32 = 0xF1E3C8;

pub const TEXT: u32 = 0xF0EAE1;
pub const TEXT_SECONDARY: u32 = 0xACA69F;
pub const TEXT_HINT: u32 = 0x7B7570;
pub const TEXT_PLACEHOLDER: u32 = 0x908983;
pub const NOTE_PLACEHOLDER: u32 = 0x706A66;
pub const TEXT_FAINT: u32 = 0x5A5450;

pub const ACCENT: u32 = 0x8A4A3B;
pub const ACCENT_OUTLINE: u32 = 0xB0614C;
pub const ACCENT_TEXT: u32 = 0xE0A08C;
pub const AGENT_MARK_ON_ACCENT: u32 = 0xF5EFE6;

pub const SUCCESS: u32 = 0x8DB592;
pub const DANGER: u32 = 0xDA8A7E;

pub const VIEWER_SURFACE: u32 = VIEW_CODE;

pub const WINDOW_HAIRLINE: u32 = 0x3B3634;
pub const DIFF_NUM_W: f32 = 40.0;
pub const DIFF_CODE_PAD: f32 = 10.0;
pub const DIFF_NIL_STRIPE: u32 = 0xFFFFFF06;

pub const RAIL_GROUP: u32 = 0x3B2E29;
pub const RAIL_BUTTON: u32 = 0x3D302B;
pub const RAIL_SELECTED: u32 = 0x544640;
pub const FRAME_DIVIDER: u32 = 0x443631;
pub const PRIMARY_WARM: u32 = 0x9C5040;
pub const BADGE_TEXT: u32 = 0xF0EAE1;
pub const NEW_HOVER: u32 = 0x9A5545;
pub const NEW_PRESS: u32 = 0x7F4132;
pub const PILL_ROW_WAITING_CURSOR: u32 = 0xC9553F;
pub const TOOL_OK: u32 = 0x9DB38C;
pub const RAISED_CARD: Grey = CHAT_BOX.with_claude(0x2A2523);
pub const RAISED_CARD_OPEN: Grey = CHAT_PILL_HOVER.with_claude(WINDOW_RAISED);
pub const PILL: u32 = 0x2D2826;
pub const PILL_FOCUS: Grey = CHAT_BOX.with_claude(0x302B29);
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
pub const CTX_PANEL_BG: Grey = CHAT_PILL.with_claude(CHOICE_MENU);
pub const CTX_PANEL_SHADOW_A: u32 = 0x00000080;
pub const CTX_PANEL_BORDER: Grey = MENU_LINE;
pub const CTX_TRACK: Grey = CHAT_WINDOW;
pub const LATER_FIELD: Grey = CHAT_BOX.with_claude(0x221E1C);
pub const LATER_FIELD_LINE: Grey = CHAT_LIFTED;
pub const LATER_FIELD_FOCUS: Grey = CTX_HATCH.with_claude(0x5A524D);
pub const LATER_OVER: u32 = 0x5E5753;
pub const CTX_HATCH: Grey = CHECKBOX_BORDER.with_claude(0x4A4542);
pub const CTX_SWATCH_BORDER: Grey = CHAT_METER.with_claude(0x45423F);
pub const SEND_HOVER: u32 = 0xC6523F;
pub const CONTROL_FILL: u32 = 0x35302E;
pub const BUTTON_OFF_OPACITY: f32 = 0.5;
pub const CONTROL_BORDER: u32 = 0x35302E;
pub const MENU_LINE: Grey = CHAT_CONTROL.with_claude(CONTROL_BORDER);
pub const KEYCAP_BORDER: u32 = 0x3B3634;
pub const SEGMENT_TRACK: u32 = 0x24201F;
pub const SEGMENT_SELECTED: u32 = 0x393532;
pub const FORMULA_UNREAD: Grey = CHAT_CONTROL.with_claude(SEGMENT_SELECTED);
pub const TALK_VIEW_ON: Grey = CHAT_CONTROL.with_claude(SEGMENT_SELECTED);
pub const SPLASH_BG: u32 = 0x141313;
pub const METER_W: f32 = 46.;
pub const METER_H: f32 = 11.;
pub const METER_BAR: f32 = 3.;
pub const METER_STEP: f32 = 5.2;
pub const METER_TRACK: u32 = 0x45403D;
pub const METER_BASE: u32 = 0x8D8A85;
pub const METER_BASE_MIN: f32 = 2.;
pub const METER_MARK: f32 = 1.5;
pub const METER_MARK_OVER: f32 = 2.;
pub const TAG_FILL: u32 = 0x3B3634;
pub const MODE_INSERT_TEXT: u32 = 0xF7EEEA;
pub const MODE_REQUEST: u32 = 0xD7754F;
pub const MODE_REQUEST_TEXT: u32 = 0x201C1B;
pub const PILL_DARK_A: u32 = 0x00000033;
pub const PILL_LIVE_TEXT: u32 = 0xF5EFE6;
pub const PILL_STOPPED_TEXT: u32 = 0xD4CDC4;
pub const WAITING: u32 = 0xC27A4E;
pub const WAIT_PULSE_HI: u32 = 0xA8483B;
pub const WAIT_PULSE_LO: u32 = 0x5E2C25;
pub const FOLD_TAB: f32 = 32.0;
pub const FOLD_STRIP: f32 = 32.0;
pub const FOLD_RADIUS: f32 = 10.0;
pub const FOLD_SHADOW_A: u32 = 0x00000066;
pub const FOLD_SHADOW_Y: f32 = 6.;
pub const FOLD_SHADOW_BLUR: f32 = 16.;

pub const FOLLOW_SLACK: f32 = 40.;
pub const PILL_WAITING_RING_A: u32 = 0x2A1A1280;
pub const PILL_FAILED_A: u32 = 0x1E060461;
pub const PILL_FAILED_TEXT: u32 = 0xFFC2B5;
pub const PILL_FAILED_DOT: u32 = 0xFF7B66;
pub const TITLE_SELECTION_A: u32 = 0xF1E3C859;
pub const CHECKBOX_FILL: u32 = 0xE1DBD2;
pub const CHECKBOX_BORDER: Grey = Grey::new(0x4D4744, 0x474850, 0x444950);
pub const QUOTE_LINE: Grey = Grey::new(TEXT_FAINT, 0x53555E, 0x50565E);
pub const SLIDER_TRACK: u32 = 0x35302E;
pub const MINIMAP_TILE_ACTIVE: u32 = 0x918A84;
pub const MINIMAP_VIEWPORT: u32 = 0xA39C95;

pub const FAR_REPO: u32 = 0x8A847E;
pub const FAR_EDGE: u32 = 0xA88A7E;
pub const TYPE_FAR_NUMBER: f32 = 26.0;
pub const TYPE_FAR_NAME: f32 = 14.0;

pub const ROW_DIVIDER: u32 = 0x24201F;
pub const STATUS_RULE: u32 = 0x2F2A28;

pub const TAB_META_ON_ACCENT: u32 = 0xD1B4AB;
pub const TAB_TIME_ON_ACCENT: u32 = 0xEBD3CB;
pub const WINDOW_TAB_TAIL: f32 = 84.;

pub const TEXT_PROSE: u32 = 0xDED8CF;

pub const MINIMAP_TILE_IN_VIEW: u32 = 0x514B48;
pub const RAISED_BUTTON_FILL: Grey = CHAT_LIFTED;

pub const ATTACH_OPEN: u32 = 0x403B39;
pub const WINDOW_SHADOW_A: u32 = 0x00000073;
pub const BODY_SHADOW_Y: f32 = 10.;
pub const BODY_SHADOW_BLUR: f32 = 28.;
pub const EXPANDED_SHADOW_A: u32 = 0x0000008C;
pub const FOCUS_PILL: u32 = 0x453833;
pub const FOCUS_PILL_HOVER: u32 = 0x4F413B;
pub const SCRIM_A: u32 = 0x00000070;
pub const SCRIM_MENU_A: u32 = 0x0F0B_0AAD;
pub const SCRIM_ONLY_A: u32 = 0x0F0B_0AA3;
pub const DIM_OPACITY: f32 = 0.55;
pub const COMPOSER_TAB_H: f32 = 24.;
pub const TYPE_WAITS: f32 = 13.;
pub const TYPE_WAITS_SMALL: f32 = 12.5;
pub const WAITS_WHO_HOVER: u32 = 0xFFFFFF;
pub const COMPOSER_OFF_OPACITY: f32 = 0.5;
pub const DIFF_GAP_INK: u32 = 0x706A66;
pub const DIFF_GAP_BG: u32 = 0x201C1B;
pub const CLAY_INK: u32 = 0x8F8076;
pub const CLAY_HAIRLINE: Grey = CHAT_LINE.with_claude(0x2F2824);
pub const CLAY_CONTROL: u32 = 0x57524E;
pub const STAGE_OPACITY: f32 = 0.18;

pub const FRAME_THICKNESS: f32 = 18.0;
pub const FRAME_TOP: f32 = 12.0;
pub const FRAME_RADIUS: f32 = 30.0;
pub const RAIL_WIDTH: f32 = 64.0;
pub const RAIL_GLYPH: f32 = 16.0;
pub const WINDOW_RADIUS: f32 = 12.0;
pub const WINDOW_BORDER: f32 = 2.0;
pub const DOT_GRID: f32 = 24.0;
pub const TAB_SELECTED: f32 = 50.0;
pub const TAB_WINDOW: f32 = 31.0;
pub const TAB_UNSELECTED_FILL: u32 = 0x3A3533;
pub const TAB_AGE: u32 = 0xE3C9C1;
pub const TAB_AGE_OPACITY: f32 = 0.8;
pub const WIN_CTL_GLYPH: f32 = 13.0;
pub const WIN_CTL_PAD: f32 = 4.0;
pub const WIN_CTL_RADIUS: f32 = 5.0;
pub const WIN_CTL_HOVER: Grey = CHAT_BOX;
pub const LIST_BAND: f32 = 14.0;
pub const LIST_FADE: f32 = 28.0;
pub const TILE_TAB: f32 = 26.0;
pub const SECTION_TAB: f32 = 32.0;
pub const SECTION_RADIUS: f32 = 22.0;
pub const SECTION_LINE_WIDTH: f32 = 1.5;
pub const OUTLINE_PAD: f32 = 14.0;
pub const OUTLINE_JOIN: f32 = 18.0;
pub const OUTLINE_FAN_RADIUS: f32 = 70.0;
pub const TYPE_SECTION: f32 = 13.5;
pub const PROSE_LINE: f32 = 1.58;
pub const TYPE_BUBBLE: f32 = 15.0;
pub const BUBBLE_LINE: f32 = 1.45;
pub const BUBBLE_PAD_X: f32 = 16.0;
pub const BUBBLE_PAD_Y: f32 = 10.0;
pub const BUBBLE_RADIUS: f32 = 18.0;
pub const BUBBLE_FILL: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const BUBBLE_TAB_RADIUS: f32 = 9.;
pub const ATTEMPTS_BESIDE_GAP: f32 = 6.0;
pub const ATTEMPTS_ALIGN_H: f32 = 44.0;
pub const ATTEMPTS_ROOM: f32 = 118.0;
pub const RMARK_ON: u32 = 0xC9A27E;
pub const RMARK_ON_FILL: Grey = CHAT_BOX.with_claude(0x2A2624);
pub const RMARK_HOVER: Grey = CHAT_CONTROL;

pub const TYPE_CRUMB: f32 = 15.0;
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

pub const TYPE_TOOL_ROW: f32 = 13.0;
pub const TOOL_ROW_TYPE: f32 = 13.0;
pub const TOOL_SPIN: f32 = 9.0;
pub const TOOL_SPIN_TRACK: Grey = CHECKBOX_BORDER.with_claude(0x4C4643);
pub const TOOL_BAD: u32 = 0xE07A5F;
pub const TOOL_FAILED_TEXT: u32 = 0xE9B4A4;
pub const TOOL_SAID: u32 = 0xC4BDB5;
pub const TOOL_FOLD_HOVER: Grey = CHAT_LIFTED;
pub const TYPE_COMMAND_SAYS: f32 = 14.;
pub const TYPE_COMMAND_STEP: f32 = 12.5;
pub const TYPE_COMMAND_NOTE: f32 = 12.;
pub const COMMAND_STEP_LINE: f32 = 1.7;
pub const COMMAND_STEPS_BG: Grey = FIGURE_PANEL.with_claude(SHEET_SIDE);
pub const COMMAND_STEPS_IN: f32 = 22.;
pub const TOOL_WRENCH_W: f32 = 22.0;
pub const TOOL_WRENCH_H: f32 = 20.0;
pub const TOOL_WRENCH_GAP: f32 = 2.0;
pub const TOOL_WRENCH_HOVER: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const TOOL_TAIL_TYPE: f32 = 12.0;
pub const TOOL_TAIL_GAP: f32 = 9.0;
pub const TOOL_TAIL_MARK_W: f32 = 14.0;
pub const TOOL_CHECK: f32 = 0.85;
pub const TOOL_CROSS: f32 = 1.0;
pub const TOOL_SQUARE: f32 = 0.83;
pub const TOOL_SQUARE_DROP: f32 = 0.1;
pub const TOOL_TAIL_ROOM: f32 = 14.0;
pub const PLAN_NOTE_HOVER: Grey = CHAT_LIFTED.with_claude(ATTACH_OPEN);
pub const PLAN_NOTE_INLINE_GAP: f32 = 8.0;
pub const PLAN_NOTE_INLINE_PAD: f32 = 4.0;
pub const RMARK_GAP: f32 = 6.0;
pub const FAILED_ICON: u32 = 0xD9736A;
pub const FAILED_WORD: u32 = 0xE08A7E;
pub const FAILED_RETRY_LINE: Grey = CHAT_LINE;
pub const FAILED_LINE_H: f32 = 21.;
pub const FAILED_WHY_LINE: f32 = 16.25;
pub const FAILED_RETRY_HOVER: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const STOPPED_TEXT: u32 = 0xB3ADA5;
pub const PLAN_NOTE_LEAD: u32 = 0xCCC6BE;
pub const PERM_CARD_BG: Grey = CHAT_PILL.with_claude(0x272221);
pub const PERM_CARD_LINE: Grey = CHAT_LINE.with_claude(0x5A3A32);
pub const PERM_CARD_TEXT: u32 = 0xE5DFD6;
pub const PERM_CARET: Grey = Grey::new(ACCENT_TEXT, TEXT, TEXT);
pub const PERM_LAST_SECONDS: Grey = Grey::new(WAIT_COUNTDOWN, PERM_CARD_TEXT, PERM_CARD_TEXT);
pub const PERM_CODE_BG: u32 = 0x00000040;
pub const PERM_MUTED: u32 = 0xB3ADA5;
pub const PERM_HOVER: u32 = 0x00000040;
pub const PERM_INDENT: f32 = 19.;
pub const PERM_UNDER_TOOL: f32 = 2.;
pub const TYPE_PERM: f32 = 13.5;
pub const PERM_LINE: f32 = 1.45;
pub const PERM_GAP: f32 = 9.;
pub const PERM_FACTS_GAP: f32 = 4.;
pub const PERM_CARD_ABOVE: f32 = 6.;
pub const PERM_CARD_AIR: f32 = 10.;
pub const PERM_CODE_PAD_X: f32 = 6.;
pub const PERM_CODE_PAD_Y: f32 = 2.;
pub const PERM_CODE_RADIUS: f32 = 4.;
pub const PERM_BOX_UNDER_TITLE: f32 = 3.;
pub const PERM_QUOTE_UNDER_TITLE: f32 = 5.5;
pub const PERM_OPENING_ABOVE: f32 = 7.5;
pub const PERM_OPENING_BELOW: f32 = 15.;
pub const PERM_OPENING_GAP: f32 = 12.;
pub const PERM_OPENING_ROW_GAP: f32 = 3.;
pub const PERM_OPENING_LABEL: f32 = 53.;
pub const PERM_OPENING_ROWS: f32 = 195.;
pub const PERM_OPENING_SAYS: f32 = 250.;
pub const PERM_OPENING_PATH: u32 = 0xD4CEC5;
pub const TYPE_PERM_PATH: f32 = 12.;
pub const PERM_MORE_H: f32 = 27.;
pub const PERM_MORE_HOVER: Grey = Grey::new(0x24201F, 0x232326, 0x212326);
pub const PERM_THUMB_INSET: f32 = 4.;
pub const PERM_THUMB_ROOM: f32 = 16.;
pub const PERM_RISK_GAP: f32 = 14.;
pub const PERM_NOTES_GAP: f32 = 9.;
pub const PERM_LED_IN: f32 = 15.;
pub const PERM_HEREDOC_IN: f32 = 14.;
pub const PERM_TIME_DROP: f32 = 3.;
pub const PERM_TITLE_MIN: f32 = 150.;
pub const TYPE_PERM_CODE: f32 = 12.5;
pub const PERM_COMMAND_LINE: f32 = TYPE_PERM_CODE * PERM_LINE;
pub const TYPE_PERM_KEY: f32 = 12.5;
pub const QUESTION_OPTION: u32 = 0xD4CEC5;
pub const PERM_DIFF_BG: Grey = FIGURE_PANEL.with_claude(0x1C1817);
pub const PERM_DIFF_GAP: Grey = CHAT_WINDOW.with_claude(DIFF_GAP_BG);
pub const PERM_DIFF_ADD: u32 = 0x8FBF7F;
pub const PERM_DIFF_DEL: u32 = 0xE07F72;
pub const PERM_DIFF_MORE: u32 = 0x706A66;
pub const PERM_DIFF_ADD_BG: u32 = 0x8FBF7F17;
pub const PERM_DIFF_DEL_BG: u32 = 0xE07F7217;
pub const TYPE_PERM_DIFF: f32 = 12.;
pub const TYPE_PERM_MORE: f32 = 11.5;
pub const PLAN_FLOAT_W: f32 = 300.;
pub const PLAN_FLOAT_BG: Grey = Grey::new(0x292423F0, 0x252529F0, 0x232529F0);
pub const PLAN_FLOAT_LINE: Grey = CHAT_LINE.with_claude(0x3A3533);
pub const PLAN_FLOAT_SHADOW: u32 = 0x00000059;
pub const PLAN_RING_TRACK: Grey = CHAT_METER.with_claude(0x403A38);
pub const PLAN_DONE: u32 = 0x8FBF7F;
pub const PLAN_MUTED: u32 = 0x908983;
pub const PLAN_BUTTON: Grey = CHAT_CONTROL.with_claude(0x312C2A);
pub const PLAN_BUTTON_HOVER: Grey = CHAT_LIFTED;
pub const TYPE_PLAN_HEAD: f32 = 12.5;
pub const TYPE_PLAN_STEP: f32 = 13.;
pub const PLAN_FLOAT_ROOM: f32 = 46.;

pub const TYPE_TURN_TIME: f32 = 11.5;
pub const TURN_TIME_ROOM: f32 = 25.;
pub const TURN_TIME_DROP: f32 = 10.;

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

pub const WIN_CLOSE_SLOT: f32 = 26.;
pub const CRUMB_CARET: f32 = 10.;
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
pub const SWITCHER_TOP: f32 = 46.;

pub const POPOUT_LINE: u32 = 0x3B3634;
pub const POPOUT_LINE_FOCUS: u32 = 0x5C5652;
pub const LEFT_POPUP_LINE: Grey = CHAT_LINE.with_claude(POPOUT_LINE);
pub const LEFT_POPUP_LINE_FOCUS: Grey = QUOTE_LINE.with_claude(POPOUT_LINE_FOCUS);
pub const FIGURE_LINE_HOVER: Grey = QUOTE_LINE.with_claude(POPOUT_LINE_FOCUS);
pub const FIGURE_PANEL: Grey = Grey::new(MENU_CARD, 0x1A1A1E, 0x191B1E);
pub const FIGURE_CELL_LINE: Grey = CHECKBOX_BORDER.with_claude(MINIMAP_TILE_IN_VIEW);
pub const FIGURE_MARKED: Grey = CHAT_METER.with_claude(FOCUS_PILL);
pub const POPOUT_LINE_W: f32 = 2.;
pub const RADIAL_BADGE: Grey = CHAT_LIFTED.with_claude(0x3A3533);
pub const RADIAL_BADGE_TEXT: u32 = 0xCCC6BE;
pub const RADIAL_ZONE: f32 = 28.;
pub const RADIAL_ZONE_GAP: f32 = 6.;
pub const BTW_INPUT: Grey = CHAT_RAISED;
pub const BTW_INPUT_FOCUS: Grey = PILL_FOCUS;
pub const BTW_PIN: u32 = 0xB4473A;
pub const BTW_PIN_TEXT: u32 = 0xF1E3C8;
pub const BTW_ANSWER: u32 = 0xDED8CF;
pub const BTW_NOTE: u32 = 0x908983;
pub const BTW_LIFT: f32 = 130.;
pub const BTW_LEAST_H: f32 = 350.;
pub const HISTORY_ROW_HOVER: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const HISTORY_ROW_OPEN: Grey = FIGURE_PANEL;
pub const HISTORY_ANSWER: u32 = 0xA8A19A;
pub const HISTORY_TAG: u32 = 0x7F8F72;
pub const HISTORY_TAG_TEXT: u32 = 0x1B1716;
pub const HISTORY_TAG_FONT: f32 = 11.5;
pub const HISTORY_ACTION_HOVER: Grey = CHAT_CONTROL.with_claude(0x373230);
pub const TYPE_BTW_ACTION: f32 = 12.5;
pub const HISTORY_DELETE: u32 = 0xE0A08C;

pub const VIEW_TAB: u32 = 0x3A3533;
pub const VIEW_TAB_PICKED: u32 = 0x4A4542;
pub const VIEW_CODE: u32 = 0x1F1D1C;
pub const VIEWS_DOT_OPEN: u32 = 0xACA69F;
pub const VIEWS_DOT_IDLE: Grey = QUOTE_LINE;
pub const VIEWS_ROW_TEXT: f32 = 13.5;
pub const TYPE_CLOSE_X: f32 = 15.;
pub const LEFT_POPUP_X_HOVER: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const TYPE_LEFT_POPUP_TAG: f32 = 15.;
pub const TYPE_TOOL_PANEL: f32 = 12.5;
pub const VIEW_DIFF_STACK_W: f32 = 480.;

pub const KEYCAP_SOFT: u32 = 0x302B29;
pub const FOCUS_RING_GAP: u32 = 0x171312;
pub const CANVAS_ROW_MARK: u32 = 0xC2553F;
pub const TOAST_SHADOW_A: u32 = 0x00000066;
pub const TOAST_BOTTOM: f32 = 62.;
pub const TYPE_BRAND: f32 = 16.4;
pub const TYPE_SEARCH_HINT: f32 = 13.5;

pub const TYPE_TABLE_NAME: f32 = 13.8;
pub const TYPE_LIST_HEAD: f32 = 13.2;
pub const TYPE_EMPTY_SUB: f32 = 12.5;
pub const SEARCH_CARET: u32 = PILL_ROW_WAITING_CURSOR;
pub const CUT_OPACITY: f32 = 0.42;
pub const HUB_LINE_HEIGHT: f32 = 1.3;
pub const MARK_DOT: f32 = 5.;
pub const MARK_DOT_LEFT: f32 = 4.;

pub const SHEET_NAV_CURRENT_A: u32 = 0x8A4A3B38;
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

pub struct AgentColours {
    pub bar: u32,
    pub title: u32,
    pub key: u32,
    pub key_ink: u32,
    pub send: u32,
    pub send_ink: u32,
    pub send_hover: u32,
    pub section_a: u32,
    pub section_line: u32,
    pub talk: u32,
}
pub const CLAUDE_COLOURS: AgentColours = AgentColours {
    bar: BRICK,
    title: CREAM,
    key: ACCENT,
    key_ink: MODE_INSERT_TEXT,
    send: BRICK,
    send_ink: CREAM,
    send_hover: SEND_HOVER,
    section_a: SECTION_BOX_A,
    section_line: SECTION_LINE,
    talk: 0x332724,
};
pub const CODEX_COLOURS: AgentColours = AgentColours {
    bar: 0x5350B4,
    title: 0xF0F1FA,
    key: 0x5350B4,
    key_ink: 0xF0F1FA,
    send: 0xF2F2F2,
    send_ink: CANVAS,
    send_hover: 0xFFFFFF,
    section_a: 0x1E1A2C42,
    section_line: 0x2E2B52,
    talk: 0x282934,
};
pub const ANTIGRAVITY_COLOURS: AgentColours = AgentColours {
    bar: 0x3B78D8,
    title: 0xEDF2FA,
    key: 0x3B78D8,
    key_ink: 0xEDF2FA,
    send: 0x3B78D8,
    send_ink: 0xEDF2FA,
    send_hover: 0x4784E6,
    section_a: 0x1A213042,
    section_line: 0x253B61,
    talk: 0x252A34,
};

pub const MARK_CODEX: [u32; 6] = [0xDCD6FF, 0x8F8AF2, 0x5552E2, 0x8C9CF4, 0x4A4FE6, 0x2A26C8];
pub const MARK_CODEX_EYE: u32 = 0xF5F4FF;
pub const MARK_ANTIGRAVITY: [u32; 6] = [0x4189F7, 0x009CDE, 0x5BBD8F, 0xAEBF56, 0xED8E27, 0xEF6149];
pub const MARK_ANTIGRAVITY_EYE: u32 = 0xEEF4FF;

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
pub const WAIT_ROW_OPEN: u32 = 0x201C1A;
pub const WAIT_PLACE_ON_ACCENT: u32 = 0xF3E1DA;
pub const WAIT_LIT: u32 = 0xF6D9CC;
pub const WAIT_MUTED: u32 = 0xB3ADA5;
pub const WAIT_COUNTDOWN: u32 = 0xE07A5F;
pub const WAIT_TRACK_A: u32 = 0x00000040;
pub const WAIT_REASON: u32 = 0xE5DFD6;
pub const WAIT_KBD: Grey = CHAT_METER.with_claude(0x45403D);
pub const WAIT_CODE: u32 = 0x191514;
pub const WAIT_COPY: u32 = 0x25201F;
pub const WAIT_COPY_HOVER: u32 = 0x2C2726;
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

pub const LEFT_POPUP_SHADOW_A: u32 = 0x00000059;
pub const LEFT_POPUP_W: f32 = 300.;
pub const LEFT_POPUP_OVERLAP: f32 = 4.;
pub const LEFT_POPUP_RADIUS: f32 = 18.;
pub const LEFT_POPUP_JOIN: f32 = 20.;
pub const LEFT_POPUP_PAD: (f32, f32, f32, f32) = (12., 12., 12., 14.);
pub const LEFT_POPUP_GAP: f32 = 8.;

pub const FAN_BUTTON_FILL: Grey = CHAT_RAISED;
pub const FAN_BUTTON_LINE: Grey = CHAT_LINE;
pub const FAN_BUTTON_HOVER: Grey = CHAT_CONTROL.with_claude(0x373230);
pub const FAN_BUTTON_ON: Grey = CHAT_LIFTED;
pub const FAN_BUTTON_ON_LINE: Grey = LEFT_POPUP_LINE_FOCUS;
pub const FAN_BUTTON_SHADOW_A: u32 = 0x00000059;
pub const FAN_BADGE_LINE: u32 = 0x161211;
pub const FAN_BUMP_DISC: f32 = 40.;
pub const FAN_BUMP_INSET: f32 = 10.;
pub const FAN_BUMP_JOIN: f32 = 10.;
pub const FAN_RADIUS: f32 = 74.;
pub const FAN_ANGLE_DEG: f32 = 42.;
pub const FAN_ANGLE_3_DEG: f32 = 50.;
pub const FAN_ANGLE_4_DEG: f32 = 66.;
pub const FAN_BUTTON: f32 = 36.;
pub const FAN_BUTTON_LINE_W: f32 = 1.5;
pub const FAN_GLYPH: f32 = 17.;
pub const FAN_HIT_R: f32 = 108.;
pub const CHIP_THUMB: f32 = 18.;
pub const CHIP_THUMB_RADIUS: f32 = 4.;
pub const SENT_FILE_FILL: Grey = CHAT_CONTROL.with_claude(0x373230);
pub const CHIP_NAME_MAX_W: f32 = 180.;
pub const CHIP_COUNTED_NAME_MAX_W: f32 = 280.;
pub const TEXT_PANEL_BG: Grey = FIGURE_PANEL.with_claude(0x1A1918);
pub const TEXT_PANEL_MAX_H: f32 = 200.;
pub const TEXT_PANEL_PAD: (f32, f32) = (10., 8.);
pub const TEXT_PANEL_RADIUS: f32 = 6.;
pub const SENT_PICTURE: (f32, f32) = (220., 160.);
pub const SENT_PICTURE_RADIUS: f32 = 6.;
pub const TYPE_SENT_PICTURE: f32 = 11.;
pub const SUGGEST_BG: Grey = PILL_FOCUS;
pub const SUGGEST_ROW_ON: Grey = CHAT_LIFTED;
pub const SUGGEST_TEXT: u32 = 0xCCC6BE;
pub const SUGGEST_RIGHT: f32 = 34.;
pub const ATTACH_MENU_W: f32 = 252.;
pub const ATTACH_MENU_NUDGE: (f32, f32) = (-10., 6.);
pub const SUGGEST_MIN_W: f32 = 300.;
pub const SUGGEST_KEEP_LEFT: f32 = 110.;
pub const SUGGEST_RADIUS: f32 = 12.;
pub const SUGGEST_JOIN: f32 = 14.;
pub const SUGGEST_PAD: (f32, f32, f32, f32) = (6., 6., 4., 6.);
pub const SUGGEST_ROW_H: f32 = 29.;
pub const SUGGEST_LIST_MAX_H: f32 = 168.;
pub const SUGGEST_ROW_GAP: f32 = 1.;
pub const SUGGEST_MAX_ROWS: usize = 6;
pub const SUGGEST_ROW_RADIUS: f32 = 6.;
pub const SUGGEST_ROW_PAD: (f32, f32) = (5., 9.);
pub const SUGGEST_MSG_PAD: (f32, f32) = (7., 10.);
pub const SUGGEST_MSG_SIZE: f32 = 13.;
pub const SUGGEST_MSG_LINE: f32 = 19.5;
pub const SUGGEST_NOTE_SIZE: f32 = 11.;
pub const SUGGEST_SHORT_GAP: f32 = 7.5;
pub const SUGGEST_SESSIONS_W: f32 = 480.;
pub const SUGGEST_TITLE_SIZE: f32 = 13.;
pub const SUGGEST_USED_W: f32 = 74.;
pub const SUGGEST_MESSAGES_W: f32 = 76.;
pub const SUGGEST_CLOSE_MS: u64 = crate::motion::SUGGEST_OUT.ms;

pub const ATTEMPTS_TEXT: u32 = 0x908983;
pub const ATTEMPTS_HOVER: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const UNSENT_TEXT: u32 = 0x908983;
pub const UNSENT_LINE: Grey = CHAT_LINE;

pub const WARN_AMBER: u32 = 0xE3A857;
pub const WARN_AMBER_HOVER: u32 = 0xF2C27E;
pub const WARN_ON_AMBER: u32 = 0x3A2410;

pub const BRANCH_CHIP_FILL_A: u32 = 0x00000038;
pub const BRANCH_CHIP_HOVER_A: u32 = 0x00000061;
pub const BRANCH_CHIP_ICON: u32 = 0xEFE3D7;
pub const MESSAGE_FLASH: Grey = CHAT_LIFTED.with_claude(0x403B39);
pub const MESSAGE_MARK: u32 = TEXT_HINT;
pub const ATTEMPTS_H: f32 = 26.;
pub const ATTEMPTS_ARROW: f32 = 22.;
pub const ATTEMPTS_COUNT_W: f32 = 26.;
pub const ATTEMPTS_DISABLED_OPACITY: f32 = 0.35;

pub const MSG_ACTION_TEXT: u32 = 0x908983;
pub const MSG_ACTION_HOVER: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const MSG_ACTION: f32 = 26.;
pub const MSG_ACTION_GAP: f32 = 2.;
pub const MSG_ACTION_ICON: f32 = 14.;
pub const MSG_ACTIONS_DROP: f32 = 2.;
pub const TOOL_AFTER_REPLY_ROOM: f32 = 14.;
pub const MSG_ACTIONS_HIDE_MS: u64 = 260;
pub const MSG_BUBBLE_MB: f32 = 12.;
pub use crate::motion::MSG_COPIED_MS;
pub const MSG_EDIT_MAX_W: f32 = 560.;
pub const MSG_EDIT_NOTE_SIZE: f32 = 12.;
pub const MSG_EDIT_BUTTON_SIZE: f32 = 13.;
pub const MSG_EDIT_BUTTON_HOVER: Grey = CHAT_LIFTED;
pub const MSG_EDIT_SAVE: u32 = CREAM;
pub const MSG_EDIT_SAVE_HOVER: u32 = 0xFFF3DC;
pub const MSG_EDIT_SAVE_TEXT: u32 = 0x201C1B;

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
pub const ABOUT_FIELD_BG: Grey = CHAT_BOX;
pub const ABOUT_FIELD_ROWS: f32 = 2.;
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
pub const VIEWS_WIN_TAB_KEEP: f32 = 92.;
pub const STACK_TAB_H: f32 = 23.;
pub const STACK_TAB_FILL: Grey = CHAT_PILL.with_claude(0x262422);
pub const STACK_TAB_TEXT: u32 = 0x8D8A85;
pub const STACK_TAB_HOVER_FILL: Grey = CHAT_PILL_HOVER.with_claude(0x2F2C2A);
pub const STACK_TAB_HOVER_TEXT: u32 = 0xC9C7C2;
pub const STACK_TAB_DIM_FILL: u32 = 0x2F221E;
pub const STACK_TAB_DIM_TEXT: u32 = 0x8F8076;
pub const TYPE_STACK_TAB: f32 = 12.5;
pub const STACK_TAB_MIN: f32 = 88.;
pub const STACK_TAB_MAX: f32 = 190.;
pub const STACK_TAB_SHOWN_MAX: f32 = 200.;
pub const STACK_TAB_ROOM: f32 = 11.;
pub const STACK_TAB_SHOWN_ROOM: f32 = 30.;
pub const STACK_TAIL: f32 = 31.;
pub const STACK_TAIL_REST: f32 = 0.7;
pub const STACK_ROW_FREE: f32 = 22.;
pub const STACK_X: f32 = 18.;
pub const STACK_X_HOVER_BG: Grey = CHAT_METER.with_claude(0x45403D);
pub const SIDE_MARK: f32 = 15.;
pub const SIDE_MARK_EYE: f32 = 8.;
pub const SIDE_MARK_EYE_RADIUS: f32 = 2.5;
pub const TYPE_SIDE_MARK: f32 = 10.5;
pub const SIDE_DONE_SHOWN: u32 = 0xA9C9A4;
pub const SIDE_DONE: u32 = 0x8FB98A;
pub const SIDE_STOPPED: u32 = 0x8D8A85;
pub const SIDE_HOT_TEXT: u32 = 0xE8A48F;
pub const SIDE_CHIP_BG: u32 = 0x262524;
pub const SIDE_CHIP_ON: Grey = CHAT_CONTROL.with_claude(0x38322F);
pub const SIDE_CHIP_TEXT: u32 = 0xA9A7A2;
pub const SIDE_CHIP_EYE: f32 = 7.;
pub const SIDE_CHIP_EYE_RADIUS: f32 = 2.;
pub const SIDE_CHIP_EYE_REST: u32 = 0x6F6C68;
pub const SIDE_NOTE: u32 = 0xA5A29D;
pub const SIDE_ROW_HOVER: Grey = CHAT_BOX.with_claude(0x2B2A29);
pub const SIDE_ROW_ON: Grey = FIGURE_PANEL.with_claude(0x1C1A19);
pub const TYPE_SIDE_FACTS: f32 = 12.5;
pub const SIDE_FACTS_LINE: Grey = CHAT_LINE.with_claude(0x3B302B);
pub const REMOTE_BUTTON_W: f32 = 21.;
pub const REMOTE_BUTTON_ICON: f32 = 14.;
pub const REMOTE_CHIP_ICON: f32 = 13.;
pub const REMOTE_CHIP_X: f32 = 10.;
pub const REMOTE_CHECK: f32 = 12.;
pub const REMOTE_LINK: u32 = 0xB3ADA5;
pub const REMOTE_PAD: (f32, f32, f32, f32) = (12., 14., 14., 14.);
pub const REMOTE_PLATE_H: f32 = 246.;
pub const REMOTE_QR: f32 = 198.;
pub const QR_PLATE: u32 = 0xF0EAE1;
pub const QR_INK: u32 = 0x161211;
pub const SIDE_STEP_TODO: u32 = 0x7B7570;
pub const SIDE_STEP_TODO_DOT: u32 = 0x5A5754;
pub const SIDE_STEP_DOING: u32 = 0xF0EAE1;
pub const SIDE_STEP_DOING_DOT: u32 = 0xE0A08C;
pub const SYMBOL: f32 = 24.;
pub const SYMBOL_RIGHT: f32 = 14.;
pub const SYMBOL_ABOVE: f32 = 5.;
pub const SYMBOL_GAP: f32 = 7.;
pub const SYMBOL_FILL: u32 = 0xD9CDB8;
pub const SYMBOL_FILL_DIM: u32 = 0x8C8375;
pub const SYMBOL_INK: u32 = 0x2A201D;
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
pub const NEW_PART_A: u32 = 0xE0705A33;
pub const FLASH_FILL: u32 = 0xB4473A29;
pub const FLASH_RING: u32 = 0xB4473A4D;
pub const FLASH_BODY_RING: u32 = 0xB4473A80;
pub const FLASH_CARD: u32 = 0xB4473A4D;
pub const FLASH_CARD_LINE: u32 = 0xD0604F;
pub const FLASH_CARD_RING: u32 = 0xB4473A47;
pub const HELD_SCALE: f32 = 0.55;
pub const HELD_OPACITY: f32 = 0.9;
pub const HELD_GONE_SCALE: f32 = 0.2;
pub const PULL_OPACITY: f32 = 0.25;
pub const PULLED_OPACITY: f32 = 0.45;
pub const PULL_GRAB: (f32, f32) = (90., 14.);
pub const TAB_GRAB: (f32, f32) = (70., TILE_TAB - 12.);
pub const SCROLL_THUMB_A: u32 = 0xECEBE766;
pub const SCROLL_THUMB_HOVER_A: u32 = 0xECEBE7A6;
pub const SCROLL_TRACK_W: f32 = 14.;
pub const SCROLL_THUMB_W: f32 = 3.;
pub const SCROLL_THUMB_HOVER_W: f32 = 5.;
pub const SCROLL_IN: f32 = 2.;
pub const SCROLL_OUT: f32 = 4.;
pub const SCROLL_GRAB_MIN: f32 = 10.;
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
pub const VIEW_CARD_KEEP: f32 = 85.;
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
pub const MONO_ADVANCE: f32 = 0.6;
pub const OUTPUT_PAD_X: f32 = 14.;
pub const OUTPUT_PAD_Y: f32 = 16.;
pub const SHELL_PAD_X: f32 = 20.;
pub const SHELL_PAD_Y: f32 = 12.;
pub const SHELL_SURFACE: Grey = FIGURE_PANEL.with_claude(0x121110);
pub const SHELL_TEXT: u32 = 0xC9C7C2;
pub const SHELL_COMMAND: u32 = 0xC9C7C2;
pub const SHELL_ROW_H: f32 = 24.;
pub const SHELL_LIST_LINE: f32 = 17.;
pub const RUN_CLOCK_W: f32 = 64.;
pub const SHELL_FOLLOW_SLACK: f32 = 8.;
pub const QUIET_BUTTON_HOVER: Grey = CHAT_CONTROL.with_claude(0x3A3633);
pub const TO_END_BG: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const TO_END_SHADOW_A: u32 = 0x00000066;
pub const SHELL_NEWS: u32 = 0x8D8A85;
pub const SHELL_TELL: u32 = 0xE0A08C;
pub const QUESTION_SHEET_W: f32 = 440.;
pub const CODE_PAD_Y: f32 = 12.;
pub const BLANK_DROP_BG: u32 = 0x25211F;
pub const LEFT_POPUP_BARE: (f32, f32, f32, f32) = (0., 0., 0., 0.);
pub const TOOLS_ROW_HOVER: Grey = CHAT_PILL;
pub const TOOLS_ROW_PICKED: Grey = CHAT_BOX.with_claude(0x2E2927);
pub const HISTORY_TAG_HOVER: u32 = 0x8C9D7D;
pub const BTW_EYE: f32 = 9.;
pub const BTW_EYE_RADIUS: f32 = 2.5;
pub const TYPE_TOOL_PANEL_TARGET: f32 = 12.;

pub const TERMINAL_BG: u32 = SHELL_SURFACE.claude;
pub const TERMINAL_TEXT: u32 = SHELL_TEXT;
pub const TERMINAL_DIM: u32 = SHELL_NEWS;
pub const TERMINAL_SELECTION_A: u32 = 0xF1E3C838;
pub const TERMINAL_ITALIC_ALPHA: f32 = 0.75;
pub const TERMINAL_COLOURS: [u32; 16] = [
    0x262422,
    0xE07A5F,
    0x9DB38C,
    0xD7A65F,
    0x8FA7BC,
    0xD99A73,
    0x86B3A9,
    TERMINAL_TEXT,
    TERMINAL_DIM,
    0xED9B84,
    0xB7CBA7,
    0xE7C187,
    0xAFC3D4,
    0xE8B797,
    0xA6CCC3,
    0xECEBE7,
];
pub const TYPE_TERMINAL: f32 = 13.;
pub const TERMINAL_ROW_H: f32 = 20.;
pub const TERMINAL_PAD_X: f32 = 14.;
pub const TERMINAL_PAD_Y: f32 = 10.;
pub const TERMINAL_CURSOR_W: f32 = 2.;
pub const TERMINAL_KEYS_LINE: u32 = 0x6A625C;
pub const TERMINAL_TAB_KEEP: f32 = 57.;
pub const TERMINAL_TAB_PAD_R: f32 = 29.;
pub const TERMINAL_FOOT_H: f32 = 36.;
pub const TERMINAL_FOOT_LINE: u32 = 0x262422;
pub const TERMINAL_SEND_MAX: f32 = 0.7;
pub const TERMINAL_SEND_PALE: f32 = 0.45;
pub const TERMINAL_ASK_BG: u32 = 0x1C1A19;
pub const TERMINAL_ASK_BESIDE_W: f32 = 270.;
pub const TERMINAL_ASK_BELOW_H: f32 = 68.;
pub const TERMINAL_TO_END_ROOM: f32 = 34.;
pub const TERMINALS_WIN_TAB_KEEP: f32 = 96.;
pub const TERMINAL_CLOSE_BG: u32 = 0xD7754F;
pub const TERMINAL_CLOSE_INK: u32 = 0x1E1D1C;
pub const TERMINAL_KEEP_INK: u32 = 0xB8ABA5;
pub const RUN_SQUARE: f32 = 7.;
pub const RUN_SQUARE_RADIUS: f32 = 2.;

pub fn terminal_colour(n: u8) -> u32 {
    let channels = |r: u32, g: u32, b: u32| r << 16 | g << 8 | b;
    match n {
        0..16 => TERMINAL_COLOURS[usize::from(n)],
        16..232 => {
            let n = u32::from(n) - 16;
            let step = |s: u32| if s == 0 { 0 } else { 55 + 40 * s };
            channels(step(n / 36), step(n / 6 % 6), step(n % 6))
        }
        232.. => {
            let grey = 8 + 10 * (u32::from(n) - 232);
            channels(grey, grey, grey)
        }
    }
}

#[cfg(test)]
mod tests;
