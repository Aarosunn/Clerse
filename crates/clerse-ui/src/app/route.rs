//! Boxy connection lines. *Bands* are columns of windows (overlapping x-ranges), *gutters* the free
//! strips between them: a line runs down a *lane* of a gutter and crosses a band on a *track*
//! between its windows. Two lines whose ends swap their order within one gutter have to cross.

use crate::canvas::scene::Rect;

pub const LANE_GAP: f32 = 7.0;
pub const LANE_BAND: f32 = 14.0;
pub const MIN_LANE_GAP: f32 = 5.0;
pub const LANE_OFFSET: f32 = 23.0;
pub const OPEN_OFFSET: f32 = 24.0;
pub const TAB_MID: f32 = clerse_theme::tokens::TAB_WINDOW / 2.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkSpec {
    pub from: Point,
    pub from_win: Rect,
    pub to_win: Rect,
}

pub fn exits_left(from_win: &Rect, to_win: &Rect) -> bool {
    to_win.x < from_win.x + from_win.w && !drops(from_win, to_win)
}

pub fn drops(from_win: &Rect, to_win: &Rect) -> bool {
    to_win.x > from_win.x && to_win.x < from_win.x + from_win.w && to_win.y > from_win.y
}

pub const DROP_OUT: f32 = 18.;
const DROP_INSET: f32 = 26.;

fn drop_path(l: &LinkSpec, windows: &[Rect]) -> Vec<Point> {
    let (chat, card) = (&l.from_win, &l.to_win);
    let down = (l.from.x + DROP_OUT)
        .max(card.x + DROP_INSET)
        .min(card.x + card.w - DROP_INSET);
    if down <= chat.x + chat.w && card.y > chat.y + chat.h {
        return path_around_chat(l, down, windows);
    }
    let at = |x, y| Point { x, y };
    simplify(vec![l.from, at(down, l.from.y), at(down, card.y)])
}

fn path_around_chat(l: &LinkSpec, down: f32, windows: &[Rect]) -> Vec<Point> {
    let (chat, card) = (&l.from_win, &l.to_win);
    let edge = chat.x + chat.w;
    let room = windows
        .iter()
        .filter(|w| w.x >= edge && w.y < card.y && w.y + w.h > l.from.y)
        .map(|w| w.x - edge)
        .fold(f32::INFINITY, f32::min);
    let out = edge + DROP_OUT.min(room / 2.);

    let in_the_way = || windows.iter().filter(|w| w.x < out && w.x + w.w > down);
    let gap_top = in_the_way()
        .map(|w| w.y + w.h)
        .filter(|&bottom| bottom <= card.y)
        .fold(chat.y + chat.h, f32::max);
    let gap_bottom = in_the_way()
        .map(|w| w.y)
        .filter(|&top| top > gap_top)
        .fold(card.y, f32::min);
    let across = (gap_top + gap_bottom) / 2.;

    let at = |x, y| Point { x, y };
    let mut path = vec![l.from, at(out, l.from.y), at(out, across)];
    let widest_turn = (out - edge) + (across - gap_top);
    let turn_end = out - 2. * widest_turn;
    if turn_end > down {
        path.push(at(turn_end, across));
    }
    path.extend([at(down, across), at(down, card.y)]);
    path
}

pub fn entry(to_win: &Rect) -> Point {
    Point {
        x: to_win.x,
        y: to_win.y + TAB_MID.min(to_win.h / 2.),
    }
}

