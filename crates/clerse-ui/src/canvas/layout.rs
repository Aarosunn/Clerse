use crate::canvas::scene::{Dot, Rect, Section, SectionId};
use clerse_theme::tokens::DIFF_WIN_W;

pub const PINNED: SectionId = 2;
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

const TOP: f32 = 104.;
const COLUMN_GAP: f32 = 34.;

const PINNED_MIN_X: f32 = 911.;
const INSET: f32 = 18.;
const PAD_TOP: f32 = 20.;
const PAD_BOTTOM: f32 = 35.;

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

const VIEWER_H: f32 = 200.;
const VIEWER_GAP: f32 = 31.;
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub section: Section,
    pub rects: Vec<Rect>,
}

fn section(id: SectionId, label: &str, count: Option<u32>, rect: Rect) -> Section {
    Section {
        id,
        label: label.into(),
        count,
        detail: None,
        dot: Dot::None,
        label_inset: 0.,
        rect,
        tiled: None,
    }
}

fn column(x: f32, y: f32, w: f32, h: f32, gap: f32, n: usize) -> Vec<Rect> {
    (0..n)
        .map(|i| Rect {
            x,
            y: y + i as f32 * (h + gap),
            w,
            h,
        })
        .collect()
}

pub fn right(r: &Rect) -> f32 {
    r.x + r.w
}

pub fn bottom(r: &Rect) -> f32 {
    r.y + r.h
}

pub fn pinned(n: usize, right: f32) -> Option<Column> {
    if n == 0 {
        return None;
    }
    let x = right.max(PINNED_MIN_X) + COLUMN_GAP;
    let rects = column(
        x + INSET,
        TOP + PAD_TOP,
        DIFF_WIN_W,
        VIEWER_H,
        VIEWER_GAP,
        n,
    );
    let fill = Rect {
        x,
        y: TOP,
        w: DIFF_WIN_W + 2. * INSET,
        h: rects.last().map_or(0., bottom) + PAD_BOTTOM - TOP,
    };
    Some(Column {
        section: section(PINNED, "Pinned", Some(n as u32), fill),
        rects,
    })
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
    fn the_pinned_column_holds_its_windows() {
        assert_eq!(pinned(0, 0.), None);
        let f = pinned(2, 2000.).expect("two pinned");
        assert_eq!(f.section.rect.x, 2000. + COLUMN_GAP);
        assert_eq!(
            pinned(1, 0.).unwrap().section.rect.x,
            PINNED_MIN_X + COLUMN_GAP
        );
        let s = f.section.rect;
        for r in &f.rects {
            assert!(r.x >= s.x && r.y >= s.y && right(r) <= right(&s) && bottom(r) <= bottom(&s));
        }
    }

    #[test]
    fn a_new_chats_section_starts_120_under_the_last() {
        assert_eq!(next_top(500.), 620.);
    }
}
