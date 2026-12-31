//! Planar caps and constant-section solids. The original BRepMesh linear
//! deflection is .003 mm, with half that budget on a circular boundary.
use super::*;
mod row;
use glam::{DVec2 as V, DVec3 as W};
use orca_geometry::{Point, Polygon, triangulation};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
fn steps(radius: f64, sweep: f64) -> usize {
    (sweep / (2. * (1. - 0.0015 / radius).clamp(-1., 1.).acos()).min(0.25)).ceil().clamp(1., 4096.) as usize
}
pub(crate) fn cylinder(c: V, r: f64) -> Vec<V> {
    let n = steps(r, TAU);
    (0..n).map(|i| c + r * V::from_angle(TAU * i as f64 / n as f64)).collect()
}
fn area(r: &[V]) -> f64 {
    r.iter().zip(r.iter().cycle().skip(1)).map(|(&a, &b)| a.perp_dot(b)).sum::<f64>() * 0.5
}
pub(crate) fn prism(mut rings: Vec<Vec<V>>, lo: f64, hi: f64, volume: f64) -> Result<Body> {
    if !(volume > 0. && volume.is_finite() && hi > lo && lo.is_finite() && hi.is_finite()) {
        return Err("Invalid prism dimensions");
    }
    let mut points = Vec::new();
    let mut contours = Vec::new();
    let mut edges = Vec::new();
    for (i, ring) in rings.iter_mut().enumerate() {
        if ring.len() < 3 || ring.iter().any(|p| !p.is_finite() || p.abs().max_element() > 1e6) {
            return Err("Invalid boundary");
        }
        if (area(ring) < 0.) != (i != 0) {
            ring.reverse();
        }
        let base = points.len() as u32;
        let mut poly = vec![];
        for (j, &q) in ring.iter().enumerate() {
            points.push(q);
            poly.push(Point::new((q.x * 1e6).round() as i64, (q.y * 1e6).round() as i64));
            edges.push((base + j as u32, base + ((j + 1) % ring.len()) as u32));
        }
        contours.push(Polygon::new(poly));
    }
    let n = points.len() as u32;
    let mut body = Body { volume, ..Default::default() };
    for z in [lo, hi] {
        body.vertices.extend(points.iter().map(|p| [p.x, p.y, z]));
    }
    let faces = triangulation::triangulate_polygons(&contours);
    if faces.len() + 4 != points.len() + rings.len() * 2 {
        return Err("Invalid or intersecting profile");
    }
    for face in faces {
        let [a, b, c] = face.map(|i| i as u32);
        body.triangles.extend([[c, b, a], [a + n, b + n, c + n]]);
    }
    for (a, b) in edges {
        body.triangles.extend([[a, b, b + n], [a, b + n, a + n]]);
    }
    Ok(body)
}
// OCCT Precision::Confusion(). A smaller gap may be joined during fusion.
const CONFUSION: f64 = 1e-7;

// Search for a separating plane using Gilbert's distance iteration on the
// Minkowski difference. Only a strict gap certifies disjoint copies. Failure
// to find one leaves the pair on the solid-fusion path.
fn separated(a: &[[f64; 3]], b: &[[f64; 3]], triangles: &[[u32; 3]]) -> bool {
    let support = |points: &[[f64; 3]], axis: W| {
        let mut best = W::from(points[0]);
        let mut distance = best.dot(axis);
        for &p in &points[1..] {
            let value = W::from(p).dot(axis);
            if value > distance {
                best = W::from(p);
                distance = value;
            }
        }
        best
    };
    let mut nearest = W::from(a[0]) - W::from(b[0]);
    // Thin parallel walls can converge very slowly. Check candidate face
    // normals directly, bounding the extra scans on finely tessellated parts.
    for points in [a, b] {
        for &face in triangles.iter().take(16) {
            let [p, q, r] = face.map(|i| W::from(points[i as usize]));
            let mut normal = (q - p).cross(r - p);
            if normal.dot(nearest) < 0. {
                normal = -normal;
            }
            let gap = support(a, -normal) - support(b, normal);
            if normal.dot(gap) > CONFUSION * normal.length() {
                return true;
            }
        }
    }
    for _ in 0..32 {
        let target = support(a, -nearest) - support(b, nearest);
        if nearest.dot(target) > CONFUSION * nearest.length() {
            return true;
        }
        let delta = target - nearest;
        if delta.length_squared() == 0. || nearest == W::ZERO {
            return false;
        }
        nearest += delta * (-nearest.dot(delta) / delta.length_squared()).clamp(0., 1.);
    }
    false
}

