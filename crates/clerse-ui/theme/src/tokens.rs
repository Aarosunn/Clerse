//! Design tokens (dark mode only) from the 2026-11-27 design handoff (removed 2026-12-08; in git
//! history as `design/HANDOFF.md`) and the early mockups (removed 2026-12-20; in git history at
//! tag `pre-restructure-2026-12-20`, folder `design/`), plus measured type scale. "Sampled from
//! the <name> mockup at (x,y)" below names one of those PNGs and a pixel in it.
//!
//! Warm greys (probe 2026-12-11, owner-approved): every near-neutral colour here went once through
//! the artifact's own "Warm grays" transform (`docs/artifact/index.html`, `warmGray`: OKLCH, same
//! lightness, darks toward the brick, lights toward the cream), because the artifact repaints its
//! stylesheets that way on load. The values are plain constants; nothing transforms at runtime.
//! Prose that quotes artifact CSS (`--pbg: #201F1E`) shows the flat source value. Coloured tokens
//! (accent, brick, frame) were left as they were.
//!
//! Colours are `u32`: `0xRRGGBB`, or `0xRRGGBBAA` for the `_A` ones. Use `color`/`color_a` to get an
//! `Hsla` for `.bg()` / `.text_color()` / `.border_color()`.

use gpui::{FontWeight, Hsla, Rems, rems};

