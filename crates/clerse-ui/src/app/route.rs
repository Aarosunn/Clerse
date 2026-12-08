//! Boxy, lane-routed connection lines. Pure: no gpui.
//!
//! Model: windows merge into vertical *bands* (columns: overlapping x-ranges); the free strips
//! between bands are *gutters*. A line leaves its anchor horizontally, runs vertically in a gutter
//! lane, and enters the target's left edge at tab height. A target in a band further right is
//! reached through every gutter in between, crossing each band in between through a horizontal
//! gap between its windows. A target in the same band (canvas-4: rows below the main window) or a
//! band further left is reached through the gutter on the source band's left.
//!
//! Each line gets its own lane in every gutter it uses. Lanes are ordered so lines do not cross:
//! for every pair, both orders are tried and an order that makes them touch is ruled out; the
//! rest is a topological sort, ties broken by "the line whose target is higher sits nearest the
//! source". Kind (attachment or branch) does not change routing: canvas-1 interleaves them
//! (branch, attachment, branch from the source outwards), so there is no kind grouping.
//!
//! Precondition for zero crossings (the layout's job): within one gutter, lines must not be in
//! opposite vertical order at their two ends, because two lines whose ends swap order in a strip
//! must cross. Such lines are still routed, just not crossing-free.

use crate::canvas::scene::Rect;

/// Distance between neighbouring tracks (vertical crossings of a band) when there is room.
pub const LANE_GAP: f32 = 7.0;
/// The lanes of one gutter share a band this wide: 2 lanes are 14 apart (canvas-2/4/5), 3 lanes
/// 7 apart (canvas-1); more lanes stay [`MIN_LANE_GAP`] apart (see [`lane_gap`]).
pub const LANE_BAND: f32 = 14.0;
/// Closest two lanes get, so many lines from one column stay distinct.
pub const MIN_LANE_GAP: f32 = 5.0;
/// First lane's distance from the sources' window edge in a gutter between two windows (canvas-1: 23).
pub const LANE_OFFSET: f32 = 23.0;
/// First lane's distance from the window in a gutter with no window on its far side (canvas-4: 24).
pub const OPEN_OFFSET: f32 = 24.0;
/// Lines enter a target at the middle of its tab (unselected tab is 31 tall; canvas-1: +15).
pub const TAB_MID: f32 = clerse_theme::tokens::TAB_WINDOW / 2.;

/// A canvas-space point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// One line to route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkSpec {
    /// Anchor: attachment icon in the margin, or the message's top corner on the window edge
    /// facing the gutter (see [`exits_left`]). The path starts exactly here.
    pub from: Point,
    pub from_win: Rect,
    pub to_win: Rect,
}

/// Whether a link leaves through the source's left side, so the caller should anchor it on the
/// window's left edge. True unless the target starts right of the source or [`drops`] below it.
pub fn exits_left(from_win: &Rect, to_win: &Rect) -> bool {
    to_win.x < from_win.x + from_win.w && !drops(from_win, to_win)
}

/// A target below its source that starts inside its x-range (a branch of the chat, V010-SPEC 6): its line
/// leaves the source's right edge, goes out [`DROP_OUT`] and drops onto the target's top edge.
pub fn drops(from_win: &Rect, to_win: &Rect) -> bool {
    to_win.x > from_win.x && to_win.x < from_win.x + from_win.w && to_win.y > from_win.y
}

/// How far a dropping line runs out of its source before it turns down (preview: 18).
pub const DROP_OUT: f32 = 18.;
/// A dropping line lands at least this far inside its target's top edge (preview: 26).
const DROP_INSET: f32 = 26.;

fn drop_path(l: &LinkSpec) -> Vec<Point> {
    let t = &l.to_win;
    let x = (l.from.x + DROP_OUT)
        .max(t.x + DROP_INSET)
        .min(t.x + t.w - DROP_INSET);
    simplify(vec![l.from, Point { x, y: l.from.y }, Point { x, y: t.y }])
}

/// Where a line enters `to_win`.
pub fn entry(to_win: &Rect) -> Point {
    Point {
        x: to_win.x,
        y: to_win.y + TAB_MID.min(to_win.h / 2.),
    }
}