impl Body {
    pub fn bounds(&self) -> [[f64; 3]; 2] {
        let mut min = W::splat(f64::INFINITY);
        let mut max = -min;
        for &p in &self.vertices {
            min = min.min(p.into());
            max = max.max(p.into());
        }
        [min.to_array(), max.to_array()]
    }
    // Fused upright pads have an additional row of seam vertices after
    // the two end rings. Subsequent features use only the end rings.
    fn end_rings(&self) -> &[[f64; 3]] {
        let n = self.vertices.len() / 3;
        if n >= 3
            && n * 3 == self.vertices.len()
            && (0..n).all(|i| {
                let [a, b, c] = [i, i + n, i + 2 * n].map(|j| self.vertices[j]);
                a[..2] == b[..2] && a[..2] == c[..2] && a[2] < c[2] && c[2] < b[2]
            })
        {
            &self.vertices[..2 * n]
        } else {
            &self.vertices
        }
    }
    /// The corners of an upright prism: the bottom and the top of each upright edge.
    pub(crate) fn corners(&self) -> Vec<[[f64; 3]; 2]> {
        let ring = self.end_rings();
        let n = ring.len() / 2;
        let upright = |i: usize| ring[i][..2] == ring[n + i][..2] && ring[i][2] != ring[n + i][2];
        if n < 3 || !ring.len().is_multiple_of(2) || !(0..n).all(upright) {
            return vec![];
        }
        // One outline and nothing else: a bore ends at another height, and one that goes
        // through takes four triangles more than its corners alone would.
        let level = (0..n).all(|i| ring[i][2] == ring[0][2] && ring[n + i][2] == ring[n][2]);
        let walls = if ring.len() == self.vertices.len() { 2 * n } else { 4 * n };
        if !level || self.triangles.len() != 2 * (n - 2) + walls {
            return vec![];
        }
        (0..n).map(|i| [ring[i], ring[n + i]]).collect()
    }
    /// A rounding or a bevel on some of the upright edges of a prism.
    fn dress_corners(&self, f: &Feature, ids: &[i32]) -> Result<Self> {
        let corners = self.corners();
        let n = corners.len();
        let picked: Vec<bool> = (0..n).map(|k| ids.contains(&(topology::upright_id(k) as i32))).collect();
        if n == 0 || picked.iter().filter(|&&p| p).count() != ids.len() {
            return Err("Only the upright edges of an extrusion can be dressed");
        }
        let [[_, _, lo], [_, _, hi]] = self.bounds();
        let r = f.dressup_size;
        if !r.is_finite() || r <= 0.001 {
            return Err("Corner radius exceeds rectangle");
        }
        let at: Vec<V> = corners.iter().map(|c| V::new(c[0][0], c[0][1])).collect();
        let turn = (0..n).map(|i| at[i].perp_dot(at[(i + 1) % n])).sum::<f64>().signum();
        let mut ring = Vec::new();
        let mut loss = 0.;
        // What each corner takes from its two sides.
        let mut cut = vec![0.; n];
        for i in 0..n {
            if !picked[i] {
                ring.push(at[i]);
                continue;
            }
            let (back, ahead) = (at[(i + n - 1) % n] - at[i], at[(i + 1) % n] - at[i]);
            let angle = back.normalize().dot(ahead.normalize()).clamp(-1., 1.).acos();
            // How far from the corner the rounding or the bevel starts.
            let d = if f.kind == CadFeatureType::Fillet { r / (angle / 2.).tan() } else { r };
            cut[i] = d;
            let (from, to) = (at[i] + back.normalize() * d, at[i] + ahead.normalize() * d);
            let convex = (-back).perp_dot(ahead) * turn > 0.;
            let sign = if convex { 1. } else { -1. };
            if f.kind == CadFeatureType::Fillet {
                let center = at[i] + (back.normalize() + ahead.normalize()).normalize() * (r / (angle / 2.).sin());
                let start = (from - center).to_angle();
                let sweep = (from - center).angle_to(to - center);
                let count = steps(r, sweep.abs());
                ring.extend((0..=count).map(|k| center + r * V::from_angle(start + sweep * k as f64 / count as f64)));
                loss += sign * (r * d - r * r * (PI - angle) / 2.);
            } else {
                ring.extend([from, to]);
                loss += sign * d * d * angle.sin() / 2.;
            }
        }
        if (0..n).any(|i| cut[i] + cut[(i + 1) % n] >= at[i].distance(at[(i + 1) % n])) {
            return Err("Corner radius exceeds rectangle");
        }
        prism(vec![ring], lo, hi, self.volume - loss * (hi - lo))
    }
    pub(crate) fn dress(&self, f: &Feature) -> Result<Self> {
        let mut ids = f.dressup_edges.clone();
        ids.sort_unstable();
        let all =
            f.kind == CadFeatureType::Fillet && ids.is_empty() && f.dressup_edge < 0 && f.face_group == FaceGroup::All;
        if ids.is_empty() && f.dressup_edge >= 0 {
            ids.push(f.dressup_edge);
        }
        if !all && !ids.is_empty() && (ids != [0, 1, 4, 7] || self.end_rings().len() != 8) {
            return self.dress_corners(f, &ids);
        }
        if (!all && ids != [0, 1, 4, 7]) || self.end_rings().len() != 8 {
            return Err("Pick all four vertical edges of a rectangular extrusion");
        }
        let [[x, y, lo], [u, v, hi]] = self.bounds();
        for p in self.end_rings() {
            if ![x, u].contains(&p[0]) || ![y, v].contains(&p[1]) || ![lo, hi].contains(&p[2]) {
                return Err("Expected an axis-aligned box");
            }
        }
        let r = f.dressup_size;
        if !r.is_finite() || r <= 0.001 || r * 2. >= (u - x).min(v - y) {
            return Err("Corner radius exceeds rectangle");
        }
        if all {
            return rounded_box(self.bounds(), r);
        }
        let rounded = f.kind == CadFeatureType::Fillet;
        let count = if rounded { steps(r, FRAC_PI_2) } else { 1 };
        let mut ring = Vec::new();
        for (k, center) in [[u - r, v - r], [x + r, v - r], [x + r, y + r], [u - r, y + r]].into_iter().enumerate() {
            for i in 0..=count {
                ring.push(V::from(center) + r * V::from_angle(FRAC_PI_2 * (k as f64 + i as f64 / count as f64)))
            }
        }
        let loss = if rounded { 4. - PI } else { 2. };
        prism(vec![ring], lo, hi, self.volume - loss * r * r * (hi - lo))
    }
    pub(crate) fn bore(&self, f: &Feature) -> Result<Self> {
        let [[_, _, lo], [_, _, hi]] = self.bounds();
        if ((!f.hole_through || f.hole_style != 0) && f.plane.origin[2] != lo)
            || f.plane.normal != [0., 0., 1.]
            || lo < f.plane.origin[2] - 50000.
            || hi > f.plane.origin[2] + 50000.
        {
            return Err("Expected hole normal to XY, entering at the base");
        }
        let n = self.end_rings().len() / 2;
        let mut ring = Vec::new();
        for i in 0..n {
            let [x, y, z] = self.vertices[i];
            let b = self.vertices[n + i];
            if [x, y] != [b[0], b[1]] || z != lo || b[2] != hi {
                return Err("Expected an upright extrusion");
            }
            ring.push(V::new(x, y));
        }
        let center =
            (W::from(f.plane.origin) + W::from(f.plane.x_axis) * f.hole_x + W::from(f.plane.y_axis) * f.hole_y)
                .truncate();
        let r = f.hole_diameter / 2.;
        if r <= 0. || !r.is_finite() || !center.is_finite() {
            return Err("Invalid hole dimensions");
        }
        let depth = if f.hole_through { hi - lo } else { f.hole_depth.min(hi - lo) };
        let (entry, h) = match f.hole_style {
            0 => (r, 0.),
            1 => (f.hole_cbore_diameter / 2., f.hole_cbore_depth),
            2 => {
                let entry = f.hole_csink_diameter / 2.;
                (entry, (entry - r) / (f.hole_csink_angle.to_radians() / 2.).tan())
            }
            _ => return Err("Invalid hole style"),
        };
        if !(depth > 0. && entry >= r && entry.is_finite() && h >= 0. && h < depth)
            || (f.hole_style != 0 && (h == 0. || entry == r))
        {
            return Err("Invalid hole depth or seat");
        }
        for i in 0..n {
            let a = ring[i];
            let d = ring[(i + 1) % n] - a;
            if d.perp_dot(center - a) <= entry * d.length() {
                return Err("Hole crosses the outside boundary or another bore");
            }
        }
        let seat = if f.hole_style == 2 { (entry * entry + entry * r + r * r) / 3. } else { entry * entry };
        let volume = self.volume - PI * (r * r * (depth - h) + seat * h);
        let rim = cylinder(center, entry);
        let m = rim.len() as u32;
        let outside = n as u32;
        let mut body = prism(vec![ring, rim], lo, hi, volume)?;
        if f.hole_style == 0 && depth == hi - lo {
            return Ok(body);
        }
        // Reuse both caps and outer wall. Replace the cylindrical wall with
        // consecutive rings including the flat shoulder of a counterbore.
        body.triangles.truncate(body.triangles.len() - 2 * m as usize);
        let top = outside * 2 + m;
        let mut last = outside;
        let mut layers = vec![];
        if f.hole_style == 1 {
            layers.push((entry, h))
        }
        if f.hole_style != 0 {
            layers.push((r, h))
        }
        layers.push((r, depth));
        for (radius, z) in layers {
            let end = z == depth;
            let base = if end { top } else { body.vertices.len() as u32 };
            for i in 0..m {
                let [x, y, _] = body.vertices[(outside + i) as usize];
                let p = center + (V::new(x, y) - center) * (radius / entry);
                let v = [p.x, p.y, lo + z];
                if end {
                    body.vertices[(base + i) as usize] = v
                } else {
                    body.vertices.push(v)
                }
                let j = (i + 1) % m;
                body.triangles.extend([[last + i, last + j, base + j], [last + i, base + j, base + i]]);
            }
            last = base;
        }
        if depth < hi - lo {
            body.triangles.retain(|t| !t.iter().all(|&i| i >= outside + m && i < top + m));
            for i in 1..outside - 1 {
                body.triangles.push([outside + m, outside + m + i, outside + m + i + 1]);
            }
            for i in 1..m - 1 {
                body.triangles.push([top, top + i, top + i + 1]);
            }
        }
        Ok(body)
    }
    pub(crate) fn patterned(&self, f: &Feature) -> Result<Self> {
        let count = f.pattern_count.max(1) as usize;
        if self.vertices.is_empty() || count > 4096 || self.vertices.len().saturating_mul(count) > 4_000_000 {
            return Err("Pattern exceeds mesh limit");
        }
        if f.pattern_curve_sketch >= 0 {
            return Err("Curve pattern requires a path");
        }
        let mut body = self.clone();
        body.integrated_volume = None;
        let mut bounds = vec![self.bounds()];
        let divisor =
            if f.pattern_inclusive && (f.pattern_angle.abs() - 360.).abs() >= 1e-9 { count - 1 } else { count };
        let axis = if f.pattern_dir == 1 { f.plane.y_axis } else { f.plane.x_axis };
        if !f.pattern_circular
            && let Some(row) = row::fuse(self, axis.map(|a| a * f.pattern_spacing), count)
        {
            return Ok(row);
        }
        for i in 1..count {
            let mut op = Feature { kind: CadFeatureType::Transform, ..Default::default() };
            if f.pattern_circular {
                op.xf_pivot = f.plane.origin;
                op.xf_axis = f.plane.normal;
            } else {
                op.xf_translate = axis.map(|a| a * f.pattern_spacing * i as f64);
            }
            let step = (f.pattern_angle * PI / 180.) / divisor as f64;
            let copy = self.rigid_move(&op, if f.pattern_circular { step * i as f64 } else { 0. })?;
            let [min, max] = copy.bounds();
            if bounds.iter().zip(body.vertices.chunks_exact(self.vertices.len())).any(|([a, b], previous)| {
                (0..3).all(|j| min[j] - b[j] <= CONFUSION && a[j] - max[j] <= CONFUSION)
                    && !separated(previous, &copy.vertices, &self.triangles)
            }) {
                return Err("Overlapping pattern requires solid fusion");
            }
            bounds.push([min, max]);
            let base = body.vertices.len() as u32;
            body.vertices.extend(copy.vertices);
            body.triangles.extend(copy.triangles.into_iter().map(|t| t.map(|i| i + base)));
            body.volume += copy.volume;
        }
        Ok(body)
    }
    pub(crate) fn moved(&self, f: &Feature) -> Result<Self> {
        let angle = if f.xf_angle_deg.abs() > 1e-12 { f.xf_angle_deg * PI / 180. } else { 0. };
        self.rigid_move(f, angle)
    }
    fn rigid_move(&self, f: &Feature, angle: f64) -> Result<Self> {
        let mut result = self.clone();
        result.integrated_volume = None;
        let mirror = f.kind == CadFeatureType::Mirror;
        let rotate = !mirror && angle != 0.;
        let origin = W::from(if mirror { f.plane.origin } else { f.xf_pivot });
        let axis = W::from(if mirror { f.plane.normal } else { f.xf_axis });
        if (mirror || rotate) && axis.length() < 1e-9 {
            return Err(if mirror { "Degenerate axis" } else { "transform: rotation axis is degenerate" });
        }
        let direction = axis.normalize_or_zero();
        // gp_Dir normalizes once, then gp_Mat::SetRotation normalizes again.
        // gp_Trsf builds the translation column before transforming points.
        let rotation = if rotate {
            let unit = axis / axis.length();
            let [x, y, z] = (unit / unit.length()).to_array();
            let (s, c) = angle.sin_cos();
            let k = 1. - c;
            [
                W::new(1. - k * (y * y + z * z), k * (x * y) - s * z, k * (x * z) + s * y),
                W::new(k * (x * y) + s * z, 1. - k * (x * x + z * z), k * (y * z) - s * x),
                W::new(k * (x * z) - s * y, k * (y * z) + s * x, 1. - k * (x * x + y * y)),
            ]
        } else {
            [W::X, W::Y, W::Z]
        };
        let apply = |v: W| W::from(rotation.map(|row| row.dot(v)));
        let mut offset = W::from(f.xf_translate);
        if rotate {
            offset += apply(-origin) + origin;
        }
        for p in &mut result.vertices {
            let point = W::from(*p);
            let moved = if mirror {
                let q = point - origin;
                origin + (q - 2. * q.dot(direction) * direction)
            } else {
                apply(point) + offset
            };
            if !moved.is_finite() {
                return Err("Invalid transform");
            }
            *p = moved.to_array();
        }
        if mirror {
            for t in &mut result.triangles {
                t.swap(0, 1)
            }
        }
        Ok(result)
    }
}
/// How far apart the solver may leave two ends that meet.
const JOINT: f64 = 1e-6;

