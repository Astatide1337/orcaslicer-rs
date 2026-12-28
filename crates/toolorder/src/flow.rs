//! GCode/ToolOrderUtils.cpp. Adjacency order decides ties, including those
//! involving reverse edges. Each pair of residual edges occupies consecutive slots.
use crate::FlushMatrix;
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy)]
struct Edge {
    to: usize,
    remaining: i32,
    cost: i32,
}
struct Graph {
    adj: Vec<Vec<usize>>,
    edges: Vec<Edge>,
}
impl Graph {
    fn new(n: usize) -> Self {
        Self { adj: vec![vec![]; n], edges: Vec::new() }
    }
    fn add(&mut self, u: usize, v: usize, capacity: i32, cost: i32) {
        self.adj[u].push(self.edges.len());
        self.edges.push(Edge { to: v, remaining: capacity, cost });
        self.adj[v].push(self.edges.len());
        self.edges.push(Edge { to: u, remaining: 0, cost: -cost });
    }
    fn push(&mut self, id: usize, n: i32) {
        self.edges[id].remaining -= n;
        self.edges[id ^ 1].remaining += n;
    }
    // All source-to-left and left-to-right paths have a unit bottleneck.
    fn solve(mut self, s: usize, t: usize, l: usize, right: &[i32], weighted: bool) -> Vec<i32> {
        let n = self.adj.len();
        let mut d = vec![0; n];
        let mut prev = vec![0; n];
        let mut queued = vec![false; n];
        let mut q = VecDeque::with_capacity(n);
        loop {
            d.fill(i32::MAX);
            d[s] = 0;
            q.push_back(s);
            queued[s] = true;
            while let Some(u) = q.pop_front() {
                queued[u] = false;
                for &id in &self.adj[u] {
                    let e = self.edges[id];
                    if e.remaining <= 0 {
                        continue;
                    }
                    let cost = d[u] + e.cost;
                    if cost < d[e.to] {
                        d[e.to] = cost;
                        prev[e.to] = id;
                        if !queued[e.to] {
                            queued[e.to] = true;
                            q.push_back(e.to);
                        }
                    }
                }
                if !weighted && d[t] != i32::MAX {
                    q.clear();
                    queued.fill(false);
                    break;
                }
            }
            if d[t] == i32::MAX {
                break;
            }
            let mut v = t;
            while v != s {
                let id = prev[v];
                self.push(id, 1);
                v = self.edges[id ^ 1].to;
            }
        }
        self.adj[..l]
            .iter()
            .map(|row| {
                row.iter()
                    .rev()
                    .find_map(|&id| {
                        let e = self.edges[id];
                        if self.edges[id ^ 1].remaining > 0 && (l..l + right.len()).contains(&e.to) {
                            Some(right[e.to - l])
                        } else {
                            None
                        }
                    })
                    .unwrap_or(-1)
            })
            .collect()
    }
    fn dfs(&mut self, u: usize, t: usize, level: &[usize], it: &mut [usize]) -> bool {
        if u == t {
            return true;
        }
        while let Some(&id) = self.adj[u].get(it[u]) {
            let e = self.edges[id];
            if e.remaining > 0 && level[e.to] == level[u] + 1 && self.dfs(e.to, t, level, it) {
                self.push(id, 1);
                return true;
            }
            it[u] += 1;
        }
        false
    }
    fn feasible(&mut self, s: usize, t: usize) {
        loop {
            let mut level = vec![usize::MAX; self.adj.len()];
            let mut q = VecDeque::from([s]);
            level[s] = 0;
            while let Some(u) = q.pop_front() {
                for &id in &self.adj[u] {
                    let e = self.edges[id];
                    if e.remaining > 0 && level[e.to] == usize::MAX {
                        level[e.to] = level[u] + 1;
                        q.push_back(e.to);
                    }
                }
            }
            if level[t] == usize::MAX {
                return;
            }
            let mut it = vec![0; level.len()];
            while self.dfs(s, t, &level, &mut it) {}
        }
    }
}

