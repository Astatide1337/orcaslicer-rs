//! GCode/ToolOrderUtils.cpp, get_extruders_order and the two layer reorderers.
use crate::FlushMatrix;
use std::collections::{BTreeMap, HashMap};

pub type Layers = Vec<Vec<usize>>;

fn advance(xs: &mut [usize]) -> bool {
    let Some(i) = xs.windows(2).rposition(|w| w[0] < w[1]) else {
        xs.reverse();
        return false;
    };
    let j = xs.iter().rposition(|&x| x > xs[i]).unwrap();
    xs.swap(i, j);
    xs[i + 1..].reverse();
    true
}
fn walk(m: &FlushMatrix, row: &[usize], mut from: Option<usize>, mut score: (f32, usize)) -> (f32, usize) {
    for &x in row {
        if let Some(p) = from {
            score.0 += m[p][x];
            score.1 += usize::from(p != x);
        }
        from = Some(x)
    }
    score
}
pub fn extruders_order(
    m: &FlushMatrix,
    current: &[usize],
    next: &[usize],
    start: Option<usize>,
    forecast: bool,
) -> (Vec<usize>, f32) {
    let mut row = current.to_vec();
    if row.len() < 2 {
        return (row, walk(m, current, start, (0., 0)).0);
    }
    if forecast {
        row.sort_unstable();
        let mut next = next.to_vec();
        next.sort_unstable();
        let mut best = (f32::MAX, usize::MAX);
        let mut result = (vec![], 0.);
        loop {
            let score = walk(m, &row, start, (0., 0));
            if score.0 <= best.0 {
                loop {
                    let total = walk(m, &next, row.last().copied(), score);
                    if total < best {
                        best = total;
                        result.0.clone_from(&row);
                        result.1 = score.0;
                    }
                    if !advance(&mut next) {
                        break;
                    }
                }
            }
            if !advance(&mut row) {
                break;
            }
        }
        return result;
    }
    if row.len() > 20 {
        let mut from = start.unwrap_or(row[0]);
        let mut result = Vec::with_capacity(row.len());
        let mut cost = 0.;
        while !row.is_empty() {
            let mut min = i32::MAX;
            let mut target = 0;
            for (i, &x) in row.iter().enumerate() {
                let v = m[from][x];
                if v < min as f32 || (v == min as f32 && from == x) {
                    min = v as i32;
                    target = i;
                }
            }
            cost += min as f32;
            from = row.remove(target);
            result.push(from);
        }
        return (result, cost);
    }
    let mut inserted = false;
    if let Some(s) = start {
        if let Some(i) = row.iter().position(|&x| x == s) {
            row.swap(0, i)
        } else {
            row.insert(0, s);
            inserted = true;
        }
    }
    // Only odd masks are reachable, since the first tool is fixed.
    let n = row.len();
    let states = 1usize << (n - 1);
    let mut costs = vec![f32::MAX; n * states];
    let mut prev = vec![0u8; n * states];
    costs[0] = 0.;
    for mask in 1..states {
        let mut targets = mask;
        while targets != 0 {
            let bit = targets.trailing_zeros() as usize;
            targets &= targets - 1;
            let dst = bit + 1;
            let prior = mask ^ (1 << bit);
            let at = mask * n + dst;
            let mut mids = if prior == 0 { 1 } else { prior << 1 };
            while mids != 0 {
                let mid = mids.trailing_zeros() as usize;
                mids &= mids - 1;
                let cost = costs[prior * n + mid] + m[row[mid]][row[dst]];
                if costs[at] > cost {
                    costs[at] = cost;
                    prev[at] = mid as u8;
                }
            }
        }
    }
    let mut mask = states - 1;
    let mut dst = 0;
    let mut cost = f32::MAX;
    for i in 1..n {
        if row[i] != row[0] && costs[mask * n + i] < cost {
            dst = i;
            cost = costs[mask * n + i];
        }
    }
    let mut path = Vec::with_capacity(n);
    while dst != 0 {
        path.push(row[dst]);
        let mid = prev[mask * n + dst];
        mask ^= 1 << (dst - 1);
        dst = mid as usize;
    }
    if !inserted {
        path.push(row[0])
    }
    path.reverse();
    (path, cost)
}

/// `NozzleStatusRecorder`: the filament in each nozzle, the nozzle on each extruder, and the extruder in use.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub loaded: BTreeMap<usize, usize>,
    pub nozzle: BTreeMap<usize, usize>,
    pub extruder: Option<usize>,
    /// The nozzles in the order in which they got their first filament.
    pub begun: Vec<usize>,
}

#[derive(Clone)]
pub struct Sequence<'a> {
    pub layers: &'a [Vec<usize>],
    /// One-based custom filament IDs, one vector per layer. Empty selects automatic ordering.
    pub custom: &'a [Vec<usize>],
    pub matrices: &'a [FlushMatrix],
    pub status: &'a Status,
}

fn mask(row: &[usize], shift: usize) -> u128 {
    row.iter().fold(0, |bits, &x| bits | 1u128.checked_shl((shift + x) as u32).unwrap_or(0))
}