/// The lines and arcs of one loop in the order they follow each other, all running the same way.
fn end_to_end(edges: &[&SketchEntity]) -> Option<Vec<SketchEntity>> {
    let near = |a: [f64; 2], b: [f64; 2]| V::from(a).distance(b.into()) < JOINT;
    let mut left = edges.to_vec();
    let mut chain = vec![left.remove(0).clone()];
    while !left.is_empty() {
        let end = chain.last()?.p1;
        let found = left.iter().position(|e| near(e.p0, end)).or_else(|| left.iter().position(|e| near(e.p1, end)))?;
        let mut next = left.remove(found).clone();
        if !near(next.p0, end) {
            std::mem::swap(&mut next.p0, &mut next.p1);
            std::mem::swap(&mut next.start_angle, &mut next.end_angle);
        }
        chain.push(next);
    }
    near(chain.last()?.p1, chain[0].p0).then_some(chain)
}

pub(crate) fn regions(sk: &Feature, f: &Feature) -> Result<Option<Body>> {
    let circles: Vec<_> = sk.entities.iter().filter(|e| !e.construction && e.kind == EntityType::Circle).collect();
    if sk.imported_regions.is_empty()
        && !sk.entities.iter().any(|e| !e.construction && e.kind == EntityType::Arc)
        && (circles.is_empty() || sk.entities.iter().filter(|e| !e.construction).count() == 1)
    {
        return Ok(None);
    }
    if f.kind != CadFeatureType::Extrude
        || (sk.imported_regions.is_empty() && (f.extrude_end != ExtrudeEnd::Blind || f.taper_deg != 0.))
        || f.extrude_src_face >= 0
        || sk.import_on_face
    {
        return Err("Only blind planar region extrusion is supported");
    }
    let depth = if f.flip { -f.distance } else { f.distance };
    let (lo, hi) = (depth.min(0.), depth.max(0.));
    let mut out = Body::default();
    if sk.imported_regions.is_empty() {
        let lines: Vec<_> = sk.entities.iter().filter(|e| !e.construction && e.kind != EntityType::Circle).collect();
        if lines.len() < 2 {
            return Err("disjoint regions require a closed outer polygon");
        }
        let lines = end_to_end(&lines).ok_or("Outer loop must be closed")?;
        let mut outer = Vec::new();
        let mut exact = 0.;
        for line in &lines {
            let a = V::from(line.p0);
            let b = V::from(line.p1);
            exact += 0.5 * a.perp_dot(b);
            outer.push(a);
            match line.kind {
                EntityType::Line => {}
                EntityType::Arc => {
                    let sweep = line.end_angle - line.start_angle;
                    let r = line.radius;
                    let at = |t: f64| V::from(line.center) + r * V::from_angle(line.start_angle + sweep * t);
                    if !(sweep.abs() <= TAU && r > 0. && a.distance(at(0.)) < JOINT && b.distance(at(1.)) < JOINT) {
                        return Err("Invalid circular arc");
                    }
                    let n = steps(r, sweep.abs()).max(2);
                    outer.extend((1..n).map(|j| at(j as f64 / n as f64)));
                    exact += 0.5 * r * r * (sweep - sweep.sin());
                }
                _ => return Err("Expected an ordered line and arc loop"),
            }
        }
        if area(&outer) < 0. {
            outer.reverse()
        }
        let mut section_area = exact.abs();
        let mut holes = Vec::new();
        for (i, c) in circles.iter().enumerate() {
            let center = V::from(c.center);
            let r = c.radius;
            if !r.is_finite() || r <= 0. || !center.is_finite() {
                return Err("Invalid bore");
            }
            for j in 0..outer.len() {
                let d = outer[(j + 1) % outer.len()] - outer[j];
                if d.perp_dot(center - outer[j]) <= r * d.length() {
                    return Err("Circular region is outside the profile");
                }
            }
            if circles[..i].iter().any(|other| center.distance(other.center.into()) <= r + other.radius) {
                return Err("Overlapping holes");
            }
            section_area -= PI * r * r;
            holes.push(cylinder(center, r));
        }
        holes.insert(0, outer);
        out = prism(holes, lo, hi, section_area * depth.abs())?;
    } else {
        let regions = import::transform(&sk.imported_regions, sk.import_offset, [sk.import_scale_x, sk.import_scale_y]);
        let single = regions.len() == 1 && sk.plane == SketchPlane::default();
        for region in regions {
            let mut contours = region.into_iter().map(art_contour);
            let Some(Some(outer)) = contours.next() else { continue };
            let rings: Vec<_> = std::iter::once(outer).chain(contours.flatten()).collect();
            let outer = &rings[0];
            let a = area(outer).abs() - rings[1..].iter().map(|r| area(r).abs()).sum::<f64>();
            let part = if rings.len() == 1
                && a == 0.
                && outer.iter().all(|&p| (outer[1] - outer[0]).perp_dot(p - outer[0]) == 0.)
            {
                // A blind sweep of a collinear wire keeps its walls. The
                // two-half fuse fails for this region only (SketchEngine).
                if matches!(f.extrude_end, ExtrudeEnd::Symmetric | ExtrudeEnd::TwoSided | ExtrudeEnd::ThroughAll) {
                    continue;
                }
                art_walls(outer, depth)?
            } else {
                art_prism(rings, a, depth, f.extrude_end)?
            };
            if single {
                out.integrated_volume = part.integrated_volume;
            }
            let offset = out.vertices.len() as u32;
            out.vertices.extend(part.vertices);
            out.triangles.extend(part.triangles.into_iter().map(|t| t.map(|i| i + offset)));
            out.volume += part.volume;
        }
        if out.triangles.is_empty() {
            return Err("imported regions produced no extrudable geometry");
        }
    }
    let [o, u, v, w] = [sk.plane.origin, sk.plane.x_axis, sk.plane.y_axis, sk.plane.normal].map(W::from);
    if !o.is_finite()
        || !u.is_normalized()
        || !v.is_normalized()
        || !w.is_normalized()
        || u.cross(v).dot(w).abs() < 1. - 1e-10
    {
        return Err("Invalid sketch plane");
    }
    for p in &mut out.vertices {
        *p = (o + p[0] * u + p[1] * v + p[2] * w).to_array()
    }
    if u.cross(v).dot(w) < 0. {
        for face in &mut out.triangles {
            face.swap(0, 1)
        }
    }
    Ok(Some(out))
}

