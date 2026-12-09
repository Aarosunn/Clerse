//! Overlap push-down with mover precedence (C10; artifact `relax`, `pickDir`, `heading`,
//! `dirOf`: index.html 1959-1964, 4760-4788).
//!
//! When a dropped chat or branch lands on another chat's section, the other chat's whole section
//! moves out of the way so no two chats' windows sit closer than [`GAP`] (section frames may
//! overlap). The just-dropped chat's section (`mover`) never yields; without a mover, the lower
//! chat yields. Each push takes the shortest of right / down / left / up that clears the pair,
//! preferring directions that also land clear of every other chat and never into the mover; the
//! drag's last heading breaks only a near-tie (within [`TIE_PX`]). Pure: no gpui.

use std::collections::{BTreeMap, HashMap};

use crate::canvas::layout;
use crate::canvas::scene::{Rect, SectionId, Win, WinId};

/// Minimum gap kept between windows of different chats (canvas px; artifact `GAP = 80`).
pub const GAP: f32 = 80.;
/// Tolerance inside [`GAP`] below which two windows count as clear (artifact `E = 0.5`).
pub const EPS: f32 = 0.5;
/// Near-tie window within which the drag's last heading wins (canvas px; artifact `pickDir`: 8).
pub const TIE_PX: f32 = 8.;
/// Minimum distance from the last heading anchor before updating the drag heading (canvas px;
/// artifact `heading`: 12).
pub const HEADING_STEP_PX: f32 = 12.;
/// Maximum relaxation passes (artifact `relax`: 16).
pub const MAX_PASSES: usize = 16;
/// Maximum pair-clearing steps per direction (artifact `clr`: 64).
pub const MAX_CLR_STEPS: usize = 64;

/// Cardinal push / drag direction, ordered `"rdlu"` as in the artifact's `pickDir`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Right,
    Down,
    Left,
    Up,
}

impl Dir {
    const ALL: [Dir; 4] = [Dir::Right, Dir::Down, Dir::Left, Dir::Up];

    pub(crate) fn idx(self) -> usize {
        match self {
            Dir::Right => 0,
            Dir::Down => 1,
            Dir::Left => 2,
            Dir::Up => 3,
        }
    }

    fn sign(self) -> (f32, f32) {
        match self {
            Dir::Right => (1., 0.),
            Dir::Down => (0., 1.),
            Dir::Left => (-1., 0.),
            Dir::Up => (0., -1.),
        }
    }
}

/// The dominant cardinal direction of vector `(dx, dy)` (artifact `dirOf`, index.html 1960).
pub fn dir_of(dx: f32, dy: f32) -> Dir {
    if dx.abs() > dy.abs() {
        if dx > 0. { Dir::Right } else { Dir::Left }
    } else if dy > 0. {
        Dir::Down
    } else {
        Dir::Up
    }
}

/// Tracks the way a drag was last heading, not its net move (artifact `heading`, index.html 1962).
/// Fed the offset from the drag start; updates only after moving more than [`HEADING_STEP_PX`]
/// from the previous anchor so release jitter does not flip it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heading {
    ax: f32,
    ay: f32,
    dir: Option<Dir>,
}

impl Heading {
    pub fn feed(&mut self, dx: f32, dy: f32) -> Option<Dir> {
        let (sx, sy) = (dx - self.ax, dy - self.ay);
        if sx.hypot(sy) > HEADING_STEP_PX {
            self.dir = Some(dir_of(sx, sy));
            self.ax = dx;
            self.ay = dy;
        }
        self.dir
    }

    pub fn dir(&self) -> Option<Dir> {
        self.dir
    }
}

/// The chat section that just moved (and therefore stays put), with its drag heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mover {
    pub section: SectionId,
    pub dir: Option<Dir>,
}

/// One chat section's colliding windows (chat, branches, Views) in canvas coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatSection {
    pub id: SectionId,
    pub rects: Vec<Rect>,
}

