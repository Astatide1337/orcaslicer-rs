//! KDTreeIndirect.hpp, AABBTreeIndirect.hpp and AABBTreeLines.hpp.
//! AABB traversal adapted upstream from libigl, Copyright (C) 2015 Alec Jacobson.
use crate::{Coord, EPSILON, Line, Point, Segment};

mod wide;
/// Both trees use this partition, including the ordering of equal keys.
fn partition(ids: &mut [usize], value: impl Fn(usize) -> f64) {
    let (mut l, mut r) = (0, ids.len() - 1);
    let target = r / 2;
    while l < r {
        let m = (l + r) / 2;
        if value(ids[l]) > value(ids[m]) {
            ids.swap(l, m)
        }
        if value(ids[l]) > value(ids[r]) {
            ids.swap(l, r)
        }
        if value(ids[m]) > value(ids[r]) {
            ids.swap(m, r)
        }
        if r <= l + 2 {
            break;
        }
        let pivot = value(ids[m]);
        let (mut i, mut j) = (l, r - 1);
        ids.swap(m, j);
        loop {
            i += 1;
            while value(ids[i]) < pivot {
                i += 1
            }
            j -= 1;
            while value(ids[j]) > pivot && i < j {
                j -= 1
            }
            if i >= j {
                break;
            }
            ids.swap(i, j)
        }
        ids.swap(i, r - 1);
        if target < i {
            r = i - 1
        } else if target == i {
            break;
        } else {
            l = i + 1
        }
    }
}
#[derive(Debug)]
pub struct KDTreeIndirect<'a, const D: usize> {
    points: &'a [[f64; D]],
    nodes: Vec<Option<usize>>,
}
impl<'a, const D: usize> KDTreeIndirect<'a, D> {
    pub fn new(points: &'a [[f64; D]]) -> Self {
        Self::with_indices(points, (0..points.len()).collect())
    }
    pub fn with_indices(points: &'a [[f64; D]], mut ids: Vec<usize>) -> Self {
        assert!(D > 0);
        let mut tree = Self { points, nodes: vec![None; (ids.len() + 1).next_power_of_two()] };
        tree.build(&mut ids, 0, 0);
        tree
    }
    fn build(&mut self, ids: &mut [usize], node: usize, d: usize) {
        if ids.is_empty() {
            return;
        }
        partition(ids, |i| self.points[i][d]);
        let mid = (ids.len() - 1) / 2;
        self.nodes[node] = Some(ids[mid]);
        self.build(&mut ids[..mid], 2 * node + 1, (d + 1) % D);
        self.build(&mut ids[mid + 1..], 2 * node + 2, (d + 1) % D)
    }
    fn visit(&self, node: usize, d: usize, f: &mut impl FnMut(usize, usize) -> [bool; 2]) {
        if let Some(&Some(i)) = self.nodes.get(node) {
            let [left, right] = f(i, d);
            if left {
                self.visit(2 * node + 1, (d + 1) % D, f)
            }
            if right {
                self.visit(2 * node + 2, (d + 1) % D, f)
            }
        }
    }
    fn search(&self, q: [f64; D], mut f: impl FnMut(usize, f64) -> f64) {
        self.visit(0, 0, &mut |i, d| {
            let p = self.points[i];
            let dist = q.iter().zip(p).fold(0., |s, (a, b)| s + (a - b) * (a - b));
            let radius2 = f(i, dist);
            let delta = q[d] - p[d];
            let both = delta * delta < radius2 + EPSILON;
            [both || delta <= 0., both || delta > 0.]
        })
    }
    pub fn closest<const K: usize>(&self, q: [f64; D], filter: impl Fn(usize) -> bool) -> [Option<usize>; K] {
        assert!(K > 0);
        let mut hits = [(None, f64::MAX); K];
        self.search(q, |i, dist| {
            if filter(i) {
                let pos = hits.partition_point(|h| h.1 < dist);
                if pos < K {
                    hits[pos..].rotate_right(1);
                    hits[pos] = (Some(i), dist)
                }
            }
            // Upstream prunes with the first distance, even when K > 1.
            hits[0].1
        });
        hits.map(|h| h.0)
    }
    pub fn nearby(&self, q: [f64; D], radius: f64) -> Vec<usize> {
        self.nearby_filtered(q, radius, |_| true)
    }
    pub fn visit_nearby(&self, q: [f64; D], radius: f64, mut visit: impl FnMut(usize)) {
        self.search(q, |i, dist| {
            if dist < radius * radius {
                visit(i);
            }
            radius * radius
        });
    }
    pub fn nearby_filtered(&self, q: [f64; D], radius: f64, mut filter: impl FnMut(usize) -> bool) -> Vec<usize> {
        let mut out = vec![];
        self.search(q, |i, dist| {
            if filter(i) && dist < radius * radius {
                out.push(i);
            }
            radius * radius
        });
        out
    }
    pub fn in_box(&self, min: [f64; D], max: [f64; D]) -> Vec<usize> {
        self.in_box_filtered(min, max, |_| true)
    }
    pub fn in_box_filtered(&self, min: [f64; D], max: [f64; D], mut filter: impl FnMut(usize) -> bool) -> Vec<usize> {
        let mut out = vec![];
        self.visit(0, 0, &mut |i, d| {
            if !filter(i) {
                return [true, true];
            }
            let p = self.points[i];
            if (0..D).all(|j| min[j] <= p[j] && p[j] <= max[j]) {
                out.push(i)
            }
            [p[d] >= min[d], p[d] <= max[d]]
        });
        out
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Aabb<const D: usize> {
    pub min: [f64; D],
    pub max: [f64; D],
}
impl<const D: usize> Aabb<D> {
    fn extend(&mut self, b: Self) {
        for i in 0..D {
            self.min[i] = self.min[i].min(b.min[i]);
            self.max[i] = self.max[i].max(b.max[i])
        }
    }
    fn distance_squared(self, q: [f64; D]) -> f64 {
        (0..D).fold(0., |sum, i| {
            let d = (self.min[i] - q[i]).max(q[i] - self.max[i]).max(0.);
            sum + d * d
        })
    }
}
#[derive(Debug)]
struct Node<const D: usize> {
    bounds: Aabb<D>,
    index: Option<usize>,
}
#[derive(Debug)]
pub struct AabbTreeIndirect<const D: usize> {
    nodes: Vec<Option<Node<D>>>,
}
impl<const D: usize> AabbTreeIndirect<D> {
    pub fn new(src: &[(Aabb<D>, [f64; D])]) -> Self {
        Self::with_precision(src, false)
    }
    pub fn with_precision(src: &[(Aabb<D>, [f64; D])], single: bool) -> Self {
        assert!(D > 0);
        let mut tree = Self { nodes: (0..2 * src.len().next_power_of_two()).map(|_| None).collect() };
        if !src.is_empty() {
            tree.build(src, &mut (0..src.len()).collect::<Vec<_>>(), 0, single)
        }
        tree
    }
    fn build(&mut self, src: &[(Aabb<D>, [f64; D])], ids: &mut [usize], node: usize, single: bool) {
        let mut bounds = src[ids[0]].0;
        for &i in &ids[1..] {
            bounds.extend(src[i].0)
        }
        self.nodes[node] = Some(Node { bounds, index: (ids.len() == 1).then_some(ids[0]) });
        if ids.len() > 1 {
            let width = |d: usize| {
                let w = bounds.max[d] - bounds.min[d];
                if single { w as f32 as f64 } else { w }
            };
            let d = (1..D).fold(0, |best, i| if width(i) > width(best) { i } else { best });
            partition(ids, |i| src[i].1[d]);
            let (left, right) = ids.split_at_mut(ids.len().div_ceil(2));
            self.build(src, left, node * 2 + 1, single);
            self.build(src, right, node * 2 + 2, single)
        }
    }
    pub fn visit(&self, mut overlaps: impl FnMut(Aabb<D>) -> bool, mut leaf: impl FnMut(usize)) {
        let mut stack = vec![0];
        while let Some(n) = stack.pop() {
            if let Some(node) = &self.nodes[n]
                && overlaps(node.bounds)
            {
                if let Some(i) = node.index { leaf(i) } else { stack.extend([2 * n + 2, 2 * n + 1]) }
            }
        }
    }
}
pub type Linef = Segment<[f64; 2]>;
impl Linef {
    pub fn closest_point(self, q: [f64; 2]) -> (f64, [f64; 2]) {
        let ([x, y], p) = self.closest_offset(q);
        (x * x + y * y, p)
    }
    /// The way between `q` and the closest point, in either direction.
    fn closest_offset(self, q: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        let sub = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
        let v = sub(self.b, self.a);
        let w = sub(q, self.a);
        let len = v[0] * v[0] + v[1] * v[1];
        if len == 0. {
            return (w, self.a);
        }
        let t = (w[0] * v[0] + w[1] * v[1]) / len;
        if t <= 0. {
            return (w, self.a);
        }
        if t >= 1. {
            return (sub(q, self.b), self.b);
        }
        let s = v.map(|x| t * x);
        (sub(s, w), [self.a[0] + s[0], self.a[1] + s[1]])
    }
}
#[derive(Debug)]
pub struct AabbTreeLines<'a> {
    lines: std::borrow::Cow<'a, [Linef]>,
    tree: AabbTreeIndirect<2>,
}
impl From<Vec<Linef>> for AabbTreeLines<'static> {
    fn from(lines: Vec<Linef>) -> Self {
        let tree = AabbTreeLines::new(&lines).tree;
        Self { lines: lines.into(), tree }
    }
}
impl<'a> AabbTreeLines<'a> {
    pub fn new(lines: &'a [Linef]) -> Self {
        let src = lines
            .iter()
            .map(|l| {
                let mut bounds = Aabb { min: l.a, max: l.a };
                bounds.extend(Aabb { min: l.b, max: l.b });
                (bounds, std::array::from_fn(|j| (l.a[j] + l.b[j]) * 0.5))
            })
            .collect::<Vec<_>>();
        Self { lines: lines.into(), tree: AabbTreeIndirect::new(&src) }
    }
    pub fn all_in_radius_squared(&self, q: [f64; 2], limit: f64) -> Vec<usize> {
        let mut out = vec![];
        self.tree.visit(
            |b| b.distance_squared(q) < limit,
            |i| {
                if self.lines[i].closest_point(q).0 < limit {
                    out.push(i)
                }
            },
        );
        out
    }
    pub fn closest(&self, q: [f64; 2], limit: f64) -> Option<(usize, f64, [f64; 2])> {
        self.tree.closest_by(q, limit, |i| self.lines[i].closest_point(q))
    }
}
impl<const D: usize> AabbTreeIndirect<D> {
    pub fn candidates(&self, p: [f64; D]) -> Vec<usize> {
        let mut out = Vec::new();
        self.visit(|b| (0..D).all(|j| b.min[j] <= p[j] && p[j] <= b.max[j]), |i| out.push(i));
        out
    }
    pub fn closest_by(
        &self,
        q: [f64; D],
        limit: f64,
        measure: impl Fn(usize) -> (f64, [f64; D]),
    ) -> Option<(usize, f64, [f64; D])> {
        self.closest_with_bounds(limit, measure, |b| b.distance_squared(q))
    }
    pub fn closest_by_f32(&self, q: [f32; D], measure: impl Fn(usize) -> f32) -> Option<(usize, f32)> {
        self.closest_with_bounds(
            f64::INFINITY,
            |i| (measure(i) as f64, [0.; D]),
            |b| {
                (0..D).fold(0f32, |s, i| {
                    let d = (b.min[i] as f32 - q[i]).max(q[i] - b.max[i] as f32).max(0.);
                    s + d * d
                }) as f64
            },
        )
        .map(|(i, d, _)| (i, d as f32))
    }
    fn closest_with_bounds(
        &self,
        mut limit: f64,
        measure: impl Fn(usize) -> (f64, [f64; D]),
        lower_bound: impl Fn(Aabb<D>) -> f64,
    ) -> Option<(usize, f64, [f64; D])> {
        let mut best = None;
        let mut stack = vec![(0, 0.)];
        while let Some((n, lower)) = stack.pop() {
            if lower > 0. && lower >= limit {
                continue;
            }
            let Some(node) = &self.nodes[n] else {
                continue;
            };
            if let Some(i) = node.index {
                let (d, p) = measure(i);
                if d < limit {
                    best = Some((i, d, p));
                    limit = d
                }
            } else {
                let [left, right] =
                    [2 * n + 1, 2 * n + 2].map(|i| (i, lower_bound(self.nodes[i].as_ref().unwrap().bounds)));
                // Containing boxes are tested left first. Other equal distances prefer right.
                if left.1 == 0. || left.1 < right.1 { stack.extend([right, left]) } else { stack.extend([left, right]) }
            }
        }
        best
    }
}

