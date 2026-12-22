//! Layered graph layout (Sugiyama style), shared by flows, graphs and logic circuits.
//!
//! Works in (main, cross): layers follow each other along `main`, a layer's nodes sit side by side
//! along `cross`. The caller swaps axes for its direction. Between two layers of nodes there is a
//! thin layer for labels and passing edges, so a label owns its place and an edge that skips a
//! layer goes around the nodes in it.
//!
//! Deterministic, and nodes keep the order they were written in unless moving one removes a
//! crossing: one more edge at the end of the input disturbs little.

use crate::node::P;

pub struct Edge {
    pub from: usize,
    pub to: usize,
    /// Label size as (main, cross).
    pub label: Option<P>,
    /// Fixed offset from the target's centre along cross (a gate's input pin).
    pub pin: Option<f32>,
}

pub struct Options {
    /// Least gap between things in one layer.
    pub gap: f32,
    /// Least gap between a node layer and the thin layer beside it.
    pub channel: f32,
    /// Look harder for an order with fewer crossings, at the price of more moving about while the
    /// input grows.
    pub ties: bool,
}

#[derive(Default)]
pub struct Layout {
    /// Each node's centre.
    pub nodes: Vec<P>,
    /// Each edge's corners from `from` to `to`; empty for a self loop.
    pub edges: Vec<Vec<P>>,
    /// Each label's centre.
    pub labels: Vec<Option<P>>,
    /// Where each edge passes the node layers it skips.
    pub vias: Vec<Vec<P>>,
    pub size: P,
}

struct Vertex {
    size: P,
    rank: usize,
    real: bool,
    c: f32,
}

/// One step of an edge's chain between neighbouring ranks.
struct Link {
    a: usize,
    b: usize,
    /// Port offsets from the centres of `a` and `b`.
    oa: f32,
    ob: f32,
    pin: Option<f32>,
    /// Feedback into a pin: the caller draws it another way, so it takes no port.
    unseen: bool,
    /// Links that leave a node together share this.
    net: usize,
}

