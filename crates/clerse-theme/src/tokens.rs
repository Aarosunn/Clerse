//! Design tokens from `design/HANDOFF.md` (dark mode only), plus measured type scale.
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
/// Canvas surface.
pub const CANVAS: u32 = 0x141313;
/// Faint dots on the canvas (24 px grid).
pub const CANVAS_DOT: u32 = 0x222120;
/// Window body.
pub const WINDOW: u32 = 0x201F1E;
/// Raised parts of a window.
pub const WINDOW_RAISED: u32 = 0x292827;
/// Very subtle greyish-red fill behind grouped windows: rgba(168,128,116,.042).
pub const SECTION_FILL_A: u32 = 0xA880740B;
/// Menu top bar and sidebar.
pub const MENU_APP: u32 = 0x131211;
/// Menu main pane and side pane.
pub const MENU_CARD: u32 = 0x1B1A19;

// ---- Text ----
/// Primary text.
pub const TEXT: u32 = 0xECEBE7;
/// Secondary text.
pub const TEXT_SECONDARY: u32 = 0xA9A7A2;
/// Hint text.
pub const TEXT_HINT: u32 = 0x78766F;
/// Faint text.
pub const TEXT_FAINT: u32 = 0x57554F;

// ---- Accent (solid orange appears once per screen, on the one selected thing) ----
/// Selected window's tab; the cursor row in the menu.
pub const ACCENT: u32 = 0x8A4A3B;
/// Faint outline on unselected tabs: rgba(176,98,74,.34).
pub const ACCENT_OUTLINE_FAINT_A: u32 = 0xB0624A57;
/// Stronger outline: selected tab, marked rows, keyboard focus.
pub const ACCENT_OUTLINE: u32 = 0xB0614C;
/// Waiting state (countdowns, "waiting on you").
pub const ACCENT_TEXT: u32 = 0xE0A08C;

// ---- Status (always with a word beside it) ----
/// Diff additions, done.
pub const SUCCESS: u32 = 0x8DB592;
/// Deletions, denied.
pub const DANGER: u32 = 0xDA8A7E;

// ---- Lines ----
/// Heavy grey connection (message icon to attachment window).
pub const LINE_ATTACHMENT: u32 = 0x8C8985;
/// Thin muted orange connection (branch).
pub const LINE_BRANCH: u32 = 0x86503F;

// ---- Sampled from mockups; not in the handoff table ----
/// Window outline. Sampled from design/canvas/canvas-1-workbench.png at (1921,1400); not in the handoff table.
pub const WINDOW_HAIRLINE: u32 = 0x393736;
/// Diff added-row tint. Sampled from design/canvas/canvas-1-workbench.png at (2800,1498); not in the handoff table.
pub const DIFF_ADDED_BG: u32 = 0x1F2A21;

// ---- Metrics (design px) ----
pub const FRAME_THICKNESS: f32 = 18.0;
pub const FRAME_RADIUS: f32 = 30.0;
pub const RAIL_WIDTH: f32 = 72.0;
pub const WINDOW_RADIUS: f32 = 14.0;
pub const DOT_GRID: f32 = 24.0;
pub const LINE_ATTACHMENT_WIDTH: f32 = 2.5;
pub const LINE_BRANCH_WIDTH: f32 = 1.75;

// ---- Type scale (CSS px at 1x), measured from the 2x mockups: cap height / 0.71 (Geist) ----
/// Top crumb "Permission..." in canvas-1-workbench.png (cap height 21 px at 2x). Regular for the path, medium for the current part.
pub const TYPE_CRUMB: f32 = 16.0;
/// Window tab title "Permission timeouts" in canvas-1-workbench.png (cap 21 px at 2x). Semibold.
pub const TYPE_WINDOW_TITLE: f32 = 15.0;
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
/// Workspace table row "Claude Code" in menu-1-home.png (cap ~19 px at 2x). Regular, name column medium.
pub const TYPE_TABLE_ROW: f32 = 13.0;

pub const WEIGHT_REGULAR: FontWeight = FontWeight::NORMAL;
pub const WEIGHT_MEDIUM: FontWeight = FontWeight::MEDIUM;
pub const WEIGHT_SEMIBOLD: FontWeight = FontWeight::SEMIBOLD;

/// Interface font family.
pub fn ui_font() -> gpui::SharedString {
    crate::fonts::UI_FAMILY.into()
}

/// Mono font family.
pub fn mono_font() -> gpui::SharedString {
    crate::fonts::MONO_FAMILY.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_match_handoff_table() {
        let table: [(&str, u32, u32); 21] = [
            ("FRAME", FRAME, 0x2F221E),
            ("CANVAS", CANVAS, 0x141313),
            ("CANVAS_DOT", CANVAS_DOT, 0x222120),
            ("WINDOW", WINDOW, 0x201F1E),
            ("WINDOW_RAISED", WINDOW_RAISED, 0x292827),
            // alpha .042 * 255 = 10.7 -> 0x0B
            ("SECTION_FILL_A", SECTION_FILL_A, 0xA880740B),
            ("MENU_APP", MENU_APP, 0x131211),
            ("MENU_CARD", MENU_CARD, 0x1B1A19),
            ("TEXT", TEXT, 0xECEBE7),
            ("TEXT_SECONDARY", TEXT_SECONDARY, 0xA9A7A2),
            ("TEXT_HINT", TEXT_HINT, 0x78766F),
            ("TEXT_FAINT", TEXT_FAINT, 0x57554F),
            ("ACCENT", ACCENT, 0x8A4A3B),
            // rgba(176,98,74,.34): alpha .34 * 255 = 86.7 -> 0x57
            ("ACCENT_OUTLINE_FAINT_A", ACCENT_OUTLINE_FAINT_A, 0xB0624A57),
            ("ACCENT_OUTLINE", ACCENT_OUTLINE, 0xB0614C),
            ("ACCENT_TEXT", ACCENT_TEXT, 0xE0A08C),
            ("SUCCESS", SUCCESS, 0x8DB592),
            ("DANGER", DANGER, 0xDA8A7E),
            ("LINE_ATTACHMENT", LINE_ATTACHMENT, 0x8C8985),
            ("LINE_BRANCH", LINE_BRANCH, 0x86503F),
            ("WINDOW_HAIRLINE", WINDOW_HAIRLINE, 0x393736),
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
