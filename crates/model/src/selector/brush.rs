//! TriangleSelector.cpp cursor predicates, patch selection and seed fills.
use super::{FacetsAnnotation, TriangleSelector as Selector, remap::*};
use orca_geometry::{Transformation, Vec3f as V};
use orca_mesh::IndexedTriangleSet;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug)]
pub enum PaintTool {
    Sphere(f32),
    Circle(f32),
    Capsule2D { radius: f32, end: V },
    Capsule3D { radius: f32, end: V },
    HeightRange { z: f32, height: f32 },
    SmartFill(f32),
    Bucket { angle: f32, propagate: bool },
    GapFill(f32),
}

#[derive(Clone, Copy, Debug)]
pub struct PaintStroke {
    pub tool: PaintTool,
    pub facet: usize,
    pub hit: V,
    pub eye: V,
    pub transform: Transformation,
    pub clip: Option<[f32; 4]>,
    pub state: u8,
    pub split: bool,
    pub partial: bool,
    pub highlight_degrees: f32,
    pub up: V,
}

fn sphere_edge(a: V, b: V, p: V, r: f32) -> bool {
    let n = sub(b, a);
    let m = sub(a, p);
    let c = dot(m, m) - r * r;
    if c <= 0. || squared(sub(b, p)) <= r * r {
        return true;
    }
    let (aa, bb) = (dot(n, n), dot(m, n));
    let d = (bb * bb - aa * c).sqrt();
    (0.0..=1.).contains(&((-bb - d) / aa)) || (d > 0. && (0.0..=1.).contains(&((-bb + d) / aa)))
}

fn in_cylinder(p: V, q: V, d: V, r: f32) -> bool {
    dot(p, d) <= 0. && dot(q, d) >= 0. && squared(cross(p, d)).sqrt() / squared(d).sqrt() <= r
}
fn cylinder_edge(a: V, b: V, p: V, q: V, r: f32) -> bool {
    let d = sub(q, p);
    if [a, b].iter().any(|&x| in_cylinder(sub(p, x), sub(q, x), d, r)) {
        return true;
    }
    let m = sub(a, p);
    let n = sub(b, a);
    let md = dot(m, d);
    let nd = dot(n, d);
    let dd = dot(d, d);
    let aa = dd * dot(n, n) - nd * nd;
    let bb = dd * dot(m, n) - nd * md;
    let cc = dd * (dot(m, m) - r * r) - md * md;
    let root = (bb * bb - aa * cc).sqrt();
    [(-bb - root) / aa, (-bb + root) / aa]
        .into_iter()
        .any(|t| (0.0..=1.).contains(&t) && (0.0..=dd).contains(&(md + t * nd)))
}
fn rectangle_edge(a: V, b: V, p: V, q: V, dir: V, r: f32) -> bool {
    let d = sub(q, p);
    let offset = mul(unit(cross(d, dir)), r);
    let left = sub(p, offset);
    let right = add(p, offset);
    [(left, right), (right, left)].into_iter().any(|(o, l)| {
        let n = sub(l, o);
        let e = sub(b, a);
        let denom = dot(n, e);
        if denom == 0. {
            return false;
        }
        let t = (dot(n, o) - dot(n, a)) / denom;
        let v = dot(add(a, mul(e, t)), d);
        (0.0..=1.).contains(&t) && dot(p, d) <= v && v <= dot(q, d)
    })
}

struct Brush {
    end: V,
    stroke: PaintStroke,
    center: V,
    dir: V,
    uniform: bool,
    radius: f32,
    r2: f32,
    limit: f32,
}

impl PaintStroke {
    fn clipped(self, p: V) -> bool {
        self.clip.is_some_and(|[x, y, z, d]| dot([x, y, z], p) > d)
    }
    fn normal(self, n: V) -> V {
        let m = self.transform.block_inverse();
        std::array::from_fn(|i| dot(m.map(|row| row[i] as f32), n))
    }
    fn allowed(self, n: V) -> bool {
        self.highlight_degrees == 0.
            || dot(unit(self.normal(n)), self.up) < -(self.highlight_degrees as f64).to_radians().cos() as f32
    }

