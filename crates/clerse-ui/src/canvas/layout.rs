use crate::canvas::scene::{Rect, SectionId};

pub const MAIN: SectionId = 10;

pub fn chat_section(i: usize) -> SectionId {
    MAIN + i as SectionId
}

pub const FLOW_X: f32 = 368.;
pub const FLOW_Y: f32 = 112.;

const NEW_CHAT_GAP: f32 = 120.;

pub fn next_top(bottom: f32) -> f32 {
    bottom + NEW_CHAT_GAP
}

pub const CHAT_MAX_W: f32 = 860.;
pub const CHAT_MAX_H: f32 = 900.;
/// Below about 390 px the composer's tool row does not fit.
pub const CHAT_MIN_W: f32 = 390.;
pub const CHAT_MIN_H: f32 = 250.;
/// Round a new chat, at the home zoom.
const CHAT_MARGIN_W: f32 = 140.;
const CHAT_MARGIN_H: f32 = 200.;

/// `view_w`, `view_h`: the canvas in screen px, seen at `zoom_home`.
pub fn default_chat_size(view_w: f32, view_h: f32, zoom_home: f32) -> (f32, f32) {
    let (w, h) = (view_w / zoom_home, view_h / zoom_home);
    (
        (w - CHAT_MARGIN_W).clamp(CHAT_MIN_W, CHAT_MAX_W),
        (h - CHAT_MARGIN_H).clamp(CHAT_MIN_H, CHAT_MAX_H),
    )
}

pub fn right(r: &Rect) -> f32 {
    r.x + r.w
}

pub fn bottom(r: &Rect) -> f32 {
    r.y + r.h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_chat_is_the_canvas_at_home_zoom_less_a_margin() {
        let (w, h) = default_chat_size(720., 540., 0.9);
        assert!(
            (w - 660.).abs() < 1e-3 && (h - 400.).abs() < 1e-3,
            "{w} x {h}"
        );
    }

    #[test]
    fn a_new_chat_is_at_most_860_by_900() {
        assert_eq!(default_chat_size(2000., 1200., 0.9), (860., 900.));
        assert_eq!(default_chat_size(2000., 540., 0.9).0, 860.);
        assert_eq!(default_chat_size(720., 1200., 0.9).1, 900.);
    }

    #[test]
    fn a_new_chat_on_a_tiny_canvas_is_the_smallest_chat() {
        assert_eq!(default_chat_size(300., 200., 0.9), (CHAT_MIN_W, CHAT_MIN_H));
    }

    #[test]
    fn a_new_chats_section_starts_120_under_the_last() {
        assert_eq!(next_top(500.), 620.);
    }
}