/// Route every link around `windows` (all rects on the canvas). One axis-aligned polyline per
/// link, same order, for `clerse_theme::shapes::boxy_line`. A [`drops`] link is one elbow onto
/// its target's top. The rest are routed in clusters: links whose windows share a y-range (one
/// chat row) go together, among only the windows in that range, so the columns of one row do
/// not merge with another row's.
// ponytail: a path that detours through the open gap under a cluster can still meet a window
// of the row below; route against every window if that shows up.
pub fn route(links: &[LinkSpec], windows: &[Rect]) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = vec![vec![]; links.len()];
    let span = |l: &LinkSpec| {
        let (a, b) = (&l.from_win, &l.to_win);
        (a.y.min(b.y), (a.y + a.h).max(b.y + b.h))
    };
    let mut rest: Vec<usize> = vec![];
    for (i, l) in links.iter().enumerate() {
        if drops(&l.from_win, &l.to_win) {
            out[i] = drop_path(l);
        } else {
            rest.push(i);
        }
    }
    rest.sort_by(|&a, &b| span(&links[a]).0.total_cmp(&span(&links[b]).0));
    let mut k = 0;
    while k < rest.len() {
        let (lo, mut hi) = span(&links[rest[k]]);
        let mut end = k + 1;
        while end < rest.len() && span(&links[rest[end]]).0 <= hi {
            hi = hi.max(span(&links[rest[end]]).1);
            end += 1;
        }
        let ids = &rest[k..end];
        let ls: Vec<LinkSpec> = ids.iter().map(|&i| links[i]).collect();
        let ws: Vec<Rect> = windows
            .iter()
            .filter(|r| r.y < hi && r.y + r.h > lo)
            .copied()
            .collect();
        for (&i, p) in ids.iter().zip(route_cluster(&ls, &ws)) {
            out[i] = p;
        }
        k = end;
    }
    out
}