/// Group the open chat sections' windows (`section >= layout::MAIN`) from `windows`, applying
/// `overrides` (newly dropped or tiled rects) on top. Deterministic order by `SectionId`.
pub fn sections_from_windows(windows: &[Win], overrides: &[(WinId, Rect)]) -> Vec<ChatSection> {
    let over: HashMap<WinId, Rect> = overrides.iter().copied().collect();
    let mut by_section: BTreeMap<SectionId, Vec<Rect>> = BTreeMap::new();
    for w in windows {
        let Some(s) = w.section.filter(|&s| s >= layout::MAIN) else {
            continue;
        };
        let mut r = over.get(&w.id).copied().unwrap_or(w.rect);
        // A chat's subagent strip stands above its head: it collides too.
        let up = w.strip_h();
        (r.y, r.h) = (r.y - up, r.h + up);
        by_section.entry(s).or_default().push(r);
    }
    by_section
        .into_iter()
        .map(|(id, rects)| ChatSection { id, rects })
        .collect()
}

/// The worst-overlapping pair of windows `(p, q)` from `p_rects` and `q_rects` (with `q_rects`
/// shifted by `(ox, oy)`), or `None` when every pair is at least [`GAP`] - [`EPS`] apart.
fn hit_pq(p_rects: &[Rect], q_rects: &[Rect], ox: f32, oy: f32) -> Option<(Rect, Rect)> {
    let mut best = None;
    let mut best_area = 0.0_f32;
    for &p in p_rects {
        for &q in q_rects {
            let w = (p.x + p.w).min(q.x + ox + q.w) - p.x.max(q.x + ox) + GAP;
            let h = (p.y + p.h).min(q.y + oy + q.h) - p.y.max(q.y + oy) + GAP;
            if w > EPS && h > EPS && w * h > best_area {
                best_area = w * h;
                best = Some((p, q));
            }
        }
    }
    best
}

/// How far `q_rects` must travel in direction `g` until no window of it is within [`GAP`] of
/// `p_rects`: clears the worst pair and re-checks, capped at [`MAX_CLR_STEPS`].
fn clr(p_rects: &[Rect], q_rects: &[Rect], g: Dir) -> f32 {
    let (sx, sy) = g.sign();
    let mut t = 0.0_f32;
    for _ in 0..MAX_CLR_STEPS {
        let Some((p, q)) = hit_pq(p_rects, q_rects, sx * t, sy * t) else {
            break;
        };
        t += match g {
            Dir::Right => p.x + p.w + GAP - q.x - t,
            Dir::Left => q.x - t + q.w + GAP - p.x,
            Dir::Down => p.y + p.h + GAP - q.y - t,
            Dir::Up => q.y - t + q.h + GAP - p.y,
        };
    }
    t
}

/// Pick the smallest-cost direction allowed by `ok`, letting `pref` win only on a near-tie
/// (within [`TIE_PX`]) when `pref` is also allowed (artifact `pickDir`, index.html 1964).
pub(crate) fn pick_dir(
    costs: [f32; 4],
    pref: Option<Dir>,
    ok: impl Fn(Dir) -> bool,
) -> Option<Dir> {
    let mut best: Option<Dir> = None;
    for k in Dir::ALL {
        if ok(k) && best.is_none_or(|m| costs[k.idx()] < costs[m.idx()]) {
            best = Some(k);
        }
    }
    match (best, pref) {
        (Some(m), Some(g)) if ok(g) && costs[g.idx()] - costs[m.idx()] <= TIE_PX => Some(g),
        (m, _) => m,
    }
}

fn top_y(rects: &[Rect]) -> f32 {
    rects.iter().map(|r| r.y).fold(f32::INFINITY, f32::min)
}

/// Push overlapping chat sections apart (artifact `relax`, index.html 4768-4788).
///
/// Returns a `(dx, dy)` delta for each section that moved (non-zero deltas only). The mover
/// section (if present in `sections`) never moves.
pub fn relax(sections: &[ChatSection], mover: Option<Mover>) -> HashMap<SectionId, (f32, f32)> {
    relax_counted(sections, mover).0
}

