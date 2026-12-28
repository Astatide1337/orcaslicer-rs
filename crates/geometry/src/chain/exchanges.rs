//! Two-exchange pass for unoriented polylines (ShortestPath.cpp).
use super::*;
use orca_clipper2::libstdcxx_sort::sort_by;

const PERMS: [[usize; 3]; 3] = [[0, 1, 2], [0, 2, 1], [1, 0, 2]];
#[derive(Clone, Copy)]
struct Span {
    lo: usize,
    hi: usize,
    cost: [f64; 2],
}
#[derive(Clone, Copy)]
struct Choice {
    spans: [Span; 3],
    bits: usize,
}

fn choose(edges: &[usize], p: &[Pos], spans: [Span; 3], best: &mut f64) -> Option<Choice> {
    let mut pick = None;
    // Reuse the first connection across all four orientations of the last
    // span. Equal costs still take the first (bits, permutation) upstream.
    let mut rank = None;
    let links = spans.map(|part| {
        let a = edges[part.lo];
        let b = edges[part.hi - 1] ^ 1;
        [(p[a], p[b]), (p[b], p[a]), (p[a ^ 1], p[b ^ 1]), (p[b ^ 1], p[a ^ 1])]
    });
    for (index, perm) in PERMS.into_iter().enumerate() {
        let parts = perm.map(|i| spans[i]);
        let [a, b, c] = perm;
        let allowed = |i: usize, k: usize| k & 1 == 0 || spans[i].lo + 1 != spans[i].hi;
        for x in 0..4 {
            if !allowed(a, x) {
                continue;
            }
            for y in 0..4 {
                if !allowed(b, y) {
                    continue;
                }
                let subtotal = parts[0].cost[x >> 1] + parts[1].cost[y >> 1];
                if subtotal > *best {
                    continue;
                }
                let first = dist(links[b][y].0, links[a][x].1);
                if subtotal + first > *best {
                    continue;
                }
                for z in 0..4 {
                    let bits = x + 4 * y + 16 * z;
                    if (index == 0 && bits == 0) || !allowed(c, z) {
                        continue;
                    }
                    let cost = subtotal + parts[2].cost[z >> 1] + first + dist(links[c][z].0, links[b][y].1);
                    if cost < *best || (cost == *best && rank.is_some_and(|r| (bits, index) < r)) {
                        *best = cost;
                        rank = Some((bits, index));
                        pick = Some(Choice { spans: parts, bits });
                    }
                }
            }
        }
    }
    pick
}
pub(super) fn improve(order: &mut Chain, p: &[Pos]) {
    let n = order.len();
    let mut edges: Vec<_> = order.iter().map(|&(i, r)| 2 * i + r as usize).collect();
    let mut prefix = vec![[0.; 2]; n];
    for _ in 0..n.min(100) {
        let mut lengths = Vec::with_capacity(n - 1);
        for i in 1..n {
            let (a, b) = (edges[i - 1], edges[i]);
            let d = dist(p[b], p[a ^ 1]);
            prefix[i] = [prefix[i - 1][0] + d, prefix[i - 1][1] + dist(p[b ^ 1], p[a])];
            lengths.push((d, i))
        }
        sort_by(&mut lengths, |a, b| b.0.total_cmp(&a.0));
        let mut tried = vec![false; n];
        let mut choice = None;
        let span = |lo: usize, hi: usize| Span { lo, hi, cost: [0, 1].map(|k| prefix[hi - 1][k] - prefix[lo][k]) };
        for (_, i) in lengths {
            tried[i] = true;
            let mut best = prefix[n - 1][0];
            for (j, &done) in tried.iter().enumerate().skip(1) {
                if done {
                    continue;
                }
                let (a, b) = (i.min(j), i.max(j));
                if let Some(c) = choose(&edges, p, [span(0, a), span(a, b), span(b, n)], &mut best) {
                    choice = Some(c)
                }
            }
            if choice.is_some() {
                break;
            }
        }
        let Some(c) = choice else { break };
        let mut next = Vec::with_capacity(n);
        for (k, part) in c.spans.iter().enumerate() {
            let bits = c.bits >> (2 * k);
            let rev = bits & 1;
            let flip = (bits >> 1) & 1;
            let start = next.len();
            next.extend(edges[part.lo..part.hi].iter().map(|e| e ^ rev ^ flip));
            if rev == 1 {
                next[start..].reverse()
            }
        }
        edges = next;
    }
    // Upstream infers reversal from endpoint equality, including closed paths.
    let mut original = vec![false; n];
    for &(i, r) in order.iter() {
        original[i] = r
    }
    for (item, e) in order.iter_mut().zip(edges) {
        *item = if p[e] == p[e ^ 1] { (e / 2, !original[e / 2]) } else { step(e) }
    }
}
