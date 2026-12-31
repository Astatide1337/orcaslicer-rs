//! Single-wire solids. Volumes are analytic. Curves are sampled only for display/printing.
use super::*;
use glam::{DVec2 as V, DVec3 as W};
use std::f64::consts::{PI, TAU};
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub volume: f64,
    /// OCCT face integral for reporting. Geometry operations retain the analytic volume.
    pub integrated_volume: Option<f64>,
}
struct Section {
    ring: Vec<V>,
    area: f64,
    centroid: V,
    polygon: Option<PolygonProfile>,
}
struct PolygonProfile {
    clockwise: bool,
    convex: bool,
}

impl PolygonProfile {
    fn blind_triangles(&self, ring: &[V], depth: f64) -> Result<Vec<[u32; 3]>> {
        let n = ring.len() as u32;
        let mut triangles = Vec::new();
        // OCCT traverses edges in sketch order and emits pairs
        // of vertices from the sketch plane to the end plane.
        // Keep lower and upper layers contiguous for later bores.
        let mut points: Vec<_> = ring.iter().map(|q| q.to_array()).collect();
        if self.clockwise {
            points.reverse();
        }
        let faces = orca_occt::prism(&points, depth.abs()).filter(|f| f.len() == 4 * points.len() - 4);
        if let Some(faces) = faces {
            for face in faces {
                triangles.push(face.map(|i| {
                    let v = (i / 2) as u32;
                    let index = if self.clockwise { n - 1 - v } else { v };
                    if (i % 2 == 1) != (depth < 0.) { index + n } else { index }
                }));
            }
        } else if !self.convex {
            return Err("Cannot triangulate concave sketch");
        }
        // A convex section can still use the fan if the OCCT mesh is unavailable.
        Ok(triangles)
    }
    // SketchEngine fuses two prisms. Visit the resulting faces in
    // breadth-first adjacency order, starting at the first upper wall.
    // The sketch caps disappear but the wall seam remains.
    fn fused_triangles(&self, ring: &[V], up: f64, down: f64) -> Result<Vec<[u32; 3]>> {
        let upper = self.blind_triangles(ring, up.abs())?;
        let lower = self.blind_triangles(ring, down.abs())?;
        if upper.is_empty() || lower.is_empty() {
            return Ok(Vec::new());
        }
        Ok(fused_walls(&[ring.len()], &upper, &lower, up))
    }
}

// Both halves share the sketch plane. Each contour has its own cycle of
// neighbouring walls, and all cycles meet the same cap on each side.
pub(super) fn fused_walls(lengths: &[usize], upper: &[[u32; 3]], lower: &[[u32; 3]], up: f64) -> Vec<[u32; 3]> {
    let n = lengths.iter().sum::<usize>();
    let mut adjacent = Vec::with_capacity(n);
    for &count in lengths {
        let start = adjacent.len();
        adjacent.extend((0..count).map(|i| (start + (i + count - 1) % count, start + (i + 1) % count)));
    }
    let mut queue = std::collections::VecDeque::from([(0, 0)]);
    let mut seen = vec![[false; 2]; n + 1];
    let mut out = Vec::with_capacity(6 * n - 4);
    while let Some((wall, side)) = queue.pop_front() {
        if std::mem::replace(&mut seen[wall][side], true) {
            continue;
        }
        let faces = if side == 0 { upper } else { lower };
        let part = if wall == n {
            queue.extend((0..n).map(|i| (i, side)));
            &faces[n + faces.len() / 2..]
        } else {
            queue.extend([(adjacent[wall].0, side), (adjacent[wall].1, side), (wall, 1 - side), (n, side)]);
            &faces[2 * wall..2 * wall + 2]
        };
        for face in part {
            let mut f = face.map(|index| {
                let i = index as usize;
                let layer = if i < n {
                    2
                } else if (side == 0) == (up > 0.) {
                    1
                } else {
                    0
                };
                (layer * n + i % n) as u32
            });
            if side == 1 {
                f.swap(1, 2);
            }
            out.push(f);
        }
    }
    out
}