impl Sequence<'_> {
    /// Each pair gives the filament ID and its extruder.
    pub fn minimum_flush(&self, map: &[(usize, usize)]) -> (i32, Layers) {
        self.reorder(map, &[0, 1], false)
    }
    /// Each pair gives the filament ID and its nozzle. Extruders are indexed by nozzle.
    pub fn multi_nozzle(&self, map: &[(usize, usize)], extruders: &[usize]) -> (i32, Layers) {
        self.reorder(map, extruders, true)
    }
    fn reorder(&self, map: &[(usize, usize)], extruders: &[usize], multi: bool) -> (i32, Layers) {
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for &(f, g) in map {
            if g < extruders.len() {
                groups.entry(g).or_default().push(f);
            }
        }
        if multi && groups.is_empty() {
            return (0, self.layers.to_vec());
        }
        let custom: Vec<Option<Vec<usize>>> = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, row)| {
                self.custom
                    .get(i)
                    .filter(|v| !v.is_empty())
                    .map(|v| v.iter().filter_map(|f| f.checked_sub(1)).filter(|f| row.contains(f)).collect())
            })
            .collect();
        let mut cost = 0;
        let mut fragments = BTreeMap::new();
        let mut by_ext = BTreeMap::<usize, Vec<usize>>::new();
        for (&g, members) in &groups {
            let ext = extruders[g];
            by_ext.entry(ext).or_default().push(g);
            let m = &self.matrices[ext];
            let mut last = self.status.loaded.get(&g).copied().filter(|&x| x < m.len());
            let mut cache = HashMap::new();
            let mut rows = Vec::new();
            let mut subtotal = if multi { 0 } else { cost };
            let filter = |row: &[usize]| row.iter().copied().filter(|x| members.contains(x)).collect::<Vec<_>>();
            for (i, row) in self.layers.iter().enumerate() {
                if let Some(seq) = &custom[i] {
                    let mut delta = 0.;
                    for x in filter(seq) {
                        if let Some(p) = last {
                            if multi { subtotal = (subtotal as f32 + m[p][x]) as i32 } else { delta += m[p][x] }
                        }
                        last = Some(x);
                    }
                    if !multi {
                        subtotal = (subtotal as f32 + delta) as i32;
                    }
                    rows.push(vec![]);
                    continue;
                }
                let current = filter(row);
                let next = if !multi && current.len() <= 5 {
                    self.layers.get(i + 1).map_or_else(Vec::new, |v| filter(v))
                } else {
                    vec![]
                };
                let forecast = !multi && current.len() <= 5 && next.len() <= 5;
                let key = mask(&current, 0) | if forecast { mask(&next, 32) } else { 0 } | mask(last.as_slice(), 64);
                let (seq, delta) =
                    cache.entry(key).or_insert_with(|| extruders_order(m, &current, &next, last, forecast));
                subtotal = (subtotal as f32 + *delta) as i32;
                last = seq.last().copied().or(last);
                rows.push(seq.clone());
            }
            cost = if multi { cost + subtotal } else { subtotal };
            fragments.insert(g, rows);
        }
        let mut last_ext = 0;
        let mut last_nozzle = BTreeMap::new();
        let group = |f: usize| map.iter().find(|p| p.0 == f).map(|p| p.1).unwrap_or(1);
        if multi {
            last_ext = self.status.extruder.filter(|&x| x < by_ext.len()).unwrap_or(0);
            for (&ext, ns) in &by_ext {
                last_nozzle.insert(ext, ns.iter().position(|x| Some(x) == self.status.nozzle.get(&ext)).unwrap_or(0));
            }
        } else if let Some((i, &f)) = custom.iter().enumerate().find_map(|(i, v)| Some((i, v.as_ref()?.first()?))) {
            last_ext = usize::from(group(f) != 0) ^ (i & 1);
        }
        let mut output = Vec::new();
        let exts: Vec<_> = by_ext.keys().copied().collect();
        for (i, order) in custom.into_iter().enumerate() {
            if let Some(seq) = order {
                for &f in &seq {
                    let g = group(f);
                    if multi {
                        if let Some(&e) = extruders.get(g) {
                            last_ext = e;
                            if let Some(j) = by_ext[&e].iter().position(|&n| n == g) {
                                last_nozzle.insert(e, j);
                            }
                        }
                    } else {
                        last_ext = usize::from(g != 0)
                    }
                }
                output.push(seq);
                continue;
            }
            let mut row = vec![];
            let first = last_ext;
            for k in 0..exts.len() {
                let e = exts[(first + k) % exts.len()];
                let ns = &by_ext[&e];
                let start = *last_nozzle.get(&e).unwrap_or(&0);
                for j in 0..ns.len() {
                    let idx = (start + j) % ns.len();
                    let frag = &fragments[&ns[idx]][i];
                    if !frag.is_empty() {
                        row.extend_from_slice(frag);
                        last_ext = e;
                        last_nozzle.insert(e, idx);
                    }
                }
            }
            output.push(row)
        }
        (cost, output)
    }
}