// ponytail: bands are merged x-ranges over the whole canvas, which assumes a columnar layout.
// A window bridging two columns merges them into one band; switch to per-span channel search
// if layouts stop being columnar.
fn route_cluster(links: &[LinkSpec], windows: &[Rect]) -> Vec<Vec<Point>> {
    let mut all: Vec<Rect> = windows.to_vec();
    all.extend(links.iter().flat_map(|l| [l.from_win, l.to_win]));
    let bands = merge(all.iter().map(|r| (r.x, r.x + r.w)).collect());
    let band_of = |r: &Rect| {
        bands
            .iter()
            .position(|b| b.0 <= r.x && r.x <= b.1)
            .unwrap_or(0)
    };
    // Free vertical intervals of each band, open at both ends.
    let gaps: Vec<Vec<(f32, f32)>> = bands
        .iter()
        .map(|b| {
            let ys = merge(
                all.iter()
                    .filter(|r| b.0 <= r.x && r.x <= b.1)
                    .map(|r| (r.y, r.y + r.h))
                    .collect(),
            );
            let mut lo = f32::NEG_INFINITY;
            let mut out = vec![];
            for (y0, y1) in ys {
                out.push((lo, y0));
                lo = y1;
            }
            out.push((lo, f32::INFINITY));
            out
        })
        .collect();
    let gutter = |g: isize| {
        let lo = if g >= 0 {
            bands[g as usize].1
        } else {
            f32::NEG_INFINITY
        };
        let hi = bands.get((g + 1) as usize).map_or(f32::INFINITY, |b| b.0);
        (lo, hi)
    };

    // 1. Which gutters each link runs in, and which bands it crosses between them.
    struct Plan {
        right: bool,
        gutters: Vec<isize>,
        crossed: Vec<usize>,
        tracks: Vec<f32>,
    }
    let mut plans: Vec<Plan> = links
        .iter()
        .map(|l| {
            let (a, b) = (band_of(&l.from_win), band_of(&l.to_win));
            let (gutters, crossed) = if b > a {
                ((a..b).map(|g| g as isize).collect(), (a + 1..b).collect())
            } else {
                (
                    (b as isize - 1..a as isize).rev().collect(),
                    (b..a).rev().collect::<Vec<_>>(),
                )
            };
            let n = crossed.len();
            Plan {
                right: b > a,
                gutters,
                crossed,
                tracks: vec![0.; n],
            }
        })
        .collect();

    // 2. Tracks: each band crossing takes the gap nearest the target, one track per line,
    //    ordered by target height so the gutters on either side keep the lines' order.
    // ((band, gap), target y, anchor y, link, crossing index)
    type Crossing = ((usize, usize), f32, f32, usize, usize);
    let mut by_gap: Vec<Crossing> = vec![];
    for (i, p) in plans.iter().enumerate() {
        let ty = entry(&links[i].to_win).y;
        for (c, &band) in p.crossed.iter().enumerate() {
            let dist = |g: &(f32, f32)| (g.0 - ty).max(ty - g.1).max(0.);
            let gi = (0..gaps[band].len())
                .min_by(|&x, &y| dist(&gaps[band][x]).total_cmp(&dist(&gaps[band][y])))
                .unwrap_or(0);
            by_gap.push(((band, gi), ty, links[i].from.y, i, c));
        }
    }
    by_gap.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.total_cmp(&b.2))
    });
    for group in by_gap.chunk_by(|a, b| a.0 == b.0) {
        let (band, gi) = group[0].0;
        let (lo, hi) = gaps[band][gi];
        for (k, &(_, _, _, i, c)) in group.iter().enumerate() {
            plans[i].tracks[c] = place(lo, hi, k, group.len());
        }
    }

    // 3. Hops: one per gutter, with the y it enters and leaves at and the x its horizontal
    //    stubs reach to (the wall it comes through, or the anchor / target edge at the ends).
    let mut hops: Vec<Hop> = vec![];
    for (i, (l, p)) in links.iter().zip(&plans).enumerate() {
        let mut ys = vec![l.from.y];
        ys.extend(&p.tracks);
        ys.push(entry(&l.to_win).y);
        let last = p.gutters.len() - 1;
        for (h, &g) in p.gutters.iter().enumerate() {
            let (left_wall, right_wall) = gutter(g);
            let (wall_in, wall_out) = if p.right {
                (left_wall, right_wall)
            } else {
                (right_wall, left_wall)
            };
            hops.push(Hop {
                link: i,
                gutter: g,
                x_in: if h == 0 { l.from.x } else { wall_in },
                x_out: if h == last { l.to_win.x } else { wall_out },
                y_in: ys[h],
                y_out: ys[h + 1],
            });
        }
    }

    // 4. Lanes, gutter by gutter.
    let mut lane = vec![0.; hops.len()];
    let mut ids: Vec<usize> = (0..hops.len()).collect();
    ids.sort_by_key(|&h| hops[h].gutter);
    for group in ids.chunk_by(|&a, &b| hops[a].gutter == hops[b].gutter) {
        let (lo, hi) = gutter(hops[group[0]].gutter);
        let hs: Vec<&Hop> = group.iter().map(|&h| &hops[h]).collect();
        // The band starts at the wall most lines come from.
        let from_left = 2 * hs.iter().filter(|h| h.x_in < h.x_out).count() >= hs.len();
        for (k, &h) in order(&hs, lo, hi).iter().enumerate() {
            lane[group[h]] = lane_x(lo, hi, k, group.len(), from_left);
        }
    }

    // 5. Polylines.
    let mut paths: Vec<Vec<Point>> = links.iter().map(|l| vec![l.from]).collect();
    for (h, hop) in hops.iter().enumerate() {
        let path = &mut paths[hop.link];
        path.push(Point {
            x: lane[h],
            y: hop.y_in,
        });
        path.push(Point {
            x: lane[h],
            y: hop.y_out,
        });
    }
    for (path, l) in paths.iter_mut().zip(links) {
        path.push(entry(&l.to_win));
    }
    paths.into_iter().map(simplify).collect()
}

/// One link's passage through one gutter.
struct Hop {
    link: usize,
    gutter: isize,
    x_in: f32,
    x_out: f32,
    y_in: f32,
    y_out: f32,
}

