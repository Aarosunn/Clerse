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
pub const CHAT_MIN_W: f32 = 390.;
pub const NEW_CHAT: (f32, f32) = (CHAT_MAX_W, 900.);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_chats_section_starts_120_under_the_last() {
        assert_eq!(next_top(500.), 620.);
    }
}
