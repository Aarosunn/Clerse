use crate::canvas::scene::SectionId;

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
pub const CHAT_MIN_W: f32 = 390.;
const NEW_CHAT_MIN_H: f32 = 720.;

pub fn new_chat_size(room_h: f32) -> (f32, f32) {
    (CHAT_MAX_W, room_h.clamp(NEW_CHAT_MIN_H, CHAT_MAX_H))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_chat_is_860_wide_and_never_under_720_high() {
        assert_eq!(new_chat_size(397.), (860., 720.));
        assert_eq!(new_chat_size(0.), (860., 720.));
        assert_eq!(new_chat_size(884.), (860., 884.));
        assert_eq!(new_chat_size(1030.), (860., 900.));
    }

    #[test]
    fn a_new_chats_section_starts_120_under_the_last() {
        assert_eq!(next_top(500.), 620.);
    }
}
