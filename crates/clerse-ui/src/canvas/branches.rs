//! Where branch windows go and how they keep clear (C13; artifact `posBranches`, `BCORNER`,
//! `nudge`, `bPin`, `bBlock`, `elbow`: index.html 2847-2922). Pure: no gpui.
//!
//! **Placement** ([`place`]): a branch's top-left at its parent's bottom-right corner,
//! [`BCORNER`] clear; a later sibling straight below the previous one (same x, the previous one's
//! height plus [`BCORNER`]); a branch of a branch the same off its parent branch. The row layout
//! places every branch so, then [`nudge`]s them clear (`layout::workbench`). The artifact's
//! `FOLD_GAP` under a folded sibling never applies here: a branch folds by being parked, which
//! takes it out of its row.
//!
//! The artifact places a branch once, when it opens, and keeps that spot (`b.pos`); a saved spot
//! always wins. Here a branch with no saved spot is derived every frame: its row-layout spot,
//! moved by as much as its parent window's bottom-right corner is drawn away from where the row
//! layout put that corner (derive). So it follows a moved or resized parent, and a sibling never
//! re-stacks because another one was dragged. It becomes fixed when first saved: a branch this client makes is saved as soon as its
//! window shows (`Workbench::place_new_branch`, nudging what was there), and a drop saves the
//! dropped chat's unsaved branches where they are (`drag::with_pushes`).
//!
//! **Nudge** ([`nudge`]): a branch covered by its chat, a View of its chat or a branch above it
//! takes the smallest move that clears ([`relax`]'s `pick_dir`). Left or up only while it stays
//! [`BSTACK`] off its chat and its right side stays [`KEEP_RIGHT`] right of the chat (else its
//! line would cross the chat). The just-dragged branch and its sub-branches (pinned, artifact
//! `bPin`) stay; the others yield. Up to [`NUDGE_PASSES`] passes. It runs on a drop and when a new
//! branch shows, before chats push each other ([`relax`]); never mid-drag.
//!
//! **Lines** ([`elbow`]): from the parent's side facing the branch, level with the forked
//! message, across to the middle, then down or up, into the branch's near side.

use crate::app::route::Point;
use crate::canvas::relax::{self, Dir};
use crate::canvas::scene::Rect;

/// Gap between a parent's bottom-right corner and its first branch, and between stacked
/// siblings (artifact `BCORNER`).
pub const BCORNER: f32 = 24.;
/// Margin a nudge keeps round what covered the branch, and round the chat for a move left or up
/// (artifact `BSTACK`).
pub const BSTACK: f32 = 22.;
/// A branch moved left or up keeps its right side this far right of its chat (artifact: 60).
pub const KEEP_RIGHT: f32 = 60.;
/// Most nudge passes (artifact: 64).
pub const NUDGE_PASSES: usize = 64;
/// A branch line enters its branch this far below the branch's top at most (artifact: 76).
const ENTRY_MAX: f32 = 76.;
/// A branch line starts and ends this far outside the windows' edges (artifact: 2).
const EDGE_OUT: f32 = 2.;

/// One branch window to place, in tree order (a parent before its children, siblings in order).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spawn {
    /// Its parent window: `None` = the chat window, `Some(i)` = branch `i` (earlier in the list).
    pub parent: Option<usize>,
    /// Its size (w, h).
    pub size: (f32, f32),
}

/// Every branch's rect by the corner rule: off its parent (`chat` or an earlier branch), or
/// under its previous sibling.
pub fn place(chat: Rect, branches: &[Spawn]) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::with_capacity(branches.len());
    for (i, b) in branches.iter().enumerate() {
        let parent = b.parent.filter(|&p| p < i);
        let prev = (0..i)
            .rev()
            .find(|&j| branches[j].parent.filter(|&p| p < j) == parent);
        let (x, y) = match prev {
            Some(j) => {
                let s = out[j];
                (s.x, s.y + s.h + BCORNER)
            }
            None => {
                let p = parent.map_or(chat, |p| out[p]);
                (p.x + p.w + BCORNER, p.y + p.h + BCORNER)
            }
        };
        out.push(Rect {
            x,
            y,
            w: b.size.0,
            h: b.size.1,
        });
    }
    out
}