impl Hop {
    /// The three segments with the lane at `x`, as closed boxes (x0, y0, x1, y1).
    fn segs(&self, x: f32) -> [(f32, f32, f32, f32); 3] {
        let bx =
            |x0: f32, y0: f32, x1: f32, y1: f32| (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
        [
            bx(self.x_in, self.y_in, x, self.y_in),
            bx(x, self.y_in, x, self.y_out),
            bx(x, self.y_out, self.x_out, self.y_out),
        ]
    }
}

/// Lane order (left to right, as indices into `hs`) that keeps lines from touching.
fn order(hs: &[&Hop], lo: f32, hi: f32) -> Vec<usize> {
    let n = hs.len();
    let (xa, xb) = (place(lo, hi, 0, 2), place(lo, hi, 1, 2));
    let hit = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)| {
        a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
    };
    // `fits(i, j)`: i in the left lane, j in the right one, and they do not touch.
    let fits = |i: usize, j: usize| {
        let (si, sj) = (hs[i].segs(xa), hs[j].segs(xb));
        !si.iter().any(|&s| sj.iter().any(|&t| hit(s, t)))
    };
    let mut after: Vec<Vec<usize>> = vec![vec![]; n];
    let mut indeg = vec![0; n];
    for i in 0..n {
        for j in i + 1..n {
            match (fits(i, j), fits(j, i)) {
                (true, false) => {
                    after[i].push(j);
                    indeg[j] += 1;
                }
                (false, true) => {
                    after[j].push(i);
                    indeg[i] += 1;
                }
                _ => {} // free either way, or crossing is forced by the layout
            }
        }
    }
    // Tie-break: lines free either way keep the links' input order (hs is in link order).
    let key: Vec<f32> = (0..n).map(|i| i as f32).collect();
    let mut done = vec![false; n];
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        // ponytail: O(n³) over one gutter's lines; fine for tens of lines.
        let Some(i) = (0..n).filter(|&i| !done[i]).min_by(|&a, &b| {
            (indeg[a] > 0)
                .cmp(&(indeg[b] > 0))
                .then(key[a].total_cmp(&key[b]))
        }) else {
            break;
        };
        done[i] = true;
        out.push(i);
        for &j in &after[i] {
            indeg[j] -= 1;
        }
    }
    out
}

/// Distance between neighbouring lanes when `n` lines share a gutter: clamp(14 / (n - 1), 5, 14).
pub fn lane_gap(n: usize) -> f32 {
    if n > 1 {
        (LANE_BAND / (n - 1) as f32).clamp(MIN_LANE_GAP, LANE_BAND)
    } else {
        0.
    }
}

/// Lane `k` of `n` (ascending x) in the gutter (lo, hi): a [`LANE_BAND`]-wide band starting
/// [`LANE_OFFSET`] from the wall the lines come from ([`OPEN_OFFSET`] when the far side is open).
/// A gutter too narrow for that squeezes the lanes evenly round its middle.
fn lane_x(lo: f32, hi: f32, k: usize, n: usize, from_left: bool) -> f32 {
    let (kf, nf) = (k as f32, n as f32);
    let gap = lane_gap(n);
    let span = (nf - 1.) * gap;
    match (lo.is_finite(), hi.is_finite()) {
        (true, true) if hi - lo >= 2. * LANE_OFFSET + span => {
            if from_left {
                lo + LANE_OFFSET + kf * gap
            } else {
                hi - LANE_OFFSET - span + kf * gap
            }
        }
        (false, true) => hi - OPEN_OFFSET - span + kf * gap,
        (true, false) => lo + OPEN_OFFSET + kf * gap,
        _ => place(lo, hi, k, n),
    }
}

/// Position `k` of `n` evenly spaced tracks in the channel (lo, hi), ascending, centred.
fn place(lo: f32, hi: f32, k: usize, n: usize) -> f32 {
    let (k, n) = (k as f32, n as f32);
    match (lo.is_finite(), hi.is_finite()) {
        (true, true) => {
            let gap = LANE_GAP.min((hi - lo) / (n + 1.));
            (lo + hi) / 2. + (k - (n - 1.) / 2.) * gap
        }
        (false, true) => hi - OPEN_OFFSET - (n - 1. - k) * LANE_BAND,
        (true, false) => lo + OPEN_OFFSET + k * LANE_BAND,
        (false, false) => k * LANE_GAP, // no windows at all; nothing to avoid
    }
}

