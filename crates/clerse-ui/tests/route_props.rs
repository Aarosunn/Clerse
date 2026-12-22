//! Property test for `route`: random columnar layouts, checked with an independent geometry check.

use clerse_ui::app::route::{LinkSpec, Point, TAB_MID, route};
use clerse_ui::canvas::scene::{LinkKind, Rect};

/// xorshift64: tiny deterministic PRNG, no dependency.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub(crate) fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// Inclusive.
    pub(crate) fn n(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.next() % (hi - lo + 1) as u64) as usize
    }
    fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}
fn right(r: &Rect) -> f32 {
    r.x + r.w
}
fn bottom(r: &Rect) -> f32 {
    r.y + r.h
}
fn tab(r: &Rect) -> f32 {
    r.y + TAB_MID
}

struct Layout {
    windows: Vec<Rect>,
    links: Vec<LinkSpec>,
    kinds: Vec<LinkKind>,
}

/// A column of `count` windows at `x`, top at `y`.
fn stack(r: &mut Rng, x: f32, w: f32, count: usize, mut y: f32) -> Vec<Rect> {
    (0..count)
        .map(|_| {
            let win = rect(x, y, w, r.f(40., 300.));
            y = bottom(&win) + r.f(15., 80.);
            win
        })
        .collect()
}

/// `n` sorted anchor heights inside `win`, at least 3 apart.
fn anchors(r: &mut Rng, win: &Rect, n: usize) -> Vec<f32> {
    let span = win.h - 20. - 3. * n as f32;
    let mut ys: Vec<f32> = (0..n).map(|_| r.f(0., span)).collect();
    ys.sort_by(f32::total_cmp);
    ys.iter()
        .enumerate()
        .map(|(i, y)| win.y + 10. + y + 3. * i as f32)
        .collect()
}

/// Optional parked column on the far left (obstacles only).
fn parked(r: &mut Rng, main: &Rect) -> Vec<Rect> {
    if !r.coin() {
        return vec![];
    }
    let x = main.x - r.f(50., 120.) - 220.;
    (0..r.n(1, 4))
        .map(|i| rect(x, main.y + 56. * i as f32, 220., 44.))
        .collect()
}

fn kind(r: &mut Rng) -> LinkKind {
    if r.coin() {
        LinkKind::Branch
    } else {
        LinkKind::Attachment
    }
}

/// Right-going link from `main`: branches anchor on the edge, attachments on the margin icon.
fn right_link(main: &Rect, y: f32, to: Rect, k: LinkKind) -> LinkSpec {
    let x = right(main) - if k == LinkKind::Attachment { 20. } else { 0. };
    LinkSpec {
        from: Point { x, y },
        from_win: *main,
        to_win: to,
    }
}

/// Family A: main column, targets in one or two columns to the right (canvas-1 style).
fn family_a(r: &mut Rng) -> Layout {
    let main = rect(400., 100., r.f(400., 600.), r.f(500., 1400.));
    let mut windows = vec![main];
    windows.extend(parked(r, &main));
    let n = r.n(1, 12);
    let n2 = if r.coin() { r.n(0, n) } else { 0 };
    let c1x = right(&main) + r.f(50., 120.);
    let c1w = r.f(300., 500.);
    let top = main.y + r.f(-150., 150.);
    let col1 = stack(r, c1x, c1w, n - n2, top);
    // Column 2: a target's tab must face a gap in column 1 (the layout precondition: lines keep
    // their order through column 1). Shift down into the gap below any window it would face.
    let c2x = c1x + c1w + r.f(50., 120.);
    let c2w = r.f(300., 500.);
    let mut col2 = vec![];
    let mut y = main.y + r.f(-150., 150.);
    for _ in 0..n2 {
        let h = r.f(40., 300.);
        if let Some(i) = col1
            .iter()
            .position(|w| w.y <= y + TAB_MID && y + TAB_MID <= bottom(w))
        {
            let gap = col1
                .get(i + 1)
                .map_or(40., |next| next.y - bottom(&col1[i]));
            y = bottom(&col1[i]) + gap / 2. - TAB_MID;
        }
        col2.push(rect(c2x, y, c2w, h));
        y += h + r.f(15., 80.);
    }
    let mut targets: Vec<Rect> = col1.into_iter().chain(col2).collect();
    windows.extend(&targets);
    targets.sort_by(|a, b| tab(a).total_cmp(&tab(b)));
    let ys = anchors(r, &main, targets.len());
    let kinds: Vec<LinkKind> = (0..targets.len()).map(|_| kind(r)).collect();
    let links = targets
        .iter()
        .zip(&ys)
        .zip(&kinds)
        .map(|((t, &y), &k)| right_link(&main, y, *t, k))
        .collect();
    Layout {
        windows,
        links,
        kinds,
    }
}