pub type Limits = BTreeMap<usize, Vec<usize>>;
#[derive(Default)]
pub struct Assignment<'a> {
    pub left: &'a [i32],
    pub right: &'a [i32],
    pub links: Limits,
    pub exclusions: Limits,
    pub left_capacity: &'a [i32],
    pub right_capacity: &'a [i32],
    pub groups: &'a [(Vec<usize>, i32)],
}
impl Assignment<'_> {
    fn pairs(&self, mut f: impl FnMut(usize, usize)) {
        for i in 0..self.left.len() {
            if let Some(row) = self.links.get(&i) {
                for &j in row {
                    f(i, j)
                }
            } else {
                let exclude = self.exclusions.get(&i);
                for j in 0..self.right.len() {
                    if !exclude.is_some_and(|v| v.contains(&j)) {
                        f(i, j)
                    }
                }
            }
        }
    }
    /// MaxFlowSolver without costs. With costs this also covers GeneralMinCostSolver
    /// (unit capacities), MatchModeGroupSolver (right capacities) and MinFlushFlowSolver.
    pub fn solve(&self, matrix: Option<&FlushMatrix>) -> Vec<i32> {
        let (l, r) = (self.left.len(), self.right.len());
        let s = l + r + self.groups.len();
        let t = s + 1;
        let mut graph = Graph::new(t + 1);
        let mut dest = vec![t; r];
        for (g, (members, _)) in self.groups.iter().enumerate() {
            for &j in members {
                dest[j] = l + r + g;
            }
        }
        for i in 0..l {
            graph.add(s, i, self.left_capacity.get(i).copied().unwrap_or(1), 0)
        }
        for (j, v) in dest.into_iter().enumerate() {
            graph.add(l + j, v, self.right_capacity.get(j).copied().unwrap_or(1), 0)
        }
        for (g, (_, cap)) in self.groups.iter().enumerate() {
            graph.add(l + r + g, t, *cap, 0)
        }
        self.pairs(|i, j| {
            let cost = match matrix {
                Some(m) if self.left[i] != -1 => {
                    (m[self.left[i] as usize][self.right[j] as usize] as i32).min(10_000_000)
                }
                _ => 0,
            };
            graph.add(i, l + j, 1, cost);
        });
        graph.solve(s, t, l, self.right, matrix.is_some())
    }
    /// GroupMinCostFlowSolver rewards the first use of each nozzle and extruder.
    /// GeneralMinCostLowerBoundsSolver instead seeds the graph with a feasible flow.
    pub fn grouped(&self, m: &[FlushMatrix], groups: &[usize], lower_bounds: bool) -> Vec<i32> {
        let (l, r) = (self.left.len(), self.right.len());
        let count = groups.iter().max().map_or(0, |g| g + 1);
        let s = l + r + count;
        let t = s + 1;
        let mut graph = Graph::new(t + 3);
        let max = m.iter().flatten().flatten().map(|&x| x as i32).max().unwrap_or(0).max(0);
        let mut degree = vec![0; r];
        let mut lower = vec![true; count];
        for i in 0..l {
            graph.add(s, i, 1, 0)
        }
        self.pairs(|i, j| {
            let cost = if self.right[j] == -1 {
                0
            } else {
                m[groups[j]][self.left[i] as usize][self.right[j] as usize] as i32
            };
            degree[j] += 1;
            graph.add(i, l + j, 1, cost);
            // The lower-bound solver sets only forward costs after Dinic's pass.
            if lower_bounds {
                graph.edges.last_mut().unwrap().cost = 0;
            }
        });
        for (j, &g) in groups.iter().take(r).enumerate() {
            lower[g] &= self.right[j] < 0;
            graph.add(l + j, l + r + g, 1, if lower_bounds { 0 } else { -max - 1 });
            if !lower_bounds && degree[j] > 1 {
                graph.add(l + j, l + r + g, degree[j] - 1, 0)
            }
        }
        let mut bounded = Vec::new();
        for (g, &required) in lower.iter().enumerate() {
            let u = l + r + g;
            if lower_bounds {
                if required {
                    bounded.push((u, graph.edges.len()));
                }
                graph.add(u, t, r as i32 - i32::from(required), 0)
            } else {
                graph.add(u, t, 1, -max * l as i32 - 1);
                if l > 1 {
                    graph.add(u, t, l as i32 - 1, 0)
                }
            }
        }
        if !bounded.is_empty() {
            let end = graph.edges.len();
            for &(u, _) in &bounded {
                graph.add(u, t + 2, 1, 0)
            }
            graph.add(t + 1, t, bounded.len() as i32, 0);
            graph.add(t, s, i32::MAX, 0);
            graph.feasible(t + 1, t + 2);
            for (_, id) in bounded {
                graph.push(id, 1)
            }
            graph.edges.truncate(end);
            for row in &mut graph.adj {
                row.retain(|&id| id < end)
            }
        }
        graph.solve(s, t, l, self.right, true)
    }
}