// SketchEngine removes consecutive and closing duplicates after placement.
fn art_contour(points: Vec<[f64; 2]>) -> Option<Vec<V>> {
    const JOIN_SQUARED: f64 = 1e-3 * 1e-3;
    let mut ring: Vec<_> = points.into_iter().map(V::from).collect();
    ring.dedup_by(|a, b| a.distance_squared(*b) <= JOIN_SQUARED);
    while ring.len() > 1 && ring[0].distance_squared(*ring.last()?) <= JOIN_SQUARED {
        ring.pop();
    }
    (ring.len() >= 3).then_some(ring)
}

fn art_walls(outer: &[V], depth: f64) -> Result<Body> {
    let points: Vec<_> = outer.iter().map(|p| p.to_array()).collect();
    let walls = orca_occt::sketch_prism(&points, &[points.len()], depth.abs(), &[false])
        .filter(|faces| faces.len() == 2 * points.len() && depth.abs() >= 1e-9)
        .ok_or("Invalid sketch wall")?;
    let vertices = points.into_iter().flat_map(|[x, y]| [[x, y, 0.], [x, y, depth]]).collect();
    let triangles = walls
        .into_iter()
        .map(|mut face| {
            if depth < 0. {
                face.swap(1, 2);
            }
            face.map(|i| i as u32)
        })
        .collect();
    Ok(Body { vertices, triangles, volume: 0., integrated_volume: None })
}