/// Family B: branch rows stacked below-left of main (left gutter) plus a right column
/// (canvas-4 style).
fn family_b(r: &mut Rng) -> Layout {
    let main = rect(400., 100., r.f(400., 600.), r.f(400., 800.));
    let mut windows = vec![main];
    windows.extend(parked(r, &main));
    let nl = r.n(0, 6);
    let nr = r.n(if nl == 0 { 1 } else { 0 }, 12 - nl);
    let mut below = vec![];
    let mut y = bottom(&main) + r.f(30., 80.);
    for _ in 0..nl {
        let w = rect(main.x, y, r.f(200., main.w), r.f(40., 300.));
        y = bottom(&w) + r.f(30., 80.);
        below.push(w);
    }
    let rx = right(&main) + r.f(50., 120.);
    let (rw, top) = (r.f(300., 500.), main.y + r.f(-100., 100.));
    let side = stack(r, rx, rw, nr, top);
    windows.extend(&below);
    windows.extend(&side);

    // Which anchors go left: a shuffled mask with nl trues.
    let mut left: Vec<bool> = (0..nl + nr).map(|i| i < nl).collect();
    for i in (1..left.len()).rev() {
        left.swap(i, r.n(0, i));
    }
    let ys = anchors(r, &main, nl + nr);
    // Left lines nest (earliest anchor → lowest row, as canvas-4); right lines keep order.
    let mut below_iter = below.iter().rev();
    let mut side_iter = side.iter();
    let mut links = vec![];
    let mut kinds = vec![];
    for (&y, &l) in ys.iter().zip(&left) {
        let k = kind(r);
        links.push(if l {
            LinkSpec {
                from: Point { x: main.x, y },
                from_win: main,
                to_win: *below_iter.next().unwrap(),
            }
        } else {
            right_link(&main, y, *side_iter.next().unwrap(), k)
        });
        kinds.push(k);
    }
    Layout {
        windows,
        links,
        kinds,
    }
}

type Seg = (f32, f32, f32, f32);

fn segs(p: &[Point]) -> Vec<Seg> {
    p.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            (a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
        })
        .collect()
}

/// Closed boxes touch: covers crossing, T-touch and collinear overlap.
fn touch(a: Seg, b: Seg) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}

/// Segment enters the open interior of `r`.
fn inside(s: Seg, r: &Rect) -> bool {
    s.0 < right(r) && s.2 > r.x && s.1 < bottom(r) && s.3 > r.y
}

fn check(l: &Layout, paths: &[Vec<Point>]) -> Result<(), String> {
    if paths.len() != l.links.len() {
        return Err(format!("{} paths for {} links", paths.len(), l.links.len()));
    }
    for (i, (p, link)) in paths.iter().zip(&l.links).enumerate() {
        let (first, last) = (p[0], *p.last().unwrap());
        let to = link.to_win;
        if p.len() < 2 || first != link.from {
            return Err(format!("path {i} does not start at its anchor: {p:?}"));
        }
        if last.x != to.x || last.y < to.y || last.y > bottom(&to) || p[p.len() - 2].x >= last.x {
            return Err(format!(
                "path {i} does not enter its target's left edge: {p:?}"
            ));
        }
        for w in p.windows(2) {
            if w[0].x != w[1].x && w[0].y != w[1].y {
                return Err(format!("path {i} has a diagonal: {p:?}"));
            }
        }
        for s in segs(p) {
            for w in &l.windows {
                if *w != link.from_win && *w != to && inside(s, w) {
                    return Err(format!("path {i} crosses window {w:?}: {p:?}"));
                }
            }
        }
    }
    for i in 0..paths.len() {
        for j in i + 1..paths.len() {
            if l.kinds[i] == LinkKind::Attachment && l.kinds[j] == LinkKind::Attachment {
                continue; // only branch/branch and branch/attachment must stay apart
            }
            let sj = segs(&paths[j]);
            if segs(&paths[i])
                .iter()
                .any(|&a| sj.iter().any(|&b| touch(a, b)))
            {
                return Err(format!(
                    "paths {i} ({:?}) and {j} ({:?}) touch:\n{:?}\n{:?}",
                    l.kinds[i], l.kinds[j], paths[i], paths[j]
                ));
            }
        }
    }
    Ok(())
}

fn run(family: fn(&mut Rng) -> Layout, name: &str) {
    for seed in 1..=500u64 {
        let l = family(&mut Rng::new(seed));
        if let Err(e) = check(&l, &route(&l.links, &l.windows)) {
            panic!("{name} seed {seed}: {e}");
        }
    }
}

#[test]
fn right_columns() {
    run(family_a, "right columns");
}

#[test]
fn rows_below_left() {
    run(family_b, "rows below-left");
}