/// The corners of the one loop that the lines make, in the order of the first
/// line. The solver leaves joints apart by rounding, so they meet within a hair.
fn chain(edges: &[&SketchEntity]) -> Option<Vec<V>> {
    if edges.iter().any(|e| e.kind != EntityType::Line) {
        return None;
    }
    let near = |a: V, b: V| a.distance(b) < 1e-6;
    let mut left: Vec<(V, V)> = edges.iter().skip(1).map(|e| (e.p0.into(), e.p1.into())).collect();
    let first = edges.first()?;
    let (start, mut end) = (V::from(first.p0), V::from(first.p1));
    let mut ring = vec![start];
    while !left.is_empty() {
        let k = left.iter().position(|&(a, b)| near(a, end) || near(b, end))?;
        let (a, b) = left.remove(k);
        ring.push(end);
        end = if near(a, end) { b } else { a };
    }
    near(start, end).then_some(ring)
}
impl Section {
    fn circle(center: V, r: f64) -> Result<Self> {
        if !center.is_finite() || !r.is_finite() || r <= 0. {
            return Err("Invalid circle");
        }
        let ring = (0..128).map(|i| center + r * V::from_angle(TAU * i as f64 / 128.)).collect();
        Ok(Self { ring, area: PI * r * r, centroid: center, polygon: None })
    }
    fn from(f: &Feature) -> Result<Self> {
        if !f.imported_regions.is_empty() || f.import_on_face {
            return Err("Imported regions need face construction");
        }
        let mut ring: Vec<V> = if !f.entities.is_empty() {
            let edges: Vec<_> = f.entities.iter().filter(|e| !e.construction).collect();
            if let [e] = edges.as_slice()
                && e.kind == EntityType::Circle
            {
                return Self::circle(e.center.into(), e.radius);
            }
            chain(&edges).ok_or("Expected one circle or an ordered closed line loop")?
        } else if !f.profile.points.is_empty() {
            f.profile.points.iter().copied().map(V::from).collect()
        } else if f.shape == SketchShape::Circle {
            return Self::circle(V::ZERO, f.radius);
        } else {
            let (x, y) = (f.width / 2., f.height / 2.);
            if x <= 0. || y <= 0. {
                return Err("Invalid rectangle dimensions");
            }
            vec![V::new(-x, -y), V::new(x, -y), V::new(x, y), V::new(-x, y)]
        };
        if ring.first() == ring.last() {
            ring.pop();
        }
        let n = ring.len();
        if !(3..=4096).contains(&n) || ring.iter().any(|p| !p.is_finite()) {
            return Err("Expected a finite polygon of 3 to 4096 points");
        }
        let mut area = 0.;
        let mut centroid = V::ZERO;
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let t = a.perp_dot(b);
            area += t;
            centroid += (a + b) * t;
        }
        if area.abs() < 1e-10 {
            return Err("Zero area sketch");
        }
        centroid /= 3. * area;
        if area < 0. {
            ring.reverse()
        }
        let convex = (0..n).all(|i| {
            let j = (i + 1) % n;
            let d = ring[j] - ring[i];
            ring.iter().enumerate().all(|(k, p)| k == i || k == j || d.perp_dot(*p - ring[i]) > 0.)
        });
        if !convex {
            // Reject overlapping, crossing and touching segments before
            // tessellation. A CAD pad needs a closed solid, unlike SVG.
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                if (b - a).perp_dot(ring[(i + 2) % n] - b) == 0. {
                    return Err("Degenerate sketch corner");
                }
                for j in i + 2..n {
                    if i == 0 && j == n - 1 {
                        continue;
                    }
                    let (c, d) = (ring[j], ring[(j + 1) % n]);
                    if a.max(b).cmplt(c.min(d)).any() || c.max(d).cmplt(a.min(b)).any() {
                        continue;
                    }
                    let separates = |a: V, b: V, c: V, d: V| (b - a).perp_dot(c - a) * (b - a).perp_dot(d - a) > 0.;
                    if !separates(a, b, c, d) && !separates(c, d, a, b) {
                        return Err("Self-intersecting sketch");
                    }
                }
            }
        }
        Ok(Self {
            ring,
            area: area.abs() / 2.,
            centroid,
            polygon: Some(PolygonProfile { clockwise: area < 0., convex }),
        })
    }
}
impl Body {
    pub(crate) fn build(sk: &Feature, op: &Feature) -> Result<Self> {
        if let Some(body) = prism::regions(sk, op)? {
            return Ok(body);
        }
        let p = Section::from(sk)?;
        if op.kind != CadFeatureType::Extrude && p.polygon.as_ref().is_some_and(|p| !p.convex) {
            return Err("Concave profiles require extrusion");
        }
        let plane = &sk.plane;
        let [origin, u, v, w] = [plane.origin, plane.x_axis, plane.y_axis, plane.normal].map(W::from);
        if ![origin, u, v, w].iter().all(|v| v.is_finite())
            || !u.is_normalized()
            || !v.is_normalized()
            || !w.is_normalized()
            || u.cross(v).distance(w).min(u.cross(v).distance(-w)) > 1e-9
        {
            return Err("Invalid sketch plane");
        }
        // SketchPlane::XZ has +Y normal but X cross Z is -Y.
        // Extrusion follows normal. Rotation follows the basis handedness.
        let normal = u.cross(v);
        let mut result = Self::default();
        let mut layer = |f: &dyn Fn(V) -> W| {
            result.vertices.extend(p.ring.iter().map(|&q| (origin + f(q)).to_array()));
        };
        let mut closed = false;
        let n = p.ring.len() as u32;
        if op.kind == CadFeatureType::Extrude {
            if op.taper_deg != 0. || op.extrude_src_face >= 0 {
                return Err("Taper and face extrusion require the solid kernel");
            }
            let d = op.distance;
            let (a, b) = match op.extrude_end {
                ExtrudeEnd::Blind => (0., if op.flip { -d } else { d }),
                ExtrudeEnd::Symmetric => (-d / 2., d / 2.),
                ExtrudeEnd::TwoSided if op.distance2.abs() < 1e-9 => (0., d.abs()),
                ExtrudeEnd::TwoSided if d.abs() < 1e-9 => (-op.distance2.abs(), 0.),
                ExtrudeEnd::TwoSided => (-op.distance2.abs(), d.abs()),
                ExtrudeEnd::ThroughAll => (-50000., 50000.),
                _ => return Err("Unsupported extrusion end condition"),
            };
            if !(a - b).is_finite() || (a - b).abs() < 1e-9 {
                return Err("Invalid extrusion distance");
            }
            for h in [a.min(b), a.max(b)] {
                layer(&|q| q.x * u + q.y * v + h * w)
            }
            result.volume = p.area * (b - a).abs();
            if let Some(polygon) = &p.polygon {
                if a == 0. || b == 0. {
                    result.triangles = polygon.blind_triangles(&p.ring, a + b)?;
                } else {
                    result.triangles = polygon.fused_triangles(&p.ring, b, a)?;
                    if !result.triangles.is_empty() {
                        layer(&|q| q.x * u + q.y * v);
                    }
                }
                if origin.z == 0. && u == W::X && v == W::Y && w == W::Z && !result.triangles.is_empty() {
                    result.integrated_volume = mass::pad(&result, &[p.ring.len()], polygon.clockwise, a, b);
                }
            }
        } else {
            if op.revolve_axis_entity >= 0 || !matches!(op.revolve_axis, 0 | 1) {
                return Err("Revolve requires the sketch X or Y axis");
            }
            let x = op.revolve_axis == 0;
            let radial = |q: V| if x { q.y } else { -q.x };
            let r = radial(p.centroid);
            let theta = op.revolve_angle.to_radians();
            if !theta.is_finite() || theta <= 0. || theta > TAU {
                return Err("Revolve requires an angle in (0, 360]");
            }
            if p.ring.iter().any(|&q| radial(q) * r <= 0.) {
                return Err("Revolve profile touches or crosses the axis");
            }
            closed = op.revolve_angle == 360.;
            let steps = (128. * theta / TAU).ceil() as usize;
            for i in 0..steps + usize::from(!closed) {
                let t = theta * i as f64 / steps as f64;
                let angle = if op.flip { -t } else { t };
                let (s, c) = angle.sin_cos();
                layer(&|q| {
                    if x {
                        u * q.x + v * (q.y * c) + normal * (q.y * s)
                    } else {
                        v * q.y + u * (q.x * c) - normal * (q.x * s)
                    }
                });
            }
            result.volume = p.area * r.abs() * theta;
        }
        if !result.volume.is_finite() || result.volume <= 0. || result.vertices.iter().flatten().any(|x| !x.is_finite())
        {
            return Err("Invalid solid");
        }
        let len = result.vertices.len() as u32;
        if result.triangles.is_empty() {
            for i in 0..if closed { len } else { len - n } {
                let j = if i % n == n - 1 { i + 1 - n } else { i + 1 };
                let (k, l) = ((i + n) % len, (j + n) % len);
                result.triangles.extend([[i, j, l], [i, l, k]]);
            }
            if !closed {
                let last = len - n;
                for i in 1..n - 1 {
                    result.triangles.extend([[0, i + 1, i], [last, last + i, last + i + 1]]);
                }
            }
        }
        if result.signed_mesh_volume() < 0. {
            for face in &mut result.triangles {
                face.swap(1, 2)
            }
        }
        Ok(result)
    }
    /// The reference mass integral when available, otherwise analytic volume.
    pub fn reported_volume(&self) -> f64 {
        self.integrated_volume.unwrap_or(self.volume)
    }
    pub fn signed_mesh_volume(&self) -> f64 {
        self.triangles
            .iter()
            .map(|tri| {
                let [a, b, c] = tri.map(|i| W::from(self.vertices[i as usize]));
                a.dot(b.cross(c)) / 6.
            })
            .sum()
    }
}
impl Feature {
    fn replaces_with_mirror(&self) -> bool {
        self.enabled
            && self.kind == CadFeatureType::Mirror
            && self.mode == BooleanMode::New
            && !self.mirror_keep_original
    }
    /// Whether this step appends a body rather than replacing one during recompute.
    pub fn adds_body(&self) -> bool {
        use CadFeatureType::*;
        self.enabled
            && match self.kind {
                Extrude | Revolve => self.mode == BooleanMode::New,
                Transform => self.xf_copy,
                Mirror => self.mirror_keep_original && self.mode == BooleanMode::New,
                Import => true,
                _ => false,
            }
    }
}