/// One branch for [`nudge`], in age order (the oldest first: it wins a tie).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Nudged {
    pub rect: Rect,
    /// The just-dragged branch or one of its sub-branches (artifact `bPin`): it stays, the
    /// others yield.
    pub pinned: bool,
}

fn hit(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// What branch `b` at `r` must stay clear of (artifact `bBlock`): its chat, a View, or another
/// branch that wins over it (a pinned one over an unpinned one, else the higher one, a tie to the
/// older one). `all`: any branch (is a candidate spot clear of everything?).
fn block(
    chat: &Rect,
    views: &[Rect],
    bs: &[Nudged],
    b: usize,
    r: &Rect,
    all: bool,
) -> Option<Rect> {
    if hit(r, chat) {
        return Some(*chat);
    }
    if let Some(v) = views.iter().find(|v| hit(r, v)) {
        return Some(*v);
    }
    let me = bs[b];
    bs.iter()
        .enumerate()
        .filter(|&(o, _)| o != b)
        .find(|&(o, q)| {
            let wins = all
                || if q.pinned != me.pinned {
                    q.pinned
                } else {
                    q.rect.y < r.y || (q.rect.y == r.y && o < b)
                };
            wins && hit(r, &q.rect)
        })
        .map(|(_, q)| q.rect)
}

/// Nudge the branches of one chat clear (artifact `nudge`): `chat` is the chat window's own rect
/// (in full screen too), `views` its Views. `pref` breaks a near-tie (the drag's last heading).
/// Moves `branches` in place; true when any moved.
pub fn nudge(chat: Rect, views: &[Rect], branches: &mut [Nudged], pref: Option<Dir>) -> bool {
    let off_chat = Rect {
        x: chat.x - BSTACK,
        y: chat.y - BSTACK,
        w: chat.w + 2. * BSTACK,
        h: chat.h + 2. * BSTACK,
    };
    let mut any = false;
    for _ in 0..NUDGE_PASSES {
        let mut moved = false;
        let mut order: Vec<usize> = (0..branches.len()).collect();
        order.sort_by(|&a, &b| branches[a].rect.y.total_cmp(&branches[b].rect.y));
        for b in order {
            let r = branches[b].rect;
            let Some(q) = block(&chat, views, branches, b, &r, false) else {
                continue;
            };
            // How far each way clears what covers it, BSTACK beyond (rdlu, as `pick_dir`).
            let costs = [
                q.x + q.w + BSTACK - r.x,
                q.y + q.h + BSTACK - r.y,
                r.x + r.w + BSTACK - q.x,
                r.y + r.h + BSTACK - q.y,
            ];
            let at = |k: Dir| {
                let c = costs[k.idx()];
                let (dx, dy) = match k {
                    Dir::Right => (c, 0.),
                    Dir::Down => (0., c),
                    Dir::Left => (-c, 0.),
                    Dir::Up => (0., -c),
                };
                Rect {
                    x: r.x + dx,
                    y: r.y + dy,
                    ..r
                }
            };
            // Left or up only off the chat with its right side right of it: else the branch's
            // line would cross the chat.
            let can = |k: Dir| {
                matches!(k, Dir::Right | Dir::Down) || {
                    let n = at(k);
                    !hit(&n, &off_chat) && n.x + n.w >= chat.x + chat.w + KEEP_RIGHT
                }
            };
            let k = relax::pick_dir(costs, pref, |k| {
                can(k) && block(&chat, views, branches, b, &at(k), true).is_none()
            })
            .or_else(|| relax::pick_dir(costs, pref, can))
            .unwrap_or(Dir::Down);
            branches[b].rect = at(k);
            moved = true;
            any = true;
        }
        if !moved {
            break;
        }
    }
    any
}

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

    fn spawn(parent: Option<usize>, h: f32) -> Spawn {
        Spawn {
            parent,
            size: (400., h),
        }
    }

    #[test]
    fn a_first_branch_opens_at_its_parents_bottom_right_corner() {
        let out = place(CHAT, &[spawn(None, 300.)]);
        assert_eq!(out, [r(700. + BCORNER, 600. + BCORNER, 400., 300.)]);
    }

    #[test]
    fn a_later_sibling_goes_straight_below_the_previous_one() {
        let out = place(CHAT, &[spawn(None, 300.), spawn(None, 200.)]);
        assert_eq!(out[1], r(out[0].x, out[0].y + 300. + BCORNER, 400., 200.));
    }

    #[test]
    fn a_branch_of_a_branch_opens_at_its_parent_branchs_corner() {
        // 0 off the chat, 1 off 0, 2 off the chat again (under 0, not under 1).
        let out = place(
            CHAT,
            &[spawn(None, 300.), spawn(Some(0), 200.), spawn(None, 100.)],
        );
        let b0 = out[0];
        assert_eq!(
            out[1],
            r(b0.x + b0.w + BCORNER, b0.y + b0.h + BCORNER, 400., 200.)
        );
        assert_eq!((out[2].x, out[2].y), (b0.x, b0.y + b0.h + BCORNER));
    }

    fn nb(x: f32, y: f32, pinned: bool) -> Nudged {
        Nudged {
            rect: r(x, y, 400., 300.),
            pinned,
        }
    }

    fn clear(bs: &[Nudged], views: &[Rect]) {
        for (i, a) in bs.iter().enumerate() {
            assert!(!hit(&a.rect, &CHAT), "{i} on the chat");
            for v in views {
                assert!(!hit(&a.rect, v), "{i} on a View");
            }
            for b in &bs[i + 1..] {
                assert!(!hit(&a.rect, &b.rect), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn a_covered_branch_takes_the_shortest_clear_way_and_the_pinned_one_stays() {
        // The dragged (pinned) branch lands on its sibling's left part: right is 100 + 22.
        let corner = (724., 624.);
        let mut bs = [
            nb(corner.0 + 300., corner.1, false),
            nb(corner.0, corner.1, true),
        ];
        assert!(nudge(CHAT, &[], &mut bs, None));
        assert_eq!(
            bs[1].rect,
            nb(corner.0, corner.1, true).rect,
            "pinned stays"
        );
        assert_eq!(
            (bs[0].rect.x, bs[0].rect.y),
            (corner.0 + 400. + BSTACK, corner.1)
        );
        clear(&bs, &[]);
        // Nothing covered: nothing moves.
        assert!(!nudge(CHAT, &[], &mut bs, None));
    }

    #[test]
    fn without_a_pin_the_lower_branch_yields() {
        let mut bs = [nb(800., 700., false), nb(800., 650., false)];
        nudge(CHAT, &[], &mut bs, None);
        assert_eq!(
            (bs[1].rect.x, bs[1].rect.y),
            (800., 650.),
            "the higher stays"
        );
        // Down 650 + 300 + 22 - 700 = 272 beats right 400 + 22.
        assert_eq!((bs[0].rect.x, bs[0].rect.y), (800., 972.));
    }

    #[test]
    fn a_branch_never_goes_left_or_up_onto_its_chat() {
        // Dropped on the chat: down (to 22 under it) is the shortest way.
        let mut bs = [nb(150., 400., false)];
        nudge(CHAT, &[], &mut bs, None);
        assert_eq!((bs[0].rect.x, bs[0].rect.y), (150., 600. + BSTACK));
        // Over the chat's right edge, under it, covered by a pinned branch: up (262) is the
        // shortest but comes within 22 of the chat, and left (422) leaves its right side less
        // than 60 right of the chat, so it goes down (382).
        let mut bs = [nb(710., 640., false), nb(730., 700., true)];
        nudge(CHAT, &[], &mut bs, None);
        assert_eq!((bs[0].rect.x, bs[0].rect.y), (710., 700. + 300. + BSTACK));
        assert_eq!((bs[1].rect.x, bs[1].rect.y), (730., 700.), "pinned stays");
    }

    #[test]
    fn a_crowd_settles_clear_within_the_pass_cap() {
        let views = [r(1300., 600., 460., 460.)];
        let mut bs: Vec<Nudged> = (0..8)
            .map(|i| nb(760. + 30. * i as f32, 150. + 40. * i as f32, i == 3))
            .collect();
        let pinned = bs[3].rect;
        assert!(nudge(CHAT, &views, &mut bs, Some(Dir::Down)));
        clear(&bs, &views);
        assert_eq!(bs[3].rect, pinned, "the pinned branch stays");
    }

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
