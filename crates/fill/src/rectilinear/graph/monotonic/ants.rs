//! Ant colony search in chain_monotonic_regions. The low bit of a route
//! entry selects the flipped orientation of its region.
use super::*;
struct Random {
    state: [u64; 312],
    i: usize,
}
impl Random {
    fn new() -> Self {
        let mut state = [0u64; 312];
        state[0] = 5489;
        for i in 1..312 {
            let a = state[i - 1];
            state[i] = 6364136223846793005u64.wrapping_mul(a ^ (a >> 62)).wrapping_add(i as u64)
        }
        Self { state, i: 0 }
    }
    fn draw(&mut self) -> u64 {
        let i = self.i;
        let j = (i + 1) % 312;
        let bits = (self.state[i] & !0x7fffffff) | (self.state[j] & 0x7fffffff);
        let mut x = self.state[(i + 156) % 312] ^ (bits >> 1) ^ if bits & 1 == 1 { 0xb5026f5aa96619e9 } else { 0 };
        self.state[i] = x;
        self.i = j;
        x ^= (x >> 29) & 0x5555555555555555;
        x ^= (x << 17) & 0x71d67fffeda60000;
        x ^= (x << 37) & 0xfff7eee000000000;
        x ^ (x >> 43)
    }
    fn index(&mut self, n: usize) -> usize {
        let n = n as u64;
        loop {
            let product = self.draw() as u128 * n as u128;
            if product as u64 >= n.wrapping_neg() % n {
                return (product >> 64) as usize;
            }
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Edge {
    length: f32,
    visibility: f32,
    pheromone: f32,
}
pub(super) fn order(g: &Graph, regions: &[Region], scale: Scale) -> Vec<usize> {
    let n = regions.len();
    let mut rng = Random::new();
    let mut edges = vec![Edge::default(); 4 * n * n];
    let idx = |a: usize, b: usize| 2 * n * a + b;
    let cost = |code: usize| regions[code / 2].cost[code & 1];
    let mut best = vec![];
    let mut best_cost = f32::MAX;
    let mut stale = 0;
    let mut initial = 0.5;
    let mut choices = vec![];
    let mut path = vec![];
    let mut queue = vec![];
    let mut pending = vec![];
    // First run a greedy walk to determine the initial pheromone deposit.
    for round in 0..=25 {
        let mut improved = false;
        let greedy = round == 0;
        for _ in 0..if greedy { 1 } else { n.min(10) } {
            path.clear();
            queue.clear();
            pending.clear();
            for (i, r) in regions.iter().enumerate() {
                pending.push(r.left.len());
                if r.left.is_empty() {
                    queue.push(i)
                }
            }
            let start = if greedy {
                2 * queue.pop().unwrap()
            } else {
                2 * queue.swap_remove(rng.index(queue.len())) + usize::from(rng.draw() > u64::MAX / 2)
            };
            path.push(start);
            let mut total = cost(start);
            while path.len() < n {
                let from = *path.last().unwrap();
                choices.clear();
                let mut add = |r: usize| {
                    for to in [2 * r, 2 * r + 1] {
                        let e = &mut edges[idx(from, to)];
                        if e.visibility == 0. {
                            let a = g[regions[from / 2].end(from & 1)].pt;
                            let b = g[regions[r].start(to & 1)].pt;
                            let d = b - a;
                            let x = d.x as f32;
                            let y = d.y as f32;
                            e.length = (x * x + y * y).sqrt() * scale.factor() as f32;
                            e.visibility = 1. / (e.length + EPSILON as f32);
                            e.pheromone = initial
                        }
                        let prob = if greedy { e.visibility } else { e.pheromone * (e.visibility * e.visibility) };
                        choices.push((to, prob))
                    }
                };
                let mut direct = false;
                for &r in &regions[from / 2].right {
                    pending[r] -= 1;
                    if pending[r] == 0 {
                        add(r);
                        direct = true
                    }
                }
                if !direct {
                    for &r in &queue {
                        add(r)
                    }
                }
                let (to, _) = if greedy || rng.draw() as f32 / (u64::MAX as f32) < 0.9 {
                    choices.iter().copied().reduce(|a, b| if b.1 > a.1 { b } else { a }).unwrap()
                } else {
                    let sum = choices.iter().fold(0f32, |a, b| a + b.1);
                    let mut threshold = rng.draw() as f32 * sum / u64::MAX as f32;
                    choices
                        .iter()
                        .copied()
                        .find(|&(_, p)| {
                            threshold -= p;
                            threshold <= 0.
                        })
                        .unwrap_or(*choices.last().unwrap())
                };
                if direct {
                    for &(code, _) in choices.iter().step_by(2) {
                        if code / 2 != to / 2 {
                            queue.push(code / 2)
                        }
                    }
                } else {
                    queue.swap_remove(queue.iter().position(|&r| r == to / 2).unwrap());
                }
                let e = &mut edges[idx(from, to)];
                if greedy {
                    total += cost(to) + e.length
                } else {
                    e.pheromone = 0.9 * e.pheromone + 0.1 * initial
                }
                path.push(to)
            }
            if greedy {
                initial = 0.1 / total;
                for edge in &mut edges {
                    edge.pheromone = initial
                }
                break;
            }
            let length = path
                .windows(2)
                .fold(cost(*path.last().unwrap()), |a, p| a + cost(p[0]) + edges[idx(p[0], p[1])].length);
            if length < best_cost {
                best_cost = length;
                std::mem::swap(&mut path, &mut best);
                if length == 0. {
                    return best;
                }
                improved = true;
            }
        }
        if greedy {
            continue;
        }
        // Upstream reinforces the last working path, including the swap above.
        for pair in path.windows(2) {
            let e = &mut edges[idx(pair[0], pair[1])];
            e.pheromone = 0.9 * e.pheromone + 0.1 / (best_cost + EPSILON as f32)
        }
        stale = if improved { 0 } else { stale + 1 };
        if stale >= 8 {
            break;
        }
    }
    best
}
