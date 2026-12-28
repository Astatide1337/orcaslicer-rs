struct Mt19937 {
    words: [u32; 624],
    index: usize,
}
impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut words = [seed; 624];
        for i in 1..624 {
            let x = words[i - 1];
            words[i] = 1812433253u32.wrapping_mul(x ^ (x >> 30)).wrapping_add(i as u32);
        }
        Self { words, index: 624 }
    }
    fn draw(&mut self) -> u32 {
        if self.index == 624 {
            for i in 0..624 {
                let x = (self.words[i] & 0x80000000) | (self.words[(i + 1) % 624] & 0x7fffffff);
                self.words[i] = self.words[(i + 397) % 624] ^ (x >> 1) ^ if x & 1 != 0 { 0x9908b0df } else { 0 };
            }
            self.index = 0;
        }
        let mut x = self.words[self.index];
        self.index += 1;
        x ^= x >> 11;
        x ^= (x << 7) & 0x9d2c5680;
        x ^= (x << 15) & 0xefc60000;
        x ^ (x >> 18)
    }
    fn below(&mut self, n: usize) -> usize {
        let n = n as u32;
        loop {
            let product = self.draw() as u64 * n as u64;
            if product as u32 >= n.wrapping_neg() % n {
                return (product >> 32) as usize;
            }
        }
    }
    // libstdc++ std::shuffle draws two swap positions per uniform integer.
    fn shuffle(&mut self, ids: &mut [i32]) {
        let mut i = 1;
        if ids.len().is_multiple_of(2) && !ids.is_empty() {
            ids.swap(i, self.below(2));
            i += 1;
        }
        while i < ids.len() {
            let x = self.below((i + 1) * (i + 2));
            ids.swap(i, x / (i + 2));
            ids.swap(i + 1, x % (i + 2));
            i += 2;
        }
    }
}
use super::*;
use crate::flow::Limits;
use std::time::{Duration, Instant};
pub struct Budget {
    pub timeout: Duration,
    pub restarts: usize,
}
impl Default for Budget {
    fn default() -> Self {
        Self { timeout: Duration::from_secs(3), restarts: 30 }
    }
}
impl Grouping<'_> {
    pub fn solve(&self, budget: Budget) -> GroupResult {
        self.enumerate().unwrap_or_else(|| self.cluster(budget))
    }
    fn cluster(&self, budget: Budget) -> GroupResult {
        let used = used_filaments(self.sequence.layers);
        let n = used.len();
        let k = self.extruders.len();
        let distances = distances(self.sequence.matrices, &used, self.sequence.layers, 0.65);
        let banned = limit_indices(self.forbidden_extruders, &used);
        let mut limits = Limits::new();
        for (i, &f) in used.iter().enumerate() {
            for (g, &e) in self.extruders.iter().enumerate() {
                if banned.get(&i).is_some_and(|v| v.contains(&e))
                    || (self.expected[f] != 2 && self.expected[f] != self.volumes[g])
                    || self.forbidden_volumes[f].contains(&self.volumes[g])
                {
                    limits.entry(i).or_default().push(g);
                }
            }
        }
        let tolerance = 60f64.max(self.change_budget(&used) * 5.);
        let left: Vec<_> = (0..n as i32).collect();
        let right: Vec<_> = (0..k as i32).collect();
        let mut groups = vec![];
        let mut cap = vec![n as i32; k];
        if 16 * k >= n && self.capacity.iter().sum::<usize>() >= n {
            cap.fill(16);
            for (e, &size) in self.capacity.iter().enumerate() {
                groups.push(((0..k).filter(|&g| self.extruders[g] == e).collect(), size as i32));
            }
        }
        let start = Instant::now();
        let within = || budget.timeout.is_zero() || start.elapsed() < budget.timeout;
        let mut best = f64::MAX;
        let mut map = vec![self.master; self.expected.len()];
        let mut heap = BinaryHeap::new();
        let mut cache = std::collections::HashMap::new();
        let mut evaluate = |centers: &[i32], limits: &Limits| {
            let costs: FlushMatrix = (0..n)
                .map(|i| {
                    centers
                        .iter()
                        .enumerate()
                        .map(|(j, &c)| if c < 0 { 10_000_000. } else { distances[self.extruders[j]][i][c as usize] })
                        .collect()
                })
                .collect();
            let mut labels = Assignment {
                left: &left,
                right: &right,
                right_capacity: &cap,
                groups: &groups,
                exclusions: limits.clone(),
                ..Default::default()
            }
            .solve(Some(&costs));
            let mut full = vec![self.master; self.expected.len()];
            for (i, g) in labels.iter_mut().enumerate() {
                if *g < 0 {
                    *g = limits.get(&i).and_then(|v| (0..k).find(|g| !v.contains(g))).unwrap_or(self.master) as i32;
                }
                full[used[i]] = *g as usize;
            }
            let score = *cache.entry(labels).or_insert_with(|| {
                let assignment = used.iter().map(|&f| (f, full[f])).collect::<Vec<_>>();
                let seq = Sequence { custom: &[], ..self.sequence };
                let (flush, rows) = seq.multi_nozzle(&assignment, self.extruders);
                self.score(&full, flush, &rows)
            });
            (score, full)
        };
        for seed in 0..budget.restarts.max(1) {
            if !within() {
                break;
            }
            let mut shuffled = left.clone();
            Mt19937::new(seed as u32).shuffle(&mut shuffled);
            let exclusions = shuffled
                .iter()
                .enumerate()
                .filter_map(|(i, &f)| Some((i, limits.get(&(f as usize))?.clone())))
                .collect();
            let initial = Assignment { left: &shuffled, right: &right, exclusions, ..Default::default() }.solve(None);
            let mut centers = vec![-1; k];
            for (f, g) in shuffled.into_iter().zip(initial) {
                if g >= 0 {
                    centers[g as usize] = f;
                }
            }
            let (mut cost, mut current) = evaluate(&centers, &limits);
            loop {
                self.remember(&mut heap, &used, &current, cost, tolerance);
                if !within() {
                    break;
                }
                let mut swap = None;
                for g in 0..k {
                    if centers[g] < 0 {
                        continue;
                    }
                    for f in 0..n {
                        // The reference uses operator[] with a cluster index here. Inserting
                        // an empty entry also changes fallback assignment on later iterations.
                        if centers.contains(&(f as i32)) || limits.entry(g).or_default().contains(&f) {
                            continue;
                        }
                        let mut test = centers.clone();
                        test[g] = f as i32;
                        let (score, _) = evaluate(&test, &limits);
                        if score < cost {
                            cost = score;
                            swap = Some((g, f));
                        }
                    }
                }
                let Some((g, f)) = swap else { break };
                centers[g] = f as i32;
                (cost, current) = evaluate(&centers, &limits);
            }
            if cost < best {
                map = current;
                best = cost
            }
        }
        let assignment = used.iter().map(|&f| (f, map[f])).collect::<Vec<_>>();
        let flush = self.sequence.multi_nozzle(&assignment, self.extruders).0;
        let mut alternatives = vec![];
        while let Some(item) = heap.pop() {
            alternatives.push(item.map)
        }
        GroupResult { map, flush, alternatives }
    }
}