// CadDocument uses make_extrude_regions for text and SVG. Two-sided
// means symmetric here, even when the second distance is different.
fn art_prism(rings: Vec<Vec<V>>, section: f64, depth: f64, end: ExtrudeEnd) -> Result<Body> {
    let half = match end {
        ExtrudeEnd::ThroughAll => 50000.,
        ExtrudeEnd::Symmetric | ExtrudeEnd::TwoSided => depth / 2.,
        _ => depth,
    };
    let split = matches!(end, ExtrudeEnd::ThroughAll | ExtrudeEnd::Symmetric | ExtrudeEnd::TwoSided);
    let base = if split { -half } else { 0. };
    let (lo, hi) = (base.min(half), base.max(half));
    if hi - lo < 1e-9 {
        return Err("Invalid extrusion distance");
    }
    let lengths: Vec<_> = rings.iter().map(Vec::len).collect();
    let reversed: Vec<_> = rings.iter().enumerate().map(|(i, r)| (area(r) < 0.) != (i != 0)).collect();
    let mut body = prism(rings, lo, hi, section * (hi - lo))?;
    let n = body.vertices.len() / 2;
    let points: Vec<_> = body.vertices[..n].iter().map(|p| [p[0], p[1]]).collect();
    let mut faces = orca_occt::sketch_prism(&points, &lengths, half.abs(), &reversed)
        .filter(|faces| faces.len() == body.triangles.len())
        .map(|faces| faces.into_iter().map(|face| face.map(|i| (i / 2 + i % 2 * n) as u32)).collect::<Vec<_>>());
    // ShapeFix_Face reverses wire traversal, but leaves the underlying
    // edges intact. The wall diagonal follows that original edge direction.
    if let Some(faces) = &mut faces {
        let mut start = 0;
        for (wire, &count) in lengths.iter().enumerate() {
            if reversed[wire] {
                let walls = &mut faces[2 * start..2 * (start + count)];
                for (j, pair) in walls.chunks_exact_mut(2).enumerate() {
                    let a = start + j;
                    let b = start + (j + 1) % count;
                    for face in pair {
                        *face = face.map(|id| {
                            let index = id as usize;
                            let other = if index % n == a { b } else { a };
                            (index / n * n + other) as u32
                        });
                        face.swap(1, 2);
                    }
                }
                walls.rotate_right(2);
                if wire == 0 {
                    for pair in walls.chunks_exact_mut(2) {
                        pair.swap(0, 1);
                    }
                    walls.reverse();
                }
            }
            start += count;
        }
    }
    let has_faces = faces.is_some();
    if split {
        let faces = faces.ok_or("Cannot triangulate imported region")?;
        body.triangles = super::solid::fused_walls(&lengths, &faces, &faces, half);
        body.vertices.extend(points.iter().map(|p| [p[0], p[1], 0.]));
    } else if let Some(faces) = faces {
        body.triangles = faces;
        if half < 0. {
            for face in &mut body.triangles {
                *face = face.map(|i| (i + n as u32) % (2 * n as u32));
            }
        }
    }
    if has_faces {
        body.integrated_volume = mass::pad(&body, &lengths, false, lo, hi);
    }
    if body.signed_mesh_volume() < 0. {
        for face in &mut body.triangles {
            face.swap(1, 2);
        }
    }
    Ok(body)
}