    /// Build a fresh selector so cancelled strokes never leak into later operations.
    pub fn apply(
        self,
        mesh: &IndexedTriangleSet,
        annotation: &FacetsAnnotation,
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<FacetsAnnotation, &'static str> {
        if self.facet >= mesh.indices().len() || self.state > 32 {
            return Err("invalid paint facet or state");
        }
        let mut selector = Selector::new(mesh, annotation);
        let total = selector.original;
        if !progress(0, total) {
            return Err("painting cancelled");
        }
        let normals = normals(mesh);
        match self.tool {
            PaintTool::GapFill(area) => selector.gaps(area),
            PaintTool::Bucket { angle, propagate } => selector.bucket(self, &normals, angle, propagate),
            _ => {
                let brush = Brush::new(self)?;
                let neighbors = mesh.face_neighbors();
                let mut queue = VecDeque::new();
                if matches!(self.tool, PaintTool::HeightRange { .. }) {
                    queue.extend((0..total).filter(|&i| brush.height_overlap(mesh.triangle(i))));
                } else {
                    queue.push_back(self.facet);
                }
                let mut seen = vec![false; total];
                let mut done = 0;
                while let Some(i) = queue.pop_front() {
                    if std::mem::replace(&mut seen[i], true) {
                        continue;
                    }
                    done += 1;
                    if done % 64 == 0 && !progress(done, total) {
                        return Err("painting cancelled");
                    }
                    if !self.allowed(normals[i]) {
                        continue;
                    }
                    if matches!(self.tool, PaintTool::SmartFill(_)) {
                        selector.collapse(i, self.state);
                    } else if selector.brush(i, &brush, 0)? {
                        selector.simplify(i)
                    } else {
                        continue;
                    }
                    for &j in neighbors[i].iter().flatten() {
                        let pass = match self.tool {
                            PaintTool::SmartFill(angle) => {
                                angle_ok(normals[i], normals[j], angle)
                                    && !mesh.triangle(j).iter().any(|&p| self.clipped(p))
                            }
                            PaintTool::Circle(_) | PaintTool::Capsule2D { .. } => {
                                dot(if brush.uniform { normals[j] } else { self.normal(normals[j]) }, brush.dir) < 0.
                            }
                            _ => true,
                        };
                        if pass && !seen[j] {
                            queue.push_back(j);
                        }
                    }
                }
            }
        }
        if matches!(self.tool, PaintTool::SmartFill(_) | PaintTool::Bucket { .. }) {
            for i in 0..total {
                selector.simplify(i);
            }
        }
        if !progress(total, total) {
            return Err("painting cancelled");
        }
        Ok(selector.serialize())
    }
}
fn angle_ok(a: V, b: V, degrees: f32) -> bool {
    f64::from(dot(a, b).clamp(0., 1.)) >= (degrees as f64).to_radians().cos() - 1e-4
}
impl Brush {
    fn new(s: PaintStroke) -> Result<Self, &'static str> {
        let [x, y, z] = s.transform.decompose().ok_or("invalid paint transform")?.scaling_factor();
        let uniform = (x - y).abs() < 1e-4 && (y - z).abs() < 1e-4;
        let transform = |p| if uniform { p } else { s.transform.transform_point_f32(p) };
        let center = transform(s.hit);
        let end = match s.tool {
            PaintTool::Capsule2D { end, .. } | PaintTool::Capsule3D { end, .. } => transform(end),
            _ => center,
        };
        let dir = unit(sub(center, transform(s.eye)));
        let radius = match s.tool {
            PaintTool::Sphere(r)
            | PaintTool::Circle(r)
            | PaintTool::Capsule2D { radius: r, .. }
            | PaintTool::Capsule3D { radius: r, .. } => r,
            _ => 1.,
        };
        if radius <= 0. || !radius.is_finite() || x == 0. {
            return Err("invalid paint radius or scale");
        }
        let r = if uniform { radius as f64 / x } else { radius as f64 };
        let r2 = (r * r) as f32;
        let limit = if matches!(s.tool, PaintTool::HeightRange { .. }) { 0.1 } else { (r2.sqrt() / 5.).min(0.05) };
        Ok(Self { stroke: s, end, center, dir, uniform, radius: r as f32, r2, limit: limit * limit })
    }
    fn height_overlap(&self, t: [V; 3]) -> bool {
        let PaintTool::HeightRange { z, height } = self.stroke.tool else { return false };
        let zs = t.map(|p| self.stroke.transform.transform_point_f32(p)[2]);
        !zs.iter().all(|&v| v < ((z as f64 - 1e-4) as f32))
            && !zs.iter().all(|&v| v > ((z + height) as f64 + 1e-4) as f32)
    }
    fn inside(&self, p: V, q: V) -> bool {
        if let PaintTool::HeightRange { z, height } = self.stroke.tool {
            let v = self.stroke.transform.transform_point_f32(p)[2];
            return v > z - 0.02 && v < z + height + 0.02;
        }
        let d = sub(self.center, q);
        let project = |v| sub(v, mul(self.dir, dot(v, self.dir)));
        let hit = match self.stroke.tool {
            PaintTool::Capsule3D { .. } => {
                let e = sub(self.end, q);
                let axis = sub(self.end, self.center);
                squared(d) < self.r2 || squared(e) < self.r2 || in_cylinder(d, e, axis, self.radius)
            }
            PaintTool::Capsule2D { .. } => {
                let axis = sub(self.end, self.center);
                let first = project(d);
                let second = project(sub(self.end, q));
                let n = cross(axis, self.dir);
                let offset = mul(unit(n), self.radius);
                squared(first) < self.r2
                    || squared(second) < self.r2
                    || (dot(first, project(axis)) <= 0.
                        && dot(second, project(axis)) >= 0.
                        && dot(sub(sub(self.center, offset), q), n) <= 0.
                        && dot(sub(add(self.center, offset), q), n) >= 0.)
            }
            PaintTool::Circle(_) => squared(project(d)) < self.r2,
            _ => squared(d) < self.r2,
        };
        hit && !self.stroke.clipped(p)
    }
    fn touches(&self, raw: [V; 3], [a, b, c]: [V; 3]) -> bool {
        if matches!(self.stroke.tool, PaintTool::HeightRange { .. }) {
            return self.height_overlap(raw);
        }
        let sign = |a, b, c, d| dot(cross(sub(b, a), sub(c, a)), sub(d, a)) > 0.;
        let pointer = |center| {
            let (p, q) = (add(center, self.dir), sub(center, self.dir));
            sign(p, a, b, c) != sign(q, a, b, c)
                && sign(p, q, a, b) == sign(p, q, b, c)
                && sign(p, q, a, b) == sign(p, q, c, a)
        };
        if pointer(self.center) || (self.end != self.center && pointer(self.end)) {
            return true;
        }
        edges([a, b, c]).into_iter().any(|(a, b)| {
            let sphere = |p| sphere_edge(a, b, p, self.radius);
            let circle = |p| {
                let s = unit(sub(b, a));
                let t = dot(sub(p, a), s);
                let v = sub(add(a, mul(s, t)), p);
                squared(v) - dot(v, self.dir).powi(2) < self.r2 && t >= 0. && t <= squared(sub(b, a)).sqrt()
            };
            match self.stroke.tool {
                PaintTool::Sphere(_) => sphere(self.center),
                PaintTool::Capsule3D { .. } => {
                    sphere(self.center) || sphere(self.end) || cylinder_edge(a, b, self.center, self.end, self.radius)
                }
                PaintTool::Capsule2D { .. } => {
                    circle(self.center)
                        || circle(self.end)
                        || rectangle_edge(a, b, self.center, self.end, self.dir, self.radius)
                }
                _ => circle(self.center),
            }
        })
    }
}
impl Selector {
    fn brush(&mut self, i: usize, b: &Brush, depth: usize) -> Result<bool, &'static str> {
        if depth > 64 {
            return Err("paint subdivision exceeds mesh precision");
        }
        let s = b.stroke;
        let raw = self.triangles[i].face.map(|v| self.vertices[v]);
        let t = if b.uniform { raw } else { raw.map(|v| s.transform.transform_point_f32(v)) };
        let n = (0..3).filter(|&j| b.inside(raw[j], t[j])).count();
        if n == 0 && !b.touches(raw, t) {
            return Ok(false);
        }
        if n == 3 {
            self.collapse(i, s.state);
            return Ok(true);
        }
        if let Some(old) = self.triangles[i].state {
            if old == s.state {
                return Ok(true);
            }
            let long: [bool; 3] = std::array::from_fn(|j| squared(sub(t[(j + 1) % 3], t[(j + 2) % 3])) > b.limit);
            let count = long.iter().filter(|&&x| x).count();
            if !s.split || count == 0 {
                if !s.split || s.partial {
                    self.collapse(i, s.state);
                }
                return Ok(true);
            }
            self.divide(i, count, long.iter().position(|&x| x == (count != 2)).unwrap());
        }
        for j in self.triangles[i].children.clone() {
            self.brush(j, b, depth + 1)?;
        }
        Ok(true)
    }

    // Split long edges at shared midpoints before linking opposite leaf edges.
    fn touching(&self) -> Vec<Vec<usize>> {
        let mut links = vec![vec![]; self.triangles.len()];
        let mut owner = HashMap::<(usize, usize), usize>::new();
        let mut stack = vec![];
        for (i, t) in self.triangles.iter().enumerate() {
            if t.state.is_none() {
                continue;
            }
            let [a, b, c] = t.face;
            stack.extend([(a, b), (b, c), (c, a)]);
            while let Some((a, b)) = stack.pop() {
                if let Some(&m) = self.edges.get(&(a.min(b), a.max(b))) {
                    stack.extend([(a, m), (m, b)]);
                } else if let Some(j) = owner.remove(&(b, a)) {
                    links[i].push(j);
                    links[j].push(i);
                } else {
                    owner.insert((a, b), i);
                }
            }
        }
        links
    }
    fn bucket(&mut self, s: PaintStroke, normals: &[V], angle: f32, propagate: bool) {
        let mut i = s.facet;
        let inside = |i: usize| contains(self.triangles[i].face.map(|v| self.vertices[v]), s.hit);
        while self.triangles[i].state.is_none() {
            let Some(j) = self.triangles[i].children.clone().find(|&j| inside(j)) else { return };
            i = j;
        }
        if !inside(i) {
            return;
        }
        if !propagate {
            self.collapse(i, s.state);
            return;
        }
        let old = self.triangles[i].state;
        let links = self.touching();
        let mut root: Vec<_> = (0..self.triangles.len()).collect();
        for (i, t) in self.triangles.iter().enumerate() {
            let r = root[i];
            root[t.children.clone()].fill(r);
        }
        let mut seen = vec![false; root.len()];
        let mut queue = VecDeque::from([i]);
        while let Some(i) = queue.pop_front() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            self.collapse(i, s.state);
            for &j in &links[i] {
                let t = &self.triangles[j];
                if t.state == old
                    && !t.face.iter().any(|&v| s.clipped(self.vertices[v]))
                    && (angle < 0. || angle_ok(normals[root[i]], normals[root[j]], angle))
                {
                    queue.push_back(j);
                }
            }
        }
    }
    // GLGizmoPainterBase.cpp TriangleSelectorPatch applies all patches simultaneously.
    fn gaps(&mut self, threshold: f32) {
        let links = self.touching();
        let mut seen = vec![false; links.len()];
        let mut changes = vec![];
        for start in 0..links.len() {
            let Some(state) = self.triangles[start].state else { continue };
            if seen[start] {
                continue;
            }
            let mut patch = vec![];
            let mut other = None::<u8>;
            let mut area = 0f64;
            let mut queue = VecDeque::from([start]);
            while let Some(i) = queue.pop_front() {
                if std::mem::replace(&mut seen[i], true) {
                    continue;
                }
                patch.push(i);
                let [a, b, c] = self.triangles[i].face.map(|v| self.vertices[v]);
                area += (squared(cross(sub(a, b), sub(a, c))).sqrt() / 2.) as f64;
                for &j in &links[i] {
                    let next = self.triangles[j].state.unwrap();
                    if next == state {
                        queue.push_back(j)
                    } else {
                        other = Some(other.map_or(next, |old| old.min(next)));
                    }
                }
            }
            if (area as f32) < threshold
                && let Some(new) = other
            {
                changes.push((patch, new));
            }
        }
        for (patch, state) in changes {
            for i in patch {
                self.collapse(i, state);
            }
        }
    }
}
