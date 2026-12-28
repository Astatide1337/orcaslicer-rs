//! AdaptiveInfillField.cpp. Distances are measured on the object grid,
//! independently in each section for the three axis-normal modes.
use super::*;
use orca_config::enums::AdaptiveInfillMode as Mode;
use std::array::from_fn;
use std::f64::consts::{PI, TAU};
pub struct FieldSlice<'a> {
    pub bottom: f64,
    pub top: f64,
    pub regions: &'a [ExPolygon],
}
#[derive(Default)]
struct Lobe {
    center: Vec3d,
    depth: f64,
    reach: Vec<f32>,
    mean: Vec<f32>,
}
pub struct AdaptiveInfillField {
    pub mode: Mode,
    pub axis: Option<usize>,
    origin: Vec3d,
    cell: f64,
    size: [usize; 3],
    body: Vec<usize>,
    lobes: Vec<Vec<Lobe>>,
    depths: Vec<f32>,
    sections: Vec<usize>,
}
fn diff(a: Vec3d, b: Vec3d) -> Vec3d {
    from_fn(|i| a[i] - b[i])
}
fn norm2([x, y, z]: Vec3d) -> f64 {
    (x * x + z * z) + y * y
}
fn advance(a: Vec3d, b: Vec3d, t: f64) -> Vec3d {
    from_fn(|i| a[i] + b[i] * t)
}
fn rasterize(slice: &FieldSlice, origin: Vec3d, cell: f64, nx: usize, plane: &mut [f32], s: Scale) {
    let mut rows = vec![vec![]; plane.len() / nx];
    for path in slice.regions.paths() {
        for (&a, &b) in path.iter().zip(path.iter().cycle().skip(1)) {
            let (x, y) = (s.unscaled(a.x), s.unscaled(a.y));
            let (u, v) = (s.unscaled(b.x), s.unscaled(b.y));
            if y == v {
                continue;
            }
            let lo = ((y.min(v) - origin[1]) / cell).ceil() as usize;
            let hi = ((y.max(v) - origin[1]) / cell).ceil() as usize;
            for (j, row) in rows.iter_mut().enumerate().take(hi).skip(lo) {
                row.push(x + (u - x) * (origin[1] + j as f64 * cell - y) / (v - y))
            }
        }
    }
    for (j, row) in rows.iter_mut().enumerate() {
        row.sort_unstable_by(f64::total_cmp);
        for pair in row.chunks_exact(2) {
            let index = |x: f64| j * nx + (((x - origin[0]) / cell).ceil() as usize).min(nx);
            plane[index(pair[0])..index(pair[1])].fill(f32::INFINITY)
        }
    }
}
// Lower envelope of parabolas, one scan line at a time.
fn transform(grid: &mut [f32], dims: [usize; 3], axis: usize) {
    let n = dims[axis];
    let stride = [1, dims[0], dims[0] * dims[1]][axis];
    let mut hull: Vec<(f64, f64, f64)> = Vec::with_capacity(n);
    for base in (0..grid.len()).step_by(stride * n) {
        for offset in 0..stride {
            let index = |i| base + offset + i * stride;
            hull.clear();
            for i in 0..n {
                let f = grid[index(i)] as f64;
                if f.is_infinite() {
                    continue;
                }
                let q = i as f64;
                let mut x = f64::NEG_INFINITY;
                while let Some(&(v, d, start)) = hull.last() {
                    x = (f + q * q - d - v * v) / (2. * (q - v));
                    if x > start {
                        break;
                    }
                    hull.pop();
                }
                if hull.is_empty() {
                    x = f64::NEG_INFINITY
                }
                hull.push((q, f, x));
            }
            if hull.is_empty() {
                continue;
            }
            let mut k = 0;
            for i in 0..n {
                while k + 1 < hull.len() && hull[k + 1].2 < i as f64 {
                    k += 1
                }
                let dx = i as f64 - hull[k].0;
                grid[index(i)] = (dx * dx + hull[k].1) as f32
            }
        }
    }
}
impl AdaptiveInfillField {
    pub fn is_empty(&self) -> bool {
        self.lobes.is_empty()
    }
    pub fn new(slices: &[FieldSlice], bounds: BoundingBox, mode: Mode, s: Scale) -> Self {
        let axis = match mode {
            Mode::NormalX => Some(0),
            Mode::NormalY => Some(1),
            Mode::NormalZ => Some(2),
            _ => None,
        };
        let min = [s.unscaled(bounds.min.x), s.unscaled(bounds.min.y), slices[0].bottom];
        let ext = diff([s.unscaled(bounds.max.x), s.unscaled(bounds.max.y), slices.last().unwrap().top], min);
        let mut cell = ((ext[0] * ext[2] * ext[1]) / 1048576.).cbrt().max(0.5);
        let size = loop {
            let dims = ext.map(|v| (v / cell).ceil() as usize + 3);
            if dims.iter().product::<usize>() <= 1048576 {
                break dims;
            }
            cell *= 1.1
        };
        let origin = min.map(|x| x - cell);
        let [nx, ny, nz] = size;
        let plane = nx * ny;
        let mut depth = vec![0f32; plane * nz];
        for (k, nodes) in depth.chunks_exact_mut(plane).enumerate() {
            let z = origin[2] + k as f64 * cell;
            if let Some(slice) = slices.get(slices.partition_point(|v| v.top < z))
                && z > slice.bottom
            {
                rasterize(slice, origin, cell, nx, nodes, s)
            }
        }
        for a in 0..3 {
            if Some(a) != axis {
                transform(&mut depth, size, a)
            }
        }
        let mut field = Self {
            mode,
            axis,
            origin,
            cell,
            size,
            body: vec![usize::MAX; depth.len()],
            lobes: vec![],
            depths: vec![0.; depth.len()],
            sections: vec![],
        };
        let mut steps = vec![];
        for (i, stride) in [1, nx, plane].into_iter().enumerate() {
            if axis != Some(i) {
                steps.push(stride as isize);
                steps.push(-(stride as isize))
            }
        }
        let mut neighbors = vec![];
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    if axis.is_none_or(|a| [x, y, z][a] == 0) {
                        neighbors.push(z * plane as isize + y * nx as isize + x)
                    }
                }
            }
        }
        let lobes = !matches!(mode, Mode::SteppedShells | Mode::SmoothBlend);
        let mut nodes = vec![];
        for seed in 0..depth.len() {
            if depth[seed] == 0. || field.body[seed] != usize::MAX {
                continue;
            }
            let id = field.lobes.len();
            nodes.clear();
            nodes.push(seed);
            field.body[seed] = id;
            let mut k = 0;
            let mut max = 0f32;
            while k < nodes.len() {
                let i = nodes[k];
                k += 1;
                max = max.max(depth[i]);
                for &step in &steps {
                    let j = i.wrapping_add_signed(step);
                    if depth[j] > 0. && field.body[j] == usize::MAX {
                        field.body[j] = id;
                        nodes.push(j)
                    }
                }
            }
            let deepest = ((max as f64).sqrt() - 0.5) * cell;
            for &i in &nodes {
                field.depths[i] = ((((depth[i] as f64).sqrt() - 0.5) * cell / deepest).min(1.)) as f32
            }
            field.lobes.push(if lobes { field.peaks(&nodes, &depth, &neighbors, max) } else { vec![] })
        }
        if !lobes {
            return field;
        }
        let dirs: Vec<_> = (0..if axis.is_some() { 48 } else { 24 * 48 })
            .map(|i| {
                let (sa, ca) = ((i % 48) as f64 * 2. * PI / 48.).sin_cos();
                if let Some(a) = axis {
                    let mut v = [0.; 3];
                    v[(a + 1) % 3] = ca;
                    v[(a + 2) % 3] = sa;
                    v
                } else {
                    let (sp, cp) = (((i / 48) as f64 + 0.5) * PI / 24.).sin_cos();
                    [sp * ca, sp * sa, cp]
                }
            })
            .collect();
        for id in 0..field.lobes.len() {
            for l in 0..field.lobes[id].len() {
                let (reach, mean) = field.sample(id, l, &dirs);
                field.lobes[id][l].reach = reach;
                field.lobes[id][l].mean = mean;
            }
        }
        if let Some(a) = axis {
            let mut has = vec![false; size[a]];
            for (i, &b) in field.body.iter().enumerate() {
                if b != usize::MAX {
                    has[field.indices(i)[a]] = true
                }
            }
            field.sections = (0..size[a])
                .map(|i| (0..size[a]).filter(|&k| has[k]).min_by_key(|&k| i.abs_diff(k)).unwrap_or(0))
                .collect()
        }
        if field.lobes.len() == 1 {
            field.body.fill(0)
        } else {
            let mut queue: std::collections::VecDeque<_> =
                (0..depth.len()).filter(|&i| field.body[i] != usize::MAX).collect();
            while let Some(i) = queue.pop_front() {
                let coord = field.indices(i);
                for (a, stride) in [1, nx, plane].into_iter().enumerate() {
                    if Some(a) == axis {
                        continue;
                    }
                    for (ok, j) in [(coord[a] + 1 < size[a], i + stride), (coord[a] > 0, i.wrapping_sub(stride))] {
                        if ok && field.body[j] == usize::MAX {
                            field.body[j] = field.body[i];
                            queue.push_back(j)
                        }
                    }
                }
            }
        }
        field
    }
    fn indices(&self, i: usize) -> [usize; 3] {
        let [x, y, _] = self.size;
        [i % x, i / x % y, i / (x * y)]
    }
    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        (z * self.size[1] + y) * self.size[0] + x
    }
    fn pos(&self, i: usize) -> Vec3d {
        advance(self.origin, self.indices(i).map(|v| v as f64), self.cell)
    }
    fn local(&self, p: Vec3d) -> Vec3d {
        diff(p, self.origin).map(|x| x / self.cell)
    }
    fn node(&self, p: Vec3d) -> Option<usize> {
        let a = self.local(p).map(f64::round);
        (0..3).all(|i| a[i] >= 0. && a[i] < self.size[i] as f64).then(|| self.index(a.map(|x| x as usize)))
    }
    pub fn depth(&self, p: Vec3d) -> f64 {
        let f = self.local(p);
        let base: [usize; 3] = from_fn(|i| (f[i] as usize).min(self.size[i] - 2));
        let w: Vec3d = from_fn(|i| (f[i] - base[i] as f64).clamp(0., 1.));
        let mut value = 0.;
        for c in 0..8 {
            let side = |a: usize| if c & (1 << a) != 0 { w[a] } else { 1. - w[a] };
            let n = self.index(from_fn(|i| base[i] + ((c >> i) & 1)));
            value += side(0) * side(1) * side(2) * self.depths[n] as f64
        }
        value
    }
    fn peaks(&self, nodes: &[usize], depth: &[f32], neighbors: &[isize], max: f32) -> Vec<Lobe> {
        let mut peaks: Vec<_> = nodes
            .iter()
            .copied()
            .filter(|&i| {
                depth[i] as f64 >= 0.09 * max as f64
                    && neighbors.iter().all(|&d| depth[i.wrapping_add_signed(d)] <= depth[i])
            })
            .collect();
        peaks.sort_unstable_by(|&a, &b| depth[b].total_cmp(&depth[a]).then(a.cmp(&b)));
        let mut lobes = vec![];
        while let Some(&front) = peaks.first() {
            let p = self.pos(front);
            let mut tied = vec![];
            peaks.retain(|&i| {
                let d = diff(self.pos(i), p);
                let samples = (norm2(d).sqrt() / (0.5 * self.cell)).ceil() as usize;
                let limit = 0.8 * 0.8 * depth[i].min(depth[front]) as f64;
                if (1..samples)
                    .any(|k| (depth[self.node(advance(p, d, k as f64 / samples as f64)).unwrap()] as f64) < limit)
                {
                    return true;
                }
                if depth[i].sqrt() >= depth[front].sqrt() - 1. {
                    tied.push(i)
                }
                false
            });
            let mid = tied.iter().fold([0.; 3], |m, &i| advance(m, self.pos(i), 1.)).map(|v| v / tied.len() as f64);
            let center = tied
                .iter()
                .map(|&i| self.pos(i))
                .min_by(|&a, &b| norm2(diff(a, mid)).total_cmp(&norm2(diff(b, mid))))
                .unwrap();
            lobes.push(Lobe { center, depth: ((depth[front] as f64).sqrt() - 0.5) * self.cell, ..Default::default() })
        }
        lobes
    }
    fn sample(&self, id: usize, l: usize, dirs: &[Vec3d]) -> (Vec<f32>, Vec<f32>) {
        let lobes = &self.lobes[id];
        let current = &lobes[l];
        let center = current.center;
        let step = 0.5 * self.cell;
        let mut reach = vec![];
        for &dir in dirs {
            let mut r = 0.;
            let mut limit = f64::INFINITY;
            loop {
                let p = advance(center, dir, r + step);
                if self.node(p).is_none_or(|i| self.body[i] != id) || r + step >= limit {
                    break;
                }
                if limit.is_infinite()
                    && lobes.iter().enumerate().any(|(k, other)| {
                        k != l
                            && norm2(diff(other.center, center)).sqrt() / (1. + other.depth / current.depth) < r + step
                            && norm2(diff(p, other.center)).sqrt() / other.depth < (r + step) / current.depth
                    })
                {
                    limit = 2. * (r + step)
                }
                r += step
            }
            reach.push((r + 0.5 * step).min(limit).ln())
        }
        smooth(&mut reach, 1);
        let reach: Vec<_> = reach.into_iter().map(|v| v.exp() as f32).collect();
        let mut mean = vec![];
        if self.mode == Mode::DistanceWarp {
            let first = self.depth(center);
            for (d, &dir) in dirs.iter().enumerate() {
                let mut integral = 0.;
                let mut prev = first;
                mean.push(prev);
                for k in 1..=32 {
                    let t0 = (k - 1) as f64 / 32.;
                    let t1 = k as f64 / 32.;
                    let depth = self.depth(advance(center, dir, t1 * reach[d] as f64));
                    let b = (depth - prev) * 32.;
                    let a = prev - b * t0;
                    integral += a * (t1.powi(3) - t0.powi(3)) / 3. + b * (t1.powi(4) - t0.powi(4)) / 4.;
                    prev = depth;
                    mean.push(3. * integral / t1.powi(3))
                }
            }
            smooth(&mut mean, 33)
        }
        (reach, mean.into_iter().map(|v| v as f32).collect())
    }
    fn offset(&self, p: Vec3d, c: Vec3d) -> Vec3d {
        let mut d = diff(p, c);
        if let Some(i) = self.axis {
            d[i] = 0.
        }
        d
    }
    fn radial(&self, l: &Lobe, p: Vec3d) -> f64 {
        let d = self.offset(p, l.center);
        let r = norm2(d).sqrt();
        let warp = |m: f64| (4. / 3. * (1. - m)).max(0.);
        if r < EPSILON {
            return l.mean.first().map_or(0., |&v| warp(v as f64));
        }
        let (i, fi, az) = if let Some(a) = self.axis {
            (0, 0., d[(a + 2) % 3].atan2(d[(a + 1) % 3]))
        } else {
            let polar = ((d[2] / r).clamp(-1., 1.).acos() / PI * 24. - 0.5).clamp(0., 23.);
            let i = (polar as usize).min(22);
            (i, polar - i as f64, d[1].atan2(d[0]))
        };
        let az = (az * (48. / TAU)).rem_euclid(48.);
        let j = az as usize % 48;
        let fj = az - az.floor();
        let interpolate = |at: &dyn Fn(usize) -> f64| {
            let row = |i: usize| at(i * 48 + j) * (1. - fj) + at(i * 48 + (j + 1) % 48) * fj;
            if fi > 0. { row(i) * (1. - fi) + row(i + 1) * fi } else { row(i) }
        };
        let tau = r / interpolate(&|k| l.reach[k] as f64);
        if l.mean.is_empty() {
            return tau;
        }
        warp(interpolate(&|k| {
            let v = &l.mean[k * 33..];
            if tau >= 1. {
                return v[32] as f64 / (tau * tau * tau);
            }
            let x = tau * 32.;
            let j = (x as usize).min(31);
            v[j] as f64 + (v[j + 1] - v[j]) as f64 * (x - j as f64)
        }))
    }
    pub fn radials(&self, p: Vec3d, mut emit: impl FnMut(Vec3d, f64, f32)) {
        let f = self.local(p);
        let mut idx = from_fn(|i| (f[i].round() as usize).min(self.size[i] - 1));
        let mut visit = |index, weight: f32| {
            let Some(body) = self.lobes.get(self.body[self.index(index)]) else { return };
            if body.len() == 1 {
                emit(body[0].center, self.radial(&body[0], p), weight);
                return;
            }
            let mut nearest = [(f64::INFINITY, 0usize); 4];
            for (i, l) in body.iter().enumerate() {
                let d = norm2(self.offset(p, l.center)).sqrt() / l.depth;
                if d < nearest[3].0 {
                    let k = nearest.partition_point(|v| v.0 <= d);
                    nearest[k..].rotate_right(1);
                    nearest[k] = (d, i)
                }
            }
            let blend = nearest.map(|(d, _)| {
                let u = (0.5 - (d - nearest[0].0) / 0.1).max(0.);
                u * u * (3. - 2. * u)
            });
            let total = blend.iter().sum::<f64>();
            for ((_, i), b) in nearest.into_iter().zip(blend) {
                if b <= 0. {
                    break;
                }
                emit(body[i].center, self.radial(&body[i], p), (weight as f64 * b / total) as f32)
            }
        };
        if let Some(a) = self.axis {
            let t = f[a].clamp(0., (self.size[a] - 1) as f64);
            let k = (t as usize).min(self.size[a] - 2);
            let w = (t - k as f64) as f32;
            if w < 1. {
                idx[a] = self.sections[k];
                visit(idx, 1. - w)
            }
            if w > 0. {
                idx[a] = self.sections[k + 1];
                visit(idx, w)
            }
        } else {
            visit(idx, 1.)
        }
    }
}
fn smooth(values: &mut Vec<f64>, count: usize) {
    let rows = values.len() / 48 / count;
    let mut dest = vec![0.; values.len()];
    for _ in 0..2 {
        for i in 0..rows {
            for j in 0..48 {
                let base = (i * 48 + j) * count;
                let row = &mut dest[base..base + count];
                row.fill(0.);
                for y in [i.saturating_sub(1), i, (i + 1).min(rows - 1)] {
                    for x in [(j + 47) % 48, j, (j + 1) % 48] {
                        let offset = (y * 48 + x) * count;
                        for (v, &w) in row.iter_mut().zip(&values[offset..]) {
                            *v += w
                        }
                    }
                }
                for v in row {
                    *v /= 9.
                }
            }
        }
        std::mem::swap(values, &mut dest)
    }
}