// Minkowski sum of an inset rectangular core and a ball. Each horizontal
// section is a rounded rectangle. Collapse each pole to one shared corner.
fn rounded_box(bounds: [[f64; 3]; 2], r: f64) -> Result<Body> {
    let [[x, y, z], [u, v, w]] = bounds;
    let [a, b, c] = [u - x, v - y, w - z].map(|l| l - 2. * r);
    if c <= 0. {
        return Err("Fillet exceeds box height");
    }
    let n = steps(r, FRAC_PI_2);
    let mut body = Body {
        volume: a * b * c + 2. * r * (a * b + b * c + c * a) + PI * r * r * (a + b + c) + 4. * PI * r.powi(3) / 3.,
        ..Default::default()
    };
    let mut previous = vec![];
    for layer in 0..=2 * n + 1 {
        let high = layer > n;
        let angle = if high { (layer - n - 1) as f64 } else { -((n - layer) as f64) } * FRAC_PI_2 / n as f64;
        let height = if high { w - r } else { z + r } + r * angle.sin();
        let mut row = Vec::new();
        for (k, center) in [[u - r, v - r], [x + r, v - r], [x + r, y + r], [u - r, y + r]].into_iter().enumerate() {
            let base = body.vertices.len() as u32;
            for j in 0..=n {
                if layer == 0 || layer == 2 * n + 1 {
                    if j == 0 {
                        body.vertices.push([center[0], center[1], height])
                    }
                    row.push(base);
                } else {
                    let p =
                        V::from(center) + r * angle.cos() * V::from_angle(FRAC_PI_2 * (k as f64 + j as f64 / n as f64));
                    row.push(body.vertices.len() as u32);
                    body.vertices.push([p.x, p.y, height]);
                }
            }
        }
        if !previous.is_empty() {
            for i in 0..row.len() {
                let j = (i + 1) % row.len();
                let (a, b, c, d) = (previous[i], previous[j], row[j], row[i]);
                if a != b {
                    body.triangles.push([a, b, c])
                }
                if c != d {
                    body.triangles.push([a, c, d])
                }
            }
        }
        previous = row;
    }
    let t = body.vertices.len() as u32 - 4;
    body.triangles.extend([[0, 2, 1], [0, 3, 2], [t, t + 1, t + 2], [t, t + 2, t + 3]]);
    Ok(body)
}

