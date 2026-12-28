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
    // Two bits per output span: reverse traversal, flip connection costs.
    for bits in 0..64 {
        'perm: for perm in PERMS {
            if bits == 0 && perm == PERMS[0] {
                continue;
            }
            let parts = perm.map(|i| spans[i]);
            let mut cost = 0.;
            let mut links = [[0; 2]; 3];
            for (k, part) in parts.iter().enumerate() {
                let rev = (bits >> (2 * k)) & 1;
                let flip = (bits >> (2 * k + 1)) & 1;
                if rev != 0 && part.lo + 1 == part.hi {
                    continue 'perm;
                }
                cost += part.cost[flip];
                links[k][rev] = edges[part.lo] ^ flip;
                links[k][1 - rev] = edges[part.hi - 1] ^ 1 ^ flip;
            }
            cost += dist(p[links[1][0]], p[links[0][1]]);
            cost += dist(p[links[2][0]], p[links[1][1]]);
            if cost < *best {
                *best = cost;
                pick = Some(Choice { spans: parts, bits })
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