/// Sort and merge overlapping or touching intervals.
fn merge(mut iv: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    iv.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, f32)> = vec![];
    for (a, b) in iv {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Drop repeated points and middle points of straight runs (boxy_line needs real corners).
fn simplify(pts: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last() == Some(&p) {
            continue;
        }
        if let [.., a, b] = out[..]
            && ((a.x == b.x && b.x == p.x) || (a.y == b.y && b.y == p.y))
        {
            out.pop();
        }
        out.push(p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::LinkKind;
    use crate::fixtures;

    #[test]
    fn canvas_1_links() {
        let scene = fixtures::load("canvas-1").unwrap();
        let rect = |id| scene.windows.iter().find(|w| w.id == id).unwrap().rect;
        let rects: Vec<Rect> = scene.windows.iter().map(|w| w.rect).collect();
        let main = rect(1);
        let edge = main.x + main.w;
        // Anchors measured on design/canvas/canvas-1-workbench.png (2x px / 2).
        let anchor = |l: &crate::canvas::scene::Link| match (l.kind, l.from_item) {
            (LinkKind::Branch, 1) => Point { x: edge, y: 263. },
            (LinkKind::Branch, _) => Point { x: edge, y: 426. },
            (_, _) => Point { x: 873., y: 571. },
        };
        let links: Vec<LinkSpec> = scene
            .links
            .iter()
            .map(|l| LinkSpec {
                from: anchor(l),
                from_win: main,
                to_win: rect(l.to_win),
            })
            .collect();
        assert_eq!(links.len(), 3);
        let paths = route(&links, &rects);
        let mut lanes = vec![];
        for (p, l) in paths.iter().zip(&links) {
            assert_eq!(p[0], l.from);
            assert_eq!(*p.last().unwrap(), entry(&l.to_win));
            assert_eq!(p.len(), 4, "exit, lane, entry: {p:?}");
            for w in p.windows(2) {
                assert!(w[0].x == w[1].x || w[0].y == w[1].y, "diagonal in {p:?}");
            }
            assert!(p[1].x > edge && p[1].x < l.to_win.x, "lane outside gutter");
            lanes.push(p[1].x);
        }
        lanes.sort_by(f32::total_cmp);
        lanes.dedup();
        assert_eq!(lanes.len(), 3, "lanes not distinct");
    }

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn a_branch_below_right_gets_one_elbow_onto_its_top() {
        let chat = r(382., 124., 511., 773.);
        let branch = r(837., 869., 588., 220.);
        assert!(drops(&chat, &branch));
        assert!(!exits_left(&chat, &branch), "anchored on the right edge");
        let from = Point { x: 893., y: 400. };
        let p = route(
            &[LinkSpec {
                from,
                from_win: chat,
                to_win: branch,
            }],
            &[chat, branch],
        );
        let x = 893. + DROP_OUT;
        assert_eq!(
            p[0],
            vec![from, Point { x, y: 400. }, Point { x, y: branch.y }]
        );
        // A window right of or straight below its source is not a drop.
        assert!(!drops(&chat, &r(960., 124., 588., 220.)));
        assert!(!drops(&chat, &r(382., 950., 511., 220.)));
    }

    #[test]
    fn rows_route_apart_so_one_rows_columns_do_not_merge_with_anothers() {
        // Row 1: chat and a Viewer right of it. Row 2 (below): a wide window bridging the gutter
        // of row 1. Routed together, it would merge the two columns into one band.
        let chat = r(382., 124., 511., 773.);
        let viewer = r(960., 124., 600., 200.);
        let wide = r(382., 1000., 1400., 600.);
        let link = LinkSpec {
            from: Point { x: 893., y: 300. },
            from_win: chat,
            to_win: viewer,
        };
        let p = &route(&[link], &[chat, viewer, wide])[0];
        assert_eq!(*p.last().unwrap(), entry(&viewer));
        assert!(p.iter().all(|q| q.x >= 893. && q.y < 1000.), "{p:?}");
    }

    #[test]
    fn simplify_drops_straight_runs() {
        let p = |x, y| Point { x, y };
        let s = simplify(vec![p(0., 5.), p(10., 5.), p(10., 5.), p(20., 5.)]);
        assert_eq!(s, vec![p(0., 5.), p(20., 5.)]);
    }
}
