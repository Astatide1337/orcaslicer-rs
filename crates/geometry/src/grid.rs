//! EdgeGrid.cpp construction and EdgeGrid.hpp traversal.
use crate::{BoundingBox, Coord, Line, Point};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridError {
    InvalidResolution,
    TooLarge,
}
#[derive(Debug)]
pub struct EdgeGrid {
    sdf: Vec<f32>,
    contours: Vec<Vec<Point>>,
    closed: bool,
    bounds: BoundingBox,
    resolution: Coord,
    rows: usize,
    cols: usize,
    cells: Vec<Vec<(usize, usize)>>,
}
impl EdgeGrid {
    /// Each stored pair is the contour and segment index after skipping short inputs.
    pub fn new(paths: &[Vec<Point>], resolution: Coord, open: bool) -> Result<Self, GridError> {
        Self::with_bounds(paths, resolution, open, BoundingBox::default())
    }
    /// Include the caller-supplied grid extent before adding the edge margin.
    pub fn with_bounds(
        paths: &[Vec<Point>],
        resolution: Coord,
        open: bool,
        mut bounds: BoundingBox,
    ) -> Result<Self, GridError> {
        if resolution <= 0 {
            return Err(GridError::InvalidResolution);
        }

        let paths = paths.iter().filter(|p| p.len() > 1);
        for path in paths.clone() {
            for &p in path {
                bounds.merge(p)
            }
        }
        bounds.offset(16.);
        let count = |lo: Coord, hi: Coord| {
            usize::try_from((hi as i128 - lo as i128 + resolution as i128 - 1) / resolution as i128)
                .map_err(|_| GridError::TooLarge)
        };
        let rows = count(bounds.min.y, bounds.max.y)?;
        let cols = count(bounds.min.x, bounds.max.x)?;
        let size = rows.checked_mul(cols).ok_or(GridError::TooLarge)?;
        let mut cells = Vec::new();
        cells.try_reserve_exact(size).map_err(|_| GridError::TooLarge)?;
        cells.resize_with(size, Vec::new);
        let mut grid = Self {
            sdf: Vec::new(),
            contours: paths
                .clone()
                .map(|p| if open && p.first() == p.last() { p[..p.len() - 1].to_vec() } else { p.clone() })
                .collect(),
            closed: !open || paths.clone().all(|p| p.first() == p.last()),
            bounds,
            resolution,
            rows,
            cols,
            cells,
        };
        for (i, path) in paths.enumerate() {
            for j in 0..path.len() - usize::from(open) {
                let l = Line::new(path[j], path[(j + 1) % path.len()]);
                for (row, col) in grid.cells_on_line(l) {
                    grid.cells[row * cols + col].push((i, j))
                }
            }
        }
        Ok(grid)
    }
    pub fn dimensions(&self) -> (usize, usize) {
        (self.rows, self.cols)
    }
    pub fn bounds(&self) -> BoundingBox {
        self.bounds
    }
    pub fn cell(&self, row: usize, col: usize) -> Option<&[(usize, usize)]> {
        (row < self.rows && col < self.cols).then(|| self.cells[row * self.cols + col].as_slice())
    }
    pub fn visit_box(&self, b: BoundingBox, mut visit: impl FnMut(usize, usize) -> bool) {
        let lo = b.min - self.bounds.min;
        let hi = b.max - self.bounds.min - Point::new(1, 1);
        let r = self.resolution;
        for row in (lo.y / r).max(0)..=(hi.y / r).min(self.rows as i64 - 1) {
            for col in (lo.x / r).max(0)..=(hi.x / r).min(self.cols as i64 - 1) {
                if !visit(row as usize, col as usize) {
                    return;
                }
            }
        }
    }
    pub fn cells_on_line(&self, line: Line) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        self.visit_line(line, |row, col| {
            out.push((row, col));
            true
        });
        out
    }
    pub fn visit_line(&self, line: Line, mut visit: impl FnMut(usize, usize) -> bool) {
        let a = line.a - self.bounds.min;
        let b = line.b - self.bounds.min;
        let r = self.resolution;
        let (mut x, mut y) = (a.x / r, a.y / r);
        let target = (b.x / r, b.y / r);
        let delta = b - a;
        let (dx, dy) = (delta.x.abs() as i128, delta.y.abs() as i128);
        let (sx, sy) = (delta.x.signum(), delta.y.signum());
        let gap = |v, i, step| if step > 0 { (i + 1) * r - v } else { v - i * r };
        let mut ex = gap(a.x, x, sx) as i128 * dy;
        let mut ey = gap(a.y, y, sy) as i128 * dx;
        let inside = |x: Coord, y: Coord| x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows;
        if inside(x, y) && !visit(y as usize, x as usize) {
            return;
        }
        while (x, y) != target {
            // At a mixed-direction corner only the positive axis advances first.
            if ex < ey || (ex == ey && sx > 0 && sy <= 0) {
                ey -= ex;
                ex = dy * r as i128;
                x += sx
            } else if ey < ex || (ex == ey && sy > 0 && sx <= 0) {
                ex -= ey;
                ey = dx * r as i128;
                y += sy
            } else {
                ex = dy * r as i128;
                ey = dx * r as i128;
                x += sx;
                y += sy
            }
            if !inside(x, y) || !visit(y as usize, x as usize) {
                return;
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridHit {
    pub contour: usize,
    pub segment: usize,
    pub distance: f64,
    pub t: f64,
    pub on_segment: bool,
}
impl EdgeGrid {
    pub fn closest_point_signed_distance(&self, p: Point, radius: Coord) -> Option<GridHit> {
        if !self.closed || radius <= 0 {
            return None;
        }
        let mut best = None;
        let mut limit = radius as f64;
        let delta = Point::new(radius, radius);
        let dot = |u: Point, v: Point| u.x.wrapping_mul(v.x).wrapping_add(u.y.wrapping_mul(v.y));
        self.visit_box(BoundingBox::new(p - delta, p + delta + Point::new(1, 1)), |row, col| {
            for &(contour, segment) in &self.cells[row * self.cols + col] {
                let path = &self.contours[contour];
                let n = path.len();
                let a = path[segment];
                let v = path[(segment + 1) % n] - a;
                let w = p - a;
                let t = dot(v, w);
                let len = dot(v, v);
                let (distance, fraction) = if t < 0 {
                    let d = (dot(w, w) as f64).sqrt();
                    let prev = a - path[(segment + n - 1) % n];
                    if dot(prev, w) <= 0 {
                        continue;
                    }
                    let det = dot(prev, Point::new(v.y, -v.x));
                    (if det > 0 { d } else { -d }, 0.)
                } else if t > len || len == 0 {
                    continue;
                } else {
                    let det = dot(w, Point::new(v.y, -v.x));
                    (det as f64 / (len as f64).sqrt(), t as f64 / len as f64)
                };
                if distance.abs() < limit {
                    limit = distance.abs();
                    best = Some(GridHit { contour, segment, distance, t: fraction, on_segment: t >= 0 })
                }
            }
            true
        });
        best
    }
}

fn sweep(rows: usize, cols: usize, mut step: impl FnMut(usize, usize, usize)) {
    for reverse in [false, true] {
        for r in 0..rows - usize::from(reverse) {
            let row = if reverse { rows - r - 2 } else { r };
            let start = row * cols;
            if reverse || row > 0 {
                for i in start..start + cols {
                    step(i, if reverse { i + cols } else { i - cols }, 1)
                }
            }
            for i in start + 1..start + cols {
                step(i, i - 1, 0)
            }
            for i in (start..start + cols - 1).rev() {
                step(i, i + 1, 0)
            }
        }
    }
}
impl EdgeGrid {
    /// Seed the grid vertices near edges, then propagate sign and distance
    /// independently in the two Danielsson sweeps from EdgeGrid.cpp.
    pub fn calculate_sdf(&mut self) {
        if !self.closed {
            return;
        }
        let (rows, cols) = (self.rows + 1, self.cols + 1);
        let mut signs = vec![4u8; rows * cols];
        let mut vectors = vec![[f32::MAX; 2]; rows * cols];
        let r = self.resolution;
        let mut field = vec![(2 * r) as f32; rows * cols];
        let dot = |u: Point, v: Point| u.x.wrapping_mul(v.x).wrapping_add(u.y.wrapping_mul(v.y));
        for (i, cell) in self.cells.iter().enumerate() {
            let (row, col) = (i / self.cols, i % self.cols);
            for &(contour, j) in cell {
                let pts = &self.contours[contour];
                let n = pts.len();
                let a = pts[j];
                let v = pts[(j + 1) % n] - a;
                let l = dot(v, v);
                for y in row.saturating_sub(1)..(row + 3).min(rows) {
                    for x in col.saturating_sub(1)..(col + 3).min(cols) {
                        let k = y * cols + x;
                        let p = self.bounds.min + Point::new(x as Coord * r, y as Coord * r);
                        let w = p - a;
                        let t = dot(v, w);
                        let (d, negative, vector) = if t < 0 {
                            let prev = a - pts[(j + n - 1) % n];
                            if dot(prev, w) <= 0 {
                                continue;
                            }
                            let det = dot(prev, Point::new(v.y, -v.x));
                            ((dot(w, w) as f64).sqrt(), det < 0, [w.x.abs() as f32, w.y.abs() as f32])
                        } else if t > l || l == 0 {
                            continue;
                        } else {
                            let det = dot(w, Point::new(v.y, -v.x));
                            let inv = det as f32 / l as f32;
                            (
                                (det as f64 / (l as f64).sqrt()).abs(),
                                det < 0,
                                [(v.y as f32 * inv).abs(), (v.x as f32 * inv).abs()],
                            )
                        };
                        if d < field[k] as f64 {
                            field[k] = d as f32;
                            vectors[k] = vector;
                            signs[k] = 2 | u8::from(negative)
                        }
                    }
                }
            }
        }
        sweep(rows, cols, |i, j, _| {
            if signs[i] & 4 != 0 && signs[j] & 4 == 0 {
                signs[i] = signs[j] & 1
            }
        });
        let norm = |[x, y]: [f32; 2]| x * x + y * y;
        sweep(rows, cols, |i, j, axis| {
            if signs[i] & 2 == 0 {
                let mut v = vectors[j];
                v[axis] += r as f32;
                if norm(v) < norm(vectors[i]) {
                    vectors[i] = v
                }
            }
        });
        for (i, v) in vectors.into_iter().enumerate() {
            let d = norm(v).sqrt();
            field[i] = if signs[i] & 1 != 0 { -d } else { d }
        }
        self.sdf = field;
    }
    pub fn signed_distance_bilinear(&self, p: Point) -> Option<f32> {
        if self.sdf.is_empty() {
            return None;
        }
        let r = self.resolution;
        let q = p - self.bounds.min;
        let x = q.x.clamp(0, r * self.cols as Coord - 1);
        let y = q.y.clamp(0, r * self.rows as Coord - 1);
        let (tx, ty) = ((x % r) as f32 / r as f32, (y % r) as f32 / r as f32);
        let stride = self.cols + 1;
        let i = (y / r) as usize * stride + (x / r) as usize;
        let blend = |i: usize| (1. - tx) * self.sdf[i] + tx * self.sdf[i + 1];
        let mut f = (1. - ty) * blend(i) + ty * blend(i + stride);
        let sign = if f > 0. { 1. } else { -1. };
        if x != q.x {
            f += sign * (q.x - x).abs() as f32
        }
        if y != q.y {
            f += sign * (q.y - y).abs() as f32
        }
        Some(f)
    }
    pub fn signed_distance(&self, p: Point, radius: Coord) -> Option<f64> {
        self.closest_point_signed_distance(p, radius)
            .map(|h| h.distance)
            .or_else(|| self.signed_distance_bilinear(p).map(f64::from))
    }
    pub fn contours_simplified(&self, offset: Coord, fill_holes: bool) -> Vec<crate::Polygon> {
        let stride = self.cols + 2;
        let mut cells = vec![false; (self.rows + 2) * stride];
        for (i, cell) in self.cells.iter().enumerate() {
            let (r, c) = (i / self.cols, i % self.cols);
            cells[(r + 1) * stride + c + 1] =
                !cell.is_empty() || self.sdf.get(r * (self.cols + 1) + c).is_some_and(|&d| d <= 0.);
        }
        Self::cell_contours(cells, self.cols, self.rows, offset, fill_holes, |p| {
            self.bounds.min + Point::new(p.x * self.resolution, p.y * self.resolution)
        })
    }

    /// Trace a raster with a one-cell empty border. The first interior cell is (0, 0).
    pub fn cell_contours(
        mut cells: Vec<bool>,
        cols: usize,
        rows: usize,
        offset: Coord,
        fill_holes: bool,
        world_point: impl Fn(Point) -> Point,
    ) -> Vec<crate::Polygon> {
        let stride = cols + 2;
        assert_eq!(cells.len(), stride * (rows + 2));
        if fill_holes {
            let old = cells.clone();
            for r in 1..=rows {
                for c in 1..=cols {
                    let i = r * stride + c;
                    cells[i] |= (old[i - 1] && old[i + 1]) || (old[i - stride] && old[i + stride])
                }
            }
        }
        let mut lines = vec![];
        // Store outgoing edges in reverse insertion order. Keep huge sparse grids sparse.
        let dense = cells.len() <= 1_048_576;
        let mut heads = vec![usize::MAX; if dense { cells.len() } else { 0 }];
        let mut sparse = std::collections::HashMap::new();
        let index = |p: Point| p.y as usize * stride + p.x as usize;
        let mut previous = vec![];
        let mut add = |l: Line| {
            let head = if dense { &mut heads[index(l.a)] } else { sparse.entry(l.a).or_insert(usize::MAX) };
            previous.push(std::mem::replace(head, lines.len()));
            lines.push(l)
        };
        for r in 0..=rows {
            for c in 0..=cols {
                let i = (r + 1) * stride + c + 1;
                let p = Point::new(c as Coord, r as Coord);
                if cells[i - 1] != cells[i] {
                    let l = Line::new(p, p + Point::new(0, 1));
                    add(if cells[i - 1] { l.reversed() } else { l })
                }
                if cells[i - stride] != cells[i] {
                    let l = Line::new(p, p + Point::new(1, 0));
                    add(if cells[i - stride] { l } else { l.reversed() })
                }
            }
        }
        let mut used = vec![false; lines.len()];
        let mut out = vec![];
        for start in 0..lines.len() {
            if used[start] {
                continue;
            }
            let mut chain = vec![];
            let mut i = start;
            'walk: loop {
                let l = lines[i];
                used[i] = true;
                chain.push(l.b);
                let mut next = None;
                let mut edge = if dense { heads[index(l.b)] } else { sparse[&l.b] };
                while edge != usize::MAX {
                    let j = edge;
                    edge = previous[j];
                    if j == start {
                        break 'walk;
                    }
                    if !used[j] {
                        if next.is_none() {
                            next = Some(j)
                        } else if l.vector().cross(lines[j].vector()) > 0. {
                            next = Some(j);
                            break;
                        }
                    }
                }
                let Some(j) = next else { break };
                i = j;
            }
            let n = chain.len();
            let mut points = vec![];
            for (i, &p) in chain.iter().enumerate() {
                let v = chain[(i + 1) % n] - chain[(i + n - 1) % n];
                if v.x != 0 && v.y != 0 {
                    let mut world = world_point(p);
                    world.y += v.x.signum() * offset;
                    world.x -= v.y.signum() * offset;
                    points.push(world)
                }
            }
            out.push(crate::Polygon::new(points))
        }
        out
    }
}

pub type ContourEdge = (usize, usize);
impl EdgeGrid {
    pub fn intersecting_edges(&self) -> Vec<(ContourEdge, ContourEdge)> {
        let mut result = vec![];
        let edge = |(i, j): ContourEdge| {
            let p = &self.contours[i];
            Line::new(p[j], p[(j + 1) % p.len()])
        };
        for cell in &self.cells {
            for (idx, &a) in cell.iter().enumerate() {
                for &b in &cell[idx + 1..] {
                    if a.0 == b.0 {
                        let n = self.contours[a.0].len();
                        if a.1 == (b.1 + 1) % n || b.1 == (a.1 + 1) % n {
                            continue;
                        }
                    }
                    if crate::segments_intersect(edge(a), edge(b)) {
                        result.push((a, b))
                    }
                }
            }
        }
        result.sort_unstable();
        result.dedup();
        result
    }
}