pub fn route(links: &[LinkSpec], windows: &[Rect]) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = vec![vec![]; links.len()];
    let span = |l: &LinkSpec| {
        let (a, b) = (&l.from_win, &l.to_win);
        (a.y.min(b.y), (a.y + a.h).max(b.y + b.h))
    };
    let mut rest: Vec<usize> = vec![];
    for (i, l) in links.iter().enumerate() {
        if drops(&l.from_win, &l.to_win) {
            out[i] = drop_path(l, windows);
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

    struct Crossing {
        gap: (usize, usize),
        target_y: f32,
        anchor_y: f32,
        link: usize,
        index: usize,
    }
    let mut by_gap: Vec<Crossing> = vec![];
    for (i, p) in plans.iter().enumerate() {
        let ty = entry(&links[i].to_win).y;
        for (c, &band) in p.crossed.iter().enumerate() {
            let dist = |g: &(f32, f32)| (g.0 - ty).max(ty - g.1).max(0.);
            let gi = (0..gaps[band].len())
                .min_by(|&x, &y| dist(&gaps[band][x]).total_cmp(&dist(&gaps[band][y])))
                .unwrap_or(0);
            by_gap.push(Crossing {
                gap: (band, gi),
                target_y: ty,
                anchor_y: links[i].from.y,
                link: i,
                index: c,
            });
        }
    }
    by_gap.sort_by(|a, b| {
        (a.gap.cmp(&b.gap))
            .then(a.target_y.total_cmp(&b.target_y))
            .then(a.anchor_y.total_cmp(&b.anchor_y))
    });
    for group in by_gap.chunk_by(|a, b| a.gap == b.gap) {
        let (band, gi) = group[0].gap;
        let (lo, hi) = gaps[band][gi];
        for (k, c) in group.iter().enumerate() {
            plans[c.link].tracks[c.index] = place(lo, hi, k, group.len());
        }
    }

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

    let mut lane = vec![0.; hops.len()];
    let mut ids: Vec<usize> = (0..hops.len()).collect();
    ids.sort_by_key(|&h| hops[h].gutter);
    for group in ids.chunk_by(|&a, &b| hops[a].gutter == hops[b].gutter) {
        let (lo, hi) = gutter(hops[group[0]].gutter);
        let hs: Vec<&Hop> = group.iter().map(|&h| &hops[h]).collect();
        let from_left = 2 * hs.iter().filter(|h| h.x_in < h.x_out).count() >= hs.len();
        for (k, &h) in order(&hs, lo, hi).iter().enumerate() {
            lane[group[h]] = lane_x(lo, hi, k, group.len(), from_left);
        }
    }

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

struct Hop {
    link: usize,
    gutter: isize,
    x_in: f32,
    x_out: f32,
    y_in: f32,
    y_out: f32,
}

impl Hop {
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

fn order(hs: &[&Hop], lo: f32, hi: f32) -> Vec<usize> {
    let n = hs.len();
    let (xa, xb) = (place(lo, hi, 0, 2), place(lo, hi, 1, 2));
    let hit = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)| {
        a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
    };
    let clear_left_of = |i: usize, j: usize| {
        let (si, sj) = (hs[i].segs(xa), hs[j].segs(xb));
        !si.iter().any(|&s| sj.iter().any(|&t| hit(s, t)))
    };
    let mut after: Vec<Vec<usize>> = vec![vec![]; n];
    let mut indeg = vec![0; n];
    for i in 0..n {
        for j in i + 1..n {
            match (clear_left_of(i, j), clear_left_of(j, i)) {
                (true, false) => {
                    after[i].push(j);
                    indeg[j] += 1;
                }
                (false, true) => {
                    after[j].push(i);
                    indeg[i] += 1;
                }
                _ => {}
            }
        }
    }
    let key: Vec<f32> = (0..n).map(|i| i as f32).collect();
    let mut done = vec![false; n];
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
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

pub fn lane_gap(n: usize) -> f32 {
    if n > 1 {
        (LANE_BAND / (n - 1) as f32).clamp(MIN_LANE_GAP, LANE_BAND)
    } else {
        0.
    }
}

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

fn place(lo: f32, hi: f32, k: usize, n: usize) -> f32 {
    let (k, n) = (k as f32, n as f32);
    match (lo.is_finite(), hi.is_finite()) {
        (true, true) => {
            let gap = LANE_GAP.min((hi - lo) / (n + 1.));
            (lo + hi) / 2. + (k - (n - 1.) / 2.) * gap
        }
        (false, true) => hi - OPEN_OFFSET - (n - 1. - k) * LANE_BAND,
        (true, false) => lo + OPEN_OFFSET + k * LANE_BAND,
        (false, false) => k * LANE_GAP,
    }
}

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
        assert!(!drops(&chat, &r(960., 124., 588., 220.)));
        assert!(!drops(&chat, &r(382., 950., 511., 220.)));
    }

    #[test]
    fn rows_route_apart_so_one_rows_columns_do_not_merge_with_anothers() {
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

    fn right(w: &Rect) -> f32 {
        w.x + w.w
    }

    fn bottom(w: &Rect) -> f32 {
        w.y + w.h
    }

    fn line_from(chat: Rect, y: f32, card: Rect) -> LinkSpec {
        LinkSpec {
            from: Point { x: right(&chat), y },
            from_win: chat,
            to_win: card,
        }
    }

    fn crosses(path: &[Point], win: &Rect) -> bool {
        path.windows(2).any(|p| {
            let (a, b) = (p[0], p[1]);
            a.x.min(b.x) < right(win)
                && a.x.max(b.x) > win.x
                && a.y.min(b.y) < bottom(win)
                && a.y.max(b.y) > win.y
        })
    }

    fn as_drawn(path: &[Point]) -> Vec<Point> {
        let pts: Vec<_> = (path.iter())
            .map(|p| gpui::point(gpui::px(p.x), gpui::px(p.y)))
            .collect();
        let radius = gpui::px(clerse_theme::tokens::VIEWER_LINK_RADIUS);
        let line = clerse_theme::shapes::boxy_line(&pts, radius).unwrap();
        (line.flatten().iter())
            .map(|p| Point { x: p.x, y: p.y })
            .collect()
    }

    fn check_drop(link: &LinkSpec, path: &[Point]) {
        let (chat, card) = (&link.from_win, &link.to_win);
        assert_eq!(path[0], link.from);
        let end = path.last().unwrap();
        assert_eq!(end.y, card.y, "ends on the top of {card:?}: {path:?}");
        assert!(card.x < end.x && end.x < right(card), "{card:?}: {path:?}");
        for p in path.windows(2) {
            assert!(p[0].x == p[1].x || p[0].y == p[1].y, "diagonal: {path:?}");
        }
        assert!(path[1].x > right(chat), "on the edge, {card:?}: {path:?}");
        assert!(!crosses(path, chat), "inside the chat, {card:?}: {path:?}");
        assert!(!crosses(path, card), "inside the card, {card:?}: {path:?}");
        let drawn = as_drawn(path);
        assert!(!crosses(&drawn, chat), "a round corner, {card:?}: {path:?}");
    }

    const TALL_CHAT: Rect = Rect {
        x: 0.,
        y: 0.,
        w: 872.,
        h: 873.,
    };

    #[test]
    fn a_line_to_a_card_below_goes_around_its_chat() {
        let card = r(412., 954., 324., 600.);
        let link = line_from(TALL_CHAT, 56., card);
        let path = &route(&[link], &[TALL_CHAT, card])[0];
        check_drop(&link, path);
        let corners = simplify(path.clone());
        let at = |x, y| Point { x, y };
        let (out, down, between) = (872. + DROP_OUT, 736. - DROP_INSET, (873. + 954.) / 2.);
        assert_eq!(
            corners,
            [
                link.from,
                at(out, 56.),
                at(out, between),
                at(down, between),
                at(down, 954.)
            ]
        );
    }

    #[test]
    fn a_line_to_a_card_below_stays_outside_its_chat_wherever_the_card_stands() {
        for gap in [1., 7., 14., 40., 81., 400.] {
            for w in [120., 324., 600.] {
                for x in [1., 100., 272., 412., 540., 574., 700., 771., 871.] {
                    for y in [4., 436., 869.] {
                        let card = r(x, 873. + gap, w, 300.);
                        let link = line_from(TALL_CHAT, y, card);
                        check_drop(&link, &route(&[link], &[TALL_CHAT, card])[0]);
                    }
                }
            }
        }
    }

    #[test]
    fn a_line_around_its_chat_keeps_clear_of_a_close_neighbour() {
        let card = r(412., 954., 324., 600.);
        for (room, out) in [(1., 0.5), (14., 7.), (36., 18.), (80., 18.)] {
            let neighbour = r(872. + room, 0., 500., 1600.);
            let link = line_from(TALL_CHAT, 56., card);
            let path = &route(&[link], &[TALL_CHAT, card, neighbour])[0];
            check_drop(&link, path);
            assert_eq!(path[1].x, 872. + out, "{room} px of room");
            assert!(!crosses(path, &neighbour), "{path:?}");
        }
        for (y, h) in [(-600., 640.), (1000., 600.)] {
            let elsewhere = r(873., y, 500., h);
            let link = line_from(TALL_CHAT, 56., card);
            let path = &route(&[link], &[TALL_CHAT, card, elsewhere])[0];
            assert_eq!(path[1].x, 872. + DROP_OUT, "not beside the line: {y}");
        }
    }

    #[test]
    fn lines_to_two_cards_below_one_chat_cross_neither_card() {
        let beside = [r(60., 954., 324., 600.), r(412., 900., 324., 600.)];
        let stacked = [r(412., 954., 324., 200.), r(380., 1200., 324., 200.)];
        for cards in [beside, stacked] {
            let links = cards.map(|card| line_from(TALL_CHAT, 56., card));
            let paths = route(&links, &[TALL_CHAT, cards[0], cards[1]]);
            for (link, path) in links.iter().zip(&paths) {
                check_drop(link, path);
                for card in &cards {
                    assert!(!crosses(&as_drawn(path), card), "{card:?}: {path:?}");
                }
            }
        }
    }

    #[test]
    fn a_card_that_overlaps_its_chat_keeps_the_straight_way_down() {
        let card = r(412., 800., 324., 600.);
        let link = line_from(TALL_CHAT, 56., card);
        let down = 736. - DROP_INSET;
        assert_eq!(
            route(&[link], &[TALL_CHAT, card])[0],
            [
                link.from,
                Point { x: down, y: 56. },
                Point { x: down, y: 800. }
            ]
        );
    }

    #[test]
    fn simplify_drops_straight_runs() {
        let p = |x, y| Point { x, y };
        let s = simplify(vec![p(0., 5.), p(10., 5.), p(10., 5.), p(20., 5.)]);
        assert_eq!(s, vec![p(0., 5.), p(20., 5.)]);
    }
}