pub fn layout(sizes: &[P], edges: &[Edge], opt: &Options) -> Layout {
    let n = sizes.len();
    if n == 0 {
        return Layout::default();
    }
    let back = back_edges(n, edges);
    let ends = |i: usize| {
        let e = &edges[i];
        if back[i] {
            (e.to, e.from)
        } else {
            (e.from, e.to)
        }
    };
    // Longest path from a root. Acyclic now, so n rounds settle it.
    let mut rank = vec![0usize; n];
    for _ in 0..n {
        let mut moved = false;
        for (i, e) in edges.iter().enumerate() {
            let (a, b) = ends(i);
            if e.from != e.to && rank[b] < rank[a] + 1 {
                rank[b] = rank[a] + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let mut vs: Vec<Vertex> = (0..n)
        .map(|i| Vertex {
            size: sizes[i],
            rank: rank[i] * 2,
            real: true,
            c: 0.,
        })
        .collect();
    let mut links: Vec<Link> = Vec::new();
    let mut chains: Vec<Vec<usize>> = Vec::new();
    let mut label_at: Vec<Option<usize>> = vec![None; edges.len()];
    for (i, e) in edges.iter().enumerate() {
        let mut chain = Vec::new();
        if e.from != e.to {
            let (a, b) = ends(i);
            let mut prev = a;
            for r in rank[a] * 2 + 1..=rank[b] * 2 {
                let last = r == rank[b] * 2;
                let v = if last {
                    b
                } else {
                    let has = e.label.filter(|_| r == rank[a] * 2 + 1);
                    if has.is_some() {
                        label_at[i] = Some(vs.len());
                    }
                    vs.push(Vertex {
                        size: has.unwrap_or((0., 6.)),
                        rank: r,
                        real: false,
                        c: 0.,
                    });
                    vs.len() - 1
                };
                chain.push(links.len());
                let net = if prev == a && !back[i] {
                    a
                } else {
                    n + links.len()
                };
                let pin = e.pin.filter(|_| last && !back[i]);
                links.push(Link {
                    a: prev,
                    b: v,
                    oa: 0.,
                    ob: 0.,
                    pin,
                    unseen: back[i] && e.pin.is_some(),
                    net,
                });
                prev = v;
            }
        }
        chains.push(chain);
    }

    let mut ranks: Vec<Vec<usize>> = vec![Vec::new(); vs.iter().map(|v| v.rank).max().unwrap() + 1];
    for (i, v) in vs.iter().enumerate() {
        ranks[v.rank].push(i);
    }
    order(&mut ranks, vs.len(), &links, opt.ties);
    let mut pos = vec![0f32; vs.len()];
    for r in &ranks {
        r.iter().enumerate().for_each(|(i, v)| pos[*v] = i as f32);
    }
    ports(&vs, &mut links, &pos);
    place(&ranks, &mut vs, &links, opt.gap);
    straighten(&ranks, &mut vs, &links);

    // Shift so the smallest coordinate is 0.
    let min = vs
        .iter()
        .map(|v| v.c - v.size.1 / 2.)
        .fold(f32::MAX, f32::min);
    vs.iter_mut().for_each(|v| v.c -= min);
    let cross = vs.iter().map(|v| v.c + v.size.1 / 2.).fold(0., f32::max);

    // Main positions, and where in each channel every link turns.
    let mut turn = vec![0f32; links.len()];
    let mut main = 0.;
    let mut mid = vec![0f32; ranks.len()];
    for (r, members) in ranks.iter().enumerate() {
        let depth = members.iter().map(|v| vs[*v].size.0).fold(0., f32::max);
        mid[r] = main + depth / 2.;
        main += depth;
        let here: Vec<usize> = (0..links.len())
            .filter(|l| vs[links[*l].a].rank == r)
            .collect();
        if here.is_empty() {
            continue;
        }
        let (track, count) = tracks(&here, &links, &vs);
        let gap = opt.channel.max((count + 1) as f32 * 9.);
        for (l, t) in here.iter().zip(track) {
            turn[*l] = main + gap * (t + 1) as f32 / (count + 1) as f32;
        }
        main += gap;
    }

    let mut out = Layout {
        size: (main, cross),
        ..Layout::default()
    };
    out.nodes = (0..n).map(|i| (mid[vs[i].rank], vs[i].c)).collect();
    for (i, chain) in chains.iter().enumerate() {
        let mut pts: Vec<P> = Vec::new();
        for (k, l) in chain.iter().enumerate() {
            let link = &links[*l];
            let (ca, cb) = (vs[link.a].c + link.oa, vs[link.b].c + link.ob);
            if k == 0 {
                pts.push((mid[vs[link.a].rank] + vs[link.a].size.0 / 2., ca));
            }
            if (ca - cb).abs() > 0.5 {
                pts.push((turn[*l], ca));
                pts.push((turn[*l], cb));
            }
            if k + 1 == chain.len() {
                pts.push((mid[vs[link.b].rank] - vs[link.b].size.0 / 2., cb));
            }
        }
        if back[i] {
            pts.reverse();
        }
        let skipped = chain
            .iter()
            .map(|l| links[*l].b)
            .filter(|v| !vs[*v].real && vs[*v].rank.is_multiple_of(2));
        let mut vias: Vec<P> = skipped.map(|v| (mid[vs[v].rank], vs[v].c)).collect();
        if back[i] {
            vias.reverse();
        }
        out.vias.push(vias);
        out.edges.push(pts);
        out.labels
            .push(label_at[i].map(|v| (mid[vs[v].rank], vs[v].c)));
    }
    out
}

/// Edges that would close a cycle, following the order things were written in.
fn back_edges(n: usize, edges: &[Edge]) -> Vec<bool> {
    let mut back = vec![false; edges.len()];
    let mut state = vec![0u8; n]; // 1 on the path, 2 finished
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some((v, i)) = stack.pop() {
            let Some(at) = (i..edges.len()).find(|j| edges[*j].from == v) else {
                state[v] = 2;
                continue;
            };
            stack.push((v, at + 1));
            let to = edges[at].to;
            match state[to] {
                0 => {
                    state[to] = 1;
                    stack.push((to, 0));
                }
                1 => back[at] = true,
                _ => {}
            }
        }
    }
    back
}

fn crossings(ranks: &[Vec<usize>], n: usize, links: &[Link]) -> usize {
    let mut pos = vec![0usize; n];
    let mut at = vec![0usize; n];
    for (r, m) in ranks.iter().enumerate() {
        for (i, v) in m.iter().enumerate() {
            (pos[*v], at[*v]) = (i, r);
        }
    }
    let mut c = 0;
    for (i, l) in links.iter().enumerate() {
        for k in &links[i + 1..] {
            if at[l.a] == at[k.a] {
                let (a, b) = (
                    pos[l.a] as i32 - pos[k.a] as i32,
                    pos[l.b] as i32 - pos[k.b] as i32,
                );
                c += usize::from(a * b < 0);
            }
        }
    }
    c
}

/// Barycentre sweeps; the best order seen wins, the written order on a tie.
fn order(ranks: &mut Vec<Vec<usize>>, n: usize, links: &[Link], ties: bool) {
    let mut best = (crossings(ranks, n, links), ranks.clone());
    let mut pos = vec![0f32; n];
    let index = |m: &[usize], pos: &mut [f32]| {
        m.iter().enumerate().for_each(|(i, v)| pos[*v] = i as f32);
    };
    ranks.iter().for_each(|m| index(m, &mut pos));
    for sweep in 0..10 {
        if best.0 == 0 {
            break;
        }
        let down = sweep % 2 == 0;
        for k in 0..ranks.len() {
            let r = if down { k } else { ranks.len() - 1 - k };
            let bary = |v: usize| {
                let near: Vec<f32> = links
                    .iter()
                    .filter(|l| if down { l.b == v } else { l.a == v })
                    .map(|l| {
                        if down {
                            pos[l.a]
                        } else {
                            pos[l.b] + l.pin.unwrap_or(0.).signum() * 0.1
                        }
                    })
                    .collect();
                if near.is_empty() {
                    pos[v]
                } else {
                    near.iter().sum::<f32>() / near.len() as f32
                }
            };
            let mut keyed: Vec<(f32, usize)> = ranks[r].iter().map(|v| (bary(*v), *v)).collect();
            // Ties keep their order at first; later sweeps try them the other way round.
            if ties && matches!(sweep, 4 | 5 | 8) {
                keyed.reverse();
            }
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            ranks[r] = keyed.into_iter().map(|x| x.1).collect();
            index(&ranks[r], &mut pos);
        }
        let c = crossings(ranks, n, links);
        if c < best.0 {
            best = (c, ranks.clone());
        }
    }
    *ranks = best.1;
}

/// Where on a node's side each link starts and ends: links of one net leave together, the others
/// are spread in the order of what they reach.
fn ports(vs: &[Vertex], links: &mut [Link], pos: &[f32]) {
    for (v, vertex) in vs.iter().enumerate().filter(|(_, v)| v.real) {
        for out in [true, false] {
            let mut sides: Vec<(f32, usize, Vec<usize>)> = Vec::new();
            for (i, l) in links.iter().enumerate() {
                if (if out { l.a } else { l.b }) != v || l.unseen || (!out && l.pin.is_some()) {
                    continue;
                }
                let far = if out { pos[l.b] } else { pos[l.a] };
                match sides.iter_mut().find(|s| out && s.1 == l.net) {
                    Some(s) => {
                        s.0 += (far - s.0) / (s.2.len() + 1) as f32;
                        s.2.push(i);
                    }
                    None => sides.push((far, if out { l.net } else { usize::MAX }, vec![i])),
                }
            }
            sides.sort_by(|a, b| a.0.total_cmp(&b.0));
            let k = sides.len() as f32;
            let step = 22f32.min((vertex.size.1 - 16.).max(0.) / (k - 1.).max(1.));
            for (i, s) in sides.iter().enumerate() {
                let off = (i as f32 - (k - 1.) / 2.) * step;
                for l in &s.2 {
                    *(if out {
                        &mut links[*l].oa
                    } else {
                        &mut links[*l].ob
                    }) = off;
                }
            }
        }
    }
    for l in links.iter_mut() {
        if let Some(p) = l.pin {
            l.ob = p;
        }
    }
}

/// Cross positions: each layer in turn goes as near as it can to what it is linked to, keeping
/// its order and gaps (least squares: neighbours that push each other settle on their mean).
fn place(ranks: &[Vec<usize>], vs: &mut [Vertex], links: &[Link], gap: f32) {
    let apart = |vs: &[Vertex], a: usize, b: usize| {
        let g = if vs[a].real || vs[b].real { gap } else { 14. };
        (vs[a].size.1 + vs[b].size.1) / 2. + g
    };
    for m in ranks {
        for i in 1..m.len() {
            vs[m[i]].c = vs[m[i - 1]].c + apart(vs, m[i - 1], m[i]);
        }
        let mid = m.last().map_or(0., |l| vs[*l].c / 2.);
        m.iter().for_each(|v| vs[*v].c -= mid);
    }
    for round in 0..24 {
        let down = round % 2 == 0;
        for k in 0..ranks.len() {
            let m = &ranks[if down { k } else { ranks.len() - 1 - k }];
            // (wanted − offset from the layer's first, weight), pooled while out of order.
            let mut pools: Vec<(f32, f32, usize)> = Vec::new();
            let mut offs = Vec::with_capacity(m.len());
            let mut off = 0.;
            for (i, v) in m.iter().enumerate() {
                if i > 0 {
                    off += apart(vs, m[i - 1], *v);
                }
                offs.push(off);
                let (mut sum, mut count) = (0., 0.);
                for l in links {
                    // Both sides count, the one the sweep comes from more.
                    if l.b == *v {
                        let w = if down { 1. } else { 0.25 };
                        sum += (vs[l.a].c + l.oa - l.ob) * w;
                        count += w;
                    } else if l.a == *v {
                        let w = if down { 0.25 } else { 1. };
                        sum += (vs[l.b].c + l.ob - l.oa) * w;
                        count += w;
                    }
                }
                let want = if count > 0. { sum / count } else { vs[*v].c };
                pools.push((want - off, count.max(0.1), 1));
                while pools.len() > 1 && pools[pools.len() - 2].0 > pools[pools.len() - 1].0 {
                    let b = pools.pop().unwrap();
                    let a = pools.last_mut().unwrap();
                    *a = ((a.0 * a.1 + b.0 * b.1) / (a.1 + b.1), a.1 + b.1, a.2 + b.2);
                }
            }
            let mut i = 0;
            for (at, _, len) in pools {
                for _ in 0..len {
                    vs[m[i]].c = at + offs[i];
                    i += 1;
                }
            }
        }
    }
}

/// A passing point moves level with where its edge goes next, or came from, when it has the room:
/// one turn instead of two small ones.
fn straighten(ranks: &[Vec<usize>], vs: &mut [Vertex], links: &[Link]) {
    for next in [true, false] {
        for k in 0..ranks.len() {
            let m = &ranks[if next { ranks.len() - 1 - k } else { k }];
            for (i, v) in m.iter().enumerate() {
                let (into, out) = (
                    links.iter().find(|l| l.b == *v),
                    links.iter().find(|l| l.a == *v),
                );
                let (Some(a), Some(b)) = (into, out) else {
                    continue;
                };
                if vs[*v].real {
                    continue;
                }
                let (from, to) = (vs[a.a].c + a.oa, vs[b.b].c + b.ob);
                // Already level with one end: a turn less can't be had.
                if (vs[*v].c - to).abs() < 0.5 || (!next && (vs[*v].c - from).abs() < 0.5) {
                    continue;
                }
                let want = if next { to } else { from };
                let clear = |o: usize| {
                    let g = if vs[o].real { 12. } else { 8. };
                    (vs[o].size.1 + vs[*v].size.1) / 2. + g
                };
                let above = i == 0 || want - vs[m[i - 1]].c >= clear(m[i - 1]);
                let below = i + 1 == m.len() || vs[m[i + 1]].c - want >= clear(m[i + 1]);
                if above && below {
                    vs[*v].c = want;
                }
            }
        }
    }
}

/// A track for each link that has to turn in this channel, so no two run on top of each other
/// unless they are the same net.
fn tracks(here: &[usize], links: &[Link], vs: &[Vertex]) -> (Vec<usize>, usize) {
    struct Turn {
        i: usize,
        net: usize,
        a: f32,
        b: f32,
    }
    let mut turns: Vec<Turn> = here
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let l = &links[*l];
            Turn {
                i,
                net: l.net,
                a: vs[l.a].c + l.oa,
                b: vs[l.b].c + l.ob,
            }
        })
        .filter(|t| (t.a - t.b).abs() > 0.5)
        .collect();
    // Going up in cross, the farthest start turns first; going down, the nearest: neither then
    // crosses its neighbours.
    turns.sort_by(|x, y| {
        let key = |t: &Turn| if t.b > t.a { (0, -t.a) } else { (1, t.a) };
        let (x, y) = (key(x), key(y));
        x.0.cmp(&y.0).then(x.1.total_cmp(&y.1))
    });
    // A line must have turned off a height before another line arrives at it, or the two would run
    // on top of each other and read as one.
    let meets = |x: &Turn, y: &Turn| x.net != y.net && (x.b - y.a).abs() < 7.;
    for _ in 0..turns.len() {
        let late = (0..turns.len()).find_map(|i| {
            (i + 1..turns.len())
                .find(|j| meets(&turns[i], &turns[*j]) && !meets(&turns[*j], &turns[i]))
                .map(|j| (i, j))
        });
        let Some((i, j)) = late else { break };
        let t = turns.remove(j);
        turns.insert(i, t);
    }
    let mut out = vec![0; here.len()];
    let mut used: Vec<Vec<(f32, f32, usize)>> = Vec::new();
    for (n, t) in turns.iter().enumerate() {
        let (lo, hi) = (t.a.min(t.b), t.a.max(t.b));
        let free = |u: &[(f32, f32, usize)]| {
            u.iter()
                .all(|(l, h, net)| *net == t.net || hi + 4. < *l || *h + 4. < lo)
        };
        let least = turns[..n]
            .iter()
            .filter(|e| meets(t, e))
            .map(|e| out[e.i] + 1)
            .max()
            .unwrap_or(0);
        let fits = |k: &usize| free(&used[*k]);
        let same = (least..used.len()).find(|k| used[*k].iter().any(|x| x.2 == t.net) && fits(k));
        let k = same
            .or_else(|| (least..used.len()).find(fits))
            .unwrap_or(used.len());
        if k == used.len() {
            used.push(Vec::new());
        }
        used[k].push((lo, hi, t.net));
        out[t.i] = k;
    }
    (out, used.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(from: usize, to: usize) -> Edge {
        Edge {
            from,
            to,
            label: None,
            pin: None,
        }
    }
    const O: Options = Options {
        gap: 20.,
        channel: 20.,
        ties: true,
    };

    #[test]
    fn a_chain_is_straight_and_a_cycle_ends() {
        let l = layout(
            &[(30., 100.), (30., 60.), (30., 140.)],
            &[e(0, 1), e(1, 2), e(2, 0)],
            &O,
        );
        assert!(l.nodes[0].0 < l.nodes[1].0 && l.nodes[1].0 < l.nodes[2].0);
        assert_eq!(l.edges.len(), 3);
        // The back edge runs from the last node to the first.
        assert!(l.edges[2].first().unwrap().0 > l.edges[2].last().unwrap().0);
    }

    #[test]
    fn nothing_in_a_layer_overlaps() {
        let sizes = vec![(20., 50.); 9];
        let edges: Vec<Edge> = [
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 4),
            (2, 5),
            (3, 6),
            (4, 7),
            (5, 7),
            (6, 7),
            (0, 7),
            (2, 8),
            (3, 4),
        ]
        .iter()
        .map(|(a, b)| Edge {
            label: Some((16., 40.)),
            ..e(*a, *b)
        })
        .collect();
        let l = layout(&sizes, &edges, &O);
        for i in 0..9 {
            for j in 0..i {
                let (a, b) = (l.nodes[i], l.nodes[j]);
                assert!(
                    (a.0 - b.0).abs() >= 20. || (a.1 - b.1).abs() >= 69.9,
                    "{i} {j}"
                );
            }
        }
    }
}