#[test]
fn transform_points_follow_gp_trsf() {
    let body = Body { vertices: vec![[20., 1., 0.], [1., 2., 3.]], ..Default::default() };
    let mut op = Feature {
        kind: CadFeatureType::Transform,
        xf_pivot: [30., 6., 0.],
        xf_angle_deg: 90.,
        xf_translate: [4., 0., 0.],
        ..Default::default()
    };
    assert_eq!(body.moved(&op).unwrap().vertices[0], [39., -4., 0.]);
    op.xf_pivot = [4., 5., 6.];
    op.xf_axis = [1., 3., -5.];
    op.xf_angle_deg = 32.;
    op.xf_translate = [4., 1., 2.];
    assert_eq!(body.moved(&op).unwrap().vertices[1], [3.319135260450968, 5.107237733218829, 5.928169692021491]);
}

#[test]
fn pattern_separation_requires_a_gap() {
    let diamond = [[1., 0., 0.], [0., 1., 0.], [-1., 0., 0.], [0., -1., 0.]];
    for (shift, disjoint) in [(0., false), (0.75, false), (1., false), (1.00000001, false), (1.25, true)] {
        let other = diamond.map(|[x, y, z]| [x + shift, y + shift, z]);
        assert_eq!(separated(&diamond, &other, &[]), disjoint);
        assert_eq!(separated(&other, &diamond, &[]), disjoint);
    }
}