/// [`relax`], with how many pushes it made (one per pass that moved something). Fewer than
/// [`MAX_PASSES`] means it settled: its last pass found every pair clear.
pub fn relax_counted(
    sections: &[ChatSection],
    mover: Option<Mover>,
) -> (HashMap<SectionId, (f32, f32)>, usize) {
    let mut cur: Vec<ChatSection> = sections
        .iter()
        .filter(|s| !s.rects.is_empty())
        .cloned()
        .collect();
    if cur.len() < 2 {
        return (HashMap::new(), 0);
    }
    let mover_idx = mover.and_then(|m| cur.iter().position(|s| s.id == m.section));
    let mover_id = mover_idx.map(|i| cur[i].id);
    let pref_dir = mover_idx.and_then(|_| mover.and_then(|m| m.dir));
    let mut deltas: HashMap<SectionId, (f32, f32)> = HashMap::new();
    let mut pushes = 0;

    for _ in 0..MAX_PASSES {
        // Afresh from the list order every pass (a stable sort), so a tie in top y keeps the
        // earlier chat first, not the previous pass's order. Top y is the artifact's section
        // `bbox().T`: the least y of the same windows.
        let mut order: Vec<usize> = (0..cur.len()).collect();
        order.sort_by(|&ia, &ib| {
            let a_is_m = Some(cur[ia].id) == mover_id;
            let b_is_m = Some(cur[ib].id) == mover_id;
            b_is_m
                .cmp(&a_is_m)
                .then_with(|| top_y(&cur[ia].rects).total_cmp(&top_y(&cur[ib].rects)))
        });
        let mut moved = false;
        'pairs: for i in 0..order.len() {
            for j in (i + 1)..order.len() {
                let (mut a, mut b) = (order[i], order[j]);
                if hit_pq(&cur[a].rects, &cur[b].rects, 0., 0.).is_none() {
                    continue;
                }
                if Some(cur[b].id) == mover_id {
                    std::mem::swap(&mut a, &mut b);
                }
                let p = &cur[a].rects;
                let q = &cur[b].rects;
                let costs = [
                    clr(p, q, Dir::Right),
                    clr(p, q, Dir::Down),
                    clr(p, q, Dir::Left),
                    clr(p, q, Dir::Up),
                ];
                let off = |k: Dir| -> (f32, f32) {
                    let (sx, sy) = k.sign();
                    (sx * costs[k.idx()], sy * costs[k.idx()])
                };
                let mr = mover_idx
                    .filter(|&mi| mi != a)
                    .map(|mi| cur[mi].rects.as_slice());
                let safe = |k: Dir| -> bool {
                    let (ox, oy) = off(k);
                    mr.is_none_or(|m_rects| hit_pq(m_rects, q, ox, oy).is_none())
                };
                let rest: Vec<Rect> = cur
                    .iter()
                    .enumerate()
                    .filter(|&(idx, _)| idx != a && idx != b)
                    .flat_map(|(_, s)| s.rects.iter().copied())
                    .collect();
                let g = pick_dir(costs, pref_dir, |k| {
                    let (ox, oy) = off(k);
                    safe(k) && hit_pq(&rest, q, ox, oy).is_none()
                })
                .or_else(|| pick_dir(costs, pref_dir, safe))
                .or_else(|| pick_dir(costs, pref_dir, |_| true))
                .unwrap_or(Dir::Down);
                let (dx, dy) = off(g);
                for r in &mut cur[b].rects {
                    r.x += dx;
                    r.y += dy;
                }
                let entry = deltas.entry(cur[b].id).or_insert((0., 0.));
                entry.0 += dx;
                entry.1 += dy;
                moved = true;
                pushes += 1;
                break 'pairs;
            }
        }
        if !moved {
            break;
        }
    }

    deltas.retain(|_, &mut (dx, dy)| dx != 0. || dy != 0.);
    (deltas, pushes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn sec(id: SectionId, rects: Vec<Rect>) -> ChatSection {
        ChatSection { id, rects }
    }

    #[test]
    fn no_overlap_moves_nothing() {
        let s = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(0., 500., 400., 300.)]),
        ];
        assert!(
            relax(
                &s,
                Some(Mover {
                    section: 10,
                    dir: Some(Dir::Down)
                })
            )
            .is_empty()
        );
    }

    #[test]
    fn windows_exactly_gap_apart_do_not_move() {
        // Exactly GAP (80 px) apart horizontally: clear.
        let exact = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(400. + GAP, 0., 400., 300.)]),
        ];
        assert!(
            relax(
                &exact,
                Some(Mover {
                    section: 10,
                    dir: Some(Dir::Right)
                })
            )
            .is_empty()
        );

        // Within the E = 0.5 tolerance inside GAP: still clear.
        let inside_eps = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(400. + GAP - EPS, 0., 400., 300.)]),
        ];
        assert!(
            relax(
                &inside_eps,
                Some(Mover {
                    section: 10,
                    dir: Some(Dir::Right)
                })
            )
            .is_empty()
        );

        // Past E = 0.5 inside GAP: pushes right by 0.6 to reach GAP.
        let past_eps = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(400. + GAP - 0.6, 0., 400., 300.)]),
        ];
        let d = relax(
            &past_eps,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Right),
            }),
        );
        let (dx, dy) = d[&11];
        assert!((dx - 0.6).abs() < 1e-3 && dy == 0., "{d:?}");
    }

    #[test]
    fn overlapping_non_mover_moves_the_shortest_clear_way() {
        // Mover 10 dropped onto the top-left of 11: down (150 + 80 = 230) is shorter than
        // right (350 + 80 = 430), left (450 + 80 = 530), up (450 + 80 = 530).
        let s = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(50., 150., 400., 300.)]),
        ];
        let d = relax(
            &s,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Right),
            }),
        );
        assert!(!d.contains_key(&10), "mover never moves: {d:?}");
        assert_eq!(d.get(&11), Some(&(0., 230.)));

        // Mover 10 dropped on the left edge of 11: right (100 + 80 = 180) is shorter than
        // down/up (300 + 80 = 380).
        let s2 = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(300., 0., 400., 300.)]),
        ];
        let d2 = relax(
            &s2,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Down),
            }),
        );
        assert_eq!(d2.get(&11), Some(&(180., 0.)));
    }

    #[test]
    fn a_near_tie_keeps_the_drag_direction() {
        // Mover 10 (0..400, 0..300), chat 11 at (200, 105) (size 400x300):
        // right cost = 400 + 80 - 200 = 280
        // down  cost = 300 + 80 - 105 = 275 (shorter by 5 px <= TIE_PX = 8)
        let s = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(200., 105., 400., 300.)]),
        ];
        let d_right = relax(
            &s,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Right),
            }),
        );
        assert_eq!(d_right.get(&11), Some(&(280., 0.)), "near-tie keeps Right");

        // Same setup with drag heading Down: Down wins.
        let d_down = relax(
            &s,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Down),
            }),
        );
        assert_eq!(d_down.get(&11), Some(&(0., 275.)));

        // Shift chat 11 to (200, 115): down cost = 265, right cost = 280 (diff 15 > 8).
        // Shortest (Down) wins even when heading Right.
        let s_far = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(200., 115., 400., 300.)]),
        ];
        let d_far = relax(
            &s_far,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Right),
            }),
        );
        assert_eq!(d_far.get(&11), Some(&(0., 265.)), "past 8 px shortest wins");
    }

    #[test]
    fn a_push_never_lands_in_the_mover() {
        // Mover M (10) sits at y = 0..300. B (11) sits at y = 400..700 (clear of M by 100 > 80).
        // C (12) sits at y = 410..550 (below B's top so C yields to B):
        //   Up cost = 550 + 80 - 400 = 230 (shortest, but lands C at y = 180..320 inside M!)
        //   Down cost = 700 + 80 - 410 = 370 (clear of M)
        //   Left / Right cost = 400 + 80 = 480
        // `safe` must reject Up and push C down (370) instead.
        let s = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(0., 400., 400., 300.)]),
            sec(12, vec![rect(0., 410., 400., 140.)]),
        ];
        let d = relax(
            &s,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Up),
            }),
        );
        assert!(!d.contains_key(&10), "mover never moves");
        let (dx, dy) = d[&12];
        let c_after = [rect(dx, 410. + dy, 400., 140.)];
        assert!(
            hit_pq(&s[0].rects, &c_after, 0., 0.).is_none(),
            "C must not land in mover M: {d:?}"
        );
        assert_eq!((dx, dy), (0., 370.), "pushed down instead of up into M");
    }

    #[test]
    fn a_clear_direction_beats_a_shorter_colliding_one() {
        // M (10) overlaps B (11); C (12) sits below B. Down (280) is shorter than Right (480),
        // but Down lands on C while Right lands clear of every other chat, so Right wins.
        let s = [
            sec(10, vec![rect(0., 100., 400., 300.)]),
            sec(11, vec![rect(0., 200., 400., 300.)]),
            sec(12, vec![rect(0., 600., 400., 300.)]),
        ];
        let d = relax(
            &s,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Down),
            }),
        );
        assert!(!d.contains_key(&10), "mover stays put");
        assert_eq!(d.get(&11), Some(&(480., 0.)), "B takes the clear way");
        assert!(!d.contains_key(&12), "C is untouched");
    }

    /// R-A4 #6: the chain settles in exactly two pushes (then a pass that moves nothing, so
    /// well inside [`MAX_PASSES`]), not by hitting the cap with everything clear.
    #[test]
    fn a_chain_of_three_settles_within_sixteen_passes() {
        // M (10) dropped onto B (11). Neighbours occupy B's four escape slots (all clear of M
        // and B initially), so pass 1 pushes B down onto C (12, shortest: 280), and pass 2
        // pushes C (lower than B) clear of both M and B.
        let s = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(0., 100., 400., 300.)]),
            sec(12, vec![rect(0., 480., 400., 300.)]),
            sec(13, vec![rect(480., 100., 400., 300.)]),
            sec(14, vec![rect(-480., 100., 400., 300.)]),
            sec(15, vec![rect(0., -380., 400., 300.)]),
        ];
        let (d, pushes) = relax_counted(
            &s,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Down),
            }),
        );
        assert_eq!(pushes, 2, "settled after two pushes: {d:?}");
        assert!(!d.contains_key(&10), "mover stays put");
        assert_eq!(d.get(&11), Some(&(0., 280.)), "pass 1 pushes B down onto C");
        assert!(d.contains_key(&12), "pass 2 pushes C clear: {d:?}");
        // Verify all pairs are clear after applying deltas.
        let final_rects: Vec<Vec<Rect>> = s
            .iter()
            .map(|c| {
                let (dx, dy) = d.get(&c.id).copied().unwrap_or((0., 0.));
                c.rects
                    .iter()
                    .map(|r| rect(r.x + dx, r.y + dy, r.w, r.h))
                    .collect()
            })
            .collect();
        for i in 0..final_rects.len() {
            for j in (i + 1)..final_rects.len() {
                assert!(
                    hit_pq(&final_rects[i], &final_rects[j], 0., 0.).is_none(),
                    "pair ({i}, {j}) still overlaps"
                );
            }
        }
    }

    /// R-A4 #4: every pass orders the sections afresh from their list order (artifact `relax`:
    /// `chats.map(...).sort(...)` each pass, a stable sort), so on a tie in top y the earlier
    /// chat stays, whatever order the previous pass left. Pass 1 pushes B (12) down onto C
    /// (11) exactly (its other ways are blocked by 13, 14, 15); in pass 2 they tie at y = 380
    /// and C, earlier in the list, stays: B takes the only safe clear way, down 380 more.
    #[test]
    fn a_tie_in_top_y_is_broken_by_list_order_every_pass() {
        let s = [
            sec(10, vec![rect(0., 0., 400., 300.)]),
            sec(11, vec![rect(0., 380., 400., 300.)]),
            sec(12, vec![rect(0., 100., 400., 300.)]),
            sec(13, vec![rect(480., 100., 400., 300.)]),
            sec(14, vec![rect(-480., 100., 400., 300.)]),
            sec(15, vec![rect(0., -380., 400., 300.)]),
        ];
        let d = relax(
            &s,
            Some(Mover {
                section: 10,
                dir: Some(Dir::Down),
            }),
        );
        assert_eq!(d.get(&12), Some(&(0., 660.)), "B yields twice: {d:?}");
        assert!(!d.contains_key(&11), "C, earlier in the list, stays: {d:?}");
    }

    #[test]
    fn without_a_mover_the_lower_chat_yields() {
        let s = [
            sec(10, vec![rect(0., 100., 400., 300.)]),
            sec(11, vec![rect(0., 250., 400., 300.)]),
        ];
        let d = relax(&s, None);
        assert!(!d.contains_key(&10), "upper chat stays");
        assert_eq!(d.get(&11), Some(&(0., 230.)), "lower chat yields");
    }

    #[test]
    fn heading_tracks_last_drag_direction_past_twelve_px() {
        let mut h = Heading::default();
        assert_eq!(h.feed(5., 5.), None, "within 12 px");
        assert_eq!(h.feed(0., 40.), Some(Dir::Down));
        // Jitter of 10 px right does not flip heading.
        assert_eq!(h.feed(10., 40.), Some(Dir::Down));
        // Zig-zag back up by 25 px: net move is still down (+15), but heading is Up.
        assert_eq!(h.feed(10., 15.), Some(Dir::Up));
        assert_eq!(h.dir(), Some(Dir::Up));
    }
}