impl Linef {
    pub fn intersection(self, b: Self) -> Option<[f64; 2]> {
        self.intersection_parameter(b)
            .map(|t| [self.a[0] + t * (self.b[0] - self.a[0]), self.a[1] + t * (self.b[1] - self.a[1])])
    }
    fn intersection_parameter(self, b: Self) -> Option<f64> {
        let sub = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
        let cross = |[x, y]: [f64; 2], [u, v]: [f64; 2]| x * v - y * u;
        let u = sub(self.b, self.a);
        let v = sub(b.b, b.a);
        let denom = cross(u, v);
        if denom.abs() < EPSILON {
            return None;
        }
        let w = sub(self.a, b.a);
        let t = cross(v, w) / denom;
        let s = cross(u, w) / denom;
        ((0. ..=1.).contains(&t) && (0. ..=1.).contains(&s)).then_some(t)
    }
}
impl AabbTreeLines<'_> {
    pub fn intersections(&self, l: Linef) -> Vec<([f64; 2], usize)> {
        let at = |t: f64| [l.a[0] + t * (l.b[0] - l.a[0]), l.a[1] + t * (l.b[1] - l.a[1])];
        self.intersection_parameters(l).into_iter().map(|(t, i)| (at(t), i)).collect()
    }
    /// Where `l` crosses the lines, as a part of its length.
    pub fn intersection_parameters(&self, l: Linef) -> Vec<(f64, usize)> {
        let mut hits = Vec::new();
        self.tree.visit(
            |b| (0..2).all(|i| b.min[i] <= l.a[i].max(l.b[i]) && b.max[i] >= l.a[i].min(l.b[i])),
            |i| {
                if let Some(t) = l.intersection_parameter(self.lines[i]) {
                    hits.push((t, i))
                }
            },
        );
        hits
    }
    /// The distance of a point at some height to the lines, which lie at height zero. Negative inside.
    pub fn signed_distance_at_height(&self, q: [f64; 2], z: f64) -> f64 {
        let measure = |i: usize| {
            let ([x, y], p) = self.lines[i].closest_offset(q);
            (x * x + y * y + z * z, p)
        };
        self.tree
            .closest_by(q, f64::INFINITY, measure)
            .map_or(f64::INFINITY, |(_, d, _)| d.sqrt() * f64::from(self.point_outside_closed_contours(q)))
    }
    pub fn sorted_intersections(&self, l: Linef) -> Vec<([f64; 2], usize)> {
        let mut hits = self.intersections(l);
        crate::libstdcxx_sort::sort(&mut hits, |&(p, _)| {
            let x = p[0] - l.a[0];
            let y = p[1] - l.a[1];
            (x * x + y * y).to_bits()
        });
        hits
    }
    pub fn distance_from_lines(&self, q: [f64; 2], signed: bool) -> (f64, Option<usize>, [f64; 2]) {
        let Some((idx, dist, p)) = self.closest(q, f64::INFINITY) else { return (f64::INFINITY, None, [0.; 2]) };
        let sign = if signed { f64::from(self.point_outside_closed_contours(q)) } else { 1. };
        (dist.sqrt() * sign, Some(idx), p)
    }
    /// +1 outside, -1 inside, 0 on a boundary or ambiguous.
    pub fn point_outside_closed_contours(&self, q: [f64; 2]) -> i8 {
        for axis in [0, 1] {
            let other = 1 - axis;
            let mut parity = [false; 2];
            let mut boundary = false;
            self.tree.visit(
                |b| b.min[other] <= q[other] && q[other] <= b.max[other],
                |i| {
                    let Linef { a, b } = self.lines[i];
                    if q[other] < a[other].min(b[other]) || q[other] >= a[other].max(b[other]) {
                        return;
                    }
                    let side = if q[axis] > a[axis].max(b[axis]) {
                        0
                    } else if q[axis] < a[axis].min(b[axis]) {
                        1
                    } else {
                        let t = (q[other] - a[other]) / (b[other] - a[other]);
                        let x = a[axis] + t * (b[axis] - a[axis]);
                        if q[axis] == x {
                            boundary = true;
                            return;
                        }
                        usize::from(q[axis] < x)
                    };
                    parity[side] = !parity[side];
                },
            );
            if boundary {
                return 0;
            }
            if parity[0] == parity[1] {
                return if parity[0] { -1 } else { 1 };
            }
        }
        0
    }
}
use crate::Vec3d;
fn sub(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Vec3d, b: Vec3d) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
pub fn closest_point_to_triangle(p: Vec3d, [a, b, c]: [Vec3d; 3]) -> Vec3d {
    let along = |p: Vec3d, t: f64, v: Vec3d| std::array::from_fn(|i| p[i] + t * v[i]);
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0. && d2 <= 0. {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0. && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if a != b && vc <= 0. && d1 >= 0. && d3 <= 0. {
        return along(a, d1 / (d1 - d3), ab);
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0. && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. {
        return along(a, d2 / (d2 - d6), ac);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && d4 - d3 >= 0. && d5 - d6 >= 0. {
        return along(b, (d4 - d3) / ((d4 - d3) + (d5 - d6)), sub(c, b));
    }
    let inv = 1. / (va + vb + vc);
    along(along(a, vb * inv, ab), vc * inv, ac)
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    pub face: usize,
    pub t: f32,
    pub u: f32,
    pub v: f32,
}
fn ray_box(b: Aabb<3>, origin: Vec3d, inv: Vec3d, limit: f64) -> bool {
    let interval = |i: usize| {
        let x = (b.min[i] - origin[i]) * inv[i];
        let y = (b.max[i] - origin[i]) * inv[i];
        if inv[i] < 0. { (y, x) } else { (x, y) }
    };
    let (mut lo, mut hi) = interval(0);
    for i in 1..3 {
        let (a, b) = interval(i);
        if lo > b || a > hi {
            return false;
        }
        if a > lo {
            lo = a
        }
        if b < hi {
            hi = b
        }
    }
    lo < limit && hi > 0.
}
#[derive(Debug)]
pub struct AabbTreeTriangles<'a> {
    vertices: std::borrow::Cow<'a, [Vec3d]>,
    faces: &'a [[usize; 3]],
    tree: AabbTreeIndirect<3>,
    /// For rays, made with the first one.
    wide: std::sync::OnceLock<Option<wide::Wide>>,
}
impl<'a> AabbTreeTriangles<'a> {
    pub fn new(vertices: &'a [Vec3d], faces: &'a [[usize; 3]], eps: f64) -> Option<Self> {
        Self::build(vertices.into(), faces, eps, false)
    }
    pub fn new_f32(vertices: &[crate::Vec3f], faces: &'a [[usize; 3]], eps: f32) -> Option<Self> {
        let v: Vec<_> = vertices.iter().map(|p| p.map(f64::from)).collect();
        Self::build(v.into(), faces, eps.into(), true)
    }
    fn build(vertices: std::borrow::Cow<'a, [Vec3d]>, faces: &'a [[usize; 3]], eps: f64, single: bool) -> Option<Self> {
        if faces.iter().flatten().any(|&i| i >= vertices.len()) {
            return None;
        }
        let src = faces
            .iter()
            .map(|f| {
                let [a, b, c] = f.map(|i| vertices[i]);
                let min = std::array::from_fn(|j| a[j].min(b[j]).min(c[j]) - eps);
                let max = std::array::from_fn(|j| a[j].max(b[j]).max(c[j]) + eps);
                let round = |x: f64| if single { x as f32 as f64 } else { x };
                let min = min.map(round);
                let max = max.map(round);
                let center = std::array::from_fn(|j| round(round(1. / 3.) * round(round(a[j] + b[j]) + c[j])));
                (Aabb { min, max }, center)
            })
            .collect::<Vec<_>>();
        Some(Self { vertices, faces, tree: AabbTreeIndirect::with_precision(&src, single), wide: Default::default() })
    }
    pub fn intersecting_boxes(&self, min: Vec3d, max: Vec3d) -> Vec<usize> {
        let mut out = vec![];
        self.tree.visit(|b| (0..3).all(|i| b.max[i] >= min[i] && b.min[i] <= max[i]), |i| out.push(i));
        out
    }
    fn triangle(&self, i: usize) -> [Vec3d; 3] {
        self.faces[i].map(|j| self.vertices[j])
    }
    fn distance(&self, q: Vec3d, i: usize) -> (f64, Vec3d) {
        let p = closest_point_to_triangle(q, self.triangle(i));
        let v = sub(q, p);
        (dot(v, v), p)
    }
    pub fn closest(&self, q: Vec3d, limit: f64) -> Option<(usize, f64, Vec3d)> {
        self.tree.closest_by(q, limit, |i| self.distance(q, i))
    }
    pub fn any_in_radius_squared(&self, q: Vec3d, limit: f64) -> bool {
        self.closest(q, limit).is_some_and(|(_, _, p)| p.into_iter().all(f64::is_finite))
    }
    pub fn all_in_radius_squared(&self, q: Vec3d, limit: f64) -> Vec<usize> {
        let mut out = vec![];
        self.tree.visit(
            |b| b.distance_squared(q) < limit,
            |i| {
                if self.distance(q, i).0 < limit {
                    out.push(i)
                }
            },
        );
        out
    }
    pub fn first_hit(&self, origin: Vec3d, dir: Vec3d, eps: f64) -> Option<RayHit> {
        let mut first = None;
        self.visit_hits(origin, dir, eps, |hit| {
            first = Some(hit);
            hit.t as f64
        });
        first
    }
    pub fn all_hits(&self, origin: Vec3d, dir: Vec3d, eps: f64) -> Vec<RayHit> {
        let mut hits = Vec::new();
        self.visit_hits(origin, dir, eps, |hit| {
            hits.push(hit);
            f64::INFINITY
        });
        // Hit distances are non-negative, so their bit patterns sort numerically.
        crate::libstdcxx_sort::sort(&mut hits, |h| h.t.to_bits());
        hits
    }
    fn visit_hits(&self, origin: Vec3d, dir: Vec3d, eps: f64, mut visit: impl FnMut(RayHit) -> f64) {
        let inv = dir.map(|v| 1. / v);
        let mut limit = f64::INFINITY;
        if let Some(wide) = self.wide.get_or_init(|| wide::Wide::new(&self.tree)) {
            let done = wide.leaves(origin, dir, |n| {
                if let Some(Node { index: Some(face), bounds }) = self.tree.nodes[n]
                    && ray_box(bounds, origin, inv, limit)
                    && let Some(hit) = self.hit(face, origin, dir, eps).filter(|h| f64::from(h.t) < limit)
                {
                    limit = visit(hit);
                }
                limit
            });
            if done {
                return;
            }
        }

        // At most one pending sibling per level of the balanced tree.
        let mut stack = [0usize; usize::BITS as usize];
        let mut len = 1;
        while len > 0 {
            len -= 1;
            let n = stack[len];
            let Some(node) = &self.tree.nodes[n] else {
                continue;
            };
            if !ray_box(node.bounds, origin, inv, limit) {
                continue;
            }
            let Some(face) = node.index else {
                stack[len] = 2 * n + 2;
                stack[len + 1] = 2 * n + 1;
                len += 2;
                continue;
            };
            if let Some(hit) = self.hit(face, origin, dir, eps).filter(|h| f64::from(h.t) < limit || n == 0) {
                limit = visit(hit);
            }
        }
    }
    fn hit(&self, face: usize, origin: Vec3d, dir: Vec3d, eps: f64) -> Option<RayHit> {
        let [a, b, c] = self.triangle(face);
        let e1 = sub(b, a);
        let e2 = sub(c, a);
        let p = cross(dir, e2);
        let det = dot(e1, p);
        if det.abs() <= eps {
            return None;
        }
        let tv = sub(origin, a);
        let u = dot(tv, p);
        let q = cross(tv, e1);
        let v = dot(dir, q);
        if det > 0. {
            if u < 0. || u > det || v < 0. || u + v > det {
                return None;
            }
        } else if u > 0. || u < det || v > 0. || u + v < det {
            return None;
        }
        let id = 1. / det;
        let t = dot(e2, q) * id;
        (t > 0.).then_some(RayHit { face, t: t as f32, u: (u * id) as f32, v: (v * id) as f32 })
    }
}

/// `LinesDistancer<Line>`: the same queries on scaled lines, with results that are cut to whole units.
#[derive(Debug)]
pub struct ScaledLines(AabbTreeLines<'static>);
impl ScaledLines {
    pub fn new(lines: impl IntoIterator<Item = Line>) -> Self {
        let lines: Vec<_> = lines.into_iter().map(floating).collect();
        let boxes: Vec<_> = lines
            .iter()
            .map(|l| {
                let mut bounds = Aabb { min: l.a, max: l.a };
                bounds.extend(Aabb { min: l.b, max: l.b });
                (bounds, std::array::from_fn(|j| ((l.a[j] + l.b[j]) * 0.5).trunc()))
            })
            .collect();
        Self(AabbTreeLines { tree: AabbTreeIndirect::new(&boxes), lines: lines.into() })
    }
    /// The index of the closest line.
    pub fn closest(&self, q: Point) -> Option<usize> {
        self.0.closest([q.x as f64, q.y as f64], f64::INFINITY).map(|(i, ..)| i)
    }
    pub fn all_in_radius_squared(&self, q: Point, limit: f64) -> Vec<usize> {
        self.0.all_in_radius_squared([q.x as f64, q.y as f64], limit)
    }
    /// The points where a line crosses these lines, from its start to its end.
    pub fn intersections(&self, l: Line) -> Vec<Point> {
        let mut hits: Vec<_> = self.0.intersections(floating(l)).into_iter().map(|(p, _)| cut(p)).collect();
        crate::libstdcxx_sort::sort(&mut hits, |&p| (p - l.a).norm_squared().to_bits());
        hits
    }
    /// +1 outside, -1 inside, 0 on a boundary or ambiguous.
    pub fn outside(&self, q: Point) -> i8 {
        self.0.point_outside_closed_contours([q.x as f64, q.y as f64])
    }
}
fn floating(l: Line) -> Linef {
    let f = |p: Point| [p.x as f64, p.y as f64];
    Linef { a: f(l.a), b: f(l.b) }
}
fn cut([x, y]: [f64; 2]) -> Point {
    Point::new(x as Coord, y as Coord)
}