/// Opaque `0xRRGGBB` to `Hsla`.
pub fn color(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

/// `0xRRGGBBAA` to `Hsla`.
pub fn color_a(hex: u32) -> Hsla {
    gpui::rgba(hex).into()
}

/// Design pixels (CSS px of the 1x mockups) to rems. Every size in UI code goes through this so the
/// canvas can zoom by overriding the rem size for the world subtree. `px()` is only for hairlines.
pub fn u(design_px: f32) -> Rems {
    rems(design_px / 16.0)
}

// ---- Surfaces ----
/// Frame (clay): thick outer frame around the canvas, and the popouts that grow from it.
pub const FRAME: u32 = 0x2F221E;
/// The canvas frame as painted: FRAME at 50% alpha, so the canvas, its dots and the windows that
/// slide under it show through (artifact `.clf .cclay path`, owner 2026-12-07 and 2026-12-11).
/// Over CANVAS it reads #231A17.
pub const FRAME_A: u32 = 0x2F221E80;
/// Canvas surface.
pub const CANVAS: u32 = 0x161211;
/// Faint dots on the canvas (24 px grid).
pub const CANVAS_DOT: u32 = 0x24201F;
/// Dot stream (the cursor effect on the canvas dots; owner's preview): a freshly lit dot. It
/// ages to `ACCENT`, the tab's dark brick.
pub const STREAM_FRESH: u32 = 0xD7754F;
/// Opacity of a fresh dot on the stroke's centre line; weaker and older dots are fainter.
pub const STREAM_ALPHA: f32 = 0.9;
/// Diameter of a lit dot (design px): a faded one is the size of a grid dot, a fresh one on the
/// centre line is the largest (the preview's radii 1.3 and 3.5).
pub const STREAM_DOT_MIN: f32 = 2.6;
pub const STREAM_DOT_MAX: f32 = 7.0;
/// Window body.
pub const WINDOW: u32 = 0x221E1D;
/// Raised parts of a window.
pub const WINDOW_RAISED: u32 = 0x2C2725;
/// Very subtle greyish-red fill behind grouped windows: rgba(168,128,116,.042).
pub const SECTION_FILL_A: u32 = 0xA880740B;
/// A chat's section (UX page `.psection`): its box (`rgba(47,34,30,.22)`), its line (brick,
/// [`BRICK`], while something in it waits), its title and its dot (live: [`AGENT_DOT_LIVE`],
/// done: [`HISTORY_TAG`]), and the bar a hovered gutter shows.
pub const SECTION_BOX_A: u32 = 0x2F221E38;
pub const SECTION_LINE: u32 = 0x6B554C;
pub const SECTION_TITLE: u32 = 0xD9C2B4;
/// A section of an unselected chat: the page lays `rgba(47,34,30,.12)` over the box's `.22`.
pub const SECTION_BOX_DIM_A: u32 = 0x2F221E50;
/// The section of a chat that stands alone in it (UX page `.psection` before `.spd`): a plain box,
/// `rgba(47,34,30,.26)`, or `.12` with a line in [`FRAME`] when the chat is not selected.
pub const SECTION_ALONE_A: u32 = 0x2F221E42;
pub const SECTION_ALONE_LINE: u32 = 0x6A4538;
pub const SECTION_ALONE_DIM_A: u32 = 0x2F221E1F;
pub const SECTION_DOT_IDLE: u32 = 0x5A5450;
pub const SECTION_DOT_WAITING: u32 = 0xD8A657;
pub const GUTTER_BAR: u32 = 0x7A655B;
/// Where a dragged tile or chat would land (UX page `.bmark`): a see-through brick box,
/// `rgba(224,112,90,.16)` filled, `rgba(224,112,90,.8)` lined 2 px, radius 12.
pub const LANDING_FILL_A: u32 = 0xE0705A29;
pub const LANDING_LINE_A: u32 = 0xE0705ACC;
pub const LANDING_LINE_W: f32 = 2.;
pub const LANDING_RADIUS: f32 = 12.;
/// A branch tiled in a section is a shade off its chat's [`WINDOW`].
pub const BRANCH_WINDOW: u32 = 0x221D1C;
/// Menu top bar and sidebar.
pub const MENU_APP: u32 = 0x151110;
/// Menu main pane and side pane.
pub const MENU_CARD: u32 = 0x1D1918;

// ---- Brand (the brand boards; the mark only) ----
/// Brick: the mark's body on the splash (in the app the mark is grey).
pub const BRICK: u32 = 0xB4473A;
/// Cream: the mark's pane on the splash.
pub const CREAM: u32 = 0xF1E3C8;

// ---- Text ----
/// Primary text.
pub const TEXT: u32 = 0xF0EAE1;
/// Secondary text.
pub const TEXT_SECONDARY: u32 = 0xACA69F;
/// Hint text.
pub const TEXT_HINT: u32 = 0x7B7570;
/// Placeholder in the full composer's input (a step brighter than hint).
pub const TEXT_PLACEHOLDER: u32 = 0x908983;
/// The note editor's "Write a note" hint (artifact `.tv-note::placeholder`), dimmer than [`TEXT_HINT`].
pub const NOTE_PLACEHOLDER: u32 = 0x706A66;
/// Faint text.
pub const TEXT_FAINT: u32 = 0x5A5450;

// ---- Accent (solid orange appears once per screen, on the one selected thing) ----
/// Selected window's tab; the cursor row in the menu.
pub const ACCENT: u32 = 0x8A4A3B;
/// Faint outline on unselected tabs: rgba(176,98,74,.34).
pub const ACCENT_OUTLINE_FAINT_A: u32 = 0xB0624A57;
/// Stronger outline: selected tab, marked rows, keyboard focus.
pub const ACCENT_OUTLINE: u32 = 0xB0614C;
/// Waiting state (countdowns, "waiting on you").
pub const ACCENT_TEXT: u32 = 0xE0A08C;
/// Agent mark on the cursor row's accent fill (preview `.cm-tr.cur .cm-ag`).
pub const AGENT_MARK_ON_ACCENT: u32 = 0xF5EFE6;

// ---- Status (always with a word beside it) ----
/// Diff additions, done.
pub const SUCCESS: u32 = 0x8DB592;
/// Deletions, denied.
pub const DANGER: u32 = 0xDA8A7E;

// ---- Lines ----
/// Heavy grey connection (message icon to attachment window).
pub const LINE_ATTACHMENT: u32 = 0x8F8883;
/// Viewer body fill (the frame's interior, behind its tab strip; the folded base).
pub const VIEWER_BODY: u32 = VIEW_STRIP;
/// Viewer content surface and its active inner tab: a step lighter than the page.
pub const VIEWER_SURFACE: u32 = VIEW_CODE;
/// Viewer link line width and end-dot diameter, design px.
pub const VIEWER_LINK_WIDTH: f32 = 2.0;
pub const VIEWER_LINK_DOT: f32 = 7.0;
/// Corner radius of the viewer link's bends: big enough that the line reads as one curve.
pub const VIEWER_LINK_RADIUS: f32 = 80.0;
/// Thin muted orange connection (branch).
pub const LINE_BRANCH: u32 = 0x8C4A3E;
/// The line into the selected branch window (`.blk.on`).
pub const LINE_BRANCH_SELECTED: u32 = 0xB4473A;
/// Elbow radius of a branch line (`elbow()`: corner radius 14).
pub const LINE_BRANCH_RADIUS: f32 = 14.;

// ---- Sampled from mockups; not in the handoff table ----
/// Window outline. Sampled from the canvas-1-workbench mockup at (1921,1400); not in the handoff table.
pub const WINDOW_HAIRLINE: u32 = 0x3B3634;
/// Side-by-side diff (canvas): line-number column width, padding before the code, and the Changes
/// window width that fits two such columns (preview v29-v31).
pub const DIFF_NUM_W: f32 = 40.0;
pub const DIFF_CODE_PAD: f32 = 10.0;
pub const DIFF_WIN_W: f32 = 720.0;
/// Hatch over the side of a diff row that has no line (white at .025 alpha).
pub const DIFF_NIL_STRIPE: u32 = 0xFFFFFF06;
/// Diff added-row tint. Sampled from the canvas-1-workbench mockup at (2800,1498); not in the handoff table.
pub const DIFF_ADDED_BG: u32 = 0x1F2A21;

/// Selected window's body border. Sampled from the canvas-1-workbench mockup at (764,700); not in the handoff table.
pub const SELECTED_BODY_BORDER: u32 = 0x514B48;
/// Rail group background (also the logo button, one step lighter). Sampled from the canvas-1-workbench mockup at (30,300); not in the handoff table.
pub const RAIL_GROUP: u32 = 0x3B2E29;
/// Rail logo button fill. Sampled from the canvas-1-workbench mockup at (40,60); not in the handoff table.
pub const RAIL_BUTTON: u32 = 0x3D302B;
/// Rail selected switch button. Sampled from the canvas-1-workbench mockup at (40,300); not in the handoff table.
pub const RAIL_SELECTED: u32 = 0x544640;
/// Divider in the bottom bar. Sampled from the canvas-1-workbench mockup at (1703,931); not in the handoff table.
pub const FRAME_DIVIDER: u32 = 0x443631;
/// "Allow once" button fill, inbox badge, waiting dot: a lighter orange than ACCENT, never a selection.
/// Sampled from the canvas-1-workbench mockup at (850,1460) and the menu-4-organize mockup at (2102,574); not in the handoff table.
pub const PRIMARY_WARM: u32 = 0x9C5040;
/// Count on the sidebar badge (preview `.cm-badge`).
pub const BADGE_TEXT: u32 = 0xF0EAE1;
/// The sidebar's "New" button (preview `.cm-new`, later rule): the cursor row's colour (ACCENT, text
/// CURSOR_TEXT) at rest, these on hover and press.
pub const NEW_HOVER: u32 = 0x9A5545;
pub const NEW_PRESS: u32 = 0x7F4132;
/// A waiting pill in a menu table row (preview `.cm-pill.ask`): brick, and this on the cursor row.
pub const PILL_ROW_WAITING_CURSOR: u32 = 0xC9553F;
/// The check at the end of a finished tool line: a quiet green (owner's preview `.tst.ok`).
pub const TOOL_OK: u32 = 0x9DB38C;
/// Raised card (permission card, "New" button). Sampled from the canvas-1-workbench mockup at (820,1360); not in the handoff table.
pub const RAISED_CARD: u32 = 0x2A2523;
/// Composer body, compact reply box, current sidebar pill, selected chip. Sampled from the canvas-1-workbench mockup at (900,1640) and the menu-1-home mockup; not in the handoff table.
pub const PILL: u32 = 0x2D2826;
/// The full composer while you type in it: a step lighter than PILL instead of a focus border
/// (owner's preview).
pub const PILL_FOCUS: u32 = 0x302B29;
/// The shadow under a new chat's composer card (`0 8px 26px rgba(0, 0, 0, .35)`).
pub const COMPOSER_EMPTY_SHADOW_A: u32 = 0x00000059;
/// Drop overlay over a chat window while dragging files over it (artifact `.play .cdrop`).
pub const DROP_OVERLAY_BG_A: u32 = 0x201F1EDB;
pub const DROP_OVERLAY_TEXT: u32 = 0xE9C9BC;
/// Context breakdown bar segment palette (artifact `ctxRows` + free/reserve).
pub const CTX_MSG: u32 = 0xD08A6E;
pub const CTX_TOOLS: u32 = 0x8FA7BC;
pub const CTX_SKILLS: u32 = 0xB5C98E;
pub const CTX_PROMPT: u32 = 0xE3C27D;
pub const CTX_MEMORY: u32 = 0xC79BC0;
pub const CTX_MCP: u32 = 0x7FB8A8;
pub const CTX_AGENTS: u32 = 0xA9A7A2;
pub const CTX_FREE: u32 = 0x383634;
pub const CTX_RESERVE: u32 = 0x5A5450;
pub const CTX_PALETTE: [u32; 7] = [
    CTX_MSG, CTX_TOOLS, CTX_SKILLS, CTX_PROMPT, CTX_MEMORY, CTX_MCP, CTX_AGENTS,
];
/// The context panel (UX page `.ctxpop`): a 340 px card, radius 16, padding 14 / 14 / 10 / 14;
/// its bar 10 px high; its rows (icon, name, tokens, share bar, chevron) 5 px / 6 px padded.
pub const CTX_PANEL_W: f32 = 340.;
pub const CTX_PANEL_BG: u32 = CHOICE_MENU;
/// `0 18px 40px rgba(0, 0, 0, .5)` under the card.
pub const CTX_PANEL_SHADOW_A: u32 = 0x00000080;
pub const CTX_PANEL_BORDER: u32 = CONTROL_BORDER;
/// The bar's and the share bars' empty track (page `#1D1C1B`).
pub const CTX_TRACK: u32 = WINDOW;
/// The hatch of the auto-compact reserve, on the bar and in its legend (page `#4A4542` stripes).
pub const CTX_HATCH: u32 = 0x4A4542;
/// A legend swatch's outline for free space and the reserve.
pub const CTX_SWATCH_BORDER: u32 = 0x45423F;
/// The full composer's send button on hover (its rest fill is BRICK; owner's preview).
pub const SEND_HOVER: u32 = 0xC6523F;
/// Secondary button, "Open" button, selected view switch. Sampled from the menu-1-home mockup at (2500+150,1850+60); not in the handoff table.
pub const CONTROL_FILL: u32 = 0x35302E;
/// Chip, input and view-switch outline. Sampled from the menu-1-home mockup at (537,262); not in the handoff table.
pub const CONTROL_BORDER: u32 = 0x35302E;
/// Keycap outline (also the toggle's off track). Sampled from the menu-1-home mockup at (2523,1890); not in the handoff table.
pub const KEYCAP_BORDER: u32 = 0x3B3634;
/// Segmented toggle track and mode tag fill. Sampled from the canvas-1-workbench mockup at (1260,1695); not in the handoff table.
pub const SEGMENT_TRACK: u32 = 0x24201F;
/// Segmented toggle selected segment, send button. Sampled from the canvas-1-workbench mockup at (1020,1725); not in the handoff table.
pub const SEGMENT_SELECTED: u32 = 0x393532;
/// Mode tag "normal" and context meter empty bars. Sampled from the canvas-1-workbench mockup at (826,1700); not in the handoff table.
pub const TAG_FILL: u32 = 0x3B3634;
/// Mode tag "I" letter on ACCENT (owner's preview `.cmode[data-mode="insert"]`).
pub const MODE_INSERT_TEXT: u32 = 0xF7EEEA;
/// Mode tag "R" fill: a request waits (owner's preview `.cmode[data-mode="request"]`).
pub const MODE_REQUEST: u32 = 0xD7754F;
/// Mode tag "R" letter, dark on the orange.
pub const MODE_REQUEST_TEXT: u32 = 0x201C1B;
/// Tab status pill, live and stopped: black at 20% over the tab (owner's preview
/// `#demo-meta[data-s]`; the pill colours are tuned for the brick tab).
pub const PILL_DARK_A: u32 = 0x00000033;
/// Live pill text and its breathing dot.
pub const PILL_LIVE_TEXT: u32 = 0xF5EFE6;
/// Stopped pill text and its square.
pub const PILL_STOPPED_TEXT: u32 = 0xD4CDC4;
/// Waiting: the "waiting for you" pill and the solid frame of the window that waits (owner's
/// preview, L2tcXA8W v10). Brighter than ACCENT on purpose: it is the one thing that needs the
/// user. No glow. With motion off the frame is solid WAITING; otherwise only its border colour
/// pulses between the two below (owner's preview `attnPulse`, L2tcXA8W v19).
pub const WAITING: u32 = 0xC27A4E;
pub const WAIT_PULSE_HI: u32 = 0xD45A46;
pub const WAIT_PULSE_LO: u32 = 0x5E2C25;
/// The tab of a minimised pinned file.
pub const FOLD_TAB: f32 = 32.0;
/// A folded chat is its head on a strip of its body this tall (UX page `FOLD_STRIP`), with its own
/// corners and shadow (`.cwin.min .cwin-body`: `0 10px 10px 10px`, `0 6px 16px rgba(0, 0, 0, .4)`).
pub const FOLD_STRIP: f32 = 32.0;
pub const FOLD_RADIUS: f32 = 10.0;
pub const FOLD_SHADOW_A: u32 = 0x00000066;
pub const FOLD_SHADOW_Y: f32 = 6.;
pub const FOLD_SHADOW_BLUR: f32 = 16.;
/// A minimised View's width: its tab plus restore and close.
pub const MIN_VIEW_W: f32 = 240.;

/// A streaming chat keeps following its end while the view is within this many px of it;
/// scrolling further up stops the follow (owner's preview).
pub const FOLLOW_SLACK: f32 = 40.;
/// Waiting pill text and dot, dark on the orange.
pub const PILL_WAITING_TEXT: u32 = 0x2A1A12;
/// The ring that expands from the waiting dot, at its start: rgba(42,26,18,.5).
pub const PILL_WAITING_RING_A: u32 = 0x2A1A1280;
/// Failed pill fill: rgba(30,6,4,.38).
pub const PILL_FAILED_A: u32 = 0x1E060461;
/// Failed pill text.
pub const PILL_FAILED_TEXT: u32 = 0xFFC2B5;
/// Failed pill dot.
pub const PILL_FAILED_DOT: u32 = 0xFF7B66;
/// Selected text in the title field (preview `.tt-in::selection`: rgba(241,227,200,.35)).
pub const TITLE_SELECTION_A: u32 = 0xF1E3C859;
/// Marked row tint (`ws_table` rows with `marked`; Hub marks return in H4a). Sampled from the menu-4-organize mockup at (1400,975); not in the handoff table.
pub const MARKED_TINT: u32 = 0x241F1E;
/// Filled checkbox (the `checkbox` atom, markdown task lists). Sampled from the menu-4-organize mockup at (570,975); not in the handoff table.
pub const CHECKBOX_FILL: u32 = 0xE1DBD2;
/// Empty checkbox outline (the `checkbox` atom, markdown task lists, a window's scrollbar). Sampled from the menu-4-organize mockup at (564,415); not in the handoff table.
pub const CHECKBOX_BORDER: u32 = 0x4D4744;
/// Toggle on track. Sampled from the misc-7-settings-sheet mockup at (2548,1228); not in the handoff table.
pub const TOGGLE_ON: u32 = 0xDCD6CD;
/// Slider track. Sampled from the misc-7-settings-sheet mockup at (2400,433); not in the handoff table.
pub const SLIDER_TRACK: u32 = 0x35302E;
/// Minimap inactive tile. Sampled from the canvas-1-workbench mockup at (2990,1800); not in the handoff table.
pub const MINIMAP_TILE: u32 = 0x35302E;
/// Minimap tile under the viewport. Sampled from the canvas-1-workbench mockup at (2830,1820); not in the handoff table.
pub const MINIMAP_TILE_ACTIVE: u32 = 0x918A84;
/// Minimap viewport outline. Sampled from the canvas-1-workbench mockup at (2780,1810); not in the handoff table.
pub const MINIMAP_VIEWPORT: u32 = 0xA39C95;

/// Table row divider. Sampled from the menu-1-home mockup at (1300,1052); not in the handoff table.
pub const ROW_DIVIDER: u32 = 0x24201F;
/// Status line top rule. Sampled from the menu-1-home mockup at (1200,1896); not in the handoff table.
pub const STATUS_RULE: u32 = 0x2F2A28;

/// Meta text on the selected (accent) tab. Sampled from the canvas-1-workbench mockup at (1190,290); not in the handoff table.
pub const TAB_META_ON_ACCENT: u32 = 0xD1B4AB;
/// The time of a running turn there.
pub const TAB_TIME_ON_ACCENT: u32 = 0xEBD3CB;
/// What a high tab keeps right of its label for its slope (UX page `.ctab` padding).
pub const WINDOW_TAB_TAIL: f32 = 84.;

/// Assistant message text, slightly dimmer than TEXT. Sampled from the canvas-1-workbench mockup (message body, "Requests now appear..."); not in the handoff table.
pub const TEXT_PROSE: u32 = 0xDED8CF;
/// Diff removed-row tint. Sampled from the canvas-4-lanes mockup at (2100,466); not in the handoff table.
pub const DIFF_REMOVED_BG: u32 = 0x2F2221;
/// Countdown bar fill and meter accent (misc-6). Sampled from the misc-6-permission-inbox mockup at the bar under "Allow Claude to run this command?"; not in the handoff table.
pub const COUNTDOWN_FILL: u32 = 0xDCA197;

/// Minimap tile inside the viewport. Sampled from the canvas-1-workbench mockup at (2900,1782); not in the handoff table.
pub const MINIMAP_TILE_IN_VIEW: u32 = 0x514B48;
/// Raised button fill (`ButtonKind::Raised`, the composer's hover and pressed controls; first seen on Organize's "Move to", cut in H1). Sampled from the menu-4-organize mockup at (600,190); not in the handoff table.
pub const RAISED_BUTTON_FILL: u32 = 0x3C3735;
/// Raised button outline (`ButtonKind::Raised`). Sampled from the menu-4-organize mockup at (583,190); not in the handoff table.
pub const RAISED_BUTTON_BORDER: u32 = 0x544E4B;

/// Open attachment chip (its window is showing). Sampled from the canvas-1-workbench mockup at (1720,1142); not in the handoff table.
pub const ATTACH_OPEN: u32 = 0x403B39;
/// Soft drop shadow under open windows (darkens the canvas to ~#0F0D0D). Sampled from the canvas-2-folder-canvas mockup below the main window; not in the handoff table.
pub const WINDOW_SHADOW_A: u32 = 0x00000073;
/// How far a window body's shadow drops (artifact `.cwin-body`: `0 10px 28px`), design px.
pub const BODY_SHADOW_Y: f32 = 10.;
/// The blur of a window body's shadow (CSS blur radius: twice the Gaussian's sigma), design px.
pub const BODY_SHADOW_BLUR: f32 = 28.;
/// Deep shadow of a chat window in full screen (artifact `.cwin.maxed`: `rgba(0, 0, 0, .55)`).
pub const EXPANDED_SHADOW_A: u32 = 0x0000008C;
/// Focus control pill in the bottom bar (focus stage). Sampled from the canvas-5-focus-stage mockup at (1490,1910); not in the handoff table.
pub const FOCUS_PILL: u32 = 0x453833;
/// The lit Focus control under the pointer (`.pb-focus:hover`).
pub const FOCUS_PILL_HOVER: u32 = 0x4F413B;
/// Scrim over the canvas behind a modal field or sheet (misc-5: canvas #1A1817 dims to #0F0E0D).
pub const SCRIM_A: u32 = 0x00000070;
/// Dim over the menu behind the settings sheet (misc-7: #131211 lands on #0D0C0B).
pub const SCRIM_MENU_A: u32 = 0x0F0B_0AAD;
/// The dim of a sheet alone over the canvas (`.cm-root.cm-only`), a shade lighter.
pub const SCRIM_ONLY_A: u32 = 0x0F0B_0AA3;
/// A swatch's name over its colour in the type specimen example (white at 75%).
pub const SWATCH_LABEL_A: u32 = 0xFFFFFFC0;
/// Opacity of windows that recede in the focus stage: lands the mockup's titles on #8A8885.
pub const DIM_OPACITY: f32 = 0.55;
/// The composer's branch tab, which stands over the end of the messages (UX page `.cbranch`:
/// `top: -24px`).
pub const COMPOSER_TAB_H: f32 = 24.;
/// The words and controls of a composer nobody can type in (UX page `.ccomposer.off`).
pub const COMPOSER_OFF_OPACITY: f32 = 0.5;
/// A window of a chat that is not the selected one is recoloured to clay (UX page `.dim`): its tab
/// fill is `FRAME` (`--mute`), its words `CLAY_INK` (`--mute-ink`), its body border
/// `CLAY_HAIRLINE` and its controls `CLAY_CONTROL`.
/// A diff's "n unchanged lines" row (UX page `.dv-sep`).
pub const DIFF_GAP_INK: u32 = 0x706A66;
pub const DIFF_GAP_BG: u32 = 0x201C1B;
pub const CLAY_INK: u32 = 0x8F8076;
pub const CLAY_HAIRLINE: u32 = 0x2F2824;
pub const CLAY_CONTROL: u32 = 0x57524E;
/// The focus stage: everything but the focused window fades to this (UX page `.focus-stage`).
pub const STAGE_OPACITY: f32 = 0.18;

// ---- Metrics (design px) ----
/// The frame right of the canvas (UX page `.play { right: 18px }`).
pub const FRAME_THICKNESS: f32 = 18.0;
/// The frame above and below the canvas (UX page `.play { top: 12px; bottom: 12px }`).
pub const FRAME_TOP: f32 = 12.0;
pub const FRAME_RADIUS: f32 = 30.0;
/// The rail left of the canvas (UX page `.rail { width: 64px }`).
pub const RAIL_WIDTH: f32 = 64.0;
/// Rail button glyph: 16 px boxes give the mockups' 13.5–15 px marks (search 27, gear 30 px at 2x in canvas-1 and the 2026-11-27 reading mockup, since removed).
pub const RAIL_GLYPH: f32 = 16.0;
/// Window body corners (artifact `.cwin-body { border-radius: 0 12px 12px 12px }`).
pub const WINDOW_RADIUS: f32 = 12.0;
/// Window body border, design px: it zooms with the canvas (artifact `.cwin-body`, 2px).
pub const WINDOW_BORDER: f32 = 2.0;
pub const DOT_GRID: f32 = 24.0;
pub const LINE_ATTACHMENT_WIDTH: f32 = 2.5;
pub const LINE_BRANCH_WIDTH: f32 = 2.;
/// Tab heights: selected window, other windows, stacked folders (their step is `STACK_STEP`).
/// The selected tab is the artifact's `.play .ctab { height: 50px }` (measured 50 world px in
/// Chromium, 2026-12-11; canvas-1 had 46). The artifact draws every window's tab at 50; here the
/// other windows keep canvas-1's smaller tab, so the selected one stands out.
pub const TAB_SELECTED: f32 = 50.0;
pub const TAB_WINDOW: f32 = 31.0;
/// A window tab's fill: the selected window's brick, every other one's grey (UX page
/// `.ctab-bg path`; no outline on either).
pub const TAB_SELECTED_FILL: u32 = BRICK;
pub const TAB_UNSELECTED_FILL: u32 = 0x3A3533;
/// A chat's or branch's age on its tab (UX page `.bw-meta[data-s="idle"]`: `#E3C9C1` at .8).
pub const TAB_AGE: u32 = 0xE3C9C1;
pub const TAB_AGE_OPACITY: f32 = 0.8;
/// A window control (`-`, the arrows, x): 13 px glyph in a 4 px padded box, radius 5, that
/// fills on hover (UX page `.cwin-ctl button`, hover `#2A2928` warmed).
pub const WIN_CTL_GLYPH: f32 = 13.0;
pub const WIN_CTL_PAD: f32 = 4.0;
pub const WIN_CTL_RADIUS: f32 = 5.0;
pub const WIN_CTL_HOVER: u32 = 0x2D2826;
/// The top of a chat's message list: a band that never scrolls, then the fade the messages
/// scroll under (UX page `.cwin-bar { height: 14px }`, `.cwin-msgs` mask to 28 px).
pub const LIST_BAND: f32 = 14.0;
pub const LIST_FADE: f32 = 28.0;
/// The tab of a window tiled in a section (`.insec .ctab`).
pub const TILE_TAB: f32 = 26.0;
/// A section: its folder tab's height, its corner radius, its line and its title.
pub const SECTION_TAB: f32 = 32.0;
pub const SECTION_RADIUS: f32 = 22.0;
pub const SECTION_LINE_WIDTH: f32 = 1.5;
pub const TYPE_SECTION: f32 = 13.5;
pub const TAB_STACK: f32 = 34.0;
pub const STACK_STEP: f32 = 38.0;
/// Prose line height, relative to the text size (UX page `.cwin .prose { line-height: 1.58 }`).
pub const PROSE_LINE: f32 = 1.58;
/// A message of yours (UX page `.cwin .bubble`): 15 px text at 1.45, padded 10 / 16, radius 18,
/// on the warmed `#2B2A29`. Small windows scale it down with their type.
pub const TYPE_BUBBLE: f32 = 15.0;
pub const BUBBLE_LINE: f32 = 1.45;
pub const BUBBLE_PAD_X: f32 = 16.0;
pub const BUBBLE_PAD_Y: f32 = 10.0;
pub const BUBBLE_RADIUS: f32 = 18.0;
pub const BUBBLE_FILL: u32 = 0x2E2927;
/// A message's attempts switcher (UX page `.batt`, `attPos`): 6 px left of the bubble, centred
/// on the bubble's first 44 px; the bubble beside it keeps 118 px of the column clear.
pub const ATTEMPTS_BESIDE_GAP: f32 = 6.0;
pub const ATTEMPTS_ALIGN_H: f32 = 44.0;
pub const ATTEMPTS_ROOM: f32 = 118.0;
/// An edited reply's toggle (UX page `.rmark`): lit `#C9A27E` on `#2A2625` while the edit
/// shows, `#34302E` under the pointer (warmed).
pub const RMARK_ON: u32 = 0xC9A27E;
pub const RMARK_ON_FILL: u32 = 0x2A2624;
pub const RMARK_HOVER: u32 = 0x35302E;
/// Margin attachment chip (canvas-1: 26 px, 4 px apart).
pub const ATTACH_SIZE: f32 = 26.0;
pub const ATTACH_GAP: f32 = 4.0;

// ---- Type scale (CSS px at 1x), measured from the 2x mockups: cap height / 0.71 (Geist) ----
/// Top crumb "Permission timeouts" in canvas-1-workbench.png: text width 144 px at 1x (re-measured; the cap-height estimate gave 16). Regular for the path, medium for the current part.
pub const TYPE_CRUMB: f32 = 15.0;
/// A chat's or branch's tab title (UX page `.play .ctab`: 18.5 px at 800; drawn in Geist
/// Bold, the heaviest bundled face).
pub const TYPE_WINDOW_TITLE: f32 = 18.5;
/// Tab status pill on the selected tab: height, corner radius, text (Geist Mono medium) and
/// the dot before it. Other tabs are lower, so theirs is the `_SMALL` set.
pub const TAB_PILL: f32 = 23.0;
pub const TAB_PILL_RADIUS: f32 = 12.0;
pub const TYPE_TAB_PILL: f32 = 12.0;
pub const TAB_PILL_DOT: f32 = 6.0;
pub const TAB_PILL_SMALL: f32 = 19.0;
pub const TYPE_TAB_PILL_SMALL: f32 = 11.0;
pub const TAB_PILL_DOT_SMALL: f32 = 5.0;
/// Status pill in a menu table row (preview `.cm-pill` 5KNw: 20 px, radius 5, 11.5 px mono).
pub const ROW_PILL: f32 = 20.0;
pub const ROW_PILL_RADIUS: f32 = 5.0;
pub const TYPE_ROW_PILL: f32 = 11.5;
/// Message text "Show permission requests..." and replies in canvas-1-workbench.png (cap ~20 px at 2x). Regular.
pub const TYPE_BODY: f32 = 14.0;
/// Section label "Main thread", "Context" in canvas-1-workbench.png (cap 18 px at 2x). Regular; also menu rows and "Pick up where you left off" (cap 18).
pub const TYPE_LABEL: f32 = 13.0;
/// Tab meta "4 min ago" and counts in canvas-1-workbench.png (digit height 17 px at 2x). Regular.
pub const TYPE_META: f32 = 12.0;
/// Inline code `permission.respond` and diff lines in canvas-1-workbench.png (Geist Mono). Regular; medium for emphasis.
pub const TYPE_MONO_SMALL: f32 = 12.0;
/// "Home" in menu-1-home.png (cap 34 px at 2x). Semibold.
pub const TYPE_MENU_TITLE: f32 = 24.0;
/// Workspace table row "eecs482-p4-fs" in menu-4-organize.png: text width 97.5 px at 1x (re-measured; the cap-height estimate gave 13). Regular, name column medium.
pub const TYPE_TABLE_ROW: f32 = 14.0;

/// Text inside unselected windows (bubble, paragraph, reply placeholder), canvas-1 "Survive a daemon restart" window.
pub const TYPE_SMALL_WINDOW: f32 = 11.0;
/// Inline code, permission command, decided-row command (Geist Mono), canvas-1 / misc-6.
pub const TYPE_MONO_CODE: f32 = 12.5;
/// Default control label (buttons, selection bar), menu-4 "Move to" at 32 px tall.
pub const TYPE_CONTROL: f32 = 12.7;
/// Large control label ("New").
pub const TYPE_CONTROL_LARGE: f32 = 14.0;
/// Segmented toggle label.
pub const TYPE_SEGMENT: f32 = 12.3;
/// Mode tag letter (Geist Mono), in its MODE_TAG square.
pub const TYPE_MODE_TAG: f32 = 12.0;
/// Mode tag square side.
pub const MODE_TAG: f32 = 22.0;
/// Keycap label (Geist Mono).
pub const TYPE_KEYCAP: f32 = 11.0;

/// Tool line and diff gutter text (Geist Mono), canvas-1 "Edit src/settings.rs".
pub const TYPE_MONO_TINY: f32 = 10.5;
/// Tool line in a thread (Geist Mono): canvas-1 "src/settings.rs" is 83.5 px wide.
pub const TYPE_TOOL_LINE: f32 = 9.4;

/// Tool line in a main-thread window (Geist Mono; UX page `.tgroup, .tcmd { font: 13px }`).
/// Small windows use TYPE_TOOL_LINE.
pub const TYPE_TOOL_ROW: f32 = 13.0;
/// The size the tool row's page metrics are given at (`tool_row` scales them by its size).
pub const TOOL_ROW_TYPE: f32 = 13.0;
/// A running tool's ring (UX page `.tspin`): 9 px, its track warmed `#4A4744`.
pub const TOOL_SPIN: f32 = 9.0;
pub const TOOL_SPIN_TRACK: u32 = 0x4C4643;
/// A failed tool: the cross (`.tst.bad`) and its verb and target (`.tcmd.failed .tk, .ta`).
pub const TOOL_BAD: u32 = 0xE07A5F;
pub const TOOL_FAILED_TEXT: u32 = 0xE9B4A4;
/// What you said with a denial, under its tool line (`.tperm-said`, warmed `#C9BBB5`).
pub const TOOL_SAID: u32 = 0xC4BDB5;
/// The fold dash's hover fill (`.tfold:hover`, warmed `#3A3836`).
pub const TOOL_FOLD_HOVER: u32 = 0x3C3735;
/// A minimised tool line's wrench after its sentence (UX page `.twr`): 22 x 20, 2 px left
/// margin, lit (and under the pointer) on the warmed `#2B2A29` with its icon in [`ACCENT_TEXT`].
pub const TOOL_WRENCH_W: f32 = 22.0;
pub const TOOL_WRENCH_H: f32 = 20.0;
pub const TOOL_WRENCH_GAP: f32 = 2.0;
pub const TOOL_WRENCH_HOVER: u32 = 0x2E2927;
/// Their time and mark at the sentence's right end (`.ptail`, `.ttail`): 12 px mono, 9 px
/// apart, the mark 14 px wide; the sentence keeps the tail's width and 14 px more clear.
pub const TOOL_TAIL_TYPE: f32 = 12.0;
pub const TOOL_TAIL_GAP: f32 = 9.0;
pub const TOOL_TAIL_MARK_W: f32 = 14.0;
pub const TOOL_TAIL_ROOM: f32 = 14.0;
/// What else sits after a reply's last word: the Progress note (`.tplan-in { margin-left:
/// 8px }`, its button padded 0 4) and an edited reply's toggle (`.rmark { margin-left: 6px }`).
pub const PLAN_NOTE_INLINE_GAP: f32 = 8.0;
pub const PLAN_NOTE_INLINE_PAD: f32 = 4.0;
pub const RMARK_GAP: f32 = 6.0;
/// A failed turn's line (UX page `.terr`): the alert, the word, Retry's outline and hover fill
/// (warmed `#3A3735`, `#2B2A29`).
pub const FAILED_ICON: u32 = 0xD9736A;
pub const FAILED_WORD: u32 = 0xE08A7E;
pub const FAILED_RETRY_LINE: u32 = 0x3B3634;
pub const FAILED_RETRY_HOVER: u32 = 0x2E2927;
/// "stopped · 12s" (UX page `.tdur.stopped`, warmed `#B8ABA5`).
pub const STOPPED_TEXT: u32 = 0xB3ADA5;
/// "Progress" on a plan's note in the chat (UX page `.tplan .tk`, warmed `#C9C7C2`).
pub const PLAN_NOTE_LEAD: u32 = 0xCCC6BE;
/// The permission card (UX page `.tperm`, warmed): its warm dark red fill and outline, its text,
/// the command chip's fill (`rgba(0,0,0,.25)`, cream text), the muted labels and countdown
/// (`#B8ABA5`), and the hover fill of its buttons. Set 19 px in, under the tool line it stops.
pub const PERM_CARD_BG: u32 = 0x272221;
pub const PERM_CARD_LINE: u32 = 0x5A3A32;
pub const PERM_CARD_TEXT: u32 = 0xE5DFD6;
pub const PERM_CODE_BG: u32 = 0x00000040;
pub const PERM_MUTED: u32 = 0xB3ADA5;
pub const PERM_HOVER: u32 = 0x00000040;
pub const PERM_INDENT: f32 = 19.;
/// From the box of that line to the card: 21 px from its text, as in the page.
pub const PERM_UNDER_TOOL: f32 = 2.;
/// The card's text (13.5 px), its command chip (12.5 px mono) and its key buttons (12.5 px).
pub const TYPE_PERM: f32 = 13.5;
/// A card's line height (UX page `.tperm { font: 13.5px/1.45 }`).
pub const PERM_LINE: f32 = 1.45;
/// The countdown's drop to sit on the title's baseline (UX page `.tperm-q { align-items: baseline }`).
pub const PERM_TIME_DROP: f32 = 3.;
pub const TYPE_PERM_CODE: f32 = 12.5;
pub const TYPE_PERM_KEY: f32 = 12.5;
/// A question card's answers (UX page `.tq .tq-opts button`, warmed `#D9CCC6`).
pub const QUESTION_OPTION: u32 = 0xD4CEC5;
/// A permission card's diff (UX page `.tperm-diff`, warmed): its fill, the `+` and `−` signs,
/// and the "… N more lines" note.
pub const PERM_DIFF_BG: u32 = 0x1C1817;
pub const PERM_DIFF_ADD: u32 = 0x8FBF7F;
pub const PERM_DIFF_DEL: u32 = 0xE07F72;
pub const PERM_DIFF_MORE: u32 = 0x706A66;
pub const PERM_DIFF_ADD_BG: u32 = 0x8FBF7F17;
pub const PERM_DIFF_DEL_BG: u32 = 0xE07F7217;
/// Its lines (12 px mono, 1.55) and the "… N more lines" note (11.5 px).
pub const TYPE_PERM_DIFF: f32 = 12.;
pub const TYPE_PERM_MORE: f32 = 11.5;
/// The floating plan card (UX page `.cprog`, warmed): 300 px at most, a 94 % fill, its outline
/// and shadow; the ring's track and the green of done; muted text (done steps, the chevron,
/// Dismiss); the Pin button's fill and hover. Its head is 12.5 px, its steps 13.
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
/// Room the floating plan card keeps above the first message (`.cwin-msgs { padding-top: 46px }`).
pub const PLAN_FLOAT_ROOM: f32 = 46.;

/// How long a turn took, under its reply (Geist Mono; owner's preview `.tdur`). Small windows
/// use TYPE_TOOL_LINE.
pub const TYPE_TURN_TIME: f32 = 11.5;
/// The room a finished turn's time takes under its reply (UX page `.tdur`: its 31 px box less its
/// -18 / -8 px margins, plus the 20 px column gap it adds): finished turns stand 25 px further
/// apart than other messages.
pub const TURN_TIME_ROOM: f32 = 25.;
/// How far under its reply a finished turn's time starts (`.tdur`: -18 px margin, 8 px padding
/// after the 20 px gap).
pub const TURN_TIME_DROP: f32 = 10.;

/// Diff code and gutter (Geist Mono): 6.5 px per character in canvas-1 / canvas-4.
pub const TYPE_MONO_DIFF: f32 = 11.0;
/// Meta text on unselected tabs ("1 h ago", "p. 4").
pub const TYPE_TAB_META: f32 = 11.0;
/// Description line of a setting row (misc-7).
pub const TYPE_SETTING_DESC: f32 = 12.6;

pub const WEIGHT_REGULAR: FontWeight = FontWeight::NORMAL;
pub const WEIGHT_MEDIUM: FontWeight = FontWeight::MEDIUM;
pub const WEIGHT_SEMIBOLD: FontWeight = FontWeight::SEMIBOLD;
pub const WEIGHT_BOLD: FontWeight = FontWeight::BOLD;

/// Interface font family.
pub fn ui_font() -> gpui::SharedString {
    crate::fonts::UI_FAMILY.into()
}

/// Mono font family.
pub fn mono_font() -> gpui::SharedString {
    crate::fonts::MONO_FAMILY.into()
}

// ---- Window close slot, crumb caret, chat switcher ----
/// Tab-row room the close / delete control of a chat or branch window takes (glyph + gap).
pub const WIN_CLOSE_SLOT: f32 = 26.;
/// The crumb's chat-switcher caret (design px).
pub const CRUMB_CARET: f32 = 10.;
/// How far the caret's box reaches back over the gap to the title.
pub const CRUMB_CARET_PULL: f32 = 6.;
/// A branch other than main in the crumb (`--sage-soft`), and its widest (`.pcrumb .br`).
pub const CRUMB_BRANCH: u32 = 0xA9BA9B;
pub const CRUMB_BRANCH_MAX_W: f32 = 170.;
/// The caret's button, and its ground under the pointer or while the chat list is open
/// (`.pcrumb .car`); the title under the pointer (`.pcrumb .tt:hover`).
pub const CRUMB_CARET_BOX: f32 = 18.;
pub const CRUMB_CARET_RADIUS: f32 = 6.;
pub const CRUMB_CARET_BG: u32 = 0x3D302B;
pub const CRUMB_CARET_LIT: u32 = 0xECEBE7;
pub const CRUMB_TITLE_HOVER: u32 = 0xFFFFFF;
/// The crumb's chat switcher (`.chsw`): narrowest it goes, a row's dot, the room its state word
/// keeps at the right, its resting and cursor-row ink and fill, and the shadow under it.
pub const SWITCHER_MIN_W: f32 = 300.;
pub const SWITCHER_DOT: f32 = 8.;
pub const SWITCHER_STATUS_W: f32 = 74.;
pub const SWITCHER_INK: u32 = 0xBBB4AD;
pub const SWITCHER_ROW_ON: u32 = 0x3D302B;
pub const SWITCHER_SHADOW_A: u32 = 0x00000059;
/// Where the list hangs: its top is this far below the canvas top (`.chsw { top: 46px }`).
pub const SWITCHER_TOP: f32 = 46.;

// ---- Side popouts: radials, btw panel, btw history ----
/// Side popouts (btw panel, btw history, hover radials): background (the
/// preview's `--rad-bg`), the light grey hairline every popout has, the hairline while the
/// panel's text box has the focus.
pub const POPOUT_BG: u32 = 0x221E1D;
pub const POPOUT_LINE: u32 = 0x3B3634;
pub const POPOUT_LINE_FOCUS: u32 = 0x5C5652;
/// Popout hairline width (design px).
pub const POPOUT_LINE_W: f32 = 2.;
/// Muted count badge and its text.
pub const RADIAL_BADGE: u32 = 0x3A3533;
pub const RADIAL_BADGE_TEXT: u32 = 0xCCC6BE;
/// Hover radial trigger zone (design px): its width and its gap from the window edge.
pub const RADIAL_ZONE: f32 = 28.;
pub const RADIAL_ZONE_GAP: f32 = 6.;
/// btw panel (a left popup): its text box (rest / focused), a plain button, the "Pin to View"
/// button (brick on cream), the answer text, the small note.
pub const BTW_INPUT: u32 = 0x2C2725;
pub const BTW_INPUT_FOCUS: u32 = 0x302B29;
pub const BTW_BUTTON: u32 = 0x3C3735;
pub const BTW_PIN: u32 = 0xB4473A;
pub const BTW_PIN_TEXT: u32 = 0xF1E3C8;
pub const BTW_ANSWER: u32 = 0xDED8CF;
pub const BTW_NOTE: u32 = 0x908983;
/// Where the panel's bottom sits above the chat window's bottom (`posSide`: it grows upward).
pub const BTW_LIFT: f32 = 130.;
/// btw history list (`.hl-*`): row hover, the open row, the one-line answer, the sage
/// "→ branch" tag (fill, ink, size), an action's hover and size (`.hl-a button`), Delete's text.
pub const HISTORY_ROW_HOVER: u32 = 0x2E2927;
pub const HISTORY_ROW_OPEN: u32 = 0x1D1918;
pub const HISTORY_ANSWER: u32 = 0xA8A19A;
pub const HISTORY_TAG: u32 = 0x7F8F72;
pub const HISTORY_TAG_TEXT: u32 = 0x1B1716;
pub const HISTORY_TAG_FONT: f32 = 11.5;
pub const HISTORY_ACTION_HOVER: u32 = 0x373230;
pub const TYPE_BTW_ACTION: f32 = 12.5;
pub const HISTORY_DELETE: u32 = 0xE0A08C;

// ---- View windows, the Views list, left popups ----
/// A View's window tab and the selected View's.
pub const VIEW_TAB: u32 = 0x3A3533;
pub const VIEW_TAB_PICKED: u32 = 0x4A4542;
/// A View's tab strip (the frame's fill) and its code body (and the shown tab's chip).
pub const VIEW_STRIP: u32 = 0x2E2927;
pub const VIEW_CODE: u32 = 0x1F1D1C;
/// View link lines: linked (solid), unlinked (dotted), and the chain's hover preview (dashed).
pub const VIEW_LINK_ON: u32 = 0x8D8781;
pub const VIEW_LINK_OFF: u32 = 0x4A4542;
/// Dash and gap of the unlinked (dotted) and preview (dashed) View lines, design px.
pub const VIEW_DOT: (f32, f32) = (2., 6.);
/// The Views list (`.vl-r`): a row's dots (an open View's lit, the rest dim), its name's size.
pub const VIEWS_DOT_OPEN: u32 = 0xACA69F;
pub const VIEWS_DOT_IDLE: u32 = 0x5A5450;
pub const VIEWS_ROW_TEXT: f32 = 13.5;
/// A left popup's close button on hover (`.cside-x:hover`).
pub const LEFT_POPUP_X_HOVER: u32 = 0x2E2927;
/// A left popup's head tag (`.cside-tag`: 700 15px).
pub const TYPE_LEFT_POPUP_TAG: f32 = 15.;
/// The tool panel's rows (`.tp-item`: 12.5 px mono).
pub const TYPE_TOOL_PANEL: f32 = 12.5;
/// Narrower than this (canvas px) a View's diff stacks its rows instead of side by side.
pub const VIEW_DIFF_STACK_W: f32 = 480.;

// H2b: the Hub sidebar (docs/artifact/menu.css)
/// The soft keycap: no outline, a raised fill (`.cm-status .h .cm-kbd`, the `? keys` hint).
pub const KEYCAP_SOFT: u32 = 0x302B29;
/// Keyboard focus ring on the New button: a gap in the app's dark, then the text colour
/// (`.cm-new.kfoc`: `0 0 0 2px #151413, 0 0 0 4px text`).
pub const FOCUS_RING_GAP: u32 = 0x171312;
/// The Canvas row's mark (`.cm-cmark`): the brick of the brand, a step lighter.
pub const CANVAS_ROW_MARK: u32 = 0xC2553F;
/// The Hub toast's drop shadow (`.cm-toast`: `0 10px 24px rgba(0,0,0,.4)`); its fill is
/// [`WINDOW`], its 2 px outline [`POPOUT_LINE`].
pub const TOAST_SHADOW_A: u32 = 0x00000066;
/// The toast's bottom edge above the Hub's (design px).
pub const TOAST_BOTTOM: f32 = 62.;
/// The Hub's wordmark "clerse" beside the mark (`.cm-brand b`: 600 16.4px).
pub const TYPE_BRAND: f32 = 16.4;
/// The Hub's search placeholder ("Search Recent", `.cm-search` 13.5px).
pub const TYPE_SEARCH_HINT: f32 = 13.5;

// H3: the Hub list (docs/artifact/menu.css)
/// A canvas name in the list (`.cm-tr .nm`: 500 13.8px).
pub const TYPE_TABLE_NAME: f32 = 13.8;
/// The list's head "All canvases" (`.cm-tbl-head`, 13.2px hint; its count is mono 12 faint).
pub const TYPE_LIST_HEAD: f32 = 13.2;
/// The empty list's second line ("Open a folder to start your first chat.", `.cm-empty .s`).
pub const TYPE_EMPTY_SUB: f32 = 12.5;
/// The filter field's caret (`.cm-sinput` caret-color #c9553f): the brick of the cursor row's
/// waiting pill.
pub const SEARCH_CARET: u32 = PILL_ROW_WAITING_CURSOR;
/// A cut row until it is pasted (`.cm-tr.cut`).
pub const CUT_OPACITY: f32 = 0.42;
/// The Hub page's line height (menu.css `body`: 1.3) where stacked lines must land where the
/// preview's do (the empty list's message and its line); [`text`](crate::components::text)
/// sets 1.25.
pub const HUB_LINE_HEIGHT: f32 = 1.3;
/// A marked row's dot (`.cm-tr .mk`): 5 px, 4 px in from the row's left edge.
pub const MARK_DOT: f32 = 5.;
pub const MARK_DOT_LEFT: f32 = 4.;

// H7a: the settings sheet (docs/artifact/menu.css)
/// The current section in the settings nav: accent at 22% over the nav's own fill
/// (`.cm-sl .sn.cur`: `color-mix(in srgb, accent 22%, transparent)`; .22 * 255 = 56 -> 0x38).
pub const SHEET_NAV_CURRENT_A: u32 = 0x8A4A3B38;
/// The dim under a keys sheet (`.cm-keys-wrap`: rgba(12,12,11,.35); .35 * 255 = 89 -> 0x59).
/// How far the canvas's keys sheet host stands off the window's bottom edge.
pub const KEYS_CANVAS_BOTTOM: f32 = 34.;
pub const KEYS_SCRIM_A: u32 = 0x0F0B0A59;
/// The keys sheet's drop shadow (`0 16px 40px -8px rgba(0,0,0,.55)`; .55 * 255 = 140 -> 0x8C).
pub const KEYS_SHADOW_A: u32 = 0x0000008C;
/// The keycap label on a keys sheet (`.cm-keys .cm-kbd`, Geist Mono).
pub const TYPE_KEYCAP_LARGE: f32 = 12.0;

// H7b: Settings > Permissions (docs/artifact/menu.css 383-415)
/// A page row with the keys (`.pm .srow.focus`: `--hl`, rgba(255,255,255,.045); .045 * 255 =
/// 11.5 -> 0x0B), rounded [`PAGE_ROW_RADIUS`]; its divider hides.
pub const PAGE_ROW_FOCUS_A: u32 = 0xFFFFFF0B;
pub const PAGE_ROW_RADIUS: f32 = 10.;
/// The open choice's menu (`.pm .ddm`): fill, its shadow (`0 14px 36px rgba(0,0,0,.45)`; .45 *
/// 255 = 115 -> 0x73), and an option under the cursor or the pointer (rgba(255,255,255,.06);
/// .06 * 255 = 15 -> 0x0F). Its outline is [`STATUS_RULE`] (`--rule`).
pub const CHOICE_MENU: u32 = 0x272221;
pub const CHOICE_SHADOW_A: u32 = 0x00000073;
pub const CHOICE_HOVER_A: u32 = 0xFFFFFF0F;
/// The menu's width and its top below the button's top (design px).
pub const CHOICE_MENU_W: f32 = 300.;
pub const CHOICE_MENU_TOP: f32 = 40.;
/// An always-allowed tool's row (`.pm .rule`: 52 high, the tool in mono 500 13.5px) and the
/// list's height before it scrolls (`.pm-rules`: max-height 208, four rows).
pub const RULE_ROW_H: f32 = 52.;
pub const TYPE_RULE_TOOL: f32 = 13.5;
pub const RULES_MAX_H: f32 = 208.;

// H7c: Settings > Usage (docs/artifact/menu.css 416-437; docs/artifact/icon-claude.svg)
/// Claude's brand mark colour (`docs/artifact/icon-claude.svg`).
pub const CLAUDE_BRAND: u32 = 0xD97757;
/// Provider header (`.cm-ulb`: 32 high), window row (`.srow.cm-urow`: 44 high), progress bar
/// (`.ubar`: 160x6, radius 3), and percentage column (`.srow .v`: 36 wide).
pub const USAGE_HEADER_H: f32 = 32.;
pub const USAGE_ROW_H: f32 = 44.;
pub const USAGE_BAR_W: f32 = 160.;
pub const USAGE_BAR_H: f32 = 6.;
pub const USAGE_BAR_RADIUS: f32 = 3.;
pub const USAGE_PCT_W: f32 = 36.;
/// The limit bars' own colours by agent (UX menu.css `.u-codex`, `.u-agy`; Claude's is
/// [`ACCENT_OUTLINE`]): Codex's two ends, Antigravity's four.
pub const CODEX_FROM: u32 = 0x5B8CFF;
pub const CODEX_TO: u32 = 0xA57BFF;
pub const ANTIGRAVITY_BLUE: u32 = 0x4285F4;
pub const ANTIGRAVITY_GREEN: u32 = 0x34A853;
pub const ANTIGRAVITY_YELLOW: u32 = 0xFBBC05;
pub const ANTIGRAVITY_RED: u32 = 0xEA4335;

/// The pill of a workspace's other agents (UX menu.css `.cm-agx`): 13 px marks 7 apart, padded 8
/// and 3, 10 right of the name, on [`PILL_DARK_A`].
pub const AGENTS_PILL_MARK: f32 = 13.;
pub const AGENTS_PILL_GAP: f32 = 7.;
pub const AGENTS_PILL_PAD_X: f32 = 8.;
pub const AGENTS_PILL_PAD_Y: f32 = 3.;
pub const AGENTS_PILL_LEFT: f32 = 10.;

// H7d: Settings > Cost (docs/artifact/menu.js 562-648, docs/artifact/menu.css 438-501; Claude only)
/// Faint horizontal gridlines at quarters behind the daily columns
/// (`.cs-cols`: `rgba(255,255,255,.05)`; .05 * 255 = 12.75 -> 0x0D).
pub const COST_GRIDLINE_A: u32 = 0xFFFFFF0D;
/// Day hover tooltip surface, border, and two-layer shadow (`.cs-tip`, menu.css 473).
pub const COST_TIP_BG: u32 = 0x272221;
pub const COST_TIP_BORDER: u32 = 0x373230;
pub const COST_TIP_SHADOW_A: u32 = 0x00000080;
pub const COST_TIP_SHADOW_NEAR_A: u32 = 0x0000004D;
/// Day-vs-average delta colours in the hover tooltip (`.cs-tip .ft .up` / `.dn`).
pub const COST_ABOVE: u32 = 0xE6957A;
pub const COST_BELOW: u32 = 0x8FD3B6;
/// Non-hovered columns dim while the pointer sits on the plot (`.cs-plot:hover .cs-col`).
pub const COST_DIM_OPACITY: f32 = 0.55;
/// Cost page typography (design px, menu.css 440-498).
pub const TYPE_COST_BIG: f32 = 36.;
pub const TYPE_COST_TOK: f32 = 18.;
pub const TYPE_COST_TIP_TOTAL: f32 = 17.;
pub const TYPE_COST_SMALL: f32 = 11.5;
pub const TYPE_COST_SUB: f32 = 11.;
pub const TYPE_COST_YMAX: f32 = 10.5;
/// Cost page geometry (design px, menu.css 442-498, menu.js 49, 596, 643).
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

// H6: the Waiting sheet (docs/artifact/menu.css 259-344, `.wt`)
/// The sheet's drop shadow (`0 24px 60px -12px rgba(0,0,0,.6)`; .6 * 255 = 153 -> 0x99).
pub const WAIT_SHADOW_A: u32 = 0x00000099;
/// A row under the pointer (`.wr:hover`).
pub const WAIT_ROW_HOVER: u32 = 0x211D1C;
/// The selected row's body (`.wr.sel`); its header is [`ACCENT`].
pub const WAIT_ROW_OPEN: u32 = 0x201C1A;
/// The selected row's place text (`.wr.sel .wr-w`).
pub const WAIT_PLACE_ON_ACCENT: u32 = 0xF3E1DA;
/// The selected row's clock, and the lit part of an edit or fetch line (`.wr.sel .wr-t`,
/// `.full .hi`).
pub const WAIT_LIT: u32 = 0xF6D9CC;
/// A row's clock and a button's label (`.wr-t`, `.wb`).
pub const WAIT_MUTED: u32 = 0xB3ADA5;
/// The countdown: its bar, a clock under a minute, and the code box's operators (`.bar i`,
/// `.wr-t.soon`, `.full .op`).
pub const WAIT_COUNTDOWN: u32 = 0xE07A5F;
/// The bar's track and a button under the pointer (rgba(0,0,0,.25); .25 * 255 = 64 -> 0x40).
pub const WAIT_TRACK_A: u32 = 0x00000040;
/// Why Claude asks, and a keycap's label (`.wr-q`, `.wb kbd`).
pub const WAIT_REASON: u32 = 0xE5DFD6;
/// A button's keycap (`.wb kbd`); the primary's is [`MODE_REQUEST`] with [`MODE_REQUEST_TEXT`].
pub const WAIT_KBD: u32 = 0x45403D;
/// The code box (`.full`); its outline is [`STATUS_RULE`].
pub const WAIT_CODE: u32 = 0x191514;
/// The code box's Copy button (`.full .cp`).
pub const WAIT_COPY: u32 = 0x25201F;
/// The Copy button under the pointer (`.wtsheet .full .cp:hover`).
pub const WAIT_COPY_HOVER: u32 = 0x2C2726;
/// Shell colours in the code box (`.s-fl`, `.s-st`, `.s-va`, `.s-cm`); a command word is
/// [`CREAM`], a keyword [`ACCENT_TEXT`].
pub const WAIT_FLAG: u32 = 0xA9BA9B;
pub const WAIT_STRING: u32 = 0xD9A97A;
pub const WAIT_VAR: u32 = 0xC9A3C9;
pub const WAIT_COMMENT: u32 = 0x706A66;
/// The reply box (rgba(0,0,0,.28); .28 * 255 = 71 -> 0x47) and its caption (`.rp-h`).
pub const WAIT_REPLY_A: u32 = 0x00000047;
pub const WAIT_CAPTION: u32 = 0x87807B;
/// Geometry (design px): the sheet's width cap and top, a row's header, the code box's height
/// before it caps (`capAll`: taller than 162 shows its first lines and "Show all").
pub const WAIT_W: f32 = 800.;
pub const WAIT_TOP: f32 = 72.;
pub const WAIT_ROW_H: f32 = 48.;
pub const WAIT_CODE_LINE: f32 = 20.;
/// Why it asks, above the code box (`.wr-q`).
pub const TYPE_WAIT_REASON: f32 = 13.5;

// C0: shared canvas pieces (docs/artifact/index.html)
/// Left popups (`.vlib`, `.cside`, `.tpanel`): fill (`#221E1D`), the dark their joins fade into
/// (`--pbg: #201F1E`, which is [`POPOUT_BG`]), the drop shadow (`drop-shadow(-10px 12px 18px
/// rgba(0,0,0,.35))`; .35 * 255 = 89 -> 0x59). The hairline is [`POPOUT_LINE`], or
/// [`POPOUT_LINE_FOCUS`] for the lighter border (btw, tool panel).
pub const LEFT_POPUP_BG: u32 = 0x221E1D;
pub const LEFT_POPUP_SHADOW_A: u32 = 0x00000059;
/// Left popup geometry (design px): width, how far it overlaps the chat, outer corner radius,
/// the concave joins' radius, padding (top, right, bottom, left) and the gap between rows.
pub const LEFT_POPUP_W: f32 = 300.;
pub const LEFT_POPUP_OVERLAP: f32 = 4.;
pub const LEFT_POPUP_RADIUS: f32 = 18.;
pub const LEFT_POPUP_JOIN: f32 = 20.;
pub const LEFT_POPUP_PAD: (f32, f32, f32, f32) = (12., 12., 12., 14.);
pub const LEFT_POPUP_GAP: f32 = 8.;

/// Arc fan radial (`.radial`, `.rbtn`): a round button's fill (`--raised`), its 1.5 px outline
/// (`--hairline`), hover (`#353331`), lit fill and outline (`.rbtn.on`: `#3A3836`, `#5C5652`),
/// its shadow (`0 8px 16px rgba(0,0,0,.35)`), and the badge's outline (`--canvas`). Badge fills
/// are [`RADIAL_BADGE`] / [`RADIAL_BADGE_TEXT`].
pub const FAN_BUTTON_FILL: u32 = 0x2C2725;
pub const FAN_BUTTON_LINE: u32 = 0x3B3634;
pub const FAN_BUTTON_HOVER: u32 = 0x373230;
pub const FAN_BUTTON_ON: u32 = 0x3C3735;
pub const FAN_BUTTON_ON_LINE: u32 = 0x5C5652;
pub const FAN_BUTTON_SHADOW_A: u32 = 0x00000059;
pub const FAN_BADGE_LINE: u32 = 0x161211;
/// Fan geometry (design px): the bump is a cap of a `FAN_BUMP_DISC` radius disc centred
/// `FAN_BUMP_INSET` inside the window edge, with `FAN_BUMP_JOIN` concave joins; buttons sit on an
/// arc of `FAN_RADIUS` at +-`FAN_ANGLE_DEG`; button and glyph size; the hit half-disc's radius.
pub const FAN_BUMP_DISC: f32 = 40.;
pub const FAN_BUMP_INSET: f32 = 10.;
pub const FAN_BUMP_JOIN: f32 = 10.;
pub const FAN_RADIUS: f32 = 74.;
pub const FAN_ANGLE_DEG: f32 = 42.;
/// The same with three buttons, and with four.
pub const FAN_ANGLE_3_DEG: f32 = 50.;
pub const FAN_ANGLE_4_DEG: f32 = 66.;
pub const FAN_BUTTON: f32 = 36.;
pub const FAN_BUTTON_LINE_W: f32 = 1.5;
pub const FAN_GLYPH: f32 = 17.;
pub const FAN_HIT_R: f32 = 108.;
/// A picture's thumbnail in an attachment chip (`.cchip img`), design px: its side, its corners.
pub const CHIP_THUMB: f32 = 18.;
pub const CHIP_THUMB_RADIUS: f32 = 4.;
/// A file of a message already sent (`.bfile`: `#353331`), and its picture (`.bfile.img img`),
/// design px: the most it is wide and high, its corners.
pub const SENT_FILE_FILL: u32 = 0x373230;
pub const SENT_PICTURE: (f32, f32) = (220., 160.);
pub const SENT_PICTURE_RADIUS: f32 = 6.;
/// The name under a sent picture.
pub const TYPE_SENT_PICTURE: f32 = 11.;
/// Suggestion list bulging out of the composer (`.cpop.csug`): fill (the box's, which is focused
/// while the list is open, so no seam shows), a row under
/// the pointer or the cursor (`#3A3836`), a row's text (`#C9C7C2`; the typed match is
/// [`ACCENT_TEXT`], the right-hand note [`TEXT_HINT`]).
pub const SUGGEST_BG: u32 = PILL_FOCUS;
pub const SUGGEST_ROW_ON: u32 = 0x3C3735;
pub const SUGGEST_TEXT: u32 = 0xCCC6BE;
/// Geometry (design px): inset from the composer's right edge, min width, room kept free on
/// the composer's left (`max-width: calc(100% - 110px)`), top corner radius, the concave joins,
/// padding (top, right, bottom, left), a row's height (derived: 6 rows and their 1 px gaps
/// fill the list's `max-height: 168px`), the gap between rows, how many rows show before it
/// scrolls, a row's corner radius and padding (`.cpop button`: 6 px, `5px 9px` in the list).
pub const SUGGEST_RIGHT: f32 = 34.;
/// The composer's `+` menu (page `#pop-plus`): its width, and how far it stands left of and
/// above the `+` button's corner.
pub const ATTACH_MENU_W: f32 = 213.;
pub const ATTACH_MENU_NUDGE: (f32, f32) = (-10., 6.);
pub const SUGGEST_MIN_W: f32 = 300.;
pub const SUGGEST_KEEP_LEFT: f32 = 110.;
pub const SUGGEST_RADIUS: f32 = 12.;
pub const SUGGEST_JOIN: f32 = 14.;
pub const SUGGEST_PAD: (f32, f32, f32, f32) = (6., 6., 4., 6.);
pub const SUGGEST_ROW_H: f32 = 29.;
/// The rows' viewport at its tallest (page `.csug-list` max-height): the sixth row is cut.
pub const SUGGEST_LIST_MAX_H: f32 = 168.;
pub const SUGGEST_ROW_GAP: f32 = 1.;
pub const SUGGEST_MAX_ROWS: usize = 6;
pub const SUGGEST_ROW_RADIUS: f32 = 6.;
pub const SUGGEST_ROW_PAD: (f32, f32) = (5., 9.);
/// The list box showing a message instead of rows (`.csug-msg`: `padding: 7px 10px`, 13 px,
/// [`TEXT_SECONDARY`]): padding (vertical, horizontal), text size, line height.
pub const SUGGEST_MSG_PAD: (f32, f32) = (7., 10.);
pub const SUGGEST_MSG_SIZE: f32 = 13.;
pub const SUGGEST_MSG_LINE: f32 = 19.5;
/// How long the list takes to close (the window drops it then).
pub const SUGGEST_CLOSE_MS: u64 = crate::motion::SUGGEST_OUT.ms;

/// Counter `‹ n/N ›` (`.batt`): its text and arrows (`#8D8A85`), an arrow under the pointer
/// (`#2B2A29`, text [`TEXT`]).
pub const ATTEMPTS_TEXT: u32 = 0x908983;
pub const ATTEMPTS_HOVER: u32 = 0x2E2927;
/// A branch's message that is not sent yet, shown in place (`.bdraft`): its text (`#8D8A85`) and
/// its 1 px line.
pub const UNSENT_TEXT: u32 = 0x908983;
pub const UNSENT_LINE: u32 = 0x3B3634;

// ---- "also edited in X" warning (M55; ux.html .alsoin, .tsw, .bw-warn) ----
/// The amber of the warning line, and of the disc behind its triangle.
pub const WARN_AMBER: u32 = 0xE3A857;
/// Its hover.
pub const WARN_AMBER_HOVER: u32 = 0xF2C27E;
/// The triangle on the amber disc.
pub const WARN_ON_AMBER: u32 = 0x3A2410;

// ---- branch point chip in a branch tile's tab (M51; ux.html .bw-turn) ----
/// Its fill (black, .22), and on hover (.38).
pub const BRANCH_CHIP_FILL_A: u32 = 0x00000038;
pub const BRANCH_CHIP_HOVER_A: u32 = 0x00000061;
/// Its arrow.
pub const BRANCH_CHIP_ICON: u32 = 0xEFE3D7;
/// The message a branch point jumped to, lit for a moment (ux.html .bflash).
pub const MESSAGE_FLASH: u32 = 0x403B39;
/// The message j / k picked (ux.html `.msel`, #77736E there): the app's hint grey.
pub const MESSAGE_MARK: u32 = TEXT_HINT;
/// Geometry (design px): row height, arrow button, count width, gap from the message's right
/// edge (where retry / edit / copy show on hover), and a disabled arrow's opacity.
pub const ATTEMPTS_H: f32 = 26.;
pub const ATTEMPTS_ARROW: f32 = 22.;
pub const ATTEMPTS_COUNT_W: f32 = 26.;
pub const ATTEMPTS_DISABLED_OPACITY: f32 = 0.35;

/// Retry / edit / copy under a message of yours (`.mact`, index.html 565-571): icon colour
/// (`#8D8A85`), a button under the pointer (`#2B2A29`, icon [`TEXT`]); 26 px buttons 2 px apart,
/// 14 px icons; hidden 260 ms after the pointer leaves the message (`hideMa`), 2 px under it.
pub const MSG_ACTION_TEXT: u32 = 0x908983;
pub const MSG_ACTION_HOVER: u32 = 0x2E2927;
pub const MSG_ACTION: f32 = 26.;
pub const MSG_ACTION_GAP: f32 = 2.;
pub const MSG_ACTION_ICON: f32 = 14.;
pub const MSG_ACTIONS_DROP: f32 = 2.;
/// Extra room over a tool line that follows reply text, so the reply's action row does not sit on
/// it and read as the line's own (`.prose + .tgroup { margin-top: 14px }`).
pub const TOOL_AFTER_REPLY_ROOM: f32 = 14.;
pub const MSG_ACTIONS_HIDE_MS: u64 = 260;
/// Room under a message of yours for those buttons and the attempts pill (`.cwin .bubble
/// { margin-bottom: 12px }`), on top of the gap between messages.
pub const MSG_BUBBLE_MB: f32 = 12.;
/// The copy button's tick after a copy.
pub use crate::motion::MSG_COPIED_MS;
/// The bubble's edit form (`.bubble.editing`, `.bedit-acts` 571-578): at most 560 px wide; the
/// note in 12 px; Cancel / Save in 13 px ([`TEXT_SECONDARY`], under the pointer `#3A3836`); Save
/// on [`CREAM`] (`#F1E3C8`, under the pointer `#FFF3DC`) in `#1E1D1C`.
pub const MSG_EDIT_MAX_W: f32 = 560.;
pub const MSG_EDIT_NOTE_SIZE: f32 = 12.;
pub const MSG_EDIT_BUTTON_SIZE: f32 = 13.;
pub const MSG_EDIT_BUTTON_HOVER: u32 = 0x3C3735;
pub const MSG_EDIT_SAVE: u32 = CREAM;
pub const MSG_EDIT_SAVE_HOVER: u32 = 0xFFF3DC;
pub const MSG_EDIT_SAVE_TEXT: u32 = 0x201C1B;

/// Permission mode pill (`.cwin-ctl button.pmode`): the quiet look (`#262524` / `#A9A7A2`,
/// hover `#302E2D` / [`TEXT`]), and approvals off (Bypass: [`BRICK`] / [`CREAM`], hover `#C6523F`).
pub const MODE_PILL_BG: u32 = 0x292423;
pub const MODE_PILL_TEXT: u32 = 0xACA69F;
pub const MODE_PILL_HOVER: u32 = 0x322D2B;
pub const MODE_PILL_OFF_HOVER: u32 = 0xC6523F;
/// Geometry (design px): height, side padding, the mode dot.
pub const MODE_PILL_H: f32 = 22.;
pub const MODE_PILL_PAD: f32 = 9.;
pub const MODE_PILL_DOT: f32 = 6.;
/// Gap between the pill's dot and its word.
pub const MODE_PILL_GAP: f32 = 6.;

/// Image View tab (`.tv-img` checkerboard `#1D1C1B`/`#1A1918` 16 px period = 8 px squares,
/// `.tv-bar` mono label `#8D8A85`, Replace button `#2B2A29` / hover `#363433`;
/// `docs/artifact/index.html:748-753`).
pub const IMAGE_CHECK_A: u32 = 0x1F1B1A;
pub const IMAGE_CHECK_B: u32 = 0x1C1817;
pub const IMAGE_CHECK_CELL: f32 = 8.;
/// `.tv-img img`'s `box-shadow: 0 4px 14px rgba(0,0,0,.4)` colour (RGBA).
pub const IMAGE_SHADOW_A: u32 = 0x00000066;
pub const IMAGE_BAR_TEXT: u32 = 0x908983;
pub const IMAGE_BAR_BTN: u32 = 0x2E2927;
pub const IMAGE_BAR_BTN_HOVER: u32 = 0x3C3735;

/// A file card's syntax colours (`.sx-*`, `docs/artifact/ux.html` 925-935): comment, string,
/// keyword, type, macro, number, attribute, heading, the `$` prompt line, a passing test.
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
/// A file card's line (`.tp-body div`: 12 px mono on 1.6, 16 px side padding, a 26 px right-aligned
/// number, 14 px gap) and its text colour `#C9C7C2`.
pub const CODE_SIZE: f32 = 12.;
pub const CODE_LINE: f32 = 1.6;
pub const CODE_PAD_X: f32 = 16.;
pub const CODE_NUM_W: f32 = 26.;
pub const CODE_GAP: f32 = 14.;
pub const CODE_TEXT: u32 = 0xCCC6BE;
/// The line numbers of a file card.
pub const CODE_NUM: u32 = 0x5C5653;
/// A diff card's head (`.dv-head`): its fill, and the "new file" badge's fill (green at 14 %).
pub const DIFF_BADGE_BG: u32 = 0x8FBF7F24;
/// An empty image or file card (`.tv-blank`): the 200 px panel's fill and its words.
pub const BLANK_BG: u32 = 0x1C1817;
pub const BLANK_MIN_H: f32 = 200.;

/// A chat's description row (`.cdesc`, `docs/artifact/index.html:5156-5168`): 12.5 px type on a 1.45
/// line, 9 px above and 20 px beside it; the note after the text and the form's bar are 11 px;
/// the form's field (`#2A2927`, hairline border, focus border [`TEXT_FAINT`]) is two rows high.
pub const ABOUT_SIZE: f32 = 12.5;
pub const ABOUT_LINE: f32 = 1.45;
pub const ABOUT_NOTE_SIZE: f32 = 11.;
pub const ABOUT_PAD_TOP: f32 = 9.;
pub const ABOUT_PAD_X: f32 = 20.;
pub const ABOUT_FIELD_BG: u32 = 0x2D2826;
pub const ABOUT_FIELD_ROWS: f32 = 2.;
/// The description field's most rows before it scrolls (the artifact's textarea grows with
/// `field-sizing: content`; a cap keeps the messages from being pushed off the window).
pub const ABOUT_FIELD_MAX_ROWS: f32 = 6.;

/// The dot of what works now (`--st-live`).
pub const AGENT_DOT_LIVE: u32 = 0xC4553F;

// Menu and settings sheet colours that lived in `components::{menu, menu_shell}` (F1a).
/// Text on the cursor row (menu-1: #F7EEEA, a warm near-white).
pub const CURSOR_TEXT: u32 = 0xF5EFE6;
/// Soft shadow of the settings sheet: 50% black.
pub const SHEET_SHADOW_A: u32 = 0x00000080;
/// Left column of the settings sheet, a step darker than the sheet. Sampled from
/// the misc-7-settings-sheet mockup at (800,1200); not in the handoff table.
pub const SHEET_SIDE: u32 = 0x1A1615;
/// Sheet outline and card borders sampled from misc-7.
pub const SHEET_BORDER: u32 = 0x312C2A;
pub const SHEET_CARD_BORDER: u32 = 0x2F2A28;

// A section's Views window (UX page `.vpanel`, `.vpadd`, `.vpmin`, `.bmark`).
/// The Views window's frame: 2 px outline, its fill under the cards.
pub const VIEWS_WIN_BORDER: u32 = 0x3B3634;
pub const VIEWS_WIN_BORDER_W: f32 = 2.;
pub const VIEWS_WIN_BG: u32 = 0x131110;
/// Its corners: square top-left (where the tab stands), 12 elsewhere.
pub const VIEWS_WIN_RADIUS: f32 = 12.;
/// The + and fold buttons on the tab's right: 22 px, radius 6, glyph and hover.
pub const VIEWS_WIN_BTN: f32 = 22.;
pub const VIEWS_WIN_BTN_FG: u32 = 0xA9A7A2;
pub const VIEWS_WIN_BTN_HOVER_BG: u32 = 0x2B2A29;
/// The tab's label (700 13 px cream).
pub const VIEWS_WIN_LABEL: u32 = 0xF1E3C8;
pub const TYPE_VIEWS_WIN_LABEL: f32 = 13.;
/// The tab, or the row of tabs, leaves this much room on its right for the three buttons.
pub const VIEWS_WIN_TAB_KEEP: f32 = 92.;
/// A stack's row of tabs (`.ag-tabs .tf-t`): resting tabs a step lower and darker than the shown
/// one, which is the window's; in a section that is not selected the shown one is muted too.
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
/// The tail's length on the shown tab, and its scale on a resting one.
pub const STACK_TAIL: f32 = 31.;
pub const STACK_TAIL_REST: f32 = 0.7;
/// The row's end that stays free, to drag the whole place by.
pub const STACK_ROW_FREE: f32 = 22.;
/// A tab's x (`.tf-x`).
pub const STACK_X: f32 = 18.;
pub const STACK_X_HOVER_BG: u32 = 0x45403D;
/// The mark of an agent or a shell (`.ag-mk`): its disc, the turning square of a running one, and
/// the colours of a finished one (on the shown tab, elsewhere) and of a stopped one.
pub const SIDE_MARK: f32 = 15.;
pub const SIDE_MARK_EYE: f32 = 8.;
pub const SIDE_MARK_EYE_RADIUS: f32 = 2.5;
pub const TYPE_SIDE_MARK: f32 = 10.5;
pub const SIDE_DONE_SHOWN: u32 = 0xA9C9A4;
pub const SIDE_DONE: u32 = 0x8FB98A;
pub const SIDE_STOPPED: u32 = 0x8D8A85;
/// What is stuck, asks or failed, as text (`.hot`).
pub const SIDE_HOT_TEXT: u32 = 0xE8A48F;
/// The chip in the head of a chat or branch that has agents or shells (`.ag-chip`): its fill, under
/// the pointer or with its list open, its words, its square and that at rest. The rest is the mode
/// pill's.
pub const SIDE_CHIP_BG: u32 = 0x262524;
pub const SIDE_CHIP_ON: u32 = 0x38322F;
pub const SIDE_CHIP_TEXT: u32 = 0xA9A7A2;
pub const SIDE_CHIP_EYE: f32 = 7.;
pub const SIDE_CHIP_EYE_RADIUS: f32 = 2.;
pub const SIDE_CHIP_EYE_REST: u32 = 0x6F6C68;
/// Their list (`.ag-r`): its quiet text, a row under the pointer and the one whose tab shows.
pub const SIDE_NOTE: u32 = 0xA5A29D;
pub const SIDE_ROW_HOVER: u32 = 0x2B2A29;
pub const SIDE_ROW_ON: u32 = 0x1C1A19;
/// The facts under an agents window's head (`.ag-facts`): the line below them, and its steps.
pub const TYPE_SIDE_FACTS: f32 = 12.5;
pub const SIDE_FACTS_LINE: u32 = 0x3B302B;
pub const SIDE_STEP_TODO: u32 = 0x7B7570;
pub const SIDE_STEP_TODO_DOT: u32 = 0x5A5754;
pub const SIDE_STEP_DOING: u32 = 0xF0EAE1;
pub const SIDE_STEP_DOING_DOT: u32 = 0xE0A08C;
/// A minimised window's round symbol (`.vsym`): from the section's right edge and above its top,
/// the gap between two, its fill in a selected section and in another.
pub const SYMBOL: f32 = 24.;
pub const SYMBOL_RIGHT: f32 = 14.;
pub const SYMBOL_ABOVE: f32 = 5.;
pub const SYMBOL_GAP: f32 = 7.;
pub const SYMBOL_FILL: u32 = 0xD9CDB8;
pub const SYMBOL_FILL_DIM: u32 = 0x8C8375;
pub const SYMBOL_INK: u32 = 0x2A201D;
/// Its two rings under the pointer (cream) or while it holds cards of the selected window
/// (brick): how far each reaches out.
pub const SYMBOL_RING_IN: f32 = 2.;
pub const SYMBOL_RING_OUT: f32 = 3.5;
pub const SYMBOL_RING_BG: u32 = 0x171514;
pub const SYMBOL_TIP_ABOVE: f32 = 8.;
pub const TYPE_SYMBOL_TIP: f32 = 12.5;
/// A card opened from the window that is selected (`.tview.own`), and whose a card is
/// (`.tf-own`).
pub const VIEW_CARD_OWN_TAB: u32 = 0x5A3029;
pub const VIEW_CARD_OWN_TEXT: u32 = 0xF1E3C8;
pub const VIEW_CARD_OWNER: u32 = 0x78766F;
pub const VIEW_CARD_OWN_OWNER: u32 = 0xC9A79A;
pub const TYPE_VIEW_CARD_OWNER: f32 = 11.;
/// The send button while a Views window has the colour (`.play[data-sel="view"] .csend`).
pub const SEND_QUIET: u32 = 0x3A3836;
pub const SEND_QUIET_INK: u32 = 0xC9C7C2;
/// A window lit after a jump to it (ux.html `.bflash`): a branch's fill, ring and body ring
/// (brick 16 %, 30 %, 50 %); a View card's fill (30 %), its 2 px line and the 8 px ring (28 %) behind
/// that (`bFlashM`).
pub const FLASH_FILL: u32 = 0xB4473A29;
pub const FLASH_RING: u32 = 0xB4473A4D;
pub const FLASH_BODY_RING: u32 = 0xB4473A80;
pub const FLASH_CARD: u32 = 0xB4473A4D;
pub const FLASH_CARD_LINE: u32 = 0xD0604F;
pub const FLASH_CARD_RING: u32 = 0xB4473A47;
/// What the pointer carries (`winDrag`: `DSMALL`, `.held`): its size and opacity in the hand.
pub const HELD_SCALE: f32 = 0.55;
pub const HELD_OPACITY: f32 = 0.9;
/// Its size when it has gone into a symbol (`land.hide`).
pub const HELD_GONE_SCALE: f32 = 0.2;
/// A miniature's opacity as it leaves the message it grows out of (`grow`); that message's, or a
/// held tab's, meanwhile (`.cdrag`).
pub const PULL_OPACITY: f32 = 0.25;
pub const PULLED_OPACITY: f32 = 0.45;
/// Where a miniature is held, from its corner: by its tab (`o.grab`); a Views window's too.
pub const PULL_GRAB: (f32, f32) = (90., 14.);
pub const TAB_GRAB: (f32, f32) = (70., TILE_TAB - 12.);
/// Floating pill scrollbars outside a window's right and bottom edges (C38, `docs/artifact/ux.html`
/// `.cwsb`): rgba(236, 235, 231, .40) resting (0.40 * 255 = 102 = 0x66), .65 hovered/dragged
/// (0.65 * 255 = 166 = 0xA6).
pub const SCROLL_THUMB_A: u32 = 0xECEBE766;
pub const SCROLL_THUMB_HOVER_A: u32 = 0xECEBE7A6;
pub const SCROLL_TRACK_W: f32 = 14.;
pub const SCROLL_THUMB_W: f32 = 3.;
pub const SCROLL_THUMB_HOVER_W: f32 = 5.;
pub const SCROLL_GAP: f32 = 2.;
pub const SCROLL_INSET: f32 = 8.;
pub const SCROLL_THUMB_MIN: f32 = 24.;
/// A Hub list's thin scrollbar (`#float-sb` `scrollbar-color`).
pub const THIN_THUMB_W: f32 = 6.;
pub const THIN_THUMB_A: u32 = 0xECEBE74D;
pub const SCROLL_TRACK_MIN: f32 = 20.;
pub const SCROLL_PAGE_FRAC: f32 = 0.9;
/// The thumb inside a popup's or panel's list while it scrolls (`.play ::-webkit-scrollbar`):
/// 5 px of a 9 px bar, 2 px in.
pub const LIST_THUMB_W: f32 = 5.;
pub const LIST_THUMB_INSET: f32 = 2.;
pub const LIST_THUMB_A: u32 = 0xECEBE742;

/// A View card's header tab (UX `.tview .tf-t.on`): a short grey tab with the file name in mono.
pub const VIEW_CARD_TAB: u32 = 0x262422;
pub const VIEW_CARD_TAB_TEXT: u32 = 0x8D8A85;
pub const VIEW_CARD_TAB_H: f32 = 28.;
/// The room the tab leaves at the right for the card's buttons (`calc(100% - 80px)`).
pub const VIEW_CARD_KEEP: f32 = 80.;
/// A card button's hover box (`.vctl button`), and the chain's two colours.
pub const VIEW_CARD_BTN: f32 = 26.;
pub const VIEW_CHAIN_ON: u32 = 0xD9A592;
pub const VIEW_CHAIN_OFF: u32 = 0x706A66;
/// The Views window tab's room right of its label (`.vptab` padding) and the width of its + menu.
pub const VIEWS_WIN_TAB_PAD_R: f32 = 44.;
pub const VIEWS_WIN_MENU_W: f32 = 230.;
/// The field a name is edited in (UX `.sx-in`): its fill, the ring round it, a tab's type.
pub const NAME_FIELD_FILL: u32 = 0x171514;
pub const NAME_FIELD_RING: u32 = 0xA9A7A2;
pub const TYPE_NAME_FIELD: f32 = 12.5;
/// A diff card's rows (UX `.dv-rows`): the line tints, the removed text's fade and the room
/// right of the code; its head's gap and the separator's type.
pub const DIFF_CARD_ADD_A: u32 = 0x62966829;
pub const DIFF_CARD_DEL_A: u32 = 0xBE544229;
pub const DIFF_DEL_FADE: f32 = 0.2;
pub const DIFF_CODE_PAD_R: f32 = 12.;
pub const DIFF_HEAD_GAP: f32 = 10.;
pub const TYPE_DIFF_GAP: f32 = 11.5;
/// The note over a diff's rows (`.dv-ban`, `.dv-ban.bad`).
pub const DIFF_BANNER_BG: u32 = 0x282322;
pub const DIFF_BANNER_BAD_A: u32 = 0xE07F721A;
pub const DIFF_BANNER_BAD_INK: u32 = 0xE9B1A8;
/// A mono glyph's advance, in ems.
pub const MONO_ADVANCE: f32 = 0.6;
/// An output card's padding (`.tp-body` + `.sp-pre`).
pub const OUTPUT_PAD_X: f32 = 14.;
pub const OUTPUT_PAD_Y: f32 = 16.;
/// Around a background shell's output, which fills its window.
pub const SHELL_PAD_X: f32 = 20.;
pub const SHELL_PAD_Y: f32 = 12.;
/// Behind that output, and its text (`.sh-out`, `.sh-log`).
pub const SHELL_SURFACE: u32 = 0x121110;
pub const SHELL_TEXT: u32 = 0xC9C7C2;
/// Its command over it, the height of the rows with a button of words, and the room of a running
/// time ("10h 59m").
pub const SHELL_COMMAND: u32 = 0xC9C7C2;
pub const SHELL_ROW_H: f32 = 24.;
/// Each of the two lines of a shell in the list.
pub const SHELL_LIST_LINE: f32 = 17.;
pub const RUN_CLOCK_W: f32 = 64.;
/// Within this of its end the output follows what is written.
pub const SHELL_FOLLOW_SLACK: f32 = 8.;
/// A button of words alone under the pointer (`.sh-q`), and the one back to the output's end.
pub const QUIET_BUTTON_HOVER: u32 = 0x3A3633;
pub const TO_END_BG: u32 = 0x2E2927;
pub const TO_END_SHADOW_A: u32 = 0x00000066;
/// The line about a shell that ended (`.tnews`), and its button.
pub const SHELL_NEWS: u32 = 0x8D8A85;
pub const SHELL_TELL: u32 = 0xE0A08C;
pub const QUESTION_SHEET_W: f32 = 440.;
/// A file card's padding above and below its lines.
pub const CODE_PAD_Y: f32 = 12.;
/// A step not yet started (`.cp-list li`), and an empty card with a file held over it.
pub const PLAN_TODO_TEXT: u32 = 0xCCC6BE;
pub const BLANK_DROP_BG: u32 = 0x25211F;
/// The padding of a left popup whose parts pad themselves (`.tpanel`, the btw column).
pub const LEFT_POPUP_BARE: (f32, f32, f32, f32) = (0., 0., 0., 0.);
/// The tool panel's rows (UX `.tp-item`): hover and selected fills.
pub const TOOLS_ROW_HOVER: u32 = 0x292423;
pub const TOOLS_ROW_PICKED: u32 = 0x2E2927;
/// The grey text button of a popout under the pointer, and the `→ branch` tag under it.
pub const BTW_BUTTON_HOVER: u32 = 0x47423F;
pub const HISTORY_TAG_HOVER: u32 = 0x8C9D7D;
/// The btw loader (`.cside-eye`): a cream square turning once every `motion::EYE_TURN`.
pub const BTW_EYE: f32 = 9.;
pub const BTW_EYE_RADIUS: f32 = 2.5;
/// A tool row's target (`.tp-item .ta`).
pub const TYPE_TOOL_PANEL_TARGET: f32 = 12.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_match_handoff_table() {
        let table: [(&str, u32, u32); 22] = [
            ("FRAME", FRAME, 0x2F221E),
            // rgba(47, 34, 30, .5): alpha .5 * 255 = 127.5 -> 0x80
            ("FRAME_A", FRAME_A, 0x2F221E80),
            ("CANVAS", CANVAS, 0x161211),
            ("CANVAS_DOT", CANVAS_DOT, 0x24201F),
            ("WINDOW", WINDOW, 0x221E1D),
            ("WINDOW_RAISED", WINDOW_RAISED, 0x2C2725),
            // alpha .042 * 255 = 10.7 -> 0x0B
            ("SECTION_FILL_A", SECTION_FILL_A, 0xA880740B),
            ("MENU_APP", MENU_APP, 0x151110),
            ("MENU_CARD", MENU_CARD, 0x1D1918),
            ("TEXT", TEXT, 0xF0EAE1),
            ("TEXT_SECONDARY", TEXT_SECONDARY, 0xACA69F),
            ("TEXT_HINT", TEXT_HINT, 0x7B7570),
            ("TEXT_FAINT", TEXT_FAINT, 0x5A5450),
            ("ACCENT", ACCENT, 0x8A4A3B),
            // rgba(176,98,74,.34): alpha .34 * 255 = 86.7 -> 0x57
            ("ACCENT_OUTLINE_FAINT_A", ACCENT_OUTLINE_FAINT_A, 0xB0624A57),
            ("ACCENT_OUTLINE", ACCENT_OUTLINE, 0xB0614C),
            ("ACCENT_TEXT", ACCENT_TEXT, 0xE0A08C),
            ("SUCCESS", SUCCESS, 0x8DB592),
            ("DANGER", DANGER, 0xDA8A7E),
            ("LINE_ATTACHMENT", LINE_ATTACHMENT, 0x8F8883),
            ("LINE_BRANCH", LINE_BRANCH, 0x8C4A3E),
            ("WINDOW_HAIRLINE", WINDOW_HAIRLINE, 0x3B3634),
        ];
        for (name, got, want) in table {
            assert_eq!(got, want, "{name}");
        }
    }

    /// Window geometry as the artifact draws it (`.ctab` 50 px, `.cwin-body` radius 12 and a
    /// 2 px border, world px; measured in Chromium 2026-12-11).
    #[test]
    fn window_metrics_match_the_artifact() {
        assert_eq!(TAB_SELECTED, 50.);
        assert_eq!(WINDOW_RADIUS, 12.);
        assert_eq!(WINDOW_BORDER, 2.);
    }

    /// The see-through frame over the canvas lands on the artifact's measured pixel #231A17
    /// (probe 2026-12-11, `P1/shots/artifact-http-canvas.png`), within 1 per channel.
    #[test]
    fn frame_over_canvas_matches_artifact_pixel() {
        let a = (FRAME_A & 0xFF) as f32 / 255.;
        let ch = |c: u32, sh: u32| ((c >> sh) & 0xFF) as f32;
        let over = |sh: u32| ch(FRAME_A >> 8, sh) * a + ch(CANVAS, sh) * (1. - a);
        for (sh, want) in [(16, 0x23), (8, 0x1A), (0, 0x17)] {
            let got = over(sh);
            assert!(
                (got - want as f32).abs() <= 1.,
                "channel {sh}: {got} vs {want}"
            );
        }
    }

    /// `line` without a trailing `//` comment (one inside a string literal is kept).
    fn code_of(line: &str) -> &str {
        let b = line.as_bytes();
        let (mut in_str, mut i) = (false, 0);
        while i < b.len() {
            match b[i] {
                b'\\' if in_str => i += 1,
                b'"' => in_str = !in_str,
                b'/' if !in_str && b.get(i + 1) == Some(&b'/') => return &line[..i],
                _ => {}
            }
            i += 1;
        }
        line
    }

    /// A colour written out in `line`'s code (a trailing `//` comment is skipped): a `0x` / `0X`
    /// run of 6 or 8 hex digits (`_` separators allowed), a `"#RRGGBB"` or `"#RGB"` string, an
    /// `rgb(` / `rgba(` / `hsla(` call on literal numbers, or gpui's `white()` / `black()`.
    fn colour_literal(line: &str) -> bool {
        let line = code_of(line);
        let b = line.as_bytes();
        let word_start =
            |i: usize| i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        let hex = (0..b.len().saturating_sub(1)).any(|i| {
            let digits = (b[i + 2..].iter())
                .take_while(|c| c.is_ascii_hexdigit() || **c == b'_')
                .filter(|c| c.is_ascii_hexdigit())
                .count();
            b[i] == b'0'
                && matches!(b[i + 1], b'x' | b'X')
                && word_start(i)
                && matches!(digits, 6 | 8)
        });
        let hash = (0..b.len()).any(|i| {
            let six = b.len() >= i + 7 && b[i + 1..i + 7].iter().all(u8::is_ascii_hexdigit);
            let three = i > 0
                && b[i - 1] == b'"'
                && b.get(i + 4) == Some(&b'"')
                && b[i + 1..i + 4].iter().all(u8::is_ascii_hexdigit);
            b[i] == b'#' && (six || three)
        });
        let named = ["white()", "black()"]
            .iter()
            .any(|f| line.match_indices(f).any(|(i, _)| word_start(i)));
        let call = ["rgb(", "rgba(", "hsla("].iter().any(|f| {
            line.match_indices(f).any(|(i, _)| {
                word_start(i)
                    && line[i + f.len()..]
                        .trim_start()
                        .starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-')
            })
        });
        hex || hash || call || named
    }

    #[test]
    fn the_colour_scanner_catches_each_pattern() {
        for bad in [
            "let c = rgb(0xAABBCC);",
            "let c = 0XAABBCC;",
            "let c = color_a(0xFFFF_FFC0);",
            "let c = rgba(0xAABBCC11);",
            "let c = hsla(0., 0., 0., 1.);",
            "let c = rgb(16777215);",
            r##"let c = "#8A4A3B";"##,
            r##"let c = "#fff";"##,
            "let c = gpui::white();",
            "let c = black();",
            "let c = rgb(0xAABBCC); // a note",
        ] {
            assert!(colour_literal(bad), "{bad}");
        }
        for fine in [
            "let n = 0x1F;",
            "let c = rgb(tokens::APP);",
            "let c = hsla(h, s, l, a);",
            "#[derive(Debug)]",
            "let id = word0x123456;",
            "let c = rgb(tokens::APP); // was 0xAABBCC",
            "let c = tokens::INK; // #8A4A3B, black()",
            r##"let url = "http://x"; // "#fff""##,
            "let off = off_white();",
        ] {
            assert!(!colour_literal(fine), "{fine}");
        }
    }

    /// Every colour of the theme is a token: no colour literal ([`colour_literal`]) in any other
    /// file of this crate, its examples included (`clerse-ui`'s `no_colour_literals` guards the
    /// app the same way).
    #[test]
    fn no_colour_literals_outside_tokens() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut dirs = vec![root.join("src"), root.join("examples")];
        let mut bad = vec![];
        while let Some(d) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else {
                continue;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && path.file_name().is_some_and(|n| n != "tokens.rs")
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for (i, line) in text.lines().enumerate() {
                        if !line.trim_start().starts_with("//") && colour_literal(line) {
                            bad.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "colour literals:\n{}", bad.join("\n"));
    }

    /// The window mode pill's looks (artifact `.mode-pill`; pinned here so the pill's own tests
    /// can name tokens instead of colour literals).
    #[test]
    fn mode_pill_colours_match_the_artifact() {
        let table = [
            ("MODE_PILL_BG", MODE_PILL_BG, 0x292423),
            ("MODE_PILL_TEXT", MODE_PILL_TEXT, 0xACA69F),
            ("MODE_PILL_HOVER", MODE_PILL_HOVER, 0x322D2B),
            ("BRICK", BRICK, 0xB4473A),
            ("CREAM", CREAM, 0xF1E3C8),
            ("MODE_PILL_OFF_HOVER", MODE_PILL_OFF_HOVER, 0xC6523F),
        ];
        for (name, got, want) in table {
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn u_is_rems_of_16() {
        assert_eq!(u(16.0), rems(1.0));
        assert_eq!(u(8.0), rems(0.5));
    }
}
