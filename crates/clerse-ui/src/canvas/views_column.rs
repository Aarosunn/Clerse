//! The inside of a section's Views tile: where each open View of the chat is drawn. The one
//! place that knows how Views share the tile, so a Views window with its own tab and card tree
//! (`SectionLayout::views_tree`, `section::CARDS`) replaces this function and nothing else.

use clerse_protocol::NodeId;

use crate::canvas::scene::Rect;
use crate::canvas::section::GAP;
use clerse_theme::tokens::FOLD_TAB;

/// Rects for the Views of chat `_chat` in its Views tile `column`, in the order given
/// (`folded`: minimised, only its tab shows): stacked, the open ones sharing the height.
pub fn place(column: Rect, _chat: NodeId, folded: &[bool]) -> Vec<Rect> {
    let gap = GAP as f32;
    let tabs = folded.iter().filter(|&&f| f).count() as f32;
    let open = folded.len() as f32 - tabs;
    let gaps = gap * (folded.len() as f32 - 1.).max(0.);
    let h = ((column.h - gaps - tabs * FOLD_TAB) / open.max(1.)).max(FOLD_TAB);
    let mut y = column.y;
    (folded.iter())
        .map(|&f| {
            let r = Rect {
                y,
                h: if f { FOLD_TAB } else { h },
                ..column
            };
            y += r.h + gap;
            r
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLUMN: Rect = Rect {
        x: 10.,
        y: 20.,
        w: 620.,
        h: 900.,
    };

    #[test]
    fn views_share_the_columns_height() {
        assert_eq!(place(COLUMN, 1, &[false]), [COLUMN]);
        let two = place(COLUMN, 1, &[false, false]);
        assert_eq!((two[0].h, two[1].h), (443., 443.));
        assert_eq!(
            (two[1].y, two[1].x, two[1].w),
            (20. + 443. + 14., 10., 620.)
        );
        assert!(place(COLUMN, 1, &[]).is_empty());
    }

    #[test]
    fn a_minimised_view_takes_only_its_tab() {
        let r = place(COLUMN, 1, &[true, false]);
        assert_eq!(r[0].h, FOLD_TAB);
        assert_eq!(r[1].h, 900. - 14. - FOLD_TAB);
        assert_eq!(r[1].y + r[1].h, 920.);
    }
}
