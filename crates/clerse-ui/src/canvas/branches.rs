//! A branch's line (artifact `elbow`: index.html 2847-2922). Pure: no gpui.

use crate::app::route::Point;
use crate::canvas::scene::Rect;

/// A branch line enters its branch this far below the branch's top at most (artifact: 76).
const ENTRY_MAX: f32 = 76.;
/// A branch line starts and ends this far outside the windows' edges (artifact: 2).
const EDGE_OUT: f32 = 2.;

/// A branch line (artifact `elbow` in `posBranches`): from the side of `parent` facing `branch`,
/// at height `y` (the forked message's line), across to the middle, then down or up into
/// `branch`'s near side, [`ENTRY_MAX`] below its top at most (its middle when shorter).
pub fn elbow(parent: &Rect, y: f32, branch: &Rect) -> Vec<Point> {
    let xa = parent.x + parent.w + EDGE_OUT;
    let right = branch.x > xa;
    let x1 = if right { xa } else { parent.x - EDGE_OUT };
    let x2 = if right {
        branch.x - EDGE_OUT
    } else {
        branch.x + branch.w + EDGE_OUT
    };
    let yb = branch.y + ENTRY_MAX.min(branch.h / 2.);
    let mx = (x1 + x2) / 2.;
    let p = |x, y| Point { x, y };
    if (yb - y).abs() < 1. {
        return vec![p(x1, y), p(x2, y)];
    }
    vec![p(x1, y), p(mx, y), p(mx, yb), p(x2, yb)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    const CHAT: Rect = Rect {
        x: 100.,
        y: 100.,
        w: 600.,
        h: 500.,
    };

    #[test]
    fn a_branch_line_leaves_the_facing_side_and_enters_the_near_side() {
        let b = r(724., 624., 400., 300.);
        let p = elbow(&CHAT, 300., &b);
        let pt = |x, y| Point { x, y };
        let (x1, x2) = (702., 722.);
        let yb = 624. + ENTRY_MAX;
        assert_eq!(
            p,
            vec![pt(x1, 300.), pt(712., 300.), pt(712., yb), pt(x2, yb)]
        );
        // A branch left of its parent: from the parent's left side into the branch's right.
        let left = r(-500., 0., 400., 100.);
        let p = elbow(&CHAT, 300., &left);
        assert_eq!(p[0].x, 98.);
        assert_eq!(p[3], pt(-98., 50.), "a short branch: its middle");
    }
}