#[test]
fn narrow_pattern_gap_along_a_face_normal() {
    let body =
        prism(vec![vec![V::new(-5., -0.5), V::new(5., -0.5), V::new(5., 0.5), V::new(-5., 0.5)]], 0., 2., 20.).unwrap();
    let rotated =
        body.moved(&Feature { kind: CadFeatureType::Transform, xf_angle_deg: 45., ..Default::default() }).unwrap();
    let result = rotated
        .patterned(&Feature {
            kind: CadFeatureType::Pattern,
            pattern_spacing: 1.5,
            pattern_count: 2,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(result.volume, 40.);
    assert_eq!(result.triangles.len(), 24);
}

#[test]
fn linear_box_pattern_retains_fuse_seams() {
    let mut doc = Document::default();
    doc.recipe.features = vec![
        Feature { width: 20., height: 10., ..Default::default() },
        Feature { kind: CadFeatureType::Extrude, distance: 5., sketch_ref: 0, ..Default::default() },
        Feature { kind: CadFeatureType::Pattern, pattern_spacing: 10., pattern_count: 3, ..Default::default() },
    ];
    let out = doc.recompute().unwrap().remove(0);
    assert_eq!(out.bounds(), [[-10., -5., 0.], [30., 5., 5.]]);
    assert_eq!(out.volume, 2000.);
    assert_eq!(out.triangles.len(), 36);
    assert_eq!(out.triangles[0].map(|i| out.vertices[i as usize]), [[20., -5., 0.], [10., -5., 5.], [10., -5., 0.]]);
    let mut edges = std::collections::BTreeMap::new();
    for &[a, b, c] in &out.triangles {
        for edge in [(a, b), (b, c), (c, a)] {
            *edges.entry(edge).or_insert(0) += 1;
        }
    }
    for (&(a, b), &count) in &edges {
        assert_eq!(count, 1);
        assert_eq!(edges.get(&(b, a)), Some(&1));
    }
}

#[test]
fn lines_and_arcs_close_in_any_order_and_direction() {
    let line = |p0, p1| SketchEntity { p0, p1, ..Default::default() };
    let arc = |start_angle: f64, end_angle: f64| {
        let at = |t: f64| [8. + 2. * t.cos(), 8. + 2. * t.sin()];
        SketchEntity {
            kind: EntityType::Arc,
            center: [8., 8.],
            radius: 2.,
            start_angle,
            end_angle,
            p0: at(start_angle),
            p1: at(end_angle),
            ..Default::default()
        }
    };
    let sides = [line([0., 0.], [10., 0.]), line([8., 10.], [0., 10.]), line([0., 0.], [0., 10.])];
    for (edge, round) in
        [(line([10., 0.], [10., 8.]), arc(0., FRAC_PI_2)), (line([10., 8.], [10., 0.]), arc(FRAC_PI_2, 0.))]
    {
        let mut doc = Document::default();
        doc.recipe.features = vec![
            Feature { entities: [&sides[..], &[edge, round]].concat(), ..Default::default() },
            Feature { kind: CadFeatureType::Extrude, sketch_ref: 0, distance: 5., ..Default::default() },
        ];
        let body = doc.recompute().unwrap().remove(0);
        assert!((body.volume - 5. * (100. - 4. + PI)).abs() < 1e-9, "{}", body.volume);
        assert!((body.signed_mesh_volume() - body.volume).abs() < 0.1);
        doc.recipe.features[0].entities.remove(1);
        assert_eq!(doc.recompute().unwrap_err(), "Outer loop must be closed");
    }
}