impl Document {
    /// Feature indices in body order. A replacing mirror removes the target
    /// and appends a new body, unlike an in-place transform.
    pub fn body_features(&self) -> Vec<usize> {
        self.makers(self.recipe.features.len())
    }

    /// How many bodies there are before a step.
    pub fn bodies_before(&self, step: usize) -> usize {
        self.makers(step).len()
    }

    fn makers(&self, end: usize) -> Vec<usize> {
        let mut makers = Vec::new();
        for (i, f) in self.recipe.features.iter().take(end).enumerate() {
            if f.adds_body() {
                makers.push(i);
            } else if f.enabled && f.kind == CadFeatureType::Cut && f.cut_keep_upper && f.cut_keep_lower {
                // The second piece stands after the one that was cut.
                let target = usize::try_from(f.target_body).unwrap_or(makers.len().saturating_sub(1));
                makers.insert((target + 1).min(makers.len()), i);
            } else if f.enabled && f.kind == CadFeatureType::Boolean && !f.bool_keep_tool {
                if let Some(tool) = usize::try_from(f.bool_tool_body).ok().filter(|&t| t < makers.len()) {
                    makers.remove(tool);
                }
            } else if f.replaces_with_mirror() {
                let target = if f.target_body < 0 { makers.len().saturating_sub(1) } else { f.target_body as usize };
                if target < makers.len() {
                    makers.remove(target);
                    makers.push(i);
                }
            }
        }
        makers
    }
    pub fn recompute(&self) -> Result<Vec<Body>> {
        let mut bodies: Vec<Body> = Vec::new();
        let features = self.recipe.evaluated()?;
        for (i, f) in features.iter().enumerate() {
            if !f.enabled {
                continue;
            }
            match f.kind {
                CadFeatureType::Sketch => continue,
                CadFeatureType::Boolean => crate::combine::apply(&mut bodies, f)?,
                CadFeatureType::Cut => crate::combine::split(&mut bodies, f)?,
                CadFeatureType::Import => bodies.push(crate::Import::read(&f.brep)?.body),
                CadFeatureType::Extrude if f.extrude_src_face >= 0 => {
                    let index = if f.target_body < 0 {
                        bodies.len().checked_sub(1).ok_or("Feature needs a body")?
                    } else {
                        f.target_body as usize
                    };
                    let next = bodies.get(index).ok_or("Invalid body index")?.push_pull(f)?;
                    if f.mode == BooleanMode::New {
                        bodies.push(next);
                    } else {
                        bodies[index] = next;
                    }
                }
                CadFeatureType::Extrude | CadFeatureType::Revolve => {
                    let mut sk = if f.sketch_ref < 0 && (!f.entities.is_empty() || !f.profile.points.is_empty()) {
                        let mut s = f.clone();
                        s.kind = CadFeatureType::Sketch;
                        s
                    } else {
                        features[..i]
                            .get(f.sketch_ref as usize)
                            .filter(|s| s.enabled && s.kind == CadFeatureType::Sketch)
                            .ok_or("Missing active source sketch")?
                            .clone()
                    };
                    sk.solve_sketch()?;
                    let built = Body::build(&sk, f)?;
                    if f.mode == BooleanMode::New {
                        bodies.push(built);
                    } else {
                        let index = usize::try_from(f.target_body).ok().or_else(|| bodies.len().checked_sub(1));
                        let target = index.and_then(|i| bodies.get_mut(i)).ok_or("Feature needs a body")?;
                        *target = crate::combine::combine(target, &built, f.mode)?;
                    }
                }
                CadFeatureType::Fillet
                | CadFeatureType::Chamfer
                | CadFeatureType::Hole
                | CadFeatureType::Transform
                | CadFeatureType::Pattern
                | CadFeatureType::Mirror => {
                    use CadFeatureType::*;
                    let index = if f.target_body < 0 {
                        bodies.len().checked_sub(1).ok_or("Feature needs a body")?
                    } else {
                        f.target_body as usize
                    };
                    let source = bodies.get(index).ok_or("Invalid body index")?;
                    let next = match f.kind {
                        Fillet | Chamfer => source.dress(f)?,
                        Hole => source.bore(f)?,
                        Pattern => source.patterned(f)?,
                        Mirror if f.mode != BooleanMode::New => return Err("Mirror boolean requires the solid kernel"),
                        _ => source.moved(f)?,
                    };
                    if f.replaces_with_mirror() {
                        bodies.remove(index);
                        bodies.push(next);
                    } else if f.adds_body() {
                        bodies.push(next);
                    } else {
                        bodies[index] = next;
                    }
                }
                _ => return Err("Unsupported CAD operation"),
            }
        }
        Ok(bodies)
    }
}
